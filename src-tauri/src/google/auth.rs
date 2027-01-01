use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::google::calendar_api::{diagnostic_body, error_message_from_body};
use crate::i18n::strings_for;
use crate::models::{AppError, Language, OAuthConnectionState, OAuthStatusDto};

pub const KEYRING_SERVICE: &str = "com.gcalendar.desktop";
pub const LEGACY_KEYRING_SERVICE: &str = "com.gcalender.desktop";
/// Install-wide OAuth client credentials (shared with the eframe shell).
pub const KEY_CLIENT_CREDS: &str = "oauth_client";
/// Pre-overlay wizard key (camelCase JSON), migrated on first read.
pub const LEGACY_CLIENT_CREDS_KEY: &str = "google_oauth_client";
pub const KEY_OAUTH_TOKENS: &str = "google_oauth_tokens";
pub const GOOGLE_AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const GOOGLE_TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
pub const GOOGLE_USERINFO_ENDPOINT: &str = "https://www.googleapis.com/oauth2/v2/userinfo";

/// Environment fallback names pinned by docs/LIVE-OAUTH.md + SECURITY.md.
pub const ENV_CLIENT_ID: &str = "GOOGLE_CLIENT_ID";
pub const ENV_CLIENT_SECRET: &str = "GOOGLE_CLIENT_SECRET";
/// Placeholder sentinels substituted by pre-wizard shells count as unconfigured.
pub const CLIENT_ID_PLACEHOLDER: &str = "GCAL_CLIENT_ID";
pub const CLIENT_SECRET_PLACEHOLDER: &str = "GCAL_CLIENT_SECRET";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleClientCredentials {
    #[serde(alias = "clientId")]
    pub client_id: String,
    #[serde(alias = "clientSecret")]
    pub client_secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredOAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: String,
    pub account_email: Option<String>,
    pub account_name: Option<String>,
    #[serde(default)]
    pub expired: bool,
}

pub trait CredentialStore: Send + Sync {
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError>;
    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError>;
    fn delete_secret(&self, key: &str) -> Result<(), AppError>;
}

#[derive(Default, Clone, Copy)]
pub struct KeyringStore;

pub fn read_with_legacy_fallback<F1, F2, F3>(
    read_primary: F1,
    read_legacy: F2,
    write_primary: F3,
) -> Result<Option<String>, AppError>
where
    F1: FnOnce() -> Result<Option<String>, AppError>,
    F2: FnOnce() -> Result<Option<String>, AppError>,
    F3: FnOnce(&str) -> Result<(), AppError>,
{
    if let Some(secret) = read_primary()? {
        return Ok(Some(secret));
    }
    if let Some(legacy_secret) = read_legacy()? {
        let _ = write_primary(&legacy_secret);
        return Ok(Some(legacy_secret));
    }
    Ok(None)
}

pub fn delete_with_legacy_cleanup<F1, F2>(
    mut delete_primary: F1,
    mut delete_legacy: F2,
) -> Result<(), AppError>
where
    F1: FnMut() -> Result<(), AppError>,
    F2: FnMut() -> Result<(), AppError>,
{
    delete_primary()?;
    // Best-effort cleanup of legacy `com.gcalender.desktop` entry so
    // `read_with_legacy_fallback` cannot resurrect tokens after disconnect.
    let _ = delete_legacy();
    Ok(())
}

fn read_keyring_entry(service: &str, key: &str) -> Result<Option<String>, AppError> {
    let entry = keyring::Entry::new(service, key)
        .map_err(|e| AppError::auth(format!("Keyring entry error: {e}")))?;
    match entry.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(AppError::auth(format!("Keyring read error: {e}"))),
    }
}

fn delete_keyring_entry(service: &str, key: &str) -> Result<(), AppError> {
    let entry = keyring::Entry::new(service, key)
        .map_err(|e| AppError::auth(format!("Keyring entry error: {e}")))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(AppError::auth(format!("Keyring delete error: {e}"))),
    }
}

impl CredentialStore for KeyringStore {
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        read_with_legacy_fallback(
            || read_keyring_entry(KEYRING_SERVICE, key),
            || read_keyring_entry(LEGACY_KEYRING_SERVICE, key),
            |value| self.set_secret(key, value),
        )
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, key)
            .map_err(|e| AppError::auth(format!("Keyring entry error: {e}")))?;
        entry
            .set_password(value)
            .map_err(|e| AppError::auth(format!("Keyring write error: {e}")))
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        delete_with_legacy_cleanup(
            || delete_keyring_entry(KEYRING_SERVICE, key),
            || delete_keyring_entry(LEGACY_KEYRING_SERVICE, key),
        )
    }
}

#[derive(Default, Clone)]
pub struct MemoryCredentialStore {
    data: Arc<Mutex<HashMap<String, String>>>,
}

impl CredentialStore for MemoryCredentialStore {
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        let map = self.data.lock().map_err(|_| AppError::internal("Lock poisoned"))?;
        Ok(map.get(key).cloned())
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        let mut map = self.data.lock().map_err(|_| AppError::internal("Lock poisoned"))?;
        map.insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        let mut map = self.data.lock().map_err(|_| AppError::internal("Lock poisoned"))?;
        map.remove(key);
        Ok(())
    }
}

pub fn generate_pkce_pair() -> (String, String) {
    let mut verifier_bytes = [0u8; 32];
    rand::rng().fill(&mut verifier_bytes);
    let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(digest);
    (verifier, challenge)
}

pub fn generate_state() -> String {
    let mut state_bytes = [0u8; 16];
    rand::rng().fill(&mut state_bytes);
    URL_SAFE_NO_PAD.encode(state_bytes)
}

pub fn build_google_auth_url(
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    state: &str,
) -> Result<String, AppError> {
    let mut url = url::Url::parse(GOOGLE_AUTH_ENDPOINT)
        .map_err(|e| AppError::internal(format!("Invalid auth URL: {e}")))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair(
            "scope",
            "https://www.googleapis.com/auth/calendar https://www.googleapis.com/auth/tasks https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/userinfo.profile",
        )
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state);
    Ok(url.to_string())
}

fn preview_client_id(client_id: &str) -> String {
    if client_id.len() <= 20 {
        return client_id.to_string();
    }
    let prefix = &client_id[..10];
    let suffix = &client_id[client_id.len() - 10..];
    format!("{prefix}...{suffix}")
}

pub fn save_client_credentials(
    store: &dyn CredentialStore,
    client_id: &str,
    client_secret: &str,
) -> Result<(), AppError> {
    let id = client_id.trim();
    if id.is_empty() {
        return Err(AppError::validation(
            "Google OAuth Client ID is required — enter it in Settings or set GOOGLE_CLIENT_ID",
        ));
    }
    // Public clients carry no secret (SECURITY.md); only the client id gates sign-in.
    let secret = client_secret.trim();
    let json = serde_json::to_string(&GoogleClientCredentials {
        client_id: id.to_string(),
        client_secret: secret.to_string(),
    })?;
    store.set_secret(KEY_CLIENT_CREDS, &json)
}

pub fn load_client_credentials(
    store: &dyn CredentialStore,
) -> Result<Option<GoogleClientCredentials>, AppError> {
    match store.get_secret(KEY_CLIENT_CREDS)? {
        Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
        None => match store.get_secret(LEGACY_CLIENT_CREDS_KEY)? {
            Some(raw) => {
                let creds: GoogleClientCredentials = serde_json::from_str(&raw)?;
                if let Ok(canonical) = serde_json::to_string(&creds) {
                    let _ = store.set_secret(KEY_CLIENT_CREDS, &canonical);
                }
                Ok(Some(creds))
            }
            None => Ok(None),
        },
    }
}

/// Pure precedence resolution — keyring first, then environment.
/// Keyring entry with a non-blank client id wins; blank keyring id falls through
/// to env; env placeholder/blank id counts as unconfigured; placeholder secret
/// is treated as blank (public client); env id is trimmed and secret kept verbatim.
pub fn resolve_client_credentials(
    keyring: Option<GoogleClientCredentials>,
    env_id: Option<String>,
    env_secret: Option<String>,
) -> Option<GoogleClientCredentials> {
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
    Some(GoogleClientCredentials {
        client_id: id.to_string(),
        client_secret: secret,
    })
}

/// Install client credentials with overlay precedence: keyring `oauth_client`
/// entry first (migrating the legacy wizard key if present), then the
/// `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` environment fallback.
pub fn client_credentials(store: &dyn CredentialStore) -> Option<GoogleClientCredentials> {
    let keyring = load_client_credentials(store).ok().flatten();
    resolve_client_credentials(
        keyring,
        std::env::var(ENV_CLIENT_ID).ok(),
        std::env::var(ENV_CLIENT_SECRET).ok(),
    )
}

pub fn save_oauth_tokens(
    store: &dyn CredentialStore,
    tokens: &StoredOAuthTokens,
) -> Result<(), AppError> {
    let json = serde_json::to_string(tokens)?;
    store.set_secret(KEY_OAUTH_TOKENS, &json)
}

pub fn load_oauth_tokens(
    store: &dyn CredentialStore,
) -> Result<Option<StoredOAuthTokens>, AppError> {
    match store.get_secret(KEY_OAUTH_TOKENS)? {
        Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
        None => Ok(None),
    }
}

pub fn clear_oauth_tokens(store: &dyn CredentialStore) -> Result<(), AppError> {
    store.delete_secret(KEY_OAUTH_TOKENS)
}

pub fn load_oauth_status(store: &dyn CredentialStore) -> Result<OAuthStatusDto, AppError> {
    let creds = client_credentials(store);
    let tokens = load_oauth_tokens(store)?;

    let (state, account_email, account_name) = match tokens {
        Some(t) if t.expired => (
            OAuthConnectionState::Expired,
            t.account_email,
            t.account_name,
        ),
        Some(t) => (
            OAuthConnectionState::Connected,
            t.account_email,
            t.account_name,
        ),
        None => (OAuthConnectionState::Disconnected, None, None),
    };

    Ok(OAuthStatusDto {
        state,
        account_email,
        account_name,
        has_client_credentials: creds.is_some(),
        client_id_preview: creds.map(|c| preview_client_id(&c.client_id)),
        last_error: None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthTokenOutcome {
    Valid(String),
    NotConnected,
    InvalidGrant(String),
}

#[derive(Debug, Deserialize)]
struct TokenEndpointResponse {
    access_token: String,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UserInfoResponse {
    email: Option<String>,
    name: Option<String>,
}

async fn post_form_urlencoded(
    http: &reqwest::Client,
    endpoint: &str,
    pairs: &[(&str, &str)],
) -> Result<(reqwest::StatusCode, String), AppError> {
    let encoded = {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        ser.extend_pairs(pairs.iter().copied());
        ser.finish()
    };

    let resp = http
        .post(endpoint)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(encoded)
        .send()
        .await
        .map_err(|e| AppError::network(format!("OAuth HTTP error: {e}")))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| AppError::network(format!("OAuth read error: {e}")))?;
    Ok((status, body))
}

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn callback_document(title: &str, body: &str) -> String {
    format!(
        "<html><body style='font-family:Segoe UI,sans-serif;padding:40px;text-align:center'>\
         <h2>{title}</h2><p>{body}</p></body></html>"
    )
}

fn success_callback_html(lang: Language) -> String {
    let s = strings_for(lang);
    callback_document(s.oauth_callback_success_title, s.oauth_callback_success_body)
}

fn error_callback_html(lang: Language, err: &str) -> String {
    let s = strings_for(lang);
    callback_document(s.oauth_callback_error_title, &escape_html(err))
}

pub async fn force_refresh_access_token(
    http: &reqwest::Client,
    store: &dyn CredentialStore,
    token_endpoint: &str,
) -> Result<AuthTokenOutcome, AppError> {
    let Some(mut tokens) = load_oauth_tokens(store)? else {
        return Ok(AuthTokenOutcome::NotConnected);
    };
    let Some(refresh_token) = tokens.refresh_token.clone() else {
        tokens.expired = true;
        save_oauth_tokens(store, &tokens)?;
        return Ok(AuthTokenOutcome::InvalidGrant(
            "Missing refresh token".to_string(),
        ));
    };

    let creds = client_credentials(store)
        .ok_or_else(|| AppError::auth("Missing Google OAuth client credentials"))?;

    let (status, body) = post_form_urlencoded(
        http,
        token_endpoint,
        &[
            ("client_id", creds.client_id.as_str()),
            ("client_secret", creds.client_secret.as_str()),
            ("refresh_token", refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ],
    )
    .await?;

    if status.is_success() {
        let parsed: TokenEndpointResponse = serde_json::from_str(&body)
            .map_err(|e| AppError::internal(format!("{} ({e})", diagnostic_body(&body))))?;
        let ttl = parsed.expires_in.unwrap_or(3600).max(60);
        tokens.access_token = parsed.access_token.clone();
        if let Some(rt) = parsed.refresh_token {
            tokens.refresh_token = Some(rt);
        }
        tokens.expires_at = (Utc::now() + ChronoDuration::seconds(ttl))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        tokens.expired = false;
        save_oauth_tokens(store, &tokens)?;
        return Ok(AuthTokenOutcome::Valid(tokens.access_token));
    }

    if body.contains("invalid_grant") || status.as_u16() == 400 || status.as_u16() == 401 {
        tokens.expired = true;
        save_oauth_tokens(store, &tokens)?;
        return Ok(AuthTokenOutcome::InvalidGrant(body));
    }

    Err(AppError::auth(format!(
        "Token refresh failed ({status}): {}",
        error_message_from_body(&body)
    )))
}

pub async fn ensure_valid_access_token(
    http: &reqwest::Client,
    store: &dyn CredentialStore,
    token_endpoint: &str,
) -> Result<AuthTokenOutcome, AppError> {
    let Some(tokens) = load_oauth_tokens(store)? else {
        return Ok(AuthTokenOutcome::NotConnected);
    };
    if tokens.expired {
        return Ok(AuthTokenOutcome::InvalidGrant(
            "OAuth session expired; reconnect required".to_string(),
        ));
    }

    if let Ok(exp) = DateTime::parse_from_rfc3339(&tokens.expires_at) {
        if exp.with_timezone(&Utc) > Utc::now() + ChronoDuration::seconds(60) {
            return Ok(AuthTokenOutcome::Valid(tokens.access_token));
        }
    }

    force_refresh_access_token(http, store, token_endpoint).await
}

pub async fn run_loopback_pkce_flow<F>(
    http: &reqwest::Client,
    store: &dyn CredentialStore,
    language: Language,
    open_browser: F,
) -> Result<OAuthStatusDto, AppError>
where
    F: FnOnce(&str) -> Result<(), AppError>,
{
    let creds = client_credentials(store).ok_or_else(|| {
        AppError::validation(
            "Google OAuth Client ID is required — enter it in Settings or set GOOGLE_CLIENT_ID",
        )
    })?;

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| AppError::auth(format!("Failed to bind OAuth loopback port: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| AppError::auth(format!("Failed to read loopback addr: {e}")))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let (code_verifier, code_challenge) = generate_pkce_pair();
    let expected_state = generate_state();
    let auth_url =
        build_google_auth_url(&creds.client_id, &redirect_uri, &code_challenge, &expected_state)?;

    open_browser(&auth_url)?;

    let (mut socket, _) = tokio::time::timeout(Duration::from_secs(180), listener.accept())
        .await
        .map_err(|_| AppError::auth("OAuth sign-in timed out waiting for browser callback"))?
        .map_err(|e| AppError::auth(format!("OAuth loopback accept failed: {e}")))?;

    let mut buf = [0u8; 4096];
    let n = socket
        .read(&mut buf)
        .await
        .map_err(|e| AppError::auth(format!("OAuth loopback read failed: {e}")))?;
    let req_str = String::from_utf8_lossy(&buf[..n]);
    let request_target = req_str
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");

    let callback_url = url::Url::parse(&format!("http://127.0.0.1:{port}{request_target}"))
        .map_err(|e| AppError::auth(format!("Invalid callback URI: {e}")))?;
    let params: HashMap<String, String> = callback_url.query_pairs().into_owned().collect();

    if let Some(err) = params.get("error") {
        let html = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n{}",
            error_callback_html(language, err)
        );
        let _ = socket.write_all(html.as_bytes()).await;
        return Err(AppError::auth(format!("Google OAuth error: {err}")));
    }

    if params.get("state").map(String::as_str) != Some(expected_state.as_str()) {
        let mismatch = strings_for(language).oauth_callback_state_mismatch;
        let response = format!(
            "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n{mismatch}"
        );
        let _ = socket.write_all(response.as_bytes()).await;
        return Err(AppError::auth("OAuth state mismatch"));
    }

    let code = params
        .get("code")
        .cloned()
        .ok_or_else(|| AppError::auth("Missing authorization code in callback"))?;

    let success_html = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n{}",
        success_callback_html(language)
    );
    let _ = socket.write_all(success_html.as_bytes()).await;
    drop(socket);

    let (status, body) = post_form_urlencoded(
        http,
        GOOGLE_TOKEN_ENDPOINT,
        &[
            ("code", code.as_str()),
            ("client_id", creds.client_id.as_str()),
            ("client_secret", creds.client_secret.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("code_verifier", code_verifier.as_str()),
            ("grant_type", "authorization_code"),
        ],
    )
    .await?;
    if !status.is_success() {
        return Err(AppError::auth(format!(
            "Token exchange failed ({status}): {body}"
        )));
    }

    let token_resp: TokenEndpointResponse = serde_json::from_str(&body)?;
    let ttl = token_resp.expires_in.unwrap_or(3600).max(60);
    let expires_at = (Utc::now() + ChronoDuration::seconds(ttl))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();

    let (account_email, account_name) = fetch_user_info(http, &token_resp.access_token)
        .await
        .unwrap_or((None, None));

    let stored = StoredOAuthTokens {
        access_token: token_resp.access_token,
        refresh_token: token_resp.refresh_token,
        expires_at,
        account_email,
        account_name,
        expired: false,
    };
    save_oauth_tokens(store, &stored)?;

    load_oauth_status(store)
}

async fn fetch_user_info(
    http: &reqwest::Client,
    access_token: &str,
) -> Result<(Option<String>, Option<String>), AppError> {
    let resp = http
        .get(GOOGLE_USERINFO_ENDPOINT)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|e| AppError::network(e.to_string()))?;
    if !resp.status().is_success() {
        return Ok((None, None));
    }
    let info: UserInfoResponse = resp.json().await.map_err(|e| AppError::internal(e.to_string()))?;
    Ok((info.email, info.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_callback_pages_localize_success_error_and_state_mismatch() {
        let cases = [
            (
                Language::En,
                "Connected to gcalendar!",
                "You can close this tab and return to the app.",
            ),
            (
                Language::Ru,
                "Подключено к gcalendar!",
                "Вы можете закрыть эту вкладку и вернуться в приложение.",
            ),
            (
                Language::Uk,
                "Підключено до gcalendar!",
                "Ви можете закрити цю вкладку та повернутися до програми.",
            ),
            (
                Language::De,
                "Mit gcalendar verbunden!",
                "Sie können diese Registerkarte schließen und zur App zurückkehren.",
            ),
        ];
        for (lang, title, body) in cases {
            let html = success_callback_html(lang);
            assert!(html.contains(title));
            assert!(html.contains(body));
            assert!(!html.contains("Berhasil"));
            assert!(!html.contains("Anda dapat"));
        }

        let err = error_callback_html(Language::Ru, "access_denied<&>");
        assert!(err.contains("Авторизация не выполнена"));
        assert!(err.contains("access_denied&lt;&amp;&gt;"));
        assert!(!err.contains("Otorisasi"));

        for lang in [Language::En, Language::Ru, Language::Uk, Language::De] {
            let mismatch = strings_for(lang).oauth_callback_state_mismatch;
            assert!(!mismatch.trim().is_empty());
            assert!(!mismatch.contains("Indonesian"));
        }
    }
}
