# Roadmap 0.3 — gcalendar

User-facing themes (plain language, like 0.2.0 Highlights):

- **Per-event custom reminders** — set reminder types (popup, email) per event, not just calendar defaults.
- **Obsidian vault bridge** — read-only connector so your markdown daily notes and tasks appear alongside calendar events, never leaves your machine.
- **Smart join suggestions** — detect Zoom/Google Meet/Teams links in event descriptions and surface a Join button.
- **Calendar sharing controls** — invite people to your calendars or revoke access, from the GUI.
- **OAuth keyring storage** — tokens moved from files to the OS keyring for better security.

## Feature table

| Name | What it is | Adaptation | Effort | Risk | Reuse |
|------|-----------|-----------|--------|------|-------|
| D35: per-event custom reminder rows | Event detail Bell row becomes editable: choose popup/email reminder per-event, overriding calendar default. | Adopt | M | Medium | ReminderEditorModal rows, outbox sync, event model (`crates/google`) |
| Obsidian Phase 1: read-only vault connector | Settings: vault path + folder; FS watch + walkdir + comrak parser extracts events/tasks from daily notes; merge into timeline with "vault" badge. | Adopt | M | Medium | D5 calendar-row source styling, settings framework, `notify`+`walkdir`+`comrak` |
| Quick‑join meeting links | Regex-detect Zoom/Meet/Teams URLs in event description/location; surface "Join" button in event detail drawer. | Adapt | S | Low | Provider-label pattern (`join.*` strings), event detail UI, regex crates |
| Calendar ACL / sharing | GUI to invite people to calendars or revoke access (Google `calendarAcl` API). | Adapt | M | Medium | D33 calendar form modal, context menus, `crates/google` calendarAcl API |
| OAuth keyring migration | Move OAuth tokens from file/plaintext to OS keyring (`keyring` crate). | Adapt | S | Low | `keyring` crate (already compiles via cargo-xwin), auth infrastructure |

## Proposed task list (priority order)

| Task | Priority | Rationale | Acceptance criteria |
|------|----------|-----------|---------------------|
| D35: per-event custom reminder rows | High | Direct user value; reads only Bell row is a UI gap; reuses ReminderEditorModal. | [ ] Event detail shows Bell → clickable → opens row picker (popup/email/none); per-event setting stored in event DTO; sync outbox enqueues PATCH with `sendUpdates=none`; UI reflects inheritance from calendar default. |
| Obsidian Phase 1: read-only vault connector | High | Design approved (§8); foundational for later two-way; low risk, local-only. | [ ] Settings: `obsidian_enabled`, `obsidian_vault_path`; guard: path exists + `.obsidian/` present; FS watch scans vault; tasks/events extracted from daily notes with `comrak`; timeline merge shows "vault" badge; "Daily note" panel shows today's note. |
| Quick‑join meeting links | Medium | User-facing, low effort; leverages existing URL detection patterns. | [ ] Event detail: URLs matching zoom.us/meet/google.com/teams detected; "Join" button appears when conference URL found; click opens via `open`/`xdg-open`/`winreg`; graceful fallback when no browser handler is available. |
| Calendar ACL / sharing | Medium | Adjacent to D33; real gcalendar gap; UI pattern familiar. | [ ] Calendar context menu → "Share calendar…" opens share UI; invitee email field; Permissions dropdown (see only, edit, make owner); Revoke access button; Google API calls wrapped with error/401 handling. |
| OAuth keyring migration | Low | Security hardening; behind-the-scenes; no UI change for 0.3.0. | [ ] Auth flow saves token via `keyring` crate instead of file; existing tokens migrated on first launch after upgrade; keyring failure surfaces as `login.keyring_failed` flag; no regressions in sign-in. |

## Not now (rejected / deferred)

- **Multi-provider calendar aggregation** (Outlook/CalDAV/ICS) — big lift; Google-only for 0.2.0; defer to post-0.2.0.
- **Obsidian two-way sync (Phase 4)** — via Local REST API; post-0.2.0; risk of write conflicts; keep read-only default.
- **AI agent skills / MCP server surface** — pairs with gtasks; post-0.2.0 new surface; defer.
- **Privacy mode (blur titles in public)** — optional tray setting; overlaps with existing privacy UX; defer.

---

*Roadmap 0.3: user-first themes first, technical details after. All adopted features have concrete reuse anchors.*