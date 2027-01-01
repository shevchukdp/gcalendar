# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.50.12] - 2027-01-01

### Highlights

- **The Windows app opens again.** The `v0.50.11` Windows package built the Tauri shell in development mode, so its window tried to load `http://localhost:1420` and showed an Edge `ERR_CONNECTION_REFUSED` error when no dev server was running. Release packages now embed the built interface and open normally.
- **Local build commands and documentation updated.** The release, packaging and CI build commands now enable the embedded frontend so local builds behave the same as release packages.

<details>
<summary>Technical details (0.50.12)</summary>

- `src-tauri/Cargo.toml`: added `[features] custom-protocol = ["tauri/custom-protocol"]`. Tauri's `is_dev()` is `!cfg!(feature = "custom-protocol")`; without it a plain `cargo build --release --locked` stayed in dev mode and `WebviewUrl::App("index.html")` resolved against `devUrl http://localhost:1420`.
- `.github/workflows/release.yml`, `.github/workflows/ci.yml` and `scripts/package.ps1`: production Tauri builds now pass `--features custom-protocol`; the CI shell test step also enables the feature.
- `src-tauri/tests/desktop_logic.rs`: added a feature-gated regression test asserting `!tauri::is_dev()` when `custom-protocol` is enabled.
- `README.md` and `docs/USER-GUIDE.md`: documented the required flag and the localhost symptom when it is omitted.
- `crates/core/tests/ics.rs`: made the ICS `DTSTAMP` assertion accept any current UTC timestamp instead of hardcoding year 2026, so the suite stays green across the year boundary.
- `src-tauri/tauri.conf.json`: aligned the stale `0.50.4` version metadata with the release version `0.50.12`.
- Bumped `package.json`, `package-lock.json`, root `Cargo.toml`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json` and all `gcalendar*` entries in both lockfiles from 0.50.11 to 0.50.12.

</details>

## [0.50.11] - 2026-12-31

### Highlights

- **Cleaner internal code.** Leftover Tempora mentions were removed from code comments, helper names, test names and internal identifiers. The README and LICENSE attribution is intentionally kept, and there are no visible interface changes.
- **Updated build tooling.** The Tauri CLI development dependency was updated to 2.13.1.

<details>
<summary>Technical details (0.50.11 cleanup)</summary>

- Renamed remaining `tempora` helpers and identifiers in `src-tauri/src/ics.rs`; cleaned comments and test names in `src-tauri/src/db/repo.rs`, `src-tauri/src/models.rs`, `src-tauri/tests/core_integration.rs` and `src/lib/modal.test.ts` (test name cleaned; existing guard assertion checking that localized close label does not contain legacy brand literal is intentionally retained).
- Rebased the cleanup commit onto `origin/main` (`7a77e714`, including Dependabot PR #164 updating `@tauri-apps/cli` to 2.13.1).
- Bumped `package.json`, `package-lock.json`, root `Cargo.toml`, `src-tauri/Cargo.toml`, and all `gcalendar*` entries in both lockfiles from 0.50.10 to 0.50.11.

</details>

## [0.50.10] - 2026-12-31

### Highlights

- **New Tempora-based engine with GM3 design preserved.** gcalendar now runs on Tempora's architecture (Tauri 2 + Svelte 5 + Rust) with the GM3 design system intact — taskbar widget, tray popover, Quick Add, stacked grid, reminders, sync queue and conflict recovery. Tempora mentions were removed from code and configs.
- **Five interface locales.** English, Indonesian, Russian, Ukrainian and German are available; date headers and month labels use localized nominative month names, and all interface text is translated.
- **Sync reliability and diagnostics.** Pull failures are kept as durable per-calendar/task-list records in Settings with a Clear pill; a Network proxy option and clearer proxy/middlebox hints help configure sync; dead calendars are dropped gracefully, special calendar IDs (holiday `#`/`@`) are encoded correctly, recurring events keep RRULE/EXDATE/RDATE agreement, Retry-After is honored, and localized diagnostics hints replace raw errors.
- **Obsidian vault connector (read-only Phase 1).** Enable a vault and optional note folder in Settings, rescan manually, and see vault events/tasks merged into Agenda with vault badges plus today's Daily note panel. A debounced filesystem watcher refreshes Agenda automatically; gcalendar never writes to the vault.
- **ICS import/export and free/busy display.** Import ICS files via dialog or drag-and-drop with UID dedup and safe event conversion, export expanded ranges, and display FreeBusyReader busy blocks in the day/week grid.
- **Tasks rail accessibility and richer search.** Task checkboxes use proper checkbox semantics/focus ring with notes preview and edit-card localization; search has 7d/30d/All and calendar-scope filter chips, colour chips, calendar hits, and up to five saved searches.
- **Quick Add templates and recurring-event operations.** Save, pick, delete and restore event templates with an undo toast; duplicate events with unique IDs, make-one-off events, skip a single occurrence, and end recurring series from an occurrence while preserving reminders/rrule/exdate/rdate sync fidelity.
- **Backup/restore, sync log window and OAuth credentials.** Export/inspect/restore all Tempora tables as JSON with version validation and a confirmation dialog; a floating sync log window shows recent lines and issues; OAuth corporate/client credentials resolve via keyring/env precedence with legacy migration.
- **GM3 dialog and accessibility polish.** Dialogs share backdrop dismiss/fade tiers, close X chrome and Esc cascade, with a 2px focus ring, accent caret, reduced-motion support and bundled Inter font.
- **Windows deskband click and Tempora GUI tooling.** Clicking the taskbar deskband shows/focuses the pill popover and clears stale notification focus, with pointer cleanup on destruction failure; CI, packaging, release scripts and the screenshot harness were adapted to the Tempora GUI, and all 13 screenshots were refreshed.

<details>
<summary>Technical details (cumulative 0.50.x overlay packages 0.50.0–0.50.10)</summary>

- **0.50.0 Tempora base:** imported Tempora v0.37.16 source, rebranded Tempora tokens (no Tempora mentions in code/config/UI), preserved GM3 tokens/components/motion, root workspace crates-only, adapted CI/gates; windows-target cargo check + test --no-run EXIT=0.
- **0.50.1 Cluster A:** ru/uk/de locales + TS mirror 674×4 parity, nominative P40/P41 period/month labels, language picker/cycle default en; vitest 54/54, svelte-check 0/0, vite build OK, crates cargo 31 suites 0 failed.
- **0.50.2 Cluster B:** schema v2 `sync_issues(scope,target_id,message,first_seen,last_seen)` migration + Db record/list/clear, SyncEngine durable failure records per Calendar/TaskList/Tasks and clear on recovery, Settings GM3 warning cards + Clear pill, nested locale keys ×5; vitest 55/55, gates green.
- **0.50.3 Cluster C:** `proxy.rs` runtime proxy slot/validation/`google_http_client` wired into sync/OAuth, AppSettings proxyUrl persistence + ProxyChanged rebuild, HTML proxy/middlebox diagnostics, Settings Network proxy section + inline localized invalid error; vitest 57/57, gates green.
- **0.50.4 Cluster D:** gcalendar-obsidian crate parser/vault/watch, `obsidian.rs` guard/gate/scan/DTOs, AppSettings obsidian fields + rescan/status commands, Agenda vault events/tasks badges + Daily note panel, debounced watcher, 15 obsidian keys ×5 locales; vitest 59/59, gates green.
- **0.50.5 Cluster E+F:** gcalendar-core ICS parse/dedup/UID/export + drag-drop IcsImportModal and context menu export, free/busy POST sync pull/store and muted grid busy blocks, schema-safe expansion params; vitest 66/66, root cargo 28 suites 55 tests 0 failed, gates green.
- **0.50.6 Cluster G+H:** schema V3 saved_searches + commands, search FTS calendar hits, TS search filter mirror with defensive legacy parsing, GM3 filter/colour chips + saved searches + calendar swatch toggle, task checkbox AccessKit semantics/focus ring/notes preview/edit-card locale cleanup; vitest 77/77, gates green.
- **0.50.7 Cluster I+J:** schema V4 event_templates + Db templates/restore, atomic duplicate/make-one-off/skip/end-series repo methods + sync outbox Create/Patch fidelity, undo toast restore cancelling queued delete ops, GM3 QuickAdd templates + TemplateDeleteDialog + UndoToast + EventDetailDrawer ops + MakeOneOffDialog, nested locale keys ×5; vitest 14 files/93 tests, gates green.
- **0.50.8 Cluster K+M:** schema V5 sync_log_lines ring cap 200, backup/inspect/restore with FK-safe delete order/version tolerance/validation, Settings backup section + BackupRestoreDialog + SyncLogPanel log window, canonical oauth_client legacy migration + keyring-first env precedence wired into OAuth status/refresh/loopback/start; vitest 14 files/99 tests, gates green.
- **0.50.9 Cluster L+N:** modal helpers backdrop dismiss/fade tiers/Esc cascade/chrome close X, bundled OFL Inter font, 2px focus ring/accent caret/reduced-motion CSS; RRULE prefix normalization + EXDATE/RDATE fallback, holiday/special calendar ID percent-encoding, 404/410 Gone dead-calendar drop while healthy calendars sync, Retry-After parsing/honoring, auth error propagation, diagnostics helpers + Settings/SyncLogPanel/TopBar localized hints; vitest 16 files/115 tests, gates green.
- **0.50.10 Cluster O+P:** deskband GWLP_USERDATA WM_LBUTTONUP -> show_pill_popover show/focus + stale focus clear, pointer detach/drop on DestroyWindow failure with desktop_logic tests; CI shell job builds Vite assets before cargo test/build and root workspace release; release.yml builds frontend + Tauri GUI shell on Windows/Linux/macOS and stages src-tauri/target/release/gcalendar; package.ps1/build-installer/installer.iss adapted to Tauri shell exe + optional deskband DLL; screenshot_harness.py headless Chromium Playwright 13 frames (7 standard + 6 feature), screenshot.sh delegates with PNG checks; docs/packaging updated; version bumps package.json/Cargo.toml/src-tauri/Cargo.toml + root/src-tauri lockfiles (gcalendar* entries) with cargo metadata --locked OK; vitest 16 files/115 tests, gates green; screenshots refreshed in PR #174.
- Final gates across packages: root `cargo test --workspace --locked` all suites 0 failed; Windows-target `cargo check --locked --tests --target x86_64-pc-windows-gnu` EXIT=0; `cargo metadata --locked` root/src-tauri OK; `npx vitest run` green; `npx svelte-check --tsconfig ./tsconfig.json` 0 errors 0 warnings; `npx vite build` OK; `git diff --check` EXIT=0.

</details>

## [0.50.4] - 2026-12-29

### Highlights

- **Obsidian vault connector (Phase 1, read-only).** Settings now has an **Obsidian** section where you can enable the vault, enter the vault path (must contain a `.obsidian` folder) and optionally a note folder such as `Daily`. Invalid paths stay inline-safe and keep the connector off until fixed. **Rescan** rereads the vault and shows a localized connected status.
- **Vault notes are visible in Agenda.** Daily-note events merge into the Agenda timeline by date/time with a rounded **vault** badge, open vault tasks appear below the days with their due date and the same badge, and today's **Daily note** panel renders headings, tasks, bullets, quotes and cleaned wiki/markdown links, with the read-only privacy hint. Wiki/markdown links are cleaned for display; gcalendar never writes to the vault.
- **Automatic refresh.** A debounced filesystem watcher rescans on markdown changes and refreshes the Agenda without restarting. The Obsidian section, daily-note panel and guard errors are localized in all five interface locales.

<details>
<summary>Technical details (0.50.4 overlay Cluster D Obsidian Phase 1)</summary>

- `src-tauri/Cargo.toml` links workspace crate `gcalendar-obsidian` (parser/vault/watch); lock updated with pure-Rust comrak/notify/walkdir/serde_yaml (Windows-target cross compile OK).
- `src-tauri/src/obsidian.rs`: cloneable `ObsidianHandle` (snapshot + guard error shared state, reload signal channel); validation gate `apply_settings` reverts `obsidian_enabled=false` with guard keys `obsidian.err_no_path/not_found/not_dir/not_vault` and scans via `scan_vault` local-date rule; manual `rescan_command`; `spawn_obsidian_worker` thread owns `VaultWatcher` on note folder/vault root, drains ticks, debounces 400 ms then rescans and emits `gcal://obsidian-changed`; DTOs `ObsidianStatusDto/SnapshotDto/EventDto/TaskDto/DailyNoteDto/DailyNoteLineDto` with server-side `clean_inline_links` and line classification (heading/task/bullet/quote/plain).
- `AppSettings` gains serde-defaulted `obsidian_enabled/obsidian_vault_path/obsidian_note_folder` (`obsidianEnabled/obsidianVaultPath/obsidianNoteFolder`), patch trims paths; `update_settings` runs validation gate on obsidian-touched patches, emits status, reloads watcher; startup boot applies gate + seeds worker reload; commands `obsidian_status` and `obsidian_rescan`.
- Frontend: IPC `obsidianStatus/obsidianRescan` + `onObsidianChanged`; appStore `obsidian` state refreshed on init, settings updates and watcher event; `rescanObsidian`; SettingsDrawer GM3 Obsidian section (BookOpen icon, checkbox gate, vault path/note folder inputs, Rescan pill, connected check, inline localized guard error, read-only hint) placed between Desktop and Conflicts; AgendaView merges vault events into the existing date groups (accent dot, time or all-day, rounded-xl hover row, vault badge pill), renders open vault tasks (due/overdue window rule) and daily-note panel (formatFullDate, classified lines, error/missing/no-notes states, read-only hint) without altering Tempora GM3 tokens/layout grammar.
- Nested locale dictionaries: 15 `obsidian.*` keys added to en/id (manual Indonesian) and regenerated ru/uk/de; helper `obsidianErrorText` maps guard keys to nested strings; crates/i18n catalogs + TS mirror already carry the 15 keys ×4.
- Tests: root crates cargo 31 suites 0 failed including existing watcher stability tests (`watcher_reports_markdown_changes_and_drains`, 10 obsidian crate tests); src-tauri obsidian unit tests guard keys, invalid revert gate, valid vault scan + DTO classification; frontend locale parity (5 dictionaries) + obsidianErrorText tests (vitest 59/59); svelte-check 0/0; vite build OK; windows-target cargo check + test --no-run EXIT=0; cargo metadata --locked root/src-tauri OK.

</details>

## [0.50.3] - 2026-12-29

### Highlights

- **Network proxy setting in Settings.** You can now route Google sync and Google sign-in through an HTTP/HTTPS proxy (`http://proxy:3128`). Leave the field empty for a direct connection. The field validates your proxy URL and shows a localized inline error when the format is wrong.
- **Clearer proxy/middlebox errors.** If Google receives an HTML page instead of JSON (typical of a proxy or middlebox answering in its place), the sync status error now says so and points you to **Settings → Network proxy** instead of showing an opaque parse error.
- **Applied immediately.** Saving a new proxy rebuilds the sync worker's HTTP client and refreshes the OAuth client, and the Network proxy section is translated in all five interface locales.

<details>
<summary>Technical details (0.50.3 overlay Cluster C network proxy + diagnostics)</summary>

- Added runtime proxy slot `src-tauri/src/google/proxy.rs`: `set_http_proxy`/`http_proxy` global slot, `proxy_url_valid` (empty/http/https only; `socks5` rejected; reqwest parse check) and `google_http_client()` (30 s timeout + recorded proxy; invalid proxy logs and falls back to direct).
- `sync_worker::spawn_sync_worker` and `oauth_start` now use `google_http_client()`; startup seeds the slot from persisted `AppSettings.proxy_url` in `lib.rs`.
- `AppSettings.proxy_url` (`proxyUrl`) defaults empty, trims on patch, persists via settings JSON; `update_settings` updates the global slot and sends new `SyncSignal::ProxyChanged` which rebuilds the worker HTTP client/engine and token-refresh client immediately.
- Diagnostics: `calendar_api::error_message_from_body` extracts Google JSON `error.message`/string error or returns a bounded 120-char snippet; HTML bodies get `unparseable response (N bytes): … — non-JSON body: possibly a proxy or middlebox (set a proxy address in Settings → Network proxy)`. `parse_json_body` applies the same hint to 2xx parse failures. `classify_http_status` uses it for 401/410/429/5xx/other 4xx (Conflict body kept raw), wired through calendar/tasks clients and auth token refresh.
- SettingsDrawer: GM3-styled **Network proxy** section right after Google Account (Globe icon, label, muted hint, rounded input placeholder `http://proxy:3128`, Enter/blur commit, localized inline `proxyInvalid`). Frontend `proxyUrlValid` helper mirrors Rust validation; `AppSettings`/`DEFAULT_SETTINGS` gained `proxyUrl`.
- Five Tempora nested locale dictionaries gained `settings.proxySection/proxyLabel/proxyHint/proxyInvalid` with manual Indonesian translations and regenerated ru/uk/de; crates/i18n 4 catalogs + TS mirror already carry the four proxy keys.
- Tests: runtime proxy slot/valid/build roundtrip, HTML diagnostic/classification/parse unit tests, end-to-end mock `SyncEngine` HTML 502 body records sync issue with proxy hint, AppSettings proxy_url trim/persist/legacy JSON default; frontend proxyUrlValid and 5-locale proxy key parity tests.
- Gates: vitest 57/57; svelte-check 0/0; vite build OK; crates cargo 31 suites 0 failed; src-tauri windows-target cargo check + test --no-run EXIT=0; cargo metadata --locked root/src-tauri OK.

</details>

## [0.50.2] - 2026-12-29

### Highlights

- **Sync issues are now durable and visible.** Pull failures for a calendar, a Google Tasks list, or the Tasks API are recorded per target and shown in Settings as warning cards (target name, message, first/last seen date) with a **Clear issue** pill on each card.
- Records clear automatically when the failing target pulls successfully again, and manual Clear drops the durable record immediately. The Settings Sync issues section is translated in all five interface locales.

<details>
<summary>Technical details (0.50.2 overlay Cluster B sync issues)</summary>

- Schema v2 (`CURRENT_SCHEMA_VERSION = 2`) adds `sync_issues(scope, target_id, message, first_seen, last_seen)`; migration runs idempotently for existing v1 DBs.
- Rust models `SyncIssueScope {calendar,task_list,tasks}` + `SyncIssueDto`; `Db::record_sync_issue` upserts preserving `first_seen` and refreshing `message`/`last_seen`, `Db::list_sync_issues`, `Db::clear_sync_issue`.
- `SyncEngine::pull_all` isolates non-auth calendar/task-list/tasks failures, records durable issues, continues healthy targets, clears each record on successful pull/recovery, and propagates `Unauthorized` as auth errors.
- Tauri commands `list_sync_issues` and `clear_sync_issue` registered; frontend IPC `listSyncIssues`/`clearSyncIssue`, appStore `syncIssues` + refresh on bootstrap/sync-status/syncNow/clear.
- SettingsDrawer adds Sync issues section after Sync Conflict Recovery in Tempora GM3 styling: warning cards resolve calendar summary / task-list title / localized Google Tasks label, show failure message + first/last seen dates, and rounded Clear pill calls `clearSyncIssue`.
- 3 keys (`settings.syncIssuesSection`, `settings.noSyncIssues`, `settings.syncIssueClear`) added in en/id/ru/uk/de Tempora dictionaries (+ manual ru/uk/de translations).
- Tests: schema v2 + table list, DB sync_issues upsert/clear roundtrip, SyncEngine failure record/recovery/clear for Calendar/TaskList/Tasks via mock HTTP, locale key parity.
- Gates: vitest 55/55; svelte-check 0/0; vite build OK; crates cargo 31 suites 0 failed; src-tauri windows-target cargo check + test --no-run EXIT=0; cargo metadata --locked root/src-tauri OK.

</details>

## [0.50.1] - 2026-12-29

### Highlights

- **Russian, Ukrainian and German interface locales** are now available alongside English and Indonesian — the language picker (Settings and Command Palette cycle) offers Русский, Українська and Deutsch, and the default interface language is English.
- **Localized date titles and month labels** (P40/P41): day/week/month headers use nominative month names in ru/uk/de (`Ноябрь`, `Грудень`, `Dezember`), cross-month/cross-year week ranges read naturally, and the first day of a month in the grid shows `1 грудня` / `1 декабря` / `1 Dezember` instead of an English month abbreviation.
- **Full gcalendar message mirror**: all 674 gcalendar keys are present in all four catalog locales (en/ru/uk/de) and mirrored in TypeScript, including localized join-action labels and countdown units.

<details>
<summary>Technical details (0.50.1 overlay Cluster A)</summary>

- Extended `Language` enum in `src-tauri/src/models.rs` and `src/lib/types.ts` with `Ru`, `Uk`, `De`; default settings language is now En (TS store + Rust defaults/fallback).
- Added `RU_STRINGS`, `UK_STRINGS`, `DE_STRINGS` in `src-tauri/src/i18n.rs`; localized tray/taskbar/toasts, untitled-event fallbacks, lead durations, date month prefixes, overlap/all-day tooltips and taskbar render models.
- Added generated Svelte dictionaries `src/lib/locales/{ru,uk,de}.ts` with the full Tempora key set; extended `getDict`, Settings language dropdown (5 locales), Command Palette language cycle (`en → ru → uk → de → id`), and localized `formatCountdown` + `inferPlatformLabel` templates.
- Added P40/P41 helpers in `src/lib/locales/helpers.ts` (`monthTitleName`, `monthShortName`, `monthName`, `agendaBadgeText`, `periodTitleForDay`, `periodTitleForWeek`, `formatMonthTitle`) mirroring `crates/i18n`; wired into TopBar period titles, MonthView first-of-month cells, AgendaView headers and LeftSidebar mini-month header.
- Restored/updated the TypeScript mirror `src/lib/i18n.ts` from `crates/i18n` (674 keys ×4 locales) with locale/plural/format helpers.
- Tests: `src/lib/locales/locales.test.ts` (dictionary parity + P40/P41 + formatting/join localization), `src/lib/gcal-i18n.test.ts` (TS mirror parity 674×4), desktop_logic RU/UK/DE taskbar variants; comments rebranded Tempora→gcalendar.
- Gates: vitest 53/53; svelte-check 0/0; vite build OK; crates cargo test 31 suites 0 failed; windows-target cargo check/test --no-run EXIT=0; cargo metadata --locked root/src-tauri OK.

</details>

## [0.50.0] - 2026-12-29

### Highlights

- **New Tempora-based engine.** gcalendar now runs on Tempora's architecture (Tauri 2 + Svelte 5 + Rust) with Tempora's GM3 design system preserved — taskbar widget, tray popover, Quick Add, stacked grid, reminders, sync queue and conflict recovery all come from Tempora's codebase, rebranded to gcalendar (all Tempora mentions removed from code).
- **Next-stage foundation.** Feature overlays continue in 0.50.x (ru/uk/de locales, sync issues, proxy, Obsidian, ICS/free-busy, search filters, templates/undo, backup, log-window/OAuth, a11y/sync robustness, deskband click semantics, screenshots).

<details>
<summary>Technical details (0.50.0 Tempora base)</summary>

- Imported Tempora v0.37.16 source (HEAD 756a9fd; MIT attribution retained in LICENSE): `src-tauri/src` (commands/db/desktop/google/recurrence/models/i18n/state), `src-tauri/tests`, `src` Svelte components/lib/locales, HTML shells, Vite/Tauri configs.
- Rebranded Tempora mentions in code/config/tests/UI (package/lib names, `com.gcalendar.desktop`, `gcalendar://` scheme, `gcalendar.db`/`gcalendar.exe`, tray id, window classes, i18n strings, titles) — no Tempora tokens remain in code.
- Root workspace reduced to crates (eframe app removed); src-tauri standalone Tempora workspace.
- Gates: crates cargo test 31 suites 0 failed; Tempora frontend vitest 8 files 41 passed; svelte-check 0/0; vite build OK; src-tauri windows-target cargo check + test --no-run EXIT=0; cargo metadata --locked root/src-tauri OK.
</details>

## [0.42.0] - 2026-12-29

### Highlights

- **Clearer period titles.** The header now shows a localized compact range: a single day as "5 December 2026", a week inside one month as "December 2026", weeks across months as "Nov – Dec 2026", and across years as "Dec 2026 – Jan 2027". Russian/Ukrainian month names use the nominative forms ("Ноябрь", "Грудень"), never the genitive ("ноября").
- **Month grid labels.** The 1st of each month now reads "1 Dec" / "1 грудня" (month name) instead of the weekday ("1 Tue").

<details>
<summary>Technical details (P40 + P41)</summary>

- `crates/i18n/src/lib.rs`: new nominative helpers `month_short_name`, `period_title_for_day`, `period_title_for_week` (`format_month` unchanged).
- `src/ui.rs`: `period_title` uses those helpers (day / week same month / cross month / cross year); month-view 1st-of-month cell label uses `month_name` via `agenda_badge_text` (`1 Dec` / `1 грудня`).
- `src/App.svelte`: period-title mirror updated to the same localized compact grammar via Intl.
- Tests: i18n 4-locale tests for day + 4 week forms; ui.rs month-cell label test en/ru/uk/de (gates root cargo 32 suites 0 failed; vitest 105/105; svelte-check 0/0).
- No new i18n keys.
</details>

## [0.41.0] - 2026-12-29

### Highlights

- **Google Tasks sync works again.** Syncing tasks no longer fails with a `404` HTML response from Google — the app now calls the correct Google Tasks endpoint (`users/@me/lists`), so task lists and tasks are fetched and synced normally. This also clears the misleading "possibly a proxy or middlebox" sync warning for that account.

### Changed

- Technical: `crates/google/src/client.rs` — `task_lists()` now requests `{tasks}/users/@me/lists` (was `users/me/lists`, which Google answers with a 404 HTML page). Updated path assertions/mocks in `crates/google/tests/http_client.rs`, `crates/sync/tests/http_e2e.rs`, `crates/sync/tests/multi_account.rs`. Gates: cargo workspace 32 suites 0 failed; vitest 105/105; svelte-check 0/0.

## [0.40.0] - 2026-12-28

### Highlights

- **Taskbar click opens the pill popover.** On Windows 11, clicking the gcalendar taskbar deskband now shows/focuses the keep-alive pill popover window (same path as tray/hotkey open, including clearing stale notification focus). Previously the click only logged a TODO placeholder.

### Changed

- Technical (P40): `src-tauri/src/taskbar_widget.rs` — `DeskbandHost` owns `user_data: Box<AppHandle>` with a stable heap pointer stored in the window's `GWLP_USERDATA` via `SetWindowLongPtrW` (verified with `GetWindowLongPtrW`); pointer is cleared on registration failure and before `DestroyWindow` in `deregister`; `WM_LBUTTONUP` retrieves the pointer and calls `crate::show_pill_popover` (now `pub(crate)` in `main.rs`). Pure `ClickAction::from_user_data(raw)` route helper in Windows/stub + 2 unit tests. Verified windows-target `cargo check` and `cargo test --no-run` for src-tauri on `x86_64-pc-windows-gnu`. Gates: root cargo 32 suites 0 failed; vitest 105/105; svelte-check 0/0.

## [0.39.0] - 2026-12-28

### Highlights

- **Sync/obsidian test stability.** The Obsidian vault watcher test no longer relies on a 1 s polling window or an immediate empty-drain assertion; it now waits up to 5 s for the async filesystem event and lets trailing notify events settle before checking the queue. Test temp directories use unique names and the watcher is dropped before cleanup. No app behaviour changed.

### Changed

- Technical (P39): `crates/obsidian/src/watch.rs` tests — `wait_for_tick` bounded poll (5 s), quiet-queue settle loop (2 s), unique `unique_temp_dir(label)` for both tests, drop watcher before `remove_dir_all`. Gates: cargo 0 failed; vitest 105/105; svelte-check 0/0.

## [0.38.0] - 2026-12-28

### Highlights

- **Sync issues now appear in Settings.** The Settings drawer has a Sync issues section that lists every durable pull-failure record as a warning card — account, failing calendar/task list, message and first/last seen time — with a Clear pill on each row to drop that issue and update the sidebar ⚠ count. Empty lists show a calm "No sync issues" line.

### Changed

- Technical (P38): Settings drawer gains `section_sync_issues` (placed between Sync Conflicts and Storage) backed by the existing durable `sync_issues` table; each row shows the account e-mail, resolved target label (`sync_issue_target_label`: calendar id → summary, task-list id → title, scope-level rows fall back to target), message and formatted first/last seen; Clear calls `Db::clear_sync_issue` + `clear_sync_issue_row` (removes the in-memory row and rebuilds the status line). 3 new i18n keys (`settings.section_sync_issues`, `settings.no_sync_issues`, `settings.sync_issue_clear`) in en/ru/uk/de Rust catalogs + TS mirror + smoke NEW_KEYS + authoritative values, and the Rust settings-drawer key list. Pure target-label test.
- Gates: cargo 0 failed; vitest 105/105; svelte-check 0/0.

## [0.37.0] - 2026-12-28

### Highlights

- **Delete tasks from the tasks rail.** Every task row — open or completed — now reveals a trash button on hover or keyboard focus; clicking it removes the task locally and queues the matching Google Tasks delete. An undo toast restores the deleted task (and cancels the queued remote delete). Open task rows also show the task notes as a muted second line under the title, matching the reference design system's tasks sidebar. The painted task checkbox now exposes proper checkbox accessibility semantics (role, toggled state, task title) and a visible focus ring, and the delete button is keyboard-focusable with its own focus ring.

### Changed

- Technical (P37): GoogleApi gains `task_delete` with a default Ok body (existing fakes unchanged); HttpGoogle issues `DELETE /lists/{taskListId}/tasks/{taskId}` (path segments encoded). The sync engine adds the `("task","delete")` exec arm reading payload `taskListId` + entity_id Google task id, and the task-pull pending guard now also matches `ExternalId` so a tombstoned task is not resurrected before the delete op flushes. `GCalendarApp::persist_task_delete` upserts the tombstone (`deleted_at`) and queues the Google delete op (entity_id external id, payload external list id) only when the account is Google and both task + list external ids exist; local-only tasks tombstone with no op. UI: task rows reserve a 24 px trailing trash slot (revealed on hover/focus-within; painted trash glyph + hover fill + focus ring) and an 18 px pencil slot; open rows paint an optional 12 px notes preview line; clicking trash calls `delete_task_row` (tombstone + remove row + purge transient edit data + undo toast `tasks.deleted_undo`) and undo reverts via `restore_deleted_task_in` + `cancel_task_delete_op_seqs`. Checkbox accessibility: `WidgetInfo::selected(Role::CheckBox, …, done, title)` + `draw_focus_ring`; delete button: `WidgetInfo::labeled(Role::Button, …, localized Delete)` + focus ring. Orphan inline-edit temp drafts (`TaskEditDraft` now carries `task_id`) are pruned each frame for tasks no longer present. Tests: Google HTTP DELETE 204, sync flush exec arm, sync pull tombstone survival under pending delete, app Google delete op/local no-op persistence, UI restore/cancel-op/orphan-purge helpers. 1 new i18n key `tasks.deleted_undo` in en/ru/uk/de Rust catalogs + TS mirror + smoke NEW_KEYS + authoritative values.
- Gates: cargo 0 failed; vitest 105/105; svelte-check 0/0.

## [0.36.0] - 2026-12-28

### Highlights

- **Drag a card onto a calendar to move the event between calendars.** Dragging an existing event card (timed or all-day) out of the grid onto a sidebar calendar row now moves that event into the chosen calendar — and queues Google's `move` for it. Dropping on the grid still reschedules/resizes as before. Hovering a calendar row while dragging highlights the row and labels the destination calendar on the ghost; the undo toast restores the event's original calendar.

### Changed

- Technical (P36): the sidebar calendar rows painted each frame are captured into `GCalendarApp.calendar_row_rects` by `draw_calendar_rows` (cleared at the start of `ui::draw`, so a hidden sidebar leaves no stale drop targets). A pure `calendar_drop_target(pos, rects)` hit-test resolves the row under the pointer; on card-drag release `commit_card_calendar_move` reassigns `calendar_id` (same-calendar drops and rows from another account are no-ops) and calls the new `persist_event_move_calendar(prev_calendar_id, ev)`: upserts the local row, then for Google accounts with an event external id and both source/target calendar external ids enqueues the sync engine's `("event","move")` op (entity_id = Google event id, payload `{"calendarId": src_ext, "destination": dst_ext}`, key `op-<id>-move`) — matching the existing exec arm; otherwise it reassigns locally without an op. Undo reverts through `restore_event_calendar_in` + `persist_event_move_calendar(moved_to, updated)`, queued behind the move op so Google ends on the pre-drag calendar. Status line shows `grid.moved_calendar` formatted with the destination calendar name; while hovering a calendar row the ghost pins to the original card/chip rect and labels that calendar name. 2 persistence tests (Google move op shape/local row, local-only no-op), a drop-target hit-test and a calendar-restore helper test. 1 new i18n key `grid.moved_calendar` (one placeholder) in all four Rust catalogs + TS mirror + smoke `NEW_KEYS` + multi-arg placeholder list + authoritative values, plus a Rust locale test.
- Gates: cargo 0 failed; vitest 105/105; svelte-check 0/0.

## [0.35.0] - 2026-12-27

### Highlights

- **Free/busy shown for "see only free/busy" calendars.** Calendars you can only see free/busy for (the Google `freeBusyReader` access role) now show their busy periods as soft muted blocks on the day/week time grid — read-only, painted below the event cards. On each pull the sync engine asks Google's `/freeBusy` endpoint for the busy window (now → 7 days ahead) and stores the ranges locally; only selected calendars are painted.

### Changed

- Technical (P35): `GoogleApi::free_busy` (trait default returns an empty vec so every existing fake compiles unchanged); `HttpGoogle` implements `POST {calendar}/freeBusy` with `timeMin`/`timeMax`/`items:[{id}]`, parses `calendars[<id>].busy` RFC3339 pairs to UTC (missing/unparseable entries skipped), errors mapped through `Self::check`. `pull_once` calls it for calendars whose stored access role is `freeBusyReader` and writes the ranges to the settings kv row `busy:<cal.id>` (JSON ISO pairs; auth errors propagate, other failures record a sync issue + continue, like events_list). `GCalendarApp.busy_ranges` is reloaded from those rows in `reload_from_db` (role gate + parse; unparseable rows skipped). `time_grid` paints muted alpha-0.30 rects clipped to each column's day window and the visible grid via the pure `busy_block_minutes` helper, before the cards paint so cards stay above. 3 Google mock HTTP tests, 3 sync tests, 1 loader test, 2 UI helper tests. Zero new i18n keys.
- Gates: cargo 0 failed; vitest 105/105; svelte-check 0/0.

## [0.34.0] - 2026-12-27

### Highlights

- **Drop an .ics file onto the window to import it.** Dropping a calendar file (.ics) anywhere on the gcalendar window now imports its events straight away — the same pipeline as the "Import .ics…" modal (parse, UID dedup, validation, persistence). Only `.ics` files are imported; other dropped files are ignored. Totals from all dropped .ics files land in the status line (imported / skipped / failed).

### Changed

- Technical (P34): dropped `.ics` files are polled in `eframe::App::logic` via `ctx.input(|i| i.raw.dropped_files)` (egui-winit emits `WindowEvent::DroppedFile`; desktop-only — no wasm target in this build). The modal's pipeline was split: `import_ics_file` keeps its path/read-error handling and calls the new `import_ics_content(&content)`, which formats the summary or the parse error; the shared `import_ics_body` (parse_ics_in + `dedup_by_uid` + validate + `persist_event`/`events.push`) returns `(imported, skipped, failed)` or the parse error. `handle_dropped_ics_files(files: Vec<(String, Vec<u8>)>)` filters names ending `.ics` (ASCII case-insensitive), imports through the SAME body, aggregates totals across all dropped files into ONE status line, and counts a parse error as one failed (ics.parse_error when nothing imported/skipped; zero-event files keep the modal's no-events message; a read error surfaces as ics.parse_error). 6 new tests (import, non-ics ignore + uppercase extension, parse-error count, empty list no-op, aggregation/dedup, real `raw.dropped_files` pass with a test `DroppedFile` impl). Zero new i18n keys.
- Gates: cargo 0 failed; vitest 105/105; svelte-check 0/0.

## [0.33.0] - 2026-12-27

### Highlights

- **Tasks can now be edited in place.** In the tasks rail, hovering an open task shows a pencil (✎); clicking the task's title (or the pencil) opens an edit card right there: title, a 2-row notes field, a due field, and Cancel / Save pills. Save writes through the same durable path as the checkbox (store + sync outbox); an empty due field clears the due date; the due field accepts builder dates ("2026-12-31") and relative days ("tomorrow", "next monday", "25 dec", "завтра", "nächster montag" …).
- **The completed section now animates.** The tasks rail's "Show completed" disclosure gained a rotating chevron (▸ → ▾) and a soft fade + few-pixel slide-in for the revealed rows (over the press duration, the settings easing). Reduced-motion tiers degrade to an opacity-only fade; "Off" is instant.
- New localisation strings for the edit card across all four languages (en/ru/uk/de), with the frontend mirror + smoke test kept in parity.

### Changed

- Technical (P32–P33): `task_row`'s single hit zone is split — the 16 px checkbox slot keeps the completion toggle (the FR-6 durable path, unchanged), the title slot opens the edit card (open rows only; completed rows stay checkbox-only); open rows gain an 18 px pencil slot (title/checkbox positions unchanged). New transient `TaskEditDraft` (egui temp data keyed by the task id) + `save_task_edit` via `persist_task_update`: trimmed title (empty keeps the old one), trimmed notes (empty → None), due — empty CLEARS it (the reference's clearDueDate rule); non-empty parses as a builder date (`%Y-%m-%d` / `%Y%m%d`) or the 0.32.0 date-jump NLP; unparseable due keeps the stored value. `completed_section`'s plain button is replaced by a painted two-segment chevron (rotated over the press duration with settings_ease — Full tier only; Minimal/Reduced = static chevron + opacity-only, the v1 motion-family rules; Off = instant) + a `ui.set_opacity` fade + 4 px translateY with compensated layout space. 5 new i18n keys in all 4 catalogs + the TS mirror + the vitest smoke NEW_KEYS list (strict parity).
- Gates: cargo 0 failed; vitest 105/105; svelte-check 0/0.

## [0.32.0] - 2026-12-27

### Highlights

- **Search results show colour and time.** Every event row in the search palette now carries its calendar's colour dot and a right-aligned date/time sublabel (all-day events show the date + the "all day" word); task rows show their due date (or the list name when there is none), and calendar rows get a swatch dot.
- **The search palette now lists app commands.** With the query empty (or filtered by substring) a new actions group appears: New event (C), Quick add (Ctrl+Alt+N), Today (T), view switches (D/W/M/A), theme / density / animation / language toggles (each showing the current value), Sync now (R, showing pending changes) and Settings. Every row runs the exact same code path as its keyboard shortcut.
- **Type a date and jump to it.** Searching for a bare date or relative day — "tomorrow", "next monday", "25 dec", "сегодня", "montag" — offers a "Jump to …" result at the top of the palette that moves the calendar to that date (the view is kept; the scroll lands on the new date).
- New localisation strings for the actions group and the jump label across all four languages (en/ru/uk/de), with the frontend mirror + smoke test kept in parity.

### Changed

- Technical (P29–P31): the hit row (`search_hit_row`) gained an optional colour dot and a right-aligned sublabel (≈ 0.78 alpha, tabular monospace) — presentation-only, hit-list logic and click behaviour untouched (P29). P30 adds a `PaletteActionKind` group to the palette: the static actions are filtered by substring on a non-empty query; shortcut rows show their key hint in the right slot, the cycle toggles show the current value; the cycle actions reuse the settings rows' exact setters (theme install, `density` row, `animation_mode`, `ui_locale`) and the KeyAction bodies for the shortcuts. P31 adds the pure `gcalendar_core::nlp::parse_date_jump` (reuses the quick-add parser's date extraction; a jump requires the whole query to be a matched date with no event-creation intent) with unit tests (relative/absolute day words + negative cases); the jump row sets `app.anchor` (the 0.30.0 P25 scroll-target math lands the grid) and closes the palette. 11 new i18n keys in 4 catalogs + TS mirror + the smoke NEW_KEYS list.
- Gates: cargo 0 failed; vitest 105/105 + i18n parity; svelte-check 0/0.

## [0.31.0] - 2026-12-27

### Highlights

- **Dragging out a new event previews a real draft card.** The drag-to-create ghost now wears the primary calendar's colour — a soft palette fill with a 1 px solid border and a live `HH:mm – HH:mm` label inside the block (above it when the block is too short). Holding **Shift** while dragging snaps to 30-minute steps instead of 15, and the released range commits on the same step.
- **Two-finger horizontal swipe steps the calendar.** A trackpad swipe (horizontal wheel delta) moves to the next/previous period with a momentum lock so the scroll tail doesn't keep stepping. The state machine is a pure, unit-tested module; vertical scrolling is untouched.
- **Right-click an event for Edit / Delete.** A secondary click on a grid card or an all-day chip opens a compact context menu (elevated, clamped to the screen) with **Edit** (opens the editor exactly as a plain click) and **Delete** (the existing delete-with-undo path; disabled with a lock hint when the calendar is read-only). Right-click never starts a drag.

### Changed

- Technical (P26–P28): the drag-create ghost (P26) resolves the primary calendar's palette via `palette_color_for` + `card_colors` (soft bg fill + solid border, radius 8) and shows the live range through the same `app.hm` label the B11 reschedule ghost uses; the snap math gained `snap_drag_minutes_step` / `snap_drag_step` in core (the 15-minute default path is byte-identical, the 30-minute step also drives the minimum block height) with unit tests for both steps. The swipe module (P27, `gcalendar_core::swipe`) is a deterministic state machine — 75 px accumulation, momentum lock with quiet-gap (200 ms), reversal (≥ 8 px after ≥ 80 ms) and re-acceleration (≥ 22 px at ≥ 2.4× the decayed rate, floor 10 px) unlock rules, 10 unit tests — wired into `time_grid` feeding only horizontal deltas and stepping through the existing `shift(±1)` path; the tracker resets while a grid drag, the quick-add, or an open menu/settings drawer is live. The event context menu (P28) reuses the calendar-menu Area chrome, the `calendar_menu_outside_click` close helper, and `delete_event_from_detail` (durable + outbox + undo toast); the read-only gate is the detail panel's `calendar_access_role` predicate. No new i18n strings (menu labels reuse `detail.edit` / `detail.delete` / `detail.read_only_hint`).

## [0.30.0] - 2026-12-27

### Highlights

- **The week/day header reads like a date picker.** Each day column now shows the weekday name above a date numeral in a circle — today's day sits in a filled accent circle; the grid's corner shows the display timezone's short city name (e.g. "Kyiv").
- **Declined all-day events are visibly declined.** All-day chips for events you declined now render faded with a strikethrough title — the same treatment timed cards already had.
- **Due tasks appear in the all-day strip.** Tasks whose due date falls on a visible day render as compact chips below the all-day event rows: a 10 px checkbox (accent-filled with a check when done) + truncated title; clicking a chip toggles completion (stored + synced like every other task change). Done chips are muted with a line-through. The existing "Show tasks in the all-day strip" setting (on by default) gates the feature.
- **Switching between day and week no longer yanks you to "now".** A pure Day↔Week switch (same date) keeps the grid's scroll position; boot and date changes still jump to the current time.

### Changed

- Technical (P22–P25): the per-day header is the reference's weekday-over-date-circle layout (weekday 10 px uppercase, numeral 12 px inside a 20 px circle, today = accent fill + on-accent numeral, others = plain numeral); GRID_HEADER_H bumped 20 → 36 px (the scroll-target math and the all-day strip top both mirror the constant, the `scroll_target_px` test is now expressed in the constant); the gutter corner paints `display_tz`'s short city name (`rsplit('/').next()`, "UTC" fallback). All-day chips compute the declined state with the same `self_response_status` + `card_declined` helpers as the timed cards and paint at CARD_DECLINED_OPACITY with a 1 px title strikethrough. Task chips own the rows below the event rows in the strip (`allday_task_strip` shared by the strip paint and the scroll-target estimate so they cannot drift); a press on a chip toggles the task through `persist_task_update` (durable + outbox, FR-6) without starting a strip drag. `track_grid_scroll` now sets `grid_scroll_pending` only for boot/anchor changes — a pure Day↔Week switch (both sides day/week, anchor unchanged) keeps the ScrollArea offset.

## [0.29.0] - 2026-12-27

### Highlights

- **The time grid gained the reference ruling.** Dashed half-hour lines (50 % grid colour, 2.5/2.5 dash) now sit between the solid hour lines, and the 00:00 row keeps its line but loses its gutter label.
- **The conflicts indicator is a badge.** The top-bar ⚠ counter is now a warning-triad pill (soft warning fill + warning border, tabular count) matching the reference design system's conflict badge; tooltip and click-to-open are unchanged.
- **The detail panel's title reads as the primary input.** The inline title field is larger (15 px, frameless) over a 2 px accent underline, echoing the reference's underlined editor header.
- **The text cursor takes the accent colour.** In both themes the caret in every text field now renders in the theme accent (light #1A73E8 / dark #8AB4F8), matching the reference caret treatment.

### Changed

- Technical (P18–P21, paint-only, zero plumbing): dashed half-hour lines in the day/week grid via `Shape::dashed_line` (50 % alpha grid colour); the 0-hour gutter label is skipped (`hour_label` formatting untouched); the topbar conflicts badge became a `warning_bg`/`warning` pill (12 px radius, 1 px border, monospace count); the detail panel's inline title field is frameless + 15 px + a 2 px `accent` underline across the widget rect; `gm3_style` sets `visuals.text_cursor.stroke.color = t.accent` for both themes. No new i18n strings, no state changes.

## [0.28.0] - 2026-12-27

### Highlights

- **Search results now open right under the search pill.** Instead of a floating window at a fixed position, results appear in a dropdown anchored to the top-bar search field, with a quick fade-in and full keyboard navigation (up/down, Home/End, Enter — the highlighted row scrolls into view).
- **Hover an event for a preview card.** Rest the pointer on an event card for a moment and a preview card appears: the title, the time range (plus the date when it is not today), the calendar, the location and attendees when present, and Join / Remind buttons. It is suppressed while you drag a card, so reordering stays clean.

### Changed

- Technical (P16): the palette's results surface is now an `egui::Area` anchored below the search pill (legacy floating Window kept as a one-frame fallback until the pill lays out); rows gained the keyboard-highlight affordance (`search_hit_row`); entry = 180 ms opacity-only (panel grammar, tier-aware via `motion_durations`); small-window overflow is clamped to the monitor; the hit-list logic (events / tasks / calendars partition, filter chips, saved searches) is unchanged.
- Technical (P17): `HoverPreview` dwell state (450 ms) + `event_hover_preview` — a 348 px, 16 px-radius elevated Area (shadow, opacity enter) below the card (flipped above near the screen bottom); Join opens the first conference entry point in the system browser, Remind opens the per-calendar reminder editor; suppressed while a press or grid drag is active and cleared when the pointer leaves the painted anchor rect.
- New i18n key `preview.remind` (en/ru/uk/de + TS mirror + smoke list).

## [0.27.0] - 2026-12-27

### Highlights

- **The agenda view is grouped by day with rounded date badges.** Each day's rows get a header with a circular date badge (the day numeral, in aligned tabular figures; on the 1st of a month the localized short month name, "1 Dec" / "1 января"), groups separated by hairline dividers, and today's group emphasized. The scope pill, count chip and today-jump row are unchanged.
- **The UI now renders in a bundled, OFL-licensed typeface.** Inter (v4.1 Regular) is compiled into the binary as the proportional family on every platform — no network or OS-font dependency — while the monospace (Hack) tabular-figure path for time gutters, countdowns and the new date badges is retained, so digit columns stay aligned.
- **Focused inputs now get a visible focus ring.** A 2 px accent ring (2 px offset) appears around the high-value surfaces when they have keyboard focus: the search pill (which doubles as the command-palette query field), the quick-add title field, and the modal dialog inputs.
- **The app now honours the OS reduced-motion preference.** When the system prefers reduced motion and you have not explicitly chosen a motion tier, gcalendar resolves to a "Reduced" tier: the six-duration motion table is clamped to 0/110/110/120/90/90 ms and transform-type motion (slides/drifts) is stripped to fades only. An explicit user tier always wins; the resolved tier is logged at boot.

### Changed

- Technical: new `ui::PanelAnim`-family constants `MOTION_REDUCED_MS` + `MotionMode::Reduced` (string-stored as `"reduced"`; user-selectable tiers are unchanged); a pure `resolve_motion_tier()` (explicit setting wins, OS preference only demotes the default) with unit tests; the agenda day badge (`agenda_badge_text` + the i18n crate's localized `month_name` now `pub`); `draw_focus_ring` helper wired to the four named surfaces; the bundled Inter TTF (`packaging/fonts/Inter-Regular.ttf` + `OFL.txt`, SIL OFL 1.1) registered in `install_fonts`. New i18n key `motion.reduced` (en/ru/uk/de + TS mirror + smoke lists). No new dependencies beyond the `windows` crate (target-gated, Windows only, reduced-motion probe) and `log`.
- Deviations: the macOS reduced-motion probe is a documented stub (the ObjC NSWorkspace flag would add an `objc` dependency the cross-compile setup keeps out of the graph; the user tier wins regardless); the Linux probe reads the desktop's own setting files (`$HOME/.config/gtk-3.0/settings.ini`, `kdeglobals`) — no D-Bus round-trip at boot.
- Gates: cargo test workspace green (0 failed / 1 ignored), vitest 105/105, svelte-check 0 errors / 0 warnings.

## [0.26.0] - 2026-12-27

### Highlights

- **Panels now move with the reference motion grammar.** Opening/closing the left sidebar, the tasks rail, and the event detail panel is a 240 ms eased slide (content drifts and fades a few px while the panel width eases); in Minimal mode only the fade remains, and in Off mode everything stays instant with no animation at all. One shared motion state machine drives all four surfaces, so there is no per-panel timer.
- **Navigating the calendar now has a view transition.** Moving to the previous/next period slides the calendar stage 22 px in the travel direction with a soft fade; switching views (month/week/day/agenda) fades the stage in — 160 ms, instant in Minimal/Off, and never on the first frame.
- **The detail panel now slides in from the right with a soft elevation shadow** instead of appearing instantly.

### Changed

- Technical: new `ui::PanelAnim` (settled/retarget/pulse/settle/frame_value) + `motion_stage` clip/opacity wrapper; `GCalendarApp.nav_dir` carries the travel direction; the D32 auto-collapse hard cut is preserved (retargets are skipped while the viewport forces the sidebar closed); the content drift is clipped to the panel boundary (the reference's `overflow: hidden` parity, egui `Ui::set_clip_rect`). The Off tier resolves every surface instantly with zero repaint loops. No new i18n keys, no new dependencies.

## [0.25.0] - 2026-12-26

### Highlights

- **The calendar UI was visually tightened to a reference design system.** Day/week views can now switch between a comfortable (60 px) and a compact (44 px) hour-row density — the topbar toggle now live-changes the grid and the choice persists. Event cards are rounder (8 px) and a selected card lifts with a soft shadow plus a 2 px accent ring; modals got a larger 16 px radius with a deeper shadow.
- **Calendar colors: 24 colors.** The calendar form modal now offers the full 24-color calendar palette (event colors keep the 11-color palette, so existing events are unaffected).
- **Sync status now animates.** While a sync is running the indicator spins; when it settles it turns to the success color.

### Changed

- Technical: `hour_px(density)` threading through `time_grid`, drag ghosts and the pure hit-test helpers (`grid_min_at`/`now_line_y`/`scroll_target_px`); new `on_accent` token applied to 8 accent-fill sites (contrast fixes in light and dark); 24-color `calendar_palette()` helper in `crates/core` (TS mirror already in sync); `TextShape.angle`-driven 0.9 s spin (egui 0.38). Scrollbar-token styling is documented as a deviation (egui 0.38 has no per-`ScrollArea` styling API; tokens reserved for the Tauri shell CSS). No new i18n keys, no new dependencies.

## [0.24.0] - 2026-12-26

### Added

- **For you:** a sync log window you can switch on/off in Settings → Desktop & Notifications. It floats over the calendar showing recent detailed sync lines (e.g. "synced user@gmail.com with warnings: tasks: status 404…") plus the durable issues list; closing it (✕) switches the setting back off.
- Technical: new `log_window` settings row (default "0", read at boot and in `load_settings`); the sync thread posts timestamped `sync.done`/`sync.partial`/`sync.failed` lines over the existing `SyncOutcome` channel into a 200-line in-memory ring (`sync_log_lines`/`sync_log_dirty`); a top-right `egui::Area` overlay panel (eframe multi-window is not enabled) renders Recent + Issues; 6 new i18n keys × 4 Rust locales + 4 TS catalogs.

## [0.23.0] - 2026-12-26

### Highlights

- **Settings gained a "Network proxy" section.** If Google is unreachable — e.g. a corporate or ISP proxy/middlebox answers with 404 errors — you can now enter an HTTP proxy address (`http://` or `https://`, host:port) in Settings, and every calendar sync, sharing call, and Google sign-in routes through it. Leave the field empty for a direct connection (the old behaviour).
- **Bad addresses are caught as you type.** The field validates on every keystroke: an invalid address shows an inline error and keeps the last valid route, so a typo can never break your connection.

### Changed

- `crates/google`: a process-wide proxy setting (`set_http_proxy` / `http_proxy` / `proxy_url_valid` / `http_client`). `HttpGoogle::new()` (sync, ACL, revoke) now builds its client through the shared builder, so the proxy applies everywhere without plumbing a parameter through a dozen call sites; `HttpGoogle::with_bases()` deliberately keeps a plain direct client (the HTTP E2E tests talk to a local mock and must never route through the user's proxy). An unparseable URL degrades to a direct connection with a log line — client construction never panics on a setting. SOCKS5 is not offered: reqwest is built without the `socks` feature (no new dependencies), and `http://` / `https://` CONNECT proxies cover the middlebox case.
- `src/main.rs`: `proxy_url` / `proxy_draft` / `proxy_error` app fields; the persisted row is read at boot (the startup row pattern every other setting uses) and re-read by `load_settings` on a store switch, so a switched-to store without the row resets the route — a stale proxy never survives; the two bare OAuth clients (code exchange, credentials dry-run) switched to the shared builder so sign-in honours the proxy too.
- `src-tauri` (the optional shell): seeds the process-wide proxy from the persisted row at startup and keeps it in sync when the row is written; its two bare OAuth clients (code exchange, userinfo) use the shared builder — the shell honours the setting like the main binary.
- The 0.18.0 HTML-404 diagnostic ("non-JSON body: possibly a proxy or middlebox") now points at the in-app setting (Settings → Network proxy) instead of the `HTTPS_PROXY`/`ALL_PROXY` environment variables, which this app never reads (reqwest is built without env-proxy support).
- `src/ui.rs`: new "Network proxy" drawer section right after Google Account (the route TO Google), with a hint, a validated URL field, and an inline danger-coloured error; `proxy_commit` is the live-commit gate (trim + validate + persist + apply; invalid drafts only set the error).
- i18n: 4 new keys (`settings.section_proxy`, `settings.proxy_label`, `settings.proxy_hint`, `settings.proxy_invalid`) in all four languages — Rust catalogs, TS records, smoke-test NEW_KEYS, and the drawer-keys catalog test.
- Tests (+4, workspace 1175 → 1179 passed / 0 failed / 1 ignored): proxy URL validation table, process-wide setting round-trip (deliberately uses an invalid value so parallel E2E tests can never observe a routed request), the settings-row load pattern, and the commit-gate semantics.
- Version 0.22.0 → 0.23.0 (workspace, Tauri, npm, installer, both lockfiles)
- Docs: all documentation screenshots recaptured — the settings-drawer frame is 2500 px tall so every section (nine, including the new network-proxy one) fits without scrolling, the Share-modal capture now settles the fade-in so the still frame shows the opaque panel, and the standard 7-frame set was re-rendered from the release binary.

## [0.22.0] - 2026-12-25

### Highlights

- **Every remaining dialog now uses the new dialog framework.** The storage chooser, demo migration, calendar delete, make-recurring, make-one-off, recurring-series delete, ICS import, backup, reminder editor, calendar form, calendar share, and the Google sign-in wizard all open over a dimmed backdrop with a fade-in panel and a unified ✕ close button — the same treatment the conflicts and template-delete dialogs got in 0.21.0. The passive reminder widget and the search palette stay regular windows (they are not dialogs).
- **Dismissible dialogs close on a backdrop click; destructive ones don't.** ICS import (dismissible) closes on a backdrop click or ✕; every blocking confirm ignores backdrop clicks so it can't be dismissed accidentally.
- **Menus inside dialogs work.** A new headless test proves combo-box dropdowns (e.g. the invite-role picker in calendar share) open above the dialog layer and stay fully interactable.

### Changed

- `src/ui.rs`: converted 11 more `egui::Window` sites to `show_modal` — storage chooser, demo migration, calendar delete, make-recurring, make-one-off, recurring delete, ICS import (dismissible), backup, reminder editor, calendar form, calendar share. Each replicates its previous geometry exactly (position, width bounds), keeps its persisted open-state and close semantics, and maps `backdrop_clicked` / `chrome_close_clicked` onto the existing close paths. The framework still never handles Escape — the central cascade remains the sole authority.
- `src/main.rs`: converted the OAuth credentials wizard to the framework (512 px wide at 430,150) and re-baselined its geometry tests to the new panel: the rect is looked up by Area id, and the click points were re-measured against the modal (Client ID row y≈369–389, Client secret row y≈417–437).
- `src/ui.rs`, `src/main.rs`: centralized each modal's Area id in one helper used by both `ModalSpec.id` and the open-path fade reset, so the two can never drift; extended the open-path reset assertions to all 14 converted sites and documented the `reset_modal_anim_start` contract on `show_modal`.
- Tests: +2 — a headless ComboBox-popup-in-modal test (layer-registry z-order, hit-test, and option selection) and an app-sites open-path reset assertion test.
- Version 0.21.0 → 0.22.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.21.0] - 2026-12-25

### Highlights

- **Dialogs now open over a dimmed backdrop and fade in.** Modals no longer pop up flat against the app — a scrim darkens the background and the panel fades in over a fraction of a second (instant when motion is set to Off). This is the first wave of the new dialog framework: the conflicts modal and the template-delete confirmation use it now; the remaining dialogs follow in the next release.
- **Consistent dialog chrome.** Converted dialogs get a unified rounded surface panel with a title and a close (✕) button in the top-right, replacing the bare window title bar. Dismissible dialogs (like conflicts) also close on a backdrop click; destructive confirms ignore backdrop clicks so they can't be dismissed accidentally.

### Changed

- `src/ui.rs`: new Area-based modal framework — `show_modal` + `ModalSpec`/`ModalResult`; GM3 frame chrome (surface fill, 1 px border, 12 px radius, 8 px margin, `shadow_md`); the previously dead `Tokens::scrim` is now live as a premultiplied fade via `Color32::gamma_multiply`; panel + content fade via `multiply_opacity`; fade progress is `settings_ease(anim_progress(...))` over the tier's modal slot (full 200 / minimal 120 / off 0 → instant, no repaints); repaints every 16 ms while animating; the animation start is reset by each open path (`reset_modal_anim_start`, `Option<Instant>` in egui temp data)
- `src/ui.rs`: the framework never handles Escape (the central `next_esc_target`/`apply_esc_target` cascade remains the sole authority), never calls `ModalResponse::should_close()` (which would consume Escape), and never closes anything itself — callers map `backdrop_clicked` (gated by `close_on_outside`) / `chrome_close_clicked` onto their existing close semantics
- `src/ui.rs`: converted the conflicts modal (dismissible: backdrop click + ✕ + Esc) and the template-delete confirm (blocking: Cancel/✕/Esc; backdrop ignored) — geometry (position 360,200; width bounds 360–480 and 320–448) and all content/actions preserved; the conflicts modal's old in-body ✕ row is replaced by the framework chrome ✕ (same `popover.close` tooltip)
- Tests: +6 — tier fade progress, backdrop-click gating, premultiplied frame/scrim fade at p=0/0.5/1, `popover.close` present in all four catalogs, open-path animation reset, and a headless egui pass where a scrim click outside the panel dismisses the conflicts modal
- Version 0.20.0 → 0.21.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.20.0] - 2026-12-24

### Highlights

- **Animations now follow per-element durations instead of one blunt speed multiplier.** Picking the Minimal motion setting used to halve every animation duration uniformly; now each animation slot carries its own tuned duration per tier (popover, modal, drawer, view switch, checkmark), so Minimal stays crisp without feeling rushed while Full keeps its established pacing. Off still means instant, exactly as before.
- **Checking off a task now draws the checkmark.** Ticking a task in the tasks rail reveals the check stroke progressively — short stroke first, then the long one — over the configured check duration, instead of popping in fully drawn. With motion set to Off it still appears instantly, and long task titles now truncate cleanly inside the rail instead of overflowing.

### Changed

- `src/main.rs`: removed `MotionMode::scale()` (the uniform 1.0 / 0.5 / 0.0 multiplier); tier resolution now goes through a duration table
- `src/ui.rs`: new minimal-tier duration table (press 90, popover 120, modal 120, drawer 140, view 100, check 100 ms) with canonical index constants; `motion_durations(&Tokens, MotionMode)` resolves the full (140 / 180 / 200 / 240 / 160 / 160), minimal, and off (all 0) tables; the undo toast, agenda-scope pill, and settings-drawer animations resolve their duration per tier instead of scaling
- `src/ui.rs`: task-rail rows paint a custom 16 px checkbox whose two-segment checkmark (~9.5 px path) is revealed by path length with cubic ease-out at the tier-resolved check duration (full 160 / minimal 100 / off 0 ms), repainting every 16 ms while animating; the animation start is recorded per task id in egui temp data so the draw-in begins on the click frame; titles are truncated to the 264 px rail via `paint_text_truncated`
- Tests: tier-table assertions across all three tiers for both themes; `checkmark_reveal` unit tests cover p=0 (empty), p=1 (full path), proportional mid-split, and monotonic length
- Version 0.19.0 → 0.20.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.19.0] - 2026-12-24

### Highlights

- **Sync failures now stay visible in the sidebar instead of vanishing.** Previously, when a calendar or task list failed to sync you saw a transient status line and nothing else — a "dead" calendar left no trace once the pass ended. Now every failing target is recorded durably, and the account row in the sidebar grows a "⚠ N" chip: hover it to see exactly which calendar or task list is failing and with what error. The chip clears itself the moment the target syncs successfully again (or is removed on the server).

### Changed

- `crates/db/src/lib.rs`: new `sync_issues` table (schema version 6 → 7) with `migrate_v6_to_v7`; `record_sync_issue` (re-recording keeps `first_seen`, refreshes `message`/`last_seen`), `list_sync_issues` (optionally per-account), `clear_sync_issue`; wired into backup/restore (`BACKUP_TABLES`, `RESTORE_DELETE_ORDER`) and the `remove_account` cascade
- `crates/sync/src/lib.rs`: every pull failure is recorded — per calendar (`events_list` and the Gone-retry path), the tasks section as a whole (`task_lists`), and each task list — and cleared when that target succeeds again or is dropped as remotely gone; all record/clear calls are best-effort and never block the sync pass
- `src/main.rs`: `sync_issues` app state, loaded at startup, on `reload_from_db`, and on the setup path
- `src/ui.rs`: per-account "⚠ N" chip in `draw_account_rows` with a tooltip listing each failing target (calendar summary lookup, falling back to the raw id) and its last error
- i18n: `sync.issues` (en/ru/uk/de) — all four Rust catalogs + the all-locale catalog list + all four TS records + smoke NEW_KEYS
- Tests: `sync_issues_roundtrip` (db: record/refresh/filter/clear/cascade), `sync_issue_cleared_when_the_failure_recovers` + the dead-calendar assertion in `one_dead_calendar_does_not_hide_the_others` (sync); migration-chain tests extended through V7
- Version 0.18.0 → 0.19.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.18.0] - 2026-12-23

### Highlights

- **If a sync error comes from a proxy instead of Google, the status line now says so.** When the response body is an HTML page (what a proxy or middlebox returns in place of Google's JSON), the error message appends "non-JSON body: possibly a proxy or middlebox (check HTTPS_PROXY/ALL_PROXY)" — so a blocked or misconfigured proxy is obvious at a glance instead of an opaque "error".
- **Under-the-hood cleanup, no behaviour changes:** dead code from the 0.13.0 template-delete hand-off removed, the "Saved as template" status line simplified, and a stale test name corrected.

### Changed

- `crates/google/src/client.rs`: `error_message_from_body` appends the proxy/middlebox hint when the unparseable body looks like HTML (starts with `<` or contains `<html`); JSON-error extraction and the plain-snippet path unchanged
- `src/ui.rs`: dropped the dead `pending-template-delete` persisted block (nothing ever wrote the id; the live path calls `open_template_delete_modal` directly) — 0.13.0 review nit
- `src/main.rs`: `save_event_as_template` status line joins the template name directly (`templates.saved` has no `{}` placeholder in any locale; the old `line == tpl` comparison was ceremony) — 0.13.0 review nit
- `crates/google/tests/http_client.rs`: stale test name `error_body_without_message_uses_fallback` → `error_body_shapes_report_fallback_or_bounded_snippet`; the exact-message assertion now expects the proxy hint; the prefix/snippet assertions keep passing unchanged
- Version 0.17.0 → 0.18.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.17.0] - 2026-12-23

### Highlights

- **Events from all your calendars arrive now, even when one calendar is "dead".** A single inaccessible calendar (a deleted shared calendar, a Tasks API hiccup, a transient error) used to abort the entire account sync — so no events arrived at all. Each calendar now syncs independently: the broken one is recorded as a warning ("synced X with warnings: …") while the healthy ones keep receiving events.
- **Calendars with special characters in their id (holiday calendars like `uk.UA#holiday@…`) sync correctly now.** Such ids were previously cut at the `#` character when building the request URL, and Google answered 404 — the calendar never loaded and (in older builds) the whole sync aborted.
- **Sync errors are diagnosable now.** When a response comes from something other than Google (e.g. a proxy or middlebox), the status line shows the beginning of that response instead of the opaque "error".

### Changed

- `crates/google/src/client.rs`: new `encode_path_segment` — percent-encoding of every path segment built from `calendar_id` / `event_id` / `task_list_id` / `task_id` (9 URL sites in client.rs); `check()` and `refresh()` now report unparseable error bodies as `unparseable response (N bytes): <snippet>` (JSON-error extraction semantics unchanged, 410 path unchanged)
- `crates/google/src/acl.rs`: the same encoding applied at the 4 ACL URL sites
- `crates/sync/src/lib.rs`: `pull_once` isolation contract — auth-class errors (401 / Reauth / Auth) keep propagating exactly as before (the account-level refresh machinery depends on them); every other per-calendar or per-task-list failure is recorded (eprintln + joined summary) and the pass continues; the summary rides out as `AccountSyncState::last_error`
- `src/main.rs`: the status line shows the new `sync.partial` warning line when `last_error` is set, instead of a bare "synced"
- i18n: `sync.partial` (two placeholders) in en/ru/uk/de — all four Rust catalogs + all four TS records + smoke NEW_KEYS + the all-locale catalog list
- Tests: `one_dead_calendar_does_not_hide_the_others`, `tasks_failure_does_not_undo_applied_calendars` (sync); `encode_path_segment` ×3 (unit) + holiday-id `%23` path + unparseable-body snippet (http_client)
- Docs: the [0.16.0] entry's inaccurate "9 core tests" count corrected (4 recurrence + 1 models)
- Version 0.16.0 → 0.17.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.16.0] - 2026-12-23

### Highlights

- **Duplicates no longer clash with each other.** Every duplicated event now gets its own unique id (`local-dup-1`, `local-dup-2`, …), so duplicating as many times as you want in one session never overwrites anything (0.10.0 review nit).
- **A whole recurring series can be turned back into a plain one-off event in one click.** Open a repeating event and hit “Make it one-off”: the repeat (and any skipped occurrences) is cleared, the event stays exactly where it is, and the change reaches Google with the next sync. If the series has skipped occurrences, a short confirm asks first — a series without exceptions converts directly.

### Changed

- `crates/core/src/recurrence.rs`: new pure `make_one_off(ev: &mut Event) -> bool` — true only when an rrule is present; clears `rrule` + `exdates`, sets `recurring_event_id = None` (inverse of the 0.14.0 `make_recurring` stamping); the event is otherwise untouched. Core tests: recurring+EXDATEs cleared, no-rrule no-op, rrule-only, make_recurring round-trip after make_one_off
- `crates/core/src/models.rs`: `next_local_dup_id(taken)` — the next free `local-dup-{n}` id (scan-from-1, mirroring `next_local_calendar_id`); the 0.10.0 duplicate path (Quick Add) now mints unique ids through it; 0.10.0 payload tests keep pinning the shape
- `src/ui.rs`: “Make it one-off” action in the event detail panel (recurring-only — the inverse gate of the 0.14.0 “Make it repeat…” action): direct action when `exdates` is empty, otherwise the 0.13.0 confirm-modal pattern (`MakeOneOffModal`, 9th persisted modal in the Esc cascade); confirms through the existing `persist_event_update` path, so the now-empty recurrence rides the 0.12.0 full-fidelity payload to Google
- `src/main.rs`: the 9th persisted modal in the Esc cascade (`EscTarget::MakeOneOff`, snapshot field, topmost-first close order; cascade tests extended 19/18)
- merge-fixup cosmetics: the duplicated `make_recurring_modal` doc block dropped; the 0.14.0-merge mashed lines re-wrapped
- i18n: 3 new keys (`rec.make_one_off`, `rec.make_one_off_title`, `rec.make_one_off_exdate_confirm`) in en/ru/uk/de (Rust + TS, all four records) + smoke NEW_KEYS
- Version 0.14.0 → 0.16.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.15.0] - 2026-12-23

### Highlights

- **Deleting a template or a whole recurring series is now truly safe — a 5-second undo toast offers to bring it right back.** Confirm the template-delete dialog or the recurring-series dialog and, instead of the row simply vanishing, a bottom undo toast appears for 5 seconds with an Undo button. Press it and the template is re-inserted under its own id (the Quick Add Templates row shows it again), or the whole series is restored with its repeat rule intact. Regular one-off events keep their existing undo toast, unchanged.

### Added

- `src/ui.rs`: the template-delete confirm dialog now snapshots the `EventTemplate` row before the delete and, when the row was found, pushes the existing single-slot undo toast with the new `templates.deleted_undo` message key. Its revert re-inserts the cloned row through the new store path and refreshes the list.
- `src/ui.rs`: the recurring-series confirm dialog keeps using the shared delete path (`delete_event_from_detail`) but passes the new `events.series_deleted_undo` toast key; the shared revert re-inserts the event with its `rrule` intact and neutralises the queued outbox `delete` op exactly the way the one-off delete + undo does, so both undos end on identical outbox rows.
- `src/ui.rs`: `delete_event_from_detail` gained a `message_key` parameter (the detail-panel trash keeps `detail.event_deleted`, behaviour unchanged); the former inline revert body is extracted to the shared `revert_deleted_event` helper used by both toast paths.
- `crates/db`: `Db::upsert_event_template` — re-inserts a template under its existing id (`INSERT OR REPLACE`), so an undo restores the exact deleted row instead of a fresh millisecond id.
- `src/main.rs`: `GCalendarApp::restore_event_template` — the undo revert: `upsert_event_template` + `reload_event_templates()` so the Quick Add Templates row shows the restored template again.
- i18n: `templates.deleted_undo`, `events.series_deleted_undo` in all four Rust catalogs (`crates/i18n/src/lib.rs`, en/ru/uk/de, fixed wording — the toast appends its own Undo button, mirroring `detail.event_deleted`) and all four TS records (`src/lib/i18n.ts`), added to `NEW_KEYS` in `src/lib/smoke.test.ts` plus a new all-locale resolution test.

### Changed

- Tests: `template_delete_undo_reinserts_the_exact_template` (same id, every field intact), `series_delete_undo_restores_rrule_and_outbox_matches_oneoff` (rrule intact; outbox rows identical to a one-off delete + undo — the queued delete op is gone, only the restored row's own `update` op remains), and `second_undo_toast_replaces_the_first` (single-slot semantics: a second toast discards the first one's revert).
- Version 0.13.0 → 0.15.0 (workspace, Tauri, npm, installer, both lockfiles). 0.14.0 (convert one-off events into recurring series) ships in parallel; this release targets the next version after it.

## [0.14.0] - 2026-12-23

### Highlights

- **Turn any one-off event into a repeating series — pick daily/weekly/monthly/yearly, the day, and the interval, done.** Open a one-off event's detail panel and press "Make it repeat…": choose the frequency (daily / weekly / monthly / yearly), the weekday chips for a weekly series (your event's own weekday is preselected), "on day N" or "on the Nth <weekday>" for a monthly series (your event's own day is the default), and a ×1..×9 interval. Confirm and the event becomes the master of the new series — the first occurrences appear on the grid immediately, and the rule is pushed to your Google calendar on the next sync through the 0.12.0 full-fidelity update payload.

### Added

- `crates/core/src/recurrence.rs`: `make_recurring(ev: &mut Event, cfg: &RecurrenceConfig) -> bool` — the pure conversion helper: assigns `ev.rrule = Some(rrule_from_builder(cfg))`, clears `ev.exdates` (a freshly made series has no exceptions — stale EXDATEs would silently drop occurrences of the new series), and stamps master identity (`ev.recurring_event_id = None`, mirroring the create-time NLP path); start/end and every other field are untouched. Returns `false`, leaving the event completely untouched, for unbuildable configs (zero interval, a weekly `byday` outside ISO 1..=7, or a monthly `bymonthday`/`byday_nth` outside the ranges the builder accepts). 9 unit tests pin: weekly default (empty byday = bare `FREQ=WEEKLY`, the documented own-weekday shape), monthly BYMONTHDAY, monthly Nth-weekday, yearly, interval>1 emitted, interval=1 omitted, unbuildable cfg → `false` + rrule untouched (including the synthetic pre-set-None case), stale EXDATEs cleared, and start/end/summary untouched.
- `crates/core/src/recurrence.rs`: `RecurrenceFreq`/`RecurrenceConfig` gained `Default` (daily, interval 1) so the helper and the UI can build a baseline config.
- `src/ui.rs`: the detail panel now shows a "Make it repeat…" action for every non-recurring event (recurring events keep the 0.9.0 skip/end buttons); the action opens a new egui-persisted modal (`MakeRecurringModal`) following the existing modal/pill patterns — frequency preset pills (reusing `rec.freq.*`), weekly weekday chips (i18n weekday names), monthly "day N" / "Nth <weekday>" options (reusing `rec.day_of_month` / `rec.monthly.by_nth` / `rec.nth.*`), and a ×1..×9 interval control. Confirm runs `make_recurring` and persists through the existing `persist_event_update` path — no new commit path, no new widget types.
- `src/main.rs`: the "Make it repeat…" dialog joined the D21 Esc cascade (`EscTarget::MakeRecurringModal`, `OverlaySnapshot.make_recurring_modal`, the eighth egui-persisted modal in `any_overlay_open` / `persisted_modals_open`, Esc ≈ its Cancel pill); the cascade tests extended.
- i18n: `rec.make_recurring`, `rec.make_recurring.title`, `rec.make_recurring.week_days`, `rec.make_recurring.confirm`, `rec.make_recurring.cancel` in all four Rust catalogs (`crates/i18n/src/lib.rs`, de overlay included) and all four TS records (`src/lib/i18n.ts`), added to `NEW_KEYS` in `src/lib/smoke.test.ts` and the `rec_keys_exist_in_all_catalogs` key list.

### Changed

- Version 0.12.0 → 0.14.0 (workspace, Tauri, npm, installer, both lockfiles).
## [0.13.0] - 2026-12-23

### Highlights

- **Safer deletes — deleting a template or a whole recurring series now asks first, and any event can be saved as a reusable template from its detail panel.** Click Delete on a Quick Add template and a confirm dialog names the template before anything is removed; press the Trash icon on a recurring event and a second dialog makes it explicit that *every* occurrence of the series goes, not just the one you were looking at. Regular one-off events keep the one-click delete with its undo toast, and the existing "skip this occurrence" / "end this and following" buttons in the recurring-event detail panel are unchanged. Open any event and hit "Save event as a template": its title, description, location, duration, colour, calendar, recurrence rule and custom reminders are snapshotted, named after the event (editable) and appear in the Quick Add template picker straight away.

### Added

- `crates/core/src/templates.rs`: `template_from_event(ev, name) -> Option<EventTemplate>` — pure snapshot builder (id left empty for the store to mint, name trimmed, blank name refused, duration = `end - start` clamped at zero, `rrule` → `recurrence`, custom reminders → canonical JSON, `None` for calendar defaults); 3 unit tests.
- `crates/core/src/models.rs`: `Event::reminders_json()` — canonical core-`Reminder` JSON array for the event's custom reminders (`None` when empty), used by the template snapshot.
- `src/main.rs`: `GCalendarApp::save_event_as_template(&mut self, ev, name) -> bool` — persists through `db.add_event_template`, refreshes the template list, sets the `templates.saved` status line; 2 tests (persists + refreshes, blank name refused).
- `src/ui.rs`: `TemplateDeleteModal` (`open_template_delete_modal` / `template_delete_modal` / `close_template_delete_modal`) and `RecurringDeleteModal` (`open_recurring_delete_modal` / `recurring_delete_modal` / `close_recurring_delete_modal`) — egui-persisted confirm dialogs following the `CalendarDeleteModal` pattern (unique ids, danger-fill Delete pill, Cancel pill, Esc = Cancel); `persisted_modals_open` extended to a 7-tuple; both rendered from `draw` after `calendar_delete_modal`.
- `src/ui.rs`: Quick Add template Delete now opens the template confirm instead of calling `remove_event_template` directly; the detail panel's Trash glyph routes recurring events (`ev.is_recurring()`) to the series confirm and leaves single events on the immediate delete; a "Save event as a template" button + inline name field (prefilled from the event summary) in the detail body calls `save_event_as_template`.
- `src/main.rs`: Esc cascade extended — `EscTarget::TemplateDelete` / `EscTarget::RecurringDelete`, `OverlaySnapshot::template_delete_modal` / `recurring_delete_modal`, `next_esc_target` checks the delete dialogs first (topmost), `apply_esc_target` arms call the close helpers; existing Esc-cascade tests updated (17 fields / 16 steps).
- i18n: `templates.delete_title`, `templates.delete_confirm`, `templates.saved`, `templates.save_event`, `events.delete_series_title`, `events.delete_series_confirm`, `events.delete_series_action` in all four Rust catalogs (`crates/i18n/src/lib.rs`) and all four TS records (`src/lib/i18n.ts`), added to `NEW_KEYS` in `src/lib/smoke.test.ts`.
- Tests: i18n key/render checks for all four locales (placeholder filled, no leftover `{}`), template-delete and recurring-delete modal open/close/Esc-mirrors-Cancel state tests, recurring-routing predicate test.

### Changed

- The detail panel's pre-existing skip-this / end-this-and-following buttons (`skip_occurrence` / `end_series_at`) are untouched — no confirm dialog added there.
- Version 0.12.0 → 0.13.0 (workspace, Tauri, npm, installer, both lockfiles).

## [0.12.0] - 2026-12-23

### Highlights

- **Your Google calendar now stays in full agreement with the app.** Every sync operation carries the event's full picture: recurring rules and exception dates, attendees, the organizer, meeting links (conference data), and the event's own status. A duplicated or edited recurring event no longer drifts between the local app and your Google calendar — the copy 0.10.0 creates, and the skip/end edits 0.9.0 added, now reach Google with all their details.

### Added

- `src/main.rs`: `event_insert_op_payload` (insert ops — Quick Add and the 0.10.0 duplicate path) and `append_event_full_fidelity` now ride along with both update and insert payloads: `recurrence` (RFC 5545 lines, RRULE first, then EXDATE/RDATE), `attendees` (the stored list, in the google crate's `GAttendee` wire shape), `organizer` (email), `conferenceData` (uri + label entry points), and `visibility` (only when it deviates from Google's default) — every field omitted when empty, so PATCH bodies stay minimal (an absent field is untouched).
- `crates/google/src/dto.rs`: `GAttendee`/`GConference`/`GEntryPoint` gained `skip_serializing_if = "Option::is_none"` so the write side never emits null/empty noise; the read side (`default`) is unchanged.
- 5 new payload-shape tests in `src/main.rs` (recurring + attendees carries every field; plain event omits all full-fidelity fields; insert recurring carries the recurrence lines; plain insert stays minimal; 0.10.0 duplicate with attendees carries them through).

### Changed

- `crates/sync/src/lib.rs`: the op executor forwards the new optional fields through to the Google API request builders (recurrence lines and the attendee/organizer/conference blocks) — verified against the existing flush path, no behaviour change for accounts without Google.
- Version 0.9.0 → 0.12.0 (workspace, Tauri, npm, installer, both lockfiles).
## [0.11.0] - 2026-12-23

### Highlights

- **Add your own event colors — pick any hex and it appears everywhere: grid, pickers, search chips, ICS export.** In Settings → Appearance (or right inside the event color picker) choose any color with the color button; it is saved to the `custom_colors` setting and becomes a new slot in the event palette (ids 12, 13, …), so every surface that shows an event color — week/day/month/agenda grids, the calendar form swatches, the event detail picker, the 0.7.0 search color chips and `.ics` export — uses it consistently. Custom colors are case-insensitively de-duplicated, invalid hex is dropped, and removing a color in Appearance takes it out of the palette.

### Added

- `crates/core/src/palette.rs`: `FIRST_CUSTOM_ID` (12), `normalize_custom_hex` (`#RRGGBB` uppercase, trims, accepts optional `#`), `sanitize_custom_colors` (order-preserving, case-insensitive dedup, invalid entries dropped), `effective_palette(preset, custom)` returning the preset's 11 colors plus user customs with stable ids 12, 13, … — an empty custom list is exactly the 11 preset colors. 4 unit tests cover preset+custom ids, dedup, invalid-hex dropping and the empty case
- `crates/core/src/models.rs`: `is_valid_color_id` (any id >= 1) shared by `Event::validate` and `Calendar::validate`, so custom ids 12..=255 are accepted while id 0 still errors with the same message; edge + inline tests updated
- `crates/core/src/ics.rs`: `export_ics_with_palette` / `export_ics_expanded_with_palette` write the RFC 7986 `COLOR:#RRGGBB` line resolved through the effective palette (preset slots and custom ids); the legacy `export_ics` / `export_ics_expanded` signatures delegate with no palette and remain unchanged
- `crates/core/tests/ics.rs`: palette export test — custom id 12 emits `COLOR:#0A84FF`, preset slot 1 emits `COLOR:#D50000`, legacy export has no `COLOR:` line
- `src/ui.rs`: `custom_event_colors` / `write_custom_event_colors` / `add_custom_event_color` (persisted to the `custom_colors` settings row as a JSON array via `db_set`), `effective_event_palette`, `palette_color_for`, `color_name_for` (custom ids show their hex), `calendar_row_color_for`; grid cells, calendar form swatch grid, calendar delete dot, event detail picker, search color chips and the Appearance "Custom colors" section all read the effective palette; "Add custom color" color button in the event picker and Appearance
- `src/main.rs`: `export_ics_range` uses `export_ics_expanded_with_palette` with the effective palette
- i18n: `colors.custom`, `colors.add_custom`, `settings.custom_colors`, `settings.custom_colors_empty` in all four Rust catalogs (`crates/i18n/src/lib.rs`) and all four TS records (`src/lib/i18n.ts`), added to `NEW_KEYS` in `src/lib/smoke.test.ts`

### Changed

- Version 0.8.0 → 0.11.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.10.0] - 2026-12-23

### Highlights

- **Duplicate any event in one click — recurring events copy to the next occurrence, others to the next day.** Open an event and hit the copy icon in the detail panel's header: an independent copy appears, titled with the original name plus a localized "(copy)" marker. If the event repeats, the copy lands on the next occurrence (weekly → +7 days, monthly → +1 month, daily → +1 day, yearly → +1 year); anything else lands on the next day. Time of day and duration are preserved — a Jan 31 monthly event copies to Feb 28/29, not Mar 2/3.
- **Everything carries over.** Location, description, colour, target calendar, reminders and the full recurrence rule (including exception dates and extra dates) are copied with the event. The original stays untouched, and the copy is a brand-new local event that syncs to Google like any quick-added one (queued in the outbox; works fully offline).

### Added

- `src/ui.rs`: "Duplicate" action in the event detail panel (painted `Copy` glyph in the header cluster, between Pencil and Trash) → `duplicate_event_from_detail`: fresh `local-{ms}` id, localized title suffix (`event.duplicate_suffix`), start via core `duplicate_shift`, original duration preserved; persisted through the existing Quick-Add path (`persist_event` = local row + outbox `insert` op for Google accounts); the copy is selected so it shows in the detail panel and grid immediately. No confirm dialog — same immediate-action style as the other panel actions.
- `crates/core/src/recurrence.rs`: pure helpers `duplicate_shift(start, rrule)` (weekly +7 d, monthly +1 mo clamped to month end, daily +1 d, yearly +1 y, none/unparseable +1 d) and `duplicate_event(ev, new_id, title_suffix)` (copies all fields, resets identity: no external_id/etag/source_key/series linkage); re-exported from `gcalendar-core`
- i18n: `event.duplicate` ("Duplicate" / "Дублировать" / "Дублювати" / "Duplizieren") and `event.duplicate_suffix` ("(copy)" / "(копия)" / "(копія)" / "(Kopie)") in all four Rust catalogs + all four TS records; `src/lib/smoke.test.ts` `NEW_KEYS` updated with both keys + authoritative value checks
- Tests: recurrence unit tests (weekly/daily/none/unparseable shifts, monthly overflow Jan 31 → Feb 28 2027 and Feb 29 2028, field-copy + identity-reset behaviour, empty-title edge case) + db test `duplicate_event_produces_an_independent_copy` (reminders + weekly rule: both rows exist, different ids, copy shifted +7 d, original unchanged)

### Changed

- Version 0.8.0 → 0.10.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.9.0] - 2026-12-22

### Highlights

- **Recurring events: skip a single occurrence or end the series from any occurrence, without touching the whole series.** Open the detail panel of a recurring event and, next to the recurrence line, two new actions appear — “Skip this occurrence” (hides only the occurrence you opened, everything else stays) and “End recurring (this and following)” (the series keeps the occurrences before the one you opened; the occurrence you opened and everything after it is gone — the cut is exclusive). No confirmation dialog — the action happens immediately and the change is saved to the database and queued for the Google sync, where the edited rule and the skipped occurrence are sent along as recurrence lines (RRULE + EXDATE).

### Added

- `crates/core/src/recurrence.rs`:
  - `skip_occurrence(&mut Event, occ)` — appends the occurrence's exact start instant to the event's `exdates` (EXDATE); idempotent — an already-excluded instant (in any accepted format) is a no-op and returns `false`. Timed events write a UTC DATE-TIME token (`YYYYMMDDTHHMMSSZ`); all-day events write a DATE token (`YYYYMMDD`, RFC 5545 §3.3.10)
  - `end_series_at(&mut Event, occ)` — closes the series **exclusively** before `occurrence`: timed events get `UNTIL = occurrence − 1 second`; all-day events get a DATE `UNTIL` = the cut date − 1 day (so the opened occurrence and everything after it is gone)
  - `close_rrule_until(rrule, until)` — the UNTIL-close extracted from `split_this_and_following` (drops any previous `UNTIL` case-insensitively, no empty segments); all-day series write a DATE `UNTIL` token
- `src/main.rs`: `GCalendarApp.selected_occurrence` — the start of the occurrence the user opened (set by every open path — grid card, month chip/overflow, agenda, up-next, detail re-open — and cleared on deselect, delete and master-level selections); the detail panel falls back to the master's base start only when it is `None`
- `src/main.rs`: the queued `update` op payload now carries the edited recurrence lines (`recurrence: ["RRULE:…", "EXDATE:…", "RDATE:…"]`) so skips and series cuts reach Google, not just the local DB
- `src/ui.rs`: the detail panel renders the two actions under the recurrence row (recurring events only); immediate actions on the existing `persist_event_update` path (local row + queued `update` op), grid refreshes on the next frame
- i18n: `rec.skip_this` / `rec.end_this_and_following` — all four Rust locales, all four TS records, and `NEW_KEYS` in `src/lib/smoke.test.ts`
- Core tests: skip removes exactly that occurrence from `expand_occurrences` output; duplicate skip is a no-op (including a differently-spelled instant); end-this-and-following is exclusive (the cut occurrence and everything after is gone), replaces (never doubles) an existing `UNTIL`, and other rule tokens survive the close; all-day series write DATE `EXDATE`/`UNTIL` tokens (`YYYYMMDD`) and an all-day skip removes exactly the excluded date

### Changed

- Version 0.8.0 → 0.9.0 (workspace, Tauri, npm, installer, `package-lock.json`)

## [0.8.0] - 2026-12-22

### Highlights

- **.ics events no longer vanish at clock changes.** Importing a calendar file whose event falls in the repeated hour when clocks go back, or in the hour that gets skipped when clocks go forward, now keeps the event instead of silently dropping it: an ambiguous time is placed at its first (earlier) occurrence, and a skipped time moves forward to the first valid moment.
- **The search "Color" label is back.** The colour filter chip in the search window now resolves its label in every language (English, Russian, Ukrainian, German).

### Fixed

- `crates/core/src/ics.rs`: `ics_instant` now matches on `chrono::LocalResult` instead of `.single()` — `Ambiguous(first, _)` resolves to the first occurrence (pre-transition offset, earlier UTC instant); `None` (spring-forward gap) shifts forward to the first valid instant (`gap_normalize`); outcomes are documented in the doc comment. Previously both returned `None` and `build_draft`'s `?` dropped the event
- `crates/core/src/ics.rs`: 3 unit tests — ambiguous wall time resolves to the first occurrence, spring-forward gap shifts forward (and keeps the 30-min default duration), unambiguous TZID regression
- i18n: `search.filter.color` added to `NEW_KEYS` in `src/lib/smoke.test.ts`; the key already existed in all four Rust catalogs (`crates/i18n/src/lib.rs`) and all four TS records (`src/lib/i18n.ts`) and resolves from `src/ui.rs`

### Changed

- Version 0.7.0 → 0.8.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.7.0] - 2026-12-22

### Highlights

- **Filter your searches by colour.** The search window now has a row of colour chips: click any swatch (you can pick several — results match any of the picked colours) to narrow results to events, tasks and calendars in those colours. "All colors" clears the pick, and the swatches follow your current colour preset, so they match what the calendar grid shows.
- **Saved searches remember your colours.** Saving a search now stores the picked colours with it, and saved searches written before colours existed still open correctly.

### Added

- `src/ui.rs`: colour chip row in the palette search (multi-select OR over `SearchFilter.color_ids`, slots 1–11, "All colors" clear chip); swatch colours come from `active_event_colors` — the 0.4.2 preset-aware palette helper is now wired into the UI instead of being dead code
- `crates/core/src/search.rs`: `#[serde(default)]` on `SearchFilter` so `saved_searches.filter_json` rows without a `color_ids` key parse as "no colour restriction"; new tests: legacy-JSON deserialization + `color_ids` round-trip
- i18n: `search.filter.color_all` in en/ru/uk/de + TS mirror (all four records); key added to `NEW_KEYS` in `src/lib/smoke.test.ts`

### Changed

- Version 0.6.0 → 0.7.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.6.0] - 2026-12-22

### Highlights

- **Clean out templates you no longer need.** Each saved template in Quick Add's Templates row now has its own Delete button — one click removes it from the list.
- **Clearer .ics import messages.** The import status line no longer double-counts a warned row as both skipped and failed; every row lands in exactly one bucket.
- **No more Windows-only hint.** The .ics import path field now shows the localized path hint on every platform.

### Added

- `src/ui.rs`: per-template Delete button in the Quick Add Templates row, wired to `GCalendarApp::remove_event_template` → `Db::delete_event_template` with list refresh
- i18n: `templates.delete` in en/ru/uk/de + TS mirror (all four records); `templates.*` keys added to `NEW_KEYS` in `src/lib/smoke.test.ts`

### Fixed

- `src/main.rs`: ICS import summary no longer adds `imp.warnings.len()` to `failed`; warned rows are counted under `skipped` only
- `src/ui.rs`: ICS import path field hint uses `ics.path_hint` instead of a hardcoded `C:\path\to\events.ics`

### Changed

- Version 0.5.3 → 0.6.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.5.3] - 2026-12-22

### Highlights

- **Backup and restore in two clicks.** Export all your data (events, tasks, conflicts, settings, saved searches, templates) to a JSON file, and restore it on any machine — with version checking, so a restore never corrupts the store.

### Added

- `crates/db`: `backup_to(path)` / `restore_from(path)` — full JSON export/restore of all tables with schema-version validation (unknown tables tolerated, version skew > 1 step → localized error)
- settings drawer: "Export data…" / "Restore data…" actions with a closable path modal (esc-cascade wired)
- unit tests: export→restore round-trip, version-mismatch error, unknown-table tolerance, corrupt-JSON → Err
- i18n: `backup.*` keys in en/ru/uk/de + TS mirror (all four records)

### Changed

- Version 0.5.2 → 0.5.3 (workspace, Tauri, npm, installer, both lockfiles)

## [0.5.2] - 2026-12-22

### Highlights

- **Import your calendar files.** Open an .ics file (Outlook, Apple, others) and its events appear in gcalendar — with recurrence, all-day events, and tentative/cancelled status. Re-importing the same file doesn't duplicate (dedup by UID).

### Added

- `crates/core/src/ics.rs`: strict `parse_ics_in` (account/calendar stamped, unparseable DTSTART → error) + `dedup_by_uid` + STATUS mapping; 10 unit tests
- `src/main.rs`: `import_ics_file` with a localized import summary; Google outbox queued only for google accounts
- `src/ui.rs`: Import .ics modal (path + Import/Cancel, Enter submits, Esc/X close) wired into the esc-cascade
- i18n: 9 `ics.*` keys in en/ru/uk/de + TS mirror (all four records)

### Changed

- Version 0.5.1 → 0.5.2 (workspace, Tauri, npm, installer, both lockfiles)

## [0.5.1] - 2026-12-22

### Highlights

- **One-click event setups.** Save the current Quick Add form (title, duration, calendar, color, repeat, reminders, location, notes) as a named template, then apply it in one click from the new **Templates** row in Quick Add — the form is prefilled for you. Handy for recurring habits ("Standup", "Dentist every 6 months", "Gym").

### Added

- `crates/core/src/templates.rs`: `EventTemplate` + pure `apply_template` (Option defaults covered by tests)
- `crates/db`: `event_templates` table on every migration path (the v5→v6 step carries the union of `reminder_notifications` + `event_templates`, following the V4→V5 saved_searches pattern) + list/add/delete APIs
- `src/ui.rs`: Templates row in the Quick Add schedule area (picker + "Save as template" name field + localized empty state), existing egui style, esc/overlay behavior untouched
- i18n: 5 `templates.*` keys in en/ru/uk/de + TS mirror (all four records)

### Changed

- Version 0.5.0 → 0.5.1 (workspace, Tauri, npm, installer, both lockfiles)

## [0.5.0] - 2026-12-22

### Highlights

- **Your reminders finally ring.** Events with reminders now show an in-app notification when they come due — with **Snooze** and **Dismiss**. The app remembers what it has already shown, so a restart doesn't re-notify you, and snoozes re-fire when the snooze window elapses.
- **Turn it off any time**: a new Reminders toggle in the settings drawer.

### Added

- `crates/core/src/reminder_due.rs`: pure due-reminder scan (`scan_due` / `skip_reason`, injectable clock) — 8 unit tests covering the boundaries (exactly-due, not-yet, overdue in/out of window, shown/snooze states)
- `crates/db`: schema V6 `reminder_notifications` (shown/snoozed state) on every migration path + reader/writer APIs + migration test
- `src/main.rs`: per-second gated tick feeds candidates + persisted state through the pure scan; settings toggle `reminders_enabled` (default on)
- `src/ui.rs`: Reminders checkbox in the settings drawer; toasts gated on the toggle
- i18n: 5 `reminders.*` keys in en/ru/uk/de + TS mirror (all four records)

### Changed

- Version 0.4.3 → 0.5.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.4.3] - 2026-12-22

### Highlights

- **Type a recurrence instead of picking it.** In Quick Add's Repeat row you can now type natural phrases — "every Monday", "every 2 weeks", "next Friday 10-11" (and the Russian/Ukrainian equivalents) — and the app builds the correct recurring rule for you.
- **More repeat presets**: "Every workday", "Every 2 weeks", "Monthly on day 1", "Yearly" join the preset picker.

### Added

- `crates/core/src/recur_nlp.rs`: pure `parse_recurrence_phrase(phrase, locale, now)` for en/ru/uk (unparseable → `None`, never panics) + expanded recurrence preset data
- Quick-Add free-text recurrence field (parses on save/blur; empty keeps the existing behavior)
- i18n: new `quickadd.*` / `recurrence.*` keys in en/ru/uk/de + TS mirror (all four records)

### Fixed

- **Drag-to-create now stores the event.** Dragging a range on the week/day grid and leaving the Quick Add title empty no longer throws the span away — the event is saved with a localized default title ("New event" / "Новое событие" / "Нова подія" / "Neuer Termin"); the Save button is no longer disabled on an empty title (user report: "drag the grid — not working").

### Changed

- Version 0.4.2 → 0.4.3 (workspace, Tauri, npm, installer, both lockfiles)

## [0.4.2] - 2026-12-22

### Highlights

- **Follow your system theme.** The new Appearance section switches the app to System / Light / Dark; in System mode it re-resolves live when the OS theme changes.
- **Color presets.** Four curated 11-color palettes (Sunset, Ocean, Forest, Berry) in the event color picker, the calendar form, and the Appearance section — pick, and the palette is applied.
- **Animation control.** Full / Minimal / Off: Off makes every transition instant (reduced-motion friendly).

### Added

- `src/main.rs`: `ThemeMode` + `resolve_theme(mode, system_dark)` (unit-tested), persisted via the existing settings row; eframe `ThemePreference` for the native window, re-resolved every frame in System mode
- `crates/core/src/palette.rs`: `PRESET_NAMES` / `preset_event_colors` (4×11 AA pairs, validated by tests); preset row in the event detail picker, the D33 calendar form and the drawer
- Motion: `MotionMode::scale()` (1.0 / 0.5 / 0.0) consumed at the existing animation sites (drawer slide, agenda segments, undo toast)
- i18n: `settings.theme.*` / `settings.animation.*` / `settings.presets` / `preset.*` in en/ru/uk/de + TS mirror (all four records)

### Changed

- Version 0.4.1 → 0.4.2 (workspace, Tauri, npm, installer, both lockfiles)

## [0.4.1] - 2026-12-22

### Highlights

- **Sync conflicts are visible now.** When the app and Google disagree (LWW sync), a ⚠ badge in the top bar opens the conflict list: every conflict shows both sides (local vs remote, timestamps) and lets you **Restore local** or **Keep remote** per item — or **Resolve all (keep remote)** in one click.

### Added

- `crates/core/src/policy.rs`: pure `ConflictSummary` + `summarize_conflicts` (newest-first by `remote_at`, expiry via `CONFLICT_TTL_DAYS`, 3 unit tests)
- `crates/db::list_conflicts_limit` reader over the existing conflict table (no schema change)
- Conflicts modal in `src/ui.rs` (rows with both sides, expired flag, empty state; ✕ button + Esc via a new `EscTarget::ConflictsModal` in the Esc cascade)
- i18n: `conflict.restore_local` / `conflict.resolve_all` / `conflict.empty` / `conflict.expires` in en/ru/uk/de + TS mirror (all four records)

### Changed

- Version 0.4.0 → 0.4.1 (workspace, Tauri, npm, installer, both lockfiles)

## [0.4.0] - 2026-12-22

### Highlights

- **Search now filters, not just matches.** The search window gains filter chips (7 days / 30 days / All + calendar scope) that narrow results as you type.
- **Saved searches.** Store the current query + filter combination under a name and reload it later — saved searches persist in the local database, across restarts.

### Added

- `crates/core/src/search.rs`: pure `SearchFilter` (calendar scope, date window, color scope) + generic `filter_hits` (7 unit tests, inclusive boundaries)
- `crates/db` schema V4→V5: `saved_searches` table (list/add/delete APIs, millis-timestamp ids — no UUID dependency)
- Search-palette chip row (date scope + calendar scope + Save) and the saved-searches list, in the existing egui style
- i18n: 12 `search.filter.*` / `search.saved.*` keys in en/ru/uk/de + TS mirror (all four records)

### Changed

- Version 0.3.3 → 0.4.0 (workspace, Tauri, npm, installer, both lockfiles)

## [0.3.3] - 2026-12-22

### Highlights

- **ICS import/export in the UI** — right-click any calendar in the sidebar to import a .ics file or export events; the existing backend commands are now reachable from the GUI.
- **Per-calendar colors** — calendars with an explicit color choice show their own color in the sidebar instead of the positional palette cycle.
- **Search hints** — the search box now shows localized hints and empty-state strings in all four languages.

### Added

- `import_ics` / `export_ics` items in the sidebar calendar context menu (wired to the existing `gcalendar_core::ics` + Tauri commands)
- `calendar_row_color(index, color_id, t)` — the swatch honors the calendar `color_id` (1..=11 Google palette), falling back to index cycling
- i18n keys `search.hint` / `search.empty` / `search.no_results` in en/ru/uk/de + TS mirror

### Changed

- Version 0.3.2 → 0.3.3 (workspace, Tauri, npm, installer)

## [0.3.2] - 2026-12-21

### Highlights

- **Google's rejections are now explained.** When the sign-in was
  rejected (the 403 access_denied you saw with the OAuth client in
  *Testing* status), the app used to say "sign-in timed out or was
  cancelled". Now you see exactly what happened and the fix: add the
  account to the client's *Test users* (or switch the project to
  *Personal* mode / *Published*), in English, Russian, Ukrainian and
  German.
- **Windows builds are getting a signature.** The release pipeline now
  signs the Windows package through SignPath (open-source path,
  SignPath Foundation) and publishes releases through a single
  human-confirmed step — so SmartScreen's "unknown publisher" warning
  goes away once the signing credentials are configured. Until then,
  releases ship exactly as before.
- **The user guide answers the two most-asked questions**: what to do
  about the SmartScreen warning, and what the access_denied message
  means.

### Added

- A friendly status message when Google rejects the sign-in: with the
  OAuth client in Testing status (`access_denied`) you now get the fix
  steps (add your account to the client's Test users, or switch the
  project to Personal mode / Published) instead of a generic "timed
  out"; other rejection codes point at the redirect URIs.
- Windows releases will be Authenticode-signed through SignPath
  (open-source path, SignPath Foundation) so SmartScreen stops
  warning "unknown publisher". The release pipeline now signs the
  Windows package and publishes releases through a single
  human-confirmed step; until the repository's SignPath credentials are
  configured it ships exactly as before. See `docs/CODE_SIGNING.md`.
- User-guide troubleshooting entries: the SmartScreen workaround
  (More info → Run / allow-list) and the access_denied fix steps.

## [0.3.1] - 2026-12-21

### Highlights

- **Your events come back when one calendar is broken.** If you saw
  "calendar labels, but no events" and a `404 Not Found` in the status
  line: a single dead calendar (deleted or suspended on the Google side,
  or a local calendar that never finished being created) used to make the
  WHOLE sync for your account fail — so no events from any calendar were
  stored. Now that one dead calendar is skipped/dropped and all the rest
  of your calendars sync normally.

### Fixed

- Sync resilience: a calendar that is gone on the remote (a suspended or
  deleted shared calendar, or a locally created calendar whose remote
  insert has not landed) no longer aborts the whole account's sync with
  `404 Not Found` — that single error used to hide **every** other
  calendar's events ("labels visible, but no events"). The dead calendar's
  row is dropped locally (or the not-yet-pushed local calendar is skipped)
  and the rest of the account keeps syncing.

### Added

- Documentation screenshots for the 0.3.0 feature set — Obsidian vault
  agenda + settings, the Share-calendar modal, the event-detail Join
  button and reminder notifications — captured by a new headless
  `feature_shots` test harness (`scripts/screenshot.sh features`). No app
  behavior change; see `docs/screenshots.md`.

## [0.3.0] - 2026-12-21

### Highlights

- **Paste works again.** Copy and paste were silently broken in every text
  box — the Google sign-in wizard, search, and the event and task fields.
  Ctrl+V (and Copy / Cut) now work everywhere. If text "would not take"
  before, it does now.
- **Your Obsidian notes show up in your calendar.** Turn on the Obsidian
  bridge in Settings and point it at a vault: today's daily note, plus any
  timed events and tasks written in your notes, appear in the agenda with a
  "vault" badge. It is strictly read-only and stays entirely on your machine
  — nothing is uploaded and nothing is ever edited.
- **Share your calendars.** A new Share dialog lets you give other people
  access to a calendar and set their role (see, comment, or edit), and manage
  or revoke access.
- **Reminders, your way.** Add and edit custom reminders right on an event,
  and set custom reminder presets in Quick-Add. (A calendar can still carry
  up to 5 reminders.)
- **Jump straight into meetings.** Events whose description or location holds
  a Zoom, Google Meet or Teams link now show a one-click Join button.
- **Safer sign-in.** Your Google sign-in tokens are moved out of plain text
  and into your operating system's secure keyring (Windows Credential
  Manager and the platform equivalent).

<details>
<summary>Technical details</summary>

### Added

- Obsidian Phase 1 — read-only vault connector (#68). New `crates/obsidian`:
  a pure `parse_note(&str) -> NoteDoc` over a comrak CommonMark AST extracts
  events (`## 14:00`, `- 14:00`, `> [!event]`), tasks (`- [ ]` / `- [x]`,
  Obsidian-Tasks emoji dates), wikilinks and YAML frontmatter; a vault guard
  requires an existing path containing `.obsidian/`; a `notify` file-system
  watch (with a Rescan fallback) re-parses on change. Vault events and tasks
  merge into the agenda and task rail with a distinct "vault" badge (D5
  recipe), and a read-only daily-note panel shows today's `YYYY-MM-DD.md`.
  15 `obsidian.*` i18n keys × 4 locales + TS mirror. The vault is strictly
  read-only and local-only (no writes, no network).
- Calendar sharing / ACL (#65). `calendarAcl` Google module (list / insert /
  update / delete + role mapping), a Share calendar modal, and
  `calendar.share.*` i18n keys × 4 locales.
- Quick-join meeting links (#60): Zoom / Google Meet / Teams URLs are
  extracted from an event's description or location into a Join button.
- Per-event reminders (D35, #61): editable reminder rows on the event's Bell
  row, plus a reminders-only event save path.
- Quick-Add custom reminders (#66): editable reminder presets in the popover
  calendar settings.

### Fixed

- Clipboard (#67): the `eframe` dependency was declared with
  `default-features = false` without re-enabling `clipboard`, so `arboard`
  was compiled out of every binary and Ctrl+V read an empty clipboard (no
  `Event::Paste`). Re-enabling the feature restores paste, Copy and Cut.
  (User report: text fields "do not take text".)
- Reminder cap (#62): the 5-reminder limit is now enforced in the
  calendar-defaults reminder editor.
- Vault source paths (#68): provenance strings are normalised to `/`
  separators so they are stable across platforms (Windows `walkdir` yields
  `\`).

### Security

- OAuth keyring migration (#59): legacy plain-text OAuth tokens are migrated
  into the OS keyring (Windows Credential Manager / platform keyring).

### Documentation

- Roadmap 0.3 planning (#58), TASKS.md cleanup (#64), sync handoff state
  (#63), and the user-facing Highlights convention (#57).

</details>

## [0.2.0] - 2026-12-20

### Highlights

- **Your tasks now live in their own panel.** A dedicated right-hand tasks
  panel: tick tasks off, add a new one in a click, see due dates, snooze, and
  a collapsible "Completed" section. Toggle it from the top bar.
- **Create and edit calendars.** Give a calendar a name, description and
  timezone, and pick a color from 11 swatches — via the "+" button next to
  "My Calendars" or "Edit" in the calendar menu. Your edits and colors now
  survive Google sync.
- **A friendlier, clearer interface.** Action buttons appear when you hover
  over a row, every icon button explains itself with a tooltip, menus close
  when you scroll or resize, and helpful empty states tell you when there is
  nothing to show.
- **Smoother, more polished feel.** Subtle hover animations, refined agenda
  spacing, and a cleaner overall look.

<details>
<summary>Technical details</summary>

### Added

- Tasks right rail (264px): dedicated tasks panel with per-list sections,
  checkbox rows, due badges, snooze, collapsed completed section, and Quick Add
  handoff; topbar toggle repointed; detail panel yields at minimum window width
  (D11).
- Calendar create/edit form modal: name, description, 11-color swatch grid with
  WCAG contrast, timezone, Local/Google badge; sidebar "+" and context-menu
  "Edit" entry points; full Esc-cascade integration (D33).
- Reveal-on-hover action buttons across popovers and quick add
  (hover/focus-within), with title + aria-label on icon buttons and egui
  hover-text on icon controls; menus dismiss on scroll/resize (D26).
- Micro-motion CSS set: hover surfaces and transition primitives (D25).

### Changed

- Agenda view polish: refined spacing and empty-state handling (D13).
- Empty states across day/week grid, agenda, popover, and quick add with proper
  localized copy (D27).
- Calendar edits (description, color) now survive Google sync pulls (D33).
- Task bookkeeping: D30 closed (delivered via C4, 0.1.2).

### Fixed

- Next-free local calendar id allocation scans from 1 instead of using the
  calendar count (D33 review fix).
- Calendar form draft buffers persist across frames; save reads current edits
  (D33 review fix).

</details>

## [0.1.2] - 2026-12-17

### Added

- eframe 0.38 shell port (egui 0.38.1: panel builders, `App::logic`/`ui` split,
  `ImageData`/`ColorImage`, theme-aware styling) and the x11/wayland eframe
  backend features — the Linux release build now links a real winit backend,
  so the release publishes Windows, Linux and macOS zips (v0.1.1 and later).
- Taskbar pill pure model (`crates/native/src/pill.rs`: countdown formatting,
  up-next content, sync badge) and the keep-alive tray popover (380×520,
  created once, hide-not-destroy, tray menu + global hotkey).
- Rebindable global hotkey for the keep-alive popover: default
  `Ctrl+Alt+Space`, persisted as `shortcut:global`, editable in
  Settings → Shortcuts; the Tauri shell re-registers it live
  (`shortcuts_set`), eframe-side writes apply at the next shell launch.
- Meeting-provider classifier (`crates/core/src/providers.rs`): 13 providers
  with URL-over-hint precedence (38 tests); "Join"-style label mapping for
  toasts/detail panels is a 0.2 consumer.
- Demo → Google one-click migration (B12): pure plan in `crates/core/src/migration.rs`
  (`classify_demo_rows` / `migration_ops`), `Db::migrate_demo_rows(promote)`
  executor (promote = flip demo calendars to local + enqueue event/task
  outbox inserts under `tx_group "demo_migration"` with idempotency keys;
  discard = terminate pending/failed queue rows + FK-ordered hard delete),
  the `migrate_demo_rows` Tauri command, the Settings MigrationModal
  (auto-triggered on first sign-in) and 17 `migration.*` strings ×4 locales.
- `sendUpdates` guest-safe editing (B9): `sendUpdates` query parameter on
  event upserts, the sync decision rule and the outbox payload field
  (all / externalOnly / none); 9 new sync decision tests.
- Release workflow: version-aware zip names (tag → root `Cargo.toml`
  fallback) and a staging-directory fix — the Linux/macOS packaging steps
  now actually produce their archives (previously "Zip file structure
  invalid").
- TypeScript 6.0.3 + a `*.css` module shim: svelte-check 4.8.1's peer
  range accepts `^6` (not `^7.0`), so the dependabot TS 7 bump lands as a
  later tier.
- Main-branch protection: `main` is now ruleset-protected (no force-push /
  delete, PR required, merge gated on the `rust` / `shell` / `frontend`
  CI jobs); tags and releases are unaffected.
- Calendar-reminders modal (C4): per-calendar default-reminder editor in
  the eframe shell (timed + all-day minute lists, live preview, "staged"
  indicator for the pending sync push, Save = stage via the B8 backend),
  and the per-event "use calendar default reminders" row (display
  inheritance, default ON) in the event editor; 15 `reminder_editor.*`
  strings in all four locales.
- Windows OS toasts (B1): the Tauri shell now displays WinRT
  `Windows.UI.Notifications` toasts for popup reminders (`toast_winrt.rs`,
  no-op on other platforms) and routes `gcal://` deep links (HKCR
  registration with per-user HKCU fallback, single-instance + launch-arg
  handling, Join/GoTo focus-and-emit, Snooze persisted for the 0.2
  scheduler consumer); `native_show_toast` drives the display best-effort.
- Localized toast action labels (B4): `action_label(action, provider,
  tag)` - a 13-provider x 5-action matrix behind the toast button labels
  (`join.toast.*` strings in all four locales), with a toast-truncation
  budget (<=14 chars) enforced by tests.
- Meeting Join buttons (B5): the event detail drawer offers
  provider-labelled Join buttons (visible only when the event has
  conferences, first three + overflow) plus copy-link; labels come from
  the 13-provider classifier (`join.*` strings in all four locales).
- Screenshots: all 7 docs frames recaptured on the eframe 0.38 build
  (C5).

### Planned (0.2.0 - wave B remainder)

- Windows taskbar widget (deskband11lib + floating-pill fallback) and the
  keep-alive tray popover (Up-Next hero, agenda, type-to-quick-add).
- Boot/wake catch-up scheduler tick host (the pure scheduler model
  shipped in 0.1.1; the snooze rows persisted by the 0.1.2 deep-link
  router are its consumer input).

## [0.1.1] - 2026-12-17

### Added

- ICS export/import: master-form and range-expanded export, tolerant import
  (per-event validation, RFC 5545 folding, `VALARM`→reminders, `TZID`/zone
  handling) in `crates/core/src/ics.rs`; toolbar "⋯" menu in the eframe
  shell and `export_ics`/`import_ics` commands in the Tauri shell; 6 new
  `ics.*` strings in all four locales.
- Real full-text search: unified `search_all` over events, tasks and
  calendars on FTS5 (schema V3, per-table triggers), BM25 ranking for
  multi-token queries and a case-insensitive LIKE fallback on FTS syntax
  errors. The search palette now runs a database query scoped to the
  selected account instead of an in-memory title filter.
- In-app OAuth client-credentials wizard: client id/secret stored in the OS
  keyring (`oauth_client`), keyring→environment precedence, masked secret
  preview, "from environment" hint and a one-click Test dry-run; 13 new
  `oauth.*` strings in all four locales.
- Multilingual quick-add parser (en/ru/uk/de): relative day words, soft
  times, word durations, recurrence hints, `#calendar` / `@location` tokens,
  confidence levels and a live parse-receipt above the quick-add input; 13
  new `nlp.*` strings in all four locales.
- Task due/overdue badges in the sidebar and Agenda, plus a time-granular
  snooze ladder (+1 h / +4 h / +12 h / +1 d, clamped to +1 d) and a
  `tasks_snooze` Tauri command; 4 new `task.*` strings in all four locales.
- RRULE builder in the event editor: presets (daily, weekly, monthly,
  weekdays, monthly-on-day-N), custom frequency/interval/weekday/
  day-of-month/end controls, live human-readable description, unknown-token
  verbatim rendering and a "show raw" escape hatch; 33 new `rec.*` strings
  in all four locales.
- Drag-to-reschedule and edge-resize on the week/day time grid (15-min
  snap, duration-preserving clamps to the 06:00–23:00 window, 6-px bottom
  resize band); recurring-instance cards are refused with a status toast;
  3 new `grid.*` strings in all four locales.
- Google Meet creation: `conference_data.create_request` on event-create
  requests (omitted entirely unless requested), conference mapping from the
  create ack into the local `Event.conferences`, and a deleted-before-flush
  tombstone guard so an unshipped create for a deleted local row never
  reaches Google.
- Per-calendar `defaultReminders` / `allDayDefaultReminders` two-way sync:
  pulled into the existing calendar columns, pushed back as a single
  best-effort `PATCH /calendars/{id}` when staged values differ (401 →
  refresh + one retry, 429 → backoff, 410 → full resync; a failed push never
  blocks the rest of the cycle).
- Windows toast model and `gcal://` deep-link protocol, pure and fully
  tested in `crates/native`: toast XML with action buttons, deterministic
  action precedence (conference > location > default) and protocol
  round-trip. OS-level WinRT dispatch ships with the Tauri-shell surface.
- Boot/wake catch-up scheduler, pure in `crates/native`: wall-vs-monotonic
  drift > 45 s triggers a same-day catch-up with per-event multi-offset
  dedup (largest offset wins, tie-break to the first dedupe key) and a
  configurable drop window for long-missed reminders.
- Proactive token refresh with a 60 s skew ahead of each sync cycle, and a
  30-day prune of expired LWW conflict rows.
- Cross-platform release builds: Linux and macOS artifacts alongside the
  existing Windows x64 zip.
- Windows InnoSetup installer (`scripts/build-installer.ps1`, `packaging/`)
  and the Tauri updater pipeline in `src-tauri` (the updater public key is
  still a placeholder).
- Opt-in live-smoke CI: the `GCAL_LIVE`-gated smoke test
  (`.github/workflows/live-smoke.yml`) when the repo variable is set with
  real Google credentials.
- Full German catalog: the partial `de` overlay is now a complete catalog
  covering every key prefix, verified against `en`; the German screenshot
  (`docs/screenshot-de.png`) is in the README gallery.
- Multi-account isolation test suites in `crates/sync` and `crates/db`.
- Localized Tauri command errors (the shell snapshots the active locale
  before OAuth awaits) and localized Svelte-mirror surfaces (conflict
  button, search hint, quick-add labels, `fmtDate`/`fmtTime` formatting).

### Changed

- RFC 3339 offset-aware EXDATE/RDATE matching in `crates/core`:
  `EXDATE`/`RDATE` values in RFC 3339 form (e.g. `2026-12-20T09:00:00+02:00`,
  as delivered by the Google `exdate` field) are normalized to UTC before
  matching against expanded occurrences, so they correctly remove (or
  re-add) the occurrence instead of being dropped.
- Tauri shell hardening: account ids now come from
  `gcalendar_native::new_account_id()`, and a failed keyring write raises a
  `keyring_ok` flag (surfaced via `login.keyring_failed`) instead of
  masquerading as a successful login.
- Client-credential resolution: the keyring `oauth_client` entry wins over
  `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` environment variables
  (blank keyring entries fall through); the environment variables remain as
  a documented fallback.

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
