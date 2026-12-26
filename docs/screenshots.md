# Screenshots

How gcalendar's documentation screenshots are captured, and how to recapture
them locally or in CI.

## How it works

The shipped app has a built-in capture mode — it is a subproduct of the GUI,
not a separate tool:

```
gcalendar --screenshot <out.png> [--view <view>] [--locale <locale>] [--data-dir <dir>]
```

In screenshot mode the app:

- seeds a **pristine in-memory demo snapshot** (two accounts, sample
  calendars, events and tasks) — no network, no auto-sync, never touches the
  keyring or your database;
- renders the real GUI at the fixed viewport size **1180×720** (the size of
  every PNG in `docs/`);
- waits `SCREENSHOT_FRAMES = 120` frames (so fonts, layout and the
  current-time indicator settle), then writes the PNG and closes;
- keeps the window inactive and behind other windows, so a capture never
  steals focus.

`--view` accepts `month`, `week`, `day` or `agenda` (the full `ViewMode`
enum). `--locale` accepts `en`, `ru`, `uk` or `de`; an unknown locale falls
back to `en` in-app, so `scripts/screenshot.sh` refuses unknown locales to
avoid committing a misleading frame. An invalid `--view`, or a missing/empty
`--screenshot` path, exits with code 2.

On a headless machine (no `DISPLAY`), run it under Xvfb with software GL:

```bash
xvfb-run -a target/release/gcalendar --screenshot /tmp/shot.png --view week --locale en
```

## Recapturing with the script

`scripts/screenshot.sh` wraps the mechanism with availability checks, a
per-capture timeout, PNG sanity checks and a summary table.

```bash
# The standard 7-frame documentation set (default outdir: docs/)
./scripts/screenshot.sh all                  # -> docs/screenshot*.png
./scripts/screenshot.sh all /tmp/shots       # -> somewhere else (dir is created)

# A single frame
./scripts/screenshot.sh one --view month --locale de --out /tmp/month-de.png
```

Options (any position):

| Option | Meaning | Default |
| --- | --- | --- |
| `--bin <path>` | gcalendar binary | `$GCALENDAR_BIN`, else `<repo>/target/release/gcalendar` |
| `--timeout <secs>` | per-capture timeout | `120` |

Requirements: `xvfb-run` on Linux (Debian/Ubuntu: `apt install xvfb`; it is
preinstalled on GitHub runners), and a built release binary
(`cargo build --release`). Each capture takes ~1–2 s on a fast machine.

Exit codes: `0` all captures ok, `1` one or more captures failed, `2` usage
or environment error (missing xvfb-run/binary, bad `--view`/`--locale`).

A capture is only counted **ok** if the file exists, is larger than 20 KB and
starts with the PNG magic bytes (`89 50 4E 47 0D 0A 1A 0A`); the target file
is deleted before each capture so a stale PNG can never pass the check.

## The frame set (C5 — "7 frames")

The seven PNGs referenced by `README.md`. The script captures all seven as
one set:

| File | `--view` | `--locale` | Role |
| --- | --- | --- | --- |
| `docs/screenshot.png` | week | en | generic week frame (README capture list) |
| `docs/screenshot-week.png` | week | en | README hero shot (top of page) |
| `docs/screenshot-month.png` | month | en | README gallery — Month |
| `docs/screenshot-day.png` | day | en | README gallery — Day |
| `docs/screenshot-agenda.png` | agenda | en | README gallery — Agenda |
| `docs/screenshot-ru.png` | week | ru | README gallery — Russian locale |
| `docs/screenshot-de.png` | month | de | README gallery — German locale |

`screenshot.png` and `screenshot-week.png` use identical parameters
(week/en) — the same frame under two names (hero + generic), which is why
they come out byte-identical. Both are captured so the docs tree stays
consistent as a set.

## Feature screenshots (0.3.0)

The standard seven frames show the four views; the 0.3.0 feature set (Obsidian
vault connector, Calendar ACL sharing, quick-join, per-event reminders) lives
in feature states the `--screenshot` CLI cannot reach — they are only
reachable through the interactive UI. Those frames come from a headless
**test harness** instead: `feature_shots` in `src/main.rs`. Each test seeds
one feature state on the demo snapshot, rasterizes it through the same
software capture path the binary uses (`snap::capture_with_setup` — no
window, no GL, no X server) and writes the PNG into `$GCAL_SHOTS_DIR`.

```bash
# The six feature frames (default outdir: docs/)
./scripts/screenshot.sh features                # -> docs/screenshot-*.png
./scripts/screenshot.sh features /tmp/shots     # -> somewhere else

# …or directly:
GCAL_SHOTS_DIR=/tmp/shots cargo test --bin gcalendar feature_shots
```

Without `GCAL_SHOTS_DIR` every `feature_shots` test is a fast no-op pass, so
`cargo test` never dirties the tree and CI stays green. The harness needs no
binary and no `xvfb-run` — it runs anywhere `cargo test` runs (Linux, macOS,
Windows).

| File | Scene | What it shows |
| --- | --- | --- |
| `docs/screenshot-obsidian.png` | agenda | Vault events/tasks merged into the agenda with the "vault" source badge + the read-only daily-note panel |
| `docs/screenshot-obsidian-settings.png` | settings drawer | The whole drawer: Google, network proxy (0.23.0), appearance, calendar, desktop, Obsidian (enable toggle, vault path, note folder, rescan), conflicts, storage, backup |
| `docs/screenshot-share.png` | Share modal | The ACL list (subject + role + "(you)" + Revoke) and the invite row, seeded with demo rules |
| `docs/screenshot-detail-join.png` | event detail | The Join CTA (accent pill + copy-link) for a Google Meet event, plus its reminder row |
| `docs/screenshot-reminder.png` | reminder toasts | The "Up next" card with open / join / snooze / dismiss actions |
| `docs/screenshot-logwindow.png` | sync log window (0.24.0) | The docked top-right "Sync log" panel: Recent (timestamped sync lines, 200-line ring) + Issues (durable pull-failure rows) |

Frame notes: the four standard-size frames are 1180×720 like the set above;
`screenshot-obsidian-settings.png` is a deliberately tall 1180×2500 frame so
all nine settings sections (the 0.23.0 network-proxy section included,
Obsidian the sixth) fit without scrolling the drawer. The Share modal is seeded through
`ui::open_share_modal_for_capture` (demo ACL rules, no network, no token
check), because the live modal state lives in egui's persisted data, which
the capture context starts empty. The capture context also reports the
frame size as the monitor size, so monitor-anchored widgets (the settings
drawer) land inside the shot.

Direct invocation (no script), matching the README's command list:

```powershell
# Windows
.\target\release\gcalendar.exe --screenshot docs\screenshot.png --view week --locale en
.\target\release\gcalendar.exe --screenshot docs\screenshot-month.png --view month --locale en
.\target\release\gcalendar.exe --screenshot docs\screenshot-day.png --view day --locale en
.\target\release\gcalendar.exe --screenshot docs\screenshot-agenda.png --view agenda --locale en
.\target\release\gcalendar.exe --screenshot docs\screenshot-ru.png --view week --locale ru
.\target\release\gcalendar.exe --screenshot docs\screenshot-de.png --view month --locale de
```

## Theme

The app follows the **system theme**: `dark = egui_ctx.system_theme() ==
Some(Theme::Dark)` (`src/main.rs`, `GCalendarApp::new`). Under Xvfb there is
no system theme signal, `system_theme()` returns `None`, and every capture is
**light theme**. There is currently no `--theme` flag or environment
override, so dark-mode documentation frames are not capturable headlessly
yet — see the follow-up note below.

## CI sketch (GitHub Actions)

`xvfb-run` is preinstalled on `ubuntu-latest` runners. Two usage modes:
upload the frames as an artifact (default), or — on manual dispatch only —
commit them to `docs/screenshots/`. Sketch only; not wired up yet:

```yaml
name: screenshots
on:
  workflow_dispatch:
    inputs:
      commit_frames:
        description: Commit frames to docs/screenshots/
        type: boolean
        default: false

jobs:
  capture:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Build release binary
        run: cargo build --release   # consider caching the target dir later
      - name: Capture the 7-frame set
        run: ./scripts/screenshot.sh all /tmp/shots
      - uses: actions/upload-artifact@v4
        with:
          name: screenshots
          path: /tmp/shots/*.png
      - name: Commit frames (manual dispatch only)
        if: ${{ inputs.commit_frames }}
        run: |
          mkdir -p docs/screenshots
          cp /tmp/shots/*.png docs/screenshots/
          git config user.name  github-actions[bot]
          git config user.email 41898282+github-actions[bot]@users.noreply.github.com
          git add docs/screenshots
          git commit -m "docs: recapture screenshots (C5)"
          git push
```

## Recommended follow-ups (app side)

- `--theme light|dark|system` flag (or `GCALENDAR_THEME` env var) so dark
  frames can be captured headlessly; today the theme is whatever the system
  reports, which is always light under Xvfb.
- A `--screenshot` size/`--width`/`--height` override if frames other than
  1180×720 are ever needed.
