use std::sync::{OnceLock, RwLock};
use std::time::Duration;

/// Process-wide HTTP proxy for every Google-bound reqwest client (Cluster C).
///
/// The persisted `proxy_url` setting seeds this slot at startup and every
/// Settings update refreshes it (and tells the sync worker to rebuild its
/// client). `None` (or empty/whitespace) = direct connection.
static HTTP_PROXY: OnceLock<RwLock<Option<String>>> = OnceLock::new();

fn http_proxy_slot() -> &'static RwLock<Option<String>> {
    HTTP_PROXY.get_or_init(|| RwLock::new(None))
}

/// Records the process-wide proxy; `None` clears it (direct connection).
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

/// Whether `url` is a usable proxy setting: empty (clear/direct) or an
/// `http://` / `https://` URL reqwest can parse. `socks5://` is rejected
/// because the socks feature is not enabled.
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

/// Builds the shared Google-bound HTTP client (30 s timeout + recorded proxy).
/// An invalid proxy URL logs and falls back to a direct connection — client
/// construction must never fail on a setting.
pub fn google_http_client() -> reqwest::Client {
    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(30));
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
    builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_url_valid_accepts_empty_http_https_and_rejects_the_rest() {
        assert!(proxy_url_valid(""));
        assert!(proxy_url_valid("   "));
        assert!(proxy_url_valid("http://127.0.0.1:3128"));
        assert!(proxy_url_valid("https://proxy.example:8443"));
        assert!(proxy_url_valid("http://user:pass@127.0.0.1:3128"));
        assert!(proxy_url_valid("HTTP://127.0.0.1:3128"));
        assert!(!proxy_url_valid("socks5://127.0.0.1:1080"));
        assert!(!proxy_url_valid("http://"));
        assert!(!proxy_url_valid("ftp://127.0.0.1"));
        assert!(!proxy_url_valid("127.0.0.1:3128"));
        assert!(!proxy_url_valid("not a url"));
    }

    #[test]
    fn http_proxy_global_roundtrip_and_client_builds() {
        set_http_proxy(Some("not-a-valid-url".into()));
        assert_eq!(http_proxy().as_deref(), Some("not-a-valid-url"));
        let client = google_http_client();
        drop(client);
        set_http_proxy(Some("http://127.0.0.1:9".into()));
        assert_eq!(http_proxy().as_deref(), Some("http://127.0.0.1:9"));
        let client = google_http_client();
        drop(client);
        set_http_proxy(None);
        assert_eq!(http_proxy(), None);
    }
}
