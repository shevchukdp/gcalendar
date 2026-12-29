use std::collections::HashSet;

use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use crate::db::{Db, NewSyncQueueOp, SyncQueueAction, SyncQueueEntity};
use crate::models::{
    AppError, CalendarRecord, DiscardResultDto, MigrationPromptDto, MigrationResultDto, Provenance,
};

fn build_promoted_subcalendars(
    subcals: Vec<CalendarRecord>,
    now_iso: &str,
) -> (Vec<CalendarRecord>, Vec<NewSyncQueueOp>) {
    let mut promoted = Vec::with_capacity(subcals.len());
    let mut ops = Vec::with_capacity(subcals.len());
    for mut cal in subcals {
        cal.provenance = Provenance::Google;
        cal.updated_at = now_iso.to_string();
        ops.push(NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: cal.id.clone(),
            action: SyncQueueAction::Create,
            payload_json: json!({ "calendar": cal }).to_string(),
        });
        promoted.push(cal);
    }
    (promoted, ops)
}

pub fn handle_post_signin_demo_and_migration(
    db: &Db,
    target_calendar_name: &str,
    target_task_list_name: &str,
) -> Result<Option<MigrationPromptDto>, AppError> {
    db.delete_all_demo_data()?;
    let (local_events_count, local_tasks_count) = db.count_local_items()?;
    if local_events_count == 0 && local_tasks_count == 0 {
        let local_subcals = db.list_local_subcalendars_for_migration()?;
        if !local_subcals.is_empty() {
            let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
            let (promoted_cals, queue_ops) = build_promoted_subcalendars(local_subcals, &now_iso);
            db.migrate_local_atomically(None, None, &promoted_cals, &[], &[], &queue_ops)?;
        }
        return Ok(None);
    }
    Ok(Some(MigrationPromptDto {
        local_events_count,
        local_tasks_count,
        target_calendar_name: target_calendar_name.to_string(),
        target_task_list_name: target_task_list_name.to_string(),
    }))
}

pub fn migrate_local_to_google(db: &Db) -> Result<MigrationResultDto, AppError> {
    let local_subcals = db.list_local_subcalendars_for_migration()?;
    let local_events = db.list_local_events_for_migration()?;
    let local_tasks = db.list_local_tasks_for_migration()?;
    if local_subcals.is_empty() && local_events.is_empty() && local_tasks.is_empty() {
        return db.migrate_local_atomically(None, None, &[], &[], &[], &[]);
    }

    let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let (promoted_cals, mut queue_ops) = build_promoted_subcalendars(local_subcals, &now_iso);
    let promoted_cal_ids: HashSet<String> = promoted_cals.iter().map(|c| c.id.clone()).collect();
    let needs_target_cal = local_events
        .iter()
        .any(|ev| !promoted_cal_ids.contains(&ev.calendar_id));

    let calendars = db.list_calendars()?;
    let target_cal_id = if !needs_target_cal {
        None
    } else {
        Some(
            calendars
                .iter()
                .find(|c| c.provenance == Provenance::Google && c.is_primary)
                .or_else(|| calendars.iter().find(|c| c.provenance == Provenance::Google))
                .ok_or_else(|| {
                    AppError::not_found("No connected Google calendar found for migration")
                })?
                .id
                .clone(),
        )
    };

    let task_lists = db.list_task_lists()?;
    let target_tl_id = if local_tasks.is_empty() {
        None
    } else {
        Some(
            task_lists
                .iter()
                .find(|tl| tl.provenance == Provenance::Google && tl.is_default)
                .or_else(|| task_lists.iter().find(|tl| tl.provenance == Provenance::Google))
                .ok_or_else(|| {
                    AppError::not_found("No connected Google task list found for migration")
                })?
                .id
                .clone(),
        )
    };

    let event_txn_group = Uuid::new_v4().to_string();
    let mut migrated_events = Vec::with_capacity(local_events.len());
    for (step_index, mut ev) in local_events.into_iter().enumerate() {
        let dest_cal_id = if promoted_cal_ids.contains(&ev.calendar_id) {
            ev.calendar_id.clone()
        } else {
            target_cal_id
                .clone()
                .ok_or_else(|| {
                    AppError::not_found("No connected Google calendar found for migration")
                })?
        };
        ev.calendar_id = dest_cal_id.clone();
        ev.provenance = Provenance::Google;
        ev.updated_at = now_iso.clone();

        let action = if ev.recurring_event_id.is_some() {
            SyncQueueAction::ReparentException
        } else {
            SyncQueueAction::Create
        };
        queue_ops.push(NewSyncQueueOp {
            txn_group_id: event_txn_group.clone(),
            step_index: step_index as i32,
            entity_type: SyncQueueEntity::Event,
            entity_id: ev.id.clone(),
            action,
            payload_json: json!({
                "calendarId": dest_cal_id,
                "masterId": ev.recurring_event_id,
                "originalStartTime": ev.original_start_time,
                "event": ev,
                "createMeet": ev.pending_meet,
                "sendUpdates": ev.pending_send_updates.map(|s| s.as_str()),
            })
            .to_string(),
        });
        migrated_events.push(ev);
    }

    let mut migrated_tasks = Vec::with_capacity(local_tasks.len());
    if let Some(tl_id) = target_tl_id.as_deref() {
        for mut task in local_tasks {
            task.task_list_id = tl_id.to_string();
            task.provenance = Provenance::Google;
            task.updated_at = now_iso.clone();

            queue_ops.push(NewSyncQueueOp {
                txn_group_id: Uuid::new_v4().to_string(),
                step_index: 0,
                entity_type: SyncQueueEntity::Task,
                entity_id: task.id.clone(),
                action: SyncQueueAction::Create,
                payload_json: json!({
                    "taskListId": tl_id,
                    "task": task,
                })
                .to_string(),
            });
            migrated_tasks.push(task);
        }
    }

    db.migrate_local_atomically(
        target_cal_id.as_deref(),
        target_tl_id.as_deref(),
        &promoted_cals,
        &migrated_events,
        &migrated_tasks,
        &queue_ops,
    )
}

pub fn discard_local_data(db: &Db) -> Result<DiscardResultDto, AppError> {
    let (discarded_events, discarded_tasks) = db.discard_all_local_data()?;
    Ok(DiscardResultDto {
        discarded_events,
        discarded_tasks,
    })
}
