# RESEARCH_PLAN.md — gcalendar Research & Technical Debt Tracker

> **Living document** — Update on both Windows and DGX Spark. Commit changes to share findings.

---

## 1. Current Architectural Decisions (Validated)

| Decision | Status | Validation |
|----------|--------|------------|
| eframe/egui 0.38 for primary GUI | ✅ | 600+ tests pass, 0.1.2 released |
| Tauri 2 for tray/popover/desktop integration | ✅ | WinRT toasts, deep links, global shortcut work |
| SQLite via rusqlite (bundled) | ✅ | Cross-compiles via cargo-xwin, FTS5 works |
| LWW + operational transform for sync | ✅ | Conflict resolution tested, multi-account isolated |
| Compile-time i18n (4 locales) | ✅ | de stays 100% complete, TS mirror auto-generated |
| RRULE parser + expander (custom) | ✅ | Google-compatible, no heavy deps |
| chrono-tz + IANA for time zones | ✅ | DST handled correctly in tests |

---

## 2. Open Technical Questions (Research Needed)

### 2.1 Cross-Platform Build & Distribution

| Question | Priority | Notes |
|----------|----------|-------|
| **eframe x11/wayland feature gating for Windows target** | ✅ Resolved | Done 2026-12-19 (PR #43): target-specific `[target.'cfg(...)'.dependencies]` sections; x11/wayland off the Windows graph (verified: 0 vs 34 x11/wayland crates via `cargo tree`) |
| **cargo-xwin Windows SDK download size/caching** | ✅ Answered | Cache lands in `~/.cache/cargo-xwin` (~1.2GB: SDK + CRT + bundled lld-link/clang-cl); reused across builds automatically. CI caching = cache that dir keyed on xwin version |
| **Tauri Windows cross-compile from Linux ARM64** | ✅ Resolved (build) | 2026-12-19: `gcalendar-shell.exe` builds via cargo-xwin (needed `llvm-rc` from llvm-18 deb — see knowledge log). Tray/popover runtime verification pending (needs real Windows) |
| **macOS cross-compile (osxcross) viability** | 🟢 Low | Not blocking; native macOS build preferred |
| **Code signing / notarization pipeline** | 🟡 High | Windows: signtool; macOS: codesign + notarize; Linux: AppImage/Flatpak |

### 2.2 Performance & Scalability

| Question | Priority | Target |
|----------|----------|--------|
| **Event rendering at scale (1000+ events/day)** | 🟡 High | 60fps scrolling, <16ms frame |
| **SQLite query optimization (FTS5 + joins)** | 🟡 High | <50ms for agenda queries |
| **Sync engine memory usage (large calendars)** | 🟢 Medium | <100MB RSS |
| **egui layout thrashing (cascade reflow)** | 🟡 High | Cache cascade columns |

### 2.3 Platform-Specific Deep Dives

| Area | Research Needed |
|------|-----------------|
| **WinRT toast actions** | Deep link activation reliability, toast history persistence |
| **Deskband/Taskbar widget (C1)** | COM lifetime, click→popover wiring, DPI scaling |
| **Global shortcut (tauri-plugin-global-shortcut)** | Conflict with other apps, Win32 `RegisterHotKey` edge cases |
| **Single instance (named mutex)** | Race conditions on fast restarts |
| **Linux tray (StatusNotifierItem)** | KDE/GNOME/Wayland compatibility |
| **macOS menu bar integration** | NSStatusItem, sandbox entitlements |

---

## 3. Established Benchmarks (To Maintain)

### Build Performance (DGX Spark Baseline)

```bash
# Native Linux (ARM64)
cargo build --release --workspace --locked
# Target: <3 min clean, <30s incremental

# Windows cross-compile (x86_64 via cargo-xwin)
cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar --locked
# Target: <5 min clean (includes Windows SDK download on first run)
```

### Runtime Performance

| Metric | Baseline (Windows 11 x64) | Target |
|--------|---------------------------|--------|
| Cold start (eframe) | ~1.2s | <1.0s |
| Cold start (Tauri shell) | ~2.5s | <2.0s |
| Grid render (30 days, 500 events) | ~12ms | <8ms |
| Agenda query (21 days, 1000 events) | ~35ms | <20ms |
| Sync cycle (10 calendars, 500 changes) | ~2.1s | <1.5s |
| Memory (idle, 10 calendars) | ~85MB | <60MB |

### Test Suite

```bash
cargo test --workspace --locked
# Target: <90s full suite, 0 flaky
```

---

## 4. Research Backlog (Prioritized)

### P0 — Blocking 0.2.0 Release

- [x] **eframe feature gating** — Done 2026-12-19, merged via PR #43 (+ `windows_subsystem` fix: exe was console-subsystem)
- [x] **cargo-xwin validation on DGX** — Full Windows build green 2026-12-19: `gcalendar.exe` PE32+ GUI x64, 17.4MB. Runtime smoke test on real Windows still pending (no Windows/Wine on DGX)
- [x] **Tauri Windows cross-compile** — BUILD green 2026-12-19: `gcalendar-shell.exe` PE32+ GUI x64, 18.7MB (needed `llvm-rc` — see knowledge log). Tray/popover runtime verification on real Windows still pending
- [ ] **CI pipeline for cross-compile** — GitHub Actions with cargo-xwin runner

### P1 — Performance & Quality

- [ ] **Grid layout caching** — Memoize cascade columns per viewport width
- [ ] **Virtual scrolling** — Only render visible time-grid rows
- [ ] **SQLite prepared statement cache** — Reuse statements across sync cycles
- [ ] **Binary size audit** — Strip, LTO, panic=abort for release

### P2 — Platform Polish

- [ ] **Wayland support** — eframe 0.38 Wayland backend validation
- [ ] **Linux tray protocol** — StatusNotifierItem + fallback
- [ ] **macOS notarization** — Automated in CI
- [ ] **Windows ARM64** — Native build for Surface/ARM devices

### P3 — Architecture Evolution

- [ ] **WebAssembly prototype** — egui WASM for web calendar view
- [ ] **Plugin system** — Dynamic calendar providers (CalDAV, Exchange, etc.)
- [ ] **Offline-first conflict UI** — Visual conflict resolver
- [ ] **Natural language scheduling** — Expand NLP beyond quick-add

---

## 5. Cross-Platform Test Matrix

| Feature | Windows x64 | Linux x64 | Linux ARM64 | macOS x64 | macOS ARM64 |
|---------|-------------|-----------|-------------|-----------|-------------|
| eframe GUI | ✅ | ✅ | ✅ | ✅ | ✅ |
| Tauri tray | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| WinRT toasts | ✅ | ❌ | ❌ | ❌ | ❌ |
| Global shortcut | ✅ | ✅ | ✅ | ✅ | ✅ |
| Deep links (gcal://) | ✅ | ⚠️ | ⚠️ | ✅ | ✅ |
| Single instance | ✅ | ✅ | ✅ | ✅ | ✅ |
| Autostart | ✅ | ✅ | ✅ | ✅ | ✅ |
| Deskband (C1) | ✅ | ❌ | ❌ | ❌ | ❌ |
| SQLite (bundled) | ✅ | ✅ | ✅ | ✅ | ✅ |
| FTS5 search | ✅ | ✅ | ✅ | ✅ | ✅ |

**Legend**: ✅ Works, ⚠️ Partial/Untested, ❌ Not Applicable

---

## 6. Knowledge Capture Template

When you discover something important, add to this log:

```markdown
## YYYY-MM-DD — <Topic>

**Finding**: <what you learned>
**Context**: <why it matters>
**Action**: <what to do / avoid>
**Source**: <code file, doc, experiment>
**Machines**: <Windows / DGX / both>
```

### 2026-12-19 — Shared CARGO_TARGET_DIR across worktrees causes phantom errors

**Finding**: Building two worktrees against one `CARGO_TARGET_DIR` reuses rlibs compiled from the *other* worktree's sources (cargo fingerprints path deps by name+version, not absolute path). D34's new `Db::remove_calendar`/`pending_event_ids` were invisible to the bin — `error[E0599]` on correct code.
**Context**: Any parallel worktree workflow (subagents, D-items).
**Action**: NEVER share `CARGO_TARGET_DIR` across worktrees — use one dir per worktree (e.g. `/tmp/opencode/target-<task>`). First build per dir is a full dep rebuild; that's the price of correctness.
**Source**: wt-d34 test failure → isolated rerun green (918 passed)
**Machines**: DGX

### 2026-12-19 — i18n keep-both merges need a TS duplicate-key scan

**Finding**: Branch i18n conflicts resolve cleanly as keep-both unions in `crates/i18n/src/lib.rs`, but the TS mirror `src/lib/i18n.ts` can end up with parallel copies of the same keys (stale draft section + final section) → svelte-check "object literal cannot have multiple properties with the same name". Mid-line unquoted keys (`search`, `events`, `tasks`) are easy to miss with naive line-regex scans.
**Context**: D16 PR #41 frontend CI failure; recurred during D34 re-merge.
**Action**: After any i18n union: (1) Rust catalog key count ≤4 per key (4 locales), (2) `npm run check` (svelte-check) in the worktree — node 22 available on DGX.
**Source**: PR #41 CI logs + wt-d16 local repro
**Machines**: DGX

### 2026-12-19 — DGX toolchain must track CI stable (1.96 → 1.100.1)

**Finding**: DGX had rustc 1.96 (May 2026); CI uses current stable. `str::trim_prefix` (used in `gcalendar-native` tests) is unstable on 1.96 → E0658, while CI passed. `rustup update stable` → 1.100.1 fixed it.
**Context**: Any "works on CI, fails locally" surprise.
**Action**: `rustup update` before trusting local builds; toolchain bumps invalidate cargo caches (full rebuild).
**Source**: crates/native/src/lib.rs:444
**Machines**: DGX

### 2026-12-19 — cargo-xwin bundles its own LLVM tools

**Finding**: System `lld` is NOT required: cargo-xwin ships `lld-link`/`clang-cl`/`llvm-ranlib` in `~/.cache/cargo-xwin`. SDK+CRT (~1.2GB) auto-download once and cache (DONE marker + `sdk/` dir).
**Context**: DGX sudo doesn't elevate (apt install impossible) — worked around by extracting debs with `dpkg -x` into `~/opt/`, but turned out unnecessary.
**Action**: For fresh machines: install cargo-xwin + rustup msvc target only; let xwin self-provision.
**Source**: ~/.cache/cargo-xwin layout
**Machines**: DGX

### 2026-12-19 — eframe exe shipped as console subsystem

**Finding**: `src-tauri/src/main.rs` had `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` but the primary eframe app didn't → every `gcalendar.exe` launch opened a console window (0.1.2 included).
**Context**: Primary deliverable quality.
**Action**: Fixed in PR #43; verify PE subsystem == 2 (GUI) in release checks.
**Source**: src/main.rs:1
**Machines**: both

### 2026-12-19 — strict branch protection serializes PR merges

**Finding**: `strict_required_status_checks_policy: true` on `protect-main` means every merge moves main and invalidates all other open PRs (re-update + CI rerun, ~8 min each). With 4+ queued PRs this costs ~1h of waiting.
**Context**: Merge wave D5/D9/D31/D16/D34 + build fixes.
**Action**: User approved disabling the strict flag (3 required checks stay). Toggle: Settings → Rules → protect-main → "Require branches to be up to date before merging". Re-evaluate in the 2026-12-21 review (automation `aut_28e834b820019ce011jO1OIwGZ`).
**Source**: ruleset 29804894
**Machines**: both

### 2026-12-19 — Tauri Windows cross-compile needs llvm-rc (not bundled by cargo-xwin)

**Finding**: `cargo xwin build` for `gcalendar-shell` failed in `tauri-winres` → `embed-resource` with `NotAttempted("llvm-rc")`: cargo-xwin bundles lld-link/clang-cl/llvm-ranlib/llvm-dlltool but NOT llvm-rc (Windows .rc resource compiler used for the app icon/manifest).
**Context**: Sprint day 3 P0 — Tauri shell cross-compile.
**Action**: Extract `llvm-18` deb without root (`apt-get download llvm-18 && dpkg -x`), symlink `llvm-rc` into a PATH dir (`~/opt/llvm-bin`), run the build with `PATH=~/opt/llvm-bin:$PATH`. Result: green, 18.7MB GUI-subsystem exe. Add this to the future CI cross-compile workflow (sprint day 5).
**Source**: src-tauri build.rs → tauri-winres 0.3.7 → embed-resource 3.0.12
**Machines**: DGX

### 2026-12-19 — local model fleet status (for subagent dispatch)

**Finding**: Live at time of writing — spark01 llama/TensorFold :8083 ✅ (Qwen4-35B-A3B, serves any model name as `serve`; OpenCode provider `spark01-qwen4`); spark02 :8888 ✅ (DeepSeek-V4.1-Flash-1214, accepts any model name; OpenCode provider `spark02`, config model name `qwen3.8-flash-next` is stale but works). DEAD — spark01 ornith :8082 ❌ (OpenCode provider `llamacpp-ornith` points here → ECONNREFUSED for subagents!), spark02-dsv gateway :8000 ❌, :8080/:8081 ❌. NVIDIA free endpoints (glm-5.3-flash, kimi-k3.1-pro, minimax-m3.1-flash) are cost-free but UNRELIABLE for long subagent runs — 3 dispatches died with header timeouts.
**Context**: Subagent dispatch keeps failing on dead/unreliable endpoints; user wants spark01+spark02 utilized.
**Action**: Dispatch subagents to `spark01-qwen4/qwen4-35b-a3b` (local) or `spark02/qwen3.8-flash-next` (DeepSeek) — both healthy. Fix or drop the stale `llamacpp-ornith` (:8082) and `spark02-dsv` (:8000) provider entries in `~/.config/opencode/opencode.json`.
**Source**: curl health checks + subagent ECONNREFUSED/timeout errors
**Machines**: DGX + spark02

### 2026-12-19 — local macOS cross-builds blocked without Apple SDK

**Finding**: `cargo check/build --target aarch64-apple-darwin` fails compiling `libsqlite3-sys` bundled C (`cc` can't take `-arch arm64 -mmacosx-version-min`). Needs osxcross + SDK (Apple ID) — not viable headless on DGX.
**Context**: "win/mac/linux versions" request.
**Action**: macOS binaries come from CI (`release.yml`: ubuntu-latest + macos-latest x64). Local mac validation limited to code review; full builds on macOS runners or real Macs.
**Source**: /tmp/opencode mac check log
**Machines**: DGX

---

## 7. Current Sprint Research Focus (DGX Spark Week 1)

| Day | Focus | Deliverable | Status |
|-----|-------|-------------|--------|
| 1 | Environment bootstrap + native build | `cargo build --release` passes | ✅ 2026-12-19 (rustc 1.100.1; 918 workspace tests green) |
| 2 | cargo-xwin Windows cross-compile | `gcalendar.exe` runs on Windows | ✅ build 2026-12-19 (PE32+ GUI x64); runtime check pending |
| 3 | Tauri cross-compile + tray test | `gcalendar-shell.exe` shows tray | ✅ build 2026-12-19 (llvm-rc fix); tray runtime test pending (needs Windows) |
| 4 | eframe feature gating fix | Clean Cargo.toml for Windows target | ✅ 2026-12-19, merged via PR #43 |
| 5 | CI pipeline draft | GitHub Actions YAML for cross-compile | ⏳ |
| 6-7 | Performance baselines | Benchmark numbers in this doc | ⏳ |

> Note (2026-12-19, DGX): day 1–4 compressed into one session — the merge wave
> (D5/D9/D31/D16/D34 PRs + build fixes) ran in parallel with bootstrap.

---

## 8. Links & References

- **AGENTS.md** — Architecture & build rules
- **TASKS.md** — D1-D34 + N-items status
- **HANDOFF_SPARK.md** — DGX bootstrap
- **Cargo.toml (root)** — Workspace config (needs target-specific eframe)
- **src-tauri/Cargo.toml** — Tauri deps (WinRT gated)
- **GitHub PRs** — #37–#42 for in-progress design-copy items

---

*Update this file on each machine. Commit to share.*