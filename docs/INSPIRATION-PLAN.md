# External Inspiration Plan — gcalendar

Living harvest of **features, ideas, designs, and approaches** from other calendar / task / Google-ecosystem systems, mapped to gcalendar opportunities — plus a designed **Obsidian integration mechanism**.

- **Created:** 2026-12-19 · **Method:** GitHub API recon (websearch was unavailable: 402/429) · **Baseline:** `main a4e1fce`
- **Status:** sources grounded, phasing proposed, nothing implemented yet.
- **Companions:** `REBUILD-PLAN.md` (lost-item rebuild), `TASKS.md` (D-items), `RESEARCH_PLAN.md`.

## Source index (grounded via GitHub API)

| # | Source | Repo · stack | What it is | Head idea for gcalendar |
|---|--------|--------------|------------|--------------------------|
| 1 | **Tempora** | `Raincl-oud/Tempora` · Tauri v2 + Rust + Svelte 5 · MIT · v0.37.16 | Win11 Google Calendar + Tasks client — **gcalendar's design source, same stack** | taskbar countdown, keep-alive tray popover, multi-reminder parity, offline-first 2-way sync |
| 2 | **keeper.sh** | `ridafkih/keeper.sh` · TypeScript · ★1511 | Calendar sync tool + universal calendar **MCP server** | multi-provider (Google/Outlook/365/iCloud/CalDAV/ICS), source↔dest sync, agent-controllable API |
| 3 | **MeetingBar** | `leits/MeetingBar` · Swift · ★5434 | macOS menu-bar meetings app | next-meeting hero + countdown + quick-join + privacy mode |
| 4 | **GAM** | `jay0lee/GAM` (repo moved) · Python | Google Workspace admin CLI | calendar ACL/sharing, calendar CRUD, subscriptions, batch ops |
| 5 | **gtasks** | `BRO3886/gtasks` · Go · ★175 | Cross-platform Google Tasks CLI | OAuth2 **keyring** auth, AI-agent skills (Claude/Codex) |
| 6 | **laravel-google-calendar** | `spatie/laravel-google-calendar` · PHP · ★1396 | "Manage events on a Google Calendar" | API patterns: sync tokens, recurrence, reminders, attendees |
| 7 | **awesome-google-tasks** | `bluzi/awesome-google-tasks` · React · ★114 | Alternative Google Tasks web UI | Tasks UI/UX ideas |
| 8 | **Obsidian precedents** | `Cordedmink2/obsidian-google-sync` ★18 · `dexin-qi/obsidian-sync-calendar` ★85 · `RyoJerryYu/obsidian-memos-sync` ★80 | Obsidian↔calendar plugins | basis for the Obsidian mechanism (§8) |

## 1. Tempora — design source (identical stack)

`Raincl-oud/Tempora` — "Ultra-lightweight Windows 11 desktop client for Google Calendar & Google Tasks." Tauri v2 + Rust 1.92+ + Svelte 5, MIT. **This is where gcalendar's GM3/Tempora design language comes from** (app.css motion tokens, tray popover, etc.).

Harvest:
- **Native taskbar countdown** (Win32/Direct2D) → gcalendar tray/taskbar "next event in hh:mm".
- **Keep-alive tray popover** → gcalendar Tauri tray popover persistence (D7/D15 territory).
- **Exact Google Calendar multi-reminder parity** → validates D30 (reminder editor rows) + reminder fidelity.
- **Offline-first 2-way sync** → gcalendar core sync model; cache-first reads.
- Same-stack reference: when gcalendar and Tempora diverge, Tempora is the tie-breaker for design intent.

## 2. keeper.sh — calendar sync + MCP server

`ridafkih/keeper.sh` (★1511) — "Calendar sync tool & universal calendar MCP server. Aggregate, sync and control calendars on Google, Outlook, Office 365, iCloud, CalDAV or ICS." First-class integrations usable as **source or destination**; iCal/ICS pull-only; hosted or self-host; **global MCP server + API for agents**.

Harvest:
- **Multi-provider aggregation** (beyond Google) → future gcalendar: Outlook/CalDAV/ICS sources.
- **Source↔destination sync model** → a clean abstraction for gcalendar's sync engine.
- **MCP server / API for AI agents** → expose gcalendar as an MCP server so agents (like this one) can read/write calendars; pairs with gtasks' "agent skills".
- **CalDAV / ICS support** → broader calendar compatibility (larger lift, post-0.2.0).
## 3. MeetingBar — menu-bar meeting UX

`leits/MeetingBar` (★5434, Swift) — "Your meetings at your fingertips in the macOS menu bar." Menu-bar dropdown: upcoming meetings, countdown, one-click join (Zoom/Meet/Teams), event details, multi-calendar, notifications, privacy.

Harvest:
- **Next-meeting hero + countdown** in gcalendar's tray/popover (aligns with Tempora taskbar countdown).
- **Quick-join meeting links** → detect Meet/Zoom/Teams URLs in event description/location, surface a "Join" button.
- **Privacy mode** (blur/hide titles in public) → optional gcalendar tray privacy.
- **Multi-calendar in one dropdown** → aligns with gcalendar account/calendar selection.

## 4. GAM — Google Workspace admin CLI

`jay0lee/GAM` (Python; repo relocated) — the canonical Google Workspace admin CLI. Calendar-relevant: `gam print calendars`, `gam update calendar`, **calendar ACLs / sharing**, calendar **subscriptions**, batch operations.

Harvest:
- **Calendar ACL / sharing** → a gcalendar feature gap: share a calendar / manage per-calendar permissions (adjacent to D33 calendar form modal).
- **Calendar CRUD + listing patterns** → informs D33 (create/edit) + D34 (delete dialog).
- **CLI subproduct** → gcalendar's CLI/TUI can mirror GAM's calendar management verbs.

## 5. gtasks — Google Tasks CLI (Go)

`BRO3886/gtasks` (★175) — cross-platform Google Tasks CLI: official Tasks API, **OAuth2 keyring auth**, and **AI agent skills for Claude Code / Codex / OpenClaw**.

Harvest:
- **Keyring-based token storage** → gcalendar should store OAuth tokens in the OS keyring (not plaintext) — security hardening.
- **AI-agent skills** → package gcalendar capabilities as agent skills (with the MCP idea above).
- **Tasks API surface** → reference for D11 (tasks rail) task-list/task/due-date handling.

## 6. laravel-google-calendar — API integration patterns

`spatie/laravel-google-calendar` (★1396, PHP) — "Manage events on a Google Calendar." A mature wrapper: event CRUD, calendar management, OAuth/service-account, **sync tokens, recurrence, reminders, attendees**.

Harvest:
- **Sync-token handling** → gcalendar core incremental sync correctness.
- **Recurrence (RRULE) handling** → cross-check gcalendar's RRULE builder (D31) edge cases.
- **Reminders + attendees modeling** → feeds D30 (reminder editor) and event-attendee UI.

## 7. awesome-google-tasks — Tasks UI reference

`bluzi/awesome-google-tasks` (★114, React) — "Google Tasks for humans: Alternative Web UI for Google Tasks."

Harvest:
- **Tasks list / item UI patterns** → reference for D11 tasks rail row design, grouping, completion affordances.

## 8. Obsidian integration — designed mechanism  ← new request (2026-12-19)

> **DECIDED 2026-12-19:** design-only for now; **implement post-0.2.0** (after the rebuild sprint + 0.2.0 release). The 4-phase design below is the reference for that future work.

**Goal:** gcalendar reads / interacts with an Obsidian vault (a folder of markdown) so calendar events, tasks, and notes interoperate. The vault is **local**; nothing leaves the machine.

**Why feasible:** Obsidian stores everything as `.md` files with known conventions — daily notes `YYYY-MM-DD.md`, wikilinks `[[Note|alias]]`, markdown links, tasks `- [ ] / - [x]`, YAML frontmatter. Existing plugins prove the pattern: `obsidian-google-sync` (Markdown events/tasks ↔ Google Calendar & Tasks), `obsidian-sync-calendar` (tasks ↔ system calendar), `obsidian-memos-sync` (Memos → daily note).

**Proposed architecture — a `gcalendar-obsidian` connector (crate or core module), phased:**

### Phase 1 — Read-only vault connector (safe default)
- Settings: `obsidian_enabled`, `obsidian_vault_path` (dir), optional `obsidian_note_folder` (e.g. `Daily`/`Calendar`).
- Guard: path must exist and look like a vault (contains `.obsidian/`).
- Rust: `notify` (FS watch) + `walkdir` (traverse) + `comrak` (CommonMark AST) + `serde_yaml` (frontmatter).
- Extract from daily notes: **events** (time-bearing headings/list items `## 14:00 …`, `- 14:00 …`, or `> [!event]`), **tasks** (`- [ ]`, plus Obsidian-Tasks emoji dates `📅 2026-12-20 ⏳ ✅`), **wikilinks/links**, frontmatter.
- Display: merge vault events/tasks into gcalendar's timeline with a distinct **"vault" source badge**; a "Daily note" panel showing today's note.

### Phase 2 — Open-in-Obsidian (deep links, zero writes)
- Build `obsidian://open?vault=<V>&file=<path>` (and `obsidian://new?...`) URIs; an "Open in Obsidian" action on any event/note launches Obsidian at it. Fails gracefully if Obsidian is absent.

### Phase 3 — Write-back (opt-in, append-only, safe)
- "Export event → note": append the event summary to today's daily note under a `## Calendar` heading (or a dedicated note).
- Safety: append-only or create-new, **never overwrite**; optional pre-write backup; on conflict skip + notify. Configurable format (heading style, time format, include attendees/location).

### Phase 4 — Two-way sync (future, via Local REST API)
- Obsidian's **Local REST API** community plugin exposes a localhost HTTP API → query/modify notes while Obsidian runs (handles file locks + live updates; more robust than raw FS for writes).
- Bidirectional: event → note **and** note → event (re-parse markdown tasks/events). Conflict policy: last-write-wins or merge with provenance tags. Mirrors `obsidian-google-sync`.

**Risks / guards:** vault misconfig (vault-shape guard); markdown format variance (configurable parser); write conflicts (append-only + backup); Obsidian not installed (URI fallback). **Privacy:** read-only default, local-only, no telemetry.

**Fit with existing work:** Phase 1 complements D11 (tasks rail) — vault tasks render alongside Google Tasks; the "vault source badge" reuses D5 calendar-row source styling.

## Prioritized candidate features (harvest → gcalendar)

| Priority | Feature | From | Lands as |
|---|---|---|---|
| P1 | **Obsidian vault connector (Phase 1 read-only)** | Obsidian precedents | new crate/module + settings + timeline merge |
| P1 | Tray/popover **next-event hero + countdown** | Tempora, MeetingBar | Tauri tray/popover (D7/D15) |
| P1 | **Multi-reminder parity** + reminder editor | Tempora, spatie | D30 |
| P2 | **Keyring token storage** | gtasks | auth/security hardening |
| P2 | **Quick-join meeting links** | MeetingBar | event detail/popover |
| P2 | **Calendar ACL / sharing** | GAM | D33-adjacent |
| P2 | **gcalendar as MCP server / agent skills** | keeper.sh, gtasks | new surface (post-0.2.0) |
| P3 | **Offline-first sync hardening** | Tempora | core sync |
| P3 | **Multi-provider (Outlook/CalDAV/ICS)** | keeper.sh | post-0.2.0 |
| P3 | **Privacy mode** | MeetingBar | tray option |

## Next research steps
- [ ] Read Tempora's README/docs fully — it is the design authority; confirm feature parity details.
- [ ] Spike Phase 1 Obsidian reader (read a daily note, extract tasks/events) before committing.
- [ ] Decide vault-path UX (settings field vs folder picker) and watch scope (whole vault vs one folder).
- [ ] Resolve GAM's current repo location (moved) for accurate CLI references.
- [ ] Evaluate Obsidian Local REST API auth model for Phase 4.

## Open questions
1. ~~Obsidian scope for 0.2.0~~ — **DECIDED 2026-12-19: design-only, implement post-0.2.0.**
2. Write-back (Phase 3): desired at all, or keep gcalendar strictly read-only vs the vault? — *defer with Phase 3.*
3. Separate crate (`gcalendar-obsidian`) vs module in `gcalendar-core`? — *defer to implementation time.*
4. **Process (spark02):** the `qwen3.8-flash-next` label is not a guarantee of which model is live — qwen and DeepSeek can listen on different ports. **Verify the endpoint/port before every subagent dispatch.**

## Concrete features & stack adaptation (per source)

Legend — adaptation verdict for gcalendar's stack (Rust eframe/egui + Tauri 2 + Svelte mirror):
- 🟢 **Portable** — logic/algorithm transfers to Rust almost as-is.
- 🟡 **Adapt** — reimplement in gcalendar's stack (egui/Tauri/Rust); borrow the UX/behavior, not the code.
- 🔴 **Defer/skip** — post-0.2.0, conflicts with gcalendar design, or not worth it.

> Rule: never copy verbatim. Each row states the concrete capability, the Rust tool/crate that would implement it in gcalendar, and the adaptation verdict.

### Tempora (design authority — same stack: Tauri v2 + Rust + Svelte 5)
| Concrete capability | Tool/crate in gcalendar | Verdict + adaptation |
|---|---|---|
| Taskbar countdown widget (Win32/Direct2D) | `chrono` time math; Windows deskband via `src-tauri` (cfg(windows)); egui elsewhere | 🟡 Adapt — countdown logic portable; rendering platform-gated (Windows deskband, Linux/macOS tray only). Tempora is Win11-only; gcalendar stays cross-platform. |
| Keep-alive tray popover | Tauri tray + window-focus handling (src-tauri) | 🟢 Portable — gcalendar's Tauri shell already has a tray; add keep-alive (don't close on blur). |
| Exact multi-reminder parity | `gcalendar-core` reminder model + Google reminders DTO (`crates/google`) | 🟡 Adapt — model Google reminder types (popup/email/notification, multiple per event); feeds D30 reminder editor. |
| Offline-first 2-way sync | `crates/sync` (LWW + outbox) + `crates/db` (SQLite) | 🟢 Portable — align sync engine to cache-first/offline-first; pieces already exist. |

### keeper.sh (TypeScript — sync + MCP reference)
| Concrete capability | Tool/crate in gcalendar | Verdict + adaptation |
|---|---|---|
| Multi-provider (Outlook/365/iCloud/CalDAV/Fastmail) | Rust CalDAV client or `reqwest`+XML; Microsoft Graph API | 🔴 Defer — big lift; Google-only for 0.2.0. Reimplement in Rust later; do NOT port TS. |
| Source→destination sync abstraction | `crates/sync` sync-engine trait | 🟡 Adapt — adopt the source/dest trait shape for future multi-calendar sync. |
| ICS / iCal import (pull-only) | `ical` crate (Rust ICS parser) | 🟡 Adapt — add ICS import as a source; portable parser. |
| Universal calendar MCP server + agent API | Rust MCP SDK (`rmcp`/mcp-rust-sdk) exposing gcalendar commands | 🔴 Defer — post-0.2.0 new surface; pairs with gtasks agent-skills idea. |

### MeetingBar (Swift/macOS — UX reference)
| Concrete capability | Tool/crate in gcalendar | Verdict + adaptation |
|---|---|---|
| Next-meeting hero + countdown in menu bar | Tauri tray popover hero; `chrono` | 🟡 Adapt — countdown portable; UI in gcalendar's popover (egui/Tauri), not Swift. |
| One-click join (Zoom/Meet/Teams detection) | regex URL detection in event description/location; open via `open`/`xdg-open`/`winreg` | 🟢 Portable — regex logic is trivial Rust; surface a "Join" button in event detail. |
| Privacy mode (hide titles in public) | egui: replace title with "•••"/blur; a setting | 🟡 Adapt — optional tray privacy setting. |
| Multi-calendar in one dropdown | account/calendar selection (exists) | 🟢 Portable — aligns with existing selection. |

### GAM (Python CLI — admin reference)
| Concrete capability | Tool/crate in gcalendar | Verdict + adaptation |
|---|---|---|
| Calendar ACL / sharing (add/revoke access) | Google `calendarAcl` API (`crates/google`); GUI in calendar context menu / settings | 🟡 Adapt — real gcalendar gap; expose ACL in GUI, not CLI. |
| Calendar CRUD + listing verbs | informs D33 (calendar form modal) + D34 (delete) | 🟡 Adapt — GAM's verbs map to gcalendar's GUI CRUD. |
| Calendar subscriptions | Google calendar subscription feed | 🔴 Defer — niche. |

### gtasks (Go CLI — Tasks + auth reference)
| Concrete capability | Tool/crate in gcalendar | Verdict + adaptation |
|---|---|---|
| OAuth2 token storage in OS keyring | `keyring` crate (works via cargo-xwin per AGENTS.md) | 🟢 Portable — migrate gcalendar tokens from plaintext/file to keyring (security hardening). |
| AI agent skills (Claude/Codex) | Rust MCP SDK / agent-skill packaging | 🔴 Defer — with MCP idea, post-0.2.0. |
| Tasks API surface (lists/tasks/due/complete) | `crates/google` Tasks DTOs; informs D11 tasks rail | 🟡 Adapt — reference for Tasks integration + D11 row design. |

### spatie/laravel-google-calendar (PHP — API behavior reference)
| Concrete capability | Tool/crate in gcalendar | Verdict + adaptation |
|---|---|---|
| syncToken incremental sync | `crates/sync` + `crates/google` | 🟢 Portable — verify gcalendar's syncToken correctness against this reference. |
| RRULE recurrence handling | `crates/core` RRULE parser/expander | 🟡 Adapt — cross-check edge cases (D31 already built an RRULE builder). |
| Reminders + attendees modeling | event model (`gcalendar-core`) | 🟡 Adapt — feeds D30 + event UI. |
| (the PHP code itself) | — | 🔴 Skip — behavior reference only; never port PHP. |

### bluzi/awesome-google-tasks (React — Tasks UI reference)
| Concrete capability | Tool/crate in gcalendar | Verdict + adaptation |
|---|---|---|
| Tasks list grouping / item rows / completion affordance | egui tasks rail (D11) | 🟡 Adapt — borrow UX patterns, reimplement in egui. |

### Obsidian precedents (→ §8 mechanism — DECIDED post-0.2.0)
- `obsidian-google-sync` / `obsidian-sync-calendar` / `obsidian-memos-sync` — basis for the §8 connector. **Design-only now; implement after 0.2.0.** Rust tools when built: `notify`, `walkdir`, `comrak`, `serde_yaml` (+ `keyring` if the Local REST API needs a token).
