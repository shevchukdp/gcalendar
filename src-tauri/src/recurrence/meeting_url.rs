use url::Url;

use crate::models::MeetingProvider;

fn trim_trailing_url_punct(raw: &str) -> &str {
    raw.trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ')' | '>' | ']' | '"' | '\''))
}

pub fn classify_provider(url: &str) -> Option<MeetingProvider> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("meet.google.com/") {
        Some(MeetingProvider::Meet)
    } else if lower.contains("teams.microsoft.com/") || lower.contains("teams.live.com/") {
        Some(MeetingProvider::Teams)
    } else if lower.contains("zoom.us/j/")
        || lower.contains("zoom.us/my/")
        || lower.contains("zoom.us/wc/")
        || lower.contains("zoom.gov/")
    {
        Some(MeetingProvider::Zoom)
    } else if lower.contains("discord.gg/")
        || lower.contains("discord.com/channels/")
        || lower.contains("discord.com/invite/")
    {
        Some(MeetingProvider::Discord)
    } else if lower.contains("webex.com/") {
        Some(MeetingProvider::Webex)
    } else if lower.contains("meet.jit.si/") || lower.contains("jitsi.") {
        Some(MeetingProvider::Jitsi)
    } else if lower.contains("app.slack.com/huddle") || lower.contains("slack.com/call") {
        Some(MeetingProvider::Slack)
    } else if lower.contains("whereby.com/") {
        Some(MeetingProvider::Whereby)
    } else if lower.contains("gather.town/") || lower.contains("app.gather.town/") {
        Some(MeetingProvider::Gather)
    } else if lower.contains("join.skype.com/") {
        Some(MeetingProvider::Skype)
    } else if lower.contains("gotomeeting.com/") || lower.contains("meet.goto.com/") {
        Some(MeetingProvider::Goto)
    } else if lower.contains("chime.aws/") {
        Some(MeetingProvider::Chime)
    } else {
        None
    }
}

pub fn infer_platform_label(url: &str, provider: MeetingProvider) -> String {
    if provider != MeetingProvider::Other {
        return format!("Join {}", provider.platform_name());
    }
    if let Ok(parsed) = Url::parse(url.trim()) {
        if let Some(host) = parsed.host_str() {
            let clean = host.strip_prefix("www.").unwrap_or(host);
            let parts: Vec<&str> = clean.split('.').collect();
            let stem = if parts.len() >= 2 {
                let candidate = parts[parts.len() - 2];
                if matches!(candidate, "co" | "com" | "org" | "net" | "gov" | "ac") && parts.len() >= 3 {
                    parts[parts.len() - 3]
                } else {
                    candidate
                }
            } else {
                parts[0]
            };
            let normalized = stem.trim();
            if !normalized.is_empty() && !matches!(normalized, "localhost" | "127" | "example" | "cal") {
                let mut chars = normalized.chars();
                if let Some(first) = chars.next() {
                    let cap: String = first.to_uppercase().chain(chars).collect();
                    if cap.chars().count() <= 14 {
                        return format!("Join {cap}");
                    }
                }
            }
        }
    }
    "Join Meeting".to_string()
}

fn scan_text_for_meeting_url(text: &str) -> Option<(String, MeetingProvider)> {
    for token in text.split_whitespace() {
        let stripped = token.trim_start_matches(|c: char| matches!(c, '(' | '<' | '[' | '"' | '\''));
        if let Some(pos) = stripped.find("https://").or_else(|| stripped.find("http://")) {
            let candidate = trim_trailing_url_punct(&stripped[pos..]);
            if let Some(provider) = classify_provider(candidate) {
                return Some((candidate.to_string(), provider));
            }
        }
    }
    None
}

pub fn extract_meeting_url(
    conference_url: Option<&str>,
    conference_data_json: Option<&str>,
    location: &str,
    description: &str,
) -> (Option<String>, Option<MeetingProvider>) {
    if let Some(raw) = conference_url {
        let trimmed = trim_trailing_url_punct(raw.trim());
        if !trimmed.is_empty() && (trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
            let provider = classify_provider(trimmed).unwrap_or(MeetingProvider::Other);
            return (Some(trimmed.to_string()), Some(provider));
        }
    }

    if let Some(raw_json) = conference_data_json {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json) {
            if let Some(entries) = val.get("entryPoints").and_then(|v| v.as_array()) {
                for entry in entries {
                    let is_video = entry
                        .get("entryPointType")
                        .and_then(|v| v.as_str())
                        .is_some_and(|t| t == "video");
                    if is_video {
                        if let Some(uri) = entry.get("uri").and_then(|v| v.as_str()) {
                            let cleaned = trim_trailing_url_punct(uri.trim());
                            if !cleaned.is_empty() {
                                let provider =
                                    classify_provider(cleaned).unwrap_or(MeetingProvider::Other);
                                return (Some(cleaned.to_string()), Some(provider));
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some((url, provider)) = scan_text_for_meeting_url(location) {
        return (Some(url), Some(provider));
    }

    if let Some((url, provider)) = scan_text_for_meeting_url(description) {
        return (Some(url), Some(provider));
    }

    (None, None)
}
