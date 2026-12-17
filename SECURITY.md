# Security

How gcalendar handles credentials, OAuth, sync state and local data; each claim cites its file path.

## Token storage

OAuth tokens live **only in the OS keyring** (Windows: Credential Manager), one entry per account:

- service `com.gcalendar.desktop`, key `account:<account_id>/oauth_tokens`
  (`<account_id>` is the account row's id — `acc-<epoch-nanoseconds>` in the eframe
  shell, a UUID in the Tauri shell); constants in `crates/native/src/lib.rs`, used
  by `src/main.rs::token_entry` and `src-tauri/src/commands.rs::entry`
- value: `OAuthTokens` JSON — `access_token`, `refresh_token`, `expires_at`
  (`crates/google/src/auth.rs`)

The SQLite store (`gcalendar.db`, schema in `crates/db/src/lib.rs`) holds no
credentials — no token, client-id or secret column exists. It stores
`accounts` (id, email, display name, status), `calendars` (each with its
Google `nextSyncToken` cursor), `events` / `tasks` / `task_lists` (with
`external_id` links), `sync_queue` (the outbox), `sync_conflicts`, reminder
dedupe/snooze rows and `settings`. The file lives in a user-chosen folder
(`src/storage.rs`: `%LOCALAPPDATA%\gcalendar`, `%PROGRAMDATA%\gcalendar`, or a
portable folder next to the executable); a last-known-good copy is written
beside it as `gcalendar.db.bak` after each sync. Token material is only in
memory between keyring reads/writes — never in logs, error messages or
screenshots.

## OAuth

Authorization Code + PKCE (S256) with a desktop loopback redirect (RFC 8252
§7.3), in `crates/google/src/auth.rs`:

- **PKCE S256**: 32 random bytes, URL-safe base64;
  `code_challenge = BASE64URL(SHA256(code_verifier))` (RFC 7636, tested
  against the appendix-B vector), plus a 16-byte random `state` per login.
- **Scopes** — exactly four (`SCOPES`): `calendar`, `tasks`,
  `userinfo.profile`, `userinfo.email` (`https://www.googleapis.com/auth/…`).
- **Authorize URL** — `response_type=code`, `access_type=offline`,
  `prompt=consent`, `code_challenge_method=S256`, `state`,
  `redirect_uri=http://localhost:<port>`.
- **Loopback** — an ephemeral port is bound on `127.0.0.1`
  (`bind("127.0.0.1:0")`, `src/main.rs::start_login`) and passed to the
  authorize URL; the listener accepts one connection, parses
  `?code=..&state=..`, answers `200 ok`, and a `state` mismatch aborts with a
  CSRF message. Wait window: 5 minutes (eframe) / 120 s (Tauri shell).
- **Single exchange** — the code is exchanged exactly once at
  `oauth2.googleapis.com/token` with `code_verifier` and the same
  `redirect_uri` (sent as `localhost`, not `127.0.0.1`, per RFC 8252).
- **Refresh** — `OAuthTokens::is_expired` treats a token as expired **30 s
  before** `expires_at` (and whenever the expiry is unknown) to avoid
  boundary races; a `401` on any API call triggers exactly one refresh and
  one retry, scoped to that account (`crates/sync/src/lib.rs::exec_op`).
- **`invalid_grant`** — maps to `GoogleError::Reauth`; only that account is
  marked `Reauth` (the others keep syncing) and it must be signed in again.
- **Account removal** — the refresh token is revoked at
  `oauth2.googleapis.com/revoke` (best effort) before the keyring entry and
  local rows are dropped (`src/main.rs::remove_selected_account`).

All Google traffic uses HTTPS via rustls (`crates/google/src/client.rs`). Client credentials come from the OS keyring (stored by the in-app **Google API credentials** wizard, key `oauth_client` under `com.gcalendar.desktop`) or, as a fallback, from the environment (`GOOGLE_CLIENT_ID` /
`GOOGLE_CLIENT_SECRET`); a stored keyring entry takes precedence over the environment. An empty secret (public client) is fine — only a missing/placeholder client ID blocks sign-in.

## Sync

- **Outbox durability** (`crates/sync/src/lib.rs`, `crates/db/src/lib.rs`) —
  local changes are written to SQLite and enqueued into `sync_queue` (idempotency key +
  JSON payload); the flush walks ops in strict `seq` order, marking each `in_flight`
  before dispatch and recording retry count, error and earliest-retry time on failure.
  Ops left `in_flight` by a crash are recovered at startup; split-series ops form
  atomic groups that stay blocked on the first failure.
- **Incremental pull** — each selected calendar stores its
  `nextSyncToken` (`calendars.sync_token`); pulls stay incremental while the
  cursor is valid, and a response without `nextSyncToken` never wipes it.
- **410 Gone** — that calendar's cursor is cleared and a full re-pull runs;
  the fresh cursor from the resync is stored so later passes stay
  incremental.
- **Conflicts** — LWW keyed on the entity's `updated_at` vs the last
  successful pull (`lww_resolve`, `crates/core/src/policy.rs`); a pending
  local op plus a newer remote change stores both snapshots in
  `sync_conflicts`. Retention is 30 days (`CONFLICT_TTL_DAYS = 30`,
  `expires_at = created_at + 30d`); expired rows are hidden from the UI and
  purged by `prune_conflicts` (`expires_at <= now`).
- **Backoff** — ladder `[10, 30, 120, 600, 1800]` s, clamped at the last step; a server
  `Retry-After` (e.g. 429) wins over the ladder (`next_delay`). Poll every 180 s; pulls
  throttled to one per 15 s per app.

## Offline-first, no telemetry

With no network — or no signed-in account — the app runs on the demo dataset
below plus whatever local rows the store holds; edits queue in the outbox and
flush when connectivity returns. There is **no telemetry or analytics**; the only
outbound endpoints are Google's (authorize in the browser, `oauth2.googleapis.com`
token/revoke, `oauth2/v3/userinfo`, `calendar/v3`, `tasks/v1`).

## Demo dataset (what exists before sign-in)

Seeded once per store on first run (`src/data.rs`, `seed` in `src/main.rs`):

- **Accounts — 2**, fictional `*.gcalendar.local`: `acct-work` "Work"
  (primary), `acct-personal` "Personal".
- **Calendars — 6**, all `UTC`: `acct-work` — "Work" (primary), "Meetings",
  "Personal", "Holidays", "Local" (the only one with no `external_id`);
  `acct-personal` — "Fitness".
- **Events — 14**: today — Standup 09:00–09:15 (weekly MO–FR, attendee "Ana"),
  Algorithms lecture 10:00–11:30 (location + Google Meet link), Lunch with
  team 12:00–12:30, Gym session 17:30–18:30, and three overlapping cards —
  Project review 14:00–15:00, Sprint planning 14:15–14:45, Design sync
  14:30–15:30; tomorrow — Lab session 08:00–10:00, all-day Public holiday,
  all-day Assignment due; +2 days — Quiz 09:30–10:30, Morning run
  06:00–07:00; +6 days — Community meetup 19:00–20:00; +10 days — Midterm
  exam 09:00–12:00. Every event carries a 10-minute popup reminder.
- **Tasks — 5** in 2 lists: "Tasks" (`acct-work`): Read chapter 3, Submit lab
  report, Prepare slides; "Personal & fitness" (`acct-personal`): Run 3 km
  (open), Groceries (completed).
- **Conflicts — 1** (in-memory snapshot only, not written to the DB):
  `event:ev-standup`, local `"Standup (local)"` vs remote
  `"Standup (google)"`, `expires_at = now + 30d` (`demo_conflicts`).

## Known limitations

- **First-come loopback**: `wait_loopback` accepts the first connection on
  the ephemeral port and parses its request line; the listener stays open up
  to 5 minutes, during which any local process can connect. Mitigations: the
  single-use authorization code, the `state` check (mismatch aborts before
  anything is stored), and the RFC 8252 loopback rules above.
- **Single-process assumption**: one instance per store. The eframe binary
  has no single-instance guard (the Tauri shell enforces one via
  `tauri-plugin-single-instance`), and nothing stops two shells or two data
  folders from writing concurrently; SQLite WAL plus `busy_timeout=5000` is
  the only serialization.
- **Keyring unavailable → no usable account**: sign-in still upserts the
  account row and reports success, but `save_tokens` (`src/main.rs`) silently
  swallows keyring write failures. With no readable token, every sync pass
  skips that account (`load_tokens` → `None` → `continue` in `begin_sync`);
  there is no SQLite fallback for credentials.

## Reporting

Report security issues privately via the repository's GitHub Security
Advisories (linked from the README), not as public issues.
