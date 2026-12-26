# AGENTS.md — gcalendar Project Handoff

## Project Overview

**gcalendar** is a cross-platform Google Calendar client with a native Rust GUI (eframe/egui) and an optional Tauri/WebView shell. It supports Windows, macOS, and Linux.

### Architecture

> **Current dev host note:** the tree below is structurally accurate, but the
> current dev host is DGX Spark (Linux): repo at `~/gcalendar`, agent
> worktrees at `~/opencode/wt-<task>`. The `C:\_AI\CraftAny\gCal\app` prefix is
> the historical Windows layout.

```
C:\_AI\CraftAny\gCal\app\
├── src/                    # Main eframe binary (shipped app)
│   ├── main.rs             # App entry, state, event loop
│   ├── ui.rs               # All egui rendering (4000+ lines)
│   ├── data.rs             # Demo data for tests
│   └── lib/                # Svelte frontend (Tauri shell)
│       ├── App.svelte
│       ├── Popover.svelte
│       └── i18n.ts
├── src-tauri/              # Tauri shell (optional, for tray/popover)
│   ├── src/
│   │   ├── main.rs         # Tauri entry, commands, tray, deep links
│   │   ├── commands.rs     # Tauri IPC commands
│   │   ├── deep_link.rs    # gcal:// protocol handler
│   │   └── toast_winrt.rs  # Windows WinRT toasts
│   └── Cargo.toml
├── crates/
│   ├── core/               # Pure Rust: models, grid layout, recurrence, palette, NLP
│   ├── db/                 # SQLite (rusqlite + bundled sqlite3)
│   ├── google/             # Google Calendar API DTOs, HTTP client
│   ├── sync/               # Sync engine (LWW, conflict resolution, outbox)
│   ├── native/             # Platform abstractions (pill, toast, scheduler)
│   └── i18n/               # i18n catalogs (en/ru/uk/de) + proc-macro tr!()
└── build/                  # Build scripts (if any)
```

### Key Technical Decisions

| Area | Decision | Rationale |
|------|----------|-----------|
| GUI | eframe/egui 0.38 | Immediate-mode, single binary, no WebView overhead |
| Database | SQLite via rusqlite (bundled) | Zero-config, portable, full-text search (FTS5) |
| Sync | LWW + operational transform | Offline-first, conflict resolution per-entity |
| i18n | Compile-time catalogs + `tr!` macro | Zero runtime cost, type-safe keys |
| Time zones | chrono-tz + IANA database | Correct DST handling |
| Recurrence | Custom RRULE parser + expander | Google-compatible, no heavy deps |
| Notifications | WinRT (Windows), stub elsewhere | Native toast actions, deep links |

### Build Rules for DGX Spark (Linux ARM64 → Windows x64)

```bash
# Install cross-compilation toolchain
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin

# Build eframe app (primary deliverable)
cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar

# Build Tauri shell (optional, for tray/popover)
# Requires: clang, lld, llvm, webview2-loader (via xwin)
cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar-shell --manifest-path src-tauri/Cargo.toml
```

**Native Linux/macOS builds** (for dev/testing on DGX):
```bash
cargo build --release          # Linux native (current host)
cargo build --release --target x86_64-apple-darwin   # macOS (needs osxcross)
cargo build --release --target aarch64-apple-darwin  # macOS ARM64
```

### C Dependencies & Cross-Compilation Gotchas

| Crate | C Dependency | Cross-Compile Notes |
|-------|--------------|---------------------|
| `rusqlite` (bundled) | SQLite3 | ✅ Compiles from source with `cargo-xwin` (needs `clang`/`lld`) |
| `eframe` | x11, wayland | ❌ **Disable** `x11`/`wayland` features for Windows target |
| `tauri` | webview2, WinRT | ✅ `cargo-xwin` handles via Windows SDK |
| `keyring` | Windows Credential Manager | ✅ Works via `cargo-xwin` |
| `png` | libpng | ✅ Pure Rust alternative exists (`png` crate is pure Rust) |

**Critical**: In root `Cargo.toml`, the `eframe` dependency has `x11` and `wayland` features enabled. For Windows cross-compilation, these **must be disabled** via target-specific features or a separate profile.

### WinAPI / Windows-Specific Notes

- **WinRT toasts** (`src-tauri/src/toast_winrt.rs`): Uses `windows` crate 0.62 with `Data_Xml_Dom`, `UI_Notifications`, `Win32_System_Registry` features. Only compiles on `cfg(windows)`.
- **Deskband/Taskbar widget** (`src-tauri/src/taskbar_widget.rs`): Uses `deskband11lib` (COM). Only compiles on Windows.
- **Deep link protocol** (`gcal://`): Registered via Tauri `fileAssociations` + Windows HKCR registry.
- **Global shortcut**: `tauri-plugin-global-shortcut` (Win32 `RegisterHotKey`).
- **Single instance**: `tauri-plugin-single-instance` (named mutex).
- **Autostart**: `tauri-plugin-autostart` (HKCU Run key).

### Code Style & Conventions

1. **i18n**: Every user-visible string → `gcalendar_i18n::tr(locale, key)`. Keys in `crates/i18n/src/lib.rs` (4 locales: en/ru/uk/de). TS mirror in `src/lib/i18n.ts`.
2. **No `mechanics.json` changes** — it's frozen.
3. **`craft.json`**: Only `note`, `last_reply`, `updated_ms`, `version` may change.
3. **Tests**: Unit tests live next to code (`mod tests { ... }`). Run with `cargo test --workspace --locked`.
4. **Dead code warnings**: Expected for feature-gated UI sections (settings drawer, etc.) — they resolve when wired.
5. **Commit style**: Per-section commits, never finish dirty. Conventional commits: `feat:`, `fix:`, `chore:`.

### Git Rules

- **Main branch protected**: PR required, merge = `PUT /pulls/<n>/merge {"merge_method":"merge"}`.
- **Worktrees**: On DGX Spark each agent gets `wt-<task>` at `~/opencode/wt-<task>` (historical Windows path: `C:\temp\opencode\wt-<task>`). Per-worktree `CARGO_TARGET_DIR=/tmp/opencode/target-<task>`.
- **Subagent conventions**: text-only prompts (never read image files), local-commit-only until orchestrator review, max 2 concurrent per model. Model fleet: spark01 (Qwen4-35B local), spark02 (DeepSeek-V4.1-Flash), opencode free models, NVIDIA Nemotron fleet (Lightning/Bolt/nano-omni; Ultra currently degraded, Bolt flaky).
- **No `gh` CLI**: Use raw HTTPS with PAT: `git -c credential.helper= push https://$PAT@github.com/...`
- **Subagents**: File-scoped exclusive ownership, ≤2 concurrent per model.

---

## Current State (as of 2026-12-26)

- **Main branch**: `293631a` (post-0.24.0)
- **Version**: **0.24.0 RELEASED 2026-12-26** (tag `v0.24.0`; GitHub Release has win/linux/macos x64 assets + `SHA256SUMS`; release workflow on tag push builds all 3 platforms)
- **Recent releases**: 0.23.0 (Settings network-proxy section for 404/middlebox cases), 0.24.0 (sync log window on/off + corporate/Workspace OAuth `access_denied` guidance, PRs #111–#113)
- **In flight**: 0.25.0 reference design system token absorption (density 60/44, on-accent, card radius/ring, modal radius/shadow, 24-color calendar palette, sync spin, scrollbar tokens); dependabot TS 7.1.2 fix (svelte-check `contentMappers`) pending CI
- **Rebuild sprint**: complete and merged — D25 (#49), D13 (#50), docs (#51), D27 (#52), D11 tasks rail (#53), D33 calendar form modal (#54), D26 reveal-on-hover (#55), release (#56), roadmap-0.3 docs (#58), keyring (#59), quick-join (#60), D35 per-event reminders (#61)
- **Test baseline**: workspace cargo tests 1181 passed / 0 failed / 1 ignored; vitest 105/105; svelte-check 0 errors / 27 inherited warnings
- **Open PRs**: none blocked; main branch protection strict, serial merges via `PUT /pulls/<n>/merge`; CI = 3 required checks (Rust workspace, Frontend mirror, Tauri shell)

---

*Generated for DGX Spark handoff — see `HANDOFF_SPARK.md` for bootstrap instructions.*