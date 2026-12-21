//! OAuth 2.0 PKCE (RFC 7636 S256) helper tests — pure, no credentials and no
//! network I/O.

mod common;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use gcalendar_google::auth::{OAuthTokens, Pkce, SCOPES, build_authorize_url, make_state, parse_redirect};
use sha2::{Digest, Sha256};

/// Independent reference implementation of the RFC 7636 S256 challenge.
fn s256(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

#[test]
fn rfc7636_appendix_b_vector_matches_reference_s256() {
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    assert_eq!(s256(verifier), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
}

#[test]
fn pkce_new_uses_s256_and_base64url_no_padding() {
    let p = Pkce::new();
    assert_eq!(p.challenge, s256(&p.verifier));
    // 32 random bytes → 43 unreserved base64url characters (RFC 7636 §4.1
    // allows 43..=128; this crate uses the 256-bit entropy minimum length).
    assert_eq!(p.verifier.len(), 43);
    assert_eq!(p.challenge.len(), 43);
    for ch in p.verifier.chars() {
        assert!(
            ch.is_ascii_alphanumeric() || ch == '-' || ch == '_',
            "verifier contains non-unreserved char {ch:?}"
        );
    }
    for ch in p.challenge.chars() {
        assert!(
            ch.is_ascii_alphanumeric() || ch == '-' || ch == '_',
            "challenge contains non-unreserved char {ch:?}"
        );
    }
    assert!(!p.verifier.contains('='));
    assert!(!p.challenge.contains('='));
}

#[test]
fn pkce_new_is_random_per_call() {
    let a = Pkce::new();
    let b = Pkce::new();
    assert_ne!(a.verifier, b.verifier);
    assert_ne!(a.challenge, b.challenge);
}

#[test]
fn pkce_default_matches_new_semantics() {
    let p = Pkce::default();
    assert_eq!(p.challenge, s256(&p.verifier));
}

#[test]
fn make_state_is_random_base64url_128_bit() {
    let a = make_state();
    let b = make_state();
    assert_eq!(a.len(), 22, "16 random bytes encode to 22 base64url chars");
    assert_eq!(b.len(), 22);
    assert_ne!(a, b);
    assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    assert!(!a.contains('='));
}

#[test]
fn authorize_url_contains_all_required_oauth_params_and_scope() {
    let pkce = Pkce::new();
    let state = make_state();
    let url = build_authorize_url("my-client.apps.googleusercontent.com", 53682, &pkce, &state);

    let (base, query) = url.split_once('?').expect("authorize URL has a query string");
    assert_eq!(base, "https://accounts.google.com/o/oauth2/v2/auth");

    // Ensure no duplicate keys.
    let params = common::query_params(query);
    let unique: std::collections::HashSet<&str> = params.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(unique.len(), params.len(), "duplicate query keys in {url}");
    let get = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .unwrap_or_else(|| panic!("missing query param {key} in {url}"))
    };

    assert_eq!(get("client_id"), "my-client.apps.googleusercontent.com");
    assert_eq!(get("response_type"), "code");
    assert_eq!(get("redirect_uri"), "http://localhost:53682");
    assert_eq!(get("code_challenge"), pkce.challenge);
    assert_eq!(get("code_challenge_method"), "S256");
    assert_eq!(get("state"), state);
    assert_eq!(get("access_type"), "offline");
    assert_eq!(get("prompt"), "consent");

    // Scope: all four scopes, URL-encoded and space-separated.
    let scope = get("scope");
    let scopes: Vec<&str> = scope.split(' ').collect();
    assert_eq!(scopes.len(), 4, "scope = {scope:?}");
    assert!(scopes.contains(&"https://www.googleapis.com/auth/calendar"));
    assert!(scopes.contains(&"https://www.googleapis.com/auth/tasks"));
    assert!(scopes.contains(&"https://www.googleapis.com/auth/userinfo.profile"));
    assert!(scopes.contains(&"https://www.googleapis.com/auth/userinfo.email"));
    let raw = query
        .split('&')
        .find(|p| p.starts_with("scope="))
        .unwrap();
    assert!(!raw.contains(' '), "scope must not contain raw spaces: {raw}");
    assert!(raw.contains('+') || raw.contains("%20"), "scope spaces must be encoded");
    assert_eq!(
        SCOPES,
        "https://www.googleapis.com/auth/calendar \
https://www.googleapis.com/auth/tasks \
https://www.googleapis.com/auth/userinfo.profile \
https://www.googleapis.com/auth/userinfo.email"
    );
}

#[test]
fn authorize_url_encodes_client_id_and_state_reserved_chars() {
    let pkce = Pkce { verifier: "v".into(), challenge: "chal-123_abc".into() };
    let url = build_authorize_url("id with space&x=1/ü", 0, &pkce, "st&ate=1");
    let query = url.split_once('?').unwrap().1;
    let params = common::query_params(query);
    let get = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .unwrap()
    };
    assert_eq!(get("client_id"), "id with space&x=1/ü");
    assert_eq!(get("state"), "st&ate=1");
    assert_eq!(get("code_challenge"), "chal-123_abc");
    // redirect_uri port 0 is accepted verbatim by the URL builder.
    assert_eq!(get("redirect_uri"), "http://localhost:0");
    // Ampersand and equals in user-supplied values must be percent-encoded.
    assert!(query.contains("state=st%26ate%3D1"));
    assert!(query.contains("client_id=id+with+space%26x%3D1%2F%C3%BC"));
}

#[test]
fn parse_redirect_extracts_code_and_state_with_or_without_leading_question_mark() {
    for q in ["?code=abc&state=xyz", "code=abc&state=xyz", "??code=abc&state=xyz"] {
        let r = parse_redirect(q).unwrap_or_else(|| panic!("query {q:?}"));
        assert_eq!(r.code.as_deref(), Some("abc"), "query {q:?}");
        assert_eq!(r.state.as_deref(), Some("xyz"), "query {q:?}");
        assert!(r.error.is_none(), "query {q:?}");
    }
}

#[test]
fn parse_redirect_allows_extra_params_in_any_order() {
    let r = parse_redirect("?state=xyz&scope=calendar+tasks&code=4%2F0A&prompt=consent").unwrap();
    assert_eq!(r.code.as_deref(), Some("4%2F0A"));
    assert_eq!(r.state.as_deref(), Some("xyz"));
    // Later duplicate parameters win.
    let r = parse_redirect("?code=1&state=2&code=3&state=4").unwrap();
    assert_eq!(r.code.as_deref(), Some("3"));
    assert_eq!(r.state.as_deref(), Some("4"));
    // Values are returned verbatim (percent-encoded) — caller decodes if needed.
    let r = parse_redirect("?code=a%2Fb%3D&state=s%20t").unwrap();
    assert_eq!(r.code.as_deref(), Some("a%2Fb%3D"));
    assert_eq!(r.state.as_deref(), Some("s%20t"));
}

#[test]
fn parse_redirect_surfaces_rejections() {
    // Google bounces the loopback with `?error=...` (e.g. `access_denied`
    // when the OAuth client is in Testing status and the account is not a
    // registered test user) — the app must show the fix steps, not a
    // generic timeout.
    let r = parse_redirect("?error=access_denied&state=xyz").unwrap();
    assert_eq!(r.error.as_deref(), Some("access_denied"));
    assert_eq!(r.state.as_deref(), Some("xyz"));
    assert!(r.code.is_none());
}

#[test]
fn parse_redirect_returns_none_on_missing_or_malformed_parts() {
    assert_eq!(parse_redirect(""), None);
    assert_eq!(parse_redirect("?"), None);
    // A state-only or code-only query is a (partial) redirect now, not
    // "no usable response" — the caller decides (the csrf branch).
    let r = parse_redirect("state=xyz").unwrap();
    assert!(r.code.is_none() && r.error.is_none());
    assert_eq!(parse_redirect("code=abc").unwrap().code.as_deref(), Some("abc"));
    assert_eq!(parse_redirect("?code=abc&state=").unwrap().code.as_deref(), Some("abc"));
    // A parameter without '=' aborts parsing and yields None.
    assert_eq!(parse_redirect("?code=abc&state=xyz&flag"), None);
}

#[test]
fn oauth_tokens_serde_defaults_and_round_trip() {
    let t: OAuthTokens = serde_json::from_str(r#"{"access_token":"a"}"#).unwrap();
    assert_eq!(t.access_token, "a");
    assert!(t.refresh_token.is_none());
    assert_eq!(t.expires_at, 0);

    let full = OAuthTokens {
        access_token: "a".into(),
        refresh_token: Some("r".into()),
        expires_at: 1_800_000_000,
    };
    let json = serde_json::to_string(&full).unwrap();
    assert!(json.contains("\"access_token\":\"a\""));
    assert!(json.contains("\"refresh_token\":\"r\""));
    assert!(json.contains("\"expires_at\":1800000000"));
    assert_eq!(serde_json::from_str::<OAuthTokens>(&json).unwrap(), full);
}

#[test]
fn oauth_tokens_expiry_boundaries() {
    // expires_at == 0 means "unknown" → always expired.
    let unknown = OAuthTokens { access_token: "a".into(), refresh_token: None, expires_at: 0 };
    assert!(unknown.is_expired(0));
    assert!(unknown.is_expired(-1));

    let t = OAuthTokens { access_token: "a".into(), refresh_token: None, expires_at: 100 };
    // 30-second early refresh margin.
    assert!(t.is_expired(70));
    assert!(!t.is_expired(69));
    assert!(!t.is_expired(0));
    assert!(t.is_expired(71));
    assert!(t.is_expired(100));
}
