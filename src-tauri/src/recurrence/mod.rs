pub mod expander;
pub mod meeting_url;
pub mod reminders;
pub mod splitter;

pub use expander::{build_event_instance, effective_color_hex, expand_events};
pub use meeting_url::{classify_provider, extract_meeting_url, infer_platform_label};
pub use reminders::{
    is_trigger_due_at_epoch, resolve_effective_reminders, resolve_popup_triggers,
    validate_reminders, PopupTrigger, MAX_REMINDERS_PER_ENTITY, MAX_REMINDER_MINUTES,
};
pub use splitter::{
    google_instance_id, plan_event_delete, plan_event_rsvp, plan_event_update,
    truncate_rrule_until, SplitPlan,
};
