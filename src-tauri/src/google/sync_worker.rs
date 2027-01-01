use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::db::{Db, NewSyncQueueOp, SyncQueueAction, SyncQueueEntity, SyncQueueOp, SyncQueueStatus};
use crate::google::auth::{
    ensure_valid_access_token, force_refresh_access_token, load_oauth_status, AuthTokenOutcome,
    KeyringStore, GOOGLE_TOKEN_ENDPOINT,
};
use crate::google::calendar_api::{
    event_to_google_patch_json, ApiError, CalendarApiClient, CalendarListPatch, EventSyncPage,
    GOOGLE_CALENDAR_API_BASE,
};
use crate::google::tasks_api::{TasksApiClient, GOOGLE_TASKS_API_BASE};
use crate::models::{
    AccessRole, AppError, AppErrorCode, CalendarRecord, ConflictEntityType, ConflictStatus,
    DataChangedPayload, EntityRemappedPayload, EventRecord, Provenance, ReminderRule, SendUpdates,
    SyncIssueScope, SyncStateKind, SyncStatusDto, TaskRecord,
};
use crate::recurrence::google_instance_id;
use crate::state::{AppState, DesktopSignal, SyncSignal};

const BACKOFF_SECS: [i64; 5] = [10, 30, 120, 600, 1800];
const POLL_INTERVAL_SECS: u64 = 180;
const PULL_THROTTLE_SECS: i64 = 15;
/// Max concurrent per-calendar / per-task-list fetch tasks during a pull.
/// DB writes still happen sequentially after the fetch phase, in the
/// original calendar/list order.
pub const PULL_CONCURRENCY: usize = 4;
/// How long a regular (non-forced) `list_calendar_list` metadata snapshot is
/// considered fresh. Manual/oauth/os_wake/explicit-calendar-sync pulls and
/// the first worker cycle always refresh.
pub const CALENDAR_METADATA_TTL_SECS: i64 = 20 * 60;

#[derive(Debug, Clone)]
pub struct SyncEndpoints {
    pub calendar_base: String,
    pub tasks_base: String,
    pub token_endpoint: String,
}

impl SyncEndpoints {
    pub fn google_prod() -> Self {
        Self {
            calendar_base: GOOGLE_CALENDAR_API_BASE.to_string(),
            tasks_base: GOOGLE_TASKS_API_BASE.to_string(),
            token_endpoint: GOOGLE_TOKEN_ENDPOINT.to_string(),
        }
    }
}

pub struct SyncEngine {
    pub db: Db,
    pub cal_api: CalendarApiClient,
    pub tasks_api: TasksApiClient,
}

/// Outcome of the events fetch for one calendar. The 410 Gone cursor-less
/// retry happens inside the fetch task; the sync token is cleared later by
/// the sequential apply phase (never inside a concurrent task).
enum CalendarEventsFetch {
    /// Events page fetched. `full_resync` is true when a Gone retry without a
    /// sync token succeeded (caller must clear the stored token first).
    Page { page: EventSyncPage, full_resync: bool },
    /// Gone even after the cursor-less full resync: drop the local row.
    Gone,
}

/// Fetch-phase result for one calendar. No DB writes happen here — the apply
/// phase replays outcomes sequentially in the original calendar order.
struct CalendarFetchOutcome {
    index: usize,
    cal: CalendarRecord,
    events: Result<CalendarEventsFetch, ApiError>,
    freebusy: Option<Result<Vec<(DateTime<Utc>, DateTime<Utc>)>, ApiError>>,
}

impl CalendarFetchOutcome {
    fn auth_message(&self) -> Option<String> {
        if let Err(ApiError::Unauthorized(m)) = &self.events {
            return Some(m.clone());
        }
        if let Some(Err(ApiError::Unauthorized(m))) = &self.freebusy {
            return Some(m.clone());
        }
        None
    }
}

/// Fetch-phase result for one task list. DB writes happen later, in the
/// sequential apply phase, in the original list order.
struct TaskListFetchOutcome {
    index: usize,
    tl: crate::models::TaskListRecord,
    tasks: Result<Vec<TaskRecord>, ApiError>,
}

impl TaskListFetchOutcome {
    fn auth_message(&self) -> Option<String> {
        if let Err(ApiError::Unauthorized(m)) = &self.tasks {
            return Some(m.clone());
        }
        None
    }
}

/// Fan out homogeneous futures with at most `PULL_CONCURRENCY` in flight
/// (Semaphore + JoinSet). Outputs are returned in completion order; callers
/// sort by their embedded `index`. When `abort_on(output)` fires (e.g. an
/// Unauthorized response), all remaining tasks are aborted and their results
/// discarded — the caller decides how to report the failure. Join errors
/// other than our own cancellation (i.e. panics) are never swallowed: the
/// remaining set is drained and surfaced as `Err(AppError::network(..))`.
async fn collect_bounded<F>(
    futures: Vec<F>,
    abort_on: impl Fn(&F::Output) -> bool,
) -> Result<Vec<F::Output>, AppError>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send,
{
    let semaphore = Arc::new(Semaphore::new(PULL_CONCURRENCY));
    let mut set = JoinSet::new();
    for fut in futures {
        let sem = semaphore.clone();
        set.spawn(async move {
            let _permit = sem
                .acquire_owned()
                .await
                .expect("pull concurrency semaphore closed");
            fut.await
        });
    }
    let mut out = Vec::with_capacity(set.len());
    let mut aborted = false;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(output) => {
                if !aborted && abort_on(&output) {
                    aborted = true;
                    set.abort_all();
                }
                out.push(output);
            }
            Err(err) => {
                if err.is_cancelled() {
                    // We aborted this task ourselves — not a failure.
                    continue;
                }
                set.abort_all();
                while set.join_next().await.is_some() {}
                return Err(AppError::network(format!(
                    "sync fetch task failed to join: {err}"
                )));
            }
        }
    }
    Ok(out)
}

/// Events fetch with the 410 Gone cursor-less retry, shared by the bounded
/// fan-out. Never touches the DB.
async fn fetch_calendar_events(
    cal_api: &CalendarApiClient,
    access_token: &str,
    cal: &CalendarRecord,
) -> Result<CalendarEventsFetch, ApiError> {
    match cal_api
        .list_events(access_token, &cal.id, &cal.time_zone, cal.sync_token.as_deref())
        .await
    {
        Ok(page) => Ok(CalendarEventsFetch::Page {
            page,
            full_resync: false,
        }),
        Err(ApiError::Gone(_)) => {
            match cal_api.list_events(access_token, &cal.id, &cal.time_zone, None).await {
                Ok(page) => Ok(CalendarEventsFetch::Page {
                    page,
                    full_resync: true,
                }),
                Err(ApiError::Gone(_)) => Ok(CalendarEventsFetch::Gone),
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(e),
    }
}

async fn fetch_calendar(
    cal_api: CalendarApiClient,
    access_token: String,
    cal: CalendarRecord,
    index: usize,
    now: DateTime<Utc>,
) -> CalendarFetchOutcome {
    let events = fetch_calendar_events(&cal_api, &access_token, &cal).await;
    let freebusy = if cal.access_role == AccessRole::FreeBusyReader {
        let fb_max = now + ChronoDuration::days(7);
        Some(cal_api.free_busy(&access_token, &cal.id, now, fb_max).await)
    } else {
        None
    };
    CalendarFetchOutcome {
        index,
        cal,
        events,
        freebusy,
    }
}

/// Cadence decision for the `list_calendar_list` metadata snapshot.
/// Regular interval polls (`force = false`) skip the full metadata fetch
/// while the previous snapshot is younger than `CALENDAR_METADATA_TTL_SECS`;
/// manual / oauth / os_wake / explicit calendar sync pulls and the first
/// cycle always refresh.
pub fn metadata_refresh_due(
    last_refresh: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    force: bool,
) -> bool {
    if force {
        return true;
    }
    match last_refresh {
        Some(t) => (now - t).num_seconds() >= CALENDAR_METADATA_TTL_SECS,
        None => true,
    }
}

pub fn api_error_to_app_error(err: ApiError) -> AppError {
    match err {
        ApiError::Unauthorized(m) => AppError::auth(m),
        ApiError::Client { status, body } => {
            AppError::forbidden(format!("Client error ({status}): {body}"))
        }
        other => AppError::network(other.to_string()),
    }
}

fn is_not_found_or_gone(err: &ApiError) -> bool {
    matches!(err, ApiError::Client { status: 404, .. } | ApiError::Gone(_))
}

fn calendar_metadata_matches(a: &CalendarRecord, b: &CalendarRecord) -> bool {
    a.summary == b.summary
        && a.description == b.description
        && a.time_zone == b.time_zone
        && a.color_id == b.color_id
        && a.background_color == b.background_color
        && a.foreground_color == b.foreground_color
        && a.access_role == b.access_role
        && a.is_primary == b.is_primary
        && a.default_reminders == b.default_reminders
        && a.etag == b.etag
}

pub fn upsert_remote_calendars_preserving_prefs(
    db: &Db,
    remote_cals: Vec<CalendarRecord>,
) -> Result<bool, AppError> {
    let existing_cals: HashMap<String, CalendarRecord> = db
        .list_calendars()?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();

    let mut remote_ids: HashSet<String> = HashSet::with_capacity(remote_cals.len());
    let mut changed = false;
    for mut rcal in remote_cals {
        remote_ids.insert(rcal.id.clone());
        if db.has_pending_queue_for_entity(SyncQueueEntity::Calendar, &rcal.id)? {
            continue;
        }
        if let Some(prev) = existing_cals.get(&rcal.id) {
            rcal.is_selected = prev.is_selected;
            rcal.all_day_default_reminders = prev.all_day_default_reminders.clone();
            rcal.sync_token = prev.sync_token.clone();
            rcal.has_sync_token = prev.has_sync_token;
            if calendar_metadata_matches(prev, &rcal) {
                continue;
            }
        }
        db.upsert_calendar(&rcal)?;
        changed = true;
    }

    // Reconcile remotely deleted/unsubscribed non-primary Google calendars when idle.
    let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    for prev in existing_cals.values() {
        if prev.provenance != Provenance::Google
            || prev.id.starts_with("local_cal_")
            || prev.is_primary
            || remote_ids.contains(&prev.id)
        {
            continue;
        }
        if db.has_pending_queue_for_entity(SyncQueueEntity::Calendar, &prev.id)?
            || db.has_pending_events_for_calendar(&prev.id)?
        {
            continue;
        }
        db.soft_delete_calendar(&prev.id, &now_iso)?;
        changed = true;
    }

    Ok(changed)
}

#[derive(Debug, Clone, Default)]
pub struct FlushOutcome {
    pub executed_any: bool,
    pub remaps: Vec<EntityRemappedPayload>,
}

enum OpOutcome {
    Completed(Vec<EntityRemappedPayload>),
    Deferred,
}

impl SyncEngine {
    pub fn new(db: Db, http: reqwest::Client, endpoints: SyncEndpoints) -> Self {
        Self {
            db,
            cal_api: CalendarApiClient::new(http.clone(), endpoints.calendar_base),
            tasks_api: TasksApiClient::new(http, endpoints.tasks_base),
        }
    }

    pub async fn flush_queue(&self, access_token: &str, now: DateTime<Utc>) -> Result<bool, AppError> {
        Ok(self.flush_queue_with_remaps(access_token, now).await?.executed_any)
    }

    pub async fn flush_queue_with_remaps(
        &self,
        access_token: &str,
        now: DateTime<Utc>,
    ) -> Result<FlushOutcome, AppError> {
        let mut outcome = FlushOutcome::default();

        for _pass in 0..32 {
            let ops = self.db.list_pending_sync_ops()?;
            if ops.is_empty() {
                break;
            }

            let mut groups: BTreeMap<String, Vec<SyncQueueOp>> = BTreeMap::new();
            let mut group_order: Vec<String> = Vec::new();
            for op in ops {
                if !groups.contains_key(&op.txn_group_id) {
                    group_order.push(op.txn_group_id.clone());
                }
                groups.entry(op.txn_group_id.clone()).or_default().push(op);
            }

            let mut progressed_this_pass = false;

            for grp_id in group_order {
                let Some(group_ops) = groups.get(&grp_id) else {
                    continue;
                };
                if group_ops.iter().any(|op| op.status == SyncQueueStatus::Blocked) {
                    continue;
                }
                if let Some(head) = group_ops.first() {
                    if let Some(retry_after) = &head.retry_after {
                        if let Ok(dt) = DateTime::parse_from_rfc3339(retry_after) {
                            if dt.with_timezone(&Utc) > now {
                                continue;
                            }
                        }
                    }
                }

                // Re-read each step before executing so prior remap_event_id / remap_task_id updates are visible.
                for initial_op in group_ops {
                    let fresh_ops = self.db.list_pending_sync_ops()?;
                    let Some(op) = fresh_ops.into_iter().find(|o| o.id == initial_op.id) else {
                        continue;
                    };
                    self.db.mark_sync_op_in_flight(&op.id)?;

                    let result = match self.execute_single_op(access_token, &op, now, false).await {
                        Err(ApiError::Conflict { status, body }) => {
                            self.handle_push_conflict(access_token, &op, status, &body, now)
                                .await
                        }
                        other => other,
                    };

                    match result {
                        Ok(OpOutcome::Completed(mut remaps)) => {
                            self.db.delete_sync_op(&op.id)?;
                            outcome.executed_any = true;
                            outcome.remaps.append(&mut remaps);
                            progressed_this_pass = true;
                        }
                        Ok(OpOutcome::Deferred) => {
                            self.db.mark_sync_op_pending(&op.id)?;
                            break;
                        }
                        Err(ApiError::Unauthorized(msg)) => {
                            let retry_at = (now + ChronoDuration::seconds(BACKOFF_SECS[0]))
                                .format("%Y-%m-%dT%H:%M:%SZ")
                                .to_string();
                            self.db
                                .mark_sync_op_retry(&op.id, op.retry_count + 1, &retry_at, &msg, false)?;
                            return Err(AppError::auth(msg));
                        }
                        Err(err @ (ApiError::Retryable { .. } | ApiError::Network(_))) => {
                            let next_count = op.retry_count + 1;
                            let delay_secs = err.retry_in().map(|s| s as i64).unwrap_or(
                                BACKOFF_SECS[(op.retry_count as usize).min(BACKOFF_SECS.len() - 1)],
                            );
                            let retry_at = (now + ChronoDuration::seconds(delay_secs))
                                .format("%Y-%m-%dT%H:%M:%SZ")
                                .to_string();
                            let blocked = next_count >= 5;
                            self.db.mark_sync_op_retry(
                                &op.id,
                                next_count,
                                &retry_at,
                                &err.to_string(),
                                blocked,
                            )?;
                            break;
                        }
                        Err(err) => {
                            let retry_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
                            self.db.mark_sync_op_retry(
                                &op.id,
                                op.retry_count + 1,
                                &retry_at,
                                &err.to_string(),
                                true,
                            )?;
                            break;
                        }
                    }
                }
            }

            if !progressed_this_pass {
                break;
            }
        }

        Ok(outcome)
    }

    fn resolve_event_tz(&self, cal_id: &str, local_ev: Option<&EventRecord>) -> String {
        if let Some(ev) = local_ev {
            if !ev.start_tz.trim().is_empty() {
                return ev.start_tz.clone();
            }
        }
        if let Ok(Some(cal)) = self.db.get_calendar(cal_id) {
            if !cal.time_zone.trim().is_empty() {
                return cal.time_zone;
            }
        }
        "UTC".to_string()
    }

    async fn finish_remote_event_create(
        &self,
        access_token: &str,
        cal_id: &str,
        op: &SyncQueueOp,
        old_id: &str,
        send_updates: Option<SendUpdates>,
        mut remote_ev: EventRecord,
        remaps: &mut Vec<EntityRemappedPayload>,
    ) -> Result<(), ApiError> {
        if old_id != remote_ev.id {
            self.db
                .remap_event_id(old_id, &remote_ev.id)
                .map_err(|e| ApiError::Parse(e.message))?;
            remaps.push(EntityRemappedPayload {
                entity_type: "event".to_string(),
                old_id: old_id.to_string(),
                new_id: remote_ev.id.clone(),
                calendar_id: Some(cal_id.to_string()),
            });
        }
        let current_local = self
            .db
            .get_event_including_deleted(&remote_ev.id)
            .map_err(|e| ApiError::Parse(e.message))?;
        if current_local.as_ref().is_some_and(|e| e.deleted_at.is_some()) {
            self.cal_api
                .delete_event(access_token, cal_id, &remote_ev.id, send_updates)
                .await?;
            return Ok(());
        }
        if self
            .db
            .has_other_pending_queue_for_entity(SyncQueueEntity::Event, &remote_ev.id, &op.id)
            .map_err(|e| ApiError::Parse(e.message))?
        {
            self.db
                .merge_remote_event_metadata(&remote_ev)
                .map_err(|e| ApiError::Parse(e.message))?;
            self.db
                .refresh_pending_patch_etags_for_entity(
                    &remote_ev.id,
                    None,
                    remote_ev.etag.as_deref(),
                    Some(cal_id),
                )
                .map_err(|e| ApiError::Parse(e.message))?;
        } else {
            remote_ev.pending_meet = false;
            remote_ev.pending_send_updates = None;
            self.db
                .upsert_event(&remote_ev)
                .map_err(|e| ApiError::Parse(e.message))?;
        }
        Ok(())
    }

    fn persist_patched_remote_event(
        &self,
        op_id: &str,
        expected_etag: Option<&str>,
        mut remote_ev: EventRecord,
    ) -> Result<(), ApiError> {
        if self
            .db
            .has_other_pending_queue_for_entity(SyncQueueEntity::Event, &remote_ev.id, op_id)
            .map_err(|e| ApiError::Parse(e.message))?
        {
            self.db
                .merge_remote_event_metadata(&remote_ev)
                .map_err(|e| ApiError::Parse(e.message))?;
            self.db
                .refresh_pending_patch_etags_for_entity(
                    &remote_ev.id,
                    expected_etag,
                    remote_ev.etag.as_deref(),
                    None,
                )
                .map_err(|e| ApiError::Parse(e.message))?;
        } else {
            remote_ev.pending_meet = false;
            remote_ev.pending_send_updates = None;
            self.db
                .upsert_event(&remote_ev)
                .map_err(|e| ApiError::Parse(e.message))?;
        }
        Ok(())
    }

    fn persist_synced_task(&self, op_id: &str, remote: &TaskRecord) -> Result<(), ApiError> {
        if self
            .db
            .has_other_pending_queue_for_entity(SyncQueueEntity::Task, &remote.id, op_id)
            .map_err(|e| ApiError::Parse(e.message))?
        {
            self.db
                .merge_remote_task_metadata(remote)
                .map_err(|e| ApiError::Parse(e.message))?;
        } else {
            self.db
                .upsert_task(remote)
                .map_err(|e| ApiError::Parse(e.message))?;
        }
        Ok(())
    }

    async fn recreate_event_from_op(
        &self,
        access_token: &str,
        cal_id: &str,
        op: &SyncQueueOp,
        current_local_id: &str,
        payload: &Value,
        create_meet: bool,
        send_updates: Option<SendUpdates>,
        remaps: &mut Vec<EntityRemappedPayload>,
    ) -> Result<(), ApiError> {
        let local_including_del = self
            .db
            .get_event_including_deleted(current_local_id)
            .map_err(|e| ApiError::Parse(e.message))?;
        if local_including_del
            .as_ref()
            .is_some_and(|e| e.deleted_at.is_some())
        {
            return Ok(());
        }

        let mut ev_to_create: EventRecord = local_including_del
            .or_else(|| {
                payload
                    .get("event")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
            })
            .ok_or_else(|| ApiError::Parse("Missing local event for 404 recreate".to_string()))?;

        if op.action == SyncQueueAction::Rsvp {
            if let Some(atts_val) = payload.get("attendees") {
                if let Ok(atts) = serde_json::from_value(atts_val.clone()) {
                    ev_to_create.attendees = atts;
                }
            }
        }

        ev_to_create.calendar_id = cal_id.to_string();
        ev_to_create.etag = None;
        if ev_to_create.recurring_event_id.is_some() {
            ev_to_create.recurring_event_id = None;
            ev_to_create.original_start_time = None;
        }

        let remote_ev = self
            .cal_api
            .create_event(access_token, cal_id, &ev_to_create, create_meet, send_updates)
            .await?;

        self.finish_remote_event_create(
            access_token,
            cal_id,
            op,
            current_local_id,
            send_updates,
            remote_ev,
            remaps,
        )
        .await?;
        Ok(())
    }

    async fn create_and_configure_calendar(
        &self,
        access_token: &str,
        old_id: &str,
        cal: &CalendarRecord,
        remaps: &mut Vec<EntityRemappedPayload>,
    ) -> Result<(), ApiError> {
        let created = self
            .cal_api
            .create_calendar(access_token, &cal.summary, &cal.description, &cal.time_zone)
            .await?;

        self.db
            .remap_calendar_id(old_id, &created.id)
            .map_err(|e| ApiError::Parse(e.message))?;
        remaps.push(EntityRemappedPayload {
            entity_type: "calendar".to_string(),
            old_id: old_id.to_string(),
            new_id: created.id.clone(),
            calendar_id: Some(created.id.clone()),
        });

        let post_remap_local = self
            .db
            .get_calendar_including_deleted(&created.id)
            .map_err(|e| ApiError::Parse(e.message))?;
        if post_remap_local
            .as_ref()
            .is_some_and(|c| c.deleted_at.is_some())
        {
            self.cal_api
                .delete_calendar(access_token, &created.id)
                .await?;
            return Ok(());
        }

        self.apply_calendar_list_settings_after_create(access_token, &created, cal)
            .await
    }

    async fn apply_calendar_list_settings_after_create(
        &self,
        access_token: &str,
        created: &CalendarRecord,
        cal: &CalendarRecord,
    ) -> Result<(), ApiError> {
        let list_patch = CalendarListPatch {
            summary_override: None,
            color_id: cal.color_id.clone(),
            background_color: if cal.color_id.is_none() {
                Some(cal.background_color.clone())
            } else {
                None
            },
            foreground_color: if cal.color_id.is_none() {
                Some(cal.foreground_color.clone())
            } else {
                None
            },
            default_reminders: Some(cal.default_reminders.clone()),
        };

        match self
            .cal_api
            .patch_calendar_list_entry(access_token, &created.id, &list_patch)
            .await
        {
            Ok(patched) => {
                let _ = self.db.merge_remote_calendar_etag(
                    &created.id,
                    patched.etag.as_deref().or(created.etag.as_deref()),
                );
            }
            Err(ApiError::Unauthorized(m)) => return Err(ApiError::Unauthorized(m)),
            Err(_) => {
                // Queue follow-up patch so color/reminders retry without duplicating POST /calendars.
                let _ = self.db.enqueue_sync_ops(&[NewSyncQueueOp {
                    txn_group_id: Uuid::new_v4().to_string(),
                    step_index: 0,
                    entity_type: SyncQueueEntity::Calendar,
                    entity_id: created.id.clone(),
                    action: SyncQueueAction::Patch,
                    payload_json: json!({
                        "accessRole": AccessRole::Owner.as_str(),
                        "colorId": cal.color_id,
                        "backgroundColor": cal.background_color,
                        "foregroundColor": cal.foreground_color,
                        "defaultReminders": cal.default_reminders,
                    })
                    .to_string(),
                }]);
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn is_unpushed_local_event(&self, event_id: &str) -> Result<bool, ApiError> {
        if !event_id.starts_with("local_") {
            return Ok(false);
        }
        self.db
            .has_pending_create_for_entity(SyncQueueEntity::Event, event_id)
            .map_err(|e| ApiError::Parse(e.message))
    }

    async fn patch_instance_with_fallback(
        &self,
        access_token: &str,
        cal_id: &str,
        target_id: &str,
        current_local_id: &str,
        tz: &str,
        patch_body: &Value,
        expected_etag: Option<&str>,
        create_meet: bool,
        send_updates: Option<SendUpdates>,
        master_and_orig: Option<(&str, &str)>,
        op: &SyncQueueOp,
        payload: &Value,
        remaps: &mut Vec<EntityRemappedPayload>,
    ) -> Result<Option<EventRecord>, ApiError> {
        let first_res = self
            .cal_api
            .patch_event_json(
                access_token,
                cal_id,
                target_id,
                tz,
                patch_body,
                expected_etag,
                create_meet,
                send_updates,
            )
            .await;

        let res = match first_res {
            Err(ApiError::Conflict { .. }) if expected_etag.is_some() => {
                // Silent force-push on 409/412 ETag mismatch (gcalendar wins on local edit).
                self.cal_api
                    .patch_event_json(
                        access_token,
                        cal_id,
                        target_id,
                        tz,
                        patch_body,
                        None,
                        create_meet,
                        send_updates,
                    )
                    .await
            }
            other => other,
        };

        let remote_ev = match res {
            Ok(ev) => ev,
            Err(ref err) if is_not_found_or_gone(err) => {
                let mut found_remote: Option<EventRecord> = None;
                if let Some((master_id, orig_start)) = master_and_orig {
                    let instance_id = match self
                        .cal_api
                        .find_instance_id(access_token, cal_id, master_id, orig_start)
                        .await
                    {
                        Ok(id) => id,
                        Err(ref e) if is_not_found_or_gone(e) => None,
                        Err(e) => return Err(e),
                    };
                    if let Some(real_id) = instance_id {
                        match self
                            .cal_api
                            .patch_event_json(
                                access_token,
                                cal_id,
                                &real_id,
                                tz,
                                patch_body,
                                None,
                                create_meet,
                                send_updates,
                            )
                            .await
                        {
                            Ok(ev) => found_remote = Some(ev),
                            Err(ref e) if is_not_found_or_gone(e) => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
                if let Some(ev) = found_remote {
                    ev
                } else {
                    self.recreate_event_from_op(
                        access_token,
                        cal_id,
                        op,
                        current_local_id,
                        payload,
                        create_meet,
                        send_updates,
                        remaps,
                    )
                    .await?;
                    return Ok(None);
                }
            }
            Err(e) => return Err(e),
        };

        if current_local_id != remote_ev.id {
            self.db
                .remap_event_id(current_local_id, &remote_ev.id)
                .map_err(|e| ApiError::Parse(e.message))?;
        }
        Ok(Some(remote_ev))
    }

    async fn execute_single_op(
        &self,
        access_token: &str,
        op: &SyncQueueOp,
        _now: DateTime<Utc>,
        force_no_etag: bool,
    ) -> Result<OpOutcome, ApiError> {
        let payload: Value =
            serde_json::from_str(&op.payload_json).map_err(|e| ApiError::Parse(e.to_string()))?;
        let mut remaps = Vec::new();

        match op.entity_type {
            SyncQueueEntity::Calendar => {
                let effective_id = self.db.resolve_calendar_id(&op.entity_id);
                match op.action {
                    SyncQueueAction::Create => {
                        let local_cal = self
                            .db
                            .get_calendar_including_deleted(&effective_id)
                            .map_err(|e| ApiError::Parse(e.message))?;
                        if local_cal.as_ref().is_some_and(|c| c.deleted_at.is_some()) {
                            return Ok(OpOutcome::Completed(remaps));
                        }
                        let cal: CalendarRecord = local_cal
                            .or_else(|| {
                                payload
                                    .get("calendar")
                                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                            })
                            .ok_or_else(|| {
                                ApiError::Parse("Missing calendar for create op".to_string())
                            })?;

                        if effective_id.starts_with("local_cal_") {
                            self.create_and_configure_calendar(
                                access_token,
                                &effective_id,
                                &cal,
                                &mut remaps,
                            )
                            .await?;
                        } else {
                            self.apply_calendar_list_settings_after_create(
                                access_token,
                                &cal,
                                &cal,
                            )
                            .await?;
                        }
                    }
                    SyncQueueAction::Patch | SyncQueueAction::Update => {
                        let local_cal = self
                            .db
                            .get_calendar_including_deleted(&effective_id)
                            .map_err(|e| ApiError::Parse(e.message))?;
                        if effective_id.starts_with("local_cal_") {
                            if self
                                .db
                                .has_pending_create_for_entity(
                                    SyncQueueEntity::Calendar,
                                    &effective_id,
                                )
                                .map_err(|e| ApiError::Parse(e.message))?
                            {
                                return Ok(OpOutcome::Deferred);
                            }
                            if local_cal.as_ref().is_some_and(|c| c.deleted_at.is_some()) {
                                return Ok(OpOutcome::Completed(remaps));
                            }
                            let cal_for_create: CalendarRecord = local_cal
                                .or_else(|| {
                                    payload
                                        .get("calendar")
                                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                                })
                                .ok_or_else(|| {
                                    ApiError::Parse(
                                        "Missing calendar for deferred create".to_string(),
                                    )
                                })?;
                            self.create_and_configure_calendar(
                                access_token,
                                &effective_id,
                                &cal_for_create,
                                &mut remaps,
                            )
                            .await?;
                            return Ok(OpOutcome::Completed(remaps));
                        }

                        if local_cal.as_ref().is_some_and(|c| c.deleted_at.is_some()) {
                            return Ok(OpOutcome::Completed(remaps));
                        }

                        let access_role = local_cal
                            .as_ref()
                            .map(|c| c.access_role)
                            .or_else(|| {
                                payload
                                    .get("accessRole")
                                    .and_then(|v| v.as_str())
                                    .map(AccessRole::from_db)
                            })
                            .unwrap_or(AccessRole::Owner);

                        let summary = payload.get("summary").and_then(|v| v.as_str());
                        let description = payload.get("description").and_then(|v| v.as_str());
                        let has_color_change = payload.get("colorId").is_some()
                            || payload.get("backgroundColor").is_some()
                            || payload.get("foregroundColor").is_some();
                        let color_id = payload
                            .get("colorId")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let background_color = payload
                            .get("backgroundColor")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let foreground_color = payload
                            .get("foregroundColor")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let default_reminders: Option<Vec<ReminderRule>> = payload
                            .get("defaultReminders")
                            .and_then(|v| serde_json::from_value(v.clone()).ok());

                        let mut recreated = false;
                        if access_role == AccessRole::Owner
                            && (summary.is_some() || description.is_some())
                        {
                            match self
                                .cal_api
                                .patch_calendar_metadata(
                                    access_token,
                                    &effective_id,
                                    summary,
                                    description,
                                    None,
                                )
                                .await
                            {
                                Ok(patched) => {
                                    let _ = self
                                        .db
                                        .merge_remote_calendar_etag(&effective_id, patched.etag.as_deref());
                                }
                                Err(ref err) if is_not_found_or_gone(err) => {
                                    if let Some(cal) = local_cal.as_ref().filter(|c| !c.is_primary) {
                                        self.create_and_configure_calendar(
                                            access_token,
                                            &effective_id,
                                            cal,
                                            &mut remaps,
                                        )
                                        .await?;
                                        recreated = true;
                                    } else {
                                        return Err(err.clone());
                                    }
                                }
                                Err(e) => return Err(e),
                            }
                        }

                        if !recreated
                            && ((access_role != AccessRole::Owner && summary.is_some())
                                || has_color_change
                                || default_reminders.is_some())
                        {
                            let list_patch = CalendarListPatch {
                                summary_override: if access_role != AccessRole::Owner {
                                    summary.map(str::to_string)
                                } else {
                                    None
                                },
                                color_id: color_id.clone(),
                                background_color: if color_id.is_none() && has_color_change {
                                    background_color
                                } else {
                                    None
                                },
                                foreground_color: if color_id.is_none() && has_color_change {
                                    foreground_color
                                } else {
                                    None
                                },
                                default_reminders,
                            };
                            match self
                                .cal_api
                                .patch_calendar_list_entry(access_token, &effective_id, &list_patch)
                                .await
                            {
                                Ok(patched) => {
                                    let _ = self
                                        .db
                                        .merge_remote_calendar_etag(&effective_id, patched.etag.as_deref());
                                }
                                Err(ref err) if is_not_found_or_gone(err) => {
                                    if access_role == AccessRole::Owner {
                                        if let Some(cal) =
                                            local_cal.as_ref().filter(|c| !c.is_primary)
                                        {
                                            self.create_and_configure_calendar(
                                                access_token,
                                                &effective_id,
                                                cal,
                                                &mut remaps,
                                            )
                                            .await?;
                                        } else {
                                            return Err(err.clone());
                                        }
                                    } else {
                                        let now_iso =
                                            Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
                                        let _ = self.db.soft_delete_calendar(&effective_id, &now_iso);
                                    }
                                }
                                Err(e) => return Err(e),
                            }
                        }
                    }
                    SyncQueueAction::Delete => {
                        if effective_id == "primary" {
                            return Ok(OpOutcome::Completed(remaps));
                        }
                        if effective_id.starts_with("local_cal_") {
                            if self
                                .db
                                .has_pending_create_for_entity(
                                    SyncQueueEntity::Calendar,
                                    &effective_id,
                                )
                                .map_err(|e| ApiError::Parse(e.message))?
                            {
                                let _ = self.db.delete_sync_ops_for_entity(
                                    SyncQueueEntity::Calendar,
                                    &effective_id,
                                );
                            }
                            return Ok(OpOutcome::Completed(remaps));
                        }
                        let access_role = payload
                            .get("accessRole")
                            .and_then(|v| v.as_str())
                            .map(AccessRole::from_db)
                            .or_else(|| {
                                self.db
                                    .get_calendar_including_deleted(&effective_id)
                                    .ok()
                                    .flatten()
                                    .map(|c| c.access_role)
                            })
                            .unwrap_or(AccessRole::Owner);

                        if access_role == AccessRole::Owner {
                            self.cal_api.delete_calendar(access_token, &effective_id).await?;
                        } else {
                            self.cal_api
                                .unsubscribe_calendar(access_token, &effective_id)
                                .await?;
                        }
                    }
                    SyncQueueAction::Rsvp | SyncQueueAction::ReparentException => {}
                }
            }
            SyncQueueEntity::Event => {
                let raw_cal_id = payload
                    .get("calendarId")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| ApiError::Parse("Missing calendarId in queue payload".to_string()))?;
                let cal_id_owned = self.db.resolve_calendar_id(raw_cal_id);
                let cal_id = cal_id_owned.as_str();
                let source_cal_id_owned = payload
                    .get("sourceCalendarId")
                    .and_then(|v| v.as_str())
                    .map(|s| self.db.resolve_calendar_id(s));

                for check_cal in [Some(cal_id), source_cal_id_owned.as_deref()]
                    .into_iter()
                    .flatten()
                {
                    if check_cal.starts_with("local_cal_") {
                        if self
                            .db
                            .has_pending_create_for_entity(SyncQueueEntity::Calendar, check_cal)
                            .map_err(|e| ApiError::Parse(e.message))?
                        {
                            return Ok(OpOutcome::Deferred);
                        }
                        if self
                            .db
                            .get_calendar_including_deleted(check_cal)
                            .map_err(|e| ApiError::Parse(e.message))?
                            .is_some_and(|c| c.deleted_at.is_some())
                        {
                            return Ok(OpOutcome::Completed(remaps));
                        }
                    }
                }

                let send_updates = payload
                    .get("sendUpdates")
                    .and_then(|v| v.as_str())
                    .and_then(SendUpdates::from_db);
                let create_meet = payload
                    .get("createMeet")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let expected_etag = if force_no_etag {
                    None
                } else {
                    payload.get("expectedEtag").and_then(|v| v.as_str())
                };

                match op.action {
                    SyncQueueAction::Create => {
                        let mut ev: EventRecord = payload
                            .get("event")
                            .and_then(|v| serde_json::from_value(v.clone()).ok())
                            .or_else(|| self.db.get_event(&op.entity_id).ok().flatten())
                            .ok_or_else(|| ApiError::Parse("Missing event for create op".to_string()))?;
                        ev.calendar_id = cal_id.to_string();

                        let remote_ev = self
                            .cal_api
                            .create_event(access_token, cal_id, &ev, create_meet, send_updates)
                            .await?;

                        self.finish_remote_event_create(
                            access_token,
                            cal_id,
                            op,
                            &op.entity_id,
                            send_updates,
                            remote_ev,
                            &mut remaps,
                        )
                        .await?;
                    }
                    SyncQueueAction::Patch | SyncQueueAction::Update => {
                        let effective_id = self.db.resolve_event_id(&op.entity_id);
                        let local_ev = self.db.get_event(&effective_id).ok().flatten();
                        let resolved_master_id = payload
                            .get("masterId")
                            .and_then(|v| v.as_str())
                            .map(|raw| self.db.resolve_event_id(raw));
                        if let Some(ref master_id) = resolved_master_id {
                            if self.is_unpushed_local_event(master_id)? {
                                return Ok(OpOutcome::Deferred);
                            }
                        }
                        let master_and_orig = resolved_master_id
                            .as_deref()
                            .zip(payload.get("originalStartTime").and_then(|v| v.as_str()));

                        if effective_id.starts_with("local_") && master_and_orig.is_none() {
                            if self.is_unpushed_local_event(&effective_id)? {
                                return Ok(OpOutcome::Deferred);
                            }
                            let mut ev_for_create: EventRecord = local_ev
                                .clone()
                                .or_else(|| {
                                    payload
                                        .get("event")
                                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                                })
                                .ok_or_else(|| {
                                    ApiError::Parse("Missing event for deferred create".to_string())
                                })?;
                            ev_for_create.calendar_id = cal_id.to_string();
                            let remote_ev = self
                                .cal_api
                                .create_event(
                                    access_token,
                                    cal_id,
                                    &ev_for_create,
                                    create_meet,
                                    send_updates,
                                )
                                .await?;
                            self.finish_remote_event_create(
                                access_token,
                                cal_id,
                                op,
                                &effective_id,
                                send_updates,
                                remote_ev,
                                &mut remaps,
                            )
                            .await?;
                            return Ok(OpOutcome::Completed(remaps));
                        }

                        let patch_body = if let Some(ev_val) = payload.get("event") {
                            let ev: EventRecord = serde_json::from_value(ev_val.clone())
                                .map_err(|e| ApiError::Parse(e.to_string()))?;
                            event_to_google_patch_json(&ev, create_meet)
                        } else {
                            let mut obj = json!({});
                            if let Some(rrule) = payload.get("rrule").and_then(|v| v.as_str()) {
                                let mut lines =
                                    vec![format!("RRULE:{}", rrule.trim_start_matches("RRULE:"))];
                                if let Some(ex) = payload.get("exdate").and_then(|v| v.as_array()) {
                                    let strs: Vec<&str> = ex.iter().filter_map(|x| x.as_str()).collect();
                                    if !strs.is_empty() {
                                        lines.push(format!("EXDATE:{}", strs.join(",")));
                                    }
                                }
                                if let Some(rd) = payload.get("rdate").and_then(|v| v.as_array()) {
                                    let strs: Vec<&str> = rd.iter().filter_map(|x| x.as_str()).collect();
                                    if !strs.is_empty() {
                                        lines.push(format!("RDATE:{}", strs.join(",")));
                                    }
                                }
                                obj["recurrence"] = json!(lines);
                            }
                            obj
                        };

                        let tz = self.resolve_event_tz(cal_id, local_ev.as_ref());
                        let moved = if let Some(src) = source_cal_id_owned.as_deref() {
                            if src != cal_id {
                                match self
                                    .cal_api
                                    .move_event(
                                        access_token,
                                        src,
                                        &effective_id,
                                        cal_id,
                                        &tz,
                                        send_updates,
                                    )
                                    .await
                                {
                                    Ok(_) => true,
                                    Err(ref e) if is_not_found_or_gone(e) => false,
                                    Err(e) => return Err(e),
                                }
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        let effective_etag = if moved || force_no_etag { None } else { expected_etag };

                        if let Some(remote_ev) = self
                            .patch_instance_with_fallback(
                                access_token,
                                cal_id,
                                &effective_id,
                                &effective_id,
                                &tz,
                                &patch_body,
                                effective_etag,
                                create_meet,
                                send_updates,
                                master_and_orig,
                                op,
                                &payload,
                                &mut remaps,
                            )
                            .await?
                        {
                            if effective_id != remote_ev.id {
                                remaps.push(EntityRemappedPayload {
                                    entity_type: "event".to_string(),
                                    old_id: effective_id.clone(),
                                    new_id: remote_ev.id.clone(),
                                    calendar_id: Some(cal_id.to_string()),
                                });
                            }
                            self.persist_patched_remote_event(&op.id, effective_etag, remote_ev)?;
                        }
                    }
                    SyncQueueAction::ReparentException => {
                        let raw_master_id = payload
                            .get("masterId")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| ApiError::Parse("Missing masterId for reparent".to_string()))?;
                        let master_id = self.db.resolve_event_id(raw_master_id);
                        if self.is_unpushed_local_event(&master_id)? {
                            return Ok(OpOutcome::Deferred);
                        }
                        let orig_start = payload
                            .get("originalStartTime")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| ApiError::Parse("Missing originalStartTime".to_string()))?;
                        let effective_id = self.db.resolve_event_id(&op.entity_id);
                        let mut ev: EventRecord = payload
                            .get("event")
                            .and_then(|v| serde_json::from_value(v.clone()).ok())
                            .or_else(|| self.db.get_event(&effective_id).ok().flatten())
                            .ok_or_else(|| ApiError::Parse("Missing event for reparent".to_string()))?;
                        ev.calendar_id = cal_id.to_string();
                        ev.recurring_event_id = Some(master_id.clone());
                        ev.original_start_time = Some(orig_start.to_string());

                        // Patch the virtual instance on the NEW master (not POST with recurringEventId or old master's exception ID).
                        let target_instance_id = google_instance_id(&master_id, orig_start, ev.is_all_day);
                        let body = event_to_google_patch_json(&ev, create_meet);
                        if let Some(remote_ev) = self
                            .patch_instance_with_fallback(
                                access_token,
                                cal_id,
                                &target_instance_id,
                                &effective_id,
                                &ev.start_tz,
                                &body,
                                None,
                                create_meet,
                                send_updates,
                                Some((master_id.as_str(), orig_start)),
                                op,
                                &payload,
                                &mut remaps,
                            )
                            .await?
                        {
                            if effective_id != remote_ev.id {
                                remaps.push(EntityRemappedPayload {
                                    entity_type: "event".to_string(),
                                    old_id: effective_id.clone(),
                                    new_id: remote_ev.id.clone(),
                                    calendar_id: Some(cal_id.to_string()),
                                });
                            }
                            self.persist_patched_remote_event(&op.id, None, remote_ev)?;
                        }
                    }
                    SyncQueueAction::Rsvp => {
                        let effective_id = self.db.resolve_event_id(&op.entity_id);
                        let attendees = payload.get("attendees").cloned().unwrap_or_else(|| json!([]));
                        let patch_body = json!({ "attendees": attendees });
                        let resolved_master_id = payload
                            .get("masterId")
                            .and_then(|v| v.as_str())
                            .map(|raw| self.db.resolve_event_id(raw));
                        if let Some(ref master_id) = resolved_master_id {
                            if self.is_unpushed_local_event(master_id)? {
                                return Ok(OpOutcome::Deferred);
                            }
                        }
                        let master_and_orig = resolved_master_id
                            .as_deref()
                            .zip(payload.get("originalStartTime").and_then(|v| v.as_str()));
                        let local_ev = self.db.get_event(&effective_id).ok().flatten();
                        let tz = self.resolve_event_tz(cal_id, local_ev.as_ref());
                        if let Some(remote_ev) = self
                            .patch_instance_with_fallback(
                                access_token,
                                cal_id,
                                &effective_id,
                                &effective_id,
                                &tz,
                                &patch_body,
                                None,
                                false,
                                None,
                                master_and_orig,
                                op,
                                &payload,
                                &mut remaps,
                            )
                            .await?
                        {
                            if effective_id != remote_ev.id {
                                remaps.push(EntityRemappedPayload {
                                    entity_type: "event".to_string(),
                                    old_id: effective_id.clone(),
                                    new_id: remote_ev.id.clone(),
                                    calendar_id: Some(cal_id.to_string()),
                                });
                            }
                            self.persist_patched_remote_event(&op.id, None, remote_ev)?;
                        }
                    }
                    SyncQueueAction::Delete => {
                        let effective_id = self.db.resolve_event_id(&op.entity_id);
                        self.cal_api
                            .delete_event(access_token, cal_id, &effective_id, send_updates)
                            .await?;
                    }
                }
            }
            SyncQueueEntity::TaskList => {}
            SyncQueueEntity::Task => {
                let tl_id = payload
                    .get("taskListId")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| ApiError::Parse("Missing taskListId".to_string()))?;
                match op.action {
                    SyncQueueAction::Create => {
                        let task: TaskRecord = payload
                            .get("task")
                            .and_then(|v| serde_json::from_value(v.clone()).ok())
                            .or_else(|| self.db.get_task(&op.entity_id).ok().flatten())
                            .ok_or_else(|| ApiError::Parse("Missing task for create".to_string()))?;
                        let remote = self.tasks_api.create_task(access_token, tl_id, &task).await?;
                        if op.entity_id != remote.id {
                            self.db
                                .remap_task_id(&op.entity_id, &remote.id)
                                .map_err(|e| ApiError::Parse(e.message))?;
                            remaps.push(EntityRemappedPayload {
                                entity_type: "task".to_string(),
                                old_id: op.entity_id.clone(),
                                new_id: remote.id.clone(),
                                calendar_id: Some(tl_id.to_string()),
                            });
                        }
                        let current_local = self
                            .db
                            .get_task_including_deleted(&remote.id)
                            .map_err(|e| ApiError::Parse(e.message))?;
                        if current_local.as_ref().is_some_and(|t| t.deleted_at.is_some()) {
                            self.tasks_api
                                .delete_task(access_token, tl_id, &remote.id)
                                .await?;
                        } else {
                            self.persist_synced_task(&op.id, &remote)?;
                        }
                    }
                    SyncQueueAction::Update | SyncQueueAction::Patch => {
                        let effective_id = self.db.resolve_task_id(&op.entity_id);
                        if effective_id.starts_with("local_") {
                            if self
                                .db
                                .has_pending_create_for_entity(
                                    SyncQueueEntity::Task,
                                    &effective_id,
                                )
                                .map_err(|e| ApiError::Parse(e.message))?
                            {
                                return Ok(OpOutcome::Deferred);
                            }
                            let task_for_create: TaskRecord = self
                                .db
                                .get_task(&effective_id)
                                .ok()
                                .flatten()
                                .or_else(|| {
                                    payload
                                        .get("task")
                                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                                })
                                .ok_or_else(|| {
                                    ApiError::Parse("Missing task for deferred create".to_string())
                                })?;
                            let remote = self
                                .tasks_api
                                .create_task(access_token, tl_id, &task_for_create)
                                .await?;
                            if effective_id != remote.id {
                                self.db
                                    .remap_task_id(&effective_id, &remote.id)
                                    .map_err(|e| ApiError::Parse(e.message))?;
                                remaps.push(EntityRemappedPayload {
                                    entity_type: "task".to_string(),
                                    old_id: effective_id.clone(),
                                    new_id: remote.id.clone(),
                                    calendar_id: Some(tl_id.to_string()),
                                });
                            }
                            self.persist_synced_task(&op.id, &remote)?;
                            return Ok(OpOutcome::Completed(remaps));
                        }
                        let local_including_del = self
                            .db
                            .get_task_including_deleted(&effective_id)
                            .map_err(|e| ApiError::Parse(e.message))?;
                        if local_including_del
                            .as_ref()
                            .is_some_and(|t| t.deleted_at.is_some())
                        {
                            return Ok(OpOutcome::Completed(remaps));
                        }
                        let mut task: TaskRecord = payload
                            .get("task")
                            .and_then(|v| serde_json::from_value(v.clone()).ok())
                            .or(local_including_del)
                            .ok_or_else(|| ApiError::Parse("Missing task for update".to_string()))?;
                        task.id = effective_id.clone();
                        let remote = match self
                            .tasks_api
                            .patch_task(access_token, tl_id, &effective_id, &task)
                            .await
                        {
                            Ok(t) => t,
                            Err(ref err) if is_not_found_or_gone(err) => {
                                let recreated =
                                    self.tasks_api.create_task(access_token, tl_id, &task).await?;
                                if effective_id != recreated.id {
                                    self.db
                                        .remap_task_id(&effective_id, &recreated.id)
                                        .map_err(|e| ApiError::Parse(e.message))?;
                                    remaps.push(EntityRemappedPayload {
                                        entity_type: "task".to_string(),
                                        old_id: effective_id.clone(),
                                        new_id: recreated.id.clone(),
                                        calendar_id: Some(tl_id.to_string()),
                                    });
                                }
                                recreated
                            }
                            Err(e) => return Err(e),
                        };
                        self.persist_synced_task(&op.id, &remote)?;
                    }
                    SyncQueueAction::Delete => {
                        let effective_id = self.db.resolve_task_id(&op.entity_id);
                        self.tasks_api
                            .delete_task(access_token, tl_id, &effective_id)
                            .await?;
                    }
                    SyncQueueAction::Rsvp | SyncQueueAction::ReparentException => {}
                }
            }
        }
        Ok(OpOutcome::Completed(remaps))
    }

    async fn handle_push_conflict(
        &self,
        access_token: &str,
        op: &SyncQueueOp,
        _status: u16,
        _body: &str,
        now: DateTime<Utc>,
    ) -> Result<OpOutcome, ApiError> {
        match self.execute_single_op(access_token, op, now, true).await {
            Err(ApiError::Conflict { status, body }) => Err(ApiError::Retryable {
                status,
                body,
                retry_after: None,
            }),
            other => other,
        }
    }

    /// Standard pull: always refreshes the `list_calendar_list` metadata
    /// snapshot. `SyncEngine::pull_all` keeps its historical behavior for
    /// existing callers/tests; the sync worker uses
    /// [`SyncEngine::pull_all_with_metadata_cadence`] to skip the metadata
    /// fetch on regular interval polls while the snapshot is fresh.
    pub async fn pull_all(
        &self,
        access_token: &str,
        only_calendar_id: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<bool, AppError> {
        self.pull_all_with_metadata_cadence(access_token, only_calendar_id, now, true)
            .await
    }

    /// Pull with an explicit calendar-metadata cadence. When
    /// `refresh_calendar_metadata` is false, the `list_calendar_list` fetch is
    /// skipped and the locally stored calendar set (with its local
    /// preferences and sync tokens) is used as-is. Events/freeBusy/tasks are
    /// still pulled every call.
    ///
    /// Honest limitation: with the cadence active, a calendar created on the
    /// remote only appears locally after `CALENDAR_METADATA_TTL_SECS` elapse
    /// or on the next manual/forced sync; per-calendar Gone (404/410)
    /// detection is unaffected and still runs every cycle.
    pub async fn pull_all_with_metadata_cadence(
        &self,
        access_token: &str,
        only_calendar_id: Option<&str>,
        now: DateTime<Utc>,
        refresh_calendar_metadata: bool,
    ) -> Result<bool, AppError> {
        let mut any_changed = false;

        // 1. Pull calendar list (preserving local preferences & sync tokens),
        //    unless the caller says the snapshot is fresh enough to reuse.
        if refresh_calendar_metadata {
            let remote_cals = self
                .cal_api
                .list_calendar_list(access_token)
                .await
                .map_err(api_error_to_app_error)?;
            if upsert_remote_calendars_preserving_prefs(&self.db, remote_cals)? {
                any_changed = true;
            }
        }

        // 2. Sync events ONLY for is_selected = true Google calendars (or specific lazy-synced calendar).
        //    Fetch phase: bounded parallel (PULL_CONCURRENCY). No DB writes happen here.
        let current_cals = self.db.list_calendars()?;
        let target_cals: Vec<CalendarRecord> = current_cals
            .into_iter()
            .filter(|cal| {
                cal.provenance == Provenance::Google
                    && cal.is_selected
                    && only_calendar_id
                        .map(|target_id| cal.id == target_id)
                        .unwrap_or(true)
            })
            .collect();

        let fetches: Vec<_> = target_cals
            .into_iter()
            .enumerate()
            .map(|(index, cal)| {
                let cal_api = self.cal_api.clone();
                let token = access_token.to_string();
                async move { fetch_calendar(cal_api, token, cal, index, now).await }
            })
            .collect();
        let mut cal_outcomes = collect_bounded(fetches, |o: &CalendarFetchOutcome| {
            o.auth_message().is_some()
        })
        .await?;
        cal_outcomes.sort_by_key(|o| o.index);

        // Auth errors win over everything: remaining fetch tasks were aborted
        // inside collect_bounded, and no per-calendar DB writes happen for this
        // phase. Lowest calendar index decides the reported message, which keeps
        // the failure deterministic regardless of completion order.
        if let Some(msg) = cal_outcomes.iter().find_map(CalendarFetchOutcome::auth_message) {
            return Err(AppError::auth(msg));
        }

        // Apply phase: sequential, in the original calendar order — this keeps
        // batch upserts, sync-token writes and sync-issue recording deterministic.
        for outcome in cal_outcomes {
            let cal = outcome.cal;
            match outcome.events {
                Ok(CalendarEventsFetch::Page { page, full_resync }) => {
                    if full_resync {
                        // Cursor-less resync after Gone: clear the stale token
                        // before applying (mirrors the pre-concurrency behavior).
                        self.db.set_calendar_sync_token(&cal.id, None)?;
                    }
                    if apply_pulled_events_with_lww_check(&self.db, page.events, now)? {
                        any_changed = true;
                    }
                    if let Some(next_token) = page.next_sync_token {
                        self.db
                            .set_calendar_sync_token(&cal.id, Some(&next_token))?;
                    }
                    let _ = self.db.clear_sync_issue(SyncIssueScope::Calendar, &cal.id);
                }
                Ok(CalendarEventsFetch::Gone) => {
                    // Even the cursor-less full resync cannot find the calendar:
                    // it is gone on the remote (deleted or suspended). Drop the
                    // local row and keep syncing the rest of the account's calendars.
                    let now_iso = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
                    if cal.is_primary {
                        self.db.soft_delete_calendar(&cal.id, &now_iso)?;
                    } else {
                        self.db.delete_calendar_atomically(&cal.id)?;
                    }
                    let _ = self
                        .db
                        .clear_sync_issue(SyncIssueScope::Calendar, &cal.id);
                }
                Err(e) => {
                    let msg = format!("calendar {}: {}", cal.id, e);
                    let _ = self.db.record_sync_issue(
                        SyncIssueScope::Calendar,
                        &cal.id,
                        &msg,
                        now,
                    );
                }
            }

            // Free/busy display (P35): freeBusyReader calendars pull their
            // busy intervals via POST /freeBusy (window: now -> now + 7 days,
            // UTC) and persist them in the settings kv row `busy:<cal.id>` as
            // a JSON list of RFC3339 pairs. Auth errors were already handled
            // above (batch aborted); other failures record a sync issue and
            // continue with the next calendar.
            if let Some(fb_result) = outcome.freebusy {
                match fb_result {
                    Ok(busy) => {
                        let payload: Vec<(String, String)> = busy
                            .iter()
                            .map(|(s, e)| (s.to_rfc3339(), e.to_rfc3339()))
                            .collect();
                        let json = serde_json::json!(payload).to_string();
                        if self
                            .db
                            .set_setting_raw(&format!("busy:{}", cal.id), &json)
                            .is_ok()
                        {
                            any_changed = true;
                        }
                        let _ = self.db.clear_sync_issue(SyncIssueScope::Calendar, &cal.id);
                    }
                    Err(ApiError::Unauthorized(m)) => {
                        // Unreachable: auth outcomes abort the phase before apply.
                        return Err(AppError::auth(m));
                    }
                    Err(e) => {
                        let msg = format!("calendar {} freeBusy: {}", cal.id, e);
                        let _ = self.db.record_sync_issue(
                            SyncIssueScope::Calendar,
                            &cal.id,
                            &msg,
                            now,
                        );
                    }
                }
            }
        }

        // 3. Pull Google Task Lists & Tasks (when full pull)
        if only_calendar_id.is_none() {
            match self.tasks_api.list_task_lists(access_token).await {
                Ok(lists) => {
                    let _ = self.db.clear_sync_issue(SyncIssueScope::Tasks, "tasks");
                    for tl in &lists {
                        self.db.upsert_task_list(tl)?;
                    }
                    // Fetch phase: bounded parallel per-list list_tasks. No DB
                    // writes happen inside the fetches.
                    let fetches: Vec<_> = lists
                        .into_iter()
                        .enumerate()
                        .map(|(index, tl)| {
                            let tasks_api = self.tasks_api.clone();
                            let token = access_token.to_string();
                            async move {
                                let tasks = tasks_api.list_tasks(&token, &tl.id).await;
                                TaskListFetchOutcome { index, tl, tasks }
                            }
                        })
                        .collect();
                    let mut tl_outcomes = collect_bounded(fetches, |o: &TaskListFetchOutcome| {
                        o.auth_message().is_some()
                    })
                    .await?;
                    tl_outcomes.sort_by_key(|o| o.index);

                    if let Some(msg) =
                        tl_outcomes.iter().find_map(TaskListFetchOutcome::auth_message)
                    {
                        return Err(AppError::auth(msg));
                    }

                    // Apply phase: sequential, in the original list order.
                    for outcome in tl_outcomes {
                        let tl = outcome.tl;
                        match outcome.tasks {
                            Ok(tasks) => {
                                let _ = self
                                    .db
                                    .clear_sync_issue(SyncIssueScope::TaskList, &tl.id);
                                if apply_pulled_tasks_with_lww_check(&self.db, tasks, now)? {
                                    any_changed = true;
                                }
                            }
                            Err(ApiError::Unauthorized(m)) => {
                                // Unreachable: auth outcomes abort the phase before apply.
                                return Err(AppError::auth(m));
                            }
                            Err(e) => {
                                let msg = format!("tasks list {}: {}", tl.id, e);
                                let _ = self.db.record_sync_issue(
                                    SyncIssueScope::TaskList,
                                    &tl.id,
                                    &msg,
                                    now,
                                );
                            }
                        }
                    }
                }
                Err(ApiError::Unauthorized(m)) => return Err(AppError::auth(m)),
                Err(e) => {
                    let msg = format!("tasks: {}", e);
                    let _ = self
                        .db
                        .record_sync_issue(SyncIssueScope::Tasks, "tasks", &msg, now);
                }
            }
        }

        // 4. Prune expired 30-day conflicts
        let now_iso = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        self.db.prune_expired_conflicts(&now_iso)?;

        Ok(any_changed)
    }
}

pub fn apply_pulled_event_with_lww_check(
    db: &Db,
    remote_ev: EventRecord,
    _now: DateTime<Utc>,
) -> Result<bool, AppError> {
    let resolved_cal_id = db.resolve_calendar_id(&remote_ev.calendar_id);
    if db.has_pending_queue_for_entity(SyncQueueEntity::Event, &remote_ev.id)?
        || db.has_pending_queue_for_entity(SyncQueueEntity::Calendar, &resolved_cal_id)?
    {
        return Ok(false);
    }
    db.upsert_event(&remote_ev)?;
    Ok(true)
}

/// Read the free/busy ranges stored by the sync engine — settings kv rows
/// `busy:<calendar_id>` (JSON `[["ISO","ISO"], ...]`) for calendars whose
/// access role is freeBusyReader. Non-freeBusyReader calendars are ignored;
/// unparseable rows / entries are skipped silently.
pub fn load_busy_ranges(
    db: &Db,
    calendars: &[CalendarRecord],
) -> Vec<(String, DateTime<Utc>, DateTime<Utc>)> {
    let mut out = Vec::new();
    for cal in calendars {
        if cal.access_role != AccessRole::FreeBusyReader {
            continue;
        }
        let Ok(Some(raw)) = db.get_setting_raw(&format!("busy:{}", cal.id)) else {
            continue;
        };
        let Ok(pairs) = serde_json::from_str::<Vec<(String, String)>>(&raw) else {
            continue;
        };
        for (s, e) in pairs {
            let s = DateTime::parse_from_rfc3339(&s)
                .map(|d| d.with_timezone(&Utc))
                .ok();
            let e = DateTime::parse_from_rfc3339(&e)
                .map(|d| d.with_timezone(&Utc))
                .ok();
            if let (Some(s), Some(e)) = (s, e) {
                out.push((cal.id.clone(), s, e));
            }
        }
    }
    out
}

/// Batch variant of `apply_pulled_event_with_lww_check`: pre-fetches pending
/// queue ids for the whole page in one SELECT per entity type, skips events
/// whose own id OR resolved calendar id has a pending queue entry, then upserts
/// the survivors in a single transaction. Returns true when at least one event
/// was written. Per-row semantics match the single-row path.
pub fn apply_pulled_events_with_lww_check(
    db: &Db,
    remote_events: Vec<EventRecord>,
    _now: DateTime<Utc>,
) -> Result<bool, AppError> {
    if remote_events.is_empty() {
        return Ok(false);
    }
    let resolved_cal_ids: Vec<String> = remote_events
        .iter()
        .map(|ev| db.resolve_calendar_id(&ev.calendar_id))
        .collect();
    let event_ids: Vec<&str> = remote_events.iter().map(|ev| ev.id.as_str()).collect();
    let pending_events = db.pending_queue_entity_ids(SyncQueueEntity::Event, &event_ids)?;
    let unique_cal_ids: Vec<&str> = {
        let mut v: Vec<&str> = resolved_cal_ids.iter().map(String::as_str).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let pending_cals = db.pending_queue_entity_ids(SyncQueueEntity::Calendar, &unique_cal_ids)?;
    let to_upsert: Vec<EventRecord> = remote_events
        .into_iter()
        .zip(resolved_cal_ids.iter())
        .filter(|(ev, cal_id)| {
            !pending_events.contains(&ev.id) && !pending_cals.contains(*cal_id)
        })
        .map(|(ev, _)| ev)
        .collect();
    db.upsert_events_batch(&to_upsert)
}

pub fn apply_pulled_task_with_lww_check(
    db: &Db,
    remote_task: TaskRecord,
    _now: DateTime<Utc>,
) -> Result<bool, AppError> {
    if db.has_pending_queue_for_entity(SyncQueueEntity::Task, &remote_task.id)? {
        return Ok(false);
    }
    db.upsert_task(&remote_task)?;
    Ok(true)
}

/// Batch variant of `apply_pulled_task_with_lww_check`: pre-fetches pending
/// queue ids for the whole page in one SELECT, skips tasks with a pending
/// queue entry, then upserts the survivors in a single transaction. Returns
/// true when at least one task was written.
pub fn apply_pulled_tasks_with_lww_check(
    db: &Db,
    remote_tasks: Vec<TaskRecord>,
    _now: DateTime<Utc>,
) -> Result<bool, AppError> {
    if remote_tasks.is_empty() {
        return Ok(false);
    }
    let task_ids: Vec<&str> = remote_tasks.iter().map(|t| t.id.as_str()).collect();
    let pending = db.pending_queue_entity_ids(SyncQueueEntity::Task, &task_ids)?;
    let to_upsert: Vec<TaskRecord> = remote_tasks
        .into_iter()
        .filter(|t| !pending.contains(&t.id))
        .collect();
    db.upsert_tasks_batch(&to_upsert)
}

pub fn restore_conflict(db: &Db, conflict_id: &str) -> Result<(), AppError> {
    let conflict = db
        .get_conflict(conflict_id)?
        .ok_or_else(|| AppError::not_found("Sync conflict not found"))?;
    let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

    match conflict.entity_type {
        ConflictEntityType::Event => {
            let mut local_ev: EventRecord = serde_json::from_str(&conflict.local_snapshot_json)?;
            let current_etag = db
                .get_event_including_deleted(&conflict.entity_id)?
                .and_then(|e| e.etag);
            local_ev.etag = current_etag;
            local_ev.updated_at = now_iso;
            local_ev.deleted_at = None;
            db.upsert_event(&local_ev)?;

            db.enqueue_sync_ops(&[NewSyncQueueOp {
                txn_group_id: Uuid::new_v4().to_string(),
                step_index: 0,
                entity_type: SyncQueueEntity::Event,
                entity_id: local_ev.id.clone(),
                action: SyncQueueAction::Patch,
                payload_json: json!({
                    "calendarId": local_ev.calendar_id,
                    "event": local_ev,
                    "expectedEtag": local_ev.etag,
                })
                .to_string(),
            }])?;
        }
        ConflictEntityType::Calendar => {
            let mut local_cal: CalendarRecord =
                serde_json::from_str(&conflict.local_snapshot_json)?;
            local_cal.updated_at = now_iso;
            db.upsert_calendar(&local_cal)?;
        }
        ConflictEntityType::Task => {
            let mut local_task: TaskRecord = serde_json::from_str(&conflict.local_snapshot_json)?;
            local_task.updated_at = now_iso;
            local_task.deleted_at = None;
            db.upsert_task(&local_task)?;
            db.enqueue_sync_ops(&[NewSyncQueueOp {
                txn_group_id: Uuid::new_v4().to_string(),
                step_index: 0,
                entity_type: SyncQueueEntity::Task,
                entity_id: local_task.id.clone(),
                action: SyncQueueAction::Patch,
                payload_json: json!({
                    "taskListId": local_task.task_list_id,
                    "task": local_task,
                })
                .to_string(),
            }])?;
        }
    }

    db.update_conflict_status(conflict_id, ConflictStatus::Restored)?;
    Ok(())
}

pub fn dismiss_conflict(db: &Db, conflict_id: &str) -> Result<(), AppError> {
    db.update_conflict_status(conflict_id, ConflictStatus::Dismissed)
}

pub fn refresh_sync_status_counts(db: &Db, lock: &RwLock<SyncStatusDto>) -> SyncStatusDto {
    let pending = db.count_pending_sync_ops().unwrap_or(0);
    let conflicts = db.count_open_conflicts().unwrap_or(0);
    let mut guard = lock.write().expect("sync_status rwlock poisoned");
    guard.pending_queue_count = pending;
    guard.open_conflicts_count = conflicts;
    guard.clone()
}

/// 0.24.0 overlay data source: append one timestamped sync diagnostic line to
/// the persisted log ring (best-effort — a log failure never breaks sync).
fn push_sync_log(db: &Db, text: &str) {
    let now = Utc::now();
    let ts = now.format("%H:%M:%S").to_string();
    let line = format!("{ts} {text}");
    let _ = db.append_sync_log_lines(&[line], now);
}

fn mark_oauth_expired(app: &AppHandle, state: &AppState, msg: String) {
    if let Ok(mut oauth) = load_oauth_status(&KeyringStore) {
        oauth.last_error = Some(msg.clone());
        *state.oauth_status.write().expect("oauth rwlock") = oauth.clone();
        let _ = app.emit("gcal://oauth-state", &oauth);
    }
    {
        let mut guard = state.sync_status.write().expect("sync rwlock");
        guard.state = SyncStateKind::Error;
        guard.last_error = Some(msg);
    }
    let sync_dto = refresh_sync_status_counts(&state.db, &state.sync_status);
    let _ = app.emit("gcal://sync-status", &sync_dto);
}

async fn run_cycle_once(
    engine: &SyncEngine,
    token: &str,
    pull_cal_id: Option<Option<&str>>,
    now: DateTime<Utc>,
    refresh_calendar_metadata: bool,
) -> Result<(FlushOutcome, bool), AppError> {
    let flush_outcome = engine.flush_queue_with_remaps(token, now).await?;
    let pulled = match pull_cal_id {
        Some(cal_id) => {
            engine
                .pull_all_with_metadata_cadence(token, cal_id, now, refresh_calendar_metadata)
                .await?
        }
        None => false,
    };
    Ok((flush_outcome, pulled))
}

pub fn spawn_sync_worker(app: AppHandle, mut rx: UnboundedReceiver<SyncSignal>) {
    tauri::async_runtime::spawn(async move {
        let mut http = crate::google::proxy::google_http_client();

        let state = app.state::<AppState>();
        let store = KeyringStore;
        let mut engine = SyncEngine::new(state.db.clone(), http.clone(), SyncEndpoints::google_prod());

        let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let _ = state.db.prune_expired_conflicts(&now_iso);
        if let Ok(oauth) = load_oauth_status(&store) {
            *state.oauth_status.write().expect("oauth rwlock") = oauth;
        }
        let initial_sync = refresh_sync_status_counts(&state.db, &state.sync_status);
        let _ = app.emit("gcal://sync-status", &initial_sync);

        let mut last_pull_at: Option<DateTime<Utc>> = None;
        // In-memory calendar-metadata snapshot freshness for the cadence.
        // Not persisted: a worker restart simply refreshes on its first cycle.
        let mut last_metadata_refresh_at: Option<DateTime<Utc>> = None;
        let mut interval = tokio::time::interval(Duration::from_secs(POLL_INTERVAL_SECS));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            if state.tray_quit_requested.load(Ordering::SeqCst) {
                break;
            }

            enum Trigger {
                PushOnly,
                Pull { force: bool, cal_id: Option<String> },
                Disconnect,
                ProxyChanged,
            }

            let trigger = tokio::select! {
                _ = interval.tick() => Trigger::Pull { force: false, cal_id: None },
                msg = rx.recv() => match msg {
                    Some(SyncSignal::PushNow) => Trigger::PushOnly,
                    Some(SyncSignal::PullNow { reason }) => {
                        let force = reason == "manual" || reason == "os_wake" || reason == "oauth";
                        Trigger::Pull { force, cal_id: None }
                    }
                    Some(SyncSignal::SyncCalendar(cal_id)) => {
                        Trigger::Pull { force: true, cal_id: Some(cal_id) }
                    }
                    Some(SyncSignal::Disconnect) => Trigger::Disconnect,
                    Some(SyncSignal::ProxyChanged) => Trigger::ProxyChanged,
                    None => break,
                }
            };

            if matches!(trigger, Trigger::ProxyChanged) {
                http = crate::google::proxy::google_http_client();
                engine = SyncEngine::new(state.db.clone(), http.clone(), SyncEndpoints::google_prod());
                continue;
            }

            if matches!(trigger, Trigger::Disconnect) {
                if let Ok(oauth) = load_oauth_status(&store) {
                    *state.oauth_status.write().expect("oauth rwlock") = oauth.clone();
                    let _ = app.emit("gcal://oauth-state", &oauth);
                }
                let sync_dto = refresh_sync_status_counts(&state.db, &state.sync_status);
                let _ = app.emit("gcal://sync-status", &sync_dto);
                continue;
            }

            if let Trigger::Pull { force: false, cal_id: None } = &trigger {
                if let Some(prev) = last_pull_at {
                    if (Utc::now() - prev).num_seconds() < PULL_THROTTLE_SECS {
                        continue;
                    }
                }
            }

            let token = match ensure_valid_access_token(&http, &store, GOOGLE_TOKEN_ENDPOINT).await {
                Ok(AuthTokenOutcome::Valid(t)) => t,
                Ok(AuthTokenOutcome::NotConnected) => continue,
                Ok(AuthTokenOutcome::InvalidGrant(msg)) => {
                    push_sync_log(&state.db, &msg);
                    mark_oauth_expired(&app, &state, msg);
                    continue;
                }
                Err(e) => {
                    push_sync_log(&state.db, &e.message);
                    let mut guard = state.sync_status.write().expect("sync rwlock");
                    guard.state = if e.retryable { SyncStateKind::Offline } else { SyncStateKind::Error };
                    guard.last_error = Some(e.message);
                    let dto = guard.clone();
                    drop(guard);
                    let _ = app.emit("gcal://sync-status", &dto);
                    continue;
                }
            };

            {
                let mut guard = state.sync_status.write().expect("sync rwlock");
                guard.state = SyncStateKind::Syncing;
                guard.last_error = None;
                let dto = guard.clone();
                drop(guard);
                let _ = app.emit("gcal://sync-status", &dto);
            }

            let now = Utc::now();
            let pull_opt = match &trigger {
                Trigger::Pull { cal_id, .. } => Some(cal_id.as_deref()),
                Trigger::PushOnly | Trigger::Disconnect | Trigger::ProxyChanged => None,
            };
            // Calendar metadata cadence: force / manual / oauth / os_wake /
            // explicit calendar syncs always refresh the list_calendar_list
            // snapshot; regular interval polls reuse it while fresh (TTL).
            let refresh_calendar_metadata = match &trigger {
                Trigger::Pull { force, cal_id } => {
                    metadata_refresh_due(last_metadata_refresh_at, now, *force || cal_id.is_some())
                }
                Trigger::PushOnly | Trigger::Disconnect | Trigger::ProxyChanged => false,
            };

            let mut cycle_res =
                run_cycle_once(&engine, &token, pull_opt, now, refresh_calendar_metadata).await;

            // Mid-sync 401 Unauthorized: force-refresh once; degrade cleanly to Expired if invalid_grant.
            if let Err(ref err) = cycle_res {
                if err.code == AppErrorCode::Auth {
                    match force_refresh_access_token(&http, &store, GOOGLE_TOKEN_ENDPOINT).await {
                        Ok(AuthTokenOutcome::Valid(new_tok)) => {
                            cycle_res = run_cycle_once(
                                &engine,
                                &new_tok,
                                pull_opt,
                                now,
                                refresh_calendar_metadata,
                            )
                            .await;
                        }
                        Ok(AuthTokenOutcome::InvalidGrant(msg)) => {
                            push_sync_log(&state.db, &msg);
                            mark_oauth_expired(&app, &state, msg);
                            continue;
                        }
                        Ok(AuthTokenOutcome::NotConnected) => continue,
                        Err(refresh_err) => {
                            cycle_res = Err(refresh_err);
                        }
                    }
                }
            }

            let mut changed = false;
            let mut remaps = Vec::new();
            let mut sync_err: Option<AppError> = None;
            match cycle_res {
                Ok((flush_outcome, pulled)) => {
                    if pull_opt.is_some() {
                        last_pull_at = Some(Utc::now());
                        if refresh_calendar_metadata {
                            // Stamp only on success — a failed metadata refresh
                            // is retried on the next poll instead of being
                            // skipped for the whole TTL.
                            last_metadata_refresh_at = Some(now);
                        }
                    }
                    changed = flush_outcome.executed_any || pulled;
                    remaps = flush_outcome.remaps;
                    let email = state
                        .oauth_status
                        .read()
                        .ok()
                        .and_then(|o| o.account_email.clone())
                        .unwrap_or_else(|| "Google".to_string());
                    let issues = state.db.list_sync_issues().unwrap_or_default();
                    if issues.is_empty() {
                        push_sync_log(&state.db, &format!("synced {email}"));
                    } else {
                        let warnings = issues
                            .iter()
                            .map(|i| i.message.clone())
                            .collect::<Vec<_>>()
                            .join("; ");
                        push_sync_log(
                            &state.db,
                            &format!("synced {email} with warnings: {warnings}"),
                        );
                    }
                }
                Err(e) => sync_err = Some(e),
            }
            if let Some(err) = &sync_err {
                push_sync_log(&state.db, &err.message);
            }

            {
                let mut guard = state.sync_status.write().expect("sync rwlock");
                if let Some(err) = &sync_err {
                    guard.state = if err.retryable {
                        SyncStateKind::Offline
                    } else {
                        SyncStateKind::Error
                    };
                    guard.last_error = Some(err.message.clone());
                } else {
                    guard.state = SyncStateKind::Idle;
                    guard.last_synced_at = Some(Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string());
                    guard.last_error = None;
                }
            }

            let final_sync = refresh_sync_status_counts(&state.db, &state.sync_status);
            let _ = app.emit("gcal://sync-status", &final_sync);

            for remap in &remaps {
                let _ = app.emit("gcal://entity-remapped", remap);
            }

            if changed {
                let _ = app.emit(
                    "gcal://data-changed",
                    DataChangedPayload {
                        scopes: vec!["all".to_string()],
                        reason: "google_sync".to_string(),
                    },
                );
                let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    fn secs_ago(now: DateTime<Utc>, secs: i64) -> DateTime<Utc> {
        now - ChronoDuration::seconds(secs)
    }

    #[test]
    fn metadata_refresh_due_first_cycle_refreshes() {
        let now = Utc::now();
        assert!(metadata_refresh_due(None, now, false));
    }

    #[test]
    fn metadata_refresh_due_within_ttl_skips() {
        let now = Utc::now();
        let last = secs_ago(now, CALENDAR_METADATA_TTL_SECS - 60);
        assert!(!metadata_refresh_due(Some(last), now, false));
    }

    #[test]
    fn metadata_refresh_due_after_ttl_refreshes() {
        let now = Utc::now();
        let last = secs_ago(now, CALENDAR_METADATA_TTL_SECS);
        assert!(metadata_refresh_due(Some(last), now, false));
    }

    #[test]
    fn metadata_refresh_due_force_always_refreshes() {
        let now = Utc::now();
        let last = secs_ago(now, 1);
        assert!(metadata_refresh_due(Some(last), now, true));
    }

    #[tokio::test]
    async fn collect_bounded_limits_in_flight_to_pull_concurrency() {
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let futures: Vec<_> = (0..3 * PULL_CONCURRENCY)
            .map(|i| {
                let in_flight = in_flight.clone();
                let max_in_flight = max_in_flight.clone();
                async move {
                    let now = in_flight.fetch_add(1, AtomicOrdering::SeqCst) + 1;
                    max_in_flight.fetch_max(now, AtomicOrdering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    in_flight.fetch_sub(1, AtomicOrdering::SeqCst);
                    i
                }
            })
            .collect();

        let mut out = collect_bounded(futures, |_| false).await.unwrap();
        out.sort_unstable();
        assert_eq!(out, (0..3 * PULL_CONCURRENCY).collect::<Vec<usize>>());
        let peak = max_in_flight.load(AtomicOrdering::SeqCst);
        assert!(peak <= PULL_CONCURRENCY, "in-flight peak {peak} exceeded bound");
        assert!(peak >= 2, "expected actual parallelism, observed peak {peak}");
    }

    #[tokio::test]
    async fn collect_bounded_aborts_stragglers_on_auth() {
        // One future reports an auth failure immediately; the rest sleep far
        // longer than the test is willing to wait. The abort must preempt them.
        let futures: Vec<_> = (0..PULL_CONCURRENCY + 2)
            .map(|i| async move {
                if i == 0 {
                    "auth"
                } else {
                    tokio::time::sleep(Duration::from_millis(30_000)).await;
                    "ok"
                }
            })
            .collect();
        let start = std::time::Instant::now();
        let out = collect_bounded(futures, |o| *o == "auth").await.unwrap();
        assert_eq!(out, vec!["auth"]);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn collect_bounded_surfaces_panics_as_errors() {
        let panics = async { panic!("boom") };
        let futures: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = usize> + Send>>> =
            vec![Box::pin(async { 1usize }), Box::pin(panics)];
        let res = collect_bounded(futures, |_| false).await;
        let err = res.expect_err("panicking task must surface as Err");
        assert!(err.message.contains("failed to join"), "{}", err.message);
    }
}
