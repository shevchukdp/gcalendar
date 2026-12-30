use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::models::{
    normalize_transparency, normalize_visibility, resolve_calendar_color, AccessRole, Attendee,
    CalendarRecord, EventRecord, EventStatus, Provenance, ReminderMethod, ReminderRule,
    RsvpStatus, SendUpdates,
};
use crate::recurrence::expander::canonical_start_key;
use crate::recurrence::extract_meeting_url;

pub const GOOGLE_CALENDAR_API_BASE: &str = "https://www.googleapis.com/calendar/v3";

#[derive(Debug, Clone)]
pub enum ApiError {
    Unauthorized(String),
    Gone(String),
    Conflict { status: u16, body: String },
    Retryable { status: u16, body: String, retry_after: Option<u64> },
    Client { status: u16, body: String },
    Network(String),
    Parse(String),
}

impl ApiError {
    /// Seconds the server asked us to wait via `Retry-After` (Cluster N).
    pub fn retry_in(&self) -> Option<u64> {
        match self {
            Self::Retryable { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized(m) => write!(f, "Unauthorized: {m}"),
            Self::Gone(m) => write!(f, "Gone (410): {m}"),
            Self::Conflict { status, body } => write!(f, "Conflict ({status}): {body}"),
            Self::Retryable { status, body, retry_after } => match retry_after {
                Some(secs) => write!(f, "Retryable ({status}): {body} (retry after {secs}s)"),
                None => write!(f, "Retryable ({status}): {body}"),
            },
            Self::Client { status, body } => write!(f, "Client error ({status}): {body}"),
            Self::Network(m) => write!(f, "Network: {m}"),
            Self::Parse(m) => write!(f, "Parse: {m}"),
        }
    }
}

/// Parse the `Retry-After` response header (delta-seconds). Invalid or
/// negative values are ignored; an HTTP-date header is left as `None`.
pub(crate) fn retry_after_seconds(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

/// Extract the Google API `error` message when the body is JSON; otherwise
/// return a bounded raw snippet (first 120 chars, trimmed). HTML bodies almost
/// never come from Google's APIs — they are a proxy or middlebox answering in
/// our place, so the diagnostic names that suspicion and points at Settings.
pub(crate) fn error_message_from_body(body: &str) -> String {
    match serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("error").cloned())
    {
        Some(e) => match e {
            Value::Object(_) => e
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("error")
                .to_string(),
            Value::String(s) => s,
            _ => "error".to_string(),
        },
        None => diagnostic_body(body),
    }
}

pub(crate) fn diagnostic_body(body: &str) -> String {
    let snippet: String = body.chars().take(120).collect();
    let trimmed = snippet.trim();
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

pub(crate) fn parse_json_body<T: DeserializeOwned>(body: &str) -> Result<T, ApiError> {
    serde_json::from_str(body)
        .map_err(|e| ApiError::Parse(format!("{} ({e})", diagnostic_body(body))))
}

#[cfg(test)]
pub(crate) fn classify_http_status(status: reqwest::StatusCode, body: String) -> ApiError {
    classify_http_status_with_retry_after(status, body, None)
}

pub(crate) fn classify_http_status_with_retry_after(
    status: reqwest::StatusCode,
    body: String,
    retry_after: Option<u64>,
) -> ApiError {
    let code = status.as_u16();
    match code {
        401 => ApiError::Unauthorized(error_message_from_body(&body)),
        409 | 412 => ApiError::Conflict { status: code, body },
        410 => ApiError::Gone(error_message_from_body(&body)),
        429 | 500..=599 => ApiError::Retryable {
            status: code,
            body: error_message_from_body(&body),
            retry_after,
        },
        _ => ApiError::Client {
            status: code,
            body: error_message_from_body(&body),
        },
    }
}

#[derive(Debug, Clone)]
pub struct EventSyncPage {
    pub events: Vec<EventRecord>,
    pub next_sync_token: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleCalendarListResponse {
    #[serde(default)]
    items: Vec<GoogleCalendarEntry>,
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleCalendarEntry {
    id: String,
    summary: Option<String>,
    summary_override: Option<String>,
    description: Option<String>,
    time_zone: Option<String>,
    color_id: Option<String>,
    background_color: Option<String>,
    foreground_color: Option<String>,
    access_role: Option<String>,
    primary: Option<bool>,
    deleted: Option<bool>,
    etag: Option<String>,
    #[serde(default)]
    default_reminders: Vec<GoogleReminderDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleReminderDto {
    pub method: String,
    pub minutes: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleEventsListResponse {
    #[serde(default)]
    items: Vec<Value>,
    next_page_token: Option<String>,
    next_sync_token: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct CalendarListPatch {
    pub summary_override: Option<String>,
    pub color_id: Option<String>,
    pub background_color: Option<String>,
    pub foreground_color: Option<String>,
    pub default_reminders: Option<Vec<ReminderRule>>,
}

fn parse_google_calendar_entry(
    entry: GoogleCalendarEntry,
    default_role: AccessRole,
    now_iso: String,
) -> CalendarRecord {
    let is_primary = entry.primary.unwrap_or(false);
    let default_reminders = entry
        .default_reminders
        .into_iter()
        .filter_map(|r| match r.method.as_str() {
            "popup" => Some(ReminderRule {
                method: ReminderMethod::Popup,
                minutes: r.minutes,
            }),
            "email" => Some(ReminderRule {
                method: ReminderMethod::Email,
                minutes: r.minutes,
            }),
            _ => None,
        })
        .collect();

    let (color_id, background_color, foreground_color) =
        if entry.color_id.is_some() || entry.background_color.is_some() {
            resolve_calendar_color(
                entry.color_id.as_deref(),
                entry.background_color.as_deref(),
                entry.foreground_color.as_deref(),
            )
        } else {
            (
                None,
                "#1A73E8".to_string(),
                entry.foreground_color.unwrap_or_else(|| "#FFFFFF".to_string()),
            )
        };

    CalendarRecord {
        id: entry.id,
        summary: entry
            .summary_override
            .or(entry.summary)
            .unwrap_or_else(|| "Calendar".to_string()),
        description: entry.description.unwrap_or_default(),
        time_zone: entry.time_zone.unwrap_or_else(|| "UTC".to_string()),
        color_id,
        background_color,
        foreground_color,
        access_role: entry
            .access_role
            .as_deref()
            .map(AccessRole::from_db)
            .unwrap_or(default_role),
        is_primary,
        is_selected: is_primary,
        default_reminders,
        all_day_default_reminders: Vec::new(),
        provenance: Provenance::Google,
        has_sync_token: false,
        updated_at: now_iso,
        sync_token: None,
        etag: entry.etag,
        deleted_at: None,
    }
}

#[derive(Clone)]
pub struct CalendarApiClient {
    http: reqwest::Client,
    base_url: String,
}

impl CalendarApiClient {
    pub fn new(http: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    pub async fn list_calendar_list(
        &self,
        access_token: &str,
    ) -> Result<Vec<CalendarRecord>, ApiError> {
        let mut all = Vec::new();
        let mut page_token: Option<String> = None;

        loop {
            let mut url = url::Url::parse(&format!("{}/users/me/calendarList", self.base_url))
                .map_err(|e| ApiError::Parse(e.to_string()))?;
            {
                let mut qp = url.query_pairs_mut();
                qp.append_pair("maxResults", "250");
                if let Some(pt) = &page_token {
                    qp.append_pair("pageToken", pt);
                }
            }

            let resp = self
                .http
                .get(url)
                .bearer_auth(access_token)
                .send()
                .await
                .map_err(|e| ApiError::Network(e.to_string()))?;
            let status = resp.status();
            let retry_after = retry_after_seconds(resp.headers());
            let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
            if !status.is_success() {
                return Err(classify_http_status_with_retry_after(status, body, retry_after));
            }

            let parsed: GoogleCalendarListResponse =
                parse_json_body(&body)?;
            let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

            for entry in parsed.items {
                if entry.deleted == Some(true) {
                    continue;
                }
                all.push(parse_google_calendar_entry(
                    entry,
                    AccessRole::Reader,
                    now_iso.clone(),
                ));
            }

            match parsed.next_page_token {
                Some(pt) if !pt.is_empty() => page_token = Some(pt),
                _ => break,
            }
        }

        Ok(all)
    }

    /// POST `/freeBusy` for one calendar — returns the busy RFC3339 pairs
    /// inside `[time_min, time_max]` parsed as UTC. Missing calendars /
    /// unparseable entries are skipped silently; HTTP/auth failures flow
    /// through the same status classification as the other calls.
    pub async fn free_busy(
        &self,
        access_token: &str,
        calendar_id: &str,
        time_min: DateTime<Utc>,
        time_max: DateTime<Utc>,
    ) -> Result<Vec<(DateTime<Utc>, DateTime<Utc>)>, ApiError> {
        let url = format!("{}/freeBusy", self.base_url);
        let body = json!({
            "timeMin": time_min.to_rfc3339(),
            "timeMax": time_max.to_rfc3339(),
            "items": [{ "id": calendar_id }],
        });
        let resp = self
            .http
            .post(&url)
            .bearer_auth(access_token)
            .json(&body)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let text = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, text, retry_after));
        }
        let parsed: Value = parse_json_body(&text)?;
        let mut out = Vec::new();
        if let Some(busy) = parsed
            .get("calendars")
            .and_then(|c| c.get(calendar_id))
            .and_then(|c| c.get("busy"))
            .and_then(|b| b.as_array())
        {
            for item in busy {
                let start = item
                    .get("start")
                    .and_then(|v| v.as_str())
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&Utc));
                let end = item
                    .get("end")
                    .and_then(|v| v.as_str())
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&Utc));
                if let (Some(s), Some(e)) = (start, end) {
                    out.push((s, e));
                }
            }
        }
        Ok(out)
    }

    pub async fn create_calendar(
        &self,
        access_token: &str,
        summary: &str,
        description: &str,
        time_zone: &str,
    ) -> Result<CalendarRecord, ApiError> {
        let url = format!("{}/calendars", self.base_url);
        let tz = if time_zone.trim().is_empty() {
            "UTC"
        } else {
            time_zone.trim()
        };
        let payload = json!({
            "summary": summary,
            "description": description,
            "timeZone": tz,
        });

        let resp = self
            .http
            .post(&url)
            .bearer_auth(access_token)
            .json(&payload)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }

        let entry: GoogleCalendarEntry =
            parse_json_body(&body)?;
        let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        Ok(parse_google_calendar_entry(entry, AccessRole::Owner, now_iso))
    }

    pub async fn patch_calendar_metadata(
        &self,
        access_token: &str,
        calendar_id: &str,
        summary: Option<&str>,
        description: Option<&str>,
        time_zone: Option<&str>,
    ) -> Result<CalendarRecord, ApiError> {
        let url = format!(
            "{}/calendars/{}",
            self.base_url,
            urlencoding_segment(calendar_id)
        );
        let mut payload = json!({});
        if let Some(s) = summary {
            payload["summary"] = json!(s);
        }
        if let Some(d) = description {
            payload["description"] = json!(d);
        }
        if let Some(tz) = time_zone {
            payload["timeZone"] = json!(tz);
        }

        let resp = self
            .http
            .patch(&url)
            .bearer_auth(access_token)
            .json(&payload)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }

        let entry: GoogleCalendarEntry =
            parse_json_body(&body)?;
        let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        Ok(parse_google_calendar_entry(entry, AccessRole::Owner, now_iso))
    }

    pub async fn patch_calendar_list_entry(
        &self,
        access_token: &str,
        calendar_id: &str,
        patch: &CalendarListPatch,
    ) -> Result<CalendarRecord, ApiError> {
        let mut url = url::Url::parse(&format!(
            "{}/users/me/calendarList/{}",
            self.base_url,
            urlencoding_segment(calendar_id)
        ))
        .map_err(|e| ApiError::Parse(e.to_string()))?;

        let use_rgb = patch.color_id.is_none()
            && (patch.background_color.is_some() || patch.foreground_color.is_some());
        if use_rgb {
            url.query_pairs_mut().append_pair("colorRgbFormat", "true");
        }

        let mut payload = json!({});
        if let Some(so) = &patch.summary_override {
            payload["summaryOverride"] = json!(so);
        }
        if let Some(cid) = &patch.color_id {
            payload["colorId"] = json!(cid);
        } else if use_rgb {
            if let Some(bg) = &patch.background_color {
                payload["backgroundColor"] = json!(bg);
            }
            if let Some(fg) = &patch.foreground_color {
                payload["foregroundColor"] = json!(fg);
            }
        }
        if let Some(rules) = &patch.default_reminders {
            let reminders: Vec<GoogleReminderDto> = rules
                .iter()
                .map(|r| GoogleReminderDto {
                    method: match r.method {
                        ReminderMethod::Popup => "popup".to_string(),
                        ReminderMethod::Email => "email".to_string(),
                    },
                    minutes: r.minutes,
                })
                .collect();
            payload["defaultReminders"] = json!(reminders);
        }

        let resp = self
            .http
            .patch(url)
            .bearer_auth(access_token)
            .json(&payload)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }

        let entry: GoogleCalendarEntry =
            parse_json_body(&body)?;
        let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        Ok(parse_google_calendar_entry(entry, AccessRole::Reader, now_iso))
    }

    pub async fn delete_calendar(
        &self,
        access_token: &str,
        calendar_id: &str,
    ) -> Result<(), ApiError> {
        let url = format!(
            "{}/calendars/{}",
            self.base_url,
            urlencoding_segment(calendar_id)
        );
        let resp = self
            .http
            .delete(&url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        if status.is_success() || matches!(status.as_u16(), 404 | 410) {
            return Ok(());
        }
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        Err(classify_http_status_with_retry_after(status, body, retry_after))
    }

    pub async fn unsubscribe_calendar(
        &self,
        access_token: &str,
        calendar_id: &str,
    ) -> Result<(), ApiError> {
        let url = format!(
            "{}/users/me/calendarList/{}",
            self.base_url,
            urlencoding_segment(calendar_id)
        );
        let resp = self
            .http
            .delete(&url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        if status.is_success() || matches!(status.as_u16(), 404 | 410) {
            return Ok(());
        }
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        Err(classify_http_status_with_retry_after(status, body, retry_after))
    }

    pub async fn list_events(
        &self,
        access_token: &str,
        calendar_id: &str,
        calendar_tz: &str,
        sync_token: Option<&str>,
    ) -> Result<EventSyncPage, ApiError> {
        let mut all_events = Vec::new();
        let mut page_token: Option<String> = None;
        let mut next_sync_token: Option<String> = None;

        loop {
            let mut url = url::Url::parse(&format!(
                "{}/calendars/{}/events",
                self.base_url,
                urlencoding_segment(calendar_id)
            ))
            .map_err(|e| ApiError::Parse(e.to_string()))?;

            {
                let mut qp = url.query_pairs_mut();
                qp.append_pair("singleEvents", "false");
                qp.append_pair("showDeleted", "true");
                qp.append_pair("maxResults", "250");
                if let Some(st) = sync_token {
                    qp.append_pair("syncToken", st);
                }
                if let Some(pt) = &page_token {
                    qp.append_pair("pageToken", pt);
                }
            }

            let resp = self
                .http
                .get(url)
                .bearer_auth(access_token)
                .send()
                .await
                .map_err(|e| ApiError::Network(e.to_string()))?;
            let status = resp.status();
            // A 404 or 410 from events.list means the calendar itself is gone
            // on the remote (deleted/suspended shared calendar) or the cursor
            // went stale — the sync loop resyncs and drops dead rows.
            if matches!(status.as_u16(), 404 | 410) {
                return Err(ApiError::Gone(format!("events list {} {}", status.as_u16(), calendar_id)));
            }
            let retry_after = retry_after_seconds(resp.headers());
            let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
            if !status.is_success() {
                return Err(classify_http_status_with_retry_after(status, body, retry_after));
            }

            let parsed: GoogleEventsListResponse =
                parse_json_body(&body)?;
            for item in parsed.items {
                if let Some(ev) = parse_google_event_json(&item, calendar_id, calendar_tz) {
                    all_events.push(ev);
                }
            }

            if let Some(nst) = parsed.next_sync_token {
                next_sync_token = Some(nst);
            }
            match parsed.next_page_token {
                Some(pt) if !pt.is_empty() => page_token = Some(pt),
                _ => break,
            }
        }

        Ok(EventSyncPage {
            events: all_events,
            next_sync_token,
        })
    }

    pub async fn get_event(
        &self,
        access_token: &str,
        calendar_id: &str,
        event_id: &str,
        calendar_tz: &str,
    ) -> Result<EventRecord, ApiError> {
        let url = format!(
            "{}/calendars/{}/events/{}",
            self.base_url,
            urlencoding_segment(calendar_id),
            urlencoding_segment(event_id)
        );
        let resp = self
            .http
            .get(&url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }
        let val: Value = parse_json_body(&body)?;
        parse_google_event_json(&val, calendar_id, calendar_tz)
            .ok_or_else(|| ApiError::Parse("Missing event id in Google response".to_string()))
    }

    pub async fn create_event(
        &self,
        access_token: &str,
        calendar_id: &str,
        event: &EventRecord,
        create_meet: bool,
        send_updates: Option<SendUpdates>,
    ) -> Result<EventRecord, ApiError> {
        let mut url = url::Url::parse(&format!(
            "{}/calendars/{}/events",
            self.base_url,
            urlencoding_segment(calendar_id)
        ))
        .map_err(|e| ApiError::Parse(e.to_string()))?;

        if create_meet || send_updates.is_some() {
            let mut qp = url.query_pairs_mut();
            if create_meet {
                qp.append_pair("conferenceDataVersion", "1");
            }
            if let Some(su) = send_updates {
                qp.append_pair("sendUpdates", su.as_str());
            }
        }

        let payload = event_to_google_json(event, create_meet);
        let resp = self
            .http
            .post(url)
            .bearer_auth(access_token)
            .json(&payload)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }
        let val: Value = parse_json_body(&body)?;
        parse_google_event_json(&val, calendar_id, &event.start_tz)
            .ok_or_else(|| ApiError::Parse("Missing id in created Google event".to_string()))
    }

    pub async fn patch_event_json(
        &self,
        access_token: &str,
        calendar_id: &str,
        event_id: &str,
        calendar_tz: &str,
        patch_body: &Value,
        expected_etag: Option<&str>,
        create_meet: bool,
        send_updates: Option<SendUpdates>,
    ) -> Result<EventRecord, ApiError> {
        let mut url = url::Url::parse(&format!(
            "{}/calendars/{}/events/{}",
            self.base_url,
            urlencoding_segment(calendar_id),
            urlencoding_segment(event_id)
        ))
        .map_err(|e| ApiError::Parse(e.to_string()))?;

        if create_meet || send_updates.is_some() {
            let mut qp = url.query_pairs_mut();
            if create_meet {
                qp.append_pair("conferenceDataVersion", "1");
            }
            if let Some(su) = send_updates {
                qp.append_pair("sendUpdates", su.as_str());
            }
        }

        let mut req = self.http.patch(url).bearer_auth(access_token).json(patch_body);
        if let Some(etag) = expected_etag {
            if !etag.trim().is_empty() {
                req = req.header("If-Match", etag);
            }
        }
        let resp = req
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }
        let val: Value = parse_json_body(&body)?;
        parse_google_event_json(&val, calendar_id, calendar_tz)
            .ok_or_else(|| ApiError::Parse("Missing id in patched Google event".to_string()))
    }

    pub async fn move_event(
        &self,
        access_token: &str,
        source_calendar_id: &str,
        event_id: &str,
        destination_calendar_id: &str,
        destination_tz: &str,
        send_updates: Option<SendUpdates>,
    ) -> Result<EventRecord, ApiError> {
        let mut url = url::Url::parse(&format!(
            "{}/calendars/{}/events/{}/move",
            self.base_url,
            urlencoding_segment(source_calendar_id),
            urlencoding_segment(event_id)
        ))
        .map_err(|e| ApiError::Parse(e.to_string()))?;
        {
            let mut qp = url.query_pairs_mut();
            qp.append_pair("destination", destination_calendar_id);
            if let Some(su) = send_updates {
                qp.append_pair("sendUpdates", su.as_str());
            }
        }
        let resp = self
            .http
            .post(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }
        let val: Value = parse_json_body(&body)?;
        parse_google_event_json(&val, destination_calendar_id, destination_tz)
            .ok_or_else(|| ApiError::Parse("Missing id in moved Google event".to_string()))
    }

    pub async fn delete_event(
        &self,
        access_token: &str,
        calendar_id: &str,
        event_id: &str,
        send_updates: Option<SendUpdates>,
    ) -> Result<(), ApiError> {
        let mut url = url::Url::parse(&format!(
            "{}/calendars/{}/events/{}",
            self.base_url,
            urlencoding_segment(calendar_id),
            urlencoding_segment(event_id)
        ))
        .map_err(|e| ApiError::Parse(e.to_string()))?;
        if let Some(su) = send_updates {
            url.query_pairs_mut().append_pair("sendUpdates", su.as_str());
        }
        let resp = self
            .http
            .delete(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        if status.is_success() || matches!(status.as_u16(), 404 | 410) {
            return Ok(());
        }
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        Err(classify_http_status_with_retry_after(status, body, retry_after))
    }

    pub async fn find_instance_id(
        &self,
        access_token: &str,
        calendar_id: &str,
        master_id: &str,
        original_start: &str,
    ) -> Result<Option<String>, ApiError> {
        let mut url = url::Url::parse(&format!(
            "{}/calendars/{}/events/{}/instances",
            self.base_url,
            urlencoding_segment(calendar_id),
            urlencoding_segment(master_id)
        ))
        .map_err(|e| ApiError::Parse(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("originalStart", original_start)
            .append_pair("showDeleted", "true");

        let resp = self
            .http
            .get(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }
        let parsed: GoogleEventsListResponse =
            parse_json_body(&body)?;
        let id = parsed
            .items
            .first()
            .and_then(|v| v.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        Ok(id)
    }
}

fn urlencoding_segment(seg: &str) -> String {
    url::form_urlencoded::byte_serialize(seg.as_bytes()).collect()
}

pub fn event_to_google_json(ev: &EventRecord, create_meet: bool) -> Value {
    event_to_google_json_inner(ev, create_meet, false)
}

pub fn event_to_google_patch_json(ev: &EventRecord, create_meet: bool) -> Value {
    event_to_google_json_inner(ev, create_meet, true)
}

fn event_to_google_json_inner(ev: &EventRecord, create_meet: bool, is_patch: bool) -> Value {
    let start_obj = if ev.is_all_day {
        let date = ev.start_at.get(..10).unwrap_or(&ev.start_at);
        if is_patch {
            json!({ "date": date, "dateTime": Value::Null, "timeZone": Value::Null })
        } else {
            json!({ "date": date })
        }
    } else if is_patch {
        json!({ "date": Value::Null, "dateTime": ev.start_at, "timeZone": ev.start_tz })
    } else {
        json!({ "dateTime": ev.start_at, "timeZone": ev.start_tz })
    };
    let end_obj = if ev.is_all_day {
        let date = ev.end_at.get(..10).unwrap_or(&ev.end_at);
        if is_patch {
            json!({ "date": date, "dateTime": Value::Null, "timeZone": Value::Null })
        } else {
            json!({ "date": date })
        }
    } else if is_patch {
        json!({ "date": Value::Null, "dateTime": ev.end_at, "timeZone": ev.end_tz })
    } else {
        json!({ "dateTime": ev.end_at, "timeZone": ev.end_tz })
    };

    let reminders_obj = if ev.use_default_reminders {
        json!({ "useDefault": true })
    } else {
        json!({
            "useDefault": false,
            "overrides": ev.reminders_overrides.iter().map(|r| json!({
                "method": match r.method {
                    ReminderMethod::Popup => "popup",
                    ReminderMethod::Email => "email",
                },
                "minutes": r.minutes
            })).collect::<Vec<_>>()
        })
    };

    let mut obj = json!({
        "summary": ev.summary,
        "description": ev.description,
        "location": ev.location,
        "start": start_obj,
        "end": end_obj,
        "visibility": ev.visibility,
        "transparency": ev.transparency,
        "reminders": reminders_obj
    });

    if let Some(cid) = &ev.color_id {
        obj["colorId"] = json!(cid);
    } else if is_patch {
        obj["colorId"] = Value::Null;
    }

    if let Some(rrule) = &ev.rrule {
        let mut lines = vec![format!("RRULE:{}", rrule.trim_start_matches("RRULE:"))];
        if !ev.exdate.is_empty() {
            lines.push(format!("EXDATE:{}", ev.exdate.join(",")));
        }
        if !ev.rdate.is_empty() {
            lines.push(format!("RDATE:{}", ev.rdate.join(",")));
        }
        obj["recurrence"] = json!(lines);
    } else if is_patch && ev.recurring_event_id.is_none() {
        obj["recurrence"] = json!([]);
    }

    if !is_patch {
        if let Some(rec_id) = &ev.recurring_event_id {
            obj["recurringEventId"] = json!(rec_id);
        }
        if let Some(orig) = &ev.original_start_time {
            obj["originalStartTime"] = if ev.is_all_day {
                json!({ "date": orig.get(..10).unwrap_or(orig) })
            } else {
                json!({ "dateTime": orig, "timeZone": ev.start_tz })
            };
        }
    }

    if !ev.attendees.is_empty() {
        obj["attendees"] = json!(ev
            .attendees
            .iter()
            .map(|a| json!({
                "email": a.email,
                "displayName": a.display_name,
                "optional": a.optional,
                "responseStatus": a.response_status.as_str(),
            }))
            .collect::<Vec<_>>());
    } else if is_patch {
        obj["attendees"] = json!([]);
    }

    if create_meet {
        obj["conferenceData"] = json!({
            "createRequest": {
                "requestId": Uuid::new_v4().to_string(),
                "conferenceSolutionKey": { "type": "hangoutsMeet" }
            }
        });
    }
    obj
}

pub fn parse_google_event_json(
    val: &Value,
    calendar_id: &str,
    default_tz: &str,
) -> Option<EventRecord> {
    let id = val.get("id")?.as_str()?.to_string();
    let status_str = val.get("status").and_then(|v| v.as_str()).unwrap_or("confirmed");
    let status = EventStatus::from_db(status_str);

    let start_obj = val.get("start");
    let end_obj = val.get("end");

    let (start_at, start_tz, is_all_day) = if let Some(date) =
        start_obj.and_then(|s| s.get("date")).and_then(|d| d.as_str())
    {
        (date.to_string(), default_tz.to_string(), true)
    } else if let Some(dt_raw) = start_obj
        .and_then(|s| s.get("dateTime"))
        .and_then(|d| d.as_str())
    {
        let utc_iso = DateTime::parse_from_rfc3339(dt_raw)
            .map(|d| d.with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string())
            .unwrap_or_else(|_| dt_raw.to_string());
        let tz = start_obj
            .and_then(|s| s.get("timeZone"))
            .and_then(|z| z.as_str())
            .unwrap_or(default_tz)
            .to_string();
        (utc_iso, tz, false)
    } else {
        (Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(), default_tz.to_string(), false)
    };

    let (end_at, end_tz) = if is_all_day {
        let d = end_obj
            .and_then(|e| e.get("date"))
            .and_then(|d| d.as_str())
            .unwrap_or(&start_at);
        (d.to_string(), start_tz.clone())
    } else if let Some(dt_raw) = end_obj
        .and_then(|e| e.get("dateTime"))
        .and_then(|d| d.as_str())
    {
        let utc_iso = DateTime::parse_from_rfc3339(dt_raw)
            .map(|d| d.with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string())
            .unwrap_or_else(|_| dt_raw.to_string());
        let tz = end_obj
            .and_then(|e| e.get("timeZone"))
            .and_then(|z| z.as_str())
            .unwrap_or(&start_tz)
            .to_string();
        (utc_iso, tz)
    } else {
        (start_at.clone(), start_tz.clone())
    };

    let mut rrule: Option<String> = None;
    let mut exdate: Vec<String> = Vec::new();
    let mut rdate: Vec<String> = Vec::new();
    if let Some(lines) = val.get("recurrence").and_then(|v| v.as_array()) {
        for line_val in lines {
            if let Some(line) = line_val.as_str() {
                if let Some(rest) = line.strip_prefix("RRULE:") {
                    rrule = Some(rest.to_string());
                } else if line.starts_with("EXDATE") {
                    if let Some((_, rhs)) = line.split_once(':') {
                        exdate.extend(rhs.split(',').map(|s| s.trim().to_string()));
                    }
                } else if line.starts_with("RDATE") {
                    if let Some((_, rhs)) = line.split_once(':') {
                        rdate.extend(rhs.split(',').map(|s| s.trim().to_string()));
                    }
                }
            }
        }
    }

    let recurring_event_id = val
        .get("recurringEventId")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let original_start_time = val.get("originalStartTime").and_then(|o| {
        o.get("date")
            .and_then(|d| d.as_str())
            .map(|d| canonical_start_key(d, true))
            .or_else(|| {
                o.get("dateTime")
                    .and_then(|d| d.as_str())
                    .map(|d| canonical_start_key(d, false))
            })
    });

    let use_default_reminders = val
        .get("reminders")
        .and_then(|r| r.get("useDefault"))
        .and_then(|b| b.as_bool())
        .unwrap_or(true);
    let reminders_overrides: Vec<ReminderRule> = val
        .get("reminders")
        .and_then(|r| r.get("overrides"))
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let method = match item.get("method")?.as_str()? {
                        "popup" => ReminderMethod::Popup,
                        "email" => ReminderMethod::Email,
                        _ => return None,
                    };
                    let minutes = item.get("minutes")?.as_u64()? as u32;
                    Some(ReminderRule { method, minutes })
                })
                .collect()
        })
        .unwrap_or_default();

    let attendees: Vec<Attendee> = val
        .get("attendees")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    let email = a.get("email")?.as_str()?.to_string();
                    Some(Attendee {
                        email,
                        display_name: a.get("displayName").and_then(|v| v.as_str()).map(str::to_string),
                        response_status: a
                            .get("responseStatus")
                            .and_then(|v| v.as_str())
                            .map(RsvpStatus::from_db)
                            .unwrap_or(RsvpStatus::NeedsAction),
                        organizer: a.get("organizer").and_then(|v| v.as_bool()).unwrap_or(false),
                        is_self: a.get("self").and_then(|v| v.as_bool()).unwrap_or(false),
                        optional: a.get("optional").and_then(|v| v.as_bool()).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let organizer_email = val
        .get("organizer")
        .and_then(|o| o.get("email"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let organizer_display_name = val
        .get("organizer")
        .and_then(|o| o.get("displayName"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let is_organizer = val.get("organizer").map_or(true, |o| {
        o.get("self").and_then(|v| v.as_bool()).unwrap_or(false)
    });
    let guests_can_modify = val
        .get("guestsCanModify")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let self_rsvp = attendees
        .iter()
        .find(|a| a.is_self)
        .map(|a| a.response_status)
        .unwrap_or(if is_organizer {
            RsvpStatus::Accepted
        } else {
            RsvpStatus::NeedsAction
        });

    let hangout = val.get("hangoutLink").and_then(|v| v.as_str()).map(str::to_string);
    let conf_data_json = val.get("conferenceData").map(|v| v.to_string());
    let summary = val
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let description = val
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let location = val
        .get("location")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let (resolved_url, _) = extract_meeting_url(
        hangout.as_deref(),
        conf_data_json.as_deref(),
        &location,
        &description,
    );

    let updated_at = val
        .get("updated")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let updated_at = if updated_at.is_empty() {
        Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
    } else {
        updated_at
    };

    let deleted_at = if status == EventStatus::Cancelled {
        Some(updated_at.clone())
    } else {
        None
    };

    Some(EventRecord {
        id,
        calendar_id: calendar_id.to_string(),
        ical_uid: val.get("iCalUID").and_then(|v| v.as_str()).map(str::to_string),
        summary,
        description,
        location,
        start_at,
        end_at,
        start_tz,
        end_tz,
        is_all_day,
        color_id: val.get("colorId").and_then(|v| v.as_str()).map(str::to_string),
        status,
        visibility: normalize_visibility(val.get("visibility").and_then(|v| v.as_str())),
        transparency: normalize_transparency(val.get("transparency").and_then(|v| v.as_str())),
        rrule,
        exdate,
        rdate,
        recurring_event_id,
        original_start_time,
        use_default_reminders,
        reminders_overrides,
        organizer_email,
        organizer_display_name,
        is_organizer,
        guests_can_modify,
        self_rsvp,
        attendees,
        conference_url: resolved_url.or(hangout),
        conference_data_json: conf_data_json,
        pending_meet: false,
        pending_send_updates: None,
        provenance: Provenance::Google,
        etag: val.get("etag").and_then(|v| v.as_str()).map(str::to_string),
        updated_at,
        deleted_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_body_diagnostic_names_proxy_or_middlebox_and_points_at_settings() {
        let msg = error_message_from_body(
            "<html><head><title>502 Bad Gateway</title></head><body>proxy error</body></html>",
        );
        assert!(msg.contains("proxy or middlebox"), "{msg}");
        assert!(msg.contains("Settings → Network proxy"), "{msg}");
        assert!(msg.contains("unparseable response"), "{msg}");
    }

    #[test]
    fn json_error_body_extracts_google_message_and_string_error() {
        assert_eq!(
            error_message_from_body(r#"{"error":{"code":403,"message":"insufficientPermissions"}}"#),
            "insufficientPermissions"
        );
        assert_eq!(error_message_from_body(r#"{"error":"badRequest"}"#), "badRequest");
        assert_eq!(error_message_from_body("plain text"), "unparseable response (10 bytes): plain text");
    }

    #[test]
    fn classify_html_error_status_carries_the_proxy_hint() {
        let err = classify_http_status(
            reqwest::StatusCode::BAD_GATEWAY,
            "<html><body>middlebox</body></html>".to_string(),
        );
        assert!(err.to_string().contains("Settings → Network proxy"), "{err}");
    }

    #[test]
    fn parse_html_body_parse_error_carries_the_proxy_hint() {
        let parsed = parse_json_body::<Value>("<html><body>login page</body></html>");
        let err = parsed.unwrap_err();
        assert!(err.to_string().contains("proxy or middlebox"), "{err}");
        assert!(err.to_string().contains("Settings → Network proxy"), "{err}");
    }

    #[test]
    fn retry_after_header_parses_delta_seconds_and_ignores_invalid() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static(" 17 "),
        );
        assert_eq!(retry_after_seconds(&headers), Some(17));
        headers.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("0"),
        );
        assert_eq!(retry_after_seconds(&headers), Some(0));
        headers.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("soon"),
        );
        assert_eq!(retry_after_seconds(&headers), None);
        headers.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("-3"),
        );
        assert_eq!(retry_after_seconds(&headers), None);
        headers.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("Wed, 21 Oct 2026 07:28:00 GMT"),
        );
        assert_eq!(retry_after_seconds(&headers), None);
    }

    #[test]
    fn retryable_error_carries_retry_after_and_display_hint() {
        let err = classify_http_status_with_retry_after(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            r#"{"error":{"message":"Rate Limit Exceeded"}}"#.to_string(),
            Some(7),
        );
        assert_eq!(err.retry_in(), Some(7));
        assert!(err.to_string().contains("retry after 7s"), "{err}");
        let plain = classify_http_status(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            r#"{"error":{"message":"Too Many Requests"}}"#.to_string(),
        );
        assert_eq!(plain.retry_in(), None);
        assert_eq!(ApiError::Network("timeout".into()).retry_in(), None);
        assert_eq!(ApiError::Unauthorized("401".into()).retry_in(), None);
    }

    #[test]
    fn urlencoding_segment_encodes_holiday_calendar_ids() {
        assert_eq!(
            urlencoding_segment("uk.UA#holiday@group.v.calendar.google.com"),
            "uk.UA%23holiday%40group.v.calendar.google.com"
        );
        assert_eq!(urlencoding_segment("primary"), "primary");
        assert_eq!(urlencoding_segment("ev/1"), "ev%2F1");
    }

    #[test]
    fn event_to_google_json_emits_single_rrule_prefix_and_exdates() {
        let ev = EventRecord {
            id: "e-r".into(),
            calendar_id: "primary".into(),
            ical_uid: None,
            summary: "Weekly".into(),
            description: String::new(),
            location: String::new(),
            start_at: "2026-12-20T09:00:00Z".into(),
            end_at: "2026-12-20T10:00:00Z".into(),
            start_tz: "UTC".into(),
            end_tz: "UTC".into(),
            is_all_day: false,
            color_id: None,
            status: EventStatus::Confirmed,
            visibility: "default".into(),
            transparency: "opaque".into(),
            rrule: Some("RRULE:FREQ=WEEKLY;BYDAY=MO".into()),
            exdate: vec!["20261221T090000Z".into()],
            rdate: vec!["20261222T090000Z".into()],
            recurring_event_id: None,
            original_start_time: None,
            use_default_reminders: true,
            reminders_overrides: vec![],
            organizer_email: None,
            organizer_display_name: None,
            is_organizer: true,
            guests_can_modify: false,
            self_rsvp: RsvpStatus::Accepted,
            attendees: vec![],
            conference_url: None,
            conference_data_json: None,
            pending_meet: false,
            pending_send_updates: None,
            provenance: Provenance::Google,
            etag: None,
            updated_at: "2026-12-20T09:00:00Z".into(),
            deleted_at: None,
        };
        let val = event_to_google_json(&ev, false);
        assert_eq!(
            val["recurrence"],
            serde_json::json!([
                "RRULE:FREQ=WEEKLY;BYDAY=MO",
                "EXDATE:20261221T090000Z",
                "RDATE:20261222T090000Z"
            ])
        );
        assert!(!val["recurrence"].to_string().contains("RRULE:RRULE:"));

        let mut bare = ev.clone();
        bare.rrule = Some("FREQ=DAILY".into());
        bare.exdate.clear();
        bare.rdate.clear();
        let val2 = event_to_google_json(&bare, false);
        assert_eq!(val2["recurrence"], serde_json::json!(["RRULE:FREQ=DAILY"]));
    }
}
