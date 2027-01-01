use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use serde_json::json;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::db::{Db, NewSyncQueueOp, SyncQueueAction, SyncQueueEntity};
use crate::google::auth::{
    clear_oauth_tokens, load_oauth_status, load_oauth_tokens, run_loopback_pkce_flow,
    save_client_credentials, KeyringStore,
};
use crate::google::calendar_api::{CalendarApiClient, GOOGLE_CALENDAR_API_BASE};
use crate::google::migrate::{
    discard_local_data as run_discard_local, handle_post_signin_demo_and_migration,
    migrate_local_to_google as run_migrate_local,
};
use crate::google::sync_worker::{
    dismiss_conflict as run_dismiss_conflict, load_busy_ranges, refresh_sync_status_counts,
    restore_conflict as run_restore_conflict, upsert_remote_calendars_preserving_prefs,
};
use crate::google::proxy;
use crate::google::tasks_api::{TasksApiClient, GOOGLE_TASKS_API_BASE};
use crate::ics;
use crate::obsidian::{self, ObsidianStatusDto};
use crate::models::{
    auto_contrast_foreground, normalize_transparency, normalize_visibility,
    resolve_calendar_color, AccessRole, AccountDto, AccountRecord, AccountStatus,
    AddAccountInput, AppError, AppSettings, AppSettingsPatch, Attendee,
    BackupInspect, BackupSummary, BootstrapStateDto, BusyRangeDto, CalendarRecord,
    CreateCalendarInput, CreateEventInput, CreateTaskInput, DataChangedPayload, DiscardResultDto,
    EditScope, EventInstance, EventRecord, EventStatus, EventTemplateDto, FtsSearchResult,
    IcsImportResultDto, MigrationResultDto, OAuthConnectionState, OAuthStatusDto, Provenance,
    RestoreSummary, RsvpStatus, SavedSearchDto, SendUpdates, SyncConflictDto, SyncIssueDto,
    SyncIssueScope, SyncLogLineDto, SyncStatusDto, TaskListRecord, TaskRecord, TaskStatus,
    UpdateCalendarInput, UpdateEventInput, UpdateTaskInput,
};
use crate::recurrence::expander::canonical_start_key;
use crate::recurrence::{
    build_event_instance, expand_events, plan_event_rsvp, plan_event_update, validate_reminders,
};
use crate::state::{AppState, DesktopSignal, SyncSignal};

fn now_utc_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn mint_account_id() -> String {
    format!("acc-{}", uuid::Uuid::new_v4())
}

fn list_accounts_impl(db: &Db) -> Result<Vec<AccountDto>, AppError> {
    let accounts = db.list_accounts()?;
    Ok(accounts.into_iter().map(AccountDto::from).collect())
}

fn add_account_impl(
    db: &Db,
    input: &AddAccountInput,
    now: &str,
) -> Result<AccountDto, AppError> {
    let email = input.email.trim();
    if email.is_empty() {
        return Err(AppError::validation("Account email is required"));
    }
    let provider = input
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("google")
        .to_string();
    let display_name = input
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let record = AccountRecord {
        id: mint_account_id(),
        provider,
        account_email: email.to_string(),
        display_name,
        is_primary: input.is_primary,
        status: AccountStatus::Connected,
        created_at: now.to_string(),
        updated_at: now.to_string(),
        revoked_at: None,
    };
    db.upsert_account(&record)?;
    Ok(AccountDto::from(record))
}

fn remove_account_impl(db: &Db, account_id: &str) -> Result<(), AppError> {
    let account_id = account_id.trim();
    if account_id.is_empty() {
        return Err(AppError::validation("Account id is required"));
    }
    db.remove_account(account_id)
}

fn emit_data_changed(app: &AppHandle, scopes: &[&str], reason: &str) {
    let _ = app.emit(
        "gcal://data-changed",
        DataChangedPayload {
            scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
            reason: reason.to_string(),
        },
    );
}

fn emit_sync_status(app: &AppHandle, state: &AppState) -> SyncStatusDto {
    let dto = refresh_sync_status_counts(&state.db, &state.sync_status);
    let _ = app.emit("gcal://sync-status", &dto);
    dto
}

fn parse_bound_utc(raw: &str, is_end: bool) -> Result<DateTime<Utc>, AppError> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Ok(dt.with_timezone(&Utc));
    }
    if let Ok(date) = NaiveDate::parse_from_str(raw.get(..10).unwrap_or(raw), "%Y-%m-%d") {
        let naive = if is_end {
            date.and_hms_opt(23, 59, 59)
        } else {
            date.and_hms_opt(0, 0, 0)
        }
        .ok_or_else(|| AppError::validation("Invalid date bound"))?;
        return Ok(naive.and_utc());
    }
    Err(AppError::validation(format!("Invalid range timestamp: {raw}")))
}

#[tauri::command]
pub async fn get_bootstrap_state(
    _app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BootstrapStateDto, AppError> {
    let settings = state.db.get_settings()?;
    let calendars = state.db.list_calendars()?;
    let task_lists = state.db.list_task_lists()?;
    let is_demo_mode = state.db.is_demo_mode()?;

    let oauth = state
        .oauth_status
        .read()
        .map_err(|_| AppError::internal("OAuth lock poisoned"))?
        .clone();
    let sync = refresh_sync_status_counts(&state.db, &state.sync_status);
    let taskbar_host = state
        .taskbar_status
        .read()
        .map_err(|_| AppError::internal("Taskbar lock poisoned"))?
        .clone();
    let pending_migration = state
        .pending_migration
        .lock()
        .map_err(|_| AppError::internal("Migration lock poisoned"))?
        .clone();
    let pending_focus = state
        .pending_focus
        .lock()
        .map_err(|_| AppError::internal("Focus lock poisoned"))?
        .take();

    Ok(BootstrapStateDto {
        settings,
        calendars,
        task_lists,
        oauth,
        sync,
        taskbar_host,
        pending_migration,
        pending_focus,
        is_demo_mode,
        local_time_zone: (*state.local_tz).clone(),
    })
}

// Builds the calendar map needed by `expand_events`. When `calendar_ids` is
// `Some`, only those calendars are read (via `get_calendar`, which filters
// soft-deleted rows — matching the previous `list_calendars()`-built map).
// When `None`, all non-deleted calendars are listed and only selected ones are
// used as effective ids (existing semantics).
fn query_calendars_impl(
    db: &Db,
    calendar_ids: Option<Vec<String>>,
) -> Result<(HashMap<String, CalendarRecord>, Vec<String>), AppError> {
    match calendar_ids {
        Some(ids) => {
            let effective_ids: Vec<String> = ids
                .into_iter()
                .map(|id| db.resolve_calendar_id(&id))
                .collect();
            let mut cal_map = HashMap::with_capacity(effective_ids.len());
            for id in &effective_ids {
                if cal_map.contains_key(id) {
                    continue;
                }
                if let Some(cal) = db.get_calendar(id)? {
                    cal_map.insert(cal.id.clone(), cal);
                }
            }
            Ok((cal_map, effective_ids))
        }
        None => {
            let calendars = db.list_calendars()?;
            let cal_map: HashMap<String, CalendarRecord> = calendars
                .iter()
                .map(|c| (c.id.clone(), c.clone()))
                .collect();
            let effective_ids = calendars
                .into_iter()
                .filter(|c| c.is_selected)
                .map(|c| c.id)
                .collect();
            Ok((cal_map, effective_ids))
        }
    }
}

#[tauri::command]
pub async fn query_event_instances(
    state: State<'_, AppState>,
    range_start: String,
    range_end: String,
    calendar_ids: Option<Vec<String>>,
) -> Result<Vec<EventInstance>, AppError> {
    let start_dt = parse_bound_utc(&range_start, false)?;
    let end_dt = parse_bound_utc(&range_end, true)?;

    let (cal_map, effective_ids) = query_calendars_impl(&state.db, calendar_ids)?;

    let (masters, exceptions) =
        state
            .db
            .list_events_for_expansion(start_dt, end_dt, Some(&effective_ids))?;
    let local_tz: Tz = state.local_tz.parse().unwrap_or(chrono_tz::UTC);
    Ok(expand_events(
        &masters,
        &exceptions,
        &cal_map,
        start_dt,
        end_dt,
        local_tz,
    ))
}

#[tauri::command]
pub async fn search_fts(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<FtsSearchResult, AppError> {
    state.db.search_fts(&query, limit.unwrap_or(25))
}

#[tauri::command]
pub async fn create_event(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CreateEventInput,
) -> Result<EventInstance, AppError> {
    let resolved_cal_id = state.db.resolve_calendar_id(&input.calendar_id);
    let cal = state
        .db
        .get_calendar(&resolved_cal_id)?
        .ok_or_else(|| AppError::not_found("Target calendar not found"))?;
    if matches!(
        cal.access_role,
        AccessRole::Reader | AccessRole::FreeBusyReader
    ) {
        return Err(AppError::forbidden(
            "Cannot create events on a read-only calendar",
        ));
    }

    let validated_overrides = match &input.reminders_overrides {
        Some(rules) => validate_reminders(rules)?,
        None => Vec::new(),
    };

    let rrule = input.rrule.as_deref().and_then(|raw| {
        let stripped = raw.trim().strip_prefix("RRULE:").unwrap_or(raw.trim());
        if stripped.is_empty() {
            None
        } else {
            Some(stripped.to_string())
        }
    });

    // Newly created items in Demo mode are tagged `local` so Google sign-in offers migration instead of wiping them.
    let provenance = if cal.provenance == Provenance::Google {
        Provenance::Google
    } else {
        Provenance::Local
    };
    let now = now_utc_iso();
    let id = format!("local_{}", Uuid::new_v4().simple());
    let create_meet = input.create_meet.unwrap_or(false);

    let attendees: Vec<Attendee> = input
        .attendees
        .unwrap_or_default()
        .into_iter()
        .map(|a| Attendee {
            email: a.email,
            display_name: a.display_name,
            response_status: RsvpStatus::NeedsAction,
            organizer: false,
            is_self: false,
            optional: a.optional.unwrap_or(false),
        })
        .collect();

    let ev = EventRecord {
        id: id.clone(),
        calendar_id: cal.id.clone(),
        ical_uid: None,
        summary: input.summary,
        description: input.description.unwrap_or_default(),
        location: input.location.unwrap_or_default(),
        start_at: canonical_start_key(&input.start_at, input.is_all_day),
        end_at: canonical_start_key(&input.end_at, input.is_all_day),
        start_tz: input.start_tz,
        end_tz: input.end_tz,
        is_all_day: input.is_all_day,
        color_id: input.color_id,
        status: EventStatus::Confirmed,
        visibility: normalize_visibility(input.visibility.as_deref()),
        transparency: normalize_transparency(input.transparency.as_deref()),
        rrule,
        exdate: Vec::new(),
        rdate: Vec::new(),
        recurring_event_id: None,
        original_start_time: None,
        use_default_reminders: input.use_default_reminders,
        reminders_overrides: validated_overrides,
        organizer_email: None,
        organizer_display_name: None,
        is_organizer: true,
        guests_can_modify: false,
        self_rsvp: RsvpStatus::Accepted,
        attendees,
        conference_url: None,
        conference_data_json: None,
        pending_meet: create_meet,
        pending_send_updates: input.send_updates,
        provenance,
        etag: None,
        updated_at: now,
        deleted_at: None,
    };

    state.db.upsert_event(&ev)?;

    if provenance == Provenance::Google {
        state.db.enqueue_sync_ops(&[NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: id.clone(),
            action: SyncQueueAction::Create,
            payload_json: json!({
                "calendarId": cal.id,
                "event": ev,
                "createMeet": create_meet,
                "sendUpdates": input.send_updates.map(|s| s.as_str()),
            })
            .to_string(),
        }])?;
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    emit_data_changed(&app, &["events"], "create_event");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);

    let is_recurring = ev.rrule.is_some();
    Ok(build_event_instance(&ev, Some(&cal), is_recurring, false))
}

#[tauri::command]
pub async fn update_event(
    app: AppHandle,
    state: State<'_, AppState>,
    mut input: UpdateEventInput,
) -> Result<EventInstance, AppError> {
    input.event_id = state.db.resolve_event_id(&input.event_id);
    let target = state
        .db
        .get_event(&input.event_id)?
        .ok_or_else(|| AppError::not_found("Event not found"))?;
    if let Some(cal) = state.db.get_calendar(&target.calendar_id)? {
        if matches!(
            cal.access_role,
            AccessRole::Reader | AccessRole::FreeBusyReader
        ) {
            return Err(AppError::forbidden(
                "Cannot modify events on a read-only calendar",
            ));
        }
    }
    if let Some(dest_cal_id) = input.calendar_id.as_mut() {
        *dest_cal_id = state.db.resolve_calendar_id(dest_cal_id);
        let dest_cal = state
            .db
            .get_calendar(dest_cal_id)?
            .ok_or_else(|| AppError::not_found("Destination calendar not found"))?;
        if matches!(
            dest_cal.access_role,
            AccessRole::Reader | AccessRole::FreeBusyReader
        ) {
            return Err(AppError::forbidden(
                "Cannot move events to a read-only calendar",
            ));
        }
    }
    let maybe_master = match &target.recurring_event_id {
        Some(mid) => state.db.get_event(mid)?,
        None => None,
    };
    let master_id = target
        .recurring_event_id
        .as_deref()
        .unwrap_or(&target.id);
    let all_exceptions = state.db.list_exceptions_for_master(master_id)?;

    let plan = plan_event_update(
        &target,
        maybe_master.as_ref(),
        &all_exceptions,
        &input,
        &now_utc_iso(),
    )?;
    state.db.apply_split_plan(&plan)?;

    emit_data_changed(&app, &["events"], "update_event");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    if !plan.queue_ops.is_empty() {
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    let resulting_id = state.db.resolve_event_id(&plan.resulting_event_id);
    let updated = state
        .db
        .get_event(&resulting_id)?
        .ok_or_else(|| AppError::internal("Updated event missing after save"))?;
    let cal = state.db.get_calendar(&updated.calendar_id)?;
    let is_recurring = updated.rrule.is_some() || updated.recurring_event_id.is_some();
    let is_exception = updated.recurring_event_id.is_some();
    Ok(build_event_instance(
        &updated,
        cal.as_ref(),
        is_recurring,
        is_exception,
    ))
}

#[tauri::command]
pub async fn delete_event(
    app: AppHandle,
    state: State<'_, AppState>,
    event_id: String,
    scope: EditScope,
    instance_start: Option<String>,
    send_updates: Option<SendUpdates>,
) -> Result<(), AppError> {
    let plan = state.db.delete_event_atomically(
        &event_id,
        scope,
        instance_start.as_deref(),
        send_updates,
    )?;

    emit_data_changed(&app, &["events"], "delete_event");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    emit_sync_status(&app, &state);
    if !plan.queue_ops.is_empty() {
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    Ok(())
}

#[tauri::command]
pub async fn duplicate_event(
    app: AppHandle,
    state: State<'_, AppState>,
    event_id: String,
    title_suffix: String,
) -> Result<EventInstance, AppError> {
    let plan = state.db.duplicate_event_atomically(&event_id, &title_suffix)?;

    emit_data_changed(&app, &["events"], "duplicate_event");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    if !plan.queue_ops.is_empty() {
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    let resulting_id = state.db.resolve_event_id(&plan.resulting_event_id);
    let dup = state
        .db
        .get_event(&resulting_id)?
        .ok_or_else(|| AppError::internal("Duplicated event missing after save"))?;
    let cal = state.db.get_calendar(&dup.calendar_id)?;
    let is_recurring = dup.rrule.is_some() || dup.recurring_event_id.is_some();
    let is_exception = dup.recurring_event_id.is_some();
    Ok(build_event_instance(
        &dup,
        cal.as_ref(),
        is_recurring,
        is_exception,
    ))
}

#[tauri::command]
pub async fn make_one_off_event(
    app: AppHandle,
    state: State<'_, AppState>,
    event_id: String,
    send_updates: Option<SendUpdates>,
) -> Result<EventInstance, AppError> {
    let plan = state.db.make_one_off_event_atomically(&event_id, send_updates)?;

    emit_data_changed(&app, &["events"], "make_one_off_event");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    if !plan.queue_ops.is_empty() {
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    let resulting_id = state.db.resolve_event_id(&plan.resulting_event_id);
    let updated = state
        .db
        .get_event(&resulting_id)?
        .ok_or_else(|| AppError::internal("Updated event missing after make-one-off"))?;
    let cal = state.db.get_calendar(&updated.calendar_id)?;
    let is_recurring = updated.rrule.is_some() || updated.recurring_event_id.is_some();
    let is_exception = updated.recurring_event_id.is_some();
    Ok(build_event_instance(
        &updated,
        cal.as_ref(),
        is_recurring,
        is_exception,
    ))
}

#[tauri::command]
pub async fn skip_event_occurrence(
    app: AppHandle,
    state: State<'_, AppState>,
    event_id: String,
    instance_start: String,
    send_updates: Option<SendUpdates>,
) -> Result<EventInstance, AppError> {
    let plan = state.db.skip_event_occurrence_atomically(
        &event_id,
        &instance_start,
        send_updates,
    )?;

    if !plan.upsert_events.is_empty() {
        emit_data_changed(&app, &["events"], "skip_event_occurrence");
        let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    }
    if !plan.queue_ops.is_empty() {
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    let resulting_id = state.db.resolve_event_id(&plan.resulting_event_id);
    let event = state
        .db
        .get_event(&resulting_id)?
        .ok_or_else(|| AppError::internal("Event missing after skip"))?;
    let cal = state.db.get_calendar(&event.calendar_id)?;
    let is_recurring = event.rrule.is_some() || event.recurring_event_id.is_some();
    let is_exception = event.recurring_event_id.is_some();
    Ok(build_event_instance(
        &event,
        cal.as_ref(),
        is_recurring,
        is_exception,
    ))
}

#[tauri::command]
pub async fn end_series_event(
    app: AppHandle,
    state: State<'_, AppState>,
    event_id: String,
    instance_start: String,
    send_updates: Option<SendUpdates>,
) -> Result<EventInstance, AppError> {
    let plan = state.db.end_series_event_atomically(
        &event_id,
        &instance_start,
        send_updates,
    )?;

    emit_data_changed(&app, &["events"], "end_series_event");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    if !plan.queue_ops.is_empty() {
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    let resulting_id = state.db.resolve_event_id(&plan.resulting_event_id);
    let updated = state
        .db
        .get_event(&resulting_id)?
        .ok_or_else(|| AppError::internal("Event missing after end-series"))?;
    let cal = state.db.get_calendar(&updated.calendar_id)?;
    let is_recurring = updated.rrule.is_some() || updated.recurring_event_id.is_some();
    let is_exception = updated.recurring_event_id.is_some();
    Ok(build_event_instance(
        &updated,
        cal.as_ref(),
        is_recurring,
        is_exception,
    ))
}

#[tauri::command]
pub async fn rsvp_event(
    app: AppHandle,
    state: State<'_, AppState>,
    event_id: String,
    instance_start: Option<String>,
    response: RsvpStatus,
    scope: Option<EditScope>,
) -> Result<EventInstance, AppError> {
    let event_id = state.db.resolve_event_id(&event_id);
    let target = state
        .db
        .get_event(&event_id)?
        .ok_or_else(|| AppError::not_found("Event not found"))?;
    let maybe_master = match &target.recurring_event_id {
        Some(mid) => state.db.get_event(mid)?,
        None => None,
    };

    let plan = plan_event_rsvp(
        &target,
        maybe_master.as_ref(),
        instance_start.as_deref(),
        response,
        scope.unwrap_or(EditScope::All),
        &now_utc_iso(),
    )?;
    state.db.apply_split_plan(&plan)?;

    emit_data_changed(&app, &["events"], "rsvp_event");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    if !plan.queue_ops.is_empty() {
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    let resulting_id = state.db.resolve_event_id(&plan.resulting_event_id);
    let updated = state
        .db
        .get_event(&resulting_id)?
        .ok_or_else(|| AppError::internal("RSVP event missing"))?;
    let cal = state.db.get_calendar(&updated.calendar_id)?;
    let is_recurring = updated.rrule.is_some() || updated.recurring_event_id.is_some();
    let is_exception = updated.recurring_event_id.is_some();
    Ok(build_event_instance(
        &updated,
        cal.as_ref(),
        is_recurring,
        is_exception,
    ))
}

#[tauri::command]
pub async fn create_calendar(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CreateCalendarInput,
) -> Result<CalendarRecord, AppError> {
    let summary = input.summary.trim().to_string();
    if summary.is_empty() {
        return Err(AppError::validation("Calendar name cannot be empty"));
    }

    let (color_id, background_color, foreground_color) = resolve_calendar_color(
        input.color_id.as_deref(),
        input.background_color.as_deref(),
        input.foreground_color.as_deref(),
    );
    let time_zone = input
        .time_zone
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| (*state.local_tz).clone());

    let oauth_connected = state
        .oauth_status
        .read()
        .map(|g| matches!(g.state, OAuthConnectionState::Connected | OAuthConnectionState::Expired))
        .unwrap_or(false);
    let has_google_cal = state
        .db
        .list_calendars()?
        .iter()
        .any(|c| c.provenance == Provenance::Google);
    let provenance = if oauth_connected || has_google_cal {
        Provenance::Google
    } else {
        Provenance::Local
    };

    let cal = CalendarRecord {
        id: format!("local_cal_{}", Uuid::new_v4().simple()),
        summary,
        description: input.description.unwrap_or_default(),
        time_zone,
        color_id,
        background_color,
        foreground_color,
        access_role: AccessRole::Owner,
        is_primary: false,
        is_selected: true,
        default_reminders: Vec::new(),
        all_day_default_reminders: Vec::new(),
        provenance,
        has_sync_token: false,
        updated_at: now_utc_iso(),
        sync_token: None,
        etag: None,
        deleted_at: None,
    };

    state.db.upsert_calendar(&cal)?;

    if provenance == Provenance::Google {
        state.db.enqueue_sync_ops(&[NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: cal.id.clone(),
            action: SyncQueueAction::Create,
            payload_json: json!({ "calendar": cal }).to_string(),
        }])?;
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    emit_data_changed(&app, &["calendars"], "create_calendar");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(cal)
}

#[tauri::command]
pub async fn update_calendar(
    app: AppHandle,
    state: State<'_, AppState>,
    input: UpdateCalendarInput,
) -> Result<CalendarRecord, AppError> {
    let resolved_id = state.db.resolve_calendar_id(&input.calendar_id);
    let mut cal = state
        .db
        .get_calendar(&resolved_id)?
        .ok_or_else(|| AppError::not_found("Calendar not found"))?;
    let was_selected = cal.is_selected;
    let mut google_patch = serde_json::Map::new();

    if let Some(raw_summary) = input.summary {
        let trimmed = raw_summary.trim().to_string();
        if trimmed.is_empty() {
            return Err(AppError::validation("Calendar name cannot be empty"));
        }
        if trimmed != cal.summary {
            cal.summary = trimmed.clone();
            google_patch.insert("summary".to_string(), json!(trimmed));
        }
    }

    if let Some(raw_desc) = input.description {
        let can_edit_desc =
            cal.provenance != Provenance::Google || cal.access_role == AccessRole::Owner;
        if can_edit_desc && raw_desc != cal.description {
            cal.description = raw_desc.clone();
            google_patch.insert("description".to_string(), json!(raw_desc));
        }
    }

    if input.color_id.is_some() || input.background_color.is_some() || input.foreground_color.is_some()
    {
        let (new_cid, new_bg, new_fg) = if input.color_id.is_some() {
            resolve_calendar_color(
                input.color_id.as_deref(),
                input.background_color.as_deref(),
                input.foreground_color.as_deref(),
            )
        } else if let Some(bg) = input.background_color.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let fg = input
                .foreground_color
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| auto_contrast_foreground(bg).to_string());
            (None, bg.to_string(), fg)
        } else {
            let fg = input
                .foreground_color
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| cal.foreground_color.clone());
            (cal.color_id.clone(), cal.background_color.clone(), fg)
        };

        if new_cid != cal.color_id
            || new_bg != cal.background_color
            || new_fg != cal.foreground_color
        {
            cal.color_id = new_cid;
            cal.background_color = new_bg;
            cal.foreground_color = new_fg;
            google_patch.insert("colorId".to_string(), json!(cal.color_id));
            google_patch.insert("backgroundColor".to_string(), json!(cal.background_color));
            google_patch.insert("foregroundColor".to_string(), json!(cal.foreground_color));
        }
    }

    if let Some(sel) = input.is_selected {
        cal.is_selected = sel;
    }
    if let Some(rules) = input.default_reminders {
        let validated = validate_reminders(&rules)?;
        if validated != cal.default_reminders {
            cal.default_reminders = validated;
            google_patch.insert("defaultReminders".to_string(), json!(cal.default_reminders));
        }
    }
    if let Some(all_day_rules) = input.all_day_default_reminders {
        cal.all_day_default_reminders = validate_reminders(&all_day_rules)?;
    }
    cal.updated_at = now_utc_iso();
    state.db.upsert_calendar(&cal)?;

    if cal.provenance == Provenance::Google && !google_patch.is_empty() {
        google_patch.insert("accessRole".to_string(), json!(cal.access_role.as_str()));
        state.db.enqueue_sync_ops(&[NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: cal.id.clone(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::Value::Object(google_patch).to_string(),
        }])?;
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    // Lazy-sync when a previously unchecked Google calendar without syncToken is checked on.
    if cal.provenance == Provenance::Google
        && !was_selected
        && cal.is_selected
        && !cal.has_sync_token
        && !cal.id.starts_with("local_cal_")
    {
        let _ = state.sync_tx.send(SyncSignal::SyncCalendar(cal.id.clone()));
    }

    emit_data_changed(&app, &["calendars", "events"], "update_calendar");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(cal)
}

#[tauri::command]
pub async fn delete_calendar(
    app: AppHandle,
    state: State<'_, AppState>,
    calendar_id: String,
) -> Result<(), AppError> {
    let cal = state.db.delete_calendar_atomically(&calendar_id)?;
    if cal.provenance == Provenance::Google {
        if !cal.id.starts_with("local_cal_") {
            let _ = state.sync_tx.send(SyncSignal::PushNow);
        }
        emit_sync_status(&app, &state);
    }
    emit_data_changed(&app, &["calendars", "events"], "delete_calendar");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(())
}

#[tauri::command]
pub async fn list_task_lists(state: State<'_, AppState>) -> Result<Vec<TaskListRecord>, AppError> {
    state.db.list_task_lists()
}

#[tauri::command]
pub async fn list_tasks(
    state: State<'_, AppState>,
    task_list_id: Option<String>,
    include_completed: Option<bool>,
) -> Result<Vec<TaskRecord>, AppError> {
    state
        .db
        .list_tasks(task_list_id.as_deref(), include_completed.unwrap_or(true))
}

#[tauri::command]
pub async fn create_task(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CreateTaskInput,
) -> Result<TaskRecord, AppError> {
    let title = input.title.trim().to_string();
    if title.is_empty() {
        return Err(AppError::validation("Task title cannot be empty"));
    }
    let lists = state.db.list_task_lists()?;
    let tl = lists
        .into_iter()
        .find(|l| l.id == input.task_list_id)
        .ok_or_else(|| AppError::not_found("Task list not found"))?;

    let provenance = if tl.provenance == Provenance::Google {
        Provenance::Google
    } else {
        Provenance::Local
    };
    let now = now_utc_iso();
    let task = TaskRecord {
        id: format!("local_{}", Uuid::new_v4().simple()),
        task_list_id: tl.id,
        title,
        notes: input.notes.unwrap_or_default(),
        due_date: input.due_date,
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: now.clone(),
        parent_task_id: None,
        provenance,
        updated_at: now,
        etag: None,
        deleted_at: None,
    };

    state.db.upsert_task(&task)?;

    if provenance == Provenance::Google {
        state.db.enqueue_sync_ops(&[NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Task,
            entity_id: task.id.clone(),
            action: SyncQueueAction::Create,
            payload_json: json!({
                "taskListId": task.task_list_id,
                "task": task,
            })
            .to_string(),
        }])?;
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    emit_data_changed(&app, &["tasks"], "create_task");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(task)
}

#[tauri::command]
pub async fn toggle_task(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
    completed: bool,
) -> Result<TaskRecord, AppError> {
    let task = state.db.toggle_task_atomically(&task_id, completed)?;
    if task.provenance == Provenance::Google {
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    emit_data_changed(&app, &["tasks"], "toggle_task");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(task)
}

#[tauri::command]
pub async fn update_task(
    app: AppHandle,
    state: State<'_, AppState>,
    input: UpdateTaskInput,
) -> Result<TaskRecord, AppError> {
    let task = state.db.update_task_atomically(&input)?;
    if task.provenance == Provenance::Google {
        emit_sync_status(&app, &state);
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }

    emit_data_changed(&app, &["tasks"], "update_task");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(task)
}

#[tauri::command]
pub async fn delete_task(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
) -> Result<(), AppError> {
    let task = state.db.delete_task_atomically(&task_id)?;
    if task.provenance == Provenance::Google {
        if !task.id.starts_with("local_") {
            let _ = state.sync_tx.send(SyncSignal::PushNow);
        }
        emit_sync_status(&app, &state);
    }

    emit_data_changed(&app, &["tasks"], "delete_task");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(())
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, AppError> {
    state.db.get_settings()
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: AppSettingsPatch,
) -> Result<AppSettings, AppError> {
    let taskbar_toggled = patch.taskbar_widget_enabled;
    let obsidian_touched = patch.obsidian_enabled.is_some()
        || patch.obsidian_vault_path.is_some()
        || patch.obsidian_note_folder.is_some();
    let mut settings = state.db.get_settings()?;
    let prev_proxy = settings.proxy_url.clone();
    settings.apply_patch(patch);
    let obsidian_dto = if obsidian_touched {
        let tz: Tz = state.local_tz.parse().unwrap_or(chrono_tz::UTC);
        Some(obsidian::apply_settings(
            &mut settings,
            &state.obsidian,
            Utc::now(),
            tz,
        ))
    } else {
        None
    };
    let proxy_changed = settings.proxy_url != prev_proxy;
    state.db.save_settings(&settings)?;
    if proxy_changed {
        proxy::set_http_proxy(if settings.proxy_url.trim().is_empty() {
            None
        } else {
            Some(settings.proxy_url.clone())
        });
        let _ = state.sync_tx.send(SyncSignal::ProxyChanged);
    }
    if let Some(dto) = obsidian_dto {
        let _ = app.emit("gcal://obsidian-changed", &dto);
        state.obsidian.send_reload_with_scan(
            settings.obsidian_enabled,
            settings.obsidian_vault_path.clone(),
            settings.obsidian_note_folder.clone(),
            false,
        );
    }

    let _ = app.emit("gcal://settings-changed", &settings);
    let _ = state
        .desktop_tx
        .send(DesktopSignal::SettingsChanged(settings.clone()));
    if let Some(enabled) = taskbar_toggled {
        let _ = state
            .desktop_tx
            .send(DesktopSignal::TaskbarEnabledChanged(enabled));
    }
    Ok(settings)
}

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> Result<Vec<AccountDto>, AppError> {
    list_accounts_impl(&state.db)
}

#[tauri::command]
pub async fn add_account(
    app: AppHandle,
    state: State<'_, AppState>,
    input: AddAccountInput,
) -> Result<AccountDto, AppError> {
    let now = now_utc_iso();
    let dto = add_account_impl(&state.db, &input, &now)?;
    emit_data_changed(&app, &["accounts"], "add_account");
    Ok(dto)
}

#[tauri::command]
pub async fn remove_account(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: String,
) -> Result<(), AppError> {
    remove_account_impl(&state.db, &account_id)?;
    emit_sync_status(&app, &state);
    emit_data_changed(
        &app,
        &["accounts", "calendars", "events", "tasks"],
        "remove_account",
    );
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(())
}

#[tauri::command]
pub async fn obsidian_status(state: State<'_, AppState>) -> Result<ObsidianStatusDto, AppError> {
    let settings = state.db.get_settings()?;
    Ok(state.obsidian.status(settings.obsidian_enabled))
}

#[tauri::command]
pub async fn obsidian_rescan(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ObsidianStatusDto, AppError> {
    let settings = state.db.get_settings()?;
    let tz: Tz = state.local_tz.parse().unwrap_or(chrono_tz::UTC);
    let dto = obsidian::rescan_command(&settings, &state.obsidian, Utc::now(), tz);
    let _ = app.emit("gcal://obsidian-changed", &dto);
    Ok(dto)
}

#[tauri::command]
pub async fn oauth_start(
    app: AppHandle,
    state: State<'_, AppState>,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<OAuthStatusDto, AppError> {
    let store = KeyringStore;
    if let Some(cid) = client_id.as_deref() {
        let trimmed = cid.trim();
        if !trimmed.is_empty() {
            save_client_credentials(&store, trimmed, client_secret.as_deref().unwrap_or(""))?;
        }
    }

    let mut connecting = load_oauth_status(&store)?;
    connecting.state = OAuthConnectionState::Connecting;
    {
        let mut guard = state
            .oauth_status
            .write()
            .map_err(|_| AppError::internal("OAuth lock poisoned"))?;
        *guard = connecting.clone();
    }
    let _ = app.emit("gcal://oauth-state", &connecting);

    let http = proxy::google_http_client();
    let settings = state.db.get_settings()?;

    let flow_res = run_loopback_pkce_flow(&http, &store, settings.language, |auth_url| {
        app.opener()
            .open_url(auth_url, None::<&str>)
            .map_err(|e| AppError::desktop(format!("Failed to open browser: {e}")))
    })
    .await;

    let oauth_dto = match flow_res {
        Ok(dto) => dto,
        Err(err) => {
            let mut failed = load_oauth_status(&store).unwrap_or(connecting);
            failed.last_error = Some(err.message.clone());
            if let Ok(mut guard) = state.oauth_status.write() {
                *guard = failed.clone();
            }
            let _ = app.emit("gcal://oauth-state", &failed);
            return Err(err);
        }
    };

    // Fetch Google calendarList & taskLists so we can wipe Demo safely and prompt for local migration.
    if let Ok(Some(tokens)) = load_oauth_tokens(&store) {
        let cal_api = CalendarApiClient::new(http.clone(), GOOGLE_CALENDAR_API_BASE);
        let tasks_api = TasksApiClient::new(http.clone(), GOOGLE_TASKS_API_BASE);

        let remote_cals = cal_api.list_calendar_list(&tokens.access_token).await.ok();
        let remote_tls = tasks_api.list_task_lists(&tokens.access_token).await.ok();

        let primary_cal_name = remote_cals
            .as_ref()
            .and_then(|cals| cals.iter().find(|c| c.is_primary).or_else(|| cals.first()))
            .map(|c| c.summary.clone())
            .unwrap_or_else(|| "Primary Calendar".to_string());
        let default_tl_name = remote_tls
            .as_ref()
            .and_then(|tls| tls.iter().find(|t| t.is_default).or_else(|| tls.first()))
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "My Tasks".to_string());

        if let Some(prompt) =
            handle_post_signin_demo_and_migration(&state.db, &primary_cal_name, &default_tl_name)?
        {
            *state
                .pending_migration
                .lock()
                .map_err(|_| AppError::internal("Migration lock poisoned"))? = Some(prompt.clone());
            let _ = app.emit("gcal://migration-prompt", &prompt);
        }

        if let Some(cals) = remote_cals {
            let _ = upsert_remote_calendars_preserving_prefs(&state.db, cals);
        }
        if let Some(tls) = remote_tls {
            for tl in tls {
                let _ = state.db.upsert_task_list(&tl);
            }
        }
    }

    {
        let mut guard = state
            .oauth_status
            .write()
            .map_err(|_| AppError::internal("OAuth lock poisoned"))?;
        *guard = oauth_dto.clone();
    }
    let _ = app.emit("gcal://oauth-state", &oauth_dto);
    emit_data_changed(&app, &["all"], "oauth_connected");
    let _ = state.sync_tx.send(SyncSignal::PullNow {
        reason: "oauth".to_string(),
    });
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);

    Ok(oauth_dto)
}

#[tauri::command]
pub async fn oauth_status(state: State<'_, AppState>) -> Result<OAuthStatusDto, AppError> {
    let store = KeyringStore;
    let status = load_oauth_status(&store)?;
    if let Ok(mut guard) = state.oauth_status.write() {
        *guard = status.clone();
    }
    Ok(status)
}

#[tauri::command]
pub async fn oauth_disconnect(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<OAuthStatusDto, AppError> {
    let store = KeyringStore;
    clear_oauth_tokens(&store)?;
    let status = load_oauth_status(&store)?;
    {
        let mut guard = state
            .oauth_status
            .write()
            .map_err(|_| AppError::internal("OAuth lock poisoned"))?;
        *guard = status.clone();
    }
    if let Ok(mut mig) = state.pending_migration.lock() {
        *mig = None;
    }
    let _ = app.emit("gcal://oauth-state", &status);
    let _ = state.sync_tx.send(SyncSignal::Disconnect);
    Ok(status)
}

#[tauri::command]
pub async fn sync_now(state: State<'_, AppState>) -> Result<SyncStatusDto, AppError> {
    let _ = state.sync_tx.send(SyncSignal::PullNow {
        reason: "manual".to_string(),
    });
    Ok(refresh_sync_status_counts(&state.db, &state.sync_status))
}

#[tauri::command]
pub async fn get_sync_status(state: State<'_, AppState>) -> Result<SyncStatusDto, AppError> {
    Ok(refresh_sync_status_counts(&state.db, &state.sync_status))
}

#[tauri::command]
pub async fn list_conflicts(
    state: State<'_, AppState>,
    include_resolved: Option<bool>,
) -> Result<Vec<SyncConflictDto>, AppError> {
    state.db.list_conflicts(include_resolved.unwrap_or(false))
}

#[tauri::command]
pub async fn restore_conflict(
    app: AppHandle,
    state: State<'_, AppState>,
    conflict_id: String,
) -> Result<(), AppError> {
    run_restore_conflict(&state.db, &conflict_id)?;
    emit_sync_status(&app, &state);
    emit_data_changed(&app, &["all"], "restore_conflict");
    let _ = state.sync_tx.send(SyncSignal::PushNow);
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(())
}

#[tauri::command]
pub async fn dismiss_conflict(
    app: AppHandle,
    state: State<'_, AppState>,
    conflict_id: String,
) -> Result<(), AppError> {
    run_dismiss_conflict(&state.db, &conflict_id)?;
    emit_sync_status(&app, &state);
    Ok(())
}

#[tauri::command]
pub async fn list_sync_issues(state: State<'_, AppState>) -> Result<Vec<SyncIssueDto>, AppError> {
    state.db.list_sync_issues()
}

#[tauri::command]
pub async fn clear_sync_issue(
    app: AppHandle,
    state: State<'_, AppState>,
    scope: SyncIssueScope,
    target_id: String,
) -> Result<(), AppError> {
    state.db.clear_sync_issue(scope, &target_id)?;
    emit_sync_status(&app, &state);
    Ok(())
}

#[tauri::command]
pub async fn list_sync_log_lines(
    state: State<'_, AppState>,
) -> Result<Vec<SyncLogLineDto>, AppError> {
    state.db.list_sync_log_lines()
}

#[tauri::command]
pub async fn clear_sync_log_lines(state: State<'_, AppState>) -> Result<usize, AppError> {
    state.db.clear_sync_log_lines()
}

#[tauri::command]
pub async fn list_saved_searches(
    state: State<'_, AppState>,
) -> Result<Vec<SavedSearchDto>, AppError> {
    state.db.list_saved_searches()
}

#[tauri::command]
pub async fn save_saved_search(
    state: State<'_, AppState>,
    name: String,
    query: String,
    filter_json: String,
) -> Result<String, AppError> {
    let trimmed_query = query.trim();
    if trimmed_query.is_empty() {
        return Err(AppError::validation("Type a query to save"));
    }
    let trimmed_name = name.trim();
    let name = if trimmed_name.is_empty() {
        trimmed_query
    } else {
        trimmed_name
    };
    state.db.add_saved_search(name, &query, &filter_json)
}

#[tauri::command]
pub async fn delete_saved_search(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    state.db.delete_saved_search(&id)
}

#[tauri::command]
pub async fn list_event_templates(
    state: State<'_, AppState>,
) -> Result<Vec<EventTemplateDto>, AppError> {
    state.db.list_event_templates()
}

#[tauri::command]
pub async fn save_event_template(
    state: State<'_, AppState>,
    name: String,
    title: String,
    description: Option<String>,
    location: Option<String>,
    duration_minutes: Option<i64>,
    color_id: Option<String>,
    calendar_id: Option<String>,
    recurrence: Option<String>,
    reminders_json: Option<String>,
) -> Result<String, AppError> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(AppError::validation("Template name is required"));
    }
    let template = EventTemplateDto {
        id: String::new(),
        name: trimmed_name.to_string(),
        title,
        description: description.unwrap_or_default(),
        location: location.unwrap_or_default(),
        duration_minutes: duration_minutes.unwrap_or(30).max(0),
        color_id,
        calendar_id,
        recurrence,
        reminders_json,
        created_at: String::new(),
    };
    state.db.add_event_template(&template)
}

#[tauri::command]
pub async fn delete_event_template(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    state.db.delete_event_template(&id)
}

/// Undo the template-delete toast: re-insert the captured snapshot under its
/// original `id`.
#[tauri::command]
pub async fn restore_event_template(
    state: State<'_, AppState>,
    template: EventTemplateDto,
) -> Result<(), AppError> {
    state.db.upsert_event_template(&template)
}

/// Undo a deleted event/series from the undo toast: restore tombstoned rows,
/// cancel queued delete ops and re-queue the restored rows' patch op.
#[tauri::command]
pub async fn restore_deleted_event(
    app: AppHandle,
    state: State<'_, AppState>,
    event_id: String,
    scope: EditScope,
) -> Result<(), AppError> {
    let restored = state.db.restore_deleted_event(&event_id, scope)?;
    emit_data_changed(&app, &["events"], "restore_deleted_event");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    emit_sync_status(&app, &state);
    if restored.iter().any(|e| e.provenance == Provenance::Google) {
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }
    Ok(())
}

fn trimmed_backup_path(path: &str) -> Result<&str, AppError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("Backup path is required"));
    }
    Ok(trimmed)
}

#[tauri::command]
pub async fn default_backup_path(state: State<'_, AppState>) -> Result<String, AppError> {
    let name = format!(
        "gcalendar-backup-{}.json",
        Utc::now().format("%Y%m%d-%H%M%S")
    );
    let dir = state
        .db
        .database_path()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(std::env::temp_dir);
    Ok(dir.join(name).to_string_lossy().to_string())
}

#[tauri::command]
pub async fn export_backup(
    state: State<'_, AppState>,
    path: String,
) -> Result<BackupSummary, AppError> {
    let path = trimmed_backup_path(&path)?;
    state.db.backup_to(path)
}

#[tauri::command]
pub async fn inspect_backup(
    state: State<'_, AppState>,
    path: String,
) -> Result<BackupInspect, AppError> {
    let path = trimmed_backup_path(&path)?;
    state.db.inspect_backup(path)
}

#[tauri::command]
pub async fn restore_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<RestoreSummary, AppError> {
    let path = trimmed_backup_path(&path)?;
    let prev_proxy = state.db.get_settings().map(|s| s.proxy_url).unwrap_or_default();
    let summary = state.db.restore_from(path)?;
    let settings = state.db.get_settings().unwrap_or_default();
    if settings.proxy_url != prev_proxy {
        proxy::set_http_proxy(if settings.proxy_url.trim().is_empty() {
            None
        } else {
            Some(settings.proxy_url.clone())
        });
        let _ = state.sync_tx.send(SyncSignal::ProxyChanged);
    }
    state.obsidian.send_reload(
        settings.obsidian_enabled,
        settings.obsidian_vault_path.clone(),
        settings.obsidian_note_folder.clone(),
    );
    emit_data_changed(&app, &["all"], "restore_backup");
    emit_sync_status(&app, &state);
    let _ = app.emit("gcal://settings-changed", &settings);
    let _ = state
        .desktop_tx
        .send(DesktopSignal::SettingsChanged(settings));
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    if state.db.count_pending_sync_ops().unwrap_or(0) > 0 {
        let _ = state.sync_tx.send(SyncSignal::PushNow);
    }
    Ok(summary)
}

#[tauri::command]
pub async fn import_ics(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<IcsImportResultDto, AppError> {
    let result = ics::import_ics_file_to_db(&state.db, &path, Utc::now())?;
    if result.imported > 0 {
        emit_data_changed(&app, &["events"], "import_ics");
        let _ = state
            .desktop_tx
            .send(DesktopSignal::RefreshTaskbarAndReminders);
        if state.db.count_pending_sync_ops().unwrap_or(0) > 0 {
            emit_sync_status(&app, &state);
            let _ = state.sync_tx.send(SyncSignal::PushNow);
        }
    }
    Ok(result)
}

#[tauri::command]
pub fn export_ics(
    state: State<'_, AppState>,
    from: String,
    to: String,
    dir: Option<String>,
) -> Result<String, AppError> {
    let from_dt = ics::parse_range_bound(&from, false)?;
    let to_dt = ics::parse_range_bound(&to, true)?;
    let (_, path) = ics::export_ics_range(
        &state.db,
        state.local_tz.as_str(),
        from_dt,
        to_dt,
        dir.as_deref(),
    )?;
    Ok(path)
}

#[tauri::command]
pub async fn get_busy_ranges(state: State<'_, AppState>) -> Result<Vec<BusyRangeDto>, AppError> {
    let calendars = state.db.list_calendars()?;
    let ranges = load_busy_ranges(&state.db, &calendars);
    Ok(ranges
        .into_iter()
        .map(|(calendar_id, start, end)| BusyRangeDto {
            calendar_id,
            start: start.to_rfc3339(),
            end: end.to_rfc3339(),
        })
        .collect())
}

#[tauri::command]
pub async fn migrate_local_to_google(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<MigrationResultDto, AppError> {
    let result = run_migrate_local(&state.db)?;
    *state
        .pending_migration
        .lock()
        .map_err(|_| AppError::internal("Migration lock poisoned"))? = None;

    emit_sync_status(&app, &state);
    emit_data_changed(&app, &["all"], "migrate_local_to_google");
    let _ = state.sync_tx.send(SyncSignal::PushNow);
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(result)
}

#[tauri::command]
pub async fn discard_local_data(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DiscardResultDto, AppError> {
    let result = run_discard_local(&state.db)?;
    *state
        .pending_migration
        .lock()
        .map_err(|_| AppError::internal("Migration lock poisoned"))? = None;

    emit_sync_status(&app, &state);
    emit_data_changed(&app, &["all"], "discard_local_data");
    let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_account_input_accepts_camel_case_trims_and_returns_dto() {
        let input: AddAccountInput = serde_json::from_value(json!({
            "email": "  me@example.com  ",
            "provider": "  google  ",
            "displayName": "  Me  ",
            "isPrimary": true
        }))
        .unwrap();
        let db = Db::open_in_memory().unwrap();
        let dto = add_account_impl(&db, &input, "2026-12-31T20:00:00Z").unwrap();
        assert!(dto.id.starts_with("acc-"));
        let tail = dto.id.strip_prefix("acc-").expect("acc- prefix");
        assert_eq!(uuid::Uuid::parse_str(tail).expect("uuid tail").get_version_num(), 4);
        assert_eq!(dto.provider, "google");
        assert_eq!(dto.account_email, "me@example.com");
        assert_eq!(dto.display_name.as_deref(), Some("Me"));
        assert!(dto.is_primary);
        assert_eq!(dto.status, AccountStatus::Connected);
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["accountEmail"], "me@example.com");
        assert_eq!(value["displayName"], "Me");
        assert_eq!(value["isPrimary"], true);
        assert_eq!(value["status"], "connected");
        let listed = list_accounts_impl(&db).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().any(|a| a.id == dto.id && a.account_email == "me@example.com"));
        assert!(listed.iter().any(|a| a.id == "local"));
    }

    #[test]
    fn add_account_input_defaults_provider_and_rejects_blank_email() {
        let input: AddAccountInput = serde_json::from_value(json!({
            "email": "user@example.com",
            "displayName": "   ",
            "isPrimary": false
        }))
        .unwrap();
        let db = Db::open_in_memory().unwrap();
        let dto = add_account_impl(&db, &input, "2026-12-31T20:00:00Z").unwrap();
        assert_eq!(dto.provider, "google");
        assert!(dto.display_name.is_none());
        assert!(!dto.is_primary);

        let blank = AddAccountInput {
            email: "   ".into(),
            provider: Some("google".into()),
            display_name: None,
            is_primary: false,
        };
        let err = add_account_impl(&db, &blank, "2026-12-31T20:00:00Z").unwrap_err();
        assert_eq!(err.code, crate::models::AppErrorCode::Validation);
        assert_eq!(err.message, "Account email is required");
    }

    #[test]
    fn minted_account_ids_are_unique_uuid_v4_values() {
        let first = mint_account_id();
        let second = mint_account_id();
        assert_ne!(first, second);
        let first_tail = first.strip_prefix("acc-").expect("acc- prefix");
        assert_eq!(uuid::Uuid::parse_str(first_tail).expect("uuid tail").get_version_num(), 4);
    }

    #[test]
    fn remove_account_impl_removes_added_account_and_keeps_defaults() {
        let db = Db::open_in_memory().unwrap();
        let input = AddAccountInput {
            email: "remove-me@example.com".into(),
            provider: Some("google".into()),
            display_name: Some("Remove Me".into()),
            is_primary: false,
        };
        let dto = add_account_impl(&db, &input, "2026-12-31T20:00:00Z").unwrap();
        remove_account_impl(&db, &dto.id).unwrap();
        let listed = list_accounts_impl(&db).unwrap();
        assert!(listed.iter().all(|a| a.id != dto.id));
        assert!(listed.iter().any(|a| a.id == "local"));
        remove_account_impl(&db, "unknown-account").unwrap();
        let err = remove_account_impl(&db, "   ").unwrap_err();
        assert_eq!(err.code, crate::models::AppErrorCode::Validation);
        assert_eq!(err.message, "Account id is required");
    }

    fn sample_cal(id: &str, is_selected: bool) -> CalendarRecord {
        CalendarRecord {
            id: id.to_string(),
            summary: format!("Cal {id}"),
            description: String::new(),
            time_zone: "UTC".to_string(),
            color_id: None,
            background_color: "#3F51B5".to_string(),
            foreground_color: "#FFFFFF".to_string(),
            access_role: AccessRole::Owner,
            is_primary: false,
            is_selected,
            default_reminders: Vec::new(),
            all_day_default_reminders: Vec::new(),
            provenance: Provenance::Local,
            has_sync_token: false,
            updated_at: "2026-12-31T00:00:00Z".to_string(),
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn query_calendars_impl_some_ids_reads_only_requested() {
        let db = Db::open_in_memory().unwrap();
        db.upsert_calendar(&sample_cal("cal_a", true)).unwrap();
        db.upsert_calendar(&sample_cal("cal_b", true)).unwrap();
        db.upsert_calendar(&sample_cal("cal_del", true)).unwrap();
        db.soft_delete_calendar("cal_del", "2026-12-31T01:00:00Z").unwrap();

        let (map, ids) =
            query_calendars_impl(&db, Some(vec!["cal_a".to_string(), "missing".to_string()]))
                .unwrap();
        // Only the requested, non-deleted calendar is present; others and the
        // soft-deleted one are absent.
        assert_eq!(ids, vec!["cal_a".to_string(), "missing".to_string()]);
        assert_eq!(map.len(), 1);
        assert!(map.contains_key("cal_a"));
        assert!(!map.contains_key("cal_b"));
        assert!(!map.contains_key("cal_del"));
        assert!(!map.contains_key("missing"));

        // Soft-deleted requested id behaves like before (absent from map).
        let (map_del, ids_del) =
            query_calendars_impl(&db, Some(vec!["cal_del".to_string()])).unwrap();
        assert_eq!(ids_del, vec!["cal_del".to_string()]);
        assert!(map_del.is_empty());

        // Duplicate requested ids are de-duplicated in the map fetch loop.
        let (map_dup, ids_dup) = query_calendars_impl(
            &db,
            Some(vec!["cal_b".to_string(), "cal_b".to_string()]),
        )
        .unwrap();
        assert_eq!(ids_dup, vec!["cal_b".to_string(), "cal_b".to_string()]);
        assert_eq!(map_dup.len(), 1);
    }

    #[test]
    fn query_calendars_impl_none_lists_selected() {
        let db = Db::open_in_memory().unwrap();
        db.upsert_calendar(&sample_cal("cal_sel", true)).unwrap();
        db.upsert_calendar(&sample_cal("cal_unsel", false)).unwrap();

        let (map, ids) = query_calendars_impl(&db, None).unwrap();
        // Map includes every non-deleted calendar (previous semantics)...
        assert!(map.contains_key("cal_sel"));
        assert!(map.contains_key("cal_unsel"));
        // ...but effective ids contain only selected ones.
        assert!(ids.contains(&"cal_sel".to_string()));
        assert!(!ids.contains(&"cal_unsel".to_string()));
    }
}
