# TASKS.md — gcalendar Development Tracker

## Legend
- `[x]` Done — merged to main, gates green
- `[~]` In progress — worktree exists, commits made, not yet merged
- `[ ]` Backlog — not started or blocked

---

## ✅ Done (Merged to Main)

| Task | PR | Description |
|------|----|-------------|
| D1 | — | Semantic status tokens + surface extras |
| D2 | — | Event-card rendering model (soft/solid + badges) |
| D3 | — | WCAG-AA palette token generator (11 event + 24 calendar colors) |
| D4 | #21 | TopBar chrome (68px, brand chip, editable title, search pill, state cluster) |
| D6 | #19 | Full 24h grid + now-line + smart initial scroll |
| D7 | — | Popover rebuild (hero spotlight + scopes + 2-step footer) |
| D8 | #33 | Settings drawer (460px, 6 sections, live-apply, no Save) |
| D10 | — | Detail drawer upgrade (392px, join CTA, copy-link, RSVP chips) |
| D12 | #22 | Density system (comfortable ↔ compact) |
| D14 | — | Tray menu + live tooltip + popover window timing |
| D17 | — | Month view polish + overflow popover |
| D18 | #32 | Stacked-cascade overlap layout (Google-style) |
| D19 | #35 | All-day span lanes + ≥24h timed events in strip |
| D20 | — | Calendar context menu + swatch grid |
| D21 | #24 | Keyboard model completion (Esc cascade, C/D/W/M/A/T/R/←/→) |
| D23 | #25 | Status banners (demo / auth-expired / error) |
| D24 | #36 | Undo toast (inverse chip) after move/resize/delete |
| D28 | — | OAuth wizard 3-step layout |
| D31 | #39 | RRULE builder parity (yearly, monthly-Nth, Ends modes) |
| D5 | #38 | Left sidebar rebuild (FAB + mini-month + Up Next + calendar rows + context menu) |
| D9 | #37 | Quick-create anchored popover (448px, 6 sections, live-apply) |
| D15 | #45 | Notification-focus flow (toast → popover hero) |
| D16 | #41 | Quick-Add standalone window (540×360, two-step, NL receive) |
| D32 | #46 | Responsive behavior (<720px sidebar collapse + TopBar breakpoints) |
| D34 | #40 | Calendar delete dialog (pending-events + primary guards) |
| C4 | — | Calendar reminders modal (shipped 0.1.2; closes D30) |
| Build | #43 | DGX cross-compile: eframe target-specific features (x11/wayland off Windows graph) + Windows GUI subsystem for eframe exe |
| Docs | #44 | RESEARCH_PLAN.md living doc + DGX knowledge log |

---

## 🔄 In Progress / Rebuild Queue (DGX Spark, 2026-12-19)

Worktrees from the Windows machine are gone; DGX work happens in `~/opencode/wt-*`.
Subagent roster: spark01 local Qwen4-35B (:8083), spark02 DeepSeek-V4.1-Flash (:8888),
NVIDIA free endpoints (unstable for long runs — see RESEARCH_PLAN.md knowledge log).

| Task | Branch / PR | Status | Notes |
|------|-------------|--------|-------|
| D11 | — | `[ ]` rebuild | Tasks right sidebar (264px) — no pushed branch (lost with Windows machine); research plan in progress |
| D13 | — | `[ ]` rebuild | Agenda scopes + count + today-jump + empty state — research plan in progress |
| D25 | — | `[ ]` rebuild | Micro-motion CSS set — research plan in progress |
| D26 | — | `[?]` verify | Reveal-on-hover + tooltip policy — marked done on Windows, never pushed; check if covered by merged work |
| D27 | — | `[ ]` rebuild | Empty states (agenda/popover/tasks) — research plan in progress |
| D30 | — | `[x]` done | Delivered via C4 reminder editor (0.1.2); per-event reminder rows deferred as future task D35 |
| D33 | #47 CLOSED | `[ ]` rebuild | Calendar form modal — 18 dirty files never committed on Windows; branch tip had NO implementation (PR closed as empty catch-up). Needs fresh implementation |
| D5/D9/D15/D16/D32/D34 | merged | `[x]` | See Done table above |

---

## 📦 Backlog (Next Up)

| Task | Priority | Notes |
|------|----------|-------|
| D11 | High | Tasks right sidebar — depends on D5 sidebar |
| D13 | High | Agenda view — build on N27 (already in main) |
| D25 | Medium | CSS-only, no Rust changes |
| D27 | Medium | Coordinate with N27 agenda/tasks empties |
| D32 | Medium | Responsive — CSS + egui width detection |
| C5 | High | Screenshots (7 frames) + release build |
| C6 | High | 0.1.2 cut (already done), now 0.2.0 prep |
| N24 | Medium | Sidebar Up-Next + mini-month (partially in D5) |
| N27 | ✅ | Agenda scopes + empty states — **merged (#34)** |
| Theme A1 | High | Toast dispatcher (B1) + scheduler host (S2) — done |
| Theme B | High | Provider labels (B4), Join button (B5) — done |
| Theme C1 | High | Win11 deskband — done, TODO: click→popover |
| Theme D | Low | Swipe navigation (N9) |
| D35 | ✅ | `[x]` done — Bell row editable per-event reminder rows (useDefault OFF), saves via outbox with `sendUpdates=none`, 5-row cap; parallel row editor reusing ReminderEditorModal pattern |
| Obsidian Phase 1 | High | Read-only vault connector: settings + FS walk + comrak parser + timeline merge with "vault" badge |
| Quick‑join links | `[x]` Done | Detect Zoom/Meet/Teams URLs in event description/location; surface Join button in event detail |
| Calendar ACL / sharing | ✅ | `[x]` done — Share calendar… modal from the calendar context menu: live ACL list + invite (email + role dropdown: see free/busy, see all, edit, make owner) + per-entry Revoke; Google calendarAcl list/insert/delete via the new `crates/google` acl module (live calls, not outbox); local calendars not shareable; 401 → account Reauth, 403/404 inline, network status line |
| OAuth keyring migration | Low | Move OAuth tokens from file to OS keyring (`keyring` crate); migrate on first launch after upgrade |

---

## 🎯 0.2.0 Release Checklist

- [ ] All P1 design-copy items (D1–D34) merged
- [ ] All N-items (N20–N38) merged
- [ ] Version bump ×5: root `Cargo.toml`, `src-tauri/Cargo.toml`, `tauri.conf.json`, `package.json`, workspace
- [ ] `Cargo.lock` updated
- [ ] `CHANGELOG.md`: `[Unreleased]` → `[0.2.0]` with all entries
- [ ] `craft.json`: `version: 13`, `note`, `last_reply`, `updated_ms`
- [ ] `git tag -a v0.2.0 -m "0.2.0"`
- [ ] `git push origin v0.2.0` (triggers release workflow)
- [ ] RU release notes published

---

## 📝 Notes for DGX Spark Continuation

1. **Disk space**: C: drive on Windows host was tight. On DGX, `cargo clean` + incremental builds should be fine.
2. **Cross-compile**: ✅ RESOLVED (#43) — `eframe` x11/wayland scoped to non-Windows targets via target-specific deps. `cargo xwin build -p gcalendar` green.
3. **Tauri**: ✅ BUILD RESOLVED — `gcalendar-shell.exe` cross-compiles via cargo-xwin; needs `llvm-rc` (not bundled by xwin — extract llvm-18 deb, PATH shim `~/opt/llvm-bin`, see RESEARCH_PLAN.md). Tray runtime test pending (needs real Windows).
4. **Subagents**: DGX roster — spark01 local Qwen4-35B-A3B (:8083, provider `spark01-qwen4`), spark02 DeepSeek-V4.1-Flash (:8888, provider `spark02`), NVIDIA free endpoints (cost-free but timeout-prone for long runs). DEAD: ornith :8082, dsv gateway :8000. Stagger dispatches; max 2 concurrent per model.
5. **Worktrees**: DGX worktrees at `~/opencode/wt-*` (Windows `C:\temp\opencode\` gone). NEVER share `CARGO_TARGET_DIR` across worktrees — stale rlib reuse causes phantom compile errors; use one target dir per worktree.
6. **Toolchain**: rustc 1.100.1 (updated from 1.96 — `trim_prefix` stabilization). Keep in sync with CI stable (`rustup update`).
7. **Branch protection**: `protect-main` ruleset keeps 3 required checks; `strict_required_status_checks_policy` stays ON (user decision 2026-12-19) → PR merges are serial (update-branch + CI rerun after each merge). Review in the 2026-12-21 automation.
8. **Screenshots**: ✅ mechanism landed (PR #48) — `scripts/screenshot.sh` captures the 7-frame C5 set headlessly (xvfb + `--screenshot/--view/--locale`). Dark-theme frames need a future `--theme` flag.
9. **macOS**: local cross-builds impossible without Apple SDK (libsqlite3-sys C compile). macOS binaries come from CI (`release.yml`: ubuntu + macos x64).