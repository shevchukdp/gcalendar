//! gcalendar-core — domain models and rules, no I/O.
//!
//! Pure data + logic per spec §5.2: entities, value objects, validation,
//! recurrence expansion, conflict policy, locale-neutral formatting policies.

pub mod models;
pub mod palette;
pub mod search;
pub mod clock;
pub mod grid;
pub mod swipe;
pub mod ics;
pub mod migration;
pub mod nlp;
pub mod policy;
pub mod providers;
pub mod recur_nlp;
pub mod recurrence;
pub mod reminder_due;
pub mod templates;

pub use clock::{Clock, SystemClock};
pub use grid::{snap_drag, snap_drag_minutes};
pub use ics::{
    dedup_by_uid, export_ics, export_ics_expanded, export_ics_expanded_with_palette,
    export_ics_with_palette, parse_ics, parse_ics_in, IcsError, IcsEventDraft, IcsImport,
};
pub use models::*;
pub use providers::{classify_meeting, provider_for_action_hint, MeetingProvider};
pub use policy::{
    CONFLICT_TTL_DAYS, ConflictRecord, LwwDecision, day_bounds, detect_overlap, local_date,
    local_naive, lww_resolve, reminder_key, same_identity, snap_minutes,
};
pub use search::{filter_hits, HitView, SearchFilter};
pub use recurrence::{
    duplicate_event, duplicate_shift, expand_occurrences, make_one_off, make_recurring,
    occurrence_starts,
};
pub use reminder_due::{
    scan_due, scan_due_default, DueReminder, DueScan, DueScanInput, FixedInstant, ReminderState,
    OVERDUE_WINDOW_MINS,
};
pub use templates::{apply_template, EventTemplate, TemplatePrefill};
pub use migration::*;
