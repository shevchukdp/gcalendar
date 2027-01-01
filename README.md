# gcalendar

[Repository](https://github.com/shevchukdp/gcalendar) ·
[![Latest release](https://img.shields.io/github/v/release/shevchukdp/gcalendar?label=release)](https://github.com/shevchukdp/gcalendar/releases/latest) ·
Docs: [USER-GUIDE](docs/USER-GUIDE.md) · [SECURITY](SECURITY.md) ·
[LIVE-OAUTH](docs/LIVE-OAUTH.md)

**gcalendar** is a fast, offline-first desktop client for **Google Calendar** and
**Google Tasks** — multi-account, five locales, and built on a Tempora-based
Tauri 2 + Svelte 5 + Rust engine with the GM3 design system preserved. One
native window for your whole schedule: Month, Week, Day and Agenda views,
recurring events with reminders and conference links, tasks, Quick Add, a
command palette, background sync and a durable outbox that keeps working when
the network doesn't.

![gcalendar — Week view](docs/screenshot-week.png)

## Contents

- [Highlights](#highlights)
- [Screenshots](#screenshots)
- [Download](#download)
- [Connect your Google account](#connect-your-google-account)
- [How sync works](#how-sync-works)
- [Architecture](#architecture)
- [Build from source](#build-from-source)
- [Packaging](#packaging)
- [Versioning](#versioning)
- [Privacy & security](#privacy--security)
- [Documentation](#documentation)
- [Credits](#credits)
- [License](#license)

## Highlights

- **Four views, one window** — Month grid, Monday-first Week and Day time grids
  with side-by-side lanes for overlapping events and a live "now" line, plus a
  21-day Agenda listing events and tasks that are due.
- **Real calendar editing** — RRULE recurrence (edit *this*, *this & following*,
  or *all*), popup/email reminders with snooze (1 → 5 → 10 → 30 min), 11 Google
  palette colours, attendees with response status, conference join links and
  Google Maps links built from the event location.
- **Google Tasks** — per-list task checkboxes, task due dates in the Agenda
  view, and task creation straight from Quick Add.
- **Quick Add & command palette** — `Ctrl+Alt+N` / `C` for an event (time range
  or all-day) or a task; `Ctrl+K` or the header search to jump to any event.
- **Multi-account by design** — every calendar, event, task, reminder, outbox
  entry and sync cursor is scoped to its account. A failure or re-auth on one
  account never stops the others.
- **Offline-first sync** — durable per-account outbox, `syncToken` incremental
  pull, `410 Gone` full resync, `401` → single refresh, `429`/`Retry-After`
  honoured, per-account backoff, and last-writer-wins conflicts kept for 30
  days.
- **Private by default** — OAuth 2.0 Authorization Code + PKCE (S256) over an
  ephemeral loopback redirect; tokens live only in the OS keyring, never in
  SQLite or logs. The SQLite store is a plain local file with a last-known-good
  backup.
- **Five locales** — complete English (`en`), Indonesian (`id`), Russian (`ru`),
  Ukrainian (`uk`) and German (`de`) interface catalogs, with localized date
  headers and month labels, Monday-aligned weeks by default and locale-aware
  date/time formatting.
- **Runs immediately** — first launch seeds a neutral demo snapshot (two
  accounts, sample calendars, events and tasks) so every view is usable with no
  network and no sign-in.

## Screenshots

| Month | Day |
| --- | --- |
| ![Month view](docs/screenshot-month.png) | ![Day view](docs/screenshot-day.png) |

| Agenda | Localized UI (`--locale ru`) | Localized UI (`--locale de`) |
| --- | --- | --- |
| ![Agenda view](docs/screenshot-agenda.png) | ![Russian locale](docs/screenshot-ru.png) | ![German locale](docs/screenshot-de.png) |

Feature-state screenshots — captured headlessly from the GM3 Svelte GUI by
the Playwright harness in `scripts/screenshot_harness.py` (a deterministic
mock IPC demo snapshot; no Tauri binary, network or keyring; see
[docs/screenshots.md](docs/screenshots.md)):

| Obsidian vault agenda | Calendar context menu |
| --- | --- |
| ![Obsidian vault agenda](docs/screenshot-obsidian.png) | ![Calendar context menu](docs/screenshot-share.png) |

| Event detail — quick-join | Tray popover reminder |
| --- | --- |
| ![Event detail with the Join button](docs/screenshot-detail-join.png) | ![Reminder notifications](docs/screenshot-reminder.png) |

<!-- screenshot-de added in 0.1.1 work -->

The standard seven frames (the tables above) are rendered headlessly from the
built Vite frontend (`dist/`) by the same harness:

```bash
npm run build
./scripts/screenshot.sh all --build          # docs/screenshot*.png (7 frames)
./scripts/screenshot.sh features --build     # feature frames (6 frames)
./scripts/screenshot.sh one --view month --locale de --out /tmp/month-de.png
```

`--view` accepts `month`, `week`, `day` or `agenda`; `--locale` accepts `en`,
`ru`, `uk` or `de`. An invalid view/locale, missing `dist/`, or missing
Playwright Chromium exits with code 2. The harness renders the pristine demo
snapshot in memory, never auto-syncs and never touches the keyring or your
database. See [docs/screenshots.md](docs/screenshots.md) for the frame list,
viewport sizes and CI/local requirements.

## Download

Grab the latest Windows x64 build from
[**Releases**](https://github.com/shevchukdp/gcalendar/releases/latest):

```
gcalendar-<version>-win-x64.zip
├── gcalendar.exe
├── deskband11lib.dll   (Windows taskbar deskband runtime DLL, when built)
├── README.md
└── LICENSE
```

Unzip anywhere and run `gcalendar.exe` (the Tauri GUI shell with the GM3
Svelte frontend embedded; keep `deskband11lib.dll` beside the exe). There is
no installer and nothing is written to Program Files. The
first run asks for a storage location with three choices — per-user
`%LOCALAPPDATA%\gcalendar`, machine-wide `%PROGRAMDATA%\gcalendar`, or a
portable `gcalendar-data` folder next to the executable — and remembers the
choice in the pointer file `%APPDATA%\gcalendar\location.json`. `--data-dir
<dir>` (CLI) and `GCAL_DATA_DIR` (environment) override the chooser. Fresh
stores are seeded with the demo snapshot.

> The executable is not code-signed yet, so Windows SmartScreen may show a
> warning on first launch ("More info" → "Run anyway"). Windows release
> builds will be Authenticode-signed via [SignPath](https://signpath.io)
> (open-source path, SignPath Foundation) — the pipeline is in place and
> activates once the repository's SignPath variables are configured; see
> [`docs/CODE_SIGNING.md`](docs/CODE_SIGNING.md) for the policy and the
> eligibility checklist.

## Connect your Google account

gcalendar talks to Google Calendar API v3 and Google Tasks API v1 with your own
OAuth client — no shared client, no middleman server.

1. Open the [Google Cloud Console](https://console.cloud.google.com/), create
   (or pick) a project, and enable **Google Calendar API** and **Google Tasks
   API**.
2. Configure the OAuth consent screen (External is fine; add your own Google
   account as a test user if the app is in *Testing*).
3. Create an OAuth client ID of type **Desktop app**.
4. Provide the client to gcalendar — either in the app (recommended) or through
   the environment (fallback). In the app: when you click **Add account**
   without stored credentials, a **Google API credentials** dialog opens;
   enter the client id and secret, check the pair with **Test**, and **Save**
   stores them in the OS keyring (never in SQLite). A stored keyring entry
   takes precedence over the environment variables. For the environment route,
   put these in your
   user environment variables or launch from a shell that sets them:

   ```powershell
   $env:GOOGLE_CLIENT_ID     = "<your-client-id>"
   $env:GOOGLE_CLIENT_SECRET = "<your-client-secret>"
   gcalendar.exe
   ```

   A Desktop app client always has a secret; for a public-client setup the
   secret may be left empty.
5. Click **Add account** in the sidebar. The browser opens Google's consent
   page; gcalendar listens on an ephemeral `127.0.0.1` port for the loopback
   redirect (`http://localhost:<port>`), validates `state`, exchanges the code
   with PKCE, reads your profile, stores the account row in SQLite and the
   tokens in the OS keyring under the service `com.gcalendar.desktop`
   (key `account:<uuid>/oauth_tokens`).
6. Repeat **Add account** for every Google account you want in the app. Use
   **All accounts** or pick one account in the sidebar to scope the whole UI.

Requested scopes: Calendar (read/write events and calendars), Tasks (read/write
task lists and tasks), and basic profile (`userinfo.email`,
`userinfo.profile`). Without stored or environment credentials the app keeps
running on the demo snapshot, falls back to the built-in placeholder client id
`GCAL_CLIENT_ID`, and sign-in opens the **Google API credentials** dialog.

### Corporate / Workspace accounts

Signing in with a corporate Google Workspace account (government, university or
company domain, e.g. `d.p.shevchuk@dasu.gov.ua`) can end on Google's **"Access
blocked"** page with `access_denied`. That happens when the OAuth consent screen
is still in **Testing** (unverified) and the signed-in account is not a
registered test user; on Workspace domains the organization admin may also
block unverified apps. Fix it on the console side:

1. **Add a test user** — Google Cloud Console → APIs & Services → OAuth consent
   screen → Authorized users: add the signed-in account while the publishing
   status is *Testing*.
2. **Allow the app for the organization** — for Workspace accounts ask the
   organization admin to allow the app (unverified apps setting), or set the
   consent screen to *Internal* (Workspace users sign in without verification).
3. **Complete Google verification** — for External apps used beyond your
   organization, complete Google's verification process.

Which consent screen is in play: the `client_id` you entered in the wizard (or
`GOOGLE_CLIENT_ID` in the environment) belongs to its Google Cloud project, so
that project's consent screen applies. With no client configured the app falls
back to its built-in placeholder client (`GCAL_CLIENT_ID`) described in
[Connect your Google account](#connect-your-google-account); enter your own
Desktop client in the wizard to control the consent screen. Retry **Add
account** afterwards.

## How sync works

- **Outbox** — every local change is written to SQLite and queued in the
  per-account outbox in the same transaction; the outbox is flushed on the next
  sync in sequence order. A failed op stops that account's pass and is retried
  later; other accounts are unaffected.
- **Incremental pull** — each calendar stores its Google `nextSyncToken`. Pulls
  are incremental until Google answers `410 Gone`: the cursor is cleared, a
  full resync runs, and the fresh cursor is stored.
- **Errors** — `401` on an API call triggers one token refresh and one retry;
  an `invalid_grant` error from the token endpoint (typically HTTP `400`)
  marks only that account as needing re-authorization; `429`/`503` with
  `Retry-After` is honoured ahead of the backoff ladder.
- **Cadence** — background poll every 180 s, pulls throttled to one per 15 s,
  per-account backoff `[10, 30, 120, 600, 1800]` s.
- **Conflicts** — last-writer-wins keyed on `updated_at`; when both sides
  changed since the last pull, a conflict record is kept (30-day retention) and
  shown in the detail panel with **Restore local** / **Dismiss**.
- **Reminders** — deduplicated firings, snooze ladder 1 → 5 → 10 → 30 min.
- **Backup** — after each sync cycle the store is backed up next to the
  database as `gcalendar.db.bak` (SQLite `VACUUM INTO`).

## Architecture

gcalendar uses the Tempora-based engine (Tauri 2 + Svelte 5 + Rust) with the
GM3 design system preserved. The Vite-built Svelte frontend (`dist/`) is
embedded in the Tauri shell; the shell owns the Rust state, Google clients,
sync worker and native desktop surfaces.

```
┌──────────────────────────────────────────────────────────────────────┐
│  src/  Svelte 5 GM3 "Operate" UI (Vite → dist/)                      │
│  main.ts / popover.ts / quickadd.ts · windows/*App.svelte ·          │
│  components/*.svelte · lib/locales/{en,id,ru,uk,de}.ts · TS tests    │
└───────────────────────────────┬──────────────────────────────────────┘
                                │ Tauri IPC commands + events
┌───────────────────────────────▼──────────────────────────────────────┐
│  src-tauri/  Tauri 2 GUI shell (`gcalendar.exe` / `gcalendar`)        │
│  commands · state · db · google (OAuth PKCE, sync worker, proxy)      │
│  desktop (tray, taskbar deskband, notifications, shortcuts) ·         │
│  recurrence · obsidian · ics · i18n · models                          │
└───────────────────────────────┬──────────────────────────────────────┘
                                │ path dependencies
     ┌──────────────────────────┼──────────────────────────┐
     ▼                          ▼                          ▼
 gcalendar-core                gcalendar-obsidian         standalone workspace crates
 (models, RRULE, ICS,          (read-only vault parser,  (db, google, sync, native, i18n;
  search, policy)               watcher)                  CI-tested Rust libraries)
```

| Path | What it is |
| --- | --- |
| `src-tauri/` | Shipped Tempora-based Tauri 2 GUI shell (`gcalendar.exe` / `gcalendar`) and standalone workspace: commands, state, SQLite, Google OAuth/sync, tray/taskbar/notifications/deep-link, recurrence, Obsidian, ICS |
| `src/` (Svelte 5 + Vite) | GM3 GUI entry pages (`main.ts`, `popover.ts`, `quickadd.ts`), `windows/*App.svelte`, components, nested locale dictionaries (`en`/`id`/`ru`/`uk`/`de`) and TS libs/tests |
| `crates/core` | Pure domain models, RRULE expansion, ICS policy, search, validation, LWW policy, time-zone helpers |
| `crates/obsidian` | Read-only Obsidian vault parser and debounced filesystem watcher |
| `crates/db` | Bundled SQLite library crate (rusqlite): accounts, calendars, events, tasks, outbox, conflicts, reminders, settings, FTS search |
| `crates/google` | Calendar v3 / Tasks v1 wire DTOs, OAuth 2.0 PKCE S256 + loopback redirect, async `reqwest` client, error mapping |
| `crates/sync` | `SyncEngine` library crate: outbox flush, incremental pull, 410 resync, refresh/reauth, backoff, conflict handling |
| `crates/native` | Pure native-surface models: keyring token storage, autostart, taskbar/tray/reminder schedules, shortcuts |
| `crates/i18n` | Rust message catalogs (`en`/`ru`/`uk`/`de`), plural rules and locale date/time formatting |
| `src/lib/locales/` | Svelte nested dictionaries for all five interface locales (`en`/`id`/`ru`/`uk`/`de`), parity covered by Vitest |
| `src/lib/` (TypeScript) | Shared pure TS helpers, IPC/store wrappers, diagnostics and tests |
| `mechanics.json` | Tracked 43-value behaviour sheet with provenance for tuned constants |
| `scripts/package.ps1` | Release packaging script (`release/gcalendar-<version>-win-x64.zip`) |

## Build from source

Requirements: Rust **stable** (edition 2024), and Node.js 22 + npm for the
frontend mirror. Windows is the primary target.

```powershell
# Crates workspace tests + release build
cargo test --workspace --locked
cargo build --workspace --release --locked

# GM3 Svelte frontend (build dist/ before the Tauri shell compile)
npm ci; npx vitest run; npm run check; npm run build

# Tauri GUI shell (standalone workspace; embeds dist via generate_context)
cd src-tauri; cargo test --locked --features custom-protocol; cargo build --release --locked --features custom-protocol
# -> src-tauri\target\release\gcalendar.exe
```

Always pass `--features custom-protocol` for release builds. Without it the
Tauri shell compiles in dev mode (`tauri::is_dev()` stays true) and its windows
load the Vite `devUrl` (`http://localhost:1420`) instead of the embedded
`dist/`, so launching the packaged exe shows an Edge/WebView2
`ERR_CONNECTION_REFUSED` page when no dev server is running.

Optional live smoke tests call real Google APIs and are skipped unless
`GCAL_LIVE=1` is set with a valid OAuth client:

```powershell
$env:GCAL_LIVE = "1"
cargo test -p gcalendar-google --test live_smoke
```

CI (`.github/workflows/ci.yml`) runs the full matrix on `windows-latest`:
crates workspace tests + release build, the Vite/Svelte frontend build first
and then Tauri shell tests + release build, and frontend tests, type-check and
build.

## Packaging

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

Builds the GM3 frontend (`npm run build`) and the Tauri GUI shell release
binary (`cargo build --manifest-path src-tauri/Cargo.toml --release --locked --features custom-protocol`),
then stages `release\gcalendar-<version>-win-x64\` (`gcalendar.exe`,
`deskband11lib.dll` when built, `README.md`, `LICENSE`) plus
`release\gcalendar-<version>-win-x64.zip` (the version resolved from root
`Cargo.toml`). Pass `-SkipBuild` to reuse an existing
`src-tauri\target\release\gcalendar.exe` (as CI does after building the shell).
Release artifacts are uploaded to GitHub Releases; they are not committed to
the repository.

## Versioning

gcalendar follows [Semantic Versioning](https://semver.org/) and
[Keep a Changelog](https://keepachangelog.com/). All packages in the repository
— the root `gcalendar` crate, every `gcalendar-*` workspace crate, the Tauri
shell (`src-tauri/Cargo.toml`, `tauri.conf.json`) and `package.json` — share
the same version, resolved from the root `Cargo.toml` (the README release
badge above shows the current published release).

| Change | Version bump |
| --- | --- |
| Bug fixes, docs, dependency or translation patches in the current line | patch (`X.Y.Z+1`) |
| New user-facing features, new locales, behaviour changes | minor (`0.X.0`) |
| Stable public behaviour and data format | major (`1.0.0`) |

Releases are tagged `vX.Y.Z` on `main` with notes from
[CHANGELOG.md](CHANGELOG.md).

## Privacy & security

- OAuth tokens are stored only in the OS keyring (service
  `com.gcalendar.desktop`); the SQLite store never contains tokens, and tokens
  are never logged or shown in the UI.
- Local data lives in the chosen storage location (default
  `%LOCALAPPDATA%\gcalendar\gcalendar.db`, plus `gcalendar.db.bak`); the
  pointer file `%APPDATA%\gcalendar\location.json` records the choice. Remove
  those to reset the app.
- The app only contacts Google OAuth and API endpoints (`accounts.google.com`,
  `oauth2.googleapis.com`, `www.googleapis.com`, `openidconnect.googleapis.com`).
- No telemetry, no analytics, no gcalendar-operated servers.
- Please report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## Documentation

- [User Guide](docs/USER-GUIDE.md) — views, editing, tasks, Quick Add, sync,
  shortcuts, troubleshooting.
- [Changelog](CHANGELOG.md) — notable changes per version.
- [Contributing](CONTRIBUTING.md) — development setup, test matrix, PR
  checklist, conventions.
- [Security Policy](SECURITY.md) — keyring-only token storage, OAuth PKCE
  (S256), 30-day conflict retention, vulnerability reporting.
- [Live OAuth](docs/LIVE-OAUTH.md) — how to wire real Google credentials and
  run the `GCAL_LIVE`-gated smoke test.
- [Mechanics sheet](mechanics.json) / [MECHANICS.md](MECHANICS.md) — tuned
  constants and how they were derived.

## Credits

The product idea, original two-locale reference implementation and Tempora
engine foundation come from [Tempora](https://github.com/Raincl-oud/Tempora)
(MIT). Tempora portions are used under MIT and attribution is retained in
[LICENSE](LICENSE). gcalendar keeps Tempora's GM3 design system and builds on
its Tauri 2 + Svelte 5 + Rust stack with multi-account isolation, five locales,
sync diagnostics, the Obsidian connector, ICS/free-busy and templates.

Built with [Tauri](https://tauri.app/), [Svelte 5](https://svelte.dev/) and
[Vite](https://vite.dev/) on the frontend, and Rust with
[rusqlite](https://github.com/rusqlite/rusqlite),
[reqwest](https://github.com/seanmonstar/reqwest),
[chrono](https://github.com/chrono-rs/chrono) and
[keyring](https://github.com/hwchen/keyring-rs) on the backend.

## License

[MIT](LICENSE) © 2026 shevchukdp
