//! OAuth 2.0 Authorization Code + PKCE S256 with loopback redirect
//! (spec §5.5). One OAuth client per install; per-account grants keyed by
//! `account:<uuid>/oauth_tokens` in the OS keyring. The install's client
//! credentials resolve keyring-first (wizard-stored) then environment —
//! see [`client_credentials`].

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use gcalendar_native::{OAuthClientCreds, KEYRING_OAUTH_CLIENT_KEY, KEYRING_SERVICE};

pub const SCOPES: &str = "https://www.googleapis.com/auth/calendar \
https://www.googleapis.com/auth/tasks \
https://www.googleapis.com/auth/userinfo.profile \
https://www.googleapis.com/auth/userinfo.email";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    /// RFC 7636 S256: challenge = BASE64URL(SHA256(verifier)).
    pub fn new() -> Self {
        let raw: [u8; 32] = rand::random();
        let verifier = URL_SAFE_NO_PAD.encode(raw);
        let mut hasher = Sha256::new();
        hasher.update(verifier.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());
        Pkce { verifier, challenge }
    }
}

impl Default for Pkce {
    fn default() -> Self {
        Self::new()
    }
}

pub fn make_state() -> String {
    let raw: [u8; 16] = rand::random();
    URL_SAFE_NO_PAD.encode(raw)
}

/// Tokens kept in the OS keyring — never in SQLite or logs. `Debug` is
/// manual so accidental `{:?}` logging cannot leak token material.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct OAuthTokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// epoch seconds of expiry; 0 = unknown
    #[serde(default)]
    pub expires_at: i64,
}

impl std::fmt::Debug for OAuthTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthTokens")
            .field("access_token", &"<redacted>")
            .field("refresh_token", &self.refresh_token.as_ref().map(|_| "<redacted>"))
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl OAuthTokens {
    pub fn is_expired(&self, now_epoch: i64) -> bool {
        // refresh slightly early to avoid boundary races
        self.expires_at == 0 || now_epoch >= self.expires_at - 30
    }
}

// ---------- install client credentials (task B7) ----------
//
// Resolution precedence (the contract the shells rely on):
//   1. the OS keyring — `oauth_client` under `KEYRING_SERVICE`, written by
//      the in-app credentials wizard (src/main.rs);
//   2. the `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` environment variables
//      (back-compat for scripted/CI setups; the secret may be blank for a
//      public client — SECURITY.md).
// The IO itself is thin (one keyring read + two env reads); the ordering
// rules live in the pure `resolve_client_credentials` so they are unit-
// testable without touching the OS store or the process environment.

/// Environment variable names for the back-compat client-credentials
/// fallback (documented in README / SECURITY.md / docs/LIVE-OAUTH.md).
pub const ENV_CLIENT_ID: &str = "GOOGLE_CLIENT_ID";
pub const ENV_CLIENT_SECRET: &str = "GOOGLE_CLIENT_SECRET";

/// Placeholder the shells substitute when no client id is configured. A
/// client id equal to this counts as *not configured*: sign-in blocks with
/// `login.needs_creds` (the docs pin this sentinel).
pub const CLIENT_ID_PLACEHOLDER: &str = "GCAL_CLIENT_ID";
/// Placeholder secret the shells used to substitute; treated as blank
/// (public client) rather than sent verbatim to Google.
pub const CLIENT_SECRET_PLACEHOLDER: &str = "GCAL_CLIENT_SECRET";

/// The wizard-stored client credentials from the OS keyring (`oauth_client`
/// under [`KEYRING_SERVICE`]). `None` = absent, unreadable or unparsable —
/// callers fall through to the environment.
pub fn load_keyring_client() -> Option<OAuthClientCreds> {
    // Lazy first-touch migration of legacy plaintext token files: this path
    // runs before any auth action in the shipped eframe shell (and the Tauri
    // shell also runs it eagerly at startup), so upgrade users land in the
    // keyring without a UI change.
    crate::token_store::migrate_legacy_tokens_once();
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_OAUTH_CLIENT_KEY).ok()?;
    let raw = entry.get_password().ok()?;
    serde_json::from_str(&raw).ok()
}

/// Client credentials from the environment only (back-compat path).
pub fn env_client() -> Option<OAuthClientCreds> {
    resolve_client_credentials(
        None,
        std::env::var(ENV_CLIENT_ID).ok(),
        std::env::var(ENV_CLIENT_SECRET).ok(),
    )
}

/// The install's Google OAuth client credentials.
///
/// **Precedence (contract):** the keyring `oauth_client` entry wins; when it
/// is absent (or carries a blank client id) the `GOOGLE_CLIENT_ID` /
/// `GOOGLE_CLIENT_SECRET` environment variables are used instead. `None` =
/// nothing configured anywhere: sign-in blocks with `login.needs_creds` and
/// the shell opens the credentials wizard.
pub fn client_credentials() -> Option<OAuthClientCreds> {
    resolve_client_credentials(
        load_keyring_client(),
        std::env::var(ENV_CLIENT_ID).ok(),
        std::env::var(ENV_CLIENT_SECRET).ok(),
    )
}

/// Pure precedence resolution — keyring first, then environment (see the
/// [`client_credentials`] doc for the contract this implements).
///
/// Rules pinned by the unit tests below:
/// - a keyring entry with a non-blank client id always wins over env;
/// - a keyring entry with a blank client id falls through to env;
/// - an env id that is blank or the [`CLIENT_ID_PLACEHOLDER`] sentinel
///   counts as "not configured";
/// - a missing/blank secret is fine (public client), and the
///   [`CLIENT_SECRET_PLACEHOLDER`] sentinel is treated as blank.
pub fn resolve_client_credentials(
    keyring: Option<OAuthClientCreds>,
    env_id: Option<String>,
    env_secret: Option<String>,
) -> Option<OAuthClientCreds> {
    if let Some(c) = keyring
        && !c.client_id.trim().is_empty()
    {
        return Some(c);
    }
    let id = env_id.unwrap_or_default();
    let id = id.trim();
    if id.is_empty() || id == CLIENT_ID_PLACEHOLDER {
        return None;
    }
    let secret = env_secret.unwrap_or_default();
    let secret = if secret.trim() == CLIENT_SECRET_PLACEHOLDER {
        String::new()
    } else {
        secret
    };
    Some(OAuthClientCreds {
        client_id: id.to_string(),
        client_secret: secret,
    })
}

pub fn build_authorize_url(client_id: &str, port: u16, pkce: &Pkce, state: &str) -> String {
    format!(
        "https://accounts.google.com/o/oauth2/v2/auth?\
client_id={}&response_type=code&redirect_uri=http%3A%2F%2Flocalhost%3A{port}\
&code_challenge={}&code_challenge_method=S256&state={}&scope={}&access_type=offline&prompt=consent",
        urlenc(client_id),
        pkce.challenge,
        urlenc(state),
        urlenc(SCOPES),
    )
}

fn urlenc(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || "-_.".contains(c) {
            out.push(c);
        } else if c == ' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

/// One loopback redirect the browser sent back (RFC 8252 §7.3): a success
/// (`code` + `state`) or a rejection (`error` + `state`, e.g.
/// `access_denied` when the OAuth client is in Testing status and the
/// account is not a registered test user).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Redirect {
    /// Authorization code — only on success.
    pub code: Option<String>,
    /// The echoed `state` — present on success and on rejections alike.
    pub state: Option<String>,
    /// The OAuth error code (`access_denied`, `invalid_request`, …) —
    /// only on rejection.
    pub error: Option<String>,
}

/// Parse the loopback callback query (`?code=..&state=..`, or
/// `?error=..&state=..` on a rejection).
pub fn parse_redirect(query: &str) -> Option<Redirect> {
    let q = query.trim_start_matches('?');
    let mut code = None;
    let mut state = None;
    let mut error = None;
    for pair in q.split('&') {
        let (k, v) = pair.split_once('=')?;
        match k {
            "code" => code = Some(v.to_string()),
            "state" => state = Some(v.to_string()),
            "error" => error = Some(v.to_string()),
            _ => {}
        }
    }
    // A redirect carrying none of the three parameters is not a usable
    // loopback response (the old behaviour returned None for it too).
    if code.is_none() && state.is_none() && error.is_none() {
        return None;
    }
    Some(Redirect { code, state, error })
}

/// Blocking loopback listener: waits for one GET on the ephemeral port.
pub fn wait_loopback(port: u16, timeout_ms: u64) -> Option<Redirect> {
    let addr = format!("127.0.0.1:{port}");
    let listener = std::net::TcpListener::bind(&addr).ok()?;
    listener.set_nonblocking(false).ok()?;
    let (mut stream, _) = listener.accept().ok()?;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(timeout_ms)));
    let mut buf = [0u8; 4096];
    let n = std::io::Read::read(&mut stream, &mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf[..n]).to_string();
    let line = text.lines().next()?.trim();
    // "GET /?code=..&state=.. HTTP/1.1"
    let rest = line.strip_prefix("GET ")?.strip_prefix("/")?;
    let query = rest.split(' ').next().unwrap_or(rest);
    let res = parse_redirect(query);
    let _ = std::io::Write::write_all(
        &mut stream,
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
    );
    res
}

/// Exchange the authorization code for tokens (loopback redirect, RFC 8252).
pub async fn exchange_code(
    http: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
    code: &str,
    verifier: &str,
    port: u16,
) -> Result<OAuthTokens, String> {
    let resp = http
        .post(crate::client::TOKEN_URL)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("code_verifier", verifier),
            ("redirect_uri", &format!("http://localhost:{port}")),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let body: serde_json::Value = resp.json().await.unwrap_or_default();
    if status != 200 {
        let msg = body
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("token exchange failed")
            .to_string();
        return Err(msg);
    }
    let expires_in = body.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(3599);
    Ok(OAuthTokens {
        access_token: body.get("access_token").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        refresh_token: body.get("refresh_token").and_then(|v| v.as_str()).map(str::to_string),
        expires_at: chrono::Utc::now().timestamp() + expires_in,
    })
}

/// Profile for the account row (`/userinfo` on the same token).
pub async fn fetch_userinfo(
    http: &reqwest::Client,
    access_token: &str,
) -> Result<(String, Option<String>), String> {
    let resp = http
        .get("https://www.googleapis.com/oauth2/v3/userinfo")
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let body: serde_json::Value = resp.json().await.unwrap_or_default();
    let email = body.get("email").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let name = body.get("name").and_then(|v| v.as_str()).map(str::to_string);
    Ok((email, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_rfc7636_example() {
        // RFC 7636 appendix B vector.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let mut hasher = Sha256::new();
        hasher.update(verifier.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn pkce_new_is_s256_consistent() {
        let p = Pkce::new();
        let mut hasher = Sha256::new();
        hasher.update(p.verifier.as_bytes());
        assert_eq!(p.challenge, URL_SAFE_NO_PAD.encode(hasher.finalize()));
        assert!(!p.verifier.contains('='));
    }

    #[test]
    fn authorize_url_has_required_params() {
        let p = Pkce::new();
        let u = build_authorize_url("cid", 53000, &p, "st");
        for token in [
            "client_id=cid",
            "response_type=code",
            "redirect_uri=http%3A%2F%2Flocalhost%3A53000",
            &format!("code_challenge={}", p.challenge),
            "code_challenge_method=S256",
            "state=st",
            "access_type=offline",
        ] {
            assert!(u.contains(token), "missing {token} in {u}");
        }
    }

    #[test]
    fn redirect_parse() {
        let r = parse_redirect("?code=4%2Fabc&state=xyz").unwrap();
        assert_eq!(r.code.as_deref(), Some("4%2Fabc"));
        assert_eq!(r.state.as_deref(), Some("xyz"));
        assert!(r.error.is_none());
        // A state-only query is a (malformed) redirect, not "no redirect".
        let r = parse_redirect("state=1").unwrap();
        assert_eq!(r.state.as_deref(), Some("1"));
        assert!(r.code.is_none() && r.error.is_none());
        // An empty query still means "no usable loopback response".
        assert!(parse_redirect("").is_none());
    }

    #[test]
    fn redirect_parse_rejection() {
        // What the consent screen bounces back with when the client is in
        // Testing status and the account is not a test user (the 403
        // access_denied the user saw on Windows).
        let r = parse_redirect("?error=access_denied&state=xyz").unwrap();
        assert_eq!(r.error.as_deref(), Some("access_denied"));
        assert!(r.code.is_none());
        assert_eq!(r.state.as_deref(), Some("xyz"));
    }

    #[test]
    fn loopback_callback_roundtrip() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::thread::spawn(move || {
            use std::io::Write;
            std::thread::sleep(std::time::Duration::from_millis(200));
            let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
            let _ = write!(
                s,
                "GET /?code=4%2Fabc&state=xyz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
            );
        });
        let r = wait_loopback(port, 3_000).unwrap();
        assert_eq!(r.code.as_deref(), Some("4%2Fabc"));
        assert_eq!(r.state.as_deref(), Some("xyz"));
        assert!(r.error.is_none());
    }

    #[test]
    fn expiry_is_early() {
        let t = OAuthTokens { access_token: "a".into(), refresh_token: None, expires_at: 100 };
        assert!(t.is_expired(70)); // within 30s margin
        assert!(!t.is_expired(60));
    }

    // ---- client-credentials precedence (task B7) ----
    //
    // The pure resolver is tested directly: no live keyring and no process
    // environment is touched here (the OS store belongs to the shells, and
    // mutating env vars in parallel tests would race).

    #[test]
    fn keyring_credentials_win_over_env() {
        let keyring = Some(OAuthClientCreds {
            client_id: "kr-id".into(),
            client_secret: "kr-secret".into(),
        });
        let got = resolve_client_credentials(
            keyring.clone(),
            Some("env-id".into()),
            Some("env-secret".into()),
        );
        assert_eq!(got, keyring, "the wizard-stored entry must win");
    }

    #[test]
    fn env_fallback_when_keyring_absent() {
        let got = resolve_client_credentials(
            None,
            Some("env-id".into()),
            Some("env-secret".into()),
        );
        assert_eq!(
            got,
            Some(OAuthClientCreds {
                client_id: "env-id".into(),
                client_secret: "env-secret".into(),
            })
        );
        // public client: a missing secret is fine and stays blank
        let got = resolve_client_credentials(None, Some("env-id".into()), None).unwrap();
        assert_eq!(got.client_id, "env-id");
        assert_eq!(got.client_secret, "");
    }

    #[test]
    fn blank_keyring_entry_falls_through_to_env() {
        let blank = Some(OAuthClientCreds { client_id: "   ".into(), client_secret: "s".into() });
        let got =
            resolve_client_credentials(blank, Some("env-id".into()), Some("env-secret".into()));
        assert_eq!(got.unwrap().client_id, "env-id");
    }

    #[test]
    fn placeholders_and_blanks_count_as_unconfigured() {
        // nothing anywhere
        assert!(resolve_client_credentials(None, None, None).is_none());
        // the env-id sentinel (what the shells substituted pre-wizard) is
        // "not configured", not a real client
        assert!(resolve_client_credentials(
            None,
            Some(CLIENT_ID_PLACEHOLDER.into()),
            None
        )
        .is_none());
        assert!(resolve_client_credentials(None, Some("  ".into()), None).is_none());
        // the env-secret sentinel is treated as blank (public client), not
        // sent verbatim to Google
        let got = resolve_client_credentials(
            None,
            Some("real-id".into()),
            Some(CLIENT_SECRET_PLACEHOLDER.into()),
        )
        .unwrap();
        assert_eq!(got.client_secret, "");
        // ids are trimmed; secrets are kept verbatim once past the sentinel
        let got = resolve_client_credentials(
            None,
            Some(" real-id ".into()),
            Some(" s3cret ".into()),
        )
        .unwrap();
        assert_eq!(got.client_id, "real-id");
        assert_eq!(got.client_secret, " s3cret ");
    }
}
