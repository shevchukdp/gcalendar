//! Pure demo → Google migration plan (wave-B B12, backend half).
//!
//! A *demo* row is any row that belongs to a demo **calendar** — the calendar
//! is the only model that carries [`Provenance`]. Everything else derives:
//!
//! * demo events   = events whose `calendar_id` is a demo calendar,
//! * demo task lists = task lists owned by a demo calendar's account,
//! * demo tasks   = tasks whose `task_list_id` is a demo task list.
//!
//! [`migration_ops`] turns an inventory into an ordered op sequence:
//!
//! * **promote** — flip every demo calendar `provenance` demo → local, then
//!   enqueue an outbox `insert` op for each demo event/task. Only the
//!   `event`/`task` entities are enqueued: those are the entities the sync
//!   engine understands today. Google-side calendar/task-list creation for
//!   the promoted set is a documented follow-up (the queued inserts retry on
//!   the backoff ladder until the lists exist, or the rows are discarded).
//! * **discard** — hard-delete in FK order: events → tasks → task_lists →
//!   calendars. (The executor also terminates any pending/failed outbox ops
//!   that reference the discarded ids, in the same transaction.)
//!
//! Idempotence is a property of the executor (a second run classifies an
//! empty demo set); the plan itself is pure and deterministic (ops keep the
//! input row order within each entity).

use crate::models::{Calendar, Event, Provenance, Task, TaskList};

/// The set of demo rows, by entity.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DemoInventory {
    pub calendars: Vec<String>,
    pub events: Vec<String>,
    pub task_lists: Vec<String>,
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationOpKind {
    Promote,
    Discard,
}

/// One step of the plan, consumed by the DB executor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationOp {
    pub entity: &'static str,
    pub id: String,
    pub kind: MigrationOpKind,
}

/// Classify the demo rows. See the module docs for the derivation rules.
pub fn classify_demo_rows(
    calendars: &[Calendar],
    events: &[Event],
    task_lists: &[TaskList],
    tasks: &[Task],
) -> DemoInventory {
    let demo_cals: Vec<String> = calendars
        .iter()
        .filter(|c| c.provenance == Provenance::Demo)
        .map(|c| c.id.clone())
        .collect();
    let demo_cals_set: std::collections::BTreeSet<&str> =
        demo_cals.iter().map(String::as_str).collect();
    let demo_accounts: std::collections::BTreeSet<&str> = calendars
        .iter()
        .filter(|c| c.provenance == Provenance::Demo)
        .map(|c| c.account_id.as_str())
        .collect();
    let demo_lists: Vec<String> = task_lists
        .iter()
        .filter(|t| demo_accounts.contains(t.account_id.as_str()))
        .map(|t| t.id.clone())
        .collect();
    let demo_lists_set: std::collections::BTreeSet<&str> =
        demo_lists.iter().map(String::as_str).collect();

    let demo_events: Vec<String> = events
        .iter()
        .filter(|e| demo_cals_set.contains(e.calendar_id.as_str()))
        .map(|e| e.id.clone())
        .collect();
    let demo_tasks: Vec<String> = tasks
        .iter()
        .filter(|t| demo_lists_set.contains(t.task_list_id.as_str()))
        .map(|t| t.id.clone())
        .collect();

    DemoInventory {
        calendars: demo_cals,
        events: demo_events,
        task_lists: demo_lists,
        tasks: demo_tasks,
    }
}

/// Ordered op sequence for an inventory.
///
/// * promote: calendars (flip) → events (insert ops) → tasks (insert ops).
/// * discard: events → tasks → task_lists → calendars (FK order).
pub fn migration_ops(inventory: &DemoInventory, promote: bool) -> Vec<MigrationOp> {
    let push = |out: &mut Vec<MigrationOp>, entity: &'static str, ids: &[String], kind: MigrationOpKind| {
        for id in ids {
            out.push(MigrationOp { entity, id: id.clone(), kind });
        }
    };
    let mut ops = Vec::new();
    if promote {
        push(&mut ops, "calendar", &inventory.calendars, MigrationOpKind::Promote);
        push(&mut ops, "event", &inventory.events, MigrationOpKind::Promote);
        push(&mut ops, "task", &inventory.tasks, MigrationOpKind::Promote);
    } else {
        push(&mut ops, "event", &inventory.events, MigrationOpKind::Discard);
        push(&mut ops, "task", &inventory.tasks, MigrationOpKind::Discard);
        push(&mut ops, "task_list", &inventory.task_lists, MigrationOpKind::Discard);
        push(&mut ops, "calendar", &inventory.calendars, MigrationOpKind::Discard);
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Task, TaskList, TaskStatus};

    fn account() -> String {
        "demo1".into()
    }

    fn cal(id: &str, prov: Provenance) -> Calendar {
        Calendar {
            id: id.into(),
            account_id: account(),
            external_id: None,
            summary: format!("Cal {id}"),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary: false,
            is_selected: true,
            provenance: prov,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn ev(id: &str, cal_id: &str) -> Event {
        Event {
            id: id.into(),
            account_id: account(),
            calendar_id: cal_id.into(),
            external_id: None,
            source_key: None,
            summary: format!("E {id}"),
            description: None,
            location: None,
            start: chrono::DateTime::<chrono::Utc>::MIN_UTC,
            end: chrono::DateTime::<chrono::Utc>::MIN_UTC,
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
            status: crate::models::EventStatus::Confirmed,
            visibility: crate::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn tl(id: &str, acc: &str) -> TaskList {
        TaskList {
            id: id.into(),
            account_id: acc.into(),
            external_id: None,
            title: format!("List {id}"),
            etag: None,
            deleted_at: None,
        }
    }

    fn task(id: &str, list: &str) -> Task {
        Task {
            id: id.into(),
            account_id: account(),
            task_list_id: list.into(),
            external_id: None,
            title: format!("T {id}"),
            notes: None,
            status: TaskStatus::NeedsAction,
            due: None,
            parent_task_id: None,
            position: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn assert_entities(ops: &[MigrationOp], expected: &[(&str, &str)]) {
        let got: Vec<(&str, &str)> =
            ops.iter().map(|o| (o.entity, o.id.as_str())).collect();
        assert_eq!(got, expected, "op sequence (entity, id) order");
    }

    #[test]
    fn empty_input_is_an_empty_inventory() {
        let inv = classify_demo_rows(&[], &[], &[], &[]);
        assert!(inv.calendars.is_empty());
        assert!(inv.events.is_empty());
        assert!(inv.task_lists.is_empty());
        assert!(inv.tasks.is_empty());
        assert!(migration_ops(&inv, true).is_empty());
        assert!(migration_ops(&inv, false).is_empty());
    }

    #[test]
    fn classify_derives_dependents_from_demo_calendars() {
        let calendars = vec![
            cal("dc1", Provenance::Demo),
            cal("gc1", Provenance::Google),
            cal("lc1", Provenance::Local),
        ];
        // events: one on each calendar
        let events = vec![ev("de1", "dc1"), ev("ge1", "gc1"), ev("le1", "lc1")];
        // task lists: demo account + a user account
        let lists = vec![
            tl("dtl1", "demo1"),
            tl("utl1", "user1"),
        ];
        let tasks = vec![task("dt1", "dtl1"), task("ut1", "utl1")];

        let inv = classify_demo_rows(&calendars, &events, &lists, &tasks);
        assert_eq!(inv.calendars, vec!["dc1".to_string()]);
        assert_eq!(inv.events, vec!["de1".to_string()]);
        assert_eq!(inv.task_lists, vec!["dtl1".to_string()]);
        assert_eq!(inv.tasks, vec!["dt1".to_string()]);
    }

    #[test]
    fn promote_order_is_calendars_then_events_then_tasks() {
        let inv = DemoInventory {
            calendars: vec!["dc1".into()],
            events: vec!["de1".into(), "de2".into()],
            task_lists: vec!["dtl1".into()],
            tasks: vec!["dt1".into()],
        };
        let ops = migration_ops(&inv, true);
        assert_entities(
            &ops,
            &[
                ("calendar", "dc1"),
                ("event", "de1"),
                ("event", "de2"),
                ("task", "dt1"),
            ],
        );
        assert!(ops.iter().all(|o| o.kind == MigrationOpKind::Promote));
    }

    #[test]
    fn discard_order_is_fk_order() {
        let inv = DemoInventory {
            calendars: vec!["dc1".into()],
            events: vec!["de1".into()],
            task_lists: vec!["dtl1".into()],
            tasks: vec!["dt1".into()],
        };
        let ops = migration_ops(&inv, false);
        assert_entities(
            &ops,
            &[
                ("event", "de1"),
                ("task", "dt1"),
                ("task_list", "dtl1"),
                ("calendar", "dc1"),
            ],
        );
        assert!(ops.iter().all(|o| o.kind == MigrationOpKind::Discard));
    }

    #[test]
    fn mixed_demo_and_user_rows_touch_only_demo() {
        // A demo calendar shared with a user account's rows: only the demo
        // calendar's own rows are classified; the user's event on the same
        // demo calendar is still a demo event (derivation is by calendar).
        let calendars = vec![
            cal("dc1", Provenance::Demo),
            cal("uc1", Provenance::Local),
        ];
        let events = vec![ev("de1", "dc1"), ev("ue1", "uc1")];
        let lists = vec![
            tl("dtl1", "demo1"),
            tl("utl1", "demo1"), // same account, still demo-derived
        ];
        let tasks = vec![task("dt1", "dtl1"), task("ut1", "utl1")];
        let inv = classify_demo_rows(&calendars, &events, &lists, &tasks);
        assert_eq!(inv.calendars, vec!["dc1".to_string()]);
        assert_eq!(inv.events, vec!["de1".to_string()]);
        assert_eq!(inv.task_lists, vec!["dtl1".to_string(), "utl1".to_string()]);
        assert_eq!(inv.tasks, vec!["dt1".to_string(), "ut1".to_string()]);
    }
}
