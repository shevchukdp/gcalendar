# AGENTS.md — gcalendar Project Handoff

## Project Overview

**gcalendar** is a cross-platform Google Calendar client with a native Rust GUI (eframe/egui) and an optional Tauri/WebView shell. It supports Windows, macOS, and Linux.

### Architecture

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
- **Worktrees**: Each agent gets `wt-<task>` at `C:\temp\opencode\wt-<task>`.
- **No `gh` CLI**: Use raw HTTPS with PAT: `git -c credential.helper= push https://$PAT@github.com/...`
- **Subagents**: File-scoped exclusive ownership, ≤2 concurrent per model.

---

## Current State (as of handoff)

- **Main branch**: `19079c6` (or latest merged)
- **Version**: 0.1.2 released; 0.2.0 in development
- **Test baseline**: All workspace tests pass (600+ tests)
- **Open PRs**: D5, D9, D13, D15, D16, D24, D25, D26, D31, D32, D33, D34 (various stages)

---

*Generated for DGX Spark handoff — see `HANDOFF_SPARK.md` for bootstrap instructions.*