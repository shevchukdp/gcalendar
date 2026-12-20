//! `gcalendar-obsidian` — the read-only Obsidian vault connector
//! (ROADMAP-0.3 Phase 1, design: docs/INSPIRATION-PLAN.md §8).
//!
//! **Privacy contract:** read-only and local-only. This crate never writes to
//! the vault, never opens a network connection, and carries no telemetry.
//! Phases 2–4 (deep links, write-back, two-way sync) are out of scope.
//!
//! Layout:
//! - [`parser`] — pure `&str` → structured-types markdown parsing (comrak
//!   CommonMark AST + Obsidian callouts/tasklists/wikilinks, serde_yaml
//!   frontmatter). Testable without a filesystem.
//! - [`vault`] — the vault-shape guard (`.obsidian/`), the read-only scan
//!   (walkdir) and the display-only snapshot + agenda window filters.
//! - [`watch`] — the `notify` FS-watch wrapper (thread → mpsc ticks).

pub mod parser;
pub mod vault;
pub mod watch;

pub use parser::{
    clean_inline_links, parse_note, DocEvent, DocLink, DocTask, NoteDoc,
    strip_front_matter_for_body,
};
pub use vault::{
    events_in_window, open_tasks_in_window, scan_vault, validate_vault, DailyNote, VaultEvent,
    VaultGuardError, VaultSnapshot, VaultTask, MAX_DAILY_NOTES,
};
pub use watch::VaultWatcher;
