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
| D25 | #49 | Micro-motion CSS set (hover micro-motion, `gm3-hover-surface` + event-row lift) |
| D13 | #50 | Agenda scopes + count + today-jump + empty state |
| D27 | #52 | Empty states (agenda/popover/tasks) |
| D11 | #53 | Tasks right sidebar (264px) + detail-yield collapse rule |
| D33 | #54 | Calendar form modal (fresh implementation; review fixes in 4d8231d) |
| D26 | #55 | Reveal-on-hover action buttons + icon-button tooltips |
| D35 | #61 | Per-event editable reminder rows (Bell row; useDefault OFF; outbox with `sendUpdates=none`; 5-row cap) |
| Build | #43 | DGX cross-compile: eframe target-specific features (x11/wayland off Windows graph) + Windows GUI subsystem for eframe exe |
| Docs | #44 | RESEARCH_PLAN.md living doc + DGX knowledge log |
| Docs | #51 | REBUILD-PLAN + INSPIRATION-PLAN for 0.2.0 rebuild sprint |
| Docs | #58 | ROADMAP-0.3 |
| Docs | #57 | CHANGELOG entries rewritten user-first (Highlights before technical details) |
| Security | #59 | OAuth keyring migration (tokens moved to OS keyring) |
| Feat | #60 | Quick-join meeting links (Zoom/Meet/Teams detection + Join button) |
| Fix | #62 | Calendar-defaults reminder editor: enforce 5-reminder cap |
| Release | #56 | v0.2.0 tagged + published 2026-12-20 (win/linux/macos x64 assets + SHA256SUMS) |
| Feature | #65 | Calendar ACL / sharing — Share calendar… modal from the calendar context menu: live Google calendarAcl list + invite (email + role dropdown: see free/busy, see all, edit, make owner) + per-entry Revoke; new `crates/google` acl module (delete/update address rule ids, per official Calendar API v3); local calendars not shareable; 401 → Reauth, 403/404 inline, network status line; 25 `calendar.share.*` keys ×4 locales + TS mirror (strictly additive); Esc cascade wiring; local commit `e0a97dc` |

---

## 🔄 In Progress / Rebuild Queue (DGX Spark, 2026-12-19)

Worktrees from the Windows machine are gone; DGX work happens in `~/opencode/wt-*`.
Subagent roster: spark01 local Qwen4-35B (:8083), spark02 DeepSeek-V4.1-Flash (:8888),
NVIDIA free endpoints (unstable for long runs — see RESEARCH_PLAN.md knowledge log).

The 0.2.0 rebuild queue is fully merged — all rows resolved in the Done table above
(D25 #49, D13 #50, D27 #52, D11 #53, D33 #54, D26 #55) and D30 closed via C4. D35 shipped in #61 (0.3 roadmap).
Remaining 0.3 work: Obsidian Phase 1 (`obsidian/phase1-vault`) — implemented on the agent branch (local commits, not yet merged). Calendar ACL shipped in #65 (this branch); see the Done table.

| Task | Branch / PR | Status | Notes |
|------|-------------|--------|-------|
| Obsidian Phase 1 | `obsidian/phase1-vault` | `[x]` done (local) | Read-only vault connector: `gcalendar-obsidian` crate (pure parser + `.obsidian/` guard + notify watch), settings section with enable gate, timeline/agenda merge with "vault" badge, read-only daily-note panel, 15 `obsidian.*` keys ×4 locales — local commits, not yet merged |

---

## 📦 Backlog (Next Up)

| Task | Priority | Notes |
|------|----------|-------|
| Obsidian Phase 1 | High | Read-only vault connector: settings + FS walk + comrak parser + timeline merge with "vault" badge — done on `obsidian/phase1-vault` (local commits, not yet merged) |

---

## 🎯 0.2.0 Release Checklist — ✅ RELEASED 2026-12-20

All items done via PR #56 (release/0.2.0) + release workflow; `v0.2.0` tag pushed,
GitHub Release published (win/linux/macos x64 assets + SHA256SUMS), RU release notes published.
`craft.json` step dropped — the file never existed in the repo (Windows-machine-only artifact).

- [x] All P1 design-copy items (D1–D34) merged
- [x] All N-items (N20–N38) merged
- [x] Version bump ×5: root `Cargo.toml`, `src-tauri/Cargo.toml`, `tauri.conf.json`, `package.json`, workspace
- [x] `Cargo.lock` updated
- [x] `CHANGELOG.md`: `[Unreleased]` → `[0.2.0]` with all entries
- [x] `git tag -a v0.2.0 -m "0.2.0"` + `git push origin v0.2.0` (triggers release workflow)
- [x] RU release notes published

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