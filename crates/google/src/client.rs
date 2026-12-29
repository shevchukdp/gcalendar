//! Async clients over reqwest + a trait so `gcalendar-sync` can be tested
//! against a fake Google (spec §7.4 integration layer).

use std::sync::{OnceLock, RwLock};

use serde::Deserialize;
use thiserror::Error;

use super::auth::OAuthTokens;
use super::dto::{GCalendarItem, GEvent, GTask, GTaskList, SendUpdates};

pub const CALENDAR_BASE: &str = "https://www.googleapis.com/calendar/v3";
pub const TASKS_BASE: &str = "https://tasks.googleapis.com/tasks/v1";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";

// ------------------------------------------------------ 0.23.0 network proxy

/// Process-wide HTTP proxy for every Google-bound client (0.23.0).
///
/// The app records it from the persisted `proxy_url` setting at startup and
/// whenever the user edits it in the settings drawer. Client construction
/// ([`http_client`]) reads it, so every `HttpGoogle` (sync, ACL, revoke) and
/// every bare OAuth client picks the route up without plumbing a parameter
/// through a dozen call sites. `None` (or empty/whitespace) = direct.
///
/// The value is stored raw; validation lives in [`proxy_url_valid`] (the
/// settings UI) and at construction ([`http_client`], which logs and falls
/// back to a direct connection on an unparseable URL) — a bad setting can
/// never break a client build.
static HTTP_PROXY: OnceLock<RwLock<Option<String>>> = OnceLock::new();

fn http_proxy_slot() -> &'static RwLock<Option<String>> {
    HTTP_PROXY.get_or_init(|| RwLock::new(None))
}

/// Records the process-wide proxy; `None` clears it (direct connection).
/// The value is stored raw — see the note above about validation.
pub fn set_http_proxy(proxy: Option<String>) {
    let slot = http_proxy_slot();
    *slot.write().unwrap_or_else(|e| e.into_inner()) = proxy;
}

/// The currently recorded proxy, if any.
pub fn http_proxy() -> Option<String> {
    http_proxy_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Whether `url` is a usable proxy setting: empty (meaning "clear", so a
/// direct connection) or an `http://` / `https://` URL reqwest can parse.
/// The `socks` feature is NOT enabled in this workspace, so `socks5://` is
/// rejected here rather than failing at request time.
pub fn proxy_url_valid(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return false;
    }
    reqwest::Proxy::all(url).is_ok()
}

/// Builds the shared reqwest client: rustls + the recorded proxy (when set
/// and parseable). An invalid proxy URL logs and falls back to a direct
/// connection — client construction must never fail on a setting.
pub fn http_client() -> reqwest::Client {
    let mut builder = reqwest::Client::builder().use_rustls_tls();
    if let Some(p) = http_proxy()
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        match reqwest::Proxy::all(p) {
            Ok(px) => builder = builder.proxy(px),
            Err(e) => eprintln!(
                "gcalendar: invalid proxy {p:?} ignored ({e}); using a direct connection"
            ),
        }
    }
    builder.build().expect("reqwest client")
}

/// Percent-encode a single URL path segment. Every byte outside
/// `[A-Za-z0-9.~_-]` becomes `%XX` (uppercase hex), so API ids that carry
/// `#`, `@`, spaces or slashes (e.g. the group calendar
/// `uk.UA#holiday@group.v.calendar.google.com`) survive `reqwest`'s URL
/// parsing — a raw `#` would be read as the start of a fragment.
/// Pure: no dependencies, no allocation beyond the result.
pub fn encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'~' | b'_' | b'-' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[derive(Debug, Error)]
pub enum GoogleError {
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("status {status}: {message}")]
    Api {
        status: u16,
        message: String,
        /// `Retry-After` in seconds when the API sent one (spec §5.6).
        retry_after: Option<u64>,
    },
    #[error("auth: {0}")]
    Auth(String),
    /// `invalid_grant` → the refresh token is dead; that account needs reauth
    /// and the other accounts keep working (spec §5.5).
    #[error("reauth: {0}")]
    Reauth(String),
    #[error("db: {0}")]
    Db(#[from] gcalendar_db::DbError),
}

impl GoogleError {
    /// Seconds to wait before the next attempt for this error.
    pub fn retry_in(&self) -> Option<u64> {
        match self {
            GoogleError::Api { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

/// Result of an incremental events pull.
#[derive(Debug, Clone)]
pub enum PullOutcome {
    Full { items: Vec<GEvent>, next_sync_token: Option<String> },
    Incremental { items: Vec<GEvent>, next_sync_token: Option<String> },
    /// 410 Gone (stale cursor) or 404 Not Found (calendar itself no longer
    /// exists on the remote) → clear the cursor and do a full resync
    /// (spec §5.6); if the resync also comes back gone, the calendar is
    /// dropped locally and the rest of the account keeps syncing.
    Gone,
}

pub trait GoogleApi: Send + Sync {
    fn calendar_list(
        &self,
        tokens: &OAuthTokens,
        sync_token: Option<&str>,
    ) -> impl std::future::Future<Output = Result<(Vec<GCalendarItem>, Option<String>), GoogleError>> + Send;

    fn events_list(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        sync_token: Option<&str>,
    ) -> impl std::future::Future<Output = Result<PullOutcome, GoogleError>> + Send;

    /// 0.35.0 (P35): calendar free/busy lookup — Google Calendar v3
    /// `POST /freeBusy` for one calendar over a window. Returns the busy
    /// intervals (start, end) parsed as UTC pairs; a calendar without a busy
    /// entry → empty vec. The default body keeps every existing test fake
    /// compiling unchanged (empty result).
    #[allow(clippy::type_complexity)]
    fn free_busy(
        &self,
        _tokens: &OAuthTokens,
        _calendar_id: &str,
        _time_min: chrono::DateTime<chrono::Utc>,
        _time_max: chrono::DateTime<chrono::Utc>,
    ) -> impl std::future::Future<
        Output = Result<
            Vec<(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)>,
            GoogleError,
        >,
    > + Send {
        async { Ok(Vec::new()) }
    }

    /// `PATCH`/`POST …/events` — create (`event_id = None`) or update
    /// (`event_id = Some`). `send_updates` carries the Google `sendUpdates`
    /// query param (B9); `None` omits it entirely (Google's own default
    /// applies). Insert callers pass `None` — the param is an update/delete
    /// concern in this engine.
    fn event_upsert(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        payload: serde_json::Value,
        event_id: Option<&str>,
        send_updates: Option<SendUpdates>,
    ) -> impl std::future::Future<Output = Result<GEvent, GoogleError>> + Send;

    /// `DELETE …/events/{id}` with the same `sendUpdates` choice (B9).
    fn event_delete(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        event_id: &str,
        send_updates: Option<SendUpdates>,
    ) -> impl std::future::Future<Output = Result<(), GoogleError>> + Send;

    /// events.move between calendars of the same account.
    fn event_move(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        event_id: &str,
        destination: &str,
    ) -> impl std::future::Future<Output = Result<GEvent, GoogleError>> + Send;

    /// `PATCH /calendars/{calendarId}` — mutable calendar fields, used by the
    /// per-calendar default-reminders push (B8). `payload` carries only the
    /// changed fields (`defaultReminders` / `allDayDefaultReminders` as
    /// `[{method, minutes}]`). `etag`, when present, is sent as a conditional
    /// `If-Match` header (412 on conflict). The response body is ignored —
    /// the next calendarList pull re-stores the authoritative values.
    fn calendar_patch(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        payload: serde_json::Value,
        etag: Option<&str>,
    ) -> impl std::future::Future<Output = Result<(), GoogleError>> + Send;

    fn task_lists(
        &self,
        tokens: &OAuthTokens,
    ) -> impl std::future::Future<Output = Result<Vec<GTaskList>, GoogleError>> + Send;

    fn tasks(
        &self,
        tokens: &OAuthTokens,
        task_list_id: &str,
    ) -> impl std::future::Future<Output = Result<Vec<GTask>, GoogleError>> + Send;

    fn task_upsert(
        &self,
        tokens: &OAuthTokens,
        task_list_id: &str,
        payload: serde_json::Value,
        task_id: Option<&str>,
    ) -> impl std::future::Future<Output = Result<GTask, GoogleError>> + Send;

    /// 0.37.0: Google Tasks `DELETE /lists/{taskListId}/tasks/{taskId}`.
    /// The default body keeps every existing test fake compiling unchanged.
    fn task_delete(
        &self,
        _tokens: &OAuthTokens,
        _task_list_id: &str,
        _task_id: &str,
    ) -> impl std::future::Future<Output = Result<(), GoogleError>> + Send {
        async { Ok(()) }
    }

    fn refresh(
        &self,
        client_id: &str,
        client_secret: &str,
        refresh_token: &str,
    ) -> impl std::future::Future<Output = Result<OAuthTokens, GoogleError>> + Send;

    /// Revokes a refresh token at Google (spec §5.5 account removal).
    fn revoke(
        &self,
        refresh_token: &str,
    ) -> impl std::future::Future<Output = Result<(), GoogleError>> + Send;
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: i64,
    #[serde(default)]
    refresh_token: Option<String>,
}

pub struct HttpGoogle {
    // `pub(crate)`: the sibling `acl` module (calendar sharing, roadmap 0.3)
    // builds its requests on the same client/bases. No external API change.
    pub(crate) http: reqwest::Client,
    pub(crate) calendar: String,
    tasks: String,
    token: String,
    revoke: String,
}

impl HttpGoogle {
    /// The production client: rustls + the process-wide proxy setting (see
    /// [`http_client`]). Every production construction site (sync tick, ACL
    /// jobs, revoke) goes through here, so the proxy applies everywhere
    /// without a parameter.
    pub fn new() -> Self {
        Self {
            http: http_client(),
            calendar: CALENDAR_BASE.into(),
            tasks: TASKS_BASE.into(),
            token: TOKEN_URL.into(),
            revoke: REVOKE_URL.into(),
        }
    }

    /// Point at other bases (e.g. a local mock Google) — used by the HTTP E2E
    /// tests; behaviour is identical, only the URLs change. Deliberately
    /// keeps a plain direct client: E2E tests talk to a local mock and must
    /// never route through the user's proxy setting.
    pub fn with_bases(calendar: &str, tasks: &str, token: &str, revoke: &str) -> Self {
        Self {
            http: reqwest::Client::builder()
                .use_rustls_tls()
                .build()
                .expect("reqwest client"),
            calendar: calendar.into(),
            tasks: tasks.into(),
            token: token.into(),
            revoke: revoke.into(),
        }
    }

    pub(crate) fn bearer(&self, req: reqwest::RequestBuilder, t: &OAuthTokens) -> reqwest::RequestBuilder {
        req.bearer_auth(&t.access_token)
    }

    /// Derive the [`GoogleError::Api`] message for a non-success response
    /// body. A JSON body carrying the standard `error` field keeps the
    /// existing extraction semantics; everything else — a non-JSON body
    /// (proxy/CDN HTML pages) or JSON without an `error` key — becomes a
    /// bounded raw snippet (first 120 lossy-UTF-8 chars, trimmed) so the
    /// failure is diagnosable instead of the opaque literal `"error"`.
    fn error_message_from_body(body: &[u8]) -> String {
        match serde_json::from_slice::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v.get("error").cloned())
        {
            Some(e) => match e {
                serde_json::Value::Object(_) => e
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("error")
                    .to_string(),
                serde_json::Value::String(s) => s.clone(),
                _ => "error".to_string(),
            },
            None => {
                let snippet: String = String::from_utf8_lossy(body).chars().take(120).collect();
                let trimmed = snippet.trim();
                // An HTML error page almost never comes from Google's APIs —
                // it is a proxy or middlebox answering in our place (0.18.0:
                // name that suspicion in the message so the status line is
                // actionable in the field).
                let looks_like_html =
                    trimmed.starts_with('<') || trimmed.to_ascii_lowercase().contains("<html");
                if looks_like_html {
                    format!(
                        "unparseable response ({} bytes): {} — non-JSON body: possibly a proxy or middlebox (set a proxy address in Settings → Network proxy)",
                        body.len(),
                        trimmed
                    )
                } else {
                    format!("unparseable response ({} bytes): {}", body.len(), trimmed)
                }
            }
        }
    }

    pub(crate) async fn check(resp: reqwest::Response) -> Result<reqwest::Response, GoogleError> {
        let status = resp.status();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        let code = status.as_u16();
        if code == 410 {
            return Err(GoogleError::Api { status: 410, message: "gone".into(), retry_after });
        }
        if !status.is_success() {
            let body = match resp.bytes().await {
                Ok(b) => b,
                Err(e) => return Err(GoogleError::Http(e)),
            };
            let msg = Self::error_message_from_body(&body);
            return Err(GoogleError::Api { status: code, message: msg, retry_after });
        }
        Ok(resp)
    }
}

impl Default for HttpGoogle {
    fn default() -> Self {
        Self::new()
    }
}

impl GoogleApi for HttpGoogle {
    async fn calendar_list(
        &self,
        tokens: &OAuthTokens,
        sync_token: Option<&str>,
    ) -> Result<(Vec<GCalendarItem>, Option<String>), GoogleError> {
        let mut req = self
            .http
            .get(format!("{}/users/me/calendarList", self.calendar))
            .query(&[("maxResults", "250")]);
        if let Some(t) = sync_token {
            req = req.query(&[("syncToken", t)]);
        }
        let resp = Self::check(self.bearer(req, tokens).send().await?).await?;
        let body: serde_json::Value = resp.json().await?;
        let items: Vec<GCalendarItem> =
            serde_json::from_value(body.get("items").cloned().unwrap_or(serde_json::json!([])))
                .unwrap_or_default();
        Ok((items, body.get("nextSyncToken").and_then(|v| v.as_str()).map(str::to_string)))
    }

    async fn events_list(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        sync_token: Option<&str>,
    ) -> Result<PullOutcome, GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let mut req = self
            .http
            .get(format!("{}/calendars/{cal}/events", self.calendar))
            .query(&[("maxResults", "250"), ("singleEvents", "false")]);
        let incremental = sync_token.is_some();
        if let Some(t) = sync_token {
            req = req.query(&[("syncToken", t)]);
        }
        let resp = match self.bearer(req, tokens).send().await {
            Ok(r) => r,
            Err(e) => return Err(GoogleError::Http(e)),
        };
        let status = resp.status().as_u16();
        if status == 410 || status == 404 {
            // 410: stale cursor → full resync (spec §5.6). 404: the calendar
            // itself is gone on the remote (a suspended/deleted shared
            // calendar, or a local row whose insert never landed) — same
            // "resync without a cursor" path decides what to do next.
            return Ok(PullOutcome::Gone);
        }
        let resp = Self::check(resp).await?;
        let body: serde_json::Value = resp.json().await?;
        let items: Vec<GEvent> =
            serde_json::from_value(body.get("items").cloned().unwrap_or(serde_json::json!([])))
                .unwrap_or_default();
        let next = body.get("nextSyncToken").and_then(|v| v.as_str()).map(str::to_string);
        Ok(if incremental {
            PullOutcome::Incremental { items, next_sync_token: next }
        } else {
            PullOutcome::Full { items, next_sync_token: next }
        })
    }

    /// 0.35.0 (P35): `POST /freeBusy` — the body carries the calendar id (so
    /// no path encoding needed); the response's `calendars[<id>].busy`
    /// entries are RFC3339 start/end pairs parsed as UTC. Missing entries /
    /// unparseable rows are skipped silently (empty vec); HTTP/auth errors
    /// flow through `Self::check` exactly like the other calls.
    async fn free_busy(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        time_min: chrono::DateTime<chrono::Utc>,
        time_max: chrono::DateTime<chrono::Utc>,
    ) -> Result<
        Vec<(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)>,
        GoogleError,
    > {
        let req = self.http.post(format!("{}/freeBusy", self.calendar)).json(
            &serde_json::json!({
                "timeMin": time_min.to_rfc3339(),
                "timeMax": time_max.to_rfc3339(),
                "items": [{ "id": calendar_id }],
            }),
        );
        let resp = Self::check(self.bearer(req, tokens).send().await?).await?;
        let body: serde_json::Value = resp.json().await?;
        let mut out = Vec::new();
        if let Some(busy) = body
            .get("calendars")
            .and_then(|c| c.get(calendar_id))
            .and_then(|c| c.get("busy"))
            .and_then(|b| b.as_array())
        {
            for b in busy {
                let s = b
                    .get("start")
                    .and_then(|v| v.as_str())
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&chrono::Utc));
                let e = b
                    .get("end")
                    .and_then(|v| v.as_str())
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&chrono::Utc));
                if let (Some(s), Some(e)) = (s, e) {
                    out.push((s, e));
                }
            }
        }
        Ok(out)
    }

    async fn event_upsert(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        payload: serde_json::Value,
        event_id: Option<&str>,
        send_updates: Option<SendUpdates>,
    ) -> Result<GEvent, GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let req = match event_id {
            Some(id) => {
                let ev = encode_path_segment(id);
                self.http.patch(format!("{}/calendars/{cal}/events/{ev}", self.calendar))
            }
            None => self.http.post(format!("{}/calendars/{cal}/events", self.calendar)),
        };
        let mut req = req.json(&payload);
        if let Some(su) = send_updates {
            req = req.query(&[("sendUpdates", su.wire())]);
        }
        let resp = Self::check(self.bearer(req, tokens).send().await?).await?;
        Ok(resp.json().await?)
    }

    async fn event_delete(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        event_id: &str,
        send_updates: Option<SendUpdates>,
    ) -> Result<(), GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let ev = encode_path_segment(event_id);
        let mut req = self
            .http
            .delete(format!("{}/calendars/{cal}/events/{ev}", self.calendar));
        if let Some(su) = send_updates {
            req = req.query(&[("sendUpdates", su.wire())]);
        }
        Self::check(self.bearer(req, tokens).send().await?).await?;
        Ok(())
    }

    async fn event_move(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        event_id: &str,
        destination: &str,
    ) -> Result<GEvent, GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let ev = encode_path_segment(event_id);
        let req = self
            .http
            .post(format!(
                "{}/calendars/{cal}/events/{ev}/move",
                self.calendar
            ))
            .query(&[("destination", destination)]);
        let resp = Self::check(self.bearer(req, tokens).send().await?).await?;
        Ok(resp.json().await?)
    }

    async fn calendar_patch(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        payload: serde_json::Value,
        etag: Option<&str>,
    ) -> Result<(), GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let mut req = self
            .http
            .patch(format!("{}/calendars/{cal}", self.calendar))
            .json(&payload);
        if let Some(tag) = etag {
            req = req.header("If-Match", tag);
        }
        let resp = Self::check(self.bearer(req, tokens).send().await?).await?;
        let _ = resp;
        Ok(())
    }

    async fn task_lists(
        &self,
        tokens: &OAuthTokens,
    ) -> Result<Vec<GTaskList>, GoogleError> {
        let resp = Self::check(
            self.bearer(self.http.get(format!("{}/users/@me/lists", self.tasks)), tokens)
                .send()
                .await?,
        )
        .await?;
        let body: serde_json::Value = resp.json().await?;
        Ok(serde_json::from_value(
            body.get("items").cloned().unwrap_or(serde_json::json!([])),
        )
        .unwrap_or_default())
    }

    async fn tasks(
        &self,
        tokens: &OAuthTokens,
        task_list_id: &str,
    ) -> Result<Vec<GTask>, GoogleError> {
        let list = encode_path_segment(task_list_id);
        let resp = Self::check(
            self.bearer(
                self.http.get(format!("{}/lists/{list}/tasks", self.tasks)),
                tokens,
            )
            .send()
            .await?,
        )
        .await?;
        let body: serde_json::Value = resp.json().await?;
        Ok(serde_json::from_value(
            body.get("items").cloned().unwrap_or(serde_json::json!([])),
        )
        .unwrap_or_default())
    }

    async fn task_upsert(
        &self,
        tokens: &OAuthTokens,
        task_list_id: &str,
        payload: serde_json::Value,
        task_id: Option<&str>,
    ) -> Result<GTask, GoogleError> {
        let list = encode_path_segment(task_list_id);
        let req = match task_id {
            Some(id) => {
                let tid = encode_path_segment(id);
                self.http.patch(format!("{}/lists/{list}/tasks/{tid}", self.tasks))
            }
            None => self.http.post(format!("{}/lists/{list}/tasks", self.tasks)),
        };
        let resp = Self::check(self.bearer(req.json(&payload), tokens).send().await?).await?;
        Ok(resp.json().await?)
    }

    async fn task_delete(
        &self,
        tokens: &OAuthTokens,
        task_list_id: &str,
        task_id: &str,
    ) -> Result<(), GoogleError> {
        let list = encode_path_segment(task_list_id);
        let tid = encode_path_segment(task_id);
        let req = self
            .http
            .delete(format!("{}/lists/{list}/tasks/{tid}", self.tasks));
        Self::check(self.bearer(req, tokens).send().await?).await?;
        Ok(())
    }

    async fn refresh(
        &self,
        client_id: &str,
        client_secret: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokens, GoogleError> {
        let resp = self
            .http
            .post(&self.token)
            .form(&[
                ("client_id", client_id),
                ("client_secret", client_secret),
                ("refresh_token", refresh_token),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        let body = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => return Err(GoogleError::Http(e)),
        };
        if status != 200 {
            let msg = Self::error_message_from_body(&body);
            return Err(if msg == "invalid_grant" {
                GoogleError::Reauth(msg)
            } else {
                GoogleError::Api { status, message: msg, retry_after }
            });
        }
        let tr: TokenResponse =
            serde_json::from_slice(&body).map_err(|e| GoogleError::Auth(e.to_string()))?;
        Ok(OAuthTokens {
            access_token: tr.access_token,
            refresh_token: tr.refresh_token,
            expires_at: chrono::Utc::now().timestamp() + tr.expires_in,
        })
    }

    async fn revoke(&self, refresh_token: &str) -> Result<(), GoogleError> {
        let resp = self
            .http
            .post(&self.revoke)
            .query(&[("token", refresh_token)])
            .send()
            .await?;
        Self::check(resp).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_outcome_variants() {
        let o = PullOutcome::Gone;
        matches!(o, PullOutcome::Gone);
    }

    #[test]
    fn token_response_deser() {
        let tr: TokenResponse =
            serde_json::from_str(r#"{"access_token":"a","expires_in":3599,"refresh_token":"r"}"#)
                .unwrap();
        assert_eq!(tr.access_token, "a");
        assert_eq!(tr.expires_in, 3599);
    }

    #[test]
    fn encode_path_segment_encodes_special_calendar_ids() {
        // a group/holiday calendar id carries `#` and `@` — a raw `#` would
        // be parsed as the start of a URL fragment
        assert_eq!(
            encode_path_segment("uk.UA#holiday@group.v.calendar.google.com"),
            "uk.UA%23holiday%40group.v.calendar.google.com"
        );
    }

    #[test]
    fn encode_path_segment_leaves_safe_segments_untouched() {
        assert_eq!(encode_path_segment("primary"), "primary");
        assert_eq!(encode_path_segment("a.b-c~d"), "a.b-c~d");
        assert_eq!(encode_path_segment(""), "");
    }

    #[test]
    fn encode_path_segment_uppercase_hex_for_space_colon_slash() {
        assert_eq!(encode_path_segment("a b"), "a%20b");
        assert_eq!(encode_path_segment("user:x"), "user%3Ax");
        assert_eq!(encode_path_segment("ev/1"), "ev%2F1");
    }

    // ---- 0.23.0 network proxy ----

    #[test]
    fn proxy_url_valid_accepts_empty_http_https_and_rejects_the_rest() {
        // Empty (and whitespace-only) means "clear" → a direct connection.
        assert!(proxy_url_valid(""));
        assert!(proxy_url_valid("   "));
        // HTTP(S) CONNECT proxies are the supported shape (the workspace
        // builds reqwest without the `socks` feature).
        assert!(proxy_url_valid("http://127.0.0.1:3128"));
        assert!(proxy_url_valid("https://proxy.example:8443"));
        assert!(proxy_url_valid("http://user:pass@127.0.0.1:3128"));
        // The scheme check is case-insensitive (the URL crate lowercases it
        // during parse, so `Proxy::all` accepts it too).
        assert!(proxy_url_valid("HTTP://127.0.0.1:3128"));
        // Everything else is rejected up front rather than failing at
        // request time.
        assert!(!proxy_url_valid("socks5://127.0.0.1:1080"));
        // The prefix matches but there is no host — `Proxy::all` rejects
        // it, so the gate does too (rather than accepting a value that
        // would only fail at request time).
        assert!(!proxy_url_valid("http://"));
        assert!(!proxy_url_valid("ftp://127.0.0.1"));
        assert!(!proxy_url_valid("127.0.0.1:3128")); // no scheme
        assert!(!proxy_url_valid("not a url"));
    }

    #[test]
    fn http_proxy_global_roundtrip_and_client_builds() {
        // The setter stores raw values (validation is the UI's job)…
        set_http_proxy(Some("not-a-valid-url".into()));
        assert_eq!(http_proxy().as_deref(), Some("not-a-valid-url"));
        // …and an invalid value degrades to a direct connection at build
        // time instead of panicking. Deliberately using an INVALID value
        // keeps this test harmless for the HTTP E2E tests running on
        // sibling threads: a client built while it is set still talks
        // direct, so no mock-server test can observe a routed request.
        drop(http_client());
        // A valid URL builds too — reqwest validates the proxy at build
        // time only; no connection is made here.
        set_http_proxy(Some("http://127.0.0.1:9".into()));
        assert_eq!(http_proxy().as_deref(), Some("http://127.0.0.1:9"));
        drop(http_client());
        // Clearing returns to the direct default.
        set_http_proxy(None);
        assert_eq!(http_proxy(), None);
    }
}
