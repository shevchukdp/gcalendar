//! Per-account sync: outbox flush, incremental pull, cursors, conflicts,
//! retry/backoff (spec §5.6). Serial per account/calendar; bounded
//! concurrency across accounts.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use gcalendar_db::Db;
use gcalendar_google::auth::OAuthTokens;
use gcalendar_google::client::{GoogleApi, GoogleError, PullOutcome};
use gcalendar_google::dto::SendUpdates;
use gcalendar_core::models::Conference;

pub fn de<E: std::fmt::Display>(e: E) -> GoogleError {
    GoogleError::Auth(e.to_string())
}

pub const POLL_INTERVAL_SECS: u64 = 180;
pub const PULL_THROTTLE_SECS: u64 = 15;
/// Exponential backoff ladder, reused from the reference baseline.
pub const BACKOFF: [u64; 5] = [10, 30, 120, 600, 1800];
/// Sync-owned settings-kv key prefix for the per-calendar best-effort push
/// state (backoff instant + last error), keyed by local calendar id — same
/// convention as `last_sync:<account_id>`. Value: JSON
/// `{"notBefore": <rfc3339>, "error": <msg>}`; the empty string clears it.
const CAL_PUSH_STATE_PREFIX: &str = "cal_defaults_push:";

pub fn backoff_secs(attempt: usize) -> u64 {
    BACKOFF[attempt.min(BACKOFF.len() - 1)]
}

/// Seconds before the next attempt: a server `Retry-After` wins over the
/// exponential ladder (spec §5.6 “honoring Retry-After/429”).
pub fn next_delay(attempt: usize, err: &GoogleError) -> u64 {
    err.retry_in().unwrap_or_else(|| backoff_secs(attempt))
}

// ---------- B9: guest-safe `sendUpdates` for event update/delete ----------
//
// Google Calendar v3 accepts a `sendUpdates` query param on events.update and
// events.delete (`all` | `externalOnly` | `none`). The PINNED decision rule
// below is the whole feature: it decides per op whether the param is sent and
// with which value. `None` (the function result) means the param is OMITTED
// and Google's own default applies.

/// The explicit per-op user choice as carried on the outbox op payload
/// (field `sendUpdates`, value = one of the Google wire strings — see
/// [`SendUpdates::from_wire`]). Written by the future editor picker; today no
/// producer sets it, so the default rule alone applies. Absent, malformed or
/// unknown values are ignored (fall back to the default rule), never errors.
fn explicit_send_updates(payload: &serde_json::Value) -> Option<SendUpdates> {
    payload
        .get("sendUpdates")
        .and_then(|v| v.as_str())
        .and_then(SendUpdates::from_wire)
}

/// PINNED guest-safe decision rule (B9). Pure — every input is a plain bool
/// resolved by the caller from the stored rows.
///
/// Inputs:
/// - `is_owner_calendar`: the owning calendar's `access_role == "owner"`
///   (stored per calendar; `None`/missing counts as NOT owner).
/// - `is_organizer`: the event's `organizer` email equals the flushing
///   account's email. An event row with NO organizer (locally created rows)
///   counts as organizer — the user created it on their own calendar.
/// - `has_attendees`: the stored event has a non-empty attendee list.
/// - `explicit`: the op payload's `sendUpdates` choice, if any.
///
/// Rule, in order:
/// 1. No attendees → `None` (param omitted). Nothing to notify.
/// 2. Non-owner calendar (`reader`/`freeBusyReader`/`writer`-not-`owner`) →
///    `None`, ALWAYS — guest-safe and absolute; an explicit choice cannot
///    lift this gate (readers cannot write at all; writer-but-not-owner is
///    treated like a guest).
/// 3. User IS the organizer → `explicit.unwrap_or(All)` — the default is
///    `all`, and an explicit user choice is honored verbatim over it.
/// 4. Owner calendar but user is NOT the organizer (a guest editing on their
///    own calendar) → default `None` (omitted). The explicit choice can only
///    ever DOWNGRADE, never upgrade a guest: `All` is refused (→ `None`),
///    `ExternalOnly` is honored (the only non-default send a guest may ask
///    for — the All→ExternalOnly downgrade), `none` equals the default.
///    Deletes follow the same rule (deleting a guest-owned event → `None`).
///
/// Follow-up (noted, out of scope here): update ops touching only fields
/// guests never see (e.g. personal reminders) could downgrade `All` → `None`
/// for organizers; the rule above intentionally does not inspect the payload.
pub fn send_updates_decision(
    is_owner_calendar: bool,
    is_organizer: bool,
    has_attendees: bool,
    explicit: Option<SendUpdates>,
) -> Option<SendUpdates> {
    if !has_attendees {
        return None;
    }
    if !is_owner_calendar {
        return None;
    }
    if is_organizer {
        return Some(explicit.unwrap_or(SendUpdates::All));
    }
    match explicit {
        Some(SendUpdates::ExternalOnly) => Some(SendUpdates::ExternalOnly),
        _ => None,
    }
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

/// 0.17.0 isolation contract: auth-class errors keep propagating out of
/// `pull_once` — the account-level refresh/Reauth machinery in
/// `pull_account` depends on them. Every other error is a per-calendar /
/// per-task-list failure that the pass records and continues past.
fn is_auth_error(e: &GoogleError) -> bool {
    matches!(e, GoogleError::Api { status: 401, .. } | GoogleError::Reauth(_) | GoogleError::Auth(_))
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

    /// Resolve the B9 `sendUpdates` choice for one event update/delete op and
    /// run it through [`send_updates_decision`]. Row resolution:
    /// - event row by local id, falling back to the external id (the tauri
    ///   delete op queues the external id); a missing row (tombstoned / not
    ///   yet linked) cannot establish organizer or attendees → `None`
    ///   (omitted — guest-safe);
    /// - `is_organizer`: stored `organizer` equals the flushing account's
    ///   email (ASCII case-insensitive); organizer-less local rows count as
    ///   organizer;
    /// - `has_attendees`: non-empty stored attendee list (unparseable → false);
    /// - `is_owner_calendar`: the event's calendar `access_role == "owner"`
    ///   (missing calendar row → not owner).
    fn send_updates_for_op(
        &self,
        account_id: &str,
        entity_id: &str,
        payload: &serde_json::Value,
    ) -> Result<Option<SendUpdates>, GoogleError> {
        let row: Option<(Option<String>, Option<String>, String)> = self
            .db
            .conn()
            .query_row(
                "SELECT attendee_json, organizer, calendar_id FROM events \
                 WHERE (id=?1 OR external_id=?1) AND account_id=?2 \
                 ORDER BY (id=?1) DESC LIMIT 1",
                rusqlite::params![entity_id, account_id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .ok();
        let Some((attendee_json, organizer, calendar_id)) = row else {
            return Ok(None);
        };
        let has_attendees = attendee_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(s).ok())
            .is_some_and(|v| !v.is_empty());
        let account_email = self
            .db
            .list_accounts()?
            .into_iter()
            .find(|a| a.id == account_id)
            .map(|a| a.account_email);
        let is_organizer = match (organizer.as_deref(), account_email.as_deref()) {
            (Some(o), Some(m)) => o.eq_ignore_ascii_case(m),
            // no stored organizer (locally created row) → the user's own event
            (None, _) => true,
            // account row gone → cannot prove ownership → guest-safe
            (Some(_), None) => false,
        };
        let is_owner_calendar = self
            .db
            .calendar_access_role(&calendar_id)?
            .as_deref()
            == Some("owner");
        Ok(send_updates_decision(
            is_owner_calendar,
            is_organizer,
            has_attendees,
            explicit_send_updates(payload),
        ))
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
                    // Tombstone guard: if the local event was deleted before the flush
                    // ran, discard the create op without calling Google so a
                    // delete-before-first-flush never produces a Google event that
                    // must then be deleted.
                    let deleted_at: Option<String> = eng
                        .db
                        .conn()
                        .query_row(
                            "SELECT deleted_at FROM events WHERE id=?1",
                            rusqlite::params![entity_id],
                            |r| r.get::<_, Option<String>>(0),
                        )
                        .ok()
                        .flatten();
                    if deleted_at.is_some() {
                        // Local row deleted → skip the create, mark op as done
                        // (the caller's flush_outbox will complete the op)
                        return Ok(());
                    }
                    let cal = payload.get("calendarId").and_then(|v| v.as_str()).unwrap_or("primary");
                    let mut body = payload.clone();
                    if let Some(o) = body.as_object_mut() {
                        o.remove("calendarId");
                    }
                    let g = eng.client.event_upsert(t, cal, body, None, None).await?;
                    if let Some(ext) = g.id.clone() {
                        if let Some(mut e) = eng.db.list_events(Some(&[account_id.to_string()]), DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
                            .ok()
                            .and_then(|v| v.into_iter().find(|e| e.id == entity_id))
                        {
                            e.external_id = Some(ext);
                            // Map conference_data from Google create response to local conferences
                            if let Some(cd) = &g.conference_data {
                                e.conferences = cd.entry_points.iter().filter_map(|ep| {
                                    ep.uri.clone().map(|uri| Conference {
                                        name: ep.label.clone().or_else(|| ep.entry_point_type.clone()).unwrap_or_else(|| "Conference".into()),
                                        entry_point: uri,
                                    })
                                }).collect();
                            }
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
                        // B9: `sendUpdates` is a QUERY param, never a PATCH
                        // body field — strip the op-level control field.
                        o.remove("sendUpdates");
                    }
                    let send_updates = eng.send_updates_for_op(account_id, entity_id, payload)?;
                    eng.client
                        .event_upsert(t, cal, body, Some(entity_id), send_updates)
                        .await?;
                    Ok(())
                }
                ("event", "delete") => {
                    let cal = payload.get("calendarId").and_then(|v| v.as_str()).unwrap_or("primary");
                    let send_updates = eng.send_updates_for_op(account_id, entity_id, payload)?;
                    eng.client.event_delete(t, cal, entity_id, send_updates).await
                }
                ("event", "move") => {
                    let src = payload.get("calendarId").and_then(|v| v.as_str()).unwrap_or("primary");
                    let dst = payload.get("destination").and_then(|v| v.as_str()).unwrap_or(src);
                    eng.client.event_move(t, src, entity_id, dst).await?;
                    Ok(())
                }
                ("task", "delete") => {
                    let tl = payload.get("taskListId").and_then(|v| v.as_str()).unwrap_or("default");
                    eng.client.task_delete(t, tl, entity_id).await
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

    /// Proactive pre-sync refresh (spec §5.5): if the account's token is
    /// expired — or inside the 30 s early-refresh margin — run the *same*
    /// refresh grant the reactive 401 path uses (`refresh_once`, one
    /// implementation) and adopt the new tokens in place.
    ///
    /// Best-effort and strictly per-account. The return value drives the
    /// caller:
    /// - `Ok(true)`  — a refresh happened; `*tokens` now holds the fresh pair.
    /// - `Ok(false)` — no refresh was needed, or the refresh *failed*
    ///   transiently. On failure the caller must keep the old token and proceed
    ///   with the sync; the reactive 401 path (which reuses this same grant)
    ///   will recover if the old token really is dead. A proactive failure
    ///   therefore never blocks the cycle.
    /// - `Err(Reauth)` — the refresh token is dead. This is *not* swallowed:
    ///   `refresh_once` already marked the account `Reauth`, and the caller
    ///   should treat it exactly like the 401 path does (record the account as
    ///   needing reauth), so a dead grant is never papered over with an old
    ///   access token.
    ///
    /// Pinned current behavior: `OAuthTokens::is_expired` returns `true` for
    /// `expires_at == 0` ("unknown → refresh"). Tokens saved without a recorded
    /// expiry therefore refresh on every cycle rather than being trusted until
    /// the first 401.
    pub async fn maybe_refresh(
        &self,
        account_id: &str,
        tokens: &mut OAuthTokens,
        client_id: &str,
        client_secret: &str,
    ) -> Result<bool, GoogleError> {
        if !tokens.is_expired(Utc::now().timestamp()) {
            return Ok(false);
        }
        match self.refresh_once(account_id, tokens, client_id, client_secret).await {
            Ok(()) => Ok(true),
            // A dead refresh token must surface exactly as the 401 path does:
            // the account is flagged Reauth (done inside `refresh_once`) and the
            // error propagates so the caller stops using that account this pass.
            Err(GoogleError::Reauth(_)) => Err(GoogleError::Reauth("proactive refresh".into())),
            // Any other transient grant failure (network, 500, …) is swallowed:
            // keep the old token and let the sync run; a real 401 will refresh.
            Err(_) => Ok(false),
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

    /// Tick-start maintenance: drop conflict snapshots past their 30-day
    /// retention (spec §5.6). This is the *production caller* of
    /// `Db::prune_conflicts` — the Tauri/eframe shells invoke it once at the
    /// start of each sync cycle, before any account is flushed or pulled.
    ///
    /// Sweeping here (rather than letting reads filter) keeps `sync_conflicts`
    /// from growing without bound: the engine writes a new row on every LWW
    /// conflict, and nothing else removes the ones that outlive the TTL. The
    /// sweep is global (all accounts) because it runs once per cycle, before
    /// the per-account loop, and `prune_conflicts` is not account-scoped.
    pub fn prune_expired_conflicts(&self, now: DateTime<Utc>) -> Result<usize, GoogleError> {
        Ok(self.db.prune_conflicts(now)?)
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
        // Cycle start, best-effort (B8): push staged per-calendar default
        // reminders. Every failure except a dead grant (Reauth) is recorded in
        // the per-calendar push state and swallowed, so the pull below always
        // runs (a failed push does NOT block the rest of the cycle).
        if let Err(e @ GoogleError::Reauth(_)) =
            self.push_staged_calendar_default_reminders(account_id, tokens, client_id, client_secret).await
        {
            // refresh_once already flagged the account; a dead grant surfaces
            // here exactly as the pull's own 401 path would surface it.
            return Err(e);
        }
        match self.pull_once(tokens, account_id).await {
            Ok(summary) => Ok(AccountSyncState {
                account_id: account_id.to_string(),
                last_sync: Some(Utc::now()),
                attempt: 0,
                last_error: if summary.is_empty() { None } else { Some(summary) },
            }),
            Err(GoogleError::Api { status: 401, .. }) => {
                // one refresh per pass, other accounts unaffected
                self.refresh_once(account_id, tokens, client_id, client_secret).await?;
                let summary = self.pull_once(tokens, account_id).await?;
                Ok(AccountSyncState {
                    account_id: account_id.to_string(),
                    last_sync: Some(Utc::now()),
                    attempt: 0,
                    last_error: if summary.is_empty() { None } else { Some(summary) },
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
    ///
    /// Isolation contract (0.17.0): a failure on ONE calendar (or in the
    /// tasks section) never aborts the rest of the account — it is recorded
    /// in the returned string (failures joined with "; ", "" when clean)
    /// and the pass continues. Auth-class errors are the exception: they
    /// keep propagating exactly as before, because the account-level
    /// refresh/Reauth machinery in `pull_account` depends on them.
    async fn pull_once(&self, t: &mut OAuthTokens, account_id: &str) -> Result<String, GoogleError> {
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
                    // D33: description/color are local-only — calendarList
                    // carries neither and nothing pushes them back, so keep
                    // the owner's edits instead of resetting them to None on
                    // every pull (same preservation idea as id/sync_token).
                    cal.description = old.description;
                    cal.color_id = old.color_id;
                }
            }
            self.db.upsert_calendar(&cal)?;
            // B9: store the calendarList accessRole (owner/writer/reader/
            // freeBusyReader) — the guest-safe sendUpdates gate reads it.
            self.db
                .set_calendar_access_role(&cal.id, it.access_role.as_deref())?;
            // B8: store the pulled per-calendar default reminders (timed +
            // all-day) into the existing columns. These are the LAST-PULLED
            // values the push direction compares against; a field missing on
            // the wire maps to `[]`.
            let defaults = gcalendar_google::reminders_from_wire(&it.default_reminders);
            let all_day = gcalendar_google::reminders_from_wire(&it.all_day_default_reminders);
            self.db.set_calendar_default_reminders(&cal.id, &defaults, &all_day)?;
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
        // 0.17.0 isolation: per-calendar / per-task-list failures are
        // collected here instead of aborting the whole account pass; the
        // joined summary rides out as `AccountSyncState::last_error`.
        let mut failures: Vec<String> = Vec::new();
        for cal in selected {
            let Some(ext) = cal.external_id.clone() else {
                // A local calendar whose remote insert has not landed yet:
                // nothing exists on the remote to pull (a GET on the local
                // id would 404), and the push direction creates it.
                continue;
            };
            match self.client.events_list(t, &ext, cal.sync_token.as_deref()).await {
                Err(e) if is_auth_error(&e) => return Err(e),
                Err(e) => {
                    eprintln!("gcalendar: pull failed for calendar {}: {e}", ext);
                    let msg = format!("calendar {ext}: {e}");
                    failures.push(msg.clone());
                    // 0.19.0: durable record — the sidebar chip surfaces it
                    // until this calendar succeeds again.
                    let _ =
                        self.db.record_sync_issue(account_id, "calendar", &cal.id, &msg, Utc::now());
                    continue;
                }
                Ok(outcome) => match outcome {
                    PullOutcome::Gone => {
                        self.db.set_calendar_sync_token(&cal.id, None)?;
                        match self.client.events_list(t, &ext, None).await {
                            // Even the cursor-less full resync cannot find the
                            // calendar: it is gone on the remote (deleted or
                            // suspended). Drop the local row — its events and
                            // outbox ops with it — so it 404s no more, and keep
                            // syncing the rest of the account's calendars. One
                            // dead calendar used to abort the whole pull and
                            // hide every other calendar's events. (This arm must
                            // come BEFORE `Ok(full)` or the catch-all would
                            // swallow the Gone outcome.)
                            Ok(PullOutcome::Gone) => {
                                self.db.remove_calendar(&cal.id)?;
                                // the calendar is gone on the remote — any
                                // durable failure record for it is stale
                                let _ = self.db.clear_sync_issue(account_id, "calendar", &cal.id);
                            }
                            Ok(full) => {
                                // the resync hands out a fresh cursor — store it,
                                // or the calendar would full-re-pull on every pass
                                if let Some(tok) = sync_token_of(&full) {
                                    self.db.set_calendar_sync_token(&cal.id, Some(tok))?;
                                }
                                self.apply_events(account_id, &cal.id, full, prev_sync);
                                let _ = self.db.clear_sync_issue(account_id, "calendar", &cal.id);
                            }
                            Err(e) if is_auth_error(&e) => return Err(e),
                            Err(e) => {
                                eprintln!("gcalendar: pull failed for calendar {}: {e}", ext);
                                let msg = format!("calendar {ext}: {e}");
                                failures.push(msg.clone());
                                let _ = self.db.record_sync_issue(
                                    account_id, "calendar", &cal.id, &msg, Utc::now(),
                                );
                                continue;
                            }
                        }
                    }
                    other => {
                        if let Some(tok) = sync_token_of(&other) {
                            self.db.set_calendar_sync_token(&cal.id, Some(tok))?;
                        }
                        self.apply_events(account_id, &cal.id, other, prev_sync);
                        let _ = self.db.clear_sync_issue(account_id, "calendar", &cal.id);
                    }
                },
            }
            // 0.35.0 (P35): free/busy display — calendars with the
            // freeBusyReader access role get their busy intervals pulled
            // from POST /freeBusy (window: now → now + 7 days, UTC) and
            // stored in the settings kv under `busy:<cal.id>` as JSON
            // [["ISO","ISO"], …]. Failure isolation mirrors events_list:
            // auth errors propagate, others record an issue and continue.
            let role = self
                .db
                .calendar_access_role(&cal.id)
                .ok()
                .flatten()
                .unwrap_or_default();
            if role == "freeBusyReader" {
                let now = Utc::now();
                let max = now + chrono::Duration::days(7);
                match self.client.free_busy(t, &ext, now, max).await {
                    Ok(busy) => {
                        let payload: Vec<(String, String)> = busy
                            .iter()
                            .map(|(s, e)| (s.to_rfc3339(), e.to_rfc3339()))
                            .collect();
                        let json = serde_json::json!(payload).to_string();
                        let _ = self.db.set_setting(&format!("busy:{}", cal.id), &json);
                    }
                    Err(e) if is_auth_error(&e) => return Err(e),
                    Err(e) => {
                        eprintln!("gcalendar: freeBusy failed for calendar {}: {e}", ext);
                        let msg = format!("calendar {ext} freeBusy: {e}");
                        failures.push(msg.clone());
                        let _ = self.db.record_sync_issue(
                            account_id, "calendar", &cal.id, &msg, Utc::now(),
                        );
                    }
                }
            }
        }

        // tasks — isolated exactly like the calendar loop above: a Tasks-API
        // hiccup must not undo the calendars that already applied. The task
        // list upserts happen per list, so a `task_lists` failure skips the
        // whole section; a per-list failure skips only that list.
        let lists = match self.client.task_lists(t).await {
            Ok(lists) => {
                let _ = self.db.clear_sync_issue(account_id, "tasks", "tasks");
                lists
            }
            Err(e) if is_auth_error(&e) => return Err(e),
            Err(e) => {
                eprintln!("gcalendar: pull failed for tasks: {e}");
                let msg = format!("tasks: {e}");
                failures.push(msg.clone());
                let _ = self.db.record_sync_issue(account_id, "tasks", "tasks", &msg, Utc::now());
                Vec::new()
            }
        };
        for (i, tl) in lists.iter().enumerate() {
            let local_id = format!("tl-{account_id}-{i}");
            let list = gcalendar_google::map_task_list(tl, account_id, &local_id);
            self.db.upsert_task_list(&list)?;
            let tasks = match self.client.tasks(t, &tl.id).await {
                Ok(tasks) => {
                    let _ = self.db.clear_sync_issue(account_id, "task_list", &tl.id);
                    tasks
                }
                Err(e) if is_auth_error(&e) => return Err(e),
                Err(e) => {
                    eprintln!("gcalendar: pull failed for task list {}: {e}", tl.id);
                    let msg = format!("tasks list {id}: {e}", id = tl.id);
                    failures.push(msg.clone());
                    let _ = self.db.record_sync_issue(
                        account_id, "task_list", &tl.id, &msg, Utc::now(),
                    );
                    continue;
                }
            };
            for (j, gt) in tasks.iter().enumerate() {
                let local_task_id = format!("task-{account_id}-{i}-{j}");
                let task = gcalendar_google::map_task(gt, account_id, &list.id, &local_task_id);
                // pending local op wins over remote snapshot for LWW
                // 0.37.0: a queued delete op carries the Google task id as its
                // entity_id, so the pending guard must also match external_id.
                // Without the second arm a tombstoned task would be resurrected
                // by the next pull before the delete op flushed.
                let has_pending = self.db.has_pending_op(account_id, "task", &task.id)?
                    || task
                        .external_id
                        .as_deref()
                        .is_some_and(|ext| self.db.has_pending_op(account_id, "task", ext).unwrap_or(false));
                if !has_pending {
                    self.db.upsert_task(&task)?;
                }
            }
        }
        // Advance the per-account LWW cursor after the pass: isolated
        // failures ride out via the returned summary (0.17.0), and each
        // calendar's own sync token governs its next incremental pull.
        let now = Utc::now();
        self.db.set_setting(&format!("last_sync:{account_id}"), &now.to_rfc3339())?;
        Ok(failures.join("; "))
    }

    // ---------- push: per-calendar default reminders (B8, best-effort) ----------

    /// Best-effort push of staged per-calendar default reminders.
    ///
    /// Trigger condition (pinned): for every calendar staged via
    /// `Db::stage_calendar_default_reminders` (the calendar-reminders modal's
    /// write path) whose staged `defaultReminders`/`allDayDefaultReminders`
    /// DIFFER from the last-pulled values in the db columns, exactly ONE
    /// `PATCH /calendars/{external_id}` is issued — body carries only the two
    /// reminder fields, `If-Match` set from the calendar row's stored `etag`
    /// when it has one. Staged values equal to the last-pulled ones clear the
    /// marker with zero PATCHes (nothing to push).
    ///
    /// Error handling reuses the engine's existing machinery (no new backoff):
    /// 401 → `refresh_once`, then a single retry — the exact event-op shape;
    /// 429 and every other failure → the next delay from the existing
    /// `next_delay` (server `Retry-After` wins over the ladder) is stamped
    /// into the sync-owned `cal_defaults_push:<id>` kv record together with
    /// the error string (the durable "log"; this crate has no logger) and the
    /// push is retried on a LATER cycle once that instant has passed. A 410
    /// Gone mirrors the event-pull `PullOutcome::Gone` path: the calendar's
    /// sync cursor is dropped so the pull in this same cycle full-resyncs it,
    /// and the staged edit is dropped with it (the remote state won).
    ///
    /// Best-effort contract: a failed push NEVER blocks the rest of the cycle —
    /// failures are recorded and swallowed. Only a dead grant (`Reauth`,
    /// already marked on the account by `refresh_once`) propagates, because
    /// this account's pull would fail identically.
    pub async fn push_staged_calendar_default_reminders(
        &self,
        account_id: &str,
        tokens: &mut OAuthTokens,
        client_id: &str,
        client_secret: &str,
    ) -> Result<usize, GoogleError> {
        let staged = self.db.staged_calendar_default_reminders()?;
        let mut pushed = 0;
        for (cal_id, defaults, all_day) in staged {
            // The stored row supplies identity, etag and the last-pulled
            // values to compare against.
            let Some((stored_defaults, stored_all_day)) = self.db.calendar_default_reminders(&cal_id)?
            else {
                // The calendar row is gone (removed or soft-deleted): the
                // staged edit can never be pushed — drop the marker
                // (self-healing; the scan must not grow forever).
                self.clear_push_state(&cal_id);
                self.db.clear_staged_calendar_default_reminders(&cal_id)?;
                continue;
            };
            let Some(cal) = self
                .db
                .list_calendars(Some(&[account_id.to_string()]))?
                .into_iter()
                .find(|c| c.id == cal_id)
            else {
                // Another account owns this calendar; its own cycle pushes it.
                continue;
            };
            // Backoff gate: a prior failure stamped `notBefore`; skip until it
            // has passed (the next delay came from the existing ladder).
            if !self.push_backoff_elapsed(&cal_id) {
                continue;
            }
            // Trigger: staged values must differ from the last-pulled ones.
            if defaults == stored_defaults && all_day == stored_all_day {
                self.clear_push_state(&cal_id);
                self.db.clear_staged_calendar_default_reminders(&cal_id)?;
                continue;
            }
            // PATCH body = only the CHANGED fields. A field changed to empty
            // is still included (an explicit `[]` clears the remote defaults);
            // an unchanged field is omitted so the patch stays minimal.
            let mut body = serde_json::Map::new();
            if defaults != stored_defaults {
                body.insert(
                    "defaultReminders".into(),
                    serde_json::to_value(gcalendar_google::reminders_to_wire(&defaults))
                        .map_err(de)?,
                );
            }
            if all_day != stored_all_day {
                body.insert(
                    "allDayDefaultReminders".into(),
                    serde_json::to_value(gcalendar_google::reminders_to_wire(&all_day))
                        .map_err(de)?,
                );
            }
            let payload = serde_json::Value::Object(body);
            let ext = cal.external_id.clone().unwrap_or_else(|| cal.id.clone());
            match self
                .client
                .calendar_patch(tokens, &ext, payload.clone(), cal.etag.as_deref())
                .await
            {
                Ok(()) => {
                    self.clear_push_state(&cal_id);
                    self.db.clear_staged_calendar_default_reminders(&cal_id)?;
                    pushed += 1;
                }
                Err(GoogleError::Api { status: 401, .. }) => {
                    // one refresh per pass, then a single retry (event-op shape)
                    match self.refresh_once(account_id, tokens, client_id, client_secret).await {
                        Ok(()) => {
                            match self
                                .client
                                .calendar_patch(tokens, &ext, payload.clone(), cal.etag.as_deref())
                                .await
                            {
                                Ok(()) => {
                                    self.clear_push_state(&cal_id);
                                    self.db.clear_staged_calendar_default_reminders(&cal_id)?;
                                    pushed += 1;
                                }
                                Err(e) => self.stamp_push_failure(&cal_id, &e)?,
                            }
                        }
                        // A transient grant failure is swallowed: the reactive
                        // 401 path of the pull can still recover on the old
                        // token (same contract as `maybe_refresh`).
                        Err(GoogleError::Reauth(m)) => return Err(GoogleError::Reauth(m)),
                        Err(e) => self.stamp_push_failure(&cal_id, &e)?,
                    }
                }
                Err(GoogleError::Api { status: 410, .. }) => {
                    // Mirror the event-pull 410: drop the cursor so the pull
                    // in this cycle full-resyncs the calendar. The staged edit
                    // is dropped too — the remote state won.
                    self.db.set_calendar_sync_token(&cal.id, None)?;
                    self.clear_push_state(&cal_id);
                    self.db.clear_staged_calendar_default_reminders(&cal_id)?;
                }
                Err(e) => self.stamp_push_failure(&cal_id, &e)?,
            }
        }
        Ok(pushed)
    }

    /// Whether the per-calendar push backoff (`notBefore`) has elapsed (or no
    /// failure was ever recorded).
    fn push_backoff_elapsed(&self, calendar_id: &str) -> bool {
        match self.push_state(calendar_id) {
            Some((not_before, _)) => Utc::now() >= not_before,
            None => true,
        }
    }

    /// `(not_before, last_error)` from the sync-owned push-state record, if
    /// any. Also the test-facing view of the best-effort "log".
    fn push_state(&self, calendar_id: &str) -> Option<(DateTime<Utc>, String)> {
        let raw = self
            .db
            .setting(&format!("{CAL_PUSH_STATE_PREFIX}{calendar_id}"))
            .ok()??;
        let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
        let not_before = v.get("notBefore").and_then(|s| s.as_str()).map(parse_rfc3339_utc)?;
        let error = v.get("error").and_then(|s| s.as_str()).unwrap_or("").to_string();
        Some((not_before, error))
    }

    /// Record a best-effort failure: the next delay comes from the existing
    /// `next_delay` (server `Retry-After` wins over the ladder; attempt 0 —
    /// cycles are `POLL_INTERVAL_SECS` apart in production anyway), and the
    /// error string is kept as the durable log.
    fn stamp_push_failure(&self, calendar_id: &str, err: &GoogleError) -> Result<(), GoogleError> {
        let delay = next_delay(0, err);
        let record = serde_json::json!({
            "notBefore": (Utc::now() + chrono::Duration::seconds(delay as i64)).to_rfc3339(),
            "error": err.to_string(),
        });
        self.db
            .set_setting(&format!("{CAL_PUSH_STATE_PREFIX}{calendar_id}"), &record.to_string())?;
        Ok(())
    }

    fn clear_push_state(&self, calendar_id: &str) {
        let _ = self
            .db
            .set_setting(&format!("{CAL_PUSH_STATE_PREFIX}{calendar_id}"), "");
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

/// 0.12.0: the full-fidelity optional fields shared by every event op
/// payload (both shells' `update`/`insert` builders and the conflict
/// "restore local" re-push below). Built on the google crate's API DTOs
/// (`GAttendee` / `GConference` / `GEntryPoint`) so the wire shape stays
/// exactly what the flush deserializes responses into. Every field is
/// present only when the local row actually has data — no null noise, and
/// absent fields stay untouched on a Google PATCH:
/// - `recurrence`: RFC 5545 lines in Google's `recurrence` array —
///   `RRULE:` first, then `EXDATE:`, then `RDATE:`;
/// - `attendees`: the stored list; absent parts of an attendee are skipped
///   (`optional` only when true);
/// - `organizer`: the stored organizer email (email-only `GAttendee`);
/// - `conferenceData`: the stored entry points (`uri` + `label`; the entry
///   point type is not tracked locally, so it is left to Google);
/// - `visibility`: only when it deviates from Google's `default`.
pub fn append_event_full_fidelity(payload: &mut serde_json::Value, e: &gcalendar_core::models::Event) {
    let mut lines: Vec<String> = Vec::new();
    if let Some(rr) = e.rrule.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let body = rr
            .strip_prefix("RRULE:")
            .or_else(|| rr.strip_prefix("rrule:"))
            .unwrap_or(rr);
        lines.push(format!("RRULE:{body}"));
    }
    if !e.exdates.is_empty() {
        lines.push(format!("EXDATE:{}", e.exdates.join(",")));
    }
    if !e.rdates.is_empty() {
        lines.push(format!("RDATE:{}", e.rdates.join(",")));
    }
    if !lines.is_empty() {
        payload["recurrence"] = serde_json::json!(lines);
    }
    if !e.attendees.is_empty() {
        let attendees: Vec<gcalendar_google::dto::GAttendee> = e
            .attendees
            .iter()
            .map(|a| gcalendar_google::dto::GAttendee {
                email: a.email.clone(),
                display_name: a.display_name.clone(),
                response_status: a.response_status.clone(),
                optional: a.optional.then_some(true),
            })
            .collect();
        payload["attendees"] = serde_json::to_value(&attendees).expect("GAttendee serializes");
    }
    if let Some(org) = e.organizer.as_deref().filter(|s| !s.trim().is_empty()) {
        let organizer = gcalendar_google::dto::GAttendee {
            email: org.to_string(),
            display_name: None,
            response_status: None,
            optional: None,
        };
        payload["organizer"] = serde_json::to_value(&organizer).expect("GAttendee serializes");
    }
    if !e.conferences.is_empty() {
        let entries: Vec<gcalendar_google::dto::GEntryPoint> = e
            .conferences
            .iter()
            .map(|c| gcalendar_google::dto::GEntryPoint {
                entry_point_type: None,
                uri: Some(c.entry_point.clone()),
                label: Some(c.name.clone()),
            })
            .collect();
        let conference = gcalendar_google::dto::GConference {
            entry_points: entries,
        };
        payload["conferenceData"] =
            serde_json::to_value(&conference).expect("GConference serializes");
    }
    if e.visibility != gcalendar_core::models::Visibility::Default {
        payload["visibility"] = serde_json::to_value(e.visibility).expect("Visibility serializes");
    }
}

impl<'a, C: GoogleApi> SyncEngine<'a, C> {
    /// Google-shaped payload for the locally stored event, used as the
    /// conflict record's `local_json` so "restore local" can re-push it.
    /// 0.12.0: the same full-fidelity shape as a regular `update` op —
    /// recurrence lines, attendees, organizer, conference data and
    /// visibility ride along, so restoring a local copy of a recurring or
    /// guest-bearing event re-pushes the whole row, not just the basics.
    fn local_event_payload(&self, event_id: &str) -> serde_json::Value {
        // The row is materialized through the same read path the flush uses
        // (see the insert remap in `exec_op`), so the payload reuses the
        // shared full-fidelity mapping.
        let Some(e) = self
            .db
            .list_events(None, DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
            .ok()
            .and_then(|v| v.into_iter().find(|e| e.id == event_id))
        else {
            return serde_json::Value::Null;
        };
        // The op flushes with the Google calendar id (the calendar row's
        // external_id), never the local row id; a missing remote id falls
        // back to `primary` (the 0.9.0 behaviour, kept).
        let external = self
            .db
            .list_calendars(None)
            .ok()
            .into_iter()
            .flatten()
            .find(|c| c.id == e.calendar_id)
            .and_then(|c| c.external_id);
        let time = |d: &DateTime<Utc>, tz: Option<&str>, all_day: bool| {
            if all_day {
                serde_json::json!({"date": d.format("%Y-%m-%d").to_string()})
            } else {
                serde_json::json!({"dateTime": d.to_rfc3339(), "timeZone": tz})
            }
        };
        let mut payload = serde_json::json!({
            "calendarId": external.unwrap_or_else(|| "primary".to_string()),
            "summary": e.summary,
            "start": time(&e.start, e.start_timezone.as_deref(), e.all_day),
            "end": time(&e.end, e.end_timezone.as_deref(), e.all_day),
            "status": e.status,
            "colorId": e.color_id.map(|c| c.to_string()),
        });
        append_event_full_fidelity(&mut payload, &e);
        payload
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
    use gcalendar_google::dto::{GCalendarItem, GEvent, GOverride, GTask, GTaskList};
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
        /// calendar ids whose `events_list` answers Gone (the calendar is
        /// gone on the remote — the 404/410 shape), both cursor'd and full
        gone_cals: Vec<String>,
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
        /// calendarList entries serve these per-calendar default reminders (B8)
        cal_defaults: Vec<GOverride>,
        /// same, for all-day events (B8)
        cal_all_day_defaults: Vec<GOverride>,
        /// every successful `calendar_patch`: (calendar_id, payload, etag)
        patches: std::sync::Mutex<Vec<(String, serde_json::Value, Option<String>)>>,
        /// every `calendar_patch` attempt, successful or not
        patch_attempts: std::sync::atomic::AtomicUsize,
        /// `calendar_patch` fails with a 401 this many times, then succeeds
        fail_patches_401_left: std::sync::atomic::AtomicUsize,
        /// `calendar_patch` always fails with this status (0 = never fails)
        fail_patch_status: std::sync::atomic::AtomicUsize,
        /// how many times `refresh` was called
        refreshes: std::sync::atomic::AtomicUsize,
        /// `refresh` fails with `invalid_grant` (dead grant → Reauth)
        fail_refresh_reauth: bool,
        /// 0.17.0 isolation tests: these calendar ext ids fail `events_list`
        /// with a plain 500 (a dead shared calendar shape)
        fail_cal_events: Vec<String>,
        /// 0.17.0 isolation tests: `task_lists` fails with a plain 500
        fail_task_lists: bool,
        /// B9: every `sendUpdates` choice handed to `event_upsert`/`event_delete`,
        /// in call order (`None` = param omitted)
        su_seen: std::sync::Mutex<Vec<Option<SendUpdates>>>,
        /// B9: every `event_upsert` PATCH body, in call order
        upsert_bodies: std::sync::Mutex<Vec<serde_json::Value>>,
        /// 0.35.0 (P35): free/busy ranges served by `free_busy`
        busy: Vec<(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)>,
        /// 0.35.0 (P35): calendarList accessRole handed to `calendar_list`
        cal_access_role: Option<String>,
        /// 0.35.0 (P35): `free_busy` fails with a plain 500
        fail_free_busy: bool,
    }

    impl Default for Fake {
        fn default() -> Self {
            Fake {
                gone_on_second_pull: false,
                gone_cals: vec![],
                events: std::sync::Mutex::new(vec![]),
                next_sync_token: std::sync::Mutex::new(Some("ST1".into())),
                incremental_with_cursor: false,
                seen_sync_tokens: std::sync::Mutex::new(vec![]),
                calls: std::sync::Mutex::new(vec![]),
                revoked: std::sync::Mutex::new(vec![]),
                fail_deletes_left: std::sync::atomic::AtomicUsize::new(0),
                fail_deletes_429: false,
                cal_defaults: vec![],
                cal_all_day_defaults: vec![],
                patches: std::sync::Mutex::new(vec![]),
                patch_attempts: std::sync::atomic::AtomicUsize::new(0),
                fail_patches_401_left: std::sync::atomic::AtomicUsize::new(0),
                fail_patch_status: std::sync::atomic::AtomicUsize::new(0),
                refreshes: std::sync::atomic::AtomicUsize::new(0),
                fail_refresh_reauth: false,
                fail_cal_events: vec![],
                fail_task_lists: false,
                su_seen: std::sync::Mutex::new(vec![]),
                upsert_bodies: std::sync::Mutex::new(vec![]),
                busy: vec![],
                cal_access_role: Some("owner".into()),
                fail_free_busy: false,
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

        /// Successful `calendar_patch` calls: (calendar_id, payload, etag).
        fn patches(&self) -> Vec<(String, serde_json::Value, Option<String>)> {
            self.patches.lock().unwrap().clone()
        }

        /// B9: every `sendUpdates` choice the fake was handed (call order).
        fn su_seen(&self) -> Vec<Option<SendUpdates>> {
            self.su_seen.lock().unwrap().clone()
        }

        /// B9: every `event_upsert` body (call order).
        fn upsert_bodies(&self) -> Vec<serde_json::Value> {
            self.upsert_bodies.lock().unwrap().clone()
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
                    default_reminders: self.cal_defaults.clone(),
                    all_day_default_reminders: self.cal_all_day_defaults.clone(),
                    access_role: self.cal_access_role.clone(),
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
            if self.fail_cal_events.iter().any(|c| c == _cal) {
                return Err(GoogleError::Api { status: 500, message: "dead calendar".into(), retry_after: None });
            }
            if self.gone_cals.iter().any(|c| c == _cal) {
                return Ok(PullOutcome::Gone);
            }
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

        async fn free_busy(
            &self,
            _t: &OAuthTokens,
            _cal: &str,
            _min: chrono::DateTime<chrono::Utc>,
            _max: chrono::DateTime<chrono::Utc>,
        ) -> Result<
            Vec<(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)>,
            GoogleError,
        > {
            if self.fail_free_busy {
                return Err(GoogleError::Api {
                    status: 500,
                    message: "freeBusy down".into(),
                    retry_after: None,
                });
            }
            Ok(self.busy.clone())
        }

        async fn event_upsert(
            &self,
            _t: &OAuthTokens,
            _cal: &str,
            payload: serde_json::Value,
            id: Option<&str>,
            su: Option<SendUpdates>,
        ) -> Result<GEvent, GoogleError> {
            self.calls.lock().unwrap().push("upsert".into());
            self.su_seen.lock().unwrap().push(su);
            self.upsert_bodies.lock().unwrap().push(payload.clone());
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
            su: Option<SendUpdates>,
        ) -> Result<(), GoogleError> {
            self.calls.lock().unwrap().push(format!("delete:{id}"));
            self.su_seen.lock().unwrap().push(su);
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

        async fn calendar_patch(
            &self,
            _t: &OAuthTokens,
            calendar_id: &str,
            payload: serde_json::Value,
            etag: Option<&str>,
        ) -> Result<(), GoogleError> {
            self.patch_attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            // always-failing mode (status 0 = disabled)
            let status = self.fail_patch_status.load(std::sync::atomic::Ordering::SeqCst);
            if status > 0 {
                return Err(GoogleError::Api {
                    status: status as u16,
                    message: "patch boom".into(),
                    retry_after: if status == 429 { Some(7) } else { None },
                });
            }
            // transient 401s before success (the reactive refresh path)
            let left = self.fail_patches_401_left.load(std::sync::atomic::Ordering::SeqCst);
            if left > 0 {
                self.fail_patches_401_left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                return Err(GoogleError::Api { status: 401, message: "exp".into(), retry_after: None });
            }
            self.patches.lock().unwrap().push((
                calendar_id.to_string(),
                payload,
                etag.map(str::to_string),
            ));
            self.calls.lock().unwrap().push(format!("patch:{calendar_id}"));
            Ok(())
        }

        async fn task_lists(&self, _t: &OAuthTokens) -> Result<Vec<GTaskList>, GoogleError> {
            if self.fail_task_lists {
                return Err(GoogleError::Api { status: 500, message: "tasks down".into(), retry_after: None });
            }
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

        async fn task_delete(
            &self,
            _t: &OAuthTokens,
            list: &str,
            id: &str,
        ) -> Result<(), GoogleError> {
            self.calls.lock().unwrap().push(format!("task_delete:{}:{id}", list));
            Ok(())
        }

        async fn refresh(
            &self,
            _c: &str,
            _s: &str,
            rt: &str,
        ) -> Result<OAuthTokens, GoogleError> {
            self.refreshes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.fail_refresh_reauth {
                return Err(GoogleError::Reauth("invalid_grant".into()));
            }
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
            description: None,
            time_zone: None,
            color_id: None,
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
            description: None,
            time_zone: None,
            color_id: None,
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
    async fn pull_404_calendar_is_dropped_and_other_calendars_keep_syncing() {
        // A calendar that is gone on the remote (a suspended/deleted shared
        // calendar answers events.list with 404 → Gone, cursor'd and full
        // alike) used to abort the WHOLE account pull — so no events at all
        // were stored ("labels visible, no events"). Now: drop the dead row
        // and keep syncing the rest of the account.
        let db = seeded();
        db.upsert_calendar(&gcalendar_core::models::Calendar {
            id: "cal-a1-0".into(),
            account_id: "a1".into(),
            external_id: Some("primary".into()),
            summary: "Primary".into(),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary: true,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: Some("OLD".into()),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.upsert_calendar(&gcalendar_core::models::Calendar {
            id: "cal-a1-1".into(),
            account_id: "a1".into(),
            external_id: Some("gone-gcal".into()),
            summary: "Gone shared".into(),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary: false,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: Some("OLD2".into()),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        let fake = Fake { gone_cals: vec!["gone-gcal".into()], ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "a".into(), refresh_token: None, expires_at: 0 };
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let cals = db.list_calendars(Some(&["a1".into()])).unwrap();
        assert!(
            cals.iter().all(|c| c.id != "cal-a1-1"),
            "the gone calendar row must be dropped, got: {:?}",
            cals.iter().map(|c| c.id.as_str()).collect::<Vec<_>>()
        );
        // …but the live calendar's events were still pulled
        let evs = all_events(&db, "a1");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].summary, "Remote");
        assert_eq!(evs[0].calendar_id, "cal-a1-0");
    }

    #[tokio::test]
    async fn pull_skips_local_calendar_without_external_id() {
        // A locally created calendar whose remote insert has not landed yet
        // has no external id: pulling it would GET a local id and 404, so
        // the pull skips it (the push direction creates it on the remote).
        let db = seeded();
        db.upsert_calendar(&gcalendar_core::models::Calendar {
            id: "cal-a1-0".into(),
            account_id: "a1".into(),
            external_id: Some("primary".into()),
            summary: "Primary".into(),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary: true,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: Some("OLD".into()),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.upsert_calendar(&gcalendar_core::models::Calendar {
            id: "cal-a1-2".into(),
            account_id: "a1".into(),
            external_id: None,
            summary: "My local calendar".into(),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary: false,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Local,
            sync_token: None,
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "a".into(), refresh_token: None, expires_at: 0 };
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        // exactly one events_list call — for "primary" only; the local
        // calendar (no external id) was not queried and was not dropped
        assert_eq!(fake.seen(), vec![Some("OLD".into())]);
        let cals = db.list_calendars(Some(&["a1".into()])).unwrap();
        assert!(cals.iter().any(|c| c.id == "cal-a1-2"));
        assert_eq!(all_events(&db, "a1").len(), 1);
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
            async fn event_upsert(&self, t: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>, _: Option<SendUpdates>) -> Result<GEvent, GoogleError> {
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
            async fn event_delete(&self, _: &OAuthTokens, _: &str, _: &str, _: Option<SendUpdates>) -> Result<(), GoogleError> { Ok(()) }
            async fn event_move(&self, _: &OAuthTokens, _: &str, _: &str, _: &str) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn calendar_patch(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<(), GoogleError> { Ok(()) }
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

    #[tokio::test]
    async fn one_dead_calendar_does_not_hide_the_others() {
        let db = seeded();
        let mut dead = calendar_row("c-dead", "a1", None);
        dead.external_id = Some("dead@group.calendar.google.com".into());
        dead.is_primary = false;
        db.upsert_calendar(&dead).unwrap();
        let mut alive = calendar_row("c-alive", "a1", None);
        alive.external_id = Some("alive@group.calendar.google.com".into());
        alive.is_primary = false;
        db.upsert_calendar(&alive).unwrap();
        let fake = Fake {
            fail_cal_events: vec!["dead@group.calendar.google.com".into()],
            ..Default::default()
        };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let err = st.last_error.expect("partial failure surfaced in last_error");
        assert!(err.contains("dead@group.calendar.google.com"), "{err}");
        assert!(st.last_sync.is_some());
        // the healthy calendar's events still landed (Fake serves the default event)
        let evs = db
            .list_events(Some(&["a1".to_string()]), DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
            .unwrap();
        assert!(!evs.is_empty(), "healthy calendar's events must still land");
        // 0.19.0: the failure also left a durable record for the dead calendar
        let issues = db.list_sync_issues(None).unwrap();
        assert!(
            issues.iter().any(
                |i| i.scope == "calendar" && i.message.contains("dead@group.calendar.google.com")
            ),
            "{issues:?}"
        );
    }

    #[tokio::test]
    async fn tasks_failure_does_not_undo_applied_calendars() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("c1", "a1", None)).unwrap();
        let fake = Fake { fail_task_lists: true, ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let err = st.last_error.expect("tasks failure surfaced in last_error");
        assert!(err.contains("tasks"), "{err}");
        let evs = db
            .list_events(Some(&["a1".to_string()]), DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
            .unwrap();
        assert!(!evs.is_empty(), "calendars apply before the tasks section");
    }

    #[tokio::test]
    async fn sync_issue_cleared_when_the_failure_recovers() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("c1", "a1", None)).unwrap();
        let mut dead = calendar_row("c-dead", "a1", None);
        dead.external_id = Some("dead@group.calendar.google.com".into());
        dead.is_primary = false;
        db.upsert_calendar(&dead).unwrap();
        // pass 1: the dead calendar AND the tasks section both fail
        {
            let fake = Fake {
                fail_cal_events: vec!["dead@group.calendar.google.com".into()],
                fail_task_lists: true,
                ..Default::default()
            };
            let engine = SyncEngine::new(&db, &fake);
            let mut t = tokens("a", Some("r"));
            engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        }
        let issues = db.list_sync_issues(None).unwrap();
        assert_eq!(issues.len(), 2, "{issues:?}");
        // pass 2: a healthy fake clears both records; nothing else regresses
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(st.last_error.is_none(), "{:?}", st.last_error);
        assert!(db.list_sync_issues(None).unwrap().is_empty());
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
            async fn event_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>, _: Option<SendUpdates>) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn event_delete(&self, _: &OAuthTokens, _: &str, _: &str, _: Option<SendUpdates>) -> Result<(), GoogleError> { Ok(()) }
            async fn event_move(&self, _: &OAuthTokens, _: &str, _: &str, _: &str) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn calendar_patch(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<(), GoogleError> { Ok(()) }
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

    /// D33: a Google pull must not wipe the local-only calendar fields —
    /// calendarList carries neither description nor a consumed color, and
    /// nothing pushes them back, so the owner's edits survive the pull
    /// (same preservation idea as the stored id / sync cursor).
    #[tokio::test]
    async fn pull_keeps_local_calendar_description_and_color() {
        let db = seeded();
        let mut cal = calendar_row("cal-a1-0", "a1", None);
        cal.description = Some("Team sync notes".into());
        cal.color_id = Some(7);
        db.upsert_calendar(&cal).unwrap();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let cal = db.list_calendars(Some(&["a1".into()])).unwrap().remove(0);
        assert_eq!(cal.id, "cal-a1-0");
        assert_eq!(cal.description.as_deref(), Some("Team sync notes"));
        assert_eq!(cal.color_id, Some(7));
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
            async fn event_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>, _: Option<SendUpdates>) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn event_delete(&self, _: &OAuthTokens, _: &str, _: &str, _: Option<SendUpdates>) -> Result<(), GoogleError> { Ok(()) }
            async fn event_move(&self, _: &OAuthTokens, _: &str, _: &str, _: &str) -> Result<GEvent, GoogleError> { Ok(GEvent::default()) }
            async fn calendar_patch(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<(), GoogleError> { Ok(()) }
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

    // ---- tick start: conflict pruning (spec §5.6 30-day retention) ----

    /// The tick-start step deletes exactly the conflicts past their
    /// `expires_at` and leaves live ones in place. This is the engine-level
    /// test for the sweep the shells run once per cycle; the HTTP-level
    /// end-to-end version lives in `tests/conflict_prune.rs` (it cannot reach
    /// the DB through the mock Google, so it drives the same engine step
    /// directly against a real store).
    #[tokio::test]
    async fn prune_expired_conflicts_deletes_only_expired() {
        let db = seeded();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let now = Utc::now();
        let expired = gcalendar_core::policy::ConflictRecord {
            id: "cf-expired".into(),
            account_id: "a1".into(),
            entity: "event:g0".into(),
            reason: "both changed".into(),
            local_json: "{}".into(),
            remote_json: "{}".into(),
            created_at: now - chrono::Duration::days(31),
            expires_at: now - chrono::Duration::hours(1),
        };
        let live = gcalendar_core::policy::ConflictRecord {
            id: "cf-live".into(),
            account_id: "a1".into(),
            entity: "event:g1".into(),
            reason: "both changed".into(),
            local_json: "{}".into(),
            remote_json: "{}".into(),
            created_at: now - chrono::Duration::days(1),
            expires_at: now + chrono::Duration::days(29),
        };
        db.put_conflict(&expired).unwrap();
        db.put_conflict(&live).unwrap();
        assert_eq!(db.list_conflicts(Some("a1")).unwrap().len(), 2);

        let pruned = engine.prune_expired_conflicts(now).unwrap();
        assert_eq!(pruned, 1, "only the expired row is swept");
        let rest = db.list_conflicts(Some("a1")).unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].id, "cf-live");

        // idempotent: a second sweep with nothing expired removes nothing
        assert_eq!(engine.prune_expired_conflicts(now).unwrap(), 0);
        assert_eq!(db.list_conflicts(Some("a1")).unwrap().len(), 1);
    }

    // ---- tick start: proactive token refresh (spec §5.5) ----

    /// Records the call order — `"token:rt=<refresh>"` for the grant,
    /// `"api:<bearer>"` for every API call — so tests can assert the grant
    /// lands *before* the first API call of the sync and which token each
    /// call went out with.
    struct RefreshOrder {
        order: std::sync::Mutex<Vec<String>>,
        grant: FakeGrant,
    }

    #[derive(Clone, Copy)]
    enum FakeGrant {
        /// The grant succeeds and hands out a fresh access token.
        Fresh,
        /// The grant fails transiently (server 500) — must not block the sync.
        Transient,
        /// The grant fails with invalid_grant — the refresh token is dead.
        InvalidGrant,
    }

    impl RefreshOrder {
        fn new(grant: FakeGrant) -> Self {
            RefreshOrder { order: std::sync::Mutex::new(vec![]), grant }
        }

        fn order(&self) -> Vec<String> {
            self.order.lock().unwrap().clone()
        }
    }

    impl GoogleApi for RefreshOrder {
        async fn calendar_list(&self, t: &OAuthTokens, _: Option<&str>) -> Result<(Vec<GCalendarItem>, Option<String>), GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok((vec![], None))
        }
        async fn events_list(&self, t: &OAuthTokens, _: &str, _: Option<&str>) -> Result<PullOutcome, GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok(PullOutcome::Full { items: vec![], next_sync_token: None })
        }
        async fn event_upsert(&self, t: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>, _: Option<SendUpdates>) -> Result<GEvent, GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok(GEvent::default())
        }
        async fn event_delete(&self, t: &OAuthTokens, _: &str, _: &str, _: Option<SendUpdates>) -> Result<(), GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok(())
        }
        async fn event_move(&self, t: &OAuthTokens, _: &str, _: &str, _: &str) -> Result<GEvent, GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok(GEvent::default())
        }
        async fn calendar_patch(&self, t: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<(), GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok(())
        }
        async fn task_lists(&self, t: &OAuthTokens) -> Result<Vec<GTaskList>, GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok(vec![])
        }
        async fn tasks(&self, t: &OAuthTokens, _: &str) -> Result<Vec<GTask>, GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok(vec![])
        }
        async fn task_upsert(&self, t: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<GTask, GoogleError> {
            self.order.lock().unwrap().push(format!("api:{}", t.access_token));
            Ok(GTask::default())
        }
        async fn refresh(&self, _: &str, _: &str, rt: &str) -> Result<OAuthTokens, GoogleError> {
            self.order.lock().unwrap().push(format!("token:rt={rt}"));
            match self.grant {
                FakeGrant::Fresh => Ok(OAuthTokens {
                    access_token: format!("fresh-{rt}"),
                    refresh_token: Some(rt.into()),
                    expires_at: Utc::now().timestamp() + 3599,
                }),
                FakeGrant::Transient => Err(GoogleError::Api { status: 500, message: "grant down".into(), retry_after: None }),
                FakeGrant::InvalidGrant => Err(GoogleError::Reauth("invalid_grant".into())),
            }
        }
        async fn revoke(&self, _: &str) -> Result<(), GoogleError> {
            Ok(())
        }
    }

    fn status_of(db: &Db, id: &str) -> gcalendar_core::models::AccountStatus {
        db.list_accounts().unwrap().into_iter().find(|a| a.id == id).unwrap().status
    }

    /// Token near/past expiry → `maybe_refresh` performs the grant, adopts the
    /// new token in place, and reports it. The following pull then goes out on
    /// the *fresh* token — the grant strictly precedes the first API call.
    #[tokio::test]
    async fn proactive_refresh_adopts_token_before_any_api_call() {
        let db = seeded();
        let fake = RefreshOrder::new(FakeGrant::Fresh);
        let engine = SyncEngine::new(&db, &fake);
        let now = Utc::now().timestamp();
        let mut t = OAuthTokens { access_token: "old".into(), refresh_token: Some("r".into()), expires_at: now - 100 };

        let refreshed = engine.maybe_refresh("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(refreshed, "an expired token must be refreshed");
        assert_eq!(t.access_token, "fresh-r", "the granted token is adopted in place");
        assert_eq!(t.refresh_token.as_deref(), Some("r"));

        // the sync then runs on the adopted token, and the grant came first
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let order = fake.order();
        assert!(order.first().map(|s| s.starts_with("token:rt=r")).unwrap_or(false),
            "the grant must precede every API call: {order:?}");
        assert!(order.iter().skip(1).all(|c| c == "api:fresh-r"),
            "every API call must carry the fresh token: {order:?}");
    }

    /// Token still valid (beyond the 30 s early-refresh margin) → no grant is
    /// attempted and the tokens are untouched.
    #[tokio::test]
    async fn proactive_refresh_skips_a_fresh_token() {
        let db = seeded();
        let fake = RefreshOrder::new(FakeGrant::Fresh);
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "ok".into(), refresh_token: Some("r".into()), expires_at: Utc::now().timestamp() + 3600 };

        let refreshed = engine.maybe_refresh("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(!refreshed, "a token outside the 30 s margin must not be refreshed");
        assert_eq!(t.access_token, "ok");
        assert!(fake.order().is_empty(), "no grant, no API call: {order:?}", order = fake.order());
    }

    /// Pinned current behavior: `expires_at == 0` means "unknown expiry" and
    /// `OAuthTokens::is_expired` treats that as expired, so such a token is
    /// refreshed on every tick rather than trusted until the first 401.
    #[tokio::test]
    async fn proactive_refresh_triggers_on_unknown_expiry() {
        let db = seeded();
        let fake = RefreshOrder::new(FakeGrant::Fresh);
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "old".into(), refresh_token: Some("r".into()), expires_at: 0 };

        let refreshed = engine.maybe_refresh("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(refreshed, "unknown expiry (0) refreshes, per `is_expired`");
        assert_eq!(t.access_token, "fresh-r");
    }

    /// A *transient* grant failure must not block the sync (spec: best-effort,
    /// per-account): the old token is kept, the account stays Connected, and
    /// the pull runs on the old token — where the reactive 401 path can still
    /// recover if the token really is dead.
    #[tokio::test]
    async fn proactive_refresh_transient_failure_keeps_old_token() {
        let db = seeded();
        let fake = RefreshOrder::new(FakeGrant::Transient);
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "old".into(), refresh_token: Some("r".into()), expires_at: Utc::now().timestamp() - 100 };

        let refreshed = engine.maybe_refresh("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(!refreshed, "a transient failure reports 'no fresh token'");
        assert_eq!(t.access_token, "old", "the old token must be kept");
        assert_eq!(status_of(&db, "a1"), gcalendar_core::models::AccountStatus::Connected,
            "a transient grant failure is not a reauth condition");

        // the cycle proceeds with the old token; the reactive 401 path is intact
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let order = fake.order();
        assert!(order.first().map(|s| s.starts_with("token:rt=r")).unwrap_or(false), "{order:?}");
        assert!(order.iter().skip(1).all(|c| c == "api:old"),
            "the pull must run on the old token: {order:?}");
    }

    /// A *dead* refresh token (invalid_grant) is not swallowed: the account is
    /// flagged Reauth — exactly as the reactive 401 path would do — and the
    /// error surfaces so the caller stops using that account this pass.
    #[tokio::test]
    async fn proactive_refresh_dead_grant_marks_reauth() {
        let db = seeded();
        let fake = RefreshOrder::new(FakeGrant::InvalidGrant);
        let engine = SyncEngine::new(&db, &fake);
        let mut t = OAuthTokens { access_token: "old".into(), refresh_token: Some("r-dead".into()), expires_at: Utc::now().timestamp() - 100 };

        let err = engine.maybe_refresh("a1", &mut t, "cid", "sec").await.unwrap_err();
        assert!(matches!(err, GoogleError::Reauth(_)), "{err:?}");
        assert_eq!(status_of(&db, "a1"), gcalendar_core::models::AccountStatus::Reauth);
        assert_eq!(t.access_token, "old", "a failed grant must not touch the token");
    }

    // ---- B8: per-calendar default reminders (pull + best-effort push) ----

    use gcalendar_core::models::{Reminder, ReminderMethod, ReminderUnit};

    fn r(method: ReminderMethod, amount: i64) -> Reminder {
        Reminder { method, amount, unit: ReminderUnit::Minute }
    }

    /// Set the stored etag of a calendar row (the helper only takes a cursor).
    fn set_etag(db: &Db, id: &str, etag: &str) {
        db.conn()
            .execute(
                "UPDATE calendars SET etag=?2 WHERE id=?1",
                rusqlite::params![id, etag],
            )
            .unwrap();
    }

    /// Pull mapping: a calendarList entry with `defaultReminders` /
    /// `allDayDefaultReminders` lands in the db columns as canonical
    /// core-Reminder JSON (missing on the wire → `[]`).
    #[tokio::test]
    async fn pull_stores_calendar_default_reminders_columns() {
        let db = seeded();
        let fake = Fake {
            cal_defaults: vec![GOverride { method: "popup".into(), minutes: 10 }],
            cal_all_day_defaults: vec![GOverride { method: "email".into(), minutes: 1440 }],
            ..Default::default()
        };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

        let (d, ad) = db.calendar_default_reminders("cal-a1-0").unwrap().unwrap();
        assert_eq!(d, vec![r(ReminderMethod::Popup, 10)]);
        assert_eq!(ad, vec![r(ReminderMethod::Email, 1440)]);

        // the raw columns hold the same canonical JSON shape as events' reminder_json
        let raw: (String, String) = db
            .conn()
            .query_row(
                "SELECT default_reminders_json, all_day_default_reminders_json FROM calendars WHERE id='cal-a1-0'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(raw.0, r#"[{"method":"popup","amount":10,"unit":"minute"}]"#);
        assert_eq!(raw.1, r#"[{"method":"email","amount":1440,"unit":"minute"}]"#);
    }

    /// Trigger condition: staged values differ from the last-pulled ones →
    /// exactly one PATCH carrying the changed field, addressed to the
    /// calendar's external id; marker cleared afterwards.
    #[tokio::test]
    async fn push_staged_defaults_changed_issues_exactly_one_patch() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        // last-pulled values in the columns
        db.set_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 10)], &[]).unwrap();
        // the user (calendar-reminders modal) stages a local edit
        db.stage_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 20)], &[]).unwrap();

        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

        let patches = fake.patches();
        assert_eq!(patches.len(), 1, "exactly one PATCH: {:?}", fake.calls());
        let (cal_id, payload, etag) = &patches[0];
        assert_eq!(cal_id, "primary"); // the calendar's external id
        assert_eq!(etag, &None); // no stored etag → no If-Match
        // only the CHANGED field is in the body (all-day was not touched)
        assert_eq!(
            payload["defaultReminders"],
            serde_json::json!([{"method": "popup", "minutes": 20}])
        );
        assert!(payload.get("allDayDefaultReminders").is_none());
        // success clears the staged marker
        assert!(db.staged_calendar_default_reminders().unwrap().is_empty());
    }

    /// A stored etag reaches the PATCH as the conditional `If-Match` argument.
    #[tokio::test]
    async fn push_staged_defaults_sends_stored_etag() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        set_etag(&db, "cal-a1-0", "\"cal-etag-1\"");
        db.set_calendar_default_reminders("cal-a1-0", &[], &[]).unwrap();
        db.stage_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 5)], &[]).unwrap();

        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

        let patches = fake.patches();
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].2.as_deref(), Some("\"cal-etag-1\""));
    }

    /// Trigger condition, negative side: staged values equal to the last-pulled
    /// ones → zero PATCHes and the marker is cleared (nothing to push).
    #[tokio::test]
    async fn push_staged_defaults_unchanged_skips_patch_and_clears_marker() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        db.set_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 10)], &[]).unwrap();
        // staged == stored (the user saved without changing anything)
        db.stage_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 10)], &[]).unwrap();

        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

        assert!(fake.patches().is_empty(), "no PATCH for unchanged values");
        assert!(fake.calls().is_empty());
        assert!(db.staged_calendar_default_reminders().unwrap().is_empty(), "marker cleared");
    }

    /// 401 → exactly one refresh, then a single successful retry (the event-op
    /// shape); the staged marker is cleared by the retry.
    #[tokio::test]
    async fn push_staged_defaults_401_refreshes_once_then_retries() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        db.set_calendar_default_reminders("cal-a1-0", &[], &[]).unwrap();
        db.stage_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 20)], &[]).unwrap();

        let fake = Fake { fail_patches_401_left: std::sync::atomic::AtomicUsize::new(1), ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("old", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

        assert_eq!(fake.refreshes.load(std::sync::atomic::Ordering::SeqCst), 1, "one refresh");
        assert_eq!(t.access_token, "fresh-r", "the retry ran on the refreshed token");
        let patches = fake.patches();
        assert_eq!(patches.len(), 1, "401 once, then the retry succeeded");
        assert!(db.staged_calendar_default_reminders().unwrap().is_empty());
    }

    /// 429 → the engine's `next_delay` (server `Retry-After` wins) is stamped
    /// into the push state; an immediate next cycle does NOT re-attempt, the
    /// marker survives, and once the backoff has passed the push retries.
    #[tokio::test]
    async fn push_staged_defaults_429_backs_off_and_retries_later() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        db.set_calendar_default_reminders("cal-a1-0", &[], &[]).unwrap();
        db.stage_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 20)], &[]).unwrap();

        let fake = Fake { fail_patch_status: std::sync::atomic::AtomicUsize::new(429), ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        // the cycle still completes (best-effort) despite the 429
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert_eq!(fake.patch_attempts.load(std::sync::atomic::Ordering::SeqCst), 1);

        // the failure is recorded: Retry-After 7 → notBefore ~7s out, error kept
        let (not_before, err) = engine.push_state("cal-a1-0").expect("failure recorded");
        let delta = not_before.timestamp() - Utc::now().timestamp();
        assert!((6..=8).contains(&delta), "Retry-After 7s recorded, got {delta}s");
        assert!(err.contains("429"), "{err}");
        assert_eq!(db.staged_calendar_default_reminders().unwrap().len(), 1, "marker kept for retry");

        // an immediate next cycle is gated: no second PATCH
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert_eq!(
            fake.patch_attempts.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "backoff gates the immediate retry"
        );

        // once the backoff has passed, the push retries (and fails again)
        db.set_setting(
            "cal_defaults_push:cal-a1-0",
            &serde_json::json!({"notBefore": (Utc::now() - chrono::Duration::seconds(1)).to_rfc3339(), "error": "stale"}).to_string(),
        )
        .unwrap();
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert_eq!(
            fake.patch_attempts.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "retried after the backoff elapsed"
        );
    }

    /// 410 Gone during the PATCH degrades to the existing full-resync path:
    /// the calendar's sync cursor is dropped, the same cycle's pull re-pulls
    /// without a cursor, and the staged edit is dropped (the remote won).
    #[tokio::test]
    async fn push_staged_defaults_410_clears_cursor_and_full_resyncs() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", Some("ST1"))).unwrap();
        db.set_calendar_default_reminders("cal-a1-0", &[], &[]).unwrap();
        db.stage_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 20)], &[]).unwrap();

        let fake = Fake { fail_patch_status: std::sync::atomic::AtomicUsize::new(410), ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

        // the pull in the SAME cycle re-pulled without a cursor (full resync)
        assert!(
            fake.seen().iter().any(|s| s.is_none()),
            "the calendar was pulled without a cursor after the 410: {:?}",
            fake.seen()
        );
        let cal = db.list_calendars(Some(&["a1".into()])).unwrap().remove(0);
        assert_eq!(cal.sync_token.as_deref(), Some("ST1"), "the resync stored a fresh cursor");
        // the staged edit is dropped, no successful PATCH
        assert!(fake.patches().is_empty());
        assert!(db.staged_calendar_default_reminders().unwrap().is_empty());
    }

    /// Best-effort contract: a failing push (plain 500) never blocks the rest
    /// of the cycle — the pull still runs, the failure is recorded (durable
    /// log) and the marker survives for a later cycle.
    #[tokio::test]
    async fn push_failure_does_not_block_the_rest_of_the_cycle() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", Some("ST1"))).unwrap();
        db.set_calendar_default_reminders("cal-a1-0", &[], &[]).unwrap();
        db.stage_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 20)], &[]).unwrap();

        let fake = Fake { fail_patch_status: std::sync::atomic::AtomicUsize::new(500), ..Default::default() };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

        // the pull completed: events landed and the account cursor advanced
        assert!(!all_events(&db, "a1").is_empty(), "the pull still ran");
        assert!(db.setting("last_sync:a1").unwrap().is_some());
        // the failure was recorded and the marker kept
        let (_, err) = engine.push_state("cal-a1-0").expect("failure recorded");
        assert!(err.contains("500"), "{err}");
        assert_eq!(db.staged_calendar_default_reminders().unwrap().len(), 1);
    }

    /// A dead refresh grant behind the push's 401 retry is NOT swallowed: the
    /// account is flagged Reauth and the error surfaces (the pull of this
    /// account would fail identically); the staged marker survives.
    #[tokio::test]
    async fn push_staged_defaults_dead_grant_marks_reauth_and_surfaces() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        db.set_calendar_default_reminders("cal-a1-0", &[], &[]).unwrap();
        db.stage_calendar_default_reminders("cal-a1-0", &[r(ReminderMethod::Popup, 20)], &[]).unwrap();

        let fake = Fake {
            fail_patches_401_left: std::sync::atomic::AtomicUsize::new(1),
            fail_refresh_reauth: true,
            ..Default::default()
        };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("old", Some("r"));
        let err = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap_err();
        assert!(matches!(err, GoogleError::Reauth(_)), "{err:?}");
        assert_eq!(status_of(&db, "a1"), gcalendar_core::models::AccountStatus::Reauth);
        assert_eq!(db.staged_calendar_default_reminders().unwrap().len(), 1, "marker survives");
    }

    // ---- B9: guest-safe sendUpdates ----

    /// The pinned decision matrix. `send_updates_decision(is_owner_calendar,
    /// is_organizer, has_attendees, explicit)`; `None` result = param omitted.
    #[test]
    fn send_updates_decision_matrix() {
        // 1. no attendees → never anything (even an explicit choice)
        assert_eq!(send_updates_decision(true, true, false, None), None);
        assert_eq!(send_updates_decision(true, true, false, Some(SendUpdates::All)), None);
        // 2. non-owner calendar → None, absolute (guest-safe gate; pinned)
        assert_eq!(send_updates_decision(false, true, true, None), None);
        assert_eq!(send_updates_decision(false, true, true, Some(SendUpdates::All)), None);
        assert_eq!(send_updates_decision(false, false, true, Some(SendUpdates::All)), None);
        // 3. organizer + attendees → all, explicit honored verbatim over it
        assert_eq!(send_updates_decision(true, true, true, None), Some(SendUpdates::All));
        assert_eq!(
            send_updates_decision(true, true, true, Some(SendUpdates::ExternalOnly)),
            Some(SendUpdates::ExternalOnly)
        );
        assert_eq!(send_updates_decision(true, true, true, Some(SendUpdates::None)), Some(SendUpdates::None));
        // 4. owner calendar but NOT the organizer (guest on own calendar)
        //    → default None; explicit can only downgrade, never upgrade
        assert_eq!(send_updates_decision(true, false, true, None), None);
        // guest-safe pin: an explicit choice NEVER upgrades a guest to All
        assert_eq!(send_updates_decision(true, false, true, Some(SendUpdates::All)), None);
        // …the only non-default send a guest may ask for: the All→ExternalOnly downgrade
        assert_eq!(
            send_updates_decision(true, false, true, Some(SendUpdates::ExternalOnly)),
            Some(SendUpdates::ExternalOnly)
        );
        assert_eq!(send_updates_decision(true, false, true, Some(SendUpdates::None)), None);
    }

    /// Malformed op-payload choices are ignored (fall back to the rule), and
    /// the known wire strings parse.
    #[test]
    fn explicit_send_updates_payload_parsing() {
        assert_eq!(explicit_send_updates(&serde_json::json!({})), None);
        assert_eq!(explicit_send_updates(&serde_json::json!({"sendUpdates": 7})), None);
        assert_eq!(explicit_send_updates(&serde_json::json!({"sendUpdates": "bogus"})), None);
        for (s, want) in [
            ("all", SendUpdates::All),
            ("externalOnly", SendUpdates::ExternalOnly),
            ("none", SendUpdates::None),
        ] {
            assert_eq!(
                explicit_send_updates(&serde_json::json!({ "sendUpdates": s })),
                Some(want)
            );
        }
    }

    /// Event organizer (owner calendar, attendees, no explicit choice) → the
    /// update goes out with `sendUpdates=all`, and the op-level `sendUpdates`
    /// control field never leaks into the PATCH body.
    #[tokio::test]
    async fn flush_update_organizer_sends_all_and_strips_control_field() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        let mut e = event_row("e1", "a1", "cal-a1-0", "Standup");
        e.organizer = Some("u@e.c".into());
        e.attendees = vec![gcalendar_core::models::Attendee {
            email: "g@x.c".into(),
            display_name: None,
            response_status: None,
            optional: false,
        }];
        db.upsert_event(&e).unwrap();
        db.enqueue(
            "a1",
            "event",
            "e1",
            "update",
            "k",
            Some(r#"{"calendarId":"cal-a1-0","summary":"S","sendUpdates":"externalOnly"}"#),
            None,
            0,
        )
        .unwrap();
        let fake = Fake::default();
        SyncEngine::new(&db, &fake).flush_outbox("a1", &mut tokens("a", Some("r")), "cid", "sec").await.unwrap();
        // explicit externalOnly honored verbatim over the All default
        assert_eq!(fake.su_seen(), vec![Some(SendUpdates::ExternalOnly)]);
        // the control field was stripped from the PATCH body
        let body = &fake.upsert_bodies()[0];
        assert!(body.get("sendUpdates").is_none(), "{body}");
        assert_eq!(body.get("calendarId"), None);
    }

    /// D35: a reminders-only update op (the detail panel's Bell row editor)
    /// carries the reminder overrides through to the PATCH body verbatim, and
    /// the organizer's explicit `sendUpdates=none` is honored over the All
    /// default — reminder changes never notify attendees.
    #[tokio::test]
    async fn flush_reminders_only_op_carries_overrides_and_sends_none() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        let mut e = event_row("e1", "a1", "cal-a1-0", "Standup");
        e.organizer = Some("u@e.c".into());
        e.attendees = vec![gcalendar_core::models::Attendee {
            email: "g@x.c".into(),
            display_name: None,
            response_status: None,
            optional: false,
        }];
        db.upsert_event(&e).unwrap();
        db.enqueue(
            "a1",
            "event",
            "e1",
            "update",
            "k-reminders",
            Some(r#"{"calendarId":"cal-a1-0","reminders":{"useDefault":false,"overrides":[{"method":"popup","minutes":10},{"method":"email","minutes":1440}]},"sendUpdates":"none"}"#),
            None,
            0,
        )
        .unwrap();
        let fake = Fake::default();
        SyncEngine::new(&db, &fake).flush_outbox("a1", &mut tokens("a", Some("r")), "cid", "sec").await.unwrap();
        // the organizer's explicit none is honored over the All default
        assert_eq!(fake.su_seen(), vec![Some(SendUpdates::None)]);
        // control fields stripped; the reminders ride the PATCH body verbatim
        let body = &fake.upsert_bodies()[0];
        assert!(body.get("sendUpdates").is_none(), "{body}");
        assert_eq!(body.get("calendarId"), None);
        assert_eq!(body["reminders"]["useDefault"], false);
        let overrides = body["reminders"]["overrides"].as_array().unwrap();
        assert_eq!(overrides.len(), 2);
        assert_eq!(overrides[0]["method"], "popup");
        assert_eq!(overrides[0]["minutes"], 10);
        assert_eq!(overrides[1]["method"], "email");
        assert_eq!(overrides[1]["minutes"], 1440);
    }

    /// A guest event on the user's own calendar (organizer = someone else) →
    /// the param is OMITTED even with an explicit `all` on the op payload
    /// (guest-safe: an explicit choice never upgrades a non-organizer to All).
    #[tokio::test]
    async fn flush_update_guest_event_omits_param_even_with_explicit_all() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        let mut e = event_row("e1", "a1", "cal-a1-0", "Invited");
        e.organizer = Some("boss@x.c".into());
        e.attendees = vec![gcalendar_core::models::Attendee {
            email: "u@e.c".into(),
            display_name: None,
            response_status: None,
            optional: false,
        }];
        db.upsert_event(&e).unwrap();
        db.enqueue(
            "a1",
            "event",
            "e1",
            "update",
            "k",
            Some(r#"{"calendarId":"cal-a1-0","summary":"S","sendUpdates":"all"}"#),
            None,
            0,
        )
        .unwrap();
        let fake = Fake::default();
        SyncEngine::new(&db, &fake).flush_outbox("a1", &mut tokens("a", Some("r")), "cid", "sec").await.unwrap();
        assert_eq!(fake.su_seen(), vec![None]);
    }

    /// Non-owner calendar (accessRole=reader) → the param is never sent, even
    /// for the event's organizer with an explicit `all` (absolute gate).
    #[tokio::test]
    async fn flush_update_non_owner_calendar_never_sends() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        db.set_calendar_access_role("cal-a1-0", Some("reader")).unwrap();
        let mut e = event_row("e1", "a1", "cal-a1-0", "Team");
        e.organizer = Some("u@e.c".into());
        e.attendees = vec![gcalendar_core::models::Attendee {
            email: "g@x.c".into(),
            display_name: None,
            response_status: None,
            optional: false,
        }];
        db.upsert_event(&e).unwrap();
        db.enqueue(
            "a1",
            "event",
            "e1",
            "update",
            "k",
            Some(r#"{"calendarId":"cal-a1-0","summary":"S","sendUpdates":"all"}"#),
            None,
            0,
        )
        .unwrap();
        let fake = Fake::default();
        SyncEngine::new(&db, &fake).flush_outbox("a1", &mut tokens("a", Some("r")), "cid", "sec").await.unwrap();
        assert_eq!(fake.su_seen(), vec![None]);
    }

    /// Deletes follow the same organizer rule, resolved through the EXTERNAL
    /// id the delete op carries: guest-owned event → param omitted;
    /// organizer-owned → `all`.
    #[tokio::test]
    async fn flush_delete_follows_organizer_rule_via_external_id() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        // organizer-owned event, reached by external id
        let mut own = event_row("e1", "a1", "cal-a1-0", "Mine");
        own.external_id = Some("g-mine".into());
        own.organizer = Some("u@e.c".into());
        own.attendees = vec![gcalendar_core::models::Attendee {
            email: "g@x.c".into(),
            display_name: None,
            response_status: None,
            optional: false,
        }];
        db.upsert_event(&own).unwrap();
        // guest-owned event
        let mut guest = event_row("e2", "a1", "cal-a1-0", "Theirs");
        guest.external_id = Some("g-theirs".into());
        guest.organizer = Some("boss@x.c".into());
        guest.attendees = vec![gcalendar_core::models::Attendee {
            email: "u@e.c".into(),
            display_name: None,
            response_status: None,
            optional: false,
        }];
        db.upsert_event(&guest).unwrap();
        db.enqueue("a1", "event", "g-mine", "delete", "k1", Some(r#"{"calendarId":"cal-a1-0"}"#), None, 0).unwrap();
        db.enqueue("a1", "event", "g-theirs", "delete", "k2", Some(r#"{"calendarId":"cal-a1-0"}"#), None, 0).unwrap();
        let fake = Fake::default();
        SyncEngine::new(&db, &fake).flush_outbox("a1", &mut tokens("a", Some("r")), "cid", "sec").await.unwrap();
        assert_eq!(fake.su_seen(), vec![Some(SendUpdates::All), None]);
    }

    /// Unknown events (row gone / not yet linked) → param omitted (cannot
    /// establish organizer or attendees → guest-safe).
    #[tokio::test]
    async fn flush_update_unknown_event_omits_param() {
        let db = seeded();
        db.upsert_calendar(&calendar_row("cal-a1-0", "a1", None)).unwrap();
        db.enqueue("a1", "event", "ghost", "update", "k", Some(r#"{"calendarId":"cal-a1-0"}"#), None, 0).unwrap();
        let fake = Fake::default();
        SyncEngine::new(&db, &fake).flush_outbox("a1", &mut tokens("a", Some("r")), "cid", "sec").await.unwrap();
        assert_eq!(fake.su_seen(), vec![None]);
    }

    // ---- 0.35.0 (P35): free/busy display pull ----

    #[tokio::test]
    async fn pull_free_busy_reader_calendar_stores_busy_ranges() {
        let db = seeded();
        let busy = vec![(
            Utc.with_ymd_and_hms(2026, 12, 16, 7, 30, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 12, 16, 9, 0, 0).unwrap(),
        )];
        let fake = Fake {
            cal_access_role: Some("freeBusyReader".into()),
            busy: busy.clone(),
            ..Default::default()
        };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(st.last_error.is_none(), "{:?}", st.last_error);
        let cals = db.list_calendars(Some(&["a1".into()])).unwrap();
        assert_eq!(
            db.calendar_access_role(&cals[0].id).unwrap().as_deref(),
            Some("freeBusyReader")
        );
        let raw = db
            .setting(&format!("busy:{}", cals[0].id))
            .unwrap()
            .unwrap_or_default();
        let pairs: Vec<(String, String)> = serde_json::from_str(&raw).unwrap();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].0, busy[0].0.to_rfc3339());
        assert_eq!(pairs[0].1, busy[0].1.to_rfc3339());
    }

    #[tokio::test]
    async fn pull_owner_calendar_skips_free_busy() {
        let db = seeded();
        let fake = Fake::default(); // cal_access_role: owner
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let cals = db.list_calendars(Some(&["a1".into()])).unwrap();
        assert!(db.setting(&format!("busy:{}", cals[0].id)).unwrap().is_none());
    }

    #[tokio::test]
    async fn pull_free_busy_error_is_isolated_and_recorded() {
        let db = seeded();
        let fake = Fake {
            cal_access_role: Some("freeBusyReader".into()),
            fail_free_busy: true,
            ..Default::default()
        };
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        let err = st.last_error.expect("freeBusy failure surfaced in last_error");
        assert!(err.contains("freeBusy"), "{err}");
        let issues = db.list_sync_issues(Some("a1")).unwrap();
        assert!(issues.iter().any(|i| i.message.contains("freeBusy")));
    }

    #[tokio::test]
    async fn flush_outbox_task_delete_calls_google_task_delete() {
        let db = seeded();
        let fake = Fake::default();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        db.enqueue(
            "a1",
            "task",
            "gtask-1",
            "delete",
            "k-td",
            Some(r#"{"taskListId":"glist"}"#),
            None,
            0,
        )
        .unwrap();
        let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(done >= 1);
        assert!(fake.calls().contains(&"task_delete:glist:gtask-1".to_string()));
        assert!(db.pending_ops("a1").unwrap().is_empty());
    }

    #[tokio::test]
    async fn pull_task_tombstone_survives_pending_delete() {
        let db = seeded();
        let fake = Fake::default();
        let tombstones = gcalendar_core::models::Task {
            id: "task-a1-0-0".into(),
            account_id: "a1".into(),
            task_list_id: "tl-a1-0".into(),
            external_id: Some("t1".into()),
            title: "Deleted".into(),
            notes: None,
            status: gcalendar_core::models::TaskStatus::NeedsAction,
            due: None,
            parent_task_id: None,
            position: None,
            etag: None,
            deleted_at: Some(Utc::now()),
        };
        db.upsert_task(&tombstones).unwrap();
        db.enqueue(
            "a1",
            "task",
            "t1",
            "delete",
            "k-td",
            Some(r#"{"taskListId":"tl1"}"#),
            None,
            0,
        )
        .unwrap();
        let engine = SyncEngine::new(&db, &fake);
        let mut t = tokens("a", Some("r"));
        engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
        assert!(
            db.list_tasks("tl-a1-0").unwrap().is_empty(),
            "pending delete by external id must stop the remote task resurrecting the tombstone"
        );
        let row: Option<String> = db
            .conn()
            .query_row(
                "SELECT deleted_at FROM tasks WHERE id='task-a1-0-0'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(row.is_some(), "tombstone timestamp preserved");
    }

    #[test]
    fn full_fidelity_recurrence_keeps_single_rrule_prefix_and_exdates() {
        let mut ev = gcalendar_core::models::Event {
            id: "ev-r1".into(),
            account_id: "a1".into(),
            calendar_id: "primary".into(),
            external_id: Some("g-r1".into()),
            source_key: None,
            summary: "Weekly".into(),
            description: None,
            location: None,
            start: dt(1),
            end: dt(2),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: Some("RRULE:FREQ=WEEKLY;BYDAY=MO".into()),
            exdates: vec!["20261220T090000Z".into()],
            rdates: vec!["20261221T090000Z".into()],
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
        };
        let mut payload = serde_json::json!({ "summary": "Weekly" });
        append_event_full_fidelity(&mut payload, &ev);
        assert_eq!(
            payload["recurrence"],
            serde_json::json!([
                "RRULE:FREQ=WEEKLY;BYDAY=MO",
                "EXDATE:20261220T090000Z",
                "RDATE:20261221T090000Z"
            ])
        );
        assert!(!payload["recurrence"].to_string().contains("RRULE:RRULE:"));
        assert!(payload.get("attendees").is_none());
        assert!(payload.get("organizer").is_none());
        assert!(payload.get("conferenceData").is_none());
        assert!(payload.get("visibility").is_none());

        ev.rrule = Some("FREQ=DAILY".into());
        let mut payload2 = serde_json::json!({});
        append_event_full_fidelity(&mut payload2, &ev);
        assert_eq!(
            payload2["recurrence"],
            serde_json::json!(["RRULE:FREQ=DAILY", "EXDATE:20261220T090000Z", "RDATE:20261221T090000Z"])
        );
    }

    #[test]
    fn full_fidelity_recurrence_omits_empty_block() {
        let ev = gcalendar_core::models::Event {
            id: "ev-plain".into(),
            account_id: "a1".into(),
            calendar_id: "primary".into(),
            external_id: None,
            source_key: None,
            summary: "Plain".into(),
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
        };
        let mut payload = serde_json::json!({});
        append_event_full_fidelity(&mut payload, &ev);
        assert!(payload.get("recurrence").is_none());
        assert_eq!(payload.as_object().unwrap().len(), 0);
    }
}
