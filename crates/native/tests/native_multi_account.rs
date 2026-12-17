//! Multi-account keyring token-key isolation (spec §5.5/§5.6, requirement 1).
//!
//! `gcalendar_native::keyring_token_key` is the single source of truth for the
//! per-account OAuth token key stored in the OS keyring under service
//! `com.gcalendar.desktop`. This integration test pins the *multi-account*
//! property: each account's token key is a distinct string of the fixed shape
//! `account:<account_id>/oauth_tokens`, so tokens for account a1 can never be
//! read from (or written to) account a2's key slot.
//!
//! Why this lives here and not in `gcalendar-sync`: `gcalendar-sync` has no
//! dependency on `gcalendar-native` (its token keys are produced by the shells,
//! `src/main.rs` and `src-tauri/src/commands.rs`), and adding that dependency
//! is out of scope for this task. The companion `crates/sync/tests/multi_account.rs`
//! documents this cross-crate gap in its header.
//!
//! Determinism: pure string construction only — no keyring IO, no `Utc::now()`.

use gcalendar_native::{keyring_token_key, KEYRING_SERVICE};

/// The two accounts under test mirror the ids used across the sync multi-
/// account tests, so the keyring keys line up with the account rows.
const ACCOUNTS: [&str; 2] = ["a1", "a2"];

/// Every account gets a key of the exact pinned shape, and the keys are
/// pairwise distinct (no cross-account key collision).
#[test]
fn keyring_token_keys_are_distinct_and_per_account() {
    let keys: Vec<String> = ACCOUNTS.iter().map(|id| keyring_token_key(*id)).collect();

    for (id, k) in ACCOUNTS.iter().zip(&keys) {
        // exact shape pinned by SECURITY.md / mechanics.json / both shells
        assert_eq!(*k, format!("account:{id}/oauth_tokens"), "key for {id}");
        assert!(k.starts_with("account:"), "namespaced per account: {k}");
        assert!(k.ends_with("/oauth_tokens"), "fixed suffix: {k}");
        assert_eq!(k.matches('/').count(), 1, "exactly one separator: {k}");
        assert!(k.contains(id), "key names its account: {k}");
    }

    // distinct keys for distinct accounts — the actual isolation guarantee
    assert_ne!(keys[0], keys[1], "two accounts must map to two different key slots");
}

/// A realistic UUID account id (what `accounts_add` mints via `uuid_v4`) also
/// yields a correctly-shaped, unique key; the empty id and a whitespace id are
/// degenerate but must still be well-formed and non-colliding with each other.
#[test]
fn keyring_token_key_shape_holds_for_uuid_and_degenerate_ids() {
    let uuid = "6e01f709-7663-0a9f-eedd-abc123";
    assert_eq!(keyring_token_key(uuid), format!("account:{uuid}/oauth_tokens"));

    // distinct ids (including degenerate ones) never collide
    let ids = ["a1", "a2", "a11", uuid, "", "with space"];
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        let k = keyring_token_key(id);
        assert!(seen.insert(k.clone()), "key collision for {id:?}: {k}");
        // the account id round-trips into its own key
        if !id.is_empty() {
            assert!(k.contains(id), "key for {id:?} must embed the id: {k}");
        }
    }
    // "a1" and "a11" are distinct accounts with distinct keys (prefix-safe)
    assert_ne!(keyring_token_key("a1"), keyring_token_key("a11"));
}

/// The service name is a single constant shared by all accounts, so the key is
/// the ONLY per-account dimension in the (service, key) pair that identifies a
/// token slot. Pin it so a future change cannot silently re-key accounts.
#[test]
fn keyring_service_is_one_constant_per_app() {
    assert_eq!(KEYRING_SERVICE, "com.gcalendar.desktop");
    // the (service, key) identity for each account is unique across the pair set
    let slots: Vec<(String, String)> = ACCOUNTS
        .iter()
        .map(|id| (KEYRING_SERVICE.to_string(), keyring_token_key(*id)))
        .collect();
    assert_eq!(slots[0].0, slots[1].0, "one shared service");
    assert_ne!(slots[0].1, slots[1].1, "…but distinct keys keep the slots separate");
}
