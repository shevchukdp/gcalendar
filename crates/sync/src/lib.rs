//! Per-account sync: outbox flush, incremental pull, cursors, conflicts,
//! retry/backoff (spec §5.6). Serial per account/calendar; bounded
//! concurrency across accounts.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use gcalendar_db::Db;
use gcalendar_google::auth::OAuthTokens;
use gcalendar_google::client::{GoogleApi, GoogleError, PullOutcome};

pub fn de<E: std::fmt::Display>(e: E) -> GoogleError {
    GoogleError::Auth(e.to_string())
}

pub const POLL_INTERVAL_SECS: u64 = 180;
pub const PULL_THROTTLE_SECS: u64 = 15;
/// Exponential backoff ladder, reused from the reference baseline.
pub const BACKOFF: [u64; 5] = [10, 30, 120, 600, 1800];

pub fn backoff_secs(attempt: usize) -> u64 {
    BACKOFF[attempt.min(BACKOFF.len() - 1)]
}

/// Seconds before the next attempt: a server `Retry-After` wins over the
/// exponential ladder (spec §5.6 “honoring Retry-After/429”).
pub fn next_delay(attempt: usize, err: &GoogleError) -> u64 {
    err.retry_in().unwrap_or_else(|| backoff_secs(attempt))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSyncState {
    pub account_id: String,
    pub last_sync: Option<DateTime<Utc>>,
    pub attempt: usize,
    pub last_error: Option<String>,
}

pub struct SyncEngine<'a, C: GoogleApi> {
    pub db: &'a Db,
    pub client: &'a C,
}

impl<'a, C: GoogleApi> SyncEngine<'a, C> {
    pub fn new(db: &'a Db, client: &'a C) -> Self {
        SyncEngine { db, client }
    }

    /// Flush the durable outbox for one account in seq order.
    /// Groups (split-series) complete atomically or stay blocked (spec §5.6).
    pub async fn flush_outbox(
        &self,
        account_id: &str,
        tokens: &mut OAuthTokens,
        client_id: &str,
        client_secret: &str,
    ) -> Result<usize, GoogleError> {
        let ops = self.db.pending_ops(account_id)?;
        let mut done = 0;
        for (seq, entity, entity_id, action, payload, group, step) in ops {
            let json: serde_json::Value = payload
                .as_deref()
                .and_then(|p| serde_json::from_str(p).ok())
                .unwrap_or(serde_json::Value::Null);
            // Ladder step = how often this op already failed (Retry-After wins).
            let attempt = self
                .db
                .op_retry_state(seq)
                .ok()
                .flatten()
                .map(|(count, _, _)| count.max(0) as usize)
                .unwrap_or(0);
            let res = {
                self.db.mark_op(seq, "in_flight", None)?;
                self.exec_op(account_id, &entity, &entity_id, &action, &json, tokens, client_id, client_secret).await
            };
            match res {
                Ok(()) => {
                    self.db.complete_op(seq)?;
                    done += 1;
                }
                Err(e) => {
                    let delay = next_delay(attempt, &e);
                    let err = format!("{e} (retry in {delay}s)");
                    if let Some(g) = &group {
                        // atomic group: whole split is blocked at first failure
                        self.db.fail_group(g, &err)?;
                    } else {
                        // Scheduler bookkeeping: the absolute earliest retry time
                        // (server `Retry-After`, else the ladder step) gates the
                        // next `pending_ops` pass.
                        let when = Utc::now() + chrono::Duration::seconds(delay as i64);
                        let _ = self.db.record_retry(seq, when, Some(&err));
                    }
                    return Err(e);
                }
            }
            let _ = step;
        }
        // finalize any fully-done groups
        if let Ok(all) = self.db.pending_ops(account_id) {
            let groups: Vec<String> = all.iter().filter_map(|g| g.5.clone()).collect();
            for g in groups {
                let _ = self.db.complete_group(&g);
            }
        }
        Ok(done)
    }

    async fn exec_op(
        &self,
        account_id: &str,
        entity: &str,
        entity_id: &str,
        action: &str,
        payload: &serde_json::Value,
        tokens: &mut OAuthTokens,
        client_id: &str,
        client_secret: &str,
    ) -> Result<(), GoogleError> {
        async fn op<C: GoogleApi>(
            eng: &SyncEngine<'_, C>,
            account_id: &str,
            entity: &str,
            entity_id: &str,
            action: &str,
            payload: &serde_json::Value,
            t: &mut OAuthTokens,
        ) -> Result<(), GoogleError> {
            match (entity, action) {
                ("event", "insert") => {
                    let cal = payload.get("calendarId").and_then(|v| v.as_str()).unwrap_or("primary");
                    let mut body = payload.clone();
                    if let Some(o) = body.as_object_mut() {
                        o.remove("calendarId");
                    }
                    let g = eng.client.event_upsert(t, cal, body, None).await?;
                    if let Some(ext) = g.id.clone() {
                        if let Some(mut e) = eng.db.list_events(Some(&[account_id.to_string()]), DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
                            .ok()
                            .and_then(|v| v.into_iter().find(|e| e.id == entity_id))
                        {
                            e.external_id = Some(ext);
                            eng.db.upsert_event(&e)?;
                        }
                    }
                    Ok(())
                }
                ("event", "update") => {
                    let cal = payload.get("calendarId").and_then(|v| v.as_str()).unwrap_or("primary");
                    let mut body = payload.clone();
                    if let Some(o) = body.as_object_mut() {
                        o.remove("calendarId");
                    }
                    eng.client.event_upsert(t, cal, body, Some(entity_id)).await?;
                    Ok(())
                }
                ("event", "delete") => {
                    let cal = payload.get("calendarId").and_then(|v| v.as_str()).unwrap_or("primary");
                    eng.client.event_delete(t, cal, entity_id).await
                }
                ("event", "move") => {
                    let src = payload.get("calendarId").and_then(|v| v.as_str()).unwrap_or("primary");
                    let dst = payload.get("destination").and_then(|v| v.as_str()).unwrap_or(src);
                    eng.client.event_move(t, src, entity_id, dst).await?;
                    Ok(())
                }
                ("task", "insert") | ("task", "update") => {
                    let tl = payload.get("taskListId").and_then(|v| v.as_str()).unwrap_or("default");
                    let mut body = payload.clone();
                    if let Some(o) = body.as_object_mut() {
                        o.remove("taskListId");
                    }
                    let id = if action == "insert" { None } else { Some(entity_id) };
                    let g = eng.client.task_upsert(t, tl, body, id).await?;
                    if action == "insert" && !g.id.is_empty() {
                        if let Ok(tasks) = eng.db.list_tasks(tl)
                            && let Some(task) = tasks.into_iter().find(|t| t.id == entity_id)
                        {
                            let mut task = task;
                            task.external_id = Some(g.id.clone());
                            let _ = eng.db.upsert_task(&task);
                        }
                    }
                    Ok(())
                }
                _ => Err(GoogleError::Auth(format!("unknown op {entity}/{action}"))),
            }
        }
        match op(self, account_id, entity, entity_id, action, payload, tokens).await {
            Ok(v) => Ok(v),
            // 401 → refresh once per account and retry (spec §5.5).
            Err(GoogleError::Api { status: 401, .. }) => {
                self.refresh_once(account_id, tokens, client_id, client_secret).await?;
                op(self, account_id, entity, entity_id, action, payload, tokens).await
            }
            Err(GoogleError::Reauth(m)) => {
                self.mark_status(account_id, gcalendar_core::models::AccountStatus::Reauth);
                Err(GoogleError::Reauth(m))
            }
            Err(other) => Err(other),
        }
    }

    /// One refresh per pass for a single account; other accounts are untouched.
    async fn refresh_once(
        &self,
        account_id: &str,
        tokens: &mut OAuthTokens,
        client_id: &str,
        client_secret: &str,
    ) -> Result<(), GoogleError> {
        let Some(rt) = tokens.refresh_token.clone() else {
            self.mark_status(account_id, gcalendar_core::models::AccountStatus::Reauth);
            return Err(GoogleError::Auth("reauth".into()));
        };
        match self.client.refresh(client_id, client_secret, &rt).await {
            Ok(t) => {
                *tokens = t;
                Ok(())
            }
            Err(GoogleError::Reauth(m)) => {
                self.mark_status(account_id, gcalendar_core::models::AccountStatus::Reauth);
                Err(GoogleError::Reauth(m))
            }
            Err(e) => Err(e),
        }
    }

    /// Writes one account's status without touching the others.
    fn mark_status(&self, account_id: &str, status: gcalendar_core::models::AccountStatus) {
        if let Ok(list) = self.db.list_accounts()
            && let Some(mut a) = list.into_iter().find(|a| a.id == account_id)
        {
            a.status = status;
            let _ = self.db.upsert_account(&a);
        }
    }

    /// Pull path for one account: calendars → selected calendars' events →
    /// tasks. On 410 clear the cursor and full-resync (spec §5.6).
    pub async fn pull_account(
        &self,
        account_id: &str,
        tokens: &mut OAuthTokens,
        client_id: &str,
        client_secret: &str,
    ) -> Result<AccountSyncState, GoogleError> {
        match self.pull_once(tokens, account_id).await {
            Ok(()) => Ok(AccountSyncState {
                account_id: account_id.to_string(),
                last_sync: Some(Utc::now()),
                attempt: 0,
                last_error: None,
            }),
            Err(GoogleError::Api { status: 401, .. }) => {
                // one refresh per pass, other accounts unaffected
                self.refresh_once(account_id, tokens, client_id, client_secret).await?;
                self.pull_once(tokens, account_id).await?;
                Ok(AccountSyncState {
                    account_id: account_id.to_string(),
                    last_sync: Some(Utc::now()),
                    attempt: 0,
                    last_error: None,
                })
            }
            Err(GoogleError::Reauth(m)) => {
                self.mark_status(account_id, gcalendar_core::models::AccountStatus::Reauth);
                Err(GoogleError::Reauth(m))
            }
            Err(e) => Err(e),
        }
    }

    /// One full pull pass for one account: calendars → events → tasks.
    async fn pull_once(&self, t: &mut OAuthTokens, account_id: &str) -> Result<(), GoogleError> {
        let (items, next) = self.client.calendar_list(t, None).await?;
        for (i, it) in items.iter().enumerate() {
            let local_id = format!("cal-{account_id}-{}", i.max(0));
            let mut cal = gcalendar_google::map_calendar(it, account_id, &local_id);
            if let Ok(existing) = self.db.list_calendars(Some(&[account_id.to_string()])) {
                if let Some(old) = existing.into_iter().find(|c| c.external_id.as_deref() == Some(it.id.as_str())) {
                    cal.id = old.id;
                    // keep the stored incremental cursor: `map_calendar` starts
                    // from None and would reset it on every pull otherwise
                    cal.sync_token = old.sync_token;
                }
            }
            self.db.upsert_calendar(&cal)?;
        }
        let _ = next;

        // LWW baseline: cursor of the previous successful pull for this account
        let prev_sync = self
            .db
            .setting(&format!("last_sync:{account_id}"))?
            .map(|s| parse_rfc3339_utc(&s));

        // events per selected calendar, incremental where possible
        let selected: Vec<_> = self
            .db
            .list_calendars(Some(&[account_id.to_string()]))?
            .into_iter()
            .filter(|c| c.is_selected)
            .collect();
        for cal in selected {
            let ext = cal.external_id.clone().unwrap_or_else(|| cal.id.clone());
            let outcome = self.client.events_list(t, &ext, cal.sync_token.as_deref()).await?;
            match outcome {
                PullOutcome::Gone => {
                    self.db.set_calendar_sync_token(&cal.id, None)?;
                    let full = self.client.events_list(t, &ext, None).await?;
                    // the resync hands out a fresh cursor — store it, or the
                    // calendar would full-re-pull on every pass
                    if let Some(tok) = sync_token_of(&full) {
                        self.db.set_calendar_sync_token(&cal.id, Some(tok))?;
                    }
                    self.apply_events(account_id, &cal.id, full, prev_sync);
                }
                other => {
                    if let Some(tok) = sync_token_of(&other) {
                        self.db.set_calendar_sync_token(&cal.id, Some(tok))?;
                    }
                    self.apply_events(account_id, &cal.id, other, prev_sync);
                }
            }
        }

        // tasks
        let lists = self.client.task_lists(t).await?;
        for (i, tl) in lists.iter().enumerate() {
            let local_id = format!("tl-{account_id}-{i}");
            let list = gcalendar_google::map_task_list(tl, account_id, &local_id);
            self.db.upsert_task_list(&list)?;
            let tasks = self.client.tasks(t, &tl.id).await?;
            for (j, gt) in tasks.iter().enumerate() {
                let local_task_id = format!("task-{account_id}-{i}-{j}");
                let task = gcalendar_google::map_task(gt, account_id, &list.id, &local_task_id);
                // pending local op wins over remote snapshot for LWW
                let has_pending = self.db.has_pending_op(account_id, "task", &task.id)?;
                if !has_pending {
                    self.db.upsert_task(&task)?;
                }
            }
        }
        // advance the per-account cursor only after a clean pass
        let now = Utc::now();
        self.db.set_setting(&format!("last_sync:{account_id}"), &now.to_rfc3339())?;
        Ok(())
    }

    /// Account removal (spec §5.5): revoke the refresh token at Google, clear
    /// the account cursor, drop the local rows. Returns discarded queue ops.
    pub async fn remove_account(
        &self,
        account_id: &str,
        tokens: &OAuthTokens,
    ) -> Result<usize, GoogleError> {
        if let Some(rt) = &tokens.refresh_token {
            let _ = self.client.revoke(rt).await;
        }
        let discarded = self.db.pending_ops(account_id).map(|v| v.len()).unwrap_or(0);
        let _ = self.db.set_setting(&format!("last_sync:{account_id}"), "");
        self.db.remove_account(account_id)?;
        Ok(discarded)
    }

    /// Apply remote events with LWW (spec §5.6 inbox step 3):
    /// pending local op + newer remote → conflict snapshot; else upsert.
    /// `prev_sync` is the cursor of the *previous* successful pull.
    fn apply_events(
        &self,
        account_id: &str,
        calendar_id: &str,
        outcome: PullOutcome,
        prev_sync: Option<DateTime<Utc>>,
    ) {
        let items = match &outcome {
            PullOutcome::Full { items, .. } | PullOutcome::Incremental { items, .. } => items,
            PullOutcome::Gone => return,
        };
        let last_sync = Utc::now();
        for g in items {
            // stable local id: external id when Google
            let remote_id = g
                .id
                .clone()
                .unwrap_or_else(|| format!("ev-{calendar_id}-{:p}", g as *const _));
            // A locally-created row keeps its own id and is linked to Google via
            // external_id (outbox remap); resolve the remote update onto that row
            // instead of colliding with the unique (account, calendar, external)
            // index and silently dropping the change.
            let found = self
                .db
                .conn()
                .query_row(
                    "SELECT id FROM events WHERE account_id=?1 AND calendar_id=?2 AND external_id=?3 AND deleted_at IS NULL LIMIT 1",
                    rusqlite::params![account_id, calendar_id, remote_id],
                    |r| r.get::<_, String>(0),
                )
                .ok();
            let local_id = found.unwrap_or(remote_id);
            let has_pending = self
                .db
                .has_pending_op(account_id, "event", &local_id)
                .unwrap_or(false);
            let local = self
                .db
                .conn()
                .query_row(
                    "SELECT updated_at FROM events WHERE id=?1",
                    rusqlite::params![local_id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .ok()
                .flatten()
                .map(|s| parse_rfc3339_utc(&s));
            let remote_ts = g
                .id
                .as_ref()
                .map(|_| last_sync);
            match gcalendar_core::policy::lww_resolve(has_pending, local, remote_ts, prev_sync) {
                gcalendar_core::policy::LwwDecision::Upsert | gcalendar_core::policy::LwwDecision::NoOp => {
                    let e = gcalendar_google::map_event(g, account_id, calendar_id, &local_id);
                    if e.status == gcalendar_core::models::EventStatus::Cancelled {
                        let mut soft = e.clone();
                        soft.deleted_at = Some(Utc::now());
                        let _ = self.db.upsert_event(&soft);
                    } else {
                        let _ = self.db.upsert_event(&e);
                    }
                }
                gcalendar_core::policy::LwwDecision::Conflict => {
                    // Keep the local copy so "restore local" can push a real
                    // payload instead of an empty body (FR-18 / §5.6).
                    let local_json =
                        serde_json::to_string(&self.local_event_payload(&local_id))
                            .unwrap_or_else(|_| "{}".to_string());
                    let rec = gcalendar_core::policy::ConflictRecord {
                        id: format!("cf-{local_id}"),
                        account_id: account_id.to_string(),
                        entity: format!("event:{local_id}"),
                        reason: "both changed since last sync".into(),
                        local_json,
                        remote_json: serde_json::to_string(g).unwrap_or_default(),
                        created_at: last_sync,
                        expires_at: last_sync + chrono::Duration::days(30),
                    };
                    let _ = self.db.put_conflict(&rec);
                }
            }
        }
    }
}

impl<'a, C: GoogleApi> SyncEngine<'a, C> {
    /// Google-shaped payload for the locally stored event, used as the
    /// conflict record's `local_json` so "restore local" can re-push it.
    fn local_event_payload(&self, event_id: &str) -> serde_json::Value {
        let row = self
            .db
            .conn()
            .query_row(
                "SELECT e.summary, e.start, e.end, e.all_day, e.start_tz, e.end_tz, \
                 e.status, e.color_id, c.external_id \
                 FROM events e LEFT JOIN calendars c ON c.id = e.calendar_id \
                 WHERE e.id = ?1",
                rusqlite::params![event_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)? != 0,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, Option<i64>>(7)?,
                        r.get::<_, Option<String>>(8)?,
                    ))
                },
            )
            .ok();
        let Some((summary, start, end, all_day, start_tz, end_tz, status, color, cal_ext)) = row
        else {
            return serde_json::Value::Null;
        };
        let time = |iso: &str, tz: &Option<String>| {
            if all_day {
                serde_json::json!({"date": iso.get(..10).unwrap_or(iso)})
            } else {
                serde_json::json!({"dateTime": iso, "timeZone": tz})
            }
        };
        serde_json::json!({
            "calendarId": cal_ext.unwrap_or_else(|| "primary".to_string()),
            "summary": summary,
            "start": time(&start, &start_tz),
            "end": time(&end, &end_tz),
            "status": status,
            "colorId": color.map(|c| c.to_string()),
        })
    }
}

fn sync_token_of(o: &PullOutcome) -> Option<&str> {
    match o {
        PullOutcome::Full { next_sync_token, .. } | PullOutcome::Incremental { next_sync_token, .. } => {
            next_sync_token.as_deref()
        }
        PullOutcome::Gone => None,
    }
}

fn parse_rfc3339_utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gcalendar_google::dto::{GCalendarItem, GEvent, GTask, GTaskList};
    use chrono::TimeZone;

    fn dt(mi: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(mi, 0).unwrap()
    }

    #[test]
    fn backoff_ladder() {
        assert_eq!(backoff_secs(0), 10);
        assert_eq!(backoff_secs(4), 1800);
        assert_eq!(backoff_secs(99), 1800); // clamped
    }

    // ---- fake Google ----
    const DEFAULT_EVENT_JSON: &str = r#"{"id":"g1","summary":"Remote","start":{"dateTime":"2026-12-15T09:00:00Z"},"end":{"dateTime":"2026-12-15T09:30:00Z"},"reminders":{"overrides":[{"method":"popup","minutes":5}]}}"#;

    fn g_event(json: &str) -> GEvent {
        serde_json::from_str(json).unwrap()
    }

    /// Configurable fake Google: serves `events` (default: the classic g1
    /// "Remote" event), hands out `next_sync_token` (default ST1), optionally
    /// answers a cursor'd pull with `Incremental`, can 410 on any cursor'd
    /// pull, and remembers every sync token it was asked for.
    struct Fake {
        gone_on_second_pull: bool,
        events: std::sync::Mutex<Vec<GEvent>>,
        next_sync_token: std::sync::Mutex<Option<String>>,
        incremental_with_cursor: bool,
        seen_sync_tokens: std::sync::Mutex<Vec<Option<String>>>,
        /// every mutating call, in order: "upsert", "delete:<id>", "move:<id>-><dst>"
        calls: std::sync::Mutex<Vec<String>>,
        /// refresh tokens handed to `revoke`
        revoked: std::sync::Mutex<Vec<String>>,
        /// `event_delete` fails with a plain 500, this many times then succeeds
        fail_deletes_left: std::sync::atomic::AtomicUsize,
        /// `event_delete` fails with 429 + `Retry-After: 7`
        fail_deletes_429: bool,
    }

    impl Default for Fake {
        fn default() -> Self {
            Fake {
                gone_on_second_pull: false,
                events: std::sync::Mutex::new(vec![]),
                next_sync_token: std::sync::Mutex::new(Some("ST1".into())),
                incremental_with_cursor: false,
                seen_sync_tokens: std::sync::Mutex::new(vec![]),
                calls: std::sync::Mutex::new(vec![]),
                revoked: std::sync::Mutex::new(vec![]),
                fail_deletes_left: std::sync::atomic::AtomicUsize::new(0),
                fail_deletes_429: false,
            }
        }
    }

    impl Fake {
        fn seen(&self) -> Vec<Option<String>> {
            self.seen_sync_tokens.lock().unwrap().clone()
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn revoked(&self) -> Vec<String> {
            self.revoked.lock().unwrap().clone()
        }
    }

    impl GoogleApi for Fake {
        async fn calendar_list(
            &self,
            _t: &OAuthTokens,
            _s: Option<&str>,
        ) -> Result<(Vec<GCalendarItem>, Option<String>), GoogleError> {
            Ok((
                vec![GCalendarItem {
                    id: "primary".into(),
                    summary: Some("Primary".into()),
                    time_zone: Some("Europe/Kyiv".into()),
                    primary: Some(true),
                    selected: Some(true),
                    etag: None,
                }],
                Some("CL1".into()),
            ))
        }

        async fn events_list(
            &self,
            _t: &OAuthTokens,
            _cal: &str,
            sync: Option<&str>,
        ) -> Result<PullOutcome, GoogleError> {
            self.seen_sync_tokens.lock().unwrap().push(sync.map(str::to_string));
            if self.gone_on_second_pull && sync.is_some() {
                return Ok(PullOutcome::Gone);
            }
            let items = self.events.lock().unwrap().clone();
            let items = if items.is_empty() {
                vec![g_event(DEFAULT_EVENT_JSON)]
            } else {
                items
            };
            let next = self.next_sync_token.lock().unwrap().clone();
            if sync.is_some() && self.incremental_with_cursor {
                return Ok(PullOutcome::Incremental { items, next_sync_token: next });
            }
            Ok(PullOutcome::Full { items, next_sync_token: next })
        }

        async fn event_upsert(
            &self,
            _t: &OAuthTokens,
            _cal: &str,
            payload: serde_json::Value,
            id: Option<&str>,
        ) -> Result<GEvent, GoogleError> {
            self.calls.lock().unwrap().push("upsert".into());
            Ok(GEvent {
                id: Some(id.unwrap_or("new-gid").to_string()),
                summary: payload.get("summary").and_then(|v| v.as_str()).map(str::to_string),
                ..Default::default()
            })
        }

        async fn event_delete(
            &self,
            _t: &OAuthTokens,
            _cal: &str,
            id: &str,
        ) -> Result<(), GoogleError> {
            self.calls.lock().unwrap().push(format!("delete:{id}"));
            if self.fail_deletes_left.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                self.fail_deletes_left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                return Err(GoogleError::Api { status: 500, message: "boom".into(), retry_after: None });
            }
            if self.fail_deletes_429 {
                return Err(GoogleError::Api { status: 429, message: "busy".into(), retry_after: Some(7) });
            }
            Ok(())
        }

        async fn event_move(
            &self,
            _t: &OAuthTokens,
            _cal: &str,
            id: &str,
            dst: &str,
        ) -> Result<GEvent, GoogleError> {
            self.calls.lock().unwrap().push(format!("move:{id}->{dst}"));
            Ok(GEvent { id: Some(format!("{id}@{dst}")), ..Default::default() })
        }

        async fn task_lists(&self, _t: &OAuthTokens) -> Result<Vec<GTaskList>, GoogleError> {
            Ok(vec![GTaskList { id: "l1".into(), title: Some("Work".into()), etag: None }])
        }

        async fn tasks(&self, _t: &OAuthTokens, _l: &str) -> Result<Vec<GTask>, GoogleError> {
            Ok(vec![GTask {
                id: "t1".into(),
                title: Some("Task".into()),
                status: Some("needsAction".into()),
                ..Default::default()
            }])
        }

        async fn task_upsert(
            &self,
            _t: &OAuthTokens,
            _l: &str,
            payload: serde_json::Value,
            id: Option<&str>,
        ) -> Result<GTask, GoogleError> {
            Ok(GTask {
                id: id.unwrap_or("new-task").to_string(),
                title: payload.get("title").and_then(|v| v.as_str()).map(str::to_string),
                ..Default::default()
            })
        }

        async fn refresh(
            &self,
            _c: &str,
            _s: &str,
            rt: &str,
        ) -> Result<OAuthTokens, GoogleError> {
            Ok(OAuthTokens { access_token: format!("fresh-{rt}"), refresh_token: Some(rt.into()), expires_at: 999 })
        }

        async fn revoke(&self, rt: &str) -> Result<(), GoogleError> {
            self.revoked.lock().unwrap().push(rt.into());
            Ok(())
        }
    }

    fn seeded() -> Db {
        let db = Db::open_in_memory().unwrap();
        db.upsert_account(&gcalendar_core::models::Account {
            id: "a1".into(),
            provider: "google".into(),
            account_email: "u@e.c".into(),
            display_name: None,
            is_primary: true,
            status: gcalendar_core::models::AccountStatus::Connected,
            created_at: dt(1),
            updated_at: dt(1),
            revoked_at: None,
        })
        .unwrap();
        db
    }

    fn account_row(id: &str, email: &str) -> gcalendar_core::models::Account {
        gcalendar_core::models::Account {
            id: id.into(),
            provider: "google".into(),
            account_email: email.into(),
            display_name: None,
            is_primary: false,
            status: gcalendar_core::models::AccountStatus::Connected,
            created_at: dt(1),
            updated_at: dt(1),
            revoked_at: None,
        }
    }

    fn event_row(id: &str, account_id: &str, calendar_id: &str, summary: &str) -> gcalendar_core::models::Event {
        gcalendar_core::models::Event {
            id: id.into(),
            account_id: account_id.into(),
            calendar_id: calendar_id.into(),
            external_id: None,
            source_key: None,
            summary: summary.into(),
            description: None,
            location: None,
            start: dt(1),
            end: dt(2),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn calendar_row(id: &str, account_id: &str, sync_token: Option<&str>) -> gcalendar_core::models::Calendar {
        gcalendar_core::models::Calendar {
            id: id.into(),
            account_id: account_id.into(),
            external_id: Some("primary".into()),
            summary: "Primary".into(),
            time_zone: None,
            is_primary: true,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: sync_token.map(str::to_string),
            etag: None,
            deleted_at: None,
        }
    }

    fn tokens(access: &str, refresh: Option<&str>) -> OAuthTokens {
        OAuthTokens { access_token: access.into(), refresh_token: refresh.map(str::to_string), expires_at: 0 }
    }

    /// Raw row read (bypasses the `deleted_at IS NULL` filter of `list_events`).
    fn raw_event(db: &Db, id: &str) -> Option<(Option<String>, Option<String>)> {
        db.conn()
            .query_row(
                "SELECT status, deleted_at FROM events WHERE id=?1",
                rusqlite::params![id],
                |r| Ok((r.get::<_, Option<String>>(0).unwrap(), r.get::<_, Option<String>>(1).unwrap())),
            )
            .ok()
    }

    fn all_events(db: &Db, account_id: &str) -> Vec<gcalendar_core::models::Event> {
        db.list_events(Some(&[account_id.to_string()]), dt(0), dt(2_000_000_000)).unwrap()
    }


    #[tokio::test]
    async fn pull_full_then_incremental_with_cursor() {
        let db = seeded();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "a".into(), refresh_token: Some("r".into()), expires_at: 0 };
        let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(st.last_sync.is_some());
        let cals = db.list_calendars(Some(&["a1".into()])).unwrap();
        assert_eq!(cals.len(), 1);
        assert_eq!(cals[0].sync_token.as_deref(), Some("ST1"));
        let evs = db.list_events(Some(&["a1".into()]), dt(0), dt(2_000_000_000)).unwrap();
        assert_eq!(evs[0].summary, "Remote");
    }

    #[tokio::test]
    async fn pull_410_clears_token_then_full_resync() {
        let db = seeded();
        db.upsert_calendar(&gcalendar_core::models::Calendar {
            id: "cal-a1-0".into(),
            account_id: "a1".into(),
            external_id: Some("primary".into()),
            summary: "Primary".into(),
            time_zone: None,
            is_primary: true,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: Some("OLD".into()),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        let fake = Fake { gone_on_second_pull: true, ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "a".into(), refresh_token: None, expires_at: 0 };
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let cal = db.list_calendars(Some(&["a1".into()])).unwrap().remove(0);
        // after 410 → token reset, then full pull stored ST1
        assert_eq!(cal.sync_token.as_deref(), Some("ST1"));
    }

    #[tokio::test]
    async fn outbox_flush_marks_ops_done_and_remaps_id() {
        let db = seeded();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "a".into(), refresh_token: Some("r".into()), expires_at: 0 };
        db.upsert_event(&gcalendar_core::models::Event {
            id: "ev-local".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "L".into(),
            description: None,
            location: None,
            start: dt(1),
            end: dt(2),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.enqueue(
            "a1",
            "event",
            "ev-local",
            "insert",
            "k1",
            Some(r#"{"calendarId":"primary","summary":"L"}"#),
            None,
            0,
        )
        .unwrap();
        let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
        assert_eq!(done, 1);
        assert!(db.pending_ops("a1").unwrap().is_empty());
        let ev = db
            .list_events(Some(&["a1".into()]), dt(0), dt(2_000_000_000))
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(ev.external_id.as_deref(), Some("new-gid")); // atomic remap
    }

    #[tokio::test]
    async fn conflict_recorded_when_pending_and_remote() {
        let db = seeded();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "a".into(), refresh_token: None, expires_at: 0 };
        // pre-create local event with same id and a pending op
        db.upsert_event(&gcalendar_core::models::Event {
            id: "g1".into(),
            account_id: "a1".into(),
            calendar_id: "cal-a1-0".into(),
            external_id: Some("g1".into()),
            source_key: None,
            summary: "L".into(),
            description: None,
            location: None,
            start: dt(1),
            end: dt(2),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.enqueue("a1", "event", "g1", "update", "k", Some(r#"{"calendarId":"primary"}"#), None, 0)
            .unwrap();
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        // pending op present → upsert path also ran; conflict only if both newer.
        let conflicts = db.list_conflicts(Some("a1")).unwrap();
        assert_eq!(conflicts.len(), 1);
        assert!(conflicts[0].reason.contains("both changed"));
    }

    #[tokio::test]
    async fn refresh_401_then_retry() {
        // exercise refresh path on flush via fake (second call gets new token)
        struct F401 { first: std::sync::atomic::AtomicBool }
        impl GoogleApi for F401 {
            async fn calendar_list(&self, _: &OAuthTokens, _: Option<&str>) -> Result<(Vec<GCalendarItem>, Option<String>), GoogleError> { Ok((vec![], None)) }
            async fn events_list(&self, _: &OAuthTokens, _: &str, _: Option<&str>) -> Result<PullOutcome, GoogleError> { Ok(PullOutcome::Full { items: vec![], next_sync_token: None }) }
            async fn event_upsert(&self, t: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<GEvent, GoogleError> {
                if !self.first.load(std::sync::atomic::Ordering::SeqCst) {
                    self.first.store(true, std::sync::atomic::Ordering::SeqCst);
                    return Err(GoogleError::Api {
                        status: 401,
                        message: "exp".into(),
                        retry_after: Some(3),
                    });
                }
                assert!(t.access_token.starts_with("fresh-"));
                Ok(GEvent { id: Some("x".into()), ..Default::default() })
            }
            async fn event_delete(&self, _: &OAuthTokens, _: &str, _: &str) -> Result<(), GoogleError> { Ok(()) }
            async fn event_move(&self, _: &OAuthTokens, _: &str, _: &str, _: &str) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn task_lists(&self, _: &OAuthTokens) -> Result<Vec<GTaskList>, GoogleError> { Ok(vec![]) }
            async fn tasks(&self, _: &OAuthTokens, _: &str) -> Result<Vec<GTask>, GoogleError> { Ok(vec![]) }
            async fn task_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<GTask, GoogleError> { Ok(GTask::default()) }
            async fn refresh(&self, _: &str, _: &str, rt: &str) -> Result<OAuthTokens, GoogleError> {
                Ok(OAuthTokens { access_token: format!("fresh-{rt}"), refresh_token: Some(rt.into()), expires_at: 0 })
            }
            async fn revoke(&self, _: &str) -> Result<(), GoogleError> { Ok(()) }
        }
        let db = seeded();
        let fake = F401 { first: std::sync::atomic::AtomicBool::new(false) };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "old".into(), refresh_token: Some("r".into()), expires_at: 0 };
        db.enqueue("a1", "event", "e1", "insert", "k", Some(r#"{"calendarId":"primary","summary":"S"}"#), None, 0).unwrap();
        let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
        assert_eq!(done, 1);
    }

    #[test]
    fn constants_baseline() {
        assert_eq!(POLL_INTERVAL_SECS, 180);
        assert_eq!(PULL_THROTTLE_SECS, 15);
    }

    #[test]
    fn retry_after_wins_over_ladder() {
        let limited = GoogleError::Api { status: 429, message: "slow".into(), retry_after: Some(7) };
        assert_eq!(next_delay(3, &limited), 7);
        let plain = GoogleError::Api { status: 500, message: "x".into(), retry_after: None };
        assert_eq!(next_delay(3, &plain), 600); // ladder step for attempt 3
    }

    #[tokio::test]
    async fn reauth_marks_only_that_account() {
        struct FReauth;
        impl GoogleApi for FReauth {
            async fn calendar_list(&self, _: &OAuthTokens, _: Option<&str>) -> Result<(Vec<GCalendarItem>, Option<String>), GoogleError> {
                Err(GoogleError::Api { status: 401, message: "exp".into(), retry_after: None })
            }
            async fn events_list(&self, _: &OAuthTokens, _: &str, _: Option<&str>) -> Result<PullOutcome, GoogleError> {
                Ok(PullOutcome::Full { items: vec![], next_sync_token: None })
            }
            async fn event_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn event_delete(&self, _: &OAuthTokens, _: &str, _: &str) -> Result<(), GoogleError> { Ok(()) }
            async fn event_move(&self, _: &OAuthTokens, _: &str, _: &str, _: &str) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn task_lists(&self, _: &OAuthTokens) -> Result<Vec<GTaskList>, GoogleError> { Ok(vec![]) }
            async fn tasks(&self, _: &OAuthTokens, _: &str) -> Result<Vec<GTask>, GoogleError> { Ok(vec![]) }
            async fn task_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<GTask, GoogleError> { Ok(GTask::default()) }
            async fn refresh(&self, _: &str, _: &str, _: &str) -> Result<OAuthTokens, GoogleError> {
                Err(GoogleError::Reauth("invalid_grant".into()))
            }
            async fn revoke(&self, _: &str) -> Result<(), GoogleError> { Ok(()) }
        }
        let db = seeded();
        let mut a2 = db.list_accounts().unwrap().remove(0);
        a2.id = "a2".into();
        db.upsert_account(&a2).unwrap();
        let fake = FReauth;
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "a".into(), refresh_token: Some("r".into()), expires_at: 0 };
        let err = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap_err();
        assert!(matches!(err, GoogleError::Reauth(_)));
        let all = db.list_accounts().unwrap();
        let a1 = all.iter().find(|a| a.id == "a1").unwrap();
        let a2 = all.iter().find(|a| a.id == "a2").unwrap();
        assert_eq!(a1.status, gcalendar_core::models::AccountStatus::Reauth);
        assert_eq!(a2.status, gcalendar_core::models::AccountStatus::Connected);
    }

    #[tokio::test]
    async fn remove_account_revokes_and_discards_queue() {
        let db = seeded();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let t = OAuthTokens { access_token: "a".into(), refresh_token: Some("r".into()), expires_at: 0 };
        db.enqueue("a1", "event", "e1", "insert", "k", Some("{}"), None, 0).unwrap();
        let discarded = engine.remove_account("a1", &t).await.unwrap();
        assert_eq!(discarded, 1);
        assert!(db.list_accounts().unwrap().is_empty());
        assert!(db.pending_ops("a1").unwrap().is_empty());
    }

    #[test]
    fn lww_noop_when_nothing_present() {
        let s = Utc.with_ymd_and_hms(2026, 12, 15, 10, 0, 0).unwrap();
        assert_eq!(
            gcalendar_core::policy::lww_resolve(false, None, None, Some(s)),
            gcalendar_core::policy::LwwDecision::NoOp
        );
    }

    // ---- gap: pull without nextSyncToken → cursor handling ----

    /// A response without `nextSyncToken` must NOT wipe the stored cursor:
    /// the old token stays until a new one arrives (the engine cannot know the
    /// stream ended — absence of a token is not 410).
    #[tokio::test]
    async fn pull_without_next_sync_token_keeps_old_cursor() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", Some("OLD"))).unwrap();
        let fake = Fake { next_sync_token: std::sync::Mutex::new(None), ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        // stored cursor was used for the incremental request…
        assert_eq!(fake.seen(), vec![Some("OLD".into())]);
        // …and kept when the server did not hand out a new one
        let cal = db.list_calendars(Some(&["a1".into()])).unwrap().remove(0);
        assert_eq!(cal.sync_token.as_deref(), Some("OLD"));
        // the account cursor still advances on a clean pass
        assert!(db.setting("last_sync:a1").unwrap().is_some());
    }

    // ---- gap: incremental pull delivering a cancelled event ----

    /// A cancelled remote event must soft-delete the local row
    /// (`deleted_at` set) so list views drop it.
    #[tokio::test]
    async fn incremental_pull_cancelled_event_soft_deletes_row() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        let cancelled: GEvent = serde_json::from_str(
            r#"{"id":"g1","status":"cancelled","summary":"Remote","start":{"dateTime":"2026-12-15T09:00:00Z"},"end":{"dateTime":"2026-12-15T09:30:00Z"}}"#,
        )
        .unwrap();
        let fake = Fake {
            events: std::sync::Mutex::new(vec![cancelled]),
            incremental_with_cursor: true,
            ..Default::default()
        };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));

        // first pass: full pull stores the (cancelled) event row
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(raw_event(&db, "g1").is_some(), "row must exist after full pull");

        // incremental pass re-delivers it as cancelled → soft delete
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let (status, deleted_at) = raw_event(&db, "g1").unwrap();
        assert_eq!(status.as_deref(), Some("cancelled"));
        assert!(deleted_at.is_some(), "cancelled pull must stamp deleted_at");
        // list views (deleted_at IS NULL) no longer return it
        assert!(all_events(&db, "a1").is_empty());
    }

    // ---- gap: pull landing on an event with a pending local op ----

    /// Remote update for a locally-created row (linked via external_id remap)
    /// must land on the local row, not collide with the unique external index
    /// and vanish. No pending op → plain LWW upsert.
    #[tokio::test]
    async fn pull_updates_locally_created_row_via_external_id() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        // locally created row, already pushed: id "ev-local", google id g1
        db.upsert_event(&event_row("ev-local", "a1", "cal-a1-0", "Local")).unwrap();
        db.conn()
            .execute(
                "UPDATE events SET external_id='g1' WHERE id='ev-local'",
                [],
            )
            .unwrap();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        // the remote snapshot merged into the existing local row (remapped id),
        // instead of being dropped by the (account, calendar, external) index
        let evs = all_events(&db, "a1");
        assert_eq!(evs.len(), 1, "no duplicate row may appear");
        assert_eq!(evs[0].id, "ev-local");
        assert_eq!(evs[0].summary, "Remote");
        assert_eq!(evs[0].external_id.as_deref(), Some("g1"));
    }

    /// Pending local op + locally-newer edit → conflict snapshot, remote does
    /// not clobber the local edit (spec §5.6 inbox step 3, LWW).
    #[tokio::test]
    async fn pull_with_pending_op_and_newer_local_conflicts() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        // local edit is newer than the previous successful sync
        db.set_setting("last_sync:a1", &dt(0).to_rfc3339()).unwrap();
        db.upsert_event(&event_row("g1", "a1", "cal-a1-0", "Local")).unwrap();
        db.conn()
            .execute(
                "UPDATE events SET external_id='g1', updated_at=?1 WHERE id='g1'",
                rusqlite::params![dt(1).to_rfc3339()],
            )
            .unwrap();
        db.enqueue("a1", "event", "g1", "update", "k", Some(r#"{"calendarId":"primary"}"#), None, 0)
            .unwrap();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let conflicts = db.list_conflicts(Some("a1")).unwrap();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].entity, "event:g1");
        assert!(conflicts[0].reason.contains("both changed"));
        assert!(conflicts[0].remote_json.contains("Remote"));
        // the local row keeps the pending local edit — not overwritten
        assert_eq!(all_events(&db, "a1")[0].summary, "Local");
    }

    /// Pending local op + remote-only change (remote is newer than the last
    /// sync, local untouched since) → remote wins, no conflict row.
    #[tokio::test]
    async fn pull_with_pending_op_remote_newer_wins() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        // local row untouched since the previous sync (updated_at = last_sync)
        db.set_setting("last_sync:a1", &dt(0).to_rfc3339()).unwrap();
        db.upsert_event(&event_row("g1", "a1", "cal-a1-0", "Local")).unwrap();
        db.conn()
            .execute(
                "UPDATE events SET external_id='g1', updated_at=?1 WHERE id='g1'",
                rusqlite::params![dt(0).to_rfc3339()],
            )
            .unwrap();
        db.enqueue("a1", "event", "g1", "update", "k", Some(r#"{"calendarId":"primary"}"#), None, 0)
            .unwrap();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(db.list_conflicts(Some("a1")).unwrap().is_empty());
        assert_eq!(all_events(&db, "a1")[0].summary, "Remote");
    }

    // ---- gap: multi-account isolation on the lib level ----

    /// A failing account (Reauth mid-pull) must not pollute the second
    /// account's rows or cursors, and cursors/status stay per-account.
    #[tokio::test]
    async fn failing_account_does_not_pollute_second_account() {
        struct FHalf {
            fail_accounts: Vec<String>,
        }
        impl GoogleApi for FHalf {
            async fn calendar_list(
                &self,
                _: &OAuthTokens,
                _: Option<&str>,
            ) -> Result<(Vec<GCalendarItem>, Option<String>), GoogleError> {
                Ok((vec![], Some("CL1".into())))
            }
            async fn events_list(
                &self,
                _: &OAuthTokens,
                ext: &str,
                _: Option<&str>,
            ) -> Result<PullOutcome, GoogleError> {
                // events_list receives the calendar's *external* id; a2's is
                // distinct ("ext-two"), so only its pull fails
                if self.fail_accounts.iter().any(|a| ext == &format!("ext-{a}")) {
                    return Err(GoogleError::Reauth("invalid_grant".into()));
                }
                let g: GEvent = serde_json::from_str(
                    r#"{"id":"g1","summary":"Remote","start":{"dateTime":"2026-12-15T09:00:00Z"},"end":{"dateTime":"2026-12-15T09:30:00Z"}}"#,
                )
                .unwrap();
                Ok(PullOutcome::Full { items: vec![g], next_sync_token: Some("ST1".into()) })
            }
            async fn event_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn event_delete(&self, _: &OAuthTokens, _: &str, _: &str) -> Result<(), GoogleError> { Ok(()) }
            async fn event_move(&self, _: &OAuthTokens, _: &str, _: &str, _: &str) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn task_lists(&self, _: &OAuthTokens) -> Result<Vec<GTaskList>, GoogleError> { Ok(vec![]) }
            async fn tasks(&self, _: &OAuthTokens, _: &str) -> Result<Vec<GTask>, GoogleError> { Ok(vec![]) }
            async fn task_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<GTask, GoogleError> { Ok(GTask::default()) }
            async fn refresh(&self, _: &str, _: &str, _: &str) -> Result<OAuthTokens, GoogleError> {
                Err(GoogleError::Reauth("invalid_grant".into()))
            }
            async fn revoke(&self, _: &str) -> Result<(), GoogleError> { Ok(()) }
        }

        let db = Db::open_in_memory().unwrap();
        db.upsert_account(&account_row("a1", "one@e.c")).unwrap();
        db.upsert_account(&account_row("a2", "two@e.c")).unwrap();
        // distinct external ids so both calendars coexist for the same fake
        let mut cal1 = calendar_row("cal-a1-0", "a1", Some("OLD1"));
        cal1.external_id = Some("ext-a1".into());
        let mut cal2 = calendar_row("cal-a2-0", "a2", Some("OLD2"));
        cal2.external_id = Some("ext-a2".into());
        db.upsert_calendar(&cal1).unwrap();
        db.upsert_calendar(&cal2).unwrap();

        let fake = FHalf { fail_accounts: vec!["a2".into()] };
        let engine = SyncEngine::new(&db, &fake);
        let mut t1 = tokens("a", Some("r"));
        let mut t2 = tokens("a", Some("r"));

        // a2 fails with Reauth, a1 succeeds afterwards — failure is not sticky
        let err = engine.pull_account("a2", &mut t2, "cid", "sec").await.unwrap_err();
        assert!(matches!(err, GoogleError::Reauth(_)));
        let st1 = engine.pull_account("a1", &mut t1, "cid", "sec").await.unwrap();
        assert!(st1.last_sync.is_some());

        // per-account status: only a2 marked Reauth
        let accounts = db.list_accounts().unwrap();
        assert_eq!(accounts.iter().find(|a| a.id == "a1").unwrap().status, gcalendar_core::models::AccountStatus::Connected);
        assert_eq!(accounts.iter().find(|a| a.id == "a2").unwrap().status, gcalendar_core::models::AccountStatus::Reauth);

        // cursors are per-account: a1 advanced, a2's cursor untouched
        assert!(db.setting("last_sync:a1").unwrap().is_some());
        assert!(db.setting("last_sync:a2").unwrap().is_none());

        // a2's seeded calendar survives its failed pull with the OLD cursor —
        // the pull died before any new token was stored; no events written
        let cals2 = db.list_calendars(Some(&["a2".into()])).unwrap();
        assert_eq!(cals2.len(), 1);
        assert_eq!(cals2[0].sync_token.as_deref(), Some("OLD2"));
        assert!(all_events(&db, "a2").is_empty());
        let evs1 = all_events(&db, "a1");
        assert_eq!(evs1.len(), 1);
        assert_eq!(evs1[0].account_id, "a1");
        // a1's calendar kept its own sync token
        let cal = db.list_calendars(Some(&["a1".into()])).unwrap().remove(0);
        assert_eq!(cal.sync_token.as_deref(), Some("ST1"));
    }

    // ---- gap: flush_outbox order, retries, bookkeeping ----

    /// Multiple ops flush in seq order; each success is deleted from the
    /// queue; a failing op is marked failed with retry bookkeeping
    /// (retry_count bumped, error message carries the next delay) and stops
    /// the pass; later ops stay queued.
    #[tokio::test]
    async fn flush_outbox_order_and_failure_bookkeeping() {
        let db = seeded();
        let fake = Fake { fail_deletes_left: std::sync::atomic::AtomicUsize::new(1), ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));

        db.enqueue("a1", "event", "e1", "insert", "k1", Some(r#"{"calendarId":"primary","summary":"A"}"#), None, 0).unwrap();
        db.enqueue("a1", "event", "e2", "delete", "k2", Some(r#"{"calendarId":"primary"}"#), None, 0).unwrap();
        db.enqueue("a1", "event", "e3", "delete", "k3", Some(r#"{"calendarId":"primary"}"#), None, 0).unwrap();

        let err = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap_err();
        assert!(matches!(err, GoogleError::Api { status: 500, .. }));

        // op 1 succeeded and left the queue; op 2 failed with bookkeeping;
        // op 3 was never attempted
        let calls = fake.calls();
        assert_eq!(calls, vec!["upsert".to_string(), "delete:e2".to_string()]);
        // The failed op is gated by its backoff, so only the untouched later op
        // is offered again; the failed row stays in the queue either way.
        let pending = db.pending_ops("a1").unwrap();
        assert_eq!(pending.len(), 1, "later op stays queued while e2 backs off: {pending:?}");
        assert_eq!(pending[0].2, "e3");
        // failed op: state=failed, retry_count bumped, retry bookkeeping present
        let (state, retry_count, retry_after, error): (String, i64, Option<String>, Option<String>) = db
            .conn()
            .query_row(
                "SELECT state, retry_count, retry_after, error FROM sync_queue WHERE entity_id='e2'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(state, "failed");
        assert_eq!(retry_count, 1);
        // `retry_after` is an absolute instant ~10 s out (the ladder step for a
        // plain failure), stored as RFC 3339 so `pending_ops` can compare it.
        let ra = retry_after.expect("retry_after recorded");
        let when = chrono::DateTime::parse_from_rfc3339(&ra).expect("rfc3339");
        let delta = when.timestamp() - Utc::now().timestamp();
        assert!((9..=11).contains(&delta), "ladder step ~10s recorded, got {delta}s");
        let err_msg = error.unwrap();
        assert!(err_msg.contains("boom"), "{err_msg}");
        assert!(err_msg.contains("retry in"), "{err_msg}");
        // the error message names the ladder step for attempt 0 (10 s);
        // a 429 Retry-After is substituted at the scheduler via next_delay
        assert!(err_msg.contains("10s"), "{err_msg}");
    }

    /// A 429 failing op records the server's Retry-After (not the ladder) in
    /// the queue row's `retry_after`, and `next_delay` prefers it too.
    #[tokio::test]
    async fn flush_outbox_429_records_retry_after() {
        let db = seeded();
        let fake = Fake { fail_deletes_429: true, ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        db.enqueue("a1", "event", "e2", "delete", "k2", Some(r#"{"calendarId":"primary"}"#), None, 0).unwrap();

        let err = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap_err();
        assert_eq!(err.retry_in(), Some(7));

        let (retry_count, retry_after, error): (i64, Option<String>, Option<String>) = db
            .conn()
            .query_row(
                "SELECT retry_count, retry_after, error FROM sync_queue WHERE entity_id='e2'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(retry_count, 1);
        // bookkeeping: the queue row carries the server's Retry-After (~7 s out
        // as an absolute instant), not the 10 s ladder step
        let ra = retry_after.expect("retry_after recorded");
        let when = chrono::DateTime::parse_from_rfc3339(&ra).expect("rfc3339");
        let delta = when.timestamp() - Utc::now().timestamp();
        assert!((6..=8).contains(&delta), "Retry-After ~7s recorded, got {delta}s");
        let err_msg = error.unwrap();
        assert!(err_msg.contains("7s"), "{err_msg}"); // Retry-After beats the 10s ladder step
    }

    /// A retried failed op is picked up again on the next flush; on success it
    /// leaves the queue (retry_count keeps counting attempts).
    #[tokio::test]
    async fn flush_outbox_failed_op_is_retried_on_next_flush() {
        let db = seeded();
        let fake = Fake { fail_deletes_left: std::sync::atomic::AtomicUsize::new(1), ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        db.enqueue("a1", "event", "e2", "delete", "k2", Some(r#"{"calendarId":"primary"}"#), None, 0).unwrap();

        // first flush fails (retry_count → 1) and the op is gated by its backoff
        engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap_err();
        assert!(db.pending_ops("a1").unwrap().is_empty(), "backoff gates the retry");
        // once the backoff elapsed the failed op is picked up again and succeeds
        db.conn()
            .execute(
                "UPDATE sync_queue SET retry_after=?2 WHERE entity_id='e2'",
                rusqlite::params!["e2", (Utc::now() - chrono::Duration::seconds(1)).to_rfc3339()],
            )
            .unwrap();
        let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
        assert_eq!(done, 1);
        assert!(db.pending_ops("a1").unwrap().is_empty());
        assert_eq!(fake.calls(), vec!["delete:e2".to_string(), "delete:e2".to_string()]);
    }

    // ---- gap: remove_account with refresh token → revoke ----

    /// remove_account revokes the refresh token at Google (via the fake),
    /// reports discarded ops, wipes cursors, tokens/rows cascade.
    #[tokio::test]
    async fn remove_account_with_refresh_token_calls_revoke_and_clears_rows() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", Some("ST1"))).unwrap();
        db.upsert_event(&event_row("ev-1", "a1", "cal-a1-0", "Local")).unwrap();
        db.enqueue("a1", "event", "ev-1", "insert", "k1", Some("{}"), None, 0).unwrap();
        db.set_setting("last_sync:a1", "2026-12-15T10:00:00+00:00").unwrap();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);

        // the refresh token goes to the revoke endpoint
        let t = tokens("a", Some("r-secret"));
        let discarded = engine.remove_account("a1", &t).await.unwrap();
        assert_eq!(discarded, 1);
        assert_eq!(fake.revoked(), vec!["r-secret".to_string()]);

        // rows and cursors are gone; the queue is empty
        assert!(db.list_accounts().unwrap().is_empty());
        assert!(db.list_calendars(Some(&["a1".into()])).unwrap().is_empty());
        assert!(all_events(&db, "a1").is_empty());
        assert!(db.pending_ops("a1").unwrap().is_empty());
        assert_eq!(db.setting("last_sync:a1").unwrap().as_deref(), Some(""));

        // no refresh token → no revoke call, rows still cleared
        db.upsert_account(&account_row("a2", "two@e.c")).unwrap();
        let discarded = engine.remove_account("a2", &tokens("a", None)).await.unwrap();
        assert_eq!(discarded, 0);
        assert!(fake.revoked().len() == 1, "revoke must not fire without a refresh token");
    }

}
