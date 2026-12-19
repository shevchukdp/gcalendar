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

---

## 🔄 In Progress (Worktrees Active)

| Task | Worktree | Status | Blockers / Next Steps |
|------|----------|--------|----------------------|
| D5 | `wt-d5` (d5/sidebar) | `[~]` PR #38 open | CI green, needs merge after main catches up |
| D9 | `wt-d9` (d9/quick-create) | `[~]` PR #37 open | CI green, needs merge |
| D11 | `wt-d11` (d11/tasks-rail) | `[~]` glm agent | Tasks right sidebar (264px) — heavy, continue |
| D13 | `wt-d13` (d13/tasks) | `[~]` glm agent | Agenda view scopes + count + today-jump + empty state |
| D15 | `wt-d15` (d15/tasks) | `[~]` PR open? | Notification-focus flow (toast → popover hero) — D15 done |
| D16 | `wt-d16` (d16/tasks) | `[~]` PR #41 open | Quick-Add standalone window (540×360) — CI green |
| D25 | `wt-d25` (d25/motion) | `[~]` fleetml | Micro-motion CSS set (press/hover/check-draw/spin/preview-swap) |
| D26 | `wt-d26` (d26/tasks) | `[~]` spark02 | Reveal-on-hover actions + tooltip policy — done |
| D27 | `wt-d27` (d27/tasks) | `[~]` fleetml | Empty states (agenda/popover/tasks) — skip N27 overlap |
| D30 | `wt-d30` | `[ ]` | Reminder editor rows (reference for C4) |
| D32 | `wt-d32` (d32/tasks) | `[~]` deepseek-free | Responsive behavior (<720px sidebar collapse + TopBar breakpoints) |
| D33 | `wt-d33` (d33/tasks) | `[~]` PR pending | Calendar form modal (create/edit) — 18 dirty files need commit |
| D34 | `wt-d34` (d34/tasks) | `[~]` PR #40 open | Calendar delete dialog — CI green, needs merge |

---

## 📦 Backlog (Next Up)

| Task | Priority | Notes |
|------|----------|-------|
| D11 | High | Tasks right sidebar — depends on D5 sidebar |
| D13 | High | Agenda view — build on N27 (already in main) |
| D25 | Medium | CSS-only, no Rust changes |
| D27 | Medium | Coordinate with N27 agenda/tasks empties |
| D30 | Low | Fold into C4 calendar reminders |
| D32 | Medium | Responsive — CSS + egui width detection |
| C4 | High | Calendar reminders modal (blocked on D30) |
| C5 | High | Screenshots (7 frames) + release build |
| C6 | High | 0.1.2 cut (already done), now 0.2.0 prep |
| N24 | Medium | Sidebar Up-Next + mini-month (partially in D5) |
| N27 | ✅ | Agenda scopes + empty states — **merged (#34)** |
| Theme A1 | High | Toast dispatcher (B1) + scheduler host (S2) — done |
| Theme B | High | Provider labels (B4), Join button (B5) — done |
| Theme C1 | High | Win11 deskband — done, TODO: click→popover |
| Theme D | Low | Swipe navigation (N9) |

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
2. **Cross-compile**: `eframe` needs `x11`/`wayland` features **disabled** for Windows target.
3. **Tauri**: Building the Tauri shell for Windows from Linux ARM64 requires `cargo-xwin` + full Windows SDK (via xwin).
4. **Subagents**: Current roster — `spark02` (local DeepSeek), `fleetml` (local Qwen), `ultra`/`glm`/`qwen4`/`minimax`/`deepseek-free` (NVIDIA endpoints). 429 rate limits = stagger dispatches.
5. **Worktrees**: All `wt-*` at `C:\temp\opencode\` — recreate on DGX at `~/opencode/wt-*`.