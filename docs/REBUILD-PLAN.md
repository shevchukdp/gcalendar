# Rebuild Plan — 0.2.0 (decided 2026-12-19: release AFTER rebuild)

Rebuild queue for design-copy items lost with the decommissioned Windows machine.
Full research citations: subagent report (spark01 Qwen4), re-verified against `a4e1fce`.

**Status (2026-12-20):** rebuild queue complete — D25, D27, D13, D11, D33 and
D26 are all merged; v0.2.0 is tagged and released (2026-12-20).

**Order:** D25 → D27 → D13 → D11 → D33 → D26-verify → 0.2.0 checklist.
**Parallelism:** Wave 1 = D25 (frontend) + D13 (eframe ui.rs) — no file overlap.
Wave 2 = D27 (after D25: both touch Popover.svelte). Wave 3 = D11 (after D13: ui.rs; after D27: i18n).

---

## D25 — Micro-motion CSS set (S · frontend-only · no Rust · no i18n)
Files: `src/app.css`, `src/Popover.svelte`, `src/App.svelte`, `src/QuickAdd.svelte`, `src/lib/QuickAddPanel.svelte`
- `app.css`: add `.gm3-press`, `@keyframes gm3-check-draw`/`.gm3-check`, `gm3-spin`/`.gm3-spin`, `gm3-preview-swap`/`.gm3-swap` (GPU-only transform/opacity/stroke; existing `[data-motion="off"]` kill-switch at app.css:172-180 zeroes them).
- Fix broken tokens: `--t-pop`→`var(--dur-press)` (App.svelte:234), `--t-drawer`→`var(--dur-drawer)` (App.svelte:256, QuickAddPanel.svelte:27).
- press: add `transition: transform var(--dur-press) var(--ease-out)` to Popover.svelte `:active` scale block (:1353-1370).
- check-draw: replace static ✓ in `dd-check` with 12×12 inline SVG + `.gm3-check`.
- spin: Quick Add busy state (QuickAdd.svelte:68) → `.gm3-spin` ring.
- preview-swap: App.svelte wrap view branches in `{#key view}<div class="gm3-swap">`.
- Open Q: entry `.ts` files in scope? (fan out `animation_mode`→`data-motion`). Recommend yes, small.

## D27 — Empty states (S · popover+mirror+1 key · eframe side already done)
Files: `src/Popover.svelte`, `src/App.svelte`, `crates/i18n/src/lib.rs`, `src/lib/i18n.ts`
- New key `popover.no_calendars` (×4 locales) — fixes dd-empty bug (Popover.svelte:1123 renders section title as empty msg).
- Popover empty card (Popover.svelte:916-921): mirror `empty_state_card` recipe (surface+border+r12+title+hint), reuse `agenda.empty_hint`. No CTA.
- Mirror agenda empty (App.svelte:199-203): reuse `agenda.empty_21d`+`empty_hint` card.
- eframe agenda/tasks empties: already landed via N27 — nothing to do.

## D13 — Agenda polish (M · eframe ui.rs only · no new keys)
Files: `src/ui.rs` (+tests). Mirror parity deferred.
- Segmented scope control (replace ui.rs:6514-6529 `selectable_label` pair): `accent_container` pill, animate over `view_ms`(160) ease-out-cubic; keep `set_agenda_scope` handler + persistence + tests.
- Count chip: Frame-wrapped (accent_container/surface+border, r999). Today-jump: Frame-wrapped pill button.
- Body polish (optional): day-header chips, event rows as D2 soft cards.
- Recapture `screenshot-agenda.png` after merge (scripts/screenshot.sh).

## D11 — Tasks right sidebar 264px (L · main.rs+ui.rs+i18n · do last)
Files: `src/main.rs`, `src/ui.rs`, `crates/i18n/src/lib.rs`, `src/lib/i18n.ts`
- State: `tasks_rail_open: bool` (persist settings row, pattern `density`/`agenda_scope`).
- Layout: `const TASKS_RAIL_WIDTH=264.0`; `Panel::right` after detail block, before CentralPanel.
- `tasks_rail()`: header (title+count+✕), ScrollArea, per-list sections, checkbox rows + `persist_task_update`, due badges, collapsed Completed section, `empty_state_card(tasks.empty)`, footer "Add task"→QuickAdd Task mode.
- Topbar ☑ repoint to `tasks_rail_open`.
- 4 new keys ×4: `tasks.rail_toggle`, `tasks.rail_add`, `tasks.rail_show_completed`, `tasks.rail_completed`.
- Risks: min window 900×560 → 224+392+264 leaves ~20px central; needs rail collapse rule. Keep-or-delete left-sidebar tasks section (ui.rs:4117-4177). Decisions pending.

## D33 — Calendar form modal (L · rebuild from scratch — 18 files lost, PR #47 closed)
Needs own research/plan first. Likely ui.rs+main.rs+modal component. Sequence after ui.rs work lands.

## D30 — Reminder editor rows (M) — CLOSED 2026-12-20
Closed 2026-12-20 — reminder editor rows shipped via C4 (0.1.2); no separate
rebuild needed. Per-event reminder rows = future D35 candidate.
## D26 — reveal-on-hover + tooltip policy — merged (#55).

---

## Hard rules for every task
- **i18n:** new keys → `en()/ru()/uk()/de_overlay()` in `crates/i18n/src/lib.rs` AND `EN/RU/UK/DE` in `src/lib/i18n.ts`, else `catalogs_have_identical_keys` + `de_is_complete_against_en` tests fail. D13/D25 need no keys; D27 needs 1; D11 needs 4.
- **MECHANICS.md / mechanics.json FROZEN** — no schema/constant changes (settings key/value rows are free-form).
- **Strict branch protection ON** → serial merges; update-branch + CI rerun between PRs.
- **Per-worktree `CARGO_TARGET_DIR`** — never share (stale rlib → phantom errors).
- **Screenshots (C5):** D11/D13 change agenda/rail frames → recapture after merge.
---

## Recovered specs from previous-dev handoff notes (relayed 2026-12-19)

The previous developer's worktree notes document specs for items whose CODE was lost
(verified absent from ALL remote refs via `git log --all`; the work was local-only on the
decommissioned Windows machine and never pushed). These specs are the rebuild reference —
do NOT guess; follow them.

### D33 — Calendar form modal (create/edit) — REBUILD (code lost)
- Modal fields: **name + description (owner-editable) + color (11-color swatch grid) + timezone**.
- Google-backed vs local calendars (**`local_cal_` prefix** for local ones).
- WCAG auto-contrast foreground: **#1D1D1D vs #FFFFFF** chosen at a **0.35 luminance** threshold.
- Entry points: sidebar **"+"** / context menu **"Edit info"**.
- Esc cascade integration (D21).
- Original shape: 3 commits — model (+`description`/+`color_id`), i18n (**14 keys ×4 + TS**), modal UI.
- Adjacent: D34 (delete dialog) already merged (#40) — mirror its modal/Esc patterns.

### D26 — Reveal-on-hover actions — REBUILD (code lost)
- `.gm3-reveal-actions`: parent row **hover/focus-within reveals** child action buttons.
- **title + aria-label on every icon button**; menus close on scroll/resize.
- **egui hover-text** on all icon buttons (trash, more-vertical, etc.).
- Original: 3 commits — popover scroll dismissal, svelte reveal-on-hover, egui hover-text. 105/105 vitest.

### D27 — Empty states — REBUILD (code lost) — RECONCILE with N27
- Keys: `common.no_events`, `common.free_today`, `agenda.empty`, `tasks.empty` (×4 + TS).
- Agenda empty card: Calendar-32 glyph + "No events in the next 21 days" + Create CTA.
- Tasks empty: muted line in sidebar rail. Day/week grid empty: centered message.
- 104/104 vitest, i18n 31/31 (de_is_complete).
- ⚠️ main's **N27 already landed** `agenda.empty_21d/empty_all/empty_hint` + the agenda empty card.
  D27 delta = the **popover/tasks/day-week** empties + `common.*` keys — do NOT re-do the agenda empty.

### D25 — hover micro-motion (GAP in current D25 `a6cb820`)
- Current D25 covers press/check-draw/spin/preview-swap but **NOT the hover motion**.
- Previous spec: `.gm3-hover-surface` (bg-surface-hover on hover, `@media (hover:hover)`);
  event hover: `translateY(-1px) + brightness(.98)`.
- **ACTION: add the hover motion to D25 before merge** (TASKS.md lists press/hover/check-draw/spin/preview-swap).

### Stale in the notes (do not act)
- "PR #37/#38/#40/#41 open" → all **MERGED** (#37,#38,#40,#41). WT32 merged (#46).
- D11 "glm agent active" → no branch/commit exists; rebuild from the D11 research plan.
