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
        time_zone: Some("Europe/Kyiv".into()),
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
        if req.contains("grant_type=refresh_token") {
            if req.contains("refresh_token=rt-dead") {
                (
                    400,
                    r#"{"error":"invalid_grant","error_description":"Bad Request"}"#,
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
        && bearer.as_deref() == Some("authorization: bearer stale")
    {
        // any API call with the expired access token is 401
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
            r#"{"items":[{"id":"primary","summary":"Primary","timeZone":"Europe/Kyiv","primary":true,"selected":true}],"nextSyncToken":"CL1"}"#,
            vec![],
        )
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
    } else if target.starts_with("/tasks/users/me/lists") {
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
