# Live OAuth: client setup, local runbook, smoke test

How to create a Google OAuth client for gcalendar, run a real sign-in, and
run the opt-in live smoke test. No middleware: the app talks to Google
directly with **your** client — no shared client, no hosted server.

## Creating the OAuth client

1. [Google Cloud Console](https://console.cloud.google.com/) → create (or
   select) a project.
2. Enable **Google Calendar API** and **Google Tasks API**.
3. **APIs & Services → OAuth consent screen**: External is fine; while the
   app is in *Testing* you must add each Google account that will sign in as
   a test user.
4. **APIs & Services → Credentials → Create credentials → OAuth client ID**,
   application type **Desktop app**.
5. Under *Authorized redirect URIs* register exactly:

   ```
   http://localhost
   ```

   **portless** — no port, no path. At login time the app binds an ephemeral
   port (`127.0.0.1:0`) and requests the redirect to
   `http://localhost:<port>`; RFC 8252 allows loopback clients to register
   the portless URI and use any port. Do **not** register a fixed
   `http://localhost:PORT` — the port changes on every login.
6. Copy the client ID (and the client secret, if the client has one).

### Corporate / Workspace accounts

Corporate Google Workspace accounts (government, education or enterprise
domains) can get Google's **"Access blocked"** page with `access_denied`: the
OAuth consent screen is in *Testing* (unverified) and the account is not a
registered test user, and on Workspace domains the organization admin may also
block unverified apps. Fix it on the console side:

1. **Add a test user** — APIs & Services → OAuth consent screen → Authorized
   users: add the signed-in account while the publishing status is *Testing*.
2. **Allow the app for the organization** — ask the organization admin to
   allow the app (unverified apps setting), or set the consent screen to
   *Internal* (Workspace users sign in without verification).
3. **Complete Google verification** — for External apps used beyond your
   organization.

Which consent screen is in play: the `client_id` you entered in the wizard (or
exported as `GOOGLE_CLIENT_ID`) belongs to its Google Cloud project, so that
project's consent screen applies. With no client configured the app falls back
to the built-in placeholder client (`GCAL_CLIENT_ID`) documented in the README.
Retry sign-in after changing the console settings.

## Local runbook

From the `app/` folder, in the same PowerShell session that launches the
binary:

```powershell
$env:GOOGLE_CLIENT_ID     = "<client-id>"
$env:GOOGLE_CLIENT_SECRET = "<client-secret>"   # may be empty for a public client
cargo run --release          # or run target\release\gcalendar.exe
```

`src/main.rs::client_creds` reads both variables; a missing/placeholder
client ID makes **Add account** report `sign-in needs GOOGLE_CLIENT_ID /
GOOGLE_CLIENT_SECRET in the environment` and the app keeps running on the
demo snapshot.

1. Click **Add account** in the sidebar. The default browser opens Google's
   consent page (scopes: Calendar, Tasks, `userinfo.email`,
   `userinfo.profile`; `access_type=offline`).
2. Complete sign-in and consent. The browser redirects to
   `http://localhost:<port>` — the ephemeral loopback port the app just
   bound — and shows a plain `ok`.
3. What happens next, in order
   (`src/main.rs::start_login`): the callback's `state` is validated → the
   code is exchanged **once** for tokens (PKCE S256, verifier + same
   `localhost` redirect URI) → the profile is read from
   `googleapis.com/oauth2/v3/userinfo` → the account row is upserted into
   SQLite (by email; the first account becomes primary) → the tokens are
   written to the OS keyring under service `com.gcalendar.desktop`, key
   `account:<account_id>/oauth_tokens`. The status line shows
   `signed in <email>`.
4. The next sync (immediate or the 180 s poll) pulls calendars, events and
   tasks for that account. Add more accounts by repeating **Add account**.

## Live smoke test

`crates/google/tests/live_smoke.rs` exercises the real endpoints **without**
an interactive sign-in — it only verifies error classification: a bogus
bearer on `calendarList` must map to `Api(401)` (the sync engine's
refresh-once trigger), a bogus client at the token endpoint to `Api(400/401)`,
and a real client with a bogus refresh token to `Reauth("invalid_grant")`
(the per-account reauth state).

```powershell
$env:GCAL_LIVE = "1"
$env:GOOGLE_CLIENT_ID     = "<client-id>"
$env:GOOGLE_CLIENT_SECRET = "<client-secret>"
cargo test -p gcalendar-google --test live_smoke -- --nocapture
```

Without `GCAL_LIVE=1` the test prints `skipped` and passes; the third case
skips on its own when the two credential variables are unset.

**CI**: an opt-in workflow, `.github/workflows/live-smoke.yml`, is gated on
the repository variable `GCAL_LIVE` being `1` and consumes the
`GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` repository secrets, running the
same command on `windows-latest`. Until that variable is set, the workflow
skips, so normal PRs never hit Google.

## Troubleshooting

| Symptom | Cause | Fix |
| --- | --- | --- |
| `token exchange failed: invalid_client` (400/403) | Client ID/secret pair is not a valid **Desktop** client (typo, wrong project, or a web client) | Regenerate or copy the desktop client credentials; re-export both variables and **restart** the app |
| `access_denied` on the consent page (incl. corporate / Workspace accounts) | Account missing from *Testing* test users, consent screen incomplete, or user clicked *Cancel*; corporate/Workspace accounts also hit the *Testing* / unverified-app block or an organization admin policy | Add the account as a test user (Google Cloud Console → APIs & Services → OAuth consent screen → Authorized users), ask the organization admin to allow the app (unverified apps), or set the consent screen to *Internal* / complete Google verification; then sign in again |
| Status/account stuck in **reauth** after a refresh failure | `invalid_grant` — the refresh token was revoked or expired | Sign that account in again (**Add account** with the same Google address upserts the row); the other accounts keep syncing |
| `sign-in timed out or was cancelled` / no redirect ever arrives | Firewall or security software blocking the app on `127.0.0.1`, or the consent tab left open past the window (5 min eframe / 120 s Tauri) | Allow the app's loopback inbound in the firewall, complete consent within the window, retry |
| `state mismatch (expected …, got …)` | A stale browser tab redirected later, or a concurrent login raced the same port | Close extra tabs of the app, click **Add account** again (state is random per login) |
| `token exchange failed: …` naming the redirect | Authorized redirect URI registered with a fixed port instead of the portless `http://localhost` | Register `http://localhost` (no port) as above |
