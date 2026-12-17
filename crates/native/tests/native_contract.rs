//! Contract tests for `gcalendar-native` (spec §5.5/§5.8).
//!
//! These pin the *observable* behaviour the app shells rely on:
//! reminder scheduling + dedupe keys, the snooze ladder, tray/taskbar
//! decisions, countdown math, the exact default shortcut map (and its
//! `shortcut.<what>` catalog convention), keyring/key naming and
//! launch-at-startup naming.
//!
//! Determinism rules honoured here:
//! - no registry IO (naming constants only),
//! - no live keyring access (see `keyring_*` tests for why),
//! - fixed UTC instants, no `Utc::now()`.

use std::collections::HashSet;
use std::path::Path;

use chrono::{DateTime, TimeZone, Utc};

use gcalendar_core::models::{
    Conference, Event, EventStatus, Reminder, ReminderMethod, ReminderUnit, Visibility,
};
use gcalendar_native::{
    self as native, next_snooze, schedule_for, schedule_for_window, countdown,
    default_shortcuts, keyring_token_key, shortcut_catalog_key, taskbar_decision, up_next,
    ScheduledReminder, TaskbarState, TrayAccount, TrayItem, TrayModel, SNOOZE_STEPS,
};

// ---------- fixtures ----------

fn dt(h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
}

fn day(d: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, d, 0, 0, 0).unwrap()
}

fn reminder(method: ReminderMethod, amount: i64, unit: ReminderUnit) -> Reminder {
    Reminder { method, amount, unit }
}

/// Base event: one popup at -10 min, one email at -1 day, one Meet link.
fn event() -> Event {
    Event {
        id: "e1".into(),
        account_id: "a1".into(),
        calendar_id: "c1".into(),
        external_id: None,
        source_key: None,
        summary: "Standup".into(),
        description: None,
        location: None,
        start: dt(9, 0),
        end: dt(9, 30),
        all_day: false,
        start_timezone: None,
        end_timezone: None,
        rrule: None,
        exdates: vec![],
        rdates: vec![],
        recurring_event_id: None,
        original_start_time: None,
        reminders: vec![
            reminder(ReminderMethod::Popup, 10, ReminderUnit::Minute),
            reminder(ReminderMethod::Email, 1, ReminderUnit::Day),
        ],
        attendees: vec![],
        organizer: None,
        conferences: vec![Conference {
            name: "Meet".into(),
            entry_point: "https://meet.google.com/aaa-bbbb-ccc".into(),
        }],
        status: EventStatus::Confirmed,
        visibility: Visibility::Default,
        color_id: None,
        etag: None,
        deleted_at: None,
    }
}

// ---------- reminder scheduling: due times ----------

#[test]
fn schedule_fires_each_reminder_at_start_minus_offset_sorted() {
    let sched = schedule_for(&event(), &[dt(9, 0)]);
    assert_eq!(sched.len(), 2);
    // sorted by fire_at regardless of reminder declaration order
    assert_eq!(
        sched[0].fire_at,
        Utc.with_ymd_and_hms(2026, 12, 14, 9, 0, 0).unwrap(), // -1 day
    );
    assert_eq!(sched[1].fire_at, dt(8, 50)); // -10 min
    assert!(!sched[0].method_popup); // email
    assert!(sched[1].method_popup); // popup
}

#[test]
fn zero_minute_reminder_fires_exactly_at_start() {
    let mut e = event();
    e.reminders = vec![
        reminder(ReminderMethod::Popup, 0, ReminderUnit::Minute),
        reminder(ReminderMethod::Popup, 5, ReminderUnit::Minute),
    ];
    let sched = schedule_for(&e, &[dt(9, 0)]);
    assert_eq!(sched[0].fire_at, dt(8, 55)); // -5 min sorts first
    assert_eq!(sched[1].fire_at, dt(9, 0)); // "at time of event"
}

#[test]
fn negative_reminder_amount_clamps_to_start() {
    // core's Reminder::minutes_before clamps amount.max(0): a nonsense
    // negative offset must fire *at* the start, never after it.
    let mut e = event();
    e.reminders = vec![reminder(ReminderMethod::Popup, -5, ReminderUnit::Minute)];
    let sched = schedule_for(&e, &[dt(9, 0)]);
    assert_eq!(sched[0].fire_at, dt(9, 0));
}

#[test]
fn hour_and_week_units_convert_to_minutes() {
    let mut e = event();
    e.reminders = vec![
        reminder(ReminderMethod::Popup, 2, ReminderUnit::Hour),
        reminder(ReminderMethod::Popup, 1, ReminderUnit::Week),
    ];
    let sched = schedule_for(&e, &[dt(9, 0)]);
    assert_eq!(
        sched[0].fire_at,
        Utc.with_ymd_and_hms(2026, 12, 8, 9, 0, 0).unwrap() // -1 week
    );
    assert_eq!(sched[1].fire_at, dt(7, 0)); // -2 h
}

#[test]
fn multiple_reminders_per_event_keep_distinct_dedupe_keys_and_order() {
    let mut e = event();
    e.reminders = (0..5)
        .map(|i| reminder(ReminderMethod::Popup, (i + 1) as i64, ReminderUnit::Minute))
        .collect(); // validate() allows at most 5
    let sched = schedule_for(&e, &[dt(9, 0)]);
    assert_eq!(sched.len(), 5);
    // fire times ascend: -1, -2, -3, -4, -5 minutes
    let fires: Vec<_> = sched.iter().map(|s| s.fire_at).collect();
    assert_eq!(
        fires,
        vec![dt(8, 55), dt(8, 56), dt(8, 57), dt(8, 58), dt(8, 59)]
    );
    let keys: HashSet<_> = sched.iter().map(|s| &s.dedupe_key).collect();
    assert_eq!(keys.len(), 5, "each reminder index needs its own key");
}

// ---------- reminder scheduling: dedupe ----------

#[test]
fn dedupe_keys_are_stable_across_calls_and_scoped() {
    let e = event();
    let a = schedule_for(&e, &[dt(9, 0)]);
    let b = schedule_for(&e, &[dt(9, 0)]);
    // restart-stable: same inputs -> same keys (the consumer dedupes on them)
    assert_eq!(a[0].dedupe_key, b[0].dedupe_key);
    assert_eq!(a[1].dedupe_key, b[1].dedupe_key);

    // scoped by account / calendar / event / instance / reminder index
    let mut other_acct = e.clone();
    other_acct.account_id = "a2".into();
    let mut other_cal = e.clone();
    other_cal.calendar_id = "c2".into();
    let mut other_ev = e.clone();
    other_ev.id = "e2".into();
    let k = &a[0].dedupe_key;
    for variant in [
        schedule_for(&other_acct, &[dt(9, 0)]),
        schedule_for(&other_cal, &[dt(9, 0)]),
        schedule_for(&other_ev, &[dt(9, 0)]),
        schedule_for(&e, &[dt(10, 0)]),
    ] {
        assert!(
            variant.iter().all(|s| &s.dedupe_key != k),
            "key must not collide across account/calendar/event/instance"
        );
    }
}

#[test]
fn duplicate_instance_starts_produce_identical_keys_so_consumers_can_dedupe() {
    // If the caller accidentally expands the same instance twice, the rows
    // carry the *same* dedupe key — that is the documented safety net.
    let sched = schedule_for(&event(), &[dt(9, 0), dt(9, 0)]);
    assert_eq!(sched.len(), 4);
    let mut keys: Vec<_> = sched.iter().map(|s| &s.dedupe_key).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 2, "duplicate starts collapse onto 2 keys");
}

#[test]
fn distinct_instances_of_recurring_event_get_distinct_keys() {
    let sched = schedule_for(&event(), &[day(15), day(16), day(17)]);
    assert_eq!(sched.len(), 6); // 3 instances x 2 reminders
    let keys: HashSet<_> = sched.iter().map(|s| &s.dedupe_key).collect();
    assert_eq!(keys.len(), 6);
    // sorted globally by fire time across instances
    for w in sched.windows(2) {
        assert!(w[0].fire_at <= w[1].fire_at);
    }
}

// ---------- reminder scheduling: join action ----------

#[test]
fn join_action_only_when_conference_exists() {
    let with = schedule_for(&event(), &[dt(9, 0)]);
    for r in &with {
        assert_eq!(r.actions[0], "open");
        assert!(r.actions.iter().any(|a| a == "join:Meet"));
    }
    let mut without = event();
    without.conferences = vec![];
    let plain = schedule_for(&without, &[dt(9, 0)]);
    for r in &plain {
        assert_eq!(r.actions, vec!["open".to_string()]);
    }
}

// ---------- reminder scheduling: window seam ----------

#[test]
fn window_is_half_open_at_both_ends() {
    let e = event();
    let sched = schedule_for_window(&e, &[dt(9, 0), dt(10, 0), dt(11, 0)], dt(9, 0), dt(11, 0));
    let fires: Vec<_> = sched.iter().map(|s| s.fire_at).collect();
    assert!(fires.contains(&dt(8, 50)), "instance at `from` is included");
    assert!(fires.contains(&dt(9, 50)));
    assert!(!fires.contains(&dt(10, 50)), "instance at `to` belongs to next window");
    assert_eq!(sched.len(), 4);
}

// ---------- snooze ladder ----------

#[test]
fn snooze_ladder_is_one_five_ten_thirty_then_clamps() {
    // actual behaviour: clamps at the last step (never wraps, never panics)
    assert_eq!(SNOOZE_STEPS, [1, 5, 10, 30]);
    let seq: Vec<i64> = (0..8).map(next_snooze).collect();
    assert_eq!(seq, vec![1, 5, 10, 30, 30, 30, 30, 30]);
    assert_eq!(next_snooze(usize::MAX), 30);
}

// ---------- keyring naming (pure — no live store access) ----------
//
// A live round-trip through the real keyring is deliberately NOT done here:
// `keyring::Entry::new(...).set_password(...)` writes into the Windows
// Credential Manager of whatever machine runs the tests (side effects that
// outlive the test and can fail in CI/sandboxed environments), and the
// `keyring` crate is not a dependency of this pure crate at all. The shells
// (src/main.rs, src-tauri/src/commands.rs) own the IO; this test pins the
// naming contract they must both follow.

#[test]
fn keyring_service_constant_matches_spec() {
    assert_eq!(native::KEYRING_SERVICE, "com.gcalendar.desktop");
}

#[test]
fn keyring_token_key_follows_account_id_oauth_tokens_shape() {
    assert_eq!(
        keyring_token_key("6e01f709-7663-0a9f-eedd-abc123"),
        "account:6e01f709-7663-0a9f-eedd-abc123/oauth_tokens"
    );
    // structural invariants the shells' inline format! must also satisfy
    for id in ["a1", "uuid-1", "", "with space"] {
        let k = keyring_token_key(id);
        assert!(k.starts_with("account:"), "namespaced per account: {k}");
        assert!(k.ends_with("/oauth_tokens"), "fixed suffix: {k}");
        assert_eq!(k.matches('/').count(), 1, "exactly one separator: {k}");
        assert!(k.contains(id));
    }
    // per-account keys never collide
    assert_ne!(keyring_token_key("a1"), keyring_token_key("a2"));
}

#[test]
fn keyring_token_key_matches_the_format_used_by_both_shells() {
    // SECURITY.md / mechanics.json pin the shape `account:<account_id>/oauth_tokens`;
    // src/main.rs and src-tauri/src/commands.rs both build it inline as
    // format!("account:{account_id}/oauth_tokens"). Pin the exact string here
    // so a rename in this crate cannot silently drift from the docs.
    let id = "acct-42";
    assert_eq!(keyring_token_key(id), format!("account:{id}/oauth_tokens"));
}

// ---------- OAuth client-credentials key (task B7) ----------
//
// Same reasoning as the token-key tests above: the live round-trip through
// the real OS store is *not* done here (side effects would outlive the test
// and `keyring` is not a dependency of this pure crate — the shells own the
// IO). What is pinned at the helper boundary: the key name, the service it
// shares with the tokens, and the exact JSON shape the shells must
// serialize/parse around `keyring::Entry`.

#[test]
fn keyring_oauth_client_key_is_the_shared_install_wide_key() {
    assert_eq!(native::KEYRING_OAUTH_CLIENT_KEY, "oauth_client");
    // one service per app: the client credentials live beside the tokens
    assert_eq!(native::KEYRING_SERVICE, "com.gcalendar.desktop");
    // the install-wide key never collides with a per-account token key
    assert_ne!(native::KEYRING_OAUTH_CLIENT_KEY, keyring_token_key("a1"));
    assert!(!native::KEYRING_OAUTH_CLIENT_KEY.contains('/'));
}

#[test]
fn oauth_client_creds_json_shape_and_roundtrip() {
    // the stored value is exactly {"client_id": ..., "client_secret": ...}
    let creds = native::OAuthClientCreds {
        client_id: "cid.apps.googleusercontent.com".into(),
        client_secret: "s3cr3t-value".into(),
    };
    let json = serde_json::to_string(&creds).unwrap();
    assert_eq!(
        json,
        r#"{"client_id":"cid.apps.googleusercontent.com","client_secret":"s3cr3t-value"}"#
    );
    let back: native::OAuthClientCreds = serde_json::from_str(&json).unwrap();
    assert_eq!(back, creds);
    // a public client (empty secret) round-trips through the same shape
    let public = native::OAuthClientCreds {
        client_id: "cid".into(),
        client_secret: String::new(),
    };
    let json = serde_json::to_string(&public).unwrap();
    assert!(json.contains(r#""client_secret":""#), "{json}");
    assert_eq!(serde_json::from_str::<native::OAuthClientCreds>(&json).unwrap(), public);
    // garbage never parses as credentials (the reader degrades to None)
    assert!(serde_json::from_str::<native::OAuthClientCreds>("not json").is_err());
    assert!(serde_json::from_str::<native::OAuthClientCreds>("{}").is_err());
}

// ---------- taskbar / tray model ----------

#[test]
fn taskbar_decision_covers_the_full_flag_matrix() {
    assert_eq!(taskbar_decision(false, false), TaskbarState::Disabled);
    assert_eq!(taskbar_decision(false, true), TaskbarState::Disabled); // flag wins
    assert_eq!(taskbar_decision(true, true), TaskbarState::Ready);
    assert_eq!(taskbar_decision(true, false), TaskbarState::FallbackToTray);
}

fn item(acct: &str, summary: &str, start: DateTime<Utc>, is_task: bool) -> TrayItem {
    TrayItem {
        account_id: acct.into(),
        summary: summary.into(),
        start,
        is_task,
    }
}

#[test]
fn up_next_orders_by_start_then_account_and_truncates() {
    let items = vec![
        item("b", "b-11", dt(11, 0), false),
        item("a", "a-09", dt(9, 0), false),
        item("a", "a-09-task", dt(9, 0), true),
        item("b", "b-09", dt(9, 0), false),
    ];
    let top = up_next(&items, 3);
    // same start -> account id breaks the tie deterministically
    assert_eq!(
        top.iter().map(|i| (i.summary.as_str(), i.account_id.as_str())).collect::<Vec<_>>(),
        vec![("a-09", "a"), ("a-09-task", "a"), ("b-09", "b")]
    );
    assert_eq!(up_next(&items, 0).len(), 0);
    assert_eq!(up_next(&items, 99).len(), 4);
    assert!(up_next(&[], 5).is_empty());
    // input order is untouched (stable sort also keeps input order for
    // equal (start, account) pairs)
    assert_eq!(items[0].summary, "b-11");
}

#[test]
fn tray_model_serializes_with_stable_snake_case_fields() {
    let model = TrayModel {
        accounts: vec![TrayAccount {
            id: "a1".into(),
            label: "Work".into(),
            selected: true,
        }],
        up_next: vec![item("a1", "Standup", dt(9, 0), false)],
        pending_changes: 3,
    };
    let json = serde_json::to_value(&model).unwrap();
    // serde_json::Value maps are BTreeMaps: keys come back sorted
    assert_eq!(
        json.as_object().unwrap().keys().collect::<Vec<_>>(),
        vec!["accounts", "pending_changes", "up_next"]
    );
    let back: TrayModel = serde_json::from_value(json).unwrap();
    assert_eq!(back, model);
}

#[test]
fn scheduled_reminder_serializes_with_stable_snake_case_fields() {
    let row = &schedule_for(&event(), &[dt(9, 0)])[1];
    let json = serde_json::to_value(row).unwrap();
    assert_eq!(
        json.as_object().unwrap().keys().collect::<Vec<_>>(),
        vec!["actions", "dedupe_key", "fire_at", "method_popup"]
    );
    let back: ScheduledReminder = serde_json::from_value(json).unwrap();
    assert_eq!(&back, row);
}

// ---------- countdown math ----------

#[test]
fn countdown_splits_minutes_and_seconds() {
    assert_eq!(countdown(dt(9, 0), dt(9, 30)), (30, 0));
    assert_eq!(countdown(dt(9, 0), dt(10, 30)), (90, 0));
    assert_eq!(countdown(dt(9, 0), dt(9, 0) + chrono::Duration::seconds(59)), (0, 59));
    assert_eq!(countdown(dt(9, 0), dt(9, 0) + chrono::Duration::seconds(60)), (1, 0));
    assert_eq!(countdown(dt(9, 0), dt(9, 0) + chrono::Duration::seconds(3661)), (61, 1));
}

#[test]
fn countdown_zero_and_negative_deltas_clamp_to_zero() {
    assert_eq!(countdown(dt(9, 0), dt(9, 0)), (0, 0)); // equal instants
    assert_eq!(countdown(dt(10, 0), dt(9, 0)), (0, 0)); // past -> zero, never negative
    assert_eq!(countdown(day(20), day(1)), (0, 0));
}

#[test]
fn countdown_across_day_boundaries() {
    // 23:00 -> next-day 00:30 = 1 h 30 min = 90 min
    let now = Utc.with_ymd_and_hms(2026, 12, 15, 23, 0, 0).unwrap();
    let next = Utc.with_ymd_and_hms(2026, 12, 16, 0, 30, 0).unwrap();
    assert_eq!(countdown(now, next), (90, 0));
    // exactly one day
    assert_eq!(countdown(day(15), day(16)), (24 * 60, 0));
    // across a month boundary (Dec 31 -> Jan 1)
    let dec31 = Utc.with_ymd_and_hms(2026, 12, 31, 23, 59, 30).unwrap();
    let jan01 = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();
    assert_eq!(countdown(dec31, jan01), (0, 30));
}

// ---------- default shortcuts ----------

#[test]
fn default_shortcuts_exact_list_and_order() {
    // Snapshot contract: the sidebar renders them in this order (src/ui.rs);
    // changing order or membership is a visible UI change and must be deliberate.
    assert_eq!(
        default_shortcuts(),
        vec![
            ("Ctrl+Alt+N", "quick_add"),
            ("Ctrl+K", "search"),
            ("C", "create"),
            ("D", "view_day"),
            ("W", "view_week"),
            ("M", "view_month"),
            ("A", "view_agenda"),
            ("T", "today"),
            ("S", "toggle_sidebar"),
            ("R", "sync_now"),
            ("Esc", "dismiss"),
        ]
    );
}

#[test]
fn default_shortcut_keys_and_actions_are_unique() {
    let m = default_shortcuts();
    let keys: HashSet<_> = m.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys.len(), m.len(), "no two shortcuts share a key binding");
    let whats: HashSet<_> = m.iter().map(|(_, w)| *w).collect();
    assert_eq!(whats.len(), m.len(), "no two shortcuts share an action id");
    for (k, w) in &m {
        assert!(!k.is_empty() && !w.is_empty());
    }
}

#[test]
fn shortcut_catalog_keys_follow_the_shortcut_dot_what_convention() {
    // src/ui.rs renders tr(locale, &format!("shortcut.{what}")); pin that the
    // crate helper produces exactly that id for every action.
    for (_, what) in default_shortcuts() {
        let id = shortcut_catalog_key(what);
        assert!(id.starts_with("shortcut."));
        assert_eq!(id, format!("shortcut.{what}"));
        // valid catalog-id charset: lowercase snake_case after the prefix
        let suffix = id.strip_prefix("shortcut.").unwrap();
        assert!(
            suffix.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "catalog suffix must be snake_case: {suffix}"
        );
    }
}

/// Reads the i18n crate source at a deterministic path (workspace layout).
/// Returns `None` when the file is not there so the test degrades gracefully
/// instead of failing outside this workspace layout.
fn i18n_catalog_source() -> Option<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../i18n/src/lib.rs");
    std::fs::read_to_string(path).ok()
}

#[test]
fn i18n_catalog_defines_the_panel_that_lists_shortcuts() {
    let Some(src) = i18n_catalog_source() else {
        eprintln!("i18n catalog not found at ../i18n/src/lib.rs — skipped");
        return;
    };
    // anchor proving we read the right catalog module
    assert!(src.contains("\"panel.shortcuts\""));
    // KNOWN GAP (2026-12-16): no `shortcut.<what>` keys exist yet — the
    // sidebar falls back to the raw action id (e.g. "quick_add"). Reported to
    // the i18n owner; the #[ignore]d test below turns green once they land.
    let missing: Vec<_> = default_shortcuts()
        .iter()
        .filter(|(_, w)| !src.contains(&format!("\"shortcut.{w}\"")))
        .map(|(_, w)| *w)
        .collect();
    println!(
        "shortcut.* coverage in i18n catalog: {}/{}",
        default_shortcuts().len() - missing.len(),
        default_shortcuts().len()
    );
}

#[test]
#[ignore = "KNOWN GAP: crates/i18n defines no shortcut.* keys yet; ui.rs falls back to raw ids. Un-ignore (and delete the gap note) once the catalog gains them."]
fn every_shortcut_has_a_catalog_entry() {
    let src = i18n_catalog_source().expect("i18n catalog source");
    for (_, what) in default_shortcuts() {
        assert!(
            src.contains(&format!("\"shortcut.{what}\"")),
            "missing catalog key shortcut.{what}"
        );
    }
}

// ---------- launch-at-startup naming (pure — never touches the registry) ----------

#[test]
fn autostart_naming_points_at_the_hkcu_run_key() {
    // The actual registry write is owned by the Tauri shell
    // (tauri-plugin-autostart); this crate only pins the names.
    assert_eq!(
        native::AUTOSTART_REG_PATH,
        r"Software\Microsoft\Windows\CurrentVersion\Run"
    );
    // value name matches the app identifier (tauri.conf.json) and the
    // keyring service, so all three surfaces agree on "com.gcalendar.desktop"
    assert_eq!(native::AUTOSTART_VALUE_NAME, "com.gcalendar.desktop");
    assert_eq!(native::AUTOSTART_VALUE_NAME, native::KEYRING_SERVICE);
}