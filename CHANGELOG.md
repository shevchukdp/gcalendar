# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-16

The idea was inspired by [Tempora](https://github.com/Raincl-oud/Tempora);
this is gcalendar's own build of the same class of app.

### Added

- eframe/egui desktop app with Day, Week, Month and Agenda views, overlapping-event lanes and a current-time indicator.
- Event editor with RRULE recurrence, popup/email reminders with snooze, Google palette colours, attendees, conference join links and location/maps links.
- Quick Add (`Ctrl+Alt+N` / `C`) with time-range, all-day and task modes, plus a command palette (`Ctrl+K`).
- Google Tasks support: per-list task toggling, Agenda integration and task creation from Quick Add.
- Multi-account scope with per-account sync cursors, calendar visibility, default account and per-account reauth isolation.
- Offline-first sync: durable per-account outbox, `syncToken` incremental pull with `410 Gone` full resync, 180 s poll / 15 s throttle, per-account backoff and last-writer-wins conflicts with a 30-day retention window.
- OAuth 2.0 Authorization Code + PKCE (S256) with an ephemeral loopback redirect; tokens kept in the OS keyring (`com.gcalendar.desktop`), never in SQLite.
- SQLite store (bundled rusqlite) with accounts, calendars, events, tasks, outbox, conflicts and settings, a last-known-good backup and a demo dataset on first run.
- Localization: full `en`/`ru`/`uk` catalogs plus a partial `de` overlay, with locale-aware week and clock conventions.
- Reusable core crates (`core`, `db`, `google`, `sync`, `native`, `i18n`), including a pure, testable native surfaces module for reminder schedules, tray model, taskbar fallback and shortcuts.
- Alternative Tauri v2 shell (`src-tauri`, standalone workspace) with tray icon, global shortcut, autostart and single-instance plugins.
- SvelteKit/TypeScript frontend mirror with the same i18n catalog, covered by Vitest.
- Packaging script (`scripts/package.ps1`) producing `release/gcalendar-<version>-win-x64.zip` with the exe, README and LICENSE.
- Unit, HTTP-level E2E and optional `GCAL_LIVE`-gated smoke tests, plus GitHub Actions CI for the Rust workspace, Tauri shell and frontend.

### Changed

- Initial release; no prior version to compare against.

### Fixed

- Initial release; nothing was fixed relative to a previous version.
