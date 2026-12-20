//! Google Calendar v3 / Tasks v1 DTO mapping + contract tests (spec §5.2).

pub mod acl;
pub mod auth;
pub mod client;
pub mod dto;
pub mod token_store;

pub use acl::{AclRole, AclScope, CalendarAclRule};
pub use auth::{OAuthTokens, Pkce, build_authorize_url, make_state, parse_redirect};
pub use client::{GoogleApi, HttpGoogle, PullOutcome};
pub use dto::{
    GCalendarItem, GEvent, GTask, GTaskList, map_calendar, map_event, map_task, map_task_list,
    reminders_from_wire, reminders_to_wire,
};
