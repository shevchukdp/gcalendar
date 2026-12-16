//! gcalendar-core — domain models and rules, no I/O.
//!
//! Pure data + logic per spec §5.2: entities, value objects, validation,
//! recurrence expansion, conflict policy, locale-neutral formatting policies.

pub mod clock;
pub mod models;
pub mod policy;
pub mod recurrence;

pub use clock::{Clock, SystemClock};
pub use models::*;
pub use policy::{
    CONFLICT_TTL_DAYS, ConflictRecord, LwwDecision, day_bounds, detect_overlap, local_date,
    local_naive, lww_resolve, reminder_key, same_identity, snap_minutes,
};
pub use recurrence::{expand_occurrences, occurrence_starts};
