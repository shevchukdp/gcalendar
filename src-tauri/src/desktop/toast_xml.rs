use url::Url;

use crate::i18n::strings_for;
use crate::models::{EventRecord, Language, MeetingProvider, ToastDeepLinkAction};
use crate::recurrence::{classify_provider, extract_meeting_url, infer_platform_label};

const MAX_LOCATION_LABEL_CHARS: usize = 18;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastPrimaryAction {
    pub label: String,
    pub action: String,
}

pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn encode_uri_component(input: &str) -> String {
    url::form_urlencoded::byte_serialize(input.as_bytes()).collect()
}

pub fn resolve_toast_primary_action(
    meeting_url: Option<&str>,
    provider: Option<MeetingProvider>,
    location: &str,
) -> ToastPrimaryAction {
    if let Some(url) = meeting_url.map(str::trim).filter(|u| !u.is_empty()) {
        let resolved_provider = provider
            .or_else(|| classify_provider(url))
            .unwrap_or(MeetingProvider::Other);
        return ToastPrimaryAction {
            label: infer_platform_label(url, resolved_provider),
            action: "join".to_string(),
        };
    }

    if let Some(first_line) = location.lines().map(str::trim).find(|l| !l.is_empty()) {
        let normalized: String = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !normalized.is_empty() {
            let lower = normalized.to_ascii_lowercase();
            let action = if lower.starts_with("http://") || lower.starts_with("https://") {
                "open_location"
            } else {
                "open"
            };
            let place = if normalized.chars().count() > MAX_LOCATION_LABEL_CHARS {
                let prefix: String = normalized
                    .chars()
                    .take(MAX_LOCATION_LABEL_CHARS - 1)
                    .collect();
                format!("{prefix}…")
            } else {
                normalized
            };
            return ToastPrimaryAction {
                label: format!("Go to {place}"),
                action: action.to_string(),
            };
        }
    }

    ToastPrimaryAction {
        label: "Go to Event".to_string(),
        action: "open".to_string(),
    }
}

fn build_toast_uri(
    action: &str,
    event_id: Option<&str>,
    instance_start: Option<&str>,
    mins: Option<u32>,
) -> String {
    let mut url = Url::parse("gcalendar://toast").expect("valid static base url");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("action", action);
        if let Some(ev) = event_id {
            q.append_pair("event", ev);
        }
        if let Some(st) = instance_start {
            q.append_pair("start", st);
        }
        if let Some(m) = mins {
            q.append_pair("mins", &m.to_string());
        }
    }
    url.to_string()
}

#[allow(clippy::too_many_arguments)]
pub fn build_event_toast_xml(
    event_id: &str,
    instance_start: &str,
    title: &str,
    subtitle: &str,
    meeting_url: Option<&str>,
    meeting_provider: Option<MeetingProvider>,
    location: &str,
    snooze_minutes: u32,
    lang: Language,
) -> String {
    let s = strings_for(lang);
    let clamped_snooze = snooze_minutes.clamp(1, 120);
    let launch_uri = build_toast_uri("open", Some(event_id), Some(instance_start), None);
    let snooze_uri = build_toast_uri(
        "snooze",
        Some(event_id),
        Some(instance_start),
        Some(clamped_snooze),
    );
    let snooze_label = s
        .toast_snooze_fmt
        .replace("{n}", &clamped_snooze.to_string());

    let primary = resolve_toast_primary_action(meeting_url, meeting_provider, location);
    let primary_uri = build_toast_uri(
        &primary.action,
        Some(event_id),
        Some(instance_start),
        None,
    );

    format!(
        "<toast launch=\"{}\" activationType=\"protocol\" scenario=\"reminder\">\n\
         \x20 <visual>\n\
         \x20   <binding template=\"ToastGeneric\">\n\
         \x20     <text>{}</text>\n\
         \x20     <text>{}</text>\n\
         \x20   </binding>\n\
         \x20 </visual>\n\
         \x20 <actions>\n\
         \x20   <action content=\"{}\" arguments=\"{}\" activationType=\"protocol\" />\n\
         \x20   <action content=\"{}\" arguments=\"{}\" activationType=\"protocol\" />\n\
         \x20 </actions>\n\
         </toast>",
        escape_xml(&launch_uri),
        escape_xml(title),
        escape_xml(subtitle),
        escape_xml(&primary.label),
        escape_xml(&primary_uri),
        escape_xml(&snooze_label),
        escape_xml(&snooze_uri),
    )
}

pub fn build_event_toast_xml_for_record(
    event: &EventRecord,
    instance_start: &str,
    title: &str,
    subtitle: &str,
    snooze_minutes: u32,
    lang: Language,
) -> String {
    let (meeting_url, meeting_provider) = extract_meeting_url(
        event.conference_url.as_deref(),
        event.conference_data_json.as_deref(),
        &event.location,
        &event.description,
    );
    build_event_toast_xml(
        &event.id,
        instance_start,
        title,
        subtitle,
        meeting_url.as_deref(),
        meeting_provider,
        &event.location,
        snooze_minutes,
        lang,
    )
}

pub fn build_tasks_digest_toast_xml(incomplete_count: usize, lang: Language) -> String {
    let s = strings_for(lang);
    let launch_uri = build_toast_uri("open_tasks", None, None, None);
    let body = s
        .toast_tasks_body_fmt
        .replace("{n}", &incomplete_count.to_string());

    format!(
        "<toast launch=\"{}\" activationType=\"protocol\" scenario=\"reminder\">\n\
         \x20 <visual>\n\
         \x20   <binding template=\"ToastGeneric\">\n\
         \x20     <text>{}</text>\n\
         \x20     <text>{}</text>\n\
         \x20   </binding>\n\
         \x20 </visual>\n\
         </toast>",
        escape_xml(&launch_uri),
        escape_xml(s.toast_tasks_title),
        escape_xml(&body),
    )
}

pub fn parse_toast_uri(uri: &str) -> Option<ToastDeepLinkAction> {
    let trimmed = uri.trim().trim_matches('"');
    let parsed = Url::parse(trimmed).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("gcalendar")
        && !parsed.scheme().eq_ignore_ascii_case("gcalender")
    {
        return None;
    }
    if !parsed
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("toast"))
    {
        return None;
    }

    let mut action: Option<String> = None;
    let mut event_id: Option<String> = None;
    let mut instance_start: Option<String> = None;
    let mut mins: Option<u32> = None;

    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "action" => action = Some(v.into_owned()),
            "event" => event_id = Some(v.into_owned()),
            "start" => instance_start = Some(v.into_owned()),
            "mins" | "minutes" => mins = v.parse::<u32>().ok().map(|m| m.clamp(1, 120)),
            _ => {}
        }
    }

    match action.as_deref()? {
        "open" => {
            let event_id = event_id.filter(|s| !s.is_empty())?;
            Some(ToastDeepLinkAction::Open {
                event_id,
                instance_start: instance_start.unwrap_or_default(),
            })
        }
        "join" => {
            let event_id = event_id.filter(|s| !s.is_empty())?;
            Some(ToastDeepLinkAction::Join {
                event_id,
                instance_start: instance_start.unwrap_or_default(),
            })
        }
        "open_location" => {
            let event_id = event_id.filter(|s| !s.is_empty())?;
            Some(ToastDeepLinkAction::OpenLocation {
                event_id,
                instance_start: instance_start.unwrap_or_default(),
            })
        }
        "snooze" => {
            let event_id = event_id.filter(|s| !s.is_empty())?;
            Some(ToastDeepLinkAction::Snooze {
                event_id,
                instance_start: instance_start.unwrap_or_default(),
                minutes: mins,
            })
        }
        "open_tasks" => Some(ToastDeepLinkAction::OpenTasks),
        _ => None,
    }
}
