# Screenshots

How gcalendar's documentation screenshots are captured, and how to recapture
them locally.

## How it works

The shipped GUI is the GM3 Svelte frontend (`src/`, built to `dist/` by Vite).
`scripts/screenshot_harness.py` serves `dist/` on a localhost HTTP port and
loads each entry page (`index.html`, `popover.html`, `quickadd.html`) in a
headless Chromium browser through Python Playwright. A page init script
installs a deterministic `window.__TAURI_INTERNALS__` mock backed by an
in-memory demo snapshot (sample calendars, events, tasks, templates, sync
logs/issues, Obsidian snapshot) — so the real GM3 components render without
Tauri, network, keyring, or database access. `Date.now()` is pinned to the
snapshot time so repeated captures are byte-stable.

The browser viewport matches the documented frame sizes: **1180×720** for the
standard frames, **1180×2500** for the tall Settings drawer frame, and
**380×540** for the tray popover frame. `animationMode` is pinned to `off` and
`theme` to `light` so captures are settled and deterministic; all UI copy comes
from the nested locale dictionaries (en/ru/uk/de/id).

## Recapturing with the script

`scripts/screenshot.sh` wraps the harness with availability checks, PNG
sanity checks and a summary table.

```bash
# Rebuild dist/ and capture the standard 7-frame documentation set (docs/)
./scripts/screenshot.sh all --build

# Capture feature-state frames (docs/: logwindow, obsidian, obsidian-settings,
# calendar menu, event detail join, tray popover reminder)
./scripts/screenshot.sh features --build

# Capture everything to another directory
./scripts/screenshot.sh all /tmp/shots --build
./scripts/screenshot.sh features /tmp/shots

# A single frame
./scripts/screenshot.sh one --view month --locale de --out /tmp/month-de.png
```

Options (any position):

| Option | Meaning | Default |
| --- | --- | --- |
| `--build` | Run `npm run build` first to refresh `dist/` | off |
| `--view <month\|week\|day\|agenda>` | view for `one` | — |
| `--locale <en\|ru\|uk\|de>` | locale for `one` | `en` |
| `--out <path.png>` | output path for `one` | `docs/screenshot-<view>.png` |
| `--python <path>` | Python interpreter with `playwright` installed | `$SCREENSHOT_PYTHON`, else `python3` |
| `--timeout <secs>` | accepted for compatibility | `120` |

Requirements: Node/npm (`npm run build`), Python 3 with the `playwright`
package (`python3 -m pip install playwright`), and a Chromium executable. The
harness auto-discovers Playwright's cached Chromium/headless-shell under
`~/.cache/ms-playwright`; set `SCREENSHOT_CHROME=/path/to/chrome` to override.

Exit codes: `0` all captures ok, `1` one or more captures failed, `2` usage or
environment error (missing dist, missing playwright, bad `--view`/`--locale`).

A capture is only counted **ok** if the file exists, is larger than 20 KB,
starts with the PNG magic bytes (`89 50 4E 47 0D 0A 1A 0A`) and its IHDR
dimensions match the expected frame size; the target file is deleted before
each capture so a stale PNG can never pass the check.

## Standard frame set (7 frames)

| File | `--view` | `--locale` | Role |
| --- | --- | --- | --- |
| `docs/screenshot.png` | week | en | generic week frame (README capture list) |
| `docs/screenshot-week.png` | week | en | README hero shot (identical frame to `screenshot.png`) |
| `docs/screenshot-month.png` | month | en | README gallery — Month |
| `docs/screenshot-day.png` | day | en | README gallery — Day |
| `docs/screenshot-agenda.png` | agenda | en | README gallery — Agenda |
| `docs/screenshot-ru.png` | week | ru | README gallery — Russian locale |
| `docs/screenshot-de.png` | month | de | README gallery — German locale |

`screenshot.png` and `screenshot-week.png` use identical parameters
(week/en) and pinned time, so they come out byte-identical.

## Feature-state frames (6 frames)

Feature states are seeded through the mock IPC snapshot and, where needed,
driven through the real GM3 UI (clicking the Settings gear or dispatching the
sidebar calendar context-menu event):

| File | Scene | What it shows |
| --- | --- | --- |
| `docs/screenshot-logwindow.png` | sync log window | Floating top-right "Sync log" panel: diagnostics chips, Recent timestamped sync lines, and durable pull-failure Issues cards |
| `docs/screenshot-obsidian.png` | agenda | Vault events/tasks merged into the Agenda with the "vault" badge + read-only daily-note panel |
| `docs/screenshot-obsidian-settings.png` | settings drawer (1180×2500) | Full Settings drawer: Google Account + sync diagnostics, Network proxy, Appearance/Language, Calendar, Windows Desktop & Notifications, Obsidian (enabled, vault path, note folder, Rescan), Sync Conflicts, Sync Issues, Backup & Restore |
| `docs/screenshot-share.png` | calendar context menu | Right-click calendar menu opened from the sidebar: rename/edit info, default reminders, ICS import/export, 24-colour Google Calendar swatch grid, delete/unsubscribe |
| `docs/screenshot-detail-join.png` | event detail drawer | Focused notification/Meet event detail with accent Join Meet CTA + copy-link, schedule, recurrence, location, reminders, guests and RSVP |
| `docs/screenshot-reminder.png` | tray popover (380×540) | Keep-alive popover window with focused "From Notification" hero, Join/Snooze actions and the upcoming agenda list |

Frame notes: `screenshot-obsidian-settings.png` uses a deliberately tall
viewport so all nine Settings sections fit without scrolling the drawer.
The tray popover frame uses the popover entry page (`popover.html`) at its
real window size, seeded with a focused notification event so the Spotlight
hero, primary action and snooze pills render.

## Theme

All harness frames capture the light GM3 palette (`theme: light` and browser
`color_scheme: light`). Dark-mode frames are not part of the documentation
set; GM3 dark tokens remain covered by the frontend styles and tests.
