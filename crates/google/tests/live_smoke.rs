//! Live smoke against the real Google endpoints (spec §5.5/§5.6).
//!
//! Gated on `GCAL_LIVE=1` so CI/offline runs skip it cheaply. It proves the
//! rustls TLS path, the JSON error mapping, and the 401 / `invalid_grant`
//! classifications the sync engine relies on:
//!
//! * a bogus bearer on `calendarList` must come back as `Api(401)` — the
//!   "refresh once" trigger in `gcalendar-sync`;
//! * a bogus client at the token endpoint must come back as `Api(400/401)`;
//! * a real client with a bogus refresh token must come back as
//!   `Reauth("invalid_grant")` — the per-account `reauth` state (spec §5.5).

use gcalendar_google::auth::OAuthTokens;
use gcalendar_google::client::{GoogleApi, GoogleError, HttpGoogle};

fn live() -> bool {
    std::env::var("GCAL_LIVE").is_ok_and(|v| v == "1")
}

fn fake_tokens() -> OAuthTokens {
    OAuthTokens {
        access_token: "gcalendar-live-smoke-bearer".into(),
        refresh_token: None,
        expires_at: 0,
    }
}

#[tokio::test]
async fn live_bogus_bearer_is_api_401() {
    if !live() {
        eprintln!("skipped (set GCAL_LIVE=1 to run against the real API)");
        return;
    }
    let http = HttpGoogle::new();
    let err = http.calendar_list(&fake_tokens(), None).await.expect_err("network required");
    match err {
        GoogleError::Api { status, .. } => assert_eq!(status, 401, "bogus bearer must map to Api(401)"),
        e => panic!("expected Api(401), got {e}"),
    }
}

#[tokio::test]
async fn live_bogus_client_at_token_endpoint_is_api_error() {
    if !live() {
        eprintln!("skipped (set GCAL_LIVE=1 to run against the real API)");
        return;
    }
    let http = HttpGoogle::new();
    let err = http
        .refresh("gcalendar-live-smoke-client", "gcalendar-live-smoke-secret", "gcalendar-live-smoke-refresh")
        .await
        .expect_err("network required");
    match err {
        GoogleError::Api { status, message, .. } => {
            assert!(matches!(status, 400 | 401), "unexpected status {status}: {message}");
        }
        e => panic!("expected an Api error, got {e}"),
    }
}

#[tokio::test]
async fn live_invalid_grant_maps_to_reauth() {
    if !live() {
        eprintln!("skipped (set GCAL_LIVE=1 to run against the real API)");
        return;
    }
    let (Some(cid), Some(sec)) = (
        std::env::var("GOOGLE_CLIENT_ID").ok(),
        std::env::var("GOOGLE_CLIENT_SECRET").ok(),
    ) else {
        eprintln!("skipped: GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET unset");
        return;
    };
    let http = HttpGoogle::new();
    let err = http
        .refresh(&cid, &sec, "gcalendar-live-smoke-bogus-refresh")
        .await
        .expect_err("network required");
    match err {
        GoogleError::Reauth(code) => assert_eq!(code, "invalid_grant"),
        e => panic!("expected Reauth(invalid_grant), got {e}"),
    }
}
