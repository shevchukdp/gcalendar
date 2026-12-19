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
| **eframe x11/wayland feature gating for Windows target** | 🔴 Critical | Must disable for `x86_64-pc-windows-msvc`; target-specific Cargo.toml sections needed |
| **cargo-xwin Windows SDK download size/caching** | 🟡 High | First run downloads ~2GB; can we cache in CI? |
| **Tauri Windows cross-compile from Linux ARM64** | 🟡 High | webview2-loader, WinRT — cargo-xwin handles but untested on DGX |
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

- [ ] **eframe feature gating** — Target-specific deps in root Cargo.toml for Windows cross-compile
- [ ] **cargo-xwin validation on DGX** — Full Windows build + smoke test
- [ ] **Tauri Windows cross-compile** — Verify tray/popover/shortcut work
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

---

## 7. Current Sprint Research Focus (DGX Spark Week 1)

| Day | Focus | Deliverable |
|-----|-------|-------------|
| 1 | Environment bootstrap + native build | `cargo build --release` passes |
| 2 | cargo-xwin Windows cross-compile | `gcalendar.exe` runs on Windows |
| 3 | Tauri cross-compile + tray test | `gcalendar-shell.exe` shows tray |
| 4 | eframe feature gating fix | Clean Cargo.toml for Windows target |
| 5 | CI pipeline draft | GitHub Actions YAML for cross-compile |
| 6-7 | Performance baselines | Benchmark numbers in this doc |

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