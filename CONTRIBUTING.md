# Contributing to gcalendar

Thanks for helping improve gcalendar. This document covers the local setup, the
checks CI runs, and the conventions the codebase follows.

## Development environment

- **Rust stable**, installed with [rustup](https://rustup.rs/). CI uses the
  `stable` toolchain (`dtolnay/rust-toolchain@stable`). Edition 2024.
- **Node 22 + npm** for the Svelte/TypeScript frontend mirror. CI uses
  `actions/setup-node@v4` with `node-version: 22` and `npm ci`.
- **Windows** is the primary target; the shipped eframe app needs GUI system
  libraries, so CI runs the Rust jobs on `windows-latest`.

Install frontend dependencies with `npm ci` before running the frontend checks.

## Build and run

The root `Cargo.toml` is the `gcalendar` package (the shipped eframe/egui
binary). From the repository root:

```
cargo run                      # build and run the gcalendar binary
cargo build --release          # -> target/release/gcalendar.exe
```

The Tauri shell in `src-tauri/` is a **standalone workspace** (excluded from
the root workspace) and is built from its own directory:

```
cd src-tauri
cargo run
cargo build --release
```

## Test matrix

Run these before opening a pull request. They mirror `.github/workflows/ci.yml`.

| Area | Command |
| --- | --- |
| Rust workspace (unit + HTTP-level E2E) | `cargo test --workspace` (CI adds `--locked`) |
| Tauri shell | `cd src-tauri; cargo test` (CI adds `--locked`) |
| Frontend unit tests | `npx vitest run` |
| Frontend type-check | `npm run check` |
| Frontend build | `npm run build` |

Current totals behind that matrix (v0.1.0): the root workspace
(`cargo test --workspace`) runs **core 156, db 49, google 97, i18n 24,
native 42 (plus 1 ignored), sync 28, eframe binary 5** — **401 passed** in
total; the Tauri shell (`cargo test` in `src-tauri`) runs **40**; the
frontend (`npx vitest run`) runs **79**.

Live smoke tests need a real Google OAuth client and are **gated by
`GCAL_LIVE`**; they skip themselves when it is unset:

```
$env:GCAL_LIVE="1"; cargo test -p gcalendar-google --test live_smoke
```

Do not commit real OAuth credentials. The app runs on the bundled demo dataset
without them. See the [user guide](docs/USER-GUIDE.md) for sign-in setup.

## Crate layout

| Path | Role |
| --- | --- |
| `crates/core` | Pure domain models, RRULE expansion, last-writer-wins policy |
| `crates/db` | Bundled SQLite store: accounts, calendars, events, tasks, outbox, conflicts, settings |
| `crates/google` | Google Calendar v3 / Tasks v1 wire DTOs, OAuth (PKCE S256, loopback), async `reqwest` client |
| `crates/sync` | `SyncEngine`: outbox flush, `syncToken` pull, with `410` full resync, cursors, LWW conflicts |
| `crates/native` | Pure, testable native-surface models: keyring naming (`com.gcalendar.desktop`, key `account:<id>/oauth_tokens`), launch-at-startup, taskbar/tray/reminder schedules, default shortcuts |
| `crates/i18n` | Catalog (`en`/`ru`/`uk` + `de` overlay), week/clock conventions |
| `src/` (root, Rust) | The eframe app shell — DB-backed state, sync cycle, OAuth loopback flow, GM3 "Operate" UI |
| `src-tauri/` | Alternative Tauri v2 shell (standalone workspace, excluded from the root workspace) |
| `src/` (TypeScript) | SvelteKit frontend mirror with the same i18n catalog, covered by Vitest |

## Code conventions

- **No user-facing literals outside the i18n catalog.** Add new strings to
  `crates/i18n` (and the TypeScript mirror) and reference them by key.
- **Tokens belong only in the OS keyring** under the service
  `com.gcalendar.desktop`. Never write OAuth tokens to SQLite, logs,
  screenshots, or error messages.
- **Offline-first outbox semantics.** Local edits are queued durably per
  account and flushed on the next sync; keep conflicts last-writer-wins and
  per-account isolation intact. Do not make a failure in one account stop the
  others.
- **`mechanics.json` is a tracked behaviour sheet.** It records the tuned
  constants (poll/throttle intervals, backoff ladder, limits, keyring service,
  and so on) together with their provenance. Do not change its values
  casually — if a value must change, update the code, the tests, the sheet,
  and the changelog together, and explain the reason in the PR.

## Pull requests

- All matrix checks above pass locally and in CI.
- No new compiler or type-check warnings.
- Describe what changed and why; link any related issues.
- Keep the subject line short and imperative (e.g. `Fix 410 resync cursor
  reset`), with a short body for detail when needed.

### PR checklist

- [ ] `cargo test --workspace` passes
- [ ] `cargo test` in `src-tauri` passes
- [ ] `npx vitest run` passes
- [ ] `npm run check` passes
- [ ] `npm run build` passes
- [ ] No new warnings
- [ ] New user-facing strings added to the i18n catalog (and TS mirror)
- [ ] `mechanics.json` untouched unless the change is intentional

## License

gcalendar is MIT licensed (see [LICENSE](LICENSE)). By contributing, you
agree that your contributions are licensed under the MIT License.
