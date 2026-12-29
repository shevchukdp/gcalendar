//! Multi-account isolation, HTTP-level (spec §5.6 offline-first multi-account).
//!
//! Two accounts ("a1"/"a2") are driven through the *real* `HttpGoogle` client
//! (reqwest) against ONE in-process mock Google server, the same harness style
//! as `http_e2e.rs`. Because both accounts pull the same `primary` calendar
//! path, the mock keys its per-account data (events, sync tokens, refresh
//! grants, 401s) off the OAuth **access token** — that is the only thing the
//! server can use to tell the accounts apart. This lets us prove that one
//! account's activity never touches the other account's cursors, outbox,
//! tokens, status, or conflict rows.
//!
//! Pinned expectations follow the current implementation (`crates/sync`,
//! `crates/db`, `crates/native`). Documented "current behavior" pins and
//! gaps:
//!
//! - The durable outbox (`sync_queue`) is already per-account: every row is
//!   stamped with `account_id`, and both `pending_ops`/`flush_outbox` are
//!   account-scoped. Current behavior pinned here: there is NO public engine
//!   method that flushes *all* accounts in one pass — the caller (the Tauri
//!   shell's scheduler) must issue one `flush_outbox` per account. We assert
//!   that `flush_outbox(a2)` never consumes or ships `a1`'s queued op.
//!
//! - The per-account keyring token key (`account:<id>/oauth_tokens`) is a
//!   `gcalendar-native` naming contract, NOT reachable from this crate:
//!   `gcalendar-sync` has no `gcalendar-native` dependency, and adding one is
//!   out of scope. That scenario is therefore covered by the companion native
//!   integration test (`crates/native/tests/native_multi_account.rs`) instead
//!   of being asserted here.
//!
//! - "One refresh per account" is a property of `SyncEngine::refresh_once`,
//!   which mutates only the `&mut OAuthTokens` passed for that account. There
//!   is no shared/global token store in the engine, so the only way a refresh
//!   could leak across accounts is if the *caller* aliased the two `OAuthTokens`
//!   values — which this test deliberately avoids by keeping `t1`/`t2` distinct.

use chrono::{DateTime, Utc};
use gcalendar_core::models::{
    Account, AccountStatus, Calendar, Event, EventStatus, Provenance, Visibility,
};
use gcalendar_db::Db;
use gcalendar_google::auth::OAuthTokens;
use gcalendar_google::client::{GoogleError, HttpGoogle};
use gcalendar_sync::SyncEngine;

// ---------- fixtures ----------

fn now() -> DateTime<Utc> {
    Utc::now()
}

fn seed_account(db: &Db, id: &str, email: &str, is_primary: bool) {
    db.upsert_account(&Account {
        id: id.into(),
        provider: "google".into(),
        account_email: email.into(),
        display_name: None,
        is_primary,
        status: AccountStatus::Connected,
        created_at: now(),
        updated_at: now(),
        revoked_at: None,
    })
    .unwrap();
}

/// In-memory store with the two accounts under test.
fn seed_db() -> Db {
    let db = Db::open_in_memory().unwrap();
    seed_account(&db, "a1", "u1@e.c", true);
    seed_account(&db, "a2", "u2@e.c", false);
    db
}

fn seed_calendar(db: &Db, account_id: &str, id: &str, sync_token: Option<&str>) {
    db.upsert_calendar(&Calendar {
        id: id.into(),
        account_id: account_id.into(),
        external_id: Some("primary".into()),
        summary: "Primary".into(),
        description: None,
        time_zone: Some("Europe/Kyiv".into()),
        color_id: None,
        is_primary: true,
        is_selected: true,
        provenance: Provenance::Google,
        sync_token: sync_token.map(str::to_string),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
}

fn seed_event_for(db: &Db, account_id: &str, calendar_id: &str, id: &str, external_id: &str, summary: &str) {
    db.upsert_event(&Event {
        id: id.into(),
        account_id: account_id.into(),
        calendar_id: calendar_id.into(),
        external_id: Some(external_id.into()),
        source_key: None,
        summary: summary.into(),
        description: None,
        location: None,
        start: now(),
        end: now() + chrono::Duration::minutes(30),
        all_day: false,
        start_timezone: None,
        end_timezone: None,
        rrule: None,
        exdates: vec![],
        rdates: vec![],
        recurring_event_id: None,
        original_start_time: None,
        reminders: vec![],
        attendees: vec![],
        organizer: None,
        conferences: vec![],
        status: EventStatus::Confirmed,
        visibility: Visibility::Default,
        color_id: None,
        etag: None,
        deleted_at: None,
    })
    .unwrap();
}

fn events_for(db: &Db, account_id: &str) -> Vec<Event> {
    db.list_events(Some(&[account_id.to_string()]), DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
        .unwrap()
}

fn calendars_for(db: &Db, account_id: &str) -> Vec<Calendar> {
    db.list_calendars(Some(&[account_id.to_string()])).unwrap()
}

// ---------- mock Google (per-account, keyed off the access token) ----------
//
// Same shape as `http_e2e.rs::start_mock_logged` (one request per connection,
// headers + Content-Length body, requests recorded in arrival order) but the
// routing is per-account: the *access token* selects which account's data the
// server serves, and the *refresh_token* selects which grant is honoured.
//
//   access "expired"          -> 401 on any /cal/ or /tasks/ call (stale)
//   access containing "a1"    -> account a1's events (id g1-a1, cursor ST-a1)
//   access containing "a2"    -> account a2's events (id g1-a2, cursor ST-a2)
//   refresh rt-a1 / rt-a2     -> 200, hands out fresh-a1 / fresh-a2
//   refresh rt-dead           -> 400 invalid_grant  (dead grant -> Reauth)

fn start_mock() -> (
    std::net::SocketAddr,
    std::sync::mpsc::Sender<()>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    use std::io::{Read, Write};
    let (port_tx, port_rx) = std::sync::mpsc::channel::<u16>();
    let (keep_tx, _keep_rx) = std::sync::mpsc::channel::<()>();
    let log: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let log2 = log.clone();
    std::thread::spawn(move || {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let bound = listener.local_addr().unwrap();
        port_tx.send(bound.port()).unwrap();
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(10)));
            let mut data: Vec<u8> = Vec::new();
            let header_end = loop {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break None;
                }
                data.extend_from_slice(&buf[..n]);
                if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    break Some(pos + 4);
                }
            };
            let Some(header_end) = header_end else { continue };
            let head = String::from_utf8_lossy(&data[..header_end]).into_owned();
            let content_length = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|l| l.split_once(':').map(|(_, v)| v.trim().parse::<usize>().unwrap_or(0)))
                .unwrap_or(0);
            let mut body: Vec<u8> = data[header_end..].to_vec();
            while body.len() < content_length {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&buf[..n]);
            }
            let body_end = content_length.min(body.len());
            let req = format!("{head}{}", String::from_utf8_lossy(&body[..body_end]));
            let line = req.lines().next().unwrap_or("");
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("");
            let target = parts.next().unwrap_or("");

            // Record the call the way a reviewer wants to read it: which
            // account's access token / refresh token was actually on the wire.
            let entry = if method == "POST" && target.contains("/token") {
                format!("POST /token rt={}", param(&req, "refresh_token"))
            } else if method == "POST" && target.contains("/revoke") {
                format!("POST {target}") // target carries ?token=<refresh_token>
            } else {
                format!("{method} {target} bearer={}", bearer_of(&req).unwrap_or_else(|| "-".into()))
            };
            log2.lock().unwrap().push(entry);

            let (status, body, extra) = route(&req, method, target);
            let _ = s.write_all(&respond(status, &body, &extra));
            let _ = s.flush();
        }
    });
    let port = port_rx.recv().unwrap();
    (std::net::SocketAddr::from(([127, 0, 0, 1], port)), keep_tx, log)
}

/// The access token out of the (lowercased) `Authorization: Bearer <tok>` line.
fn bearer_of(req: &str) -> Option<String> {
    req.lines()
        .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
        .and_then(|l| l.split_whitespace().last())
        .map(str::to_string)
}

/// First `name=<value>` from the request (form body or query string).
fn param(req: &str, name: &str) -> String {
    let needle = format!("{name}=");
    req.lines()
        .find(|l| l.contains(&needle))
        .and_then(|l| l.split(&needle).nth(1))
        .and_then(|v| v.split('&').next())
        .map(str::to_string)
        .unwrap_or_default()
}

fn respond(status: u16, body: &str, extra: &[(&'static str, &'static str)]) -> Vec<u8> {
    let mut resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\n");
    for (k, v) in extra {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
    resp.into_bytes()
}

fn route(req: &str, method: &str, target: &str) -> (u16, String, Vec<(&'static str, &'static str)>) {
    let token = bearer_of(req).unwrap_or_default();

    // ---- token / revoke grants (no bearer) ----
    if method == "POST" && target.contains("/token") {
        let rt = param(req, "refresh_token");
        if rt == "rt-dead" {
            return (
                400,
                r#"{"error":"invalid_grant","error_description":"Bad Request"}"#.into(),
                vec![],
            );
        }
        let acc = if rt == "rt-a1" { "a1" } else if rt == "rt-a2" { "a2" } else { "a1" };
        return (
            200,
            format!(r#"{{"access_token":"fresh-{acc}","expires_in":3599,"refresh_token":"{rt}"}}"#),
            vec![],
        );
    }
    if method == "POST" && target.contains("/revoke") {
        return (200, r#"{}"#.into(), vec![]);
    }

    // ---- API calls, keyed off the access token ----
    if target.starts_with("/cal/") || target.starts_with("/tasks/") {
        // a stale access token is a 401 regardless of account
        if token == "expired" {
            return (
                401,
                r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.into(),
                vec![],
            );
        }
        let acc = if token.contains("a1") { "a1" } else { "a2" };

        if target.starts_with("/cal/users/me/calendarList") {
            return (
                200,
                r#"{"items":[{"id":"primary","summary":"Primary","timeZone":"Europe/Kyiv","primary":true,"selected":true}],"nextSyncToken":"CL"}"#
                    .into(),
                vec![],
            );
        }
        if method == "POST" && target.starts_with("/cal/calendars/primary/events") {
            return (200, format!(r#"{{"id":"g-new-{acc}","summary":"L"}}"#), vec![]);
        }
        if target.starts_with("/cal/calendars/primary/events") {
            // per-account event + per-account incremental cursor
            let (ev, st) = if acc == "a1" {
                (r#""id":"g1-a1","summary":"A1 Remote""#, "ST-a1")
            } else {
                (r#""id":"g1-a2","summary":"A2 Remote""#, "ST-a2")
            };
            let body = format!(
                r#"{{"items":[{{{ev},"start":{{"dateTime":"2026-12-15T09:00:00Z"}},"end":{{"dateTime":"2026-12-15T09:30:00Z"}}}}],"nextSyncToken":"{st}"}}"#
            );
            return (200, body, vec![]);
        }
        if target.starts_with("/tasks/users/@me/lists") {
            return (200, r#"{"items":[{"id":"l1","title":"Work"}]}"#.into(), vec![]);
        }
        if target.starts_with("/tasks/lists/l1/tasks") {
            return (200, r#"{"items":[{"id":"t1","title":"Task","status":"needsAction"}]}"#.into(), vec![]);
        }
    }
    (404, r#"{"error":{"message":"not found"}}"#.into(), vec![])
}

// ---------- log helpers ----------

fn has_req(log: &[String], needle: &str) -> bool {
    log.iter().any(|r| r.contains(needle))
}

fn req_count(log: &[String], needle: &str) -> usize {
    log.iter().filter(|r| r.contains(needle)).count()
}

/// Build the real `HttpGoogle` client pointed at the mock bases.
fn client(addr: std::net::SocketAddr) -> HttpGoogle {
    let base = format!("http://{addr}");
    HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    )
}

// ---------- tests ----------

/// Cursor isolation (spec §5.6, requirement 2): pulling account a1 must never
/// advance account a2's per-account/per-calendar sync cursor, must not write
/// a2's rows, and must not advance a2's account-level `last_sync` setting.
#[tokio::test]
async fn cursor_isolation_a1_pull_never_advances_a2() {
    let (addr, _keep, log) = start_mock();
    let c = client(addr);
    let db = seed_db();
    // a2 already owns a calendar with a known cursor; a1 has none yet.
    seed_calendar(&db, "a2", "cal-a2-0", Some("OLD-A2"));

    let engine = SyncEngine::new(&db, &c);
    let mut t1 = OAuthTokens { access_token: "tok-a1".into(), refresh_token: Some("rt-a1".into()), expires_at: 0 };
    let st = engine.pull_account("a1", &mut t1, "cid", "sec").await.unwrap();
    assert!(st.last_sync.is_some());

    // a1 got its own cursor + its own data...
    let cal1 = calendars_for(&db, "a1").remove(0);
    assert_eq!(cal1.sync_token.as_deref(), Some("ST-a1"));
    let ev1 = events_for(&db, "a1");
    assert_eq!(ev1.len(), 1);
    assert_eq!(ev1[0].summary, "A1 Remote");

    // ...and a2's cursor, rows and account cursor are all untouched by a1's pull
    let cal2 = calendars_for(&db, "a2").remove(0);
    assert_eq!(cal2.sync_token.as_deref(), Some("OLD-A2"), "a1's pull must not advance a2's cursor");
    assert!(events_for(&db, "a2").is_empty(), "a1's pull must not write a2's events");
    assert!(db.setting("last_sync:a2").unwrap().is_none(), "a1's pull must not advance a2's last_sync");
    assert!(db.setting("last_sync:a1").unwrap().is_some());

    // a1's pull used only a1's access token; a2's token was never sent
    let log = log.lock().unwrap();
    assert!(has_req(&log, "bearer=tok-a1"), "{log:?}");
    assert!(!has_req(&log, "bearer=tok-a2"), "a2's token must not be used during a1's pull: {log:?}");
    assert!(!has_req(&log, "POST /token"), "a plain successful pull must not refresh: {log:?}");
}

/// Cursor isolation, both directions: after pulling both accounts, each
/// calendar carries its OWN distinct incremental cursor (ST-a1 vs ST-a2) and
/// both account-level `last_sync` settings exist independently.
#[tokio::test]
async fn cursors_are_per_account_distinct_tokens() {
    let (addr, _keep, log) = start_mock();
    let c = client(addr);
    let db = seed_db();
    let engine = SyncEngine::new(&db, &c);
    let mut t1 = OAuthTokens { access_token: "tok-a1".into(), refresh_token: Some("rt-a1".into()), expires_at: 0 };
    let mut t2 = OAuthTokens { access_token: "tok-a2".into(), refresh_token: Some("rt-a2".into()), expires_at: 0 };

    engine.pull_account("a1", &mut t1, "cid", "sec").await.unwrap();
    engine.pull_account("a2", &mut t2, "cid", "sec").await.unwrap();

    let cal1 = calendars_for(&db, "a1").remove(0);
    let cal2 = calendars_for(&db, "a2").remove(0);
    assert_eq!(cal1.sync_token.as_deref(), Some("ST-a1"));
    assert_eq!(cal2.sync_token.as_deref(), Some("ST-a2"));
    assert_ne!(cal1.sync_token, cal2.sync_token, "per-account cursors must not be shared");

    // each account's rows only carry that account's id
    assert!(events_for(&db, "a1").iter().all(|e| e.account_id == "a1"));
    assert!(events_for(&db, "a2").iter().all(|e| e.account_id == "a2"));
    assert!(events_for(&db, "a1").iter().any(|e| e.summary == "A1 Remote"));
    assert!(events_for(&db, "a2").iter().any(|e| e.summary == "A2 Remote"));

    // independent account-level cursors
    assert!(db.setting("last_sync:a1").unwrap().is_some());
    assert!(db.setting("last_sync:a2").unwrap().is_some());

    // and each pull really used its own token over the wire
    let log = log.lock().unwrap();
    assert!(has_req(&log, "bearer=tok-a1"), "{log:?}");
    assert!(has_req(&log, "bearer=tok-a2"), "{log:?}");
}

/// Outbox isolation (spec §5.6, requirement 3): an op queued under a1 must
/// never be consumed or shipped while syncing a2. Current behavior pinned:
/// `flush_outbox` is per-account and there is no "flush all" engine method, so
/// the caller drives one account at a time — and a2's flush must leave a1's op
/// exactly where it was.
#[tokio::test]
async fn outbox_isolation_a1_op_never_ships_in_a2_flush() {
    let (addr, _keep, log) = start_mock();
    let c = client(addr);
    let db = seed_db();
    let engine = SyncEngine::new(&db, &c);
    let mut t1 = OAuthTokens { access_token: "tok-a1".into(), refresh_token: Some("rt-a1".into()), expires_at: 0 };
    let mut t2 = OAuthTokens { access_token: "tok-a2".into(), refresh_token: Some("rt-a2".into()), expires_at: 0 };

    // only a1 has a pending op
    db.enqueue("a1", "event", "ev-a1", "insert", "k1", Some(r#"{"calendarId":"primary","summary":"A1"}"#), None, 0)
        .unwrap();
    assert_eq!(db.pending_ops("a1").unwrap().len(), 1);
    assert_eq!(db.pending_ops("a2").unwrap().len(), 0);

    // flush a2: it must ship nothing of a1's
    let done2 = engine.flush_outbox("a2", &mut t2, "cid", "sec").await.unwrap();
    assert_eq!(done2, 0, "a2 has no ops of its own");
    assert_eq!(db.pending_ops("a1").unwrap().len(), 1, "a2's flush must not consume a1's op");

    // nothing went over the wire while "syncing" a2 — a1's op did not ship
    let lg = log.lock().unwrap();
    assert!(lg.is_empty(), "a2's flush of an empty queue must not emit any request: {lg:?}");
    assert!(!has_req(&lg, "POST /cal/calendars/primary/events"), "{lg:?}");
    drop(lg);

    // now flush a1: only a1's op ships, on a1's own token
    let done1 = engine.flush_outbox("a1", &mut t1, "cid", "sec").await.unwrap();
    assert_eq!(done1, 1);
    assert!(db.pending_ops("a1").unwrap().is_empty());
    let lg = log.lock().unwrap();
    assert_eq!(req_count(&lg, "POST /cal/calendars/primary/events"), 1, "{lg:?}");
    assert!(has_req(&lg, "bearer=tok-a1"), "a1's op must ship on a1's token: {lg:?}");
    assert!(!has_req(&lg, "bearer=tok-a2"), "{lg:?}");
}

/// Outbox isolation at the DB level (public API only, no HTTP): `pending_ops`
/// and `has_pending_op` are scoped strictly by account_id, so a1's queued op is
/// never visible to a2's flush and vice versa.
#[test]
fn outbox_pending_ops_scoped_per_account() {
    let db = seed_db();
    db.enqueue("a1", "event", "e1", "insert", "k1", Some(r#"{"summary":"A1"}"#), None, 0).unwrap();
    db.enqueue("a2", "event", "e2", "insert", "k2", Some(r#"{"summary":"A2"}"#), None, 0).unwrap();

    // each account only ever sees its own queued rows
    let p1 = db.pending_ops("a1").unwrap();
    let p2 = db.pending_ops("a2").unwrap();
    assert_eq!(p1.len(), 1);
    assert_eq!(p1[0].2, "e1", "entity_id is the 3rd tuple field");
    assert_eq!(p2.len(), 1);
    assert_eq!(p2[0].2, "e2");

    // has_pending_op is account-scoped: no cross-account visibility
    assert!(db.has_pending_op("a1", "event", "e1").unwrap());
    assert!(db.has_pending_op("a2", "event", "e2").unwrap());
    assert!(!db.has_pending_op("a1", "event", "e2").unwrap(), "a1 must not see a2's op");
    assert!(!db.has_pending_op("a2", "event", "e1").unwrap(), "a2 must not see a1's op");
    assert!(!db.has_pending_op("a1", "event", "e9").unwrap());
}

/// Refresh scoping (spec §5.6, requirement 5): a 401 on a1's push triggers
/// exactly one `POST /token` carrying a1's refresh token, and a1 adopts the
/// new token. a2's *next* call then uses its own token and is unaffected —
/// no second refresh grant is issued for it.
#[tokio::test]
async fn refresh_scoped_to_failing_account_and_a2_unaffected() {
    let (addr, _keep, log) = start_mock();
    let c = client(addr);
    let db = seed_db();
    let engine = SyncEngine::new(&db, &c);

    // a1 holds a stale access token + its own refresh token; a2 is healthy.
    let mut t1 = OAuthTokens { access_token: "expired".into(), refresh_token: Some("rt-a1".into()), expires_at: 0 };
    let mut t2 = OAuthTokens { access_token: "tok-a2".into(), refresh_token: Some("rt-a2".into()), expires_at: 0 };

    db.enqueue("a1", "event", "ev-a1", "insert", "k1", Some(r#"{"calendarId":"primary","summary":"A1"}"#), None, 0).unwrap();
    db.enqueue("a2", "event", "ev-a2", "insert", "k2", Some(r#"{"calendarId":"primary","summary":"A2"}"#), None, 0).unwrap();

    // a1's push 401s -> one refresh grant (rt-a1) -> retry succeeds
    let done1 = engine.flush_outbox("a1", &mut t1, "cid", "sec").await.unwrap();
    assert_eq!(done1, 1);
    assert_eq!(t1.access_token, "fresh-a1", "a1 must adopt the refreshed token");

    // exactly one refresh grant so far, and it was a1's
    let lg = log.lock().unwrap();
    assert_eq!(req_count(&lg, "POST /token"), 1, "one refresh per account per pass: {lg:?}");
    assert!(has_req(&lg, "POST /token rt=rt-a1"), "the grant must use a1's refresh token: {lg:?}");
    assert!(!has_req(&lg, "rt=rt-a2"), "a2's refresh token must not be requested: {lg:?}");
    drop(lg);

    // a2's next sync uses its OWN token, unaffected by a1's refresh
    let done2 = engine.flush_outbox("a2", &mut t2, "cid", "sec").await.unwrap();
    assert_eq!(done2, 1);
    assert_eq!(t2.access_token, "tok-a2", "a2's token must be untouched by a1's refresh");

    let lg = log.lock().unwrap();
    assert_eq!(req_count(&lg, "POST /token"), 1, "a2's healthy call must not trigger a refresh: {lg:?}");
    assert!(has_req(&lg, "bearer=tok-a2"), "a2's op must go out on a2's own token: {lg:?}");
    assert!(!has_req(&lg, "rt=rt-a2"), "a2 must not have needed a grant: {lg:?}");
}

/// invalid_grant -> Reauth (spec §5.6, requirement 4): a dead refresh token
/// marks EXACTLY that account `AccountStatus::Reauth`; the sibling account
/// stays `Connected` and keeps syncing normally.
#[tokio::test]
async fn invalid_grant_reauth_scoped_to_one_account() {
    let (addr, _keep, log) = start_mock();
    let c = client(addr);
    let db = seed_db();
    let engine = SyncEngine::new(&db, &c);

    // a1 healthy; a2's access token is stale AND its refresh token is dead.
    let mut t1 = OAuthTokens { access_token: "tok-a1".into(), refresh_token: Some("rt-a1".into()), expires_at: 0 };
    let mut t2 = OAuthTokens { access_token: "expired".into(), refresh_token: Some("rt-dead".into()), expires_at: 0 };

    // a2: 401 -> refresh with rt-dead -> 400 invalid_grant -> Reauth
    let err = engine.pull_account("a2", &mut t2, "cid", "sec").await.unwrap_err();
    assert!(matches!(err, GoogleError::Reauth(_)), "{err:?}");

    // only a2 is Reauth; a1 is still Connected
    let status = |id: &str| db.list_accounts().unwrap().iter().find(|a| a.id == id).unwrap().status;
    assert_eq!(status("a2"), AccountStatus::Reauth);
    assert_eq!(status("a1"), AccountStatus::Connected);

    // a1 keeps working end-to-end despite a2 being dead
    let st1 = engine.pull_account("a1", &mut t1, "cid", "sec").await.unwrap();
    assert!(st1.last_sync.is_some());
    assert_eq!(status("a1"), AccountStatus::Connected, "a2's reauth must not affect a1");
    assert!(events_for(&db, "a1").iter().any(|e| e.summary == "A1 Remote"));

    // a2's failed pull stored nothing
    assert!(events_for(&db, "a2").is_empty());
    assert!(calendars_for(&db, "a2").is_empty());
    assert!(db.setting("last_sync:a2").unwrap().is_none());

    // the dead grant was really rejected by the server, and only once
    let log = log.lock().unwrap();
    assert_eq!(req_count(&log, "POST /token"), 1, "{log:?}");
    assert!(has_req(&log, "rt=rt-dead"), "only a2's dead grant was attempted: {log:?}");
    assert!(!has_req(&log, "rt=rt-a1"), "a1's grant must not be touched: {log:?}");
}

/// Conflict isolation (spec §5.6, requirement 6): LWW conflict snapshots are
/// stored with an account_id, and `list_conflicts` scopes them by that account.
/// A conflict under a1 is listed only by `list_conflicts(Some("a1"))`.
#[tokio::test]
async fn conflict_isolation_per_account() {
    let (addr, _keep, _log) = start_mock();
    let c = client(addr);
    let db = seed_db();
    let engine = SyncEngine::new(&db, &c);

    // Build a genuine LWW conflict under a1 AND under a2: a local row whose
    // external id matches the remote, a pending local op, and a local edit
    // newer than the previous sync -> the pull records a conflict snapshot.
    let setup_conflict = |account_id: &str, ext_id: &str| {
        // far-past cursor so the local edit counts as "newer than last sync"
        db.set_setting(&format!("last_sync:{account_id}"), "1970-01-01T00:00:00Z").unwrap();
        let cal = format!("cal-{account_id}-0");
        seed_calendar(&db, account_id, &cal, None);
        seed_event_for(&db, account_id, &cal, ext_id, ext_id, "Local edit");
        db.enqueue(account_id, "event", ext_id, "update", &format!("k-{account_id}"), Some(r#"{"calendarId":"primary"}"#), None, 0)
            .unwrap();
    };
    setup_conflict("a1", "g1-a1");
    setup_conflict("a2", "g1-a2");

    let mut t1 = OAuthTokens { access_token: "tok-a1".into(), refresh_token: Some("rt-a1".into()), expires_at: 0 };
    let mut t2 = OAuthTokens { access_token: "tok-a2".into(), refresh_token: Some("rt-a2".into()), expires_at: 0 };
    engine.pull_account("a1", &mut t1, "cid", "sec").await.unwrap();
    engine.pull_account("a2", &mut t2, "cid", "sec").await.unwrap();

    // each account produced exactly one conflict, stamped with its own id
    let c1 = db.list_conflicts(Some("a1")).unwrap();
    let c2 = db.list_conflicts(Some("a2")).unwrap();
    assert_eq!(c1.len(), 1, "a1 has one conflict");
    assert_eq!(c2.len(), 1, "a2 has one conflict");
    assert!(c1.iter().all(|r| r.account_id == "a1"));
    assert!(c2.iter().all(|r| r.account_id == "a2"));
    assert!(c1.iter().all(|r| r.reason.contains("both changed")));

    // the scoped query never leaks the other account's conflict
    assert!(!c1.iter().any(|r| r.account_id == "a2"), "a1's query must not return a2's conflict");
    assert!(!c2.iter().any(|r| r.account_id == "a1"), "a2's query must not return a1's conflict");

    // the unscoped query returns both; a third (unknown) account sees none
    let all = db.list_conflicts(None).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(db.list_conflicts(Some("a3")).unwrap().len(), 0);
}

/// Account status is a per-account field (the `AccountStatus` enum the engine
/// writes via `mark_status`): setting one account's status never mutates the
/// other account's row.
#[test]
fn account_status_independent_per_account() {
    let db = seed_db();
    // both start Connected (seed)
    let st = |id: &str| db.list_accounts().unwrap().iter().find(|a| a.id == id).unwrap().status;
    assert_eq!(st("a1"), AccountStatus::Connected);
    assert_eq!(st("a2"), AccountStatus::Connected);

    // move a2 to Reauth, a1 to Error — independently
    let mut a2 = db.list_accounts().unwrap().into_iter().find(|a| a.id == "a2").unwrap();
    a2.status = AccountStatus::Reauth;
    db.upsert_account(&a2).unwrap();
    let mut a1 = db.list_accounts().unwrap().into_iter().find(|a| a.id == "a1").unwrap();
    a1.status = AccountStatus::Error;
    db.upsert_account(&a1).unwrap();

    assert_eq!(st("a2"), AccountStatus::Reauth, "a1's write must not touch a2");
    assert_eq!(st("a1"), AccountStatus::Error, "a2's write must not touch a1");
}

/// Removal isolation (spec §5.5/§5.6): `remove_account(a1)` revokes a1's
/// refresh token, discards a1's queued ops, and cascades a1's rows — but a2's
/// rows, cursor and status survive untouched.
#[tokio::test]
async fn removed_account_cascades_without_touching_sibling() {
    let (addr, _keep, log) = start_mock();
    let c = client(addr);
    let db = seed_db();
    let engine = SyncEngine::new(&db, &c);

    // give a2 real rows so we can prove they survive a1's removal
    seed_calendar(&db, "a2", "cal-a2-0", Some("ST-a2"));
    seed_event_for(&db, "a2", "cal-a2-0", "ev-a2", "g1-a2", "A2 Local");
    db.enqueue("a2", "event", "ev-a2", "update", "k-a2", Some(r#"{"calendarId":"primary"}"#), None, 0).unwrap();
    db.set_setting("last_sync:a2", "2026-12-15T10:00:00Z").unwrap();
    // a1 has a queued op + a refresh token to be revoked
    db.enqueue("a1", "event", "ev-a1", "insert", "k-a1", Some(r#"{"calendarId":"primary"}"#), None, 0).unwrap();

    let t1 = OAuthTokens { access_token: "tok-a1".into(), refresh_token: Some("rt-a1".into()), expires_at: 0 };
    let discarded = engine.remove_account("a1", &t1).await.unwrap();

    // a1: op discarded, revoked at Google, row cascaded away
    assert_eq!(discarded, 1);
    assert!(db.list_accounts().unwrap().iter().all(|a| a.id != "a1"), "a1 row must be gone");
    assert!(db.pending_ops("a1").unwrap().is_empty());
    let log = log.lock().unwrap();
    assert!(has_req(&log, "POST /revoke"), "a1's refresh token must be revoked: {log:?}");
    assert!(log.iter().any(|r| r.contains("token=rt-a1")), "the revoke must carry a1's refresh token: {log:?}");
    drop(log);

    // a2: fully intact (rows, cursor, queue, status)
    assert!(db.list_accounts().unwrap().iter().any(|a| a.id == "a2"));
    assert_eq!(db.list_accounts().unwrap().iter().find(|a| a.id == "a2").unwrap().status, AccountStatus::Connected);
    assert_eq!(calendars_for(&db, "a2").remove(0).sync_token.as_deref(), Some("ST-a2"));
    assert!(events_for(&db, "a2").iter().any(|e| e.id == "ev-a2"));
    assert_eq!(db.pending_ops("a2").unwrap().len(), 1);
    assert!(db.setting("last_sync:a2").unwrap().is_some());
}

/// Task data is per-account too: a single pull pass stores the shared remote
/// task list/tasks under per-account local ids (`tl-a1-0` vs `tl-a2-0`), so
/// a1's task list can never shadow a2's.
#[tokio::test]
async fn task_lists_and_tasks_are_per_account() {
    let (addr, _keep, _log) = start_mock();
    let c = client(addr);
    let db = seed_db();
    let engine = SyncEngine::new(&db, &c);
    let mut t1 = OAuthTokens { access_token: "tok-a1".into(), refresh_token: Some("rt-a1".into()), expires_at: 0 };
    let mut t2 = OAuthTokens { access_token: "tok-a2".into(), refresh_token: Some("rt-a2".into()), expires_at: 0 };

    engine.pull_account("a1", &mut t1, "cid", "sec").await.unwrap();
    engine.pull_account("a2", &mut t2, "cid", "sec").await.unwrap();

    // per-account local task-list ids
    let lists1 = db.list_task_lists(Some(&["a1".into()])).unwrap();
    let lists2 = db.list_task_lists(Some(&["a2".into()])).unwrap();
    assert_eq!(lists1.len(), 1);
    assert_eq!(lists2.len(), 1);
    assert_eq!(lists1[0].id, "tl-a1-0");
    assert_eq!(lists2[0].id, "tl-a2-0");
    assert_ne!(lists1[0].id, lists2[0].id, "local task-list ids must not collide across accounts");
    assert_eq!(lists1[0].account_id, "a1");
    assert_eq!(lists2[0].account_id, "a2");

    // the tasks under each list are stamped with their own account
    let tasks1 = db.list_tasks("tl-a1-0").unwrap();
    let tasks2 = db.list_tasks("tl-a2-0").unwrap();
    assert!(tasks1.iter().all(|t| t.account_id == "a1"));
    assert!(tasks2.iter().all(|t| t.account_id == "a2"));
    assert_eq!(tasks1.len(), 1);
    assert_eq!(tasks2.len(), 1);
}
