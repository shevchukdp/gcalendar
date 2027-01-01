# gcalendar — User Guide

## Overview

gcalendar is a desktop Google Calendar + Google Tasks client built on the
Tempora-based Tauri 2 + Svelte 5 + Rust engine with the GM3 design system
preserved. It ships four views (Month, Week, Day, Agenda), an event editor
with recurrence, reminders and conference links, Quick Add in three modes, a
command palette, multi-account scope, an offline-first outbox with
last-writer-wins conflicts, and background sync with a 180-second poll. The
window opens at 1180×720 (minimum 900×560) and is fully usable offline.

## First run & demo data

On first launch the app seeds an offline SQLite store with a neutral demo
snapshot so every view is usable with no network and no sign-in:

- **Accounts** — *Work* (`work@gcalendar.local`, primary) and *Personal*
  (`personal@gcalendar.local`).
- **Calendars** — Work, Meetings, Personal and Holidays (Work account),
  Fitness (Personal account) and a local *Local* calendar that never syncs.
- **Events** — a weekly *Standup*, an *Algorithms lecture* with a Google Meet
  link and a location, *Lunch with team*, *Gym session*, three overlapping
  meetings (*Project review*, *Design sync*, *Sprint planning*) that show the
  side-by-side lane layout, an all-day *Public holiday* and *Assignment due*,
  plus *Lab session*, *Quiz*, *Morning run*, *Community meetup* and
  *Midterm exam* later in the month.
- **Tasks** — the *Tasks* and *Personal & fitness* lists with five sample
  tasks, one already completed.

Demo timestamps are UTC and the sample calendars declare `UTC`, so the printed
time and the position on the time grid always agree. Real data replaces the
snapshot in the same store once you sign in.

## Signing in to Google

The app uses OAuth 2.0 Authorization Code + PKCE (S256) with an ephemeral
loopback redirect (RFC 8252). Steps:

1. Create a Google Cloud project, enable **Google Calendar API** and
   **Google Tasks API**, and create an OAuth client ID of type **Desktop app**.
2. Provide the client to the app — either in the app (recommended): when you
   click **Add account** without stored credentials, a **Google API
   credentials** dialog opens; enter the client id and secret, check the pair
   with **Test**, and **Save** stores them in the OS keyring (key
   `oauth_client` — never in SQLite). Or in the environment (fallback):
   `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` (a desktop client normally
   has a secret; a public client may leave it empty). A stored keyring entry
   takes precedence over the environment variables.
3. Click **Add account** in the sidebar. The default browser opens the Google
   consent page; the app listens on a free `127.0.0.1` port for the redirect
   (`http://localhost:<port>`), validates `state`, exchanges the code with PKCE
   and shows the result in the status line (e.g. `signed in me@example.com`).
4. Tokens are stored in the OS keyring under the service
   `com.gcalendar.desktop`, key `account:<id>/oauth_tokens` — never in SQLite.

Requested scopes: Calendar (read/write), Tasks (read/write), and basic profile
(`userinfo.email`, `userinfo.profile`). Without stored or environment credentials, the
sign-in opens the **Google API credentials** dialog and the app keeps
running on the demo dataset. Repeat **Add
account** for every Google account you want in the app.

## Accounts

The sidebar **Accounts** section scopes the whole app:

- **All accounts** — show rows from every signed-in account.
- One account — only its calendars, events and tasks appear in views, the
  palette and Quick Add.

Per-account actions: **Add account**, **Default account** (marks the selected
account as the Quick Add target), **Remove account** (revokes the token where
possible and deletes its rows, reminders and outbox entries from the store). A
`●` marks the primary account, `○` the others. The sidebar also lists each
account's calendars with colour dots and checkboxes to show/hide them, plus a
per-account sync health line (offline / reauth / error / access revoked /
pending count).

## Views & navigation

| View | Shows | Navigation step |
| --- | --- | --- |
| Month | grid starting on the Monday-aligned week that contains the 1st and padded to whole weeks; period title is the anchored month; up to 3 entries per cell + `+N`, all-day strip | 1 month |
| Week | Monday-start, 7-column time grid with an all-day strip | 7 days |
| Day | one-column time grid, 06:00–23:00 visible window | 1 day |
| Agenda | 21-day list of events, then open tasks due in range | 1 day |

Use the **Today** button or `T` to jump back (today is computed in the display
timezone) and `‹` / `›` to move backward/forward. Overlapping events are laid
out side by side in lanes; a red line marks the current time; cards are clamped
to the grid so they never overflow. Click a month cell to open that day in Day
view; click any event card or agenda row to open the detail panel. Times follow
the display timezone; the clock format follows Settings → Calendar → Time
Format (24 h by default).

## Quick add

Open with `Ctrl+Alt+N` (or `C`). Pick a mode, pick the target account, type a
title, press **Enter** or **Create**:

| Mode | Result |
| --- | --- |
| Time range | event starting now, length snapped to the 15-minute grid |
| All day | all-day event ending the next day |
| Task | task added to the first task list of the target account, due now |

The placeholder is "Event or task title". Pending local changes (not yet
flushed to Google) are counted under the input. Invalid input (empty title,
end before start, too many reminders, bad reminder amount or colour) is
reported localized in the status strip and nothing is stored.

## Command palette

Press `Ctrl+K` to toggle the palette, or type in the header search box and
press Enter. It lists up to 9 events whose summary contains the query
(case-insensitive); click one to open it in the detail panel. `Esc` closes it.

## Events

Clicking an event opens the right-hand detail panel:

- **Summary** — editable inline.
- **All-day** checkbox.
- **Colour** — one of the 11 Google palette colours (Tomato … Graphite).
- **Time** — start–end in the display zone, or "All day".
- **Calendar** — calendar name and its timezone.
- **Recurrence** — the event's RRULE string, with the edit scope
  "this / this & following / all".
- **Reminders** — up to 5, popup or email, offsets 0–40320 minutes. Each has a
  **Snooze** button stepping 1 → 5 → 10 → 30 minutes; the panel shows the
  active snooze ("5 min (+10 min)").
- **Attendees** — name plus their response status.
- **Conferences** — each with a **Join** button that reports the entry point.
- **Location** — shown with a Google Maps URL and an **Open in Google Maps**
  button when a maps link is available.
- **Snap / motion** — the drag grid and the editor motion mode.

The status strip at the bottom shows the current mechanics: poll/throttle
intervals, backoff ladder, outbox and conflict counts (with the 30-day
retention window), snap, agenda span, display timezone, taskbar flag, sync
policy and palette size.

## Tasks

The **tasks** section in the sidebar lists each visible task list with its
tasks; the checkbox toggles needs-action ↔ completed. The Agenda view also
lists open tasks whose due date falls inside the 21-day window. Quick Add in
Task mode creates a task in the first list of the target account.

## Conflicts & offline behaviour

- Local edits are queued in a durable **outbox** per account (same transaction
  as the row write) and flushed on the next sync; the UI shows how many changes
  are pending.
- When both sides changed an event since the last pull, a **Conflict detected**
  banner appears in the detail panel with the reason and both versions.
  **Restore local** applies the local copy; **Dismiss** clears the record.
  Unresolved records expire after a 30-day retention window.
- Without network, the account shows `Offline — changes saved locally`;
  everything keeps working from the SQLite snapshot.

## Sync

The **Sync now** button (header) and `F5` start a sync in the background: the
outbox is flushed per account in sequence order, then an incremental pull runs
with the stored `syncToken`. A poll runs every 180 seconds (pulls are throttled
to one per 15 seconds). On failure the per-account backoff is
10/30/120/600/1800 seconds, and a server `Retry-After` (429/503) wins over the
ladder. A `410 Gone` from Google clears the cursor, forces a full resync and
stores the fresh cursor; a `401` triggers a single refresh and retry; an
`invalid_grant` marks only that account for re-authorization while the others
keep syncing. After each cycle a last-known-good copy is written next to the
store as `gcalendar.db.bak` (SQLite `VACUUM INTO`).

## Settings & languages

- **Theme** — the `◐/◑` button toggles light/dark; the initial value follows
  the Windows system preference.
- **Locale** — complete English (`en`), Indonesian (`id`), Russian (`ru`),
  Ukrainian (`uk`) and German (`de`) interface catalogs (default `en`). Pick
  the interface language in Settings; dates and month names follow the
  interface locale, and week start/time format are configurable in Settings
  (Monday and 24 h by default).
- **Display timezone** — day columns, the "now" line and all-day rows follow
  the `display_timezone` setting (`UTC` when unset).
- **Snap** — 15 minutes for the event grid; **Agenda** span is 21 days.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| `Ctrl+K` | toggle command palette |
| `Ctrl+Alt+N` | toggle Quick Add |
| `C` | open Quick Add |
| `T` | jump to today (display timezone) |
| `D` / `W` / `M` / `A` | Day / Week / Month / Agenda view |
| `S` | toggle sidebar |
| `R` | sync now (`sync_now`) |
| `F5` | run a sync cycle (additional trigger, same as **Sync now**) |
| `Esc` | close palette, Quick Add, editor, detail panel |

Single-letter shortcuts never fire while a text field has focus.

## Files & privacy

| Item | Location |
| --- | --- |
| SQLite store | `gcalendar.db` in the location picked by the first-run chooser: `%LOCALAPPDATA%\gcalendar` (per-user), `%PROGRAMDATA%\gcalendar` (machine-wide) or `gcalendar-data` next to the exe (portable); `--data-dir` / `GCAL_DATA_DIR` override |
| Last-known-good backup | `gcalendar.db.bak` next to the store |
| Storage-location pointer | `%APPDATA%\gcalendar\location.json` |
| OAuth tokens | OS keyring, service `com.gcalendar.desktop`, key `account:<id>/oauth_tokens` |

The SQLite file holds accounts, calendars, events, tasks, the outbox, conflict
records, reminder/snooze bookkeeping, FTS search index rows and settings
(`ui_locale`, `display_timezone`, `default_account_id`, `taskbar_enabled`,
`sync_policy`). Tokens stay in the keyring only and never appear in logs,
screenshots or the UI.

## Screenshots harness

Documentation frames are captured headlessly from the GM3 Svelte GUI with
the Playwright harness (`scripts/screenshot_harness.py`), driven by
`scripts/screenshot.sh`:

```bash
npm run build
./scripts/screenshot.sh all --build
./scripts/screenshot.sh features --build
./scripts/screenshot.sh one --view month --locale de --out /tmp/month-de.png
```

The harness serves `dist/` locally, serves a deterministic mock IPC demo
snapshot (in-memory calendars/events/tasks/sync logs; never auto-syncs, never
touches the keyring or your database) and captures settled headless Chromium
frames with PNG magic/size/dimension checks. `--view` accepts `month`, `week`,
`day` or `agenda`; `--locale` accepts `en`, `ru`, `uk` or `de`. Invalid
view/locale, missing `dist/` or missing Playwright Chromium exits with code 2.
See [screenshots.md](screenshots.md) for details.

## Troubleshooting

- **`sign-in needs GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET …`** — set both
  environment variables, then click **Add account** again.
- **`sign-in timed out or was cancelled`** — finish the consent page in the
  browser within 5 minutes, or click Add account to retry.
- **`Google rejected the sign-in (access_denied)`** — the OAuth client is
  most likely still in *Testing* status and the Google account you signed in
  with is not one of its *Test users*. In the Google Cloud Console (APIs &
  Services → OAuth consent screen → Authorized users), add the account as a
  test user while the app is in *Testing*. Corporate/Workspace accounts can
  also be blocked by the organization admin's unverified-apps policy — ask the
  admin to allow the app, or set the consent screen to *Internal* (Workspace)
  / complete Google verification (External). The consent screen in play
  belongs to the Google Cloud project of the `client_id` you entered in the
  wizard (or `GOOGLE_CLIENT_ID`); with no client configured the app uses its
  built-in placeholder client `GCAL_CLIENT_ID` documented in the README. Then
  sign in again.
- **`Google rejected the sign-in request (…)`** — another OAuth rejection
  code; check the client's registered redirect URIs (desktop app,
  `http://localhost`) in the Google Cloud Console, then sign in again.
- **Windows SmartScreen: "Windows has protected your PC / unknown
  publisher"** — the release executable is not code-signed yet. Click
  **More info → Run**; to stop the warning from that path, add the exe to
  *Windows Security → App & browser control → SmartScreen → Manage
  SmartScreen → Allow an app you know*. Windows builds will be
  Authenticode-signed via [SignPath](https://signpath.io) (open-source
  path) — see [CODE_SIGNING.md](CODE_SIGNING.md).
- **`state mismatch … possible CSRF`** — the redirect did not match; sign in
  again.
- **`sign-in ok but the store is busy`** — the account row was not written;
  retry Add account (the store is re-opened per operation).
- **`Account needs re-authorization`** — the refresh token was rejected
  (`invalid_grant`); sign that account in again. Other accounts keep syncing.
- **`Access revoked`** — the grant was revoked (locally or from your Google
  account); sign in again.
- **`Sync error`** — check the status line for the failing account; the backoff
  schedule applies automatically, and a `410` triggers a full resync on its own.
- **`no database` / `no free loopback port`** — the store could not be
  opened or no port was available; restart the app.
- **Reset everything** — close the app and delete the store folder chosen on
  first run (by default `%LOCALAPPDATA%\gcalendar`) plus the pointer file
  `%APPDATA%\gcalendar\location.json` (tokens are removed from the keyring by
  **Remove account**; delete the `com.gcalendar.desktop` entries manually if
  you removed the store out-of-band).

## Building from source & packaging

See the [README](../README.md): `cargo test --workspace --locked`,
`npm run build`, `cargo build --manifest-path src-tauri/Cargo.toml --release --locked --features custom-protocol`
(produces `src-tauri/target/release/gcalendar.exe`; the `--features custom-protocol`
flag is required so production windows load embedded `dist/` instead of `devUrl`), and
`scripts/package.ps1` for the distributable zip
(`release/gcalendar-<version>-win-x64.zip` + `SHA256SUMS.txt`). A headless
screenshot can be regenerated with
`./scripts/screenshot.sh all --build` (or `one --view week --locale en`).
