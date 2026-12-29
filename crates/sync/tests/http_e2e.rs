//! HTTP-level end-to-end sync cycle: the *real* `HttpGoogle` client (reqwest)
//! talking to an in-process mock Google server, driven by `SyncEngine`.
//! Covers the outbox flush with external-id remap, the incremental pull with
//! cursor storage, the 410 → full-resync path, 401 → refresh on both push and
//! pull, 429 `Retry-After`, account removal (revoke + cascade) and per-account
//! reauth isolation (spec §5.5/§5.6).

use chrono::{DateTime, Utc};
use gcalendar_core::models::{Account, AccountStatus, Event, EventStatus, Visibility};
use gcalendar_db::Db;
use gcalendar_google::auth::OAuthTokens;
use gcalendar_google::client::{GoogleApi, GoogleError, HttpGoogle};
use gcalendar_sync::SyncEngine;

fn seed_db() -> Db {
    let db = Db::open_in_memory().unwrap();
    seed_account(&db, "a1", "u@e.c", true);
    db
}

fn seed_account(db: &Db, id: &str, email: &str, is_primary: bool) {
    let now = Utc::now();
    db.upsert_account(&Account {
        id: id.into(),
        provider: "google".into(),
        account_email: email.into(),
        display_name: None,
        is_primary,
        status: AccountStatus::Connected,
        created_at: now,
        updated_at: now,
        revoked_at: None,
    })
    .unwrap();
}

fn seed_calendar(db: &Db, account_id: &str, id: &str, sync_token: Option<&str>) {
    db.upsert_calendar(&gcalendar_core::models::Calendar {
        id: id.into(),
        account_id: account_id.into(),
        external_id: Some("primary".into()),
        summary: "Primary".into(),
        description: None,
        time_zone: Some("Europe/Kyiv".into()),
        color_id: None,
        is_primary: true,
        is_selected: true,
        provenance: gcalendar_core::models::Provenance::Google,
        sync_token: sync_token.map(str::to_string),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
}

fn seed_event(db: &Db, id: &str, summary: &str) {
    seed_event_for(db, "a1", id, summary);
}

fn seed_event_for(db: &Db, account_id: &str, id: &str, summary: &str) {
    let now = Utc::now();
    db.upsert_event(&Event {
        id: id.into(),
        account_id: account_id.into(),
        calendar_id: "primary".into(),
        external_id: None,
        source_key: None,
        summary: summary.into(),
        description: None,
        location: None,
        start: now,
        end: now + chrono::Duration::minutes(30),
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

/// Tiny blocking HTTP/1.1 mock of the Google endpoints (calendar/v3 + tasks/v1
/// + oauth2 token/revoke). Routes are mostly content-free: the conditional
/// behaviour is 410-on-old-syncToken, 401-on-`stale`-bearer, 429-on-`busy`
/// (with `Retry-After: 7`) and `invalid_grant` for the dead `rt-dead` token.
/// Responses are `HTTP/1.1 <status> [<extra headers>]` built by `respond`.
fn start_mock() -> (std::net::SocketAddr, std::sync::mpsc::Sender<()>) {
    let (addr, keep, _log) = start_mock_logged();
    (addr, keep)
}

/// Same mock, but every request is also recorded as `"METHOD /path?query"` so
/// tests can assert *which* HTTP calls the engine actually made over reqwest.
fn start_mock_logged(
) -> (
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
            // Read until the header terminator, then exactly Content-Length body
            // bytes — the body often arrives in the *same* read as the headers.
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
                .and_then(|l| {
                    l.split_once(':')
                        .map(|(_, v)| v.trim().parse::<usize>().unwrap_or(0))
                })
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
            log2.lock().unwrap().push(format!("{method} {target}"));
            // Track conference_data presence in POST /events bodies for test assertions
            if method == "POST" && target.contains("/cal/calendars/primary/events") {
                let has_conference_data = req.contains("conference_data");
                let tag = if has_conference_data { "present" } else { "absent" };
                log2.lock().unwrap().push(format!("{method} {target} conference_data_{}", tag));
            }
            let (status, body, extra) = route(&req, method, target);
            let _ = s.write_all(&respond(status, &body, &extra));
            let _ = s.flush();
        }
    });
    let port = port_rx.recv().unwrap();
    (
        std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        keep_tx,
        log,
    )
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
    let bearer = req
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
        .map(|l| l.to_ascii_lowercase());
    let (status, body, extra) = if method == "POST" && target.contains("/token") {
        // refresh grants hand out a *new* access token; the engine must adopt it.
        // `rt-dead` mimics a revoked refresh token: invalid_grant → Reauth.
        // `rt-400` mimics a transient token-endpoint failure (non-invalid_grant
        // 400) — the proactive-refresh "grant is down" case.
        if req.contains("grant_type=refresh_token") {
            if req.contains("refresh_token=rt-dead") {
                (
                    400,
                    r#"{"error":"invalid_grant","error_description":"Bad Request"}"#,
                    vec![],
                )
            } else if req.contains("refresh_token=rt-400") {
                (
                    400,
                    r#"{"error":"temporarily_unavailable","error_description":"Bad Request"}"#,
                    vec![],
                )
            } else {
                (
                    200,
                    r#"{"access_token":"a2","expires_in":3599,"refresh_token":"r1"}"#,
                    vec![],
                )
            }
        } else {
            (
                200,
                r#"{"access_token":"a1","expires_in":3599,"refresh_token":"r1"}"#,
                vec![],
            )
        }
    } else if method == "POST" && target.contains("/revoke") {
        (200, r#"{}"#, vec![])
    } else if (target.starts_with("/cal/") || target.starts_with("/tasks/"))
        && matches!(
            bearer.as_deref(),
            Some("authorization: bearer stale") | Some("authorization: bearer expired")
        )
    {
        // any API call with an expired access token is 401
        (401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#, vec![])
    } else if (target.starts_with("/cal/") || target.starts_with("/tasks/"))
        && bearer.as_deref() == Some("authorization: bearer busy")
    {
        // rate limited: the client must surface `Retry-After` on the error
        (
            429,
            r#"{"error":{"code":429,"message":"Rate Limit Exceeded"}}"#,
            vec![("Retry-After", "7")],
        )
    } else if target.starts_with("/cal/users/me/calendarList") {
        (
            200,
            r#"{"items":[{"id":"primary","summary":"Primary","timeZone":"Europe/Kyiv","primary":true,"selected":true,"defaultReminders":[{"method":"popup","minutes":30}]}],"nextSyncToken":"CL1"}"#,
            vec![],
        )
    } else if method == "PATCH" && target.starts_with("/cal/calendars/") && !target.contains("/events") {
        // B8: per-calendar default reminders patch. Conditional write — the
        // mock 412s a PATCH that omits the `If-Match` header, so the test
        // proves the engine sent the stored etag.
        if !req.to_ascii_lowercase().contains("if-match:") {
            (
                412,
                r#"{"error":{"code":412,"message":"Precondition Failed"}}"#,
                vec![],
            )
        } else {
            (200, r#"{"id":"primary"}"#, vec![])
        }
    } else if target.starts_with("/cal/calendars/primary/events/") {
        // upsert a single event (outbox insert/update/move)
        (200, r#"{"id":"g-new"}"#, vec![])
    } else if method == "POST" && target.starts_with("/cal/calendars/primary/events") {
        (200, r#"{"id":"g-new","summary":"L"}"#, vec![])
    } else if target.starts_with("/cal/calendars/primary/events") {
        // GET: list events (incremental pull); a stale syncToken is 410 Gone
        if target.contains("syncToken=OLD") {
            (410, r#"{"error":{"code":410,"message":"Gone"}}"#, vec![])
        } else {
            (
                200,
                r#"{"items":[{"id":"g1","summary":"Remote","start":{"dateTime":"2026-12-15T09:00:00Z"},"end":{"dateTime":"2026-12-15T09:30:00Z"},"reminders":{"overrides":[{"method":"popup","minutes":5}]},"conferenceData":{"entryPoints":[{"uri":"https://meet.google.com/x","label":"Meet"}]}}],"nextSyncToken":"ST1"}"#,
                vec![],
            )
        }
    } else if target.starts_with("/tasks/users/@me/lists") {
        (200, r#"{"items":[{"id":"l1","title":"Work"}]}"#, vec![])
    } else if target.starts_with("/tasks/lists/l1/tasks") {
        (200, r#"{"items":[{"id":"t1","title":"Task","status":"needsAction"}]}"#, vec![])
    } else {
        (404, r#"{"error":{"message":"not found"}}"#, vec![])
    };
    (status, body.to_string(), extra)
}

fn find_req(log: &[String], needle: &str) -> Option<String> {
    log.iter().find(|r| r.contains(needle)).cloned()
}

fn has_req(log: &[String], needle: &str) -> bool {
    find_req(log, needle).is_some()
}

/// Positions (in arrival order) of the requests matching `needle`. The mock
/// handles one connection at a time, so log order == call order.
fn req_indexes(log: &[String], needle: &str) -> Vec<usize> {
    log.iter()
        .enumerate()
        .filter(|(_, r)| r.contains(needle))
        .map(|(i, _)| i)
        .collect()
}


fn events(db: &Db) -> Vec<Event> {
    db.list_events(Some(&["a1".into()]), DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
        .unwrap()
}

#[tokio::test]
async fn e2e_flush_outbox_then_incremental_pull() {
    let (addr, _keep) = start_mock();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    seed_event(&db, "ev-local", "L");
    db.enqueue(
        "a1",
        "event",
        "ev-local",
        "insert",
        "k1",
        Some(r#"{"calendarId":"primary","summary":"L"}"#),
        None,
        0,
    )
    .unwrap();

    let engine = SyncEngine::new(&db, &client);
    let mut t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };

    // outbox flush over real HTTP: the mock echoes a Google id, which the
    // engine must remap onto the local row
    let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
    assert_eq!(done, 1);
    assert!(db.pending_ops("a1").unwrap().is_empty());
    assert!(events(&db)
        .iter()
        .any(|e| e.id == "ev-local" && e.external_id.as_deref() == Some("g-new")));

    // full pull: calendars → events (cursor stored) → tasks → cursor advanced
    let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
    assert!(st.last_sync.is_some());
    let cals = db.list_calendars(Some(&["a1".into()])).unwrap();
    assert_eq!(cals.len(), 1);
    assert_eq!(cals[0].sync_token.as_deref(), Some("ST1"));
    assert!(events(&db).iter().any(|e| e.summary == "Remote"));
    assert!(events(&db).iter().any(|e| {
        e.conferences
            .first()
            .map(|c| c.entry_point.as_str())
            == Some("https://meet.google.com/x")
    }));
    let tasks = db.list_tasks("tl-a1-0").unwrap();
    assert_eq!(tasks.len(), 1);
    assert!(db.setting("last_sync:a1").unwrap().is_some());
}

#[tokio::test]
async fn e2e_410_clears_cursor_and_full_resync() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    seed_calendar(&db, "a1", "cal-a1-0", Some("OLD"));

    let engine = SyncEngine::new(&db, &client);
    let mut t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };
    engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

    // over real HTTP: the dead cursor is answered 410, then a *full* events GET
    let log = log.lock().unwrap();
    let gone = req_indexes(&log, "syncToken=OLD");
    let full = req_indexes(&log, "singleEvents=false");
    assert_eq!(gone.len(), 1, "{log:?}");
    assert!(full.len() >= 2 && gone[0] < full[1], "{log:?}");
    // and it was handled as Gone → no refresh was attempted
    assert!(!has_req(&log, "POST /token"), "{log:?}");
    drop(log);

    // engine contract: the dead cursor is cleared, everything is re-pulled in
    // full, and the *next* pull therefore runs as a full pull that stores the
    // fresh sync token again.
    let cal = db.list_calendars(Some(&["a1".into()])).unwrap().remove(0);
    assert_ne!(cal.sync_token.as_deref(), Some("OLD"));
    assert!(events(&db).iter().any(|e| e.summary == "Remote"));
    assert!(db.setting("last_sync:a1").unwrap().is_some());

    engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
    let cal = db.list_calendars(Some(&["a1".into()])).unwrap().remove(0);
    assert_eq!(cal.sync_token.as_deref(), Some("ST1"));
}

#[tokio::test]
async fn e2e_401_refreshes_token_and_retries() {
    let (addr, _keep) = start_mock();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    seed_event(&db, "ev-local", "L");
    db.enqueue(
        "a1",
        "event",
        "ev-local",
        "insert",
        "k1",
        Some(r#"{"calendarId":"primary","summary":"L"}"#),
        None,
        0,
    )
    .unwrap();

    let engine = SyncEngine::new(&db, &client);
    let mut t = OAuthTokens {
        access_token: "stale".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };
    // The mock answers 401 for the stale bearer, hands out "a2" on the
    // refresh grant, and accepts the retry. The engine must adopt the token.
    let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
    assert_eq!(done, 1);
    assert_eq!(t.access_token, "a2");
    assert!(db.pending_ops("a1").unwrap().is_empty());
    assert!(events(&db)
        .iter()
        .any(|e| e.id == "ev-local" && e.external_id.as_deref() == Some("g-new")));
}

#[tokio::test]
async fn e2e_401_on_pull_refreshes_and_retries() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();

    let engine = SyncEngine::new(&db, &client);
    let mut t = OAuthTokens {
        access_token: "stale".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };
    // calendarList 401 → one refresh grant (hands out "a2") → retried pull
    let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
    assert!(st.last_sync.is_some());
    assert_eq!(t.access_token, "a2");
    assert_eq!(t.refresh_token.as_deref(), Some("r1"));

    let cals = db.list_calendars(Some(&["a1".into()])).unwrap();
    assert_eq!(cals.len(), 1);
    assert_eq!(cals[0].sync_token.as_deref(), Some("ST1"));
    assert!(events(&db).iter().any(|e| e.summary == "Remote"));
    assert_eq!(db.list_tasks("tl-a1-0").unwrap().len(), 1);
    assert!(db.setting("last_sync:a1").unwrap().is_some());

    // exactly one refresh, exactly two calendarList calls (401 + retry)
    let log = log.lock().unwrap();
    assert_eq!(req_indexes(&log, "POST /token").len(), 1);
    assert_eq!(req_indexes(&log, "/users/me/calendarList").len(), 2);
    // the retried pull is *after* the refresh grant
    let refresh = req_indexes(&log, "POST /token")[0];
    let accepted = req_indexes(&log, "/users/me/calendarList")[1];
    assert!(refresh < accepted, "{log:?}");
}

#[tokio::test]
async fn e2e_remove_account_revokes_refresh_token() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    seed_calendar(&db, "a1", "cal-a1-0", Some("ST1"));
    seed_event(&db, "ev-1", "Local");
    db.enqueue(
        "a1",
        "event",
        "ev-1",
        "insert",
        "k1",
        Some(r#"{"calendarId":"primary"}"#),
        None,
        0,
    )
    .unwrap();
    db.set_setting("last_sync:a1", "2026-12-15T10:00:00+00:00")
        .unwrap();

    let engine = SyncEngine::new(&db, &client);
    let t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };
    let discarded = engine.remove_account("a1", &t).await.unwrap();

    // the revoke really goes out over HTTP, with the refresh token as query
    let log = log.lock().unwrap();
    let revoke = find_req(&log, "POST /revoke").expect("no revoke request");
    assert!(revoke.contains("token=r1"), "{revoke}");

    // contract: pending queue ops are reported as discarded and dropped with
    // the account, all owned rows cascade away, and the cursor is blanked
    assert_eq!(discarded, 1);
    assert!(db.list_accounts().unwrap().is_empty());
    assert!(db.list_calendars(Some(&["a1".into()])).unwrap().is_empty());
    assert!(events(&db).is_empty());
    assert!(db.pending_ops("a1").unwrap().is_empty());
    assert_eq!(db.setting("last_sync:a1").unwrap().as_deref(), Some(""));
}

#[tokio::test]
async fn e2e_429_retry_after_is_honored() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    let mut t = OAuthTokens {
        access_token: "busy".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };

    // raw client level: 429 + `Retry-After: 7` → Api error carrying the delay
    let raw = client.calendar_list(&t, None).await.unwrap_err();
    match &raw {
        GoogleError::Api {
            status,
            message,
            retry_after,
        } => {
            assert_eq!(*status, 429);
            assert_eq!(*retry_after, Some(7));
            assert_eq!(message, "Rate Limit Exceeded");
        }
        other => panic!("expected Api(429), got {other:?}"),
    }
    assert_eq!(raw.retry_in(), Some(7));

    // engine level: a 429 is *not* a refresh problem (no token grant, no
    // reauth) — it surfaces so the scheduler can honour Retry-After
    let err = SyncEngine::new(&db, &client)
        .pull_account("a1", &mut t, "cid", "sec")
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        GoogleError::Api {
            status: 429,
            retry_after: Some(7),
            ..
        }
    ));
    assert_eq!(err.retry_in(), Some(7));
    assert_eq!(gcalendar_sync::next_delay(3, &err), 7); // beats the 600s ladder step

    let log = log.lock().unwrap();
    assert!(
        !has_req(&log, "POST /token"),
        "429 must not trigger a refresh: {log:?}"
    );
    // pull aborted: nothing stored, account still Connected
    assert!(db.list_calendars(Some(&["a1".into()])).unwrap().is_empty());
    assert!(db.setting("last_sync:a1").unwrap().is_none());
    assert_eq!(
        db.list_accounts().unwrap()[0].status,
        AccountStatus::Connected
    );
    assert_eq!(t.access_token, "busy");
}

#[tokio::test]
async fn e2e_multi_account_isolation() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = Db::open_in_memory().unwrap();
    seed_account(&db, "a1", "u@e.c", true);
    seed_account(&db, "a2", "dead@e.c", false);

    let engine = SyncEngine::new(&db, &client);
    let mut t1 = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };
    let mut t2 = OAuthTokens {
        access_token: "stale".into(),
        refresh_token: Some("rt-dead".into()),
        expires_at: 0,
    };

    // a1 pulls fine
    engine.pull_account("a1", &mut t1, "cid", "sec").await.unwrap();
    let cals1 = db.list_calendars(Some(&["a1".into()])).unwrap();
    assert_eq!(cals1.len(), 1);
    assert_eq!(cals1[0].sync_token.as_deref(), Some("ST1"));
    assert!(events(&db).iter().any(|e| e.summary == "Remote"));

    // a2: 401 → refresh with a dead refresh token → invalid_grant → Reauth
    let err = engine
        .pull_account("a2", &mut t2, "cid", "sec")
        .await
        .unwrap_err();
    assert!(matches!(err, GoogleError::Reauth(_)), "{err:?}");

    // only a2 is marked Reauth; a1 keeps working and its data is untouched
    let accounts = db.list_accounts().unwrap();
    let find = |id: &str| accounts.iter().find(|a| a.id == id).unwrap().status.clone();
    assert_eq!(find("a1"), AccountStatus::Connected);
    assert_eq!(find("a2"), AccountStatus::Reauth);
    assert_eq!(
        db.list_calendars(Some(&["a2".into()])).unwrap().len(),
        0
    );
    assert!(db
        .list_events(Some(&["a2".into()]), DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
        .unwrap()
        .is_empty());
    assert!(db.setting("last_sync:a2").unwrap().is_none());
    let cals1 = db.list_calendars(Some(&["a1".into()])).unwrap();
    assert_eq!(cals1.len(), 1);
    assert_eq!(cals1[0].sync_token.as_deref(), Some("ST1"));
    assert!(events(&db).iter().any(|e| e.summary == "Remote"));
    assert!(db.setting("last_sync:a1").unwrap().is_some());

    // the dead grant really was rejected by the server, not short-circuited
    let log = log.lock().unwrap();
    assert!(has_req(&log, "POST /token"), "{log:?}");
}

// ---------- proactive (pre-sync) refresh ----------
//
// The tick in both shells is: load tokens → `maybe_refresh` (proactive) →
// `flush_outbox` → `pull_account` → save tokens. These tests exercise that
// order over real HTTP (reqwest against the mock), asserting the wire-level
// request log and the tokens the engine adopted. The mock 401s any API call
// carrying the `expired` bearer, so "the API call carries X" is provable: X
// must not be `expired`.

#[tokio::test]
async fn e2e_proactive_refresh_before_first_api_call() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();

    let engine = SyncEngine::new(&db, &client);
    // near expiry (inside the 30 s early-refresh margin) + valid refresh token
    let mut t = OAuthTokens {
        access_token: "expired".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };

    // tick start: the proactive refresh fires exactly once and adopts the grant
    let refreshed = engine.maybe_refresh("a1", &mut t, "cid", "sec").await.unwrap();
    assert!(refreshed, "an expired token must refresh proactively");
    assert_eq!(t.access_token, "a2", "the granted access token is adopted");
    assert_eq!(t.refresh_token.as_deref(), Some("r1"), "the grant's refresh token is kept");

    // the cycle then runs with the adopted token (flush: no ops → zero calls)
    let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
    assert_eq!(done, 0);
    // and the pull goes out on the fresh token, never the expired one
    let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
    assert!(st.last_sync.is_some());

    let log = log.lock().unwrap();
    // exactly ONE token grant, and it precedes the FIRST API call of the sync
    let grants = req_indexes(&log, "POST /token");
    assert_eq!(grants.len(), 1, "exactly one proactive grant: {log:?}");
    let cal = req_indexes(&log, "/users/me/calendarList");
    assert!(!cal.is_empty(), "the pull issued a calendarList: {log:?}");
    assert!(grants[0] < cal[0], "the grant must land before the first API call: {log:?}");
    drop(log);

    // Adoption is proven by the single grant + a *successful* pull: had any API
    // call gone out on the still-expired token, the mock would have answered
    // 401 and the reactive path would have issued a SECOND `POST /token` (the
    // `e2e_401_on_pull_refreshes_and_retries` pattern) — the count is one and
    // the pull completed, so the API calls ran on the adopted `a2` token.
    // (The `http_e2e` log records `METHOD /path` only, not the bearer.)
    assert_eq!(t.access_token, "a2");
    assert_eq!(t.refresh_token.as_deref(), Some("r1"));
}

#[tokio::test]
async fn e2e_proactive_refresh_skips_fresh_token() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();

    let engine = SyncEngine::new(&db, &client);
    // well outside the 30 s early-refresh margin
    let mut t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: chrono::Utc::now().timestamp() + 3600,
    };

    let refreshed = engine.maybe_refresh("a1", &mut t, "cid", "sec").await.unwrap();
    assert!(!refreshed, "a fresh token must not be refreshed");
    engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

    let log = log.lock().unwrap();
    assert!(!has_req(&log, "POST /token"), "no grant for a fresh token: {log:?}");
    assert!(has_req(&log, "/users/me/calendarList"), "the pull still ran: {log:?}");
    drop(log);
    assert_eq!(t.access_token, "a1", "the token is untouched");
}

#[tokio::test]
async fn e2e_proactive_refresh_transient_failure_still_syncs() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();

    let engine = SyncEngine::new(&db, &client);
    // Pinned current behavior: the token is expired per its local bookkeeping
    // (`expires_at` in the past, so `is_expired` fires the proactive refresh),
    // but the access token the server still accepts. The refresh *grant* itself
    // fails with a transient 400 (`rt-400`). The engine must not let that
    // failure block the cycle: it keeps the old (still-valid) token and the
    // sync completes on it. No reauth is recorded — a transient grant failure
    // is not a dead-grant condition.
    let mut t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("rt-400".into()),
        expires_at: chrono::Utc::now().timestamp() - 10,
    };

    let refreshed = engine.maybe_refresh("a1", &mut t, "cid", "sec").await.unwrap();
    assert!(!refreshed, "a transient grant failure must not report a fresh token");
    assert_eq!(t.access_token, "a1", "the old token is kept");
    assert_eq!(
        db.list_accounts().unwrap()[0].status,
        AccountStatus::Connected,
        "a transient grant failure is not a reauth condition"
    );

    // the cycle proceeds on the old token and completes normally
    let st = engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();
    assert!(st.last_sync.is_some());
    assert_eq!(t.access_token, "a1", "the pull ran on the old token, no adoption");

    let log = log.lock().unwrap();
    // exactly ONE grant — the failed proactive attempt. Because the old token
    // still works, the reactive 401 path never fires, so there is no second grant.
    assert_eq!(req_indexes(&log, "POST /token").len(), 1, "{log:?}");
    let cal = req_indexes(&log, "/users/me/calendarList");
    assert_eq!(cal.len(), 1, "one pull, no retry: {log:?}");
    drop(log);
}

#[tokio::test]
async fn insert_guard_drops_create_when_row_deleted_before_flush() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    seed_calendar(&db, "a1", "cal-a1-0", Some("primary"));
    seed_event(&db, "ev-tomb", "Tomb");

    // Queue a create op for the event
    db.enqueue(
        "a1",
        "event",
        "ev-tomb",
        "insert",
        "k1",
        Some(r#"{"calendarId":"primary","summary":"Tomb"}"#),
        None,
        0,
    )
    .unwrap();

    // Mark the local event as deleted before flush
    let now = chrono::Utc::now();
    let now_rfc3339 = now.to_rfc3339();
    let _ = db
        .conn()
        .execute(
            "UPDATE events SET deleted_at=?1 WHERE id=?2",
            rusqlite::params![now_rfc3339, "ev-tomb"],
        )
        .unwrap();

    let engine = SyncEngine::new(&db, &client);
    let mut t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };

    // Flush should discard the create op since row is deleted
    let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
    assert_eq!(done, 1, "one op marked done (discarded)");

    // Assert zero POST /events for this event (tombstone guard fired)
    let log_guard = log.lock().unwrap();
    let find = find_req(&log_guard, "POST /cal/calendars/primary/events");
    assert!(find.is_none(), "expected no POST /events, got: {find:?}");

    // Assert the outbox row reached terminal state (discarded)
    let pending = db.pending_ops("a1").unwrap();
    assert!(pending.is_empty(), "outbox should be empty after flush guard test, pending: {pending:?}");
}

#[tokio::test]
async fn insert_shipped_then_delete_still_ships_delete() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    seed_calendar(&db, "a1", "cal-a1-0", Some("primary"));
    seed_event(&db, "ev-ship", "Shipped");

    // Step 1: create op ships (mock returns Google id "g1")
    db.enqueue(
        "a1",
        "event",
        "ev-ship",
        "insert",
        "k1",
        Some(r#"{"calendarId":"primary","summary":"Shipped"}"#),
        None,
        0,
    )
    .unwrap();
    let mut t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };
    let engine = SyncEngine::new(&db, &client);
    let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
    assert_eq!(done, 1, "create op shipped");
    // The mock returns {"id":"g1","summary":"Shipped"}, so external_id = "g1"

    // Step 2: queue a delete op for the same event
    db.enqueue(
        "a1",
        "event",
        "ev-ship",
        "delete",
        "k2",
        Some(r#"{"calendarId":"primary"}"#),
        None,
        0,
    )
    .unwrap();

    // Second flush: the create op is already terminal (shipped by the first
    // flush), so only the delete op ships now.
    let done = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();
    assert_eq!(done, 1, "delete op shipped on the second flush");

    // Assert POST create then DELETE observed in order
    let log_guard = log.lock().unwrap();
    let create_idx = req_indexes(&log_guard, "POST /cal/calendars/primary/events");
    let delete_idx = req_indexes(&log_guard, "/cal/calendars/primary/events/");
    assert!(
        !create_idx.is_empty() && !delete_idx.is_empty(),
        "expected POST create and DELETE observed"
    );
    // Create must come before delete
    assert!(
        create_idx[0] < delete_idx[0],
        "CREATE must ship before DELETE, got create@{}, delete@{}",
        create_idx[0], delete_idx[0]
    );
}

#[tokio::test]
async fn plain_create_no_conference_data_in_body() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    seed_calendar(&db, "a1", "cal-a1-0", Some("primary"));
    seed_event(&db, "ev-plain", "Plain");

    // Queue a plain create (no meet flag) — payload has no conference_data
    db.enqueue(
        "a1",
        "event",
        "ev-plain",
        "insert",
        "k1",
        Some(r#"{"calendarId":"primary","summary":"Plain"}"#),
        None,
        0,
    )
    .unwrap();

    let mut t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };
    let engine = SyncEngine::new(&db, &client);
    let _ = engine.flush_outbox("a1", &mut t, "cid", "sec").await.unwrap();

    // Assert the POST body had no conference_data key
    let log_guard = log.lock().unwrap();
    let has_present = req_indexes(&log_guard, "conference_data_present").len() > 0;
    let has_absent = req_indexes(&log_guard, "conference_data_absent").len() > 0;
    assert!(
        !has_present,
        "plain create must not have conference_data_present in POST body, log: {log:?}"
    );
    assert!(
        has_absent,
        "plain create must have conference_data_absent in POST body, log: {log:?}"
    );
}

/// B8: a staged per-calendar default-reminders edit reaches Google as exactly
/// one `PATCH /calendars/{id}` at sync-cycle start — carrying the stored etag
/// as `If-Match` (the mock 412s a PATCH without it) — and the staged marker is
/// cleared. The pull that follows in the same cycle is authoritative: the
/// calendarList echo lands in the db columns.
#[tokio::test]
async fn e2e_calendar_default_reminders_patch_then_pull() {
    let (addr, _keep, log) = start_mock_logged();
    let base = format!("http://{addr}");
    let client = HttpGoogle::with_bases(
        &format!("{base}/cal"),
        &format!("{base}/tasks"),
        &format!("{base}/token"),
        &format!("{base}/revoke"),
    );
    let db = seed_db();
    seed_calendar(&db, "a1", "cal-a1-0", None);
    db.conn()
        .execute(
            "UPDATE calendars SET etag='\"E1\"' WHERE id='cal-a1-0'",
            [],
        )
        .unwrap();
    db.set_calendar_default_reminders("cal-a1-0", &[], &[]).unwrap();
    // the user stages a local edit (the calendar-reminders modal's write path)
    db.stage_calendar_default_reminders(
        "cal-a1-0",
        &[gcalendar_core::models::Reminder {
            method: gcalendar_core::models::ReminderMethod::Popup,
            amount: 45,
            unit: gcalendar_core::models::ReminderUnit::Minute,
        }],
        &[],
    )
    .unwrap();

    let engine = SyncEngine::new(&db, &client);
    let mut t = OAuthTokens {
        access_token: "a1".into(),
        refresh_token: Some("r1".into()),
        expires_at: 0,
    };
    engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

    let log_guard = log.lock().unwrap();
    // exactly one PATCH /calendars/primary, and it carried If-Match (else 412
    // would have failed the push and kept the marker)
    assert_eq!(
        req_indexes(&log_guard, "PATCH /cal/calendars/primary").len(),
        1,
        "exactly one calendar PATCH: {log_guard:?}"
    );
    drop(log_guard);
    assert!(
        db.staged_calendar_default_reminders().unwrap().is_empty(),
        "marker cleared after the successful push"
    );

    // the pull's calendarList echo (popup 30) is the last-pulled authority
    let (d, ad) = db.calendar_default_reminders("cal-a1-0").unwrap().unwrap();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].amount, 30);
    assert!(ad.is_empty());
}
