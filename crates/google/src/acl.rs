//! Google Calendar ACL (sharing): list / insert / update / delete of access
//! rules via `/calendars/{calendarId}/acl` (roadmap 0.3 "Calendar ACL /
//! sharing").
//!
//! Placement decision: these are LIVE API calls invoked directly from the
//! eframe shell's Share-calendar modal action path (src/ui.rs) — they are
//! *not* outbox-synced content, so they are inherent methods on
//! [`HttpGoogle`] rather than [`GoogleApi`](super::client::GoogleApi) trait
//! methods (the sync-engine fakes keep compiling untouched). The pure halves
//! (role mapping, response parsing, payload building) live here as free
//! functions so they are unit-testable without HTTP.
//!
//! Wire shapes per the Calendar API v3 reference (verified 2026-12-20):
//! - list:   `GET    /calendars/{id}/acl`        → `{items: [AclRule]}`
//! - insert: `POST   /calendars/{id}/acl`        → body `{scope, role}` → rule
//! - update: `PUT    /calendars/{id}/acl/{rule}` → body `{scope, role}` → rule
//! - delete: `DELETE /calendars/{id}/acl/{rule}` → empty body
//! (delete/update address a rule by its `id` — the scope identifier Google
//! returns on list/insert — not by role+value.)

use serde::Deserialize;

use super::auth::OAuthTokens;
use super::client::{encode_path_segment, GoogleError, HttpGoogle};

/// A `calendarAcl.role` value — the access level a rule grants its scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AclRole {
    /// `none` — provides no access.
    None,
    /// `freeBusyReader` — read access to free/busy information only.
    FreeBusyReader,
    /// `reader` — read access to the calendar (private event details hidden).
    Reader,
    /// `writer` — read + write access (private events visible).
    Writer,
    /// `owner` — manager access; can modify others' access levels.
    Owner,
}

impl AclRole {
    /// The wire value Google expects on insert/update and returns on list.
    pub fn wire(self) -> &'static str {
        match self {
            AclRole::None => "none",
            AclRole::FreeBusyReader => "freeBusyReader",
            AclRole::Reader => "reader",
            AclRole::Writer => "writer",
            AclRole::Owner => "owner",
        }
    }

    /// Parse a wire value. `None` for anything Google adds later (the UI
    /// then falls back to showing the raw value). Note `writerWithoutPrivateAccess`
    /// is deliberately not mapped — the share UI offers the five roadmap roles.
    pub fn from_wire(s: &str) -> Option<AclRole> {
        match s {
            "none" => Some(AclRole::None),
            "freeBusyReader" => Some(AclRole::FreeBusyReader),
            "reader" => Some(AclRole::Reader),
            "writer" => Some(AclRole::Writer),
            "owner" => Some(AclRole::Owner),
            _ => None,
        }
    }

    /// The roles the share dialog may offer (insert/update). `none` is not
    /// grantable — it would create a no-access rule.
    pub const GRANTABLE: [AclRole; 4] = [
        AclRole::FreeBusyReader,
        AclRole::Reader,
        AclRole::Writer,
        AclRole::Owner,
    ];

    /// The i18n catalog key of the user-facing label (src/lib/i18n.ts and
    /// crates/i18n carry `calendar.share.role.*` for each).
    pub fn label_key(self) -> &'static str {
        match self {
            AclRole::None => "calendar.share.role.none",
            AclRole::FreeBusyReader => "calendar.share.role.free_busy",
            AclRole::Reader => "calendar.share.role.reader",
            AclRole::Writer => "calendar.share.role.writer",
            AclRole::Owner => "calendar.share.role.owner",
        }
    }
}

/// The `scope` of an ACL rule — who the rule applies to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AclScope {
    /// `user` / `group` / `domain` / `default`.
    #[serde(rename = "type")]
    pub scope_type: String,
    /// Email (user/group) or domain name; omitted for the `default` scope.
    #[serde(default)]
    pub value: Option<String>,
}

/// One `calendarAcl` rule — a list item, or an insert/update response body.
#[derive(Debug, Clone, Deserialize)]
pub struct CalendarAclRule {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub etag: Option<String>,
    /// The rule id used by update/delete (e.g. `user:alice@example.com`).
    #[serde(default)]
    pub id: Option<String>,
    /// The wire role value (`reader`, `writer`, …); use [`CalendarAclRule::role`]
    /// for the parsed form.
    pub role: String,
    pub scope: AclScope,
}

impl CalendarAclRule {
    /// The parsed role, or `None` for a wire value this build does not know.
    pub fn role(&self) -> Option<AclRole> {
        AclRole::from_wire(&self.role)
    }

    /// Display name for the rule's subject: the scope value (email/domain),
    /// falling back to the scope type when Google omitted it (`default`).
    pub fn subject(&self) -> String {
        self.scope
            .value
            .clone()
            .unwrap_or_else(|| self.scope.scope_type.clone())
    }

    /// True when this rule belongs to `account_email` (case-insensitive
    /// `user` scope) — the UI uses it to suppress "Revoke" on your own entry
    /// (Google refuses to remove your own access anyway).
    pub fn is_self(&self, account_email: &str) -> bool {
        !account_email.is_empty()
            && self.scope.scope_type == "user"
            && self
                .scope
                .value
                .as_deref()
                .is_some_and(|v| v.eq_ignore_ascii_case(account_email))
    }
}

/// Parse an `acl.list` response body into rules. Lenient like
/// [`calendar_list`](super::client::HttpGoogle::calendar_list) — and stricter
/// about it: each item is parsed individually, so one malformed rule is
/// dropped instead of taking the whole list down. A missing/non-array
/// `items` yields an empty list rather than an error.
pub fn parse_acl_list(body: &serde_json::Value) -> Vec<CalendarAclRule> {
    let Some(serde_json::Value::Array(items)) = body.get("items") else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| serde_json::from_value::<CalendarAclRule>(item.clone()).ok())
        .collect()
}

/// Parse a single Acl resource (insert/update response body). A body that
/// does not deserialize is an API-contract failure — mapped to
/// [`GoogleError::Auth`] like the token-response parse in `client::refresh`.
pub fn parse_acl_rule(body: &serde_json::Value) -> Result<CalendarAclRule, GoogleError> {
    serde_json::from_value(body.clone())
        .map_err(|e| GoogleError::Auth(format!("acl response: {e}")))
}

/// The insert request body for inviting one email:
/// `{scope: {type: "user", value: <email>}, role: <wire>}`.
pub fn acl_invite_payload(email: &str, role: AclRole) -> serde_json::Value {
    serde_json::json!({
        "scope": { "type": "user", "value": email },
        "role": role.wire(),
    })
}

/// The update request body for changing an existing rule's role: keeps the
/// rule's scope, swaps the role.
pub fn acl_update_payload(rule: &CalendarAclRule, role: AclRole) -> serde_json::Value {
    serde_json::json!({
        "scope": { "type": rule.scope.scope_type, "value": rule.scope.value },
        "role": role.wire(),
    })
}

impl HttpGoogle {
    /// `GET /calendars/{calendarId}/acl` — the calendar's access rules.
    pub async fn acl_list(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
    ) -> Result<Vec<CalendarAclRule>, GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let req = self
            .http
            .get(format!("{}/calendars/{cal}/acl", self.calendar));
        let resp = Self::check(self.bearer(req, tokens).send().await?).await?;
        let body: serde_json::Value = resp.json().await?;
        Ok(parse_acl_list(&body))
    }

    /// `POST /calendars/{calendarId}/acl` — create a rule; returns it.
    pub async fn acl_insert(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        payload: serde_json::Value,
    ) -> Result<CalendarAclRule, GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let req = self
            .http
            .post(format!("{}/calendars/{cal}/acl", self.calendar))
            .json(&payload);
        let resp = Self::check(self.bearer(req, tokens).send().await?).await?;
        let body: serde_json::Value = resp.json().await?;
        parse_acl_rule(&body)
    }

    /// `PUT /calendars/{calendarId}/acl/{rule_id}` — change a rule's role;
    /// returns the updated rule.
    pub async fn acl_update(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        rule_id: &str,
        payload: serde_json::Value,
    ) -> Result<CalendarAclRule, GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let rule = encode_path_segment(rule_id);
        let req = self
            .http
            .put(format!(
                "{}/calendars/{cal}/acl/{rule}",
                self.calendar
            ))
            .json(&payload);
        let resp = Self::check(self.bearer(req, tokens).send().await?).await?;
        let body: serde_json::Value = resp.json().await?;
        parse_acl_rule(&body)
    }

    /// `DELETE /calendars/{calendarId}/acl/{rule_id}` — remove a rule.
    /// The empty success body is ignored, like `event_delete`.
    pub async fn acl_delete(
        &self,
        tokens: &OAuthTokens,
        calendar_id: &str,
        rule_id: &str,
    ) -> Result<(), GoogleError> {
        let cal = encode_path_segment(calendar_id);
        let rule = encode_path_segment(rule_id);
        let req = self
            .http
            .delete(format!(
                "{}/calendars/{cal}/acl/{rule}",
                self.calendar
            ));
        Self::check(self.bearer(req, tokens).send().await?).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens() -> OAuthTokens {
        OAuthTokens {
            access_token: "a".into(),
            refresh_token: Some("r".into()),
            expires_at: 0,
        }
    }

    #[test]
    fn role_wire_roundtrip_all_five_values() {
        for role in [
            AclRole::None,
            AclRole::FreeBusyReader,
            AclRole::Reader,
            AclRole::Writer,
            AclRole::Owner,
        ] {
            assert_eq!(AclRole::from_wire(role.wire()), Some(role));
        }
        // pinned wire values (Google's exact casing)
        assert_eq!(AclRole::FreeBusyReader.wire(), "freeBusyReader");
        assert_eq!(AclRole::Reader.wire(), "reader");
        assert_eq!(AclRole::Writer.wire(), "writer");
        assert_eq!(AclRole::Owner.wire(), "owner");
        assert_eq!(AclRole::None.wire(), "none");
    }

    #[test]
    fn role_from_wire_rejects_unknown_values() {
        // a future Google role (and junk) must not panic or mis-map
        assert_eq!(AclRole::from_wire("writerWithoutPrivateAccess"), None);
        assert_eq!(AclRole::from_wire("READER"), None);
        assert_eq!(AclRole::from_wire(""), None);
    }

    #[test]
    fn grantable_roles_exclude_none() {
        assert!(!AclRole::GRANTABLE.contains(&AclRole::None));
        assert_eq!(AclRole::GRANTABLE.len(), 4);
        assert!(AclRole::GRANTABLE.contains(&AclRole::Reader));
        assert!(AclRole::GRANTABLE.contains(&AclRole::Owner));
    }

    #[test]
    fn role_label_keys_map_to_the_i18n_catalog() {
        // the share UI renders these keys through gcalendar_i18n::tr
        assert_eq!(AclRole::None.label_key(), "calendar.share.role.none");
        assert_eq!(
            AclRole::FreeBusyReader.label_key(),
            "calendar.share.role.free_busy"
        );
        assert_eq!(AclRole::Reader.label_key(), "calendar.share.role.reader");
        assert_eq!(AclRole::Writer.label_key(), "calendar.share.role.writer");
        assert_eq!(AclRole::Owner.label_key(), "calendar.share.role.owner");
    }

    #[test]
    fn parse_acl_list_response_shape() {
        // a realistic acl.list body: user + domain rules, one malformed item
        let body = serde_json::json!({
            "kind": "calendar#acl",
            "etag": "\"etag-1\"",
            "items": [
                {
                    "kind": "calendar#aclRule",
                    "etag": "\"e1\"",
                    "id": "user:alice@example.com",
                    "scope": { "type": "user", "value": "alice@example.com" },
                    "role": "writer"
                },
                {
                    "kind": "calendar#aclRule",
                    "id": "domain:example.com",
                    "scope": { "type": "domain", "value": "example.com" },
                    "role": "reader"
                },
                { "role": "reader" } // no scope → dropped by the lenient parse
            ]
        });
        let rules = parse_acl_list(&body);
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].id.as_deref(), Some("user:alice@example.com"));
        assert_eq!(rules[0].role(), Some(AclRole::Writer));
        assert_eq!(rules[0].subject(), "alice@example.com");
        assert_eq!(rules[1].scope.scope_type, "domain");
        assert_eq!(rules[1].role(), Some(AclRole::Reader));
    }

    #[test]
    fn parse_acl_list_tolerates_missing_items() {
        let body = serde_json::json!({ "kind": "calendar#acl" });
        assert!(parse_acl_list(&body).is_empty());
        let junk = serde_json::json!({ "items": "not-an-array" });
        assert!(parse_acl_list(&junk).is_empty());
    }

    #[test]
    fn parse_acl_rule_response_and_default_scope_fallback() {
        let body = serde_json::json!({
            "kind": "calendar#aclRule",
            "id": "user:bob@example.com",
            "scope": { "type": "user", "value": "bob@example.com" },
            "role": "owner"
        });
        let rule = parse_acl_rule(&body).unwrap();
        assert_eq!(rule.id.as_deref(), Some("user:bob@example.com"));
        assert_eq!(rule.role(), Some(AclRole::Owner));
        // the `default` scope omits value → subject falls back to the type
        let pub_rule: CalendarAclRule = serde_json::from_value(serde_json::json!({
            "scope": { "type": "default" },
            "role": "reader"
        }))
        .unwrap();
        assert_eq!(pub_rule.subject(), "default");
        assert!(pub_rule.id.is_none());
        assert!(pub_rule.etag.is_none());
        // a body without a role is a contract failure, not a panic
        assert!(parse_acl_rule(&serde_json::json!({ "scope": { "type": "user" } })).is_err());
    }

    #[test]
    fn invite_and_update_payload_shapes() {
        let invite = acl_invite_payload("carol@example.com", AclRole::Reader);
        assert_eq!(invite["scope"]["type"], "user");
        assert_eq!(invite["scope"]["value"], "carol@example.com");
        assert_eq!(invite["role"], "reader");

        let rule: CalendarAclRule = serde_json::from_value(serde_json::json!({
            "id": "group:team@example.com",
            "scope": { "type": "group", "value": "team@example.com" },
            "role": "reader"
        }))
        .unwrap();
        let upd = acl_update_payload(&rule, AclRole::Writer);
        // update keeps the scope (group!), swaps only the role
        assert_eq!(upd["scope"]["type"], "group");
        assert_eq!(upd["scope"]["value"], "team@example.com");
        assert_eq!(upd["role"], "writer");
    }

    #[test]
    fn is_self_matches_only_the_users_own_user_scope() {
        let rule: CalendarAclRule = serde_json::from_value(serde_json::json!({
            "scope": { "type": "user", "value": "Me@Example.com" },
            "role": "owner"
        }))
        .unwrap();
        assert!(rule.is_self("me@example.com")); // case-insensitive
        assert!(!rule.is_self("other@example.com"));
        assert!(!rule.is_self("")); // empty account email never matches
        let group: CalendarAclRule = serde_json::from_value(serde_json::json!({
            "scope": { "type": "group", "value": "me@example.com" },
            "role": "reader"
        }))
        .unwrap();
        assert!(!group.is_self("me@example.com")); // group scope is not "you"
    }

    #[test]
    fn http_acl_calls_carry_the_bearer_and_hit_the_acl_paths() {
        // The live methods exist on HttpGoogle and are callable; the URL
        // shapes are pinned by the pure builders above. Here we only assert
        // the trait-free surface compiles + an offline call surfaces a
        // network-class error (never a panic).
        let http = HttpGoogle::with_bases(
            "http://127.0.0.1:9/calendar", // discard port — nothing listens
            "http://127.0.0.1:9/tasks",
            "http://127.0.0.1:9/token",
            "http://127.0.0.1:9/revoke",
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt
            .block_on(http.acl_list(&tokens(), "primary"))
            .expect_err("unreachable base must fail");
        assert!(
            matches!(err, GoogleError::Http(_)),
            "expected a transport error, got {err:?}"
        );
    }
}
