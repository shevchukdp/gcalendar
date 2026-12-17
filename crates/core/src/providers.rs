//! Meeting-provider classification — pure, locale-neutral, no I/O.
//!
//! [`classify_meeting`] maps a conference entry point (URL, and optionally the
//! `Conference::name` label as a cheap hint) onto one of thirteen
//! [`MeetingProvider`]s so downstream layers can render provider-specific
//! action labels ("Join the Meet" vs "Join the Zoom call") and a proper join
//! button.
//!
//! # Matching rules (pinned)
//!
//! - Host matching is **case-insensitive**, **scheme-optional** (a bare
//!   `zoom.us/j/123` matches), **subdomain-tolerant** (`us02web.zoom.us`,
//!   `*.webex.com`), and the URL is **reduced to scheme + host + first path
//!   segment** before matching — query strings, fragments and tracker params
//!   are ignored (`https://zoom.us/j/123?pwd=abc#frag` → [`Zoom`]).
//! - **URL wins over hint.** A hint match only confirms a URL hit; if both are
//!   present and disagree, the URL classification is returned. Hint is used
//!   only when the URL matches nothing. Neither → [`Other`].
//!
//! # Action-token mapping (for the toast layer)
//!
//! [`provider_for_action_hint`] returns a stable machine token per provider
//! matching the `platform=` strings used by `gcalendar_core`'s toast
//! contract (`crates/native/src/toast.rs`, `build_protocol_url`). The
//! follow-up wiring maps:
//!
//! | provider          | token        | toast mapping                       |
//! |-------------------|--------------|-------------------------------------|
//! | GoogleMeet        | `meet`       | `ToastPlatform::Meet`               |
//! | MicrosoftTeams    | `teams`      | `ToastPlatform::Teams`              |
//! | Zoom              | `zoom`       | `ToastPlatform::Zoom`               |
//! | Webex             | `webex`      | `ToastPlatform::Webex`              |
//! | Slack             | `slack`      | `ToastPlatform::Slack`              |
//! | Jitsi             | `jitsi`      | `ToastPlatform::Other("jitsi")`     |
//! | Whereby           | `whereby`    | `ToastPlatform::Other("whereby")`   |
//! | GoToMeeting       | `gotomeeting`| `ToastPlatform::Other("gotomeeting")`|
//! | BlueJeans         | `bluejeans`  | `ToastPlatform::Other("bluejeans")` |
//! | Discord           | `discord`    | `ToastPlatform::Other("discord")`   |
//! | Hangouts          | `hangouts`   | `ToastPlatform::Other("hangouts")`  |
//! | MicrosoftLoop     | `loop`       | `ToastPlatform::Other("loop")`      |
//! | Other             | `video`      | `ToastPlatform::Other("video")` — matches the `select_primary_action` fallback |
//!
//! Human names via [`MeetingProvider::label`] are English-neutral model-layer
//! names; UI localization of those labels belongs to the i18n layer.

use serde::{Deserialize, Serialize};

/// A known video-conferencing provider behind a conference entry point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeetingProvider {
    GoogleMeet,
    MicrosoftTeams,
    Zoom,
    Webex,
    Slack,
    Jitsi,
    Whereby,
    GoToMeeting,
    BlueJeans,
    Discord,
    Hangouts,
    MicrosoftLoop,
    Other,
}

impl MeetingProvider {
    /// Human-readable name for the model layer (locale-neutral English;
    /// localized labels are the i18n follow-up).
    pub fn label(self) -> &'static str {
        match self {
            Self::GoogleMeet => "Google Meet",
            Self::MicrosoftTeams => "Microsoft Teams",
            Self::Zoom => "Zoom",
            Self::Webex => "Webex",
            Self::Slack => "Slack",
            Self::Jitsi => "Jitsi",
            Self::Whereby => "Whereby",
            Self::GoToMeeting => "GoToMeeting",
            Self::BlueJeans => "BlueJeans",
            Self::Discord => "Discord",
            Self::Hangouts => "Hangouts",
            Self::MicrosoftLoop => "Microsoft Loop",
            Self::Other => "Other",
        }
    }
}

/// Reduce a URL to its lowercased host and first path segment.
///
/// Scheme is optional (`meet.google.com/abc` works); userinfo, port, query
/// and fragment are discarded. Returns `("", "")`-ish junk harmlessly for
/// non-URL strings (they simply match no provider).
fn split_url(url: &str) -> (String, String) {
    let s = url.trim();
    let after_scheme = match s.find("://") {
        Some(i) => &s[i + 3..],
        None => s,
    };
    let head = after_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or(after_scheme);
    let mut host = head.split('/').next().unwrap_or("");
    if let Some(i) = host.rfind('@') {
        host = &host[i + 1..];
    }
    if let Some(i) = host.rfind(':') {
        host = &host[..i];
    }
    let first_segment = head
        .split_once('/')
        .map(|(_, rest)| rest.split('/').next().unwrap_or(""))
        .unwrap_or("");
    (host.to_ascii_lowercase(), first_segment.to_ascii_lowercase())
}

/// True when `host` is `domain` itself or any subdomain of it.
fn on_domain(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{}", domain))
}

/// Host/first-segment classification; `None` means "no URL match".
fn classify_host(host: &str, first_segment: &str) -> Option<MeetingProvider> {
    if on_domain(host, "meet.google.com") {
        Some(MeetingProvider::GoogleMeet)
    } else if on_domain(host, "hangouts.google.com") {
        Some(MeetingProvider::Hangouts)
    } else if on_domain(host, "teams.microsoft.com") {
        Some(MeetingProvider::MicrosoftTeams)
    } else if on_domain(host, "loop.microsoft.com") {
        Some(MeetingProvider::MicrosoftLoop)
    } else if on_domain(host, "zoom.us") || on_domain(host, "zoomgov.com") {
        Some(MeetingProvider::Zoom)
    } else if on_domain(host, "webex.com") {
        Some(MeetingProvider::Webex)
    } else if on_domain(host, "slack.com") && first_segment == "huddle" {
        Some(MeetingProvider::Slack)
    } else if on_domain(host, "jit.si")
        || on_domain(host, "jitsi.net")
        || on_domain(host, "jitsi.org")
    {
        Some(MeetingProvider::Jitsi)
    } else if on_domain(host, "whereby.com") {
        Some(MeetingProvider::Whereby)
    } else if on_domain(host, "gotomeetings.com") || on_domain(host, "gotomypc.com") {
        Some(MeetingProvider::GoToMeeting)
    } else if on_domain(host, "bluejeans.com") {
        Some(MeetingProvider::BlueJeans)
    } else if on_domain(host, "discord.com") || on_domain(host, "discord.gg") {
        Some(MeetingProvider::Discord)
    } else {
        None
    }
}

/// Hint classification: the `Conference::name`/label text (e.g. "Google
/// Meet", "Zoom"). Ordered substring scan — more specific needles first so
/// "zoom meeting" resolves to Zoom, "google meet" to Google Meet, and
/// "hangouts" wins over a bare "meet".
fn classify_hint(hint: &str) -> Option<MeetingProvider> {
    use MeetingProvider::*;
    let h = hint.to_ascii_lowercase();
    const NEEDLES: &[(&str, MeetingProvider)] = &[
        ("google meet", GoogleMeet),
        ("hangouts", Hangouts),
        ("teams", MicrosoftTeams),
        ("zoom", Zoom),
        ("webex", Webex),
        ("huddle", Slack),
        ("slack", Slack),
        ("jit.si", Jitsi),
        ("jitsi", Jitsi),
        ("whereby", Whereby),
        ("goto", GoToMeeting),
        ("blue jeans", BlueJeans),
        ("bluejeans", BlueJeans),
        ("discord", Discord),
        ("loop", MicrosoftLoop),
        ("meet", GoogleMeet),
    ];
    NEEDLES
        .iter()
        .find(|(needle, _)| h.contains(needle))
        .map(|(_, p)| *p)
}

/// Classify a meeting link / conference entry point into a [`MeetingProvider`].
///
/// Pinned precedence: the URL classification wins whenever it matches; `hint`
/// (typically `Conference::name`) is only consulted when the URL matches
/// nothing, and never overrides a URL hit. Neither matches →
/// [`MeetingProvider::Other`].
pub fn classify_meeting(url: &str, hint: Option<&str>) -> MeetingProvider {
    let (host, first_segment) = split_url(url);
    if !host.is_empty() {
        if let Some(p) = classify_host(&host, &first_segment) {
            return p;
        }
    }
    if let Some(p) = hint.and_then(|h| classify_hint(h)) {
        return p;
    }
    MeetingProvider::Other
}

/// Stable machine token for a provider, used by the toast layer to build
/// `gcal://join?platform=<token>` URLs and to pick a [`ToastPlatform`].
///
/// The mapping is pinned in the module docs; five providers have dedicated
/// `ToastPlatform` variants, the rest (and `Other` → `"video"`, matching the
/// `select_primary_action` fallback) go through `ToastPlatform::Other`.
pub fn provider_for_action_hint(provider: MeetingProvider) -> &'static str {
    match provider {
        MeetingProvider::GoogleMeet => "meet",
        MeetingProvider::MicrosoftTeams => "teams",
        MeetingProvider::Zoom => "zoom",
        MeetingProvider::Webex => "webex",
        MeetingProvider::Slack => "slack",
        MeetingProvider::Jitsi => "jitsi",
        MeetingProvider::Whereby => "whereby",
        MeetingProvider::GoToMeeting => "gotomeeting",
        MeetingProvider::BlueJeans => "bluejeans",
        MeetingProvider::Discord => "discord",
        MeetingProvider::Hangouts => "hangouts",
        MeetingProvider::MicrosoftLoop => "loop",
        MeetingProvider::Other => "video",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Canonical URLs, one per provider ──────────────────────────────────

    #[test]
    fn canonical_google_meet() {
        assert_eq!(
            classify_meeting("https://meet.google.com/abc-defg-hij", None),
            MeetingProvider::GoogleMeet
        );
    }

    #[test]
    fn canonical_teams() {
        assert_eq!(
            classify_meeting("https://teams.microsoft.com/live/meet/abc123", None),
            MeetingProvider::MicrosoftTeams
        );
    }

    #[test]
    fn canonical_zoom() {
        assert_eq!(
            classify_meeting("https://zoom.us/j/91234567890", None),
            MeetingProvider::Zoom
        );
    }

    #[test]
    fn canonical_webex() {
        assert_eq!(
            classify_meeting("https://acme.webex.com/meet/jane", None),
            MeetingProvider::Webex
        );
    }

    #[test]
    fn canonical_slack_huddle() {
        assert_eq!(
            classify_meeting("https://slack.com/huddle/abc-123", None),
            MeetingProvider::Slack
        );
    }

    #[test]
    fn canonical_jitsi() {
        assert_eq!(
            classify_meeting("https://meet.jit.si/project-room", None),
            MeetingProvider::Jitsi
        );
    }

    #[test]
    fn canonical_whereby() {
        assert_eq!(
            classify_meeting("https://whereby.com/acme-standup", None),
            MeetingProvider::Whereby
        );
    }

    #[test]
    fn canonical_goto_meeting() {
        assert_eq!(
            classify_meeting("https://gotomeetings.com/go/123-456-789", None),
            MeetingProvider::GoToMeeting
        );
    }

    #[test]
    fn canonical_bluejeans() {
        assert_eq!(
            classify_meeting("https://bluejeans.com/123456789", None),
            MeetingProvider::BlueJeans
        );
    }

    #[test]
    fn canonical_discord() {
        assert_eq!(
            classify_meeting(
                "https://discord.com/app/channels/123456/789012/voice",
                None
            ),
            MeetingProvider::Discord
        );
    }

    #[test]
    fn canonical_hangouts() {
        assert_eq!(
            classify_meeting("https://hangouts.google.com/call/abc123", None),
            MeetingProvider::Hangouts
        );
    }

    #[test]
    fn canonical_loop() {
        assert_eq!(
            classify_meeting("https://loop.microsoft.com/live/abc123", None),
            MeetingProvider::MicrosoftLoop
        );
    }

    #[test]
    fn canonical_other_unknown_host() {
        assert_eq!(
            classify_meeting("https://skype.example.com/room/42", None),
            MeetingProvider::Other
        );
    }

    // ── Subdomain variants ─────────────────────────────────────────────────

    #[test]
    fn zoom_subdomain_zoom_us() {
        assert_eq!(
            classify_meeting("https://us02web.zoom.us/j/12345678901", None),
            MeetingProvider::Zoom
        );
    }

    #[test]
    fn zoom_subdomain_zoomgov() {
        assert_eq!(
            classify_meeting("https://eu02web.zoomgov.com/j/12345678901", None),
            MeetingProvider::Zoom
        );
    }

    #[test]
    fn webex_subdomain_www() {
        assert_eq!(
            classify_meeting("https://www.webex.com/teams/join/123", None),
            MeetingProvider::Webex
        );
    }

    #[test]
    fn webex_bare_host_with_teams_path() {
        assert_eq!(
            classify_meeting("https://webex.com/teams", None),
            MeetingProvider::Webex
        );
    }

    #[test]
    fn jit_si_subdomain() {
        assert_eq!(
            classify_meeting("https://meet.jit.si/", None),
            MeetingProvider::Jitsi
        );
    }

    #[test]
    fn jitsi_net_subdomain() {
        assert_eq!(
            classify_meeting("https://acme.jitsi.net/room", None),
            MeetingProvider::Jitsi
        );
    }

    #[test]
    fn teams_meetup_join_path_still_teams() {
        // Real-world Teams deep links use /l/meetup-join; host decides.
        assert_eq!(
            classify_meeting(
                "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc",
                None
            ),
            MeetingProvider::MicrosoftTeams
        );
    }

    // ── Bare domain, uppercase, no-scheme, port ────────────────────────────

    #[test]
    fn bare_domain_no_scheme() {
        assert_eq!(
            classify_meeting("zoom.us/j/12345678901", None),
            MeetingProvider::Zoom
        );
    }

    #[test]
    fn uppercase_host_and_scheme() {
        assert_eq!(
            classify_meeting("HTTPS://MEET.GOOGLE.COM/abc-defg-hij", None),
            MeetingProvider::GoogleMeet
        );
    }

    #[test]
    fn uppercase_bare_teams() {
        assert_eq!(
            classify_meeting("Teams.Microsoft.Com/Live/Meet", None),
            MeetingProvider::MicrosoftTeams
        );
    }

    #[test]
    fn port_suffix_ignored() {
        assert_eq!(
            classify_meeting("https://meet.google.com:443/abc-defg", None),
            MeetingProvider::GoogleMeet
        );
    }

    // ── Query / fragment / tracker stripping (pinned) ──────────────────────

    #[test]
    fn query_and_fragment_stripped_pinned_case() {
        assert_eq!(
            classify_meeting("https://zoom.us/j/123?pwd=abc#frag", None),
            MeetingProvider::Zoom
        );
    }

    #[test]
    fn tracker_query_ignored() {
        assert_eq!(
            classify_meeting(
                "https://teams.microsoft.com/live/meet/abc?utm_source=cal&utm_medium=email#token",
                None
            ),
            MeetingProvider::MicrosoftTeams
        );
    }

    #[test]
    fn surrounding_whitespace_tolerated() {
        assert_eq!(
            classify_meeting("  https://whereby.com/room  ", None),
            MeetingProvider::Whereby
        );
    }

    #[test]
    fn plain_slack_link_is_not_a_huddle() {
        // Only slack.com/huddle classifies as Slack; other Slack pages do not.
        assert_eq!(
            classify_meeting("https://slack.com/home", None),
            MeetingProvider::Other
        );
    }

    // ── Hint rules (pinned precedence) ─────────────────────────────────────

    #[test]
    fn hint_only_resolves_provider() {
        assert_eq!(classify_meeting("", Some("Google Meet")), MeetingProvider::GoogleMeet);
        assert_eq!(classify_meeting("", Some("Zoom")), MeetingProvider::Zoom);
        assert_eq!(
            classify_meeting("", Some("Microsoft Teams")),
            MeetingProvider::MicrosoftTeams
        );
        assert_eq!(classify_meeting("", Some("huddle")), MeetingProvider::Slack);
    }

    #[test]
    fn hint_url_disagree_url_wins() {
        assert_eq!(
            classify_meeting("https://zoom.us/j/123", Some("Google Meet")),
            MeetingProvider::Zoom
        );
        assert_eq!(
            classify_meeting("https://meet.google.com/abc", Some("BlueJeans meeting")),
            MeetingProvider::GoogleMeet
        );
    }

    #[test]
    fn hint_url_agree_provider() {
        assert_eq!(
            classify_meeting("https://meet.google.com/abc", Some("Google Meet")),
            MeetingProvider::GoogleMeet
        );
        assert_eq!(
            classify_meeting("https://us02web.zoom.us/j/1", Some("Zoom Meeting")),
            MeetingProvider::Zoom
        );
    }

    #[test]
    fn unknown_url_falls_back_to_hint() {
        assert_eq!(
            classify_meeting("https://some-unknown-host.example/j", Some("Webex")),
            MeetingProvider::Webex
        );
    }

    #[test]
    fn garbage_url_and_garbage_hint_are_other() {
        assert_eq!(
            classify_meeting("not even a url", Some("chat thing")),
            MeetingProvider::Other
        );
    }

    #[test]
    fn empty_everything_is_other() {
        assert_eq!(classify_meeting("", None), MeetingProvider::Other);
        assert_eq!(classify_meeting("", Some("   ")), MeetingProvider::Other);
    }

    // ── Labels & action tokens (pinned table) ──────────────────────────────

    #[test]
    fn labels_are_english_neutral_names() {
        assert_eq!(MeetingProvider::GoogleMeet.label(), "Google Meet");
        assert_eq!(MeetingProvider::MicrosoftTeams.label(), "Microsoft Teams");
        assert_eq!(MeetingProvider::Zoom.label(), "Zoom");
        assert_eq!(MeetingProvider::Webex.label(), "Webex");
        assert_eq!(MeetingProvider::Slack.label(), "Slack");
        assert_eq!(MeetingProvider::Jitsi.label(), "Jitsi");
        assert_eq!(MeetingProvider::Whereby.label(), "Whereby");
        assert_eq!(MeetingProvider::GoToMeeting.label(), "GoToMeeting");
        assert_eq!(MeetingProvider::BlueJeans.label(), "BlueJeans");
        assert_eq!(MeetingProvider::Discord.label(), "Discord");
        assert_eq!(MeetingProvider::Hangouts.label(), "Hangouts");
        assert_eq!(MeetingProvider::MicrosoftLoop.label(), "Microsoft Loop");
        assert_eq!(MeetingProvider::Other.label(), "Other");
    }

    #[test]
    fn action_token_mapping_pinned_table() {
        assert_eq!(provider_for_action_hint(MeetingProvider::GoogleMeet), "meet");
        assert_eq!(provider_for_action_hint(MeetingProvider::MicrosoftTeams), "teams");
        assert_eq!(provider_for_action_hint(MeetingProvider::Zoom), "zoom");
        assert_eq!(provider_for_action_hint(MeetingProvider::Webex), "webex");
        assert_eq!(provider_for_action_hint(MeetingProvider::Slack), "slack");
        assert_eq!(provider_for_action_hint(MeetingProvider::Jitsi), "jitsi");
        assert_eq!(provider_for_action_hint(MeetingProvider::Whereby), "whereby");
        assert_eq!(provider_for_action_hint(MeetingProvider::GoToMeeting), "gotomeeting");
        assert_eq!(provider_for_action_hint(MeetingProvider::BlueJeans), "bluejeans");
        assert_eq!(provider_for_action_hint(MeetingProvider::Discord), "discord");
        assert_eq!(provider_for_action_hint(MeetingProvider::Hangouts), "hangouts");
        assert_eq!(provider_for_action_hint(MeetingProvider::MicrosoftLoop), "loop");
        // Other → "video" matches the select_primary_action fallback.
        assert_eq!(provider_for_action_hint(MeetingProvider::Other), "video");
    }

    #[test]
    fn action_tokens_are_unique() {
        let all = [
            MeetingProvider::GoogleMeet,
            MeetingProvider::MicrosoftTeams,
            MeetingProvider::Zoom,
            MeetingProvider::Webex,
            MeetingProvider::Slack,
            MeetingProvider::Jitsi,
            MeetingProvider::Whereby,
            MeetingProvider::GoToMeeting,
            MeetingProvider::BlueJeans,
            MeetingProvider::Discord,
            MeetingProvider::Hangouts,
            MeetingProvider::MicrosoftLoop,
            MeetingProvider::Other,
        ];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(provider_for_action_hint(*a), provider_for_action_hint(*b));
            }
        }
    }

    // ── Serde shape ────────────────────────────────────────────────────────

    #[test]
    fn serde_roundtrip_lowercase_variant() {
        let json = serde_json::to_string(&MeetingProvider::GoogleMeet).unwrap();
        assert_eq!(json, "\"googlemeet\"");
        let back: MeetingProvider = serde_json::from_str(&json).unwrap();
        assert_eq!(back, MeetingProvider::GoogleMeet);
    }
}
