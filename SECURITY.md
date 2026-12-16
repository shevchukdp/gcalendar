# Security Policy

## Supported versions

Security fixes are provided for the current release line:

| Version | Supported |
| --- | --- |
| 0.1.x | ✅ |
| < 0.1 | ❌ |

## Reporting a vulnerability

Please **do not open a public issue** for security vulnerabilities. Report them
privately through GitHub Security Advisories:

<https://github.com/shevchukdp/gcalendar/security/advisories/new>

Include a description of the issue, steps to reproduce, affected version, and
the potential impact. We will acknowledge the report and follow up privately;
please give us a reasonable window to address it before any public disclosure.

## Scope

The following are considered part of gcalendar's security posture:

- **OAuth tokens are stored only in the OS keyring** under the service
  `com.gcalendar.desktop` (key shape `account:<account_id>/oauth_tokens`).
  They are never written to SQLite, logs, error messages, or screenshots.
- **Authorization uses OAuth 2.0 Authorization Code + PKCE (S256)** with
  `state` validation and an ephemeral `127.0.0.1` loopback redirect
  (RFC 8252). No redirect is sent to a remote listener.
- **Network traffic uses HTTPS via rustls** (`reqwest` with the `rustls-tls`
  feature); no plaintext HTTP is used for API calls.
- **The local SQLite store** lives at `%LOCALAPPDATA%\gcalendar` on Windows.
  Access to that profile directory is assumed to be protected by the OS.
- **No telemetry.** gcalendar does not phone home or send usage data.

## Out of scope

- Issues in Google's own services (Google Calendar, Google Tasks, Google
  OAuth infrastructure) — report those to Google.
- OAuth client credentials (`GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET`) that
  users supply for their own installation; handling and protection of those is
  the user's responsibility. Desktop loopback apps may use a public client
  with no secret.
- Vulnerabilities that require an attacker to already have local access to the
  user's account or OS keyring.

## Response expectations

Reports are handled on a **best-effort basis; there is no formal SLA**. We will
try to acknowledge and triage in a timely manner, but timing depends on
volunteer availability.

## Credit

Reporters who responsibly disclose a confirmed issue may be credited in the
advisory and the changelog, unless they prefer to remain anonymous. Please
tell us how you would like to be credited.
