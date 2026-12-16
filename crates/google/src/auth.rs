//! OAuth 2.0 Authorization Code + PKCE S256 with loopback redirect
//! (spec §5.5). One OAuth client per install; per-account grants keyed by
//! `account:<uuid>/oauth_tokens` in the OS keyring.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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

/// Tokens kept in the OS keyring — never in SQLite or logs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct OAuthTokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// epoch seconds of expiry; 0 = unknown
    #[serde(default)]
    pub expires_at: i64,
}

impl OAuthTokens {
    pub fn is_expired(&self, now_epoch: i64) -> bool {
        // refresh slightly early to avoid boundary races
        self.expires_at == 0 || now_epoch >= self.expires_at - 30
    }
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

/// Parse the loopback callback query (`?code=..&state=..`).
pub fn parse_redirect(query: &str) -> Option<(String, String)> {
    let q = query.trim_start_matches('?');
    let mut code = None;
    let mut state = None;
    for pair in q.split('&') {
        let (k, v) = pair.split_once('=')?;
        match k {
            "code" => code = Some(v.to_string()),
            "state" => state = Some(v.to_string()),
            _ => {}
        }
    }
    Some((code?, state?))
}

/// Blocking loopback listener: waits for one GET on the ephemeral port.
pub fn wait_loopback(port: u16, timeout_ms: u64) -> Option<(String, String)> {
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
        let (code, state) = parse_redirect("?code=4%2Fabc&state=xyz").unwrap();
        assert_eq!(code, "4%2Fabc");
        assert_eq!(state, "xyz");
        assert!(parse_redirect("state=1").is_none());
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
        let (code, state) = wait_loopback(port, 3_000).unwrap();
        assert_eq!(code, "4%2Fabc");
        assert_eq!(state, "xyz");
    }

    #[test]
    fn expiry_is_early() {
        let t = OAuthTokens { access_token: "a".into(), refresh_token: None, expires_at: 100 };
        assert!(t.is_expired(70)); // within 30s margin
        assert!(!t.is_expired(60));
    }
}
