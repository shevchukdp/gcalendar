//! `HttpGoogle` protocol/error-mapping tests against a scripted loopback
//! server (`127.0.0.1:0`). No external network access is performed.

mod common;

use common::{MockServer, Reply, client_for, query_params, tokens};
use gcalendar_google::client::{GoogleApi, GoogleError, PullOutcome};
use gcalendar_google::dto::SendUpdates;

fn api_status(err: &GoogleError) -> Option<(u16, &str)> {
    match err {
        GoogleError::Api { status, message, .. } => Some((*status, message.as_str())),
        _ => None,
    }
}

// ---------- calendarList ----------

#[tokio::test]
async fn calendar_list_full_and_incremental_tokens() {
    let server = MockServer::start(vec![
        Reply::json(
            200,
            r#"{"kind":"calendar#calendarList","nextSyncToken":"cal-sync-1",
                "items":[{"id":"primary","summary":"Primary","timeZone":"Europe/Kyiv","primary":true},
                         {"id":"work@group","summary":"Work","selected":false,"etag":"\"w1\""}]}"#,
        ),
        Reply::json(
            200,
            r#"{"items":[{"id":"primary","summary":"Primary 2","primary":true}],"nextSyncToken":"cal-sync-2"}"#,
        ),
    ])
    .await;
    let client = client_for(&server);

    let (items, next) = client
        .calendar_list(&tokens(), None)
        .await
        .expect("first calendar list");
    assert_eq!(next.as_deref(), Some("cal-sync-1"));
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, "primary");
    assert_eq!(items[0].primary, Some(true));
    assert_eq!(items[0].selected, None);
    assert_eq!(items[1].id, "work@group");
    assert_eq!(items[1].selected, Some(false));
    assert_eq!(items[1].time_zone, None);

    let (items2, next2) = client
        .calendar_list(&tokens(), Some("cal-sync-1"))
        .await
        .expect("incremental calendar list");
    assert_eq!(next2.as_deref(), Some("cal-sync-2"));
    assert_eq!(items2.len(), 1);
    assert_eq!(items2[0].summary.as_deref(), Some("Primary 2"));

    let reqs = server.records();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].method, "GET");
    assert_eq!(reqs[0].path, "/calendar/users/me/calendarList");
    assert_eq!(reqs[0].query_param("maxResults").as_deref(), Some("250"));
    assert_eq!(reqs[0].query_param("syncToken"), None);
    assert_eq!(reqs[0].header("authorization"), Some("Bearer test-access-token"));
    assert_eq!(reqs[1].query_param("syncToken").as_deref(), Some("cal-sync-1"));
    assert_eq!(reqs[1].query_param("maxResults").as_deref(), Some("250"));
}

#[tokio::test]
async fn calendar_list_missing_items_and_token_default_empty() {
    let server = MockServer::start(vec![Reply::json(200, r#"{"kind":"calendar#calendarList"}"#)]).await;
    let client = client_for(&server);
    let (items, next) = client.calendar_list(&tokens(), None).await.unwrap();
    assert!(items.is_empty());
    assert!(next.is_none());
}

#[tokio::test]
async fn calendar_list_malformed_items_fall_back_to_empty() {
    // `items` is not an array of GCalendarItem; the client degrades to [].
    let server = MockServer::start(vec![Reply::json(200, r#"{"items":"garbage","nextSyncToken":"t"}"#)]).await;
    let client = client_for(&server);
    let (items, next) = client.calendar_list(&tokens(), None).await.unwrap();
    assert!(items.is_empty());
    assert_eq!(next.as_deref(), Some("t"));
}

// ---------- events.list / PullOutcome ----------

#[tokio::test]
async fn events_list_full_returns_full_outcome_with_sync_token() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"kind":"calendar#events","nextSyncToken":"ev-sync-1",
            "items":[
              {"id":"e1","summary":"One","start":{"dateTime":"2026-12-15T09:00:00+02:00","timeZone":"Europe/Kyiv"},"end":{"dateTime":"2026-12-15T09:30:00+02:00","timeZone":"Europe/Kyiv"}},
              {"id":"e2","summary":"All day","start":{"date":"2026-12-16"},"end":{"date":"2026-12-17"}}
            ]}"#,
    )])
    .await;
    let client = client_for(&server);

    let out = client.events_list(&tokens(), "primary", None).await.unwrap();
    match out {
        PullOutcome::Full { items, next_sync_token } => {
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].id.as_deref(), Some("e1"));
            assert_eq!(items[0].start.as_ref().unwrap().time_zone.as_deref(), Some("Europe/Kyiv"));
            assert_eq!(items[1].start.as_ref().unwrap().date.as_deref(), Some("2026-12-16"));
            assert_eq!(next_sync_token.as_deref(), Some("ev-sync-1"));
        }
        other => panic!("expected Full, got {other:?}"),
    }

    let reqs = server.records();
    assert_eq!(reqs[0].path, "/calendar/calendars/primary/events");
    assert_eq!(reqs[0].query_param("maxResults").as_deref(), Some("250"));
    assert_eq!(reqs[0].query_param("singleEvents").as_deref(), Some("false"));
    assert_eq!(reqs[0].query_param("syncToken"), None);
    assert_eq!(reqs[0].header("authorization"), Some("Bearer test-access-token"));
}

#[tokio::test]
async fn events_list_incremental_sends_sync_token_and_marks_outcome() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"items":[{"id":"e3","status":"cancelled","start":{"date":"2026-12-15"}}],"nextSyncToken":"ev-sync-2"}"#,
    )])
    .await;
    let client = client_for(&server);

    let out = client.events_list(&tokens(), "team@group", Some("ev-sync-1")).await.unwrap();
    match out {
        PullOutcome::Incremental { items, next_sync_token } => {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].status.as_deref(), Some("cancelled"));
            assert_eq!(next_sync_token.as_deref(), Some("ev-sync-2"));
        }
        other => panic!("expected Incremental, got {other:?}"),
    }
    // The calendar id is percent-encoded inside the client (`@` → `%40`).
    assert_eq!(server.records()[0].path, "/calendar/calendars/team%40group/events");
}

#[tokio::test]
async fn events_list_percent_encodes_special_calendar_ids() {
    // A group/holiday calendar id carries `#` and `@`. A raw `#` would be
    // parsed as a URL fragment by reqwest, so the client encodes the segment.
    let server = MockServer::start(vec![Reply::json(200, r#"{"items":[]}"#)]).await;
    let client = client_for(&server);

    let out = client
        .events_list(&tokens(), "uk.UA#holiday@group.v.calendar.google.com", None)
        .await
        .unwrap();
    assert!(matches!(out, PullOutcome::Full { .. }));

    let reqs = server.records();
    assert_eq!(
        reqs[0].path,
        "/calendar/calendars/uk.UA%23holiday%40group.v.calendar.google.com/events"
    );
    assert!(!reqs[0].path.contains('#'), "raw `#` leaked into the path");
}

#[tokio::test]
async fn events_list_410_gone_yields_gone_outcome_with_or_without_sync_token() {
    let server = MockServer::start(vec![
        Reply::json(410, r#"{"error":{"code":410,"message":"fullSyncRequired"}}"#),
        Reply::json(410, r#"{"error":{"code":410,"message":"fullSyncRequired"}}"#),
    ])
    .await;
    let client = client_for(&server);

    let out = client.events_list(&tokens(), "primary", Some("stale")).await.unwrap();
    assert!(matches!(out, PullOutcome::Gone));

    let out = client.events_list(&tokens(), "primary", None).await.unwrap();
    assert!(matches!(out, PullOutcome::Gone));
}

#[tokio::test]
async fn events_list_404_dead_calendar_yields_gone_outcome() {
    let server = MockServer::start(vec![
        Reply::json(404, r#"{"error":{"code":404,"message":"Not Found"}}"#),
        Reply::json(404, r#"{"error":{"code":404,"message":"Not Found"}}"#),
    ])
    .await;
    let client = client_for(&server);

    let out = client
        .events_list(&tokens(), "dead@group.calendar.google.com", Some("stale"))
        .await
        .unwrap();
    assert!(matches!(out, PullOutcome::Gone));
    assert_eq!(
        server.records()[0].path,
        "/calendar/calendars/dead%40group.calendar.google.com/events"
    );

    let out = client
        .events_list(&tokens(), "dead@group.calendar.google.com", None)
        .await
        .unwrap();
    assert!(matches!(out, PullOutcome::Gone));
}

#[tokio::test]
async fn events_list_missing_next_sync_token_is_none() {
    let server = MockServer::start(vec![Reply::json(200, r#"{}"#)]).await;
    let client = client_for(&server);
    let out = client.events_list(&tokens(), "primary", None).await.unwrap();
    match out {
        PullOutcome::Full { items, next_sync_token } => {
            assert!(items.is_empty());
            assert!(next_sync_token.is_none());
        }
        other => panic!("expected Full, got {other:?}"),
    }
}

// ---------- error mapping: status codes ----------

#[tokio::test]
async fn error_json_body_maps_to_api_variant_per_status() {
    let cases: [(u16, &str, &str); 5] = [
        (401, r#"{"error":{"code":401,"message":"Invalid Credentials","errors":[{"reason":"authError"}]}}"#, "Invalid Credentials"),
        (403, r#"{"error":{"code":403,"message":"Rate Limit Exceeded","errors":[{"reason":"rateLimitExceeded"}]}}"#, "Rate Limit Exceeded"),
        (404, r#"{"error":{"code":404,"message":"Not Found"}}"#, "Not Found"),
        (429, r#"{"error":{"code":429,"message":"Too Many Requests"}}"#, "Too Many Requests"),
        (503, r#"{"error":{"code":503,"message":"The service is currently unavailable."}}"#, "The service is currently unavailable."),
    ];
    for (status, body, expected_msg) in cases {
        let server = MockServer::start(vec![Reply::json(status, body)]).await;
        let client = client_for(&server);
        let err = client.calendar_list(&tokens(), None).await.expect_err("must fail");
        let (got_status, got_msg) = api_status(&err).unwrap_or_else(|| panic!("expected Api for {status}, got {err:?}"));
        assert_eq!(got_status, status);
        assert_eq!(got_msg, expected_msg);
        assert_eq!(err.retry_in(), None, "no Retry-After header on {status}");
    }
}

#[tokio::test]
async fn error_body_with_string_error_maps_to_api_message() {
    let server = MockServer::start(vec![Reply::json(
        403,
        r#"{"error":"accessNotConfigured","error_description":"API not enabled"}"#,
    )])
    .await;
    let client = client_for(&server);
    let err = client.calendar_list(&tokens(), None).await.unwrap_err();
    assert_eq!(api_status(&err), Some((403, "accessNotConfigured")));
}

#[tokio::test]
async fn error_body_shapes_report_fallback_or_bounded_snippet() {
    let server = MockServer::start(vec![
        Reply::json(500, r#"{"error":{"code":500}}"#),
        Reply::json(500, r#"{"unexpected":"shape"}"#),
    ])
    .await;
    let client = client_for(&server);

    let err = client.calendar_list(&tokens(), None).await.unwrap_err();
    assert_eq!(api_status(&err), Some((500, "error")));

    let err = client.calendar_list(&tokens(), None).await.unwrap_err();
    // JSON without an `error` key is not the standard shape → bounded snippet
    assert_eq!(
        api_status(&err),
        Some((500, "unparseable response (22 bytes): {\"unexpected\":\"shape\"}"))
    );
}

#[tokio::test]
async fn non_json_error_body_still_maps_to_api_status() {
    let server = MockServer::start(vec![Reply::text(502, "<html>Bad Gateway</html>")]).await;
    let client = client_for(&server);
    let err = client.calendar_list(&tokens(), None).await.unwrap_err();
    // a non-JSON body is still the Api variant, now with a raw snippet —
    // and an HTML body names the proxy suspicion (0.18.0)
    assert_eq!(
        api_status(&err),
        Some((
            502,
            "unparseable response (24 bytes): <html>Bad Gateway</html> — non-JSON body: possibly a proxy or middlebox (set a proxy address in Settings → Network proxy)"
        ))
    );
}

#[tokio::test]
async fn non_json_error_body_carries_a_bounded_snippet() {
    // a proxy/CDN error page stays diagnosable: the message starts with the
    // `unparseable response` prefix and carries the trimmed raw snippet
    let server =
        MockServer::start(vec![Reply::text(404, "<html>proxy error page</html>")]).await;
    let client = client_for(&server);
    let err = client.calendar_list(&tokens(), None).await.unwrap_err();
    let (status, msg) =
        api_status(&err).unwrap_or_else(|| panic!("expected Api, got {err:?}"));
    assert_eq!(status, 404);
    assert!(msg.starts_with("unparseable response ("), "got {msg}");
    assert!(msg.contains("proxy error page"), "got {msg}");
}

#[tokio::test]
async fn events_list_410_only_affects_events_list_not_other_endpoints() {
    let server = MockServer::start(vec![
        Reply::json(410, r#"{"error":{"message":"gone"}}"#),
        Reply::json(410, r#"{"error":{"message":"gone"}}"#),
    ])
    .await;
    let client = client_for(&server);

    // events_list maps 410 to PullOutcome::Gone...
    assert!(matches!(client.events_list(&tokens(), "primary", None).await.unwrap(), PullOutcome::Gone));

    // ...while other endpoints surface 410 as GoogleError::Api with canonical message.
    let err = client.calendar_list(&tokens(), None).await.unwrap_err();
    assert_eq!(api_status(&err), Some((410, "gone")));
}

#[tokio::test]
async fn event_delete_410_is_api_error_410() {
    let server = MockServer::start(vec![Reply::json(410, r#"{"error":{"message":"Resource deleted"}}"#)]).await;
    let client = client_for(&server);
    let err = client.event_delete(&tokens(), "primary", "e1", None).await.unwrap_err();
    assert_eq!(api_status(&err), Some((410, "gone")));
    assert_eq!(err.retry_in(), None);
}

// ---------- Retry-After ----------

#[tokio::test]
async fn retry_after_seconds_is_carried_into_retry_in() {
    let server = MockServer::start(vec![
        Reply::json(429, r#"{"error":{"message":"Rate Limit Exceeded"}}"#).header("Retry-After", "17"),
        Reply::json(503, r#"{"error":{"message":"Backend Error"}}"#).header("retry-after", " 5 "),
    ])
    .await;
    let client = client_for(&server);

    let err = client.events_list(&tokens(), "primary", None).await.unwrap_err();
    assert_eq!(api_status(&err), Some((429, "Rate Limit Exceeded")));
    assert_eq!(err.retry_in(), Some(17));

    let err = client.events_list(&tokens(), "primary", None).await.unwrap_err();
    assert_eq!(api_status(&err), Some((503, "Backend Error")));
    assert_eq!(err.retry_in(), Some(5));
}

#[tokio::test]
async fn retry_after_invalid_value_is_ignored() {
    let server = MockServer::start(vec![
        Reply::json(429, r#"{"error":{"message":"slow down"}}"#).header("Retry-After", "soon"),
        Reply::json(429, r#"{"error":{"message":"slow down"}}"#).header("Retry-After", "-3"),
    ])
    .await;
    let client = client_for(&server);
    for _ in 0..2 {
        let err = client.calendar_list(&tokens(), None).await.unwrap_err();
        assert!(matches!(err, GoogleError::Api { status: 429, retry_after: None, .. }));
        assert_eq!(err.retry_in(), None);
    }
}

#[tokio::test]
async fn retry_after_http_date_is_not_parsed_current_gap() {
    // Documented limitation: the client parses only delta-seconds; an
    // HTTP-date Retry-After yields `retry_after: None`.
    let date = chrono::Utc::now() + chrono::Duration::seconds(30);
    let server = MockServer::start(vec![
        Reply::json(429, r#"{"error":{"message":"Rate Limit Exceeded"}}"#)
            .header("Retry-After", &date.format("%a, %d %b %Y %H:%M:%S GMT").to_string()),
    ])
    .await;
    let client = client_for(&server);
    let err = client.calendar_list(&tokens(), None).await.unwrap_err();
    match err {
        GoogleError::Api { status: 429, retry_after, .. } => assert_eq!(retry_after, None),
        other => panic!("expected Api(429), got {other:?}"),
    }
    assert_eq!(err.retry_in(), None);
}

#[tokio::test]
async fn retry_in_is_none_for_non_api_errors() {
    assert_eq!(GoogleError::Auth("x".into()).retry_in(), None);
    assert_eq!(GoogleError::Reauth("invalid_grant".into()).retry_in(), None);
}

// ---------- transport / HTTP error variant ----------

#[tokio::test]
async fn unreachable_server_maps_to_http_error() {
    // Reserve an ephemeral loopback port and close it immediately so the
    // client's connection attempt is refused.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_port = listener.local_addr().unwrap().port();
    drop(listener);
    let dead = gcalendar_google::client::HttpGoogle::with_bases(
        &format!("http://127.0.0.1:{dead_port}/calendar"),
        &format!("http://127.0.0.1:{dead_port}/tasks"),
        &format!("http://127.0.0.1:{dead_port}/token"),
        &format!("http://127.0.0.1:{dead_port}/revoke"),
    );
    let err = dead.calendar_list(&tokens(), None).await.unwrap_err();
    assert!(matches!(err, GoogleError::Http(_)), "expected Http(_), got {err:?}");
    assert_eq!(err.retry_in(), None);
    assert!(err.to_string().starts_with("http: "));
}

#[tokio::test]
async fn dropped_connection_maps_to_http_error_for_events_list() {
    let server = MockServer::start(vec![Reply::close_without_response()]).await;
    let client = client_for(&server);
    let err = client.events_list(&tokens(), "primary", None).await.unwrap_err();
    assert!(matches!(err, GoogleError::Http(_)), "expected Http(_), got {err:?}");
}

#[tokio::test]
async fn non_json_success_body_maps_to_http_decode_error() {
    let server = MockServer::start(vec![Reply::text(200, "not json")]).await;
    let client = client_for(&server);
    let err = client.calendar_list(&tokens(), None).await.unwrap_err();
    assert!(matches!(err, GoogleError::Http(_)), "expected Http(_), got {err:?}");
}

// ---------- event upsert / delete / move ----------

#[tokio::test]
async fn event_upsert_create_posts_json_payload_and_parses_event() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"id":"new-1","etag":"\"e1\"","summary":"Created","start":{"dateTime":"2026-12-15T09:00:00Z"},"end":{"dateTime":"2026-12-15T10:00:00Z"}}"#,
    )])
    .await;
    let client = client_for(&server);
    let payload = serde_json::json!({
        "summary": "Created",
        "start": {"dateTime": "2026-12-15T09:00:00Z"},
        "end": {"dateTime": "2026-12-15T10:00:00Z"}
    });
    let ev = client
        .event_upsert(&tokens(), "primary", payload.clone(), None, None)
        .await
        .unwrap();
    assert_eq!(ev.id.as_deref(), Some("new-1"));
    assert_eq!(ev.summary.as_deref(), Some("Created"));
    assert_eq!(ev.etag.as_deref(), Some("\"e1\""));

    let reqs = server.records();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, "/calendar/calendars/primary/events");
    assert_eq!(reqs[0].json_body(), payload);
    assert!(reqs[0].header("content-type").unwrap().starts_with("application/json"));
    // inserts never carry the sendUpdates param (B9: update/delete concern)
    assert_eq!(reqs[0].query_param("sendUpdates"), None);
}

#[tokio::test]
async fn event_upsert_update_patches_event_id() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"id":"ev-1","etag":"\"e2\"","summary":"Updated"}"#,
    )])
    .await;
    let client = client_for(&server);
    let payload = serde_json::json!({"summary": "Updated"});
    let ev = client
        .event_upsert(&tokens(), "primary", payload.clone(), Some("ev-1"), None)
        .await
        .unwrap();
    assert_eq!(ev.summary.as_deref(), Some("Updated"));

    let reqs = server.records();
    assert_eq!(reqs[0].method, "PATCH");
    assert_eq!(reqs[0].path, "/calendar/calendars/primary/events/ev-1");
    assert_eq!(reqs[0].json_body(), payload);
    // B9: no choice passed → the param is absent entirely (Google's default)
    assert_eq!(reqs[0].query_param("sendUpdates"), None);
}

#[tokio::test]
async fn event_upsert_update_sends_send_updates_query_when_chosen() {
    let server = MockServer::start(vec![Reply::json(200, r#"{"id":"ev-1"}"#)]).await;
    let client = client_for(&server);
    client
        .event_upsert(
            &tokens(),
            "primary",
            serde_json::json!({"summary": "Updated"}),
            Some("ev-1"),
            Some(SendUpdates::All),
        )
        .await
        .unwrap();
    let reqs = server.records();
    assert_eq!(reqs[0].method, "PATCH");
    assert_eq!(reqs[0].query_param("sendUpdates").as_deref(), Some("all"));
}

#[tokio::test]
async fn event_upsert_external_only_wire_value() {
    let server = MockServer::start(vec![Reply::json(200, r#"{"id":"ev-1"}"#)]).await;
    let client = client_for(&server);
    client
        .event_upsert(
            &tokens(),
            "primary",
            serde_json::json!({}),
            Some("ev-1"),
            Some(SendUpdates::ExternalOnly),
        )
        .await
        .unwrap();
    assert_eq!(
        server.records()[0].query_param("sendUpdates").as_deref(),
        Some("externalOnly")
    );
}

#[tokio::test]
async fn event_upsert_error_status_maps_to_api_error() {
    let server = MockServer::start(vec![Reply::json(
        403,
        r#"{"error":{"code":403,"message":"Forbidden","errors":[{"reason":"forbidden"}]}}"#,
    )])
    .await;
    let client = client_for(&server);
    let err = client
        .event_upsert(&tokens(), "primary", serde_json::json!({"summary": "x"}), Some("ev-1"), None)
        .await
        .unwrap_err();
    assert_eq!(api_status(&err), Some((403, "Forbidden")));
}

#[tokio::test]
async fn event_delete_sends_delete_and_accepts_204() {
    let server = MockServer::start(vec![Reply::empty(204)]).await;
    let client = client_for(&server);
    client.event_delete(&tokens(), "primary", "ev/1", None).await.unwrap();
    let reqs = server.records();
    assert_eq!(reqs[0].method, "DELETE");
    // the `/` inside the event id is percent-encoded by the client
    assert_eq!(reqs[0].path, "/calendar/calendars/primary/events/ev%2F1");
    assert_eq!(reqs[0].header("authorization"), Some("Bearer test-access-token"));
    // B9: no choice passed → the param is absent entirely
    assert_eq!(reqs[0].query_param("sendUpdates"), None);
}

#[tokio::test]
async fn event_delete_sends_send_updates_query_when_chosen() {
    let server = MockServer::start(vec![Reply::empty(204)]).await;
    let client = client_for(&server);
    client
        .event_delete(&tokens(), "primary", "ev-1", Some(SendUpdates::None))
        .await
        .unwrap();
    let reqs = server.records();
    assert_eq!(reqs[0].method, "DELETE");
    assert_eq!(reqs[0].query_param("sendUpdates").as_deref(), Some("none"));
}

#[tokio::test]
async fn event_move_posts_to_move_with_destination_query() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"id":"ev-1","summary":"Moved","start":{"date":"2026-12-15"}}"#,
    )])
    .await;
    let client = client_for(&server);
    let ev = client.event_move(&tokens(), "source", "ev-1", "dest@group").await.unwrap();
    assert_eq!(ev.summary.as_deref(), Some("Moved"));
    let reqs = server.records();
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, "/calendar/calendars/source/events/ev-1/move");
    assert_eq!(reqs[0].query_param("destination").as_deref(), Some("dest@group"));
}

#[tokio::test]
async fn event_move_404_maps_to_api_error() {
    let server = MockServer::start(vec![Reply::json(
        404,
        r#"{"error":{"code":404,"message":"Not Found","errors":[{"reason":"notFound"}]}}"#,
    )])
    .await;
    let client = client_for(&server);
    let err = client.event_move(&tokens(), "source", "missing", "dest").await.unwrap_err();
    assert_eq!(api_status(&err), Some((404, "Not Found")));
}

// ---------- Tasks endpoints ----------

#[tokio::test]
async fn task_lists_lists_items() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"kind":"tasks#taskLists","items":[{"id":"tl1","title":"Work","etag":"e1"},{"id":"tl2","title":"Home"}]}"#,
    )])
    .await;
    let client = client_for(&server);
    let lists = client.task_lists(&tokens()).await.unwrap();
    assert_eq!(lists.len(), 2);
    assert_eq!(lists[0].id, "tl1");
    assert_eq!(lists[0].title.as_deref(), Some("Work"));
    assert_eq!(lists[1].id, "tl2");
    let reqs = server.records();
    assert_eq!(reqs[0].method, "GET");
    assert_eq!(reqs[0].path, "/tasks/users/@me/lists");
    assert_eq!(reqs[0].header("authorization"), Some("Bearer test-access-token"));
}

#[tokio::test]
async fn task_lists_missing_items_empty() {
    let server = MockServer::start(vec![Reply::json(200, r#"{"kind":"tasks#taskLists"}"#)]).await;
    let client = client_for(&server);
    assert!(client.task_lists(&tokens()).await.unwrap().is_empty());
}

#[tokio::test]
async fn tasks_lists_tasks_for_list() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"kind":"tasks#tasks","items":[
            {"id":"t1","title":"Open","status":"needsAction","due":"2026-12-15T00:00:00.000Z"},
            {"id":"t2","title":"Done","status":"completed","parent":"t1"}
        ]}"#,
    )])
    .await;
    let client = client_for(&server);
    let tasks = client.tasks(&tokens(), "tl1").await.unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].status.as_deref(), Some("needsAction"));
    assert_eq!(tasks[0].due.as_deref(), Some("2026-12-15T00:00:00.000Z"));
    assert_eq!(tasks[1].status.as_deref(), Some("completed"));
    assert_eq!(tasks[1].parent.as_deref(), Some("t1"));
    assert_eq!(server.records()[0].path, "/tasks/lists/tl1/tasks");
}

#[tokio::test]
async fn task_upsert_create_and_update() {
    let server = MockServer::start(vec![
        Reply::json(200, r#"{"id":"t1","title":"New","status":"needsAction"}"#),
        Reply::json(200, r#"{"id":"t1","title":"Patched","status":"completed"}"#),
    ])
    .await;
    let client = client_for(&server);

    let created = client
        .task_upsert(&tokens(), "tl1", serde_json::json!({"title": "New"}), None)
        .await
        .unwrap();
    assert_eq!(created.id, "t1");

    let updated = client
        .task_upsert(&tokens(), "tl1", serde_json::json!({"status": "completed"}), Some("t1"))
        .await
        .unwrap();
    assert_eq!(updated.status.as_deref(), Some("completed"));

    let reqs = server.records();
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, "/tasks/lists/tl1/tasks");
    assert_eq!(reqs[0].json_body(), serde_json::json!({"title": "New"}));
    assert_eq!(reqs[1].method, "PATCH");
    assert_eq!(reqs[1].path, "/tasks/lists/tl1/tasks/t1");
    assert_eq!(reqs[1].json_body(), serde_json::json!({"status": "completed"}));
}

#[tokio::test]
async fn task_delete_sends_delete_and_accepts_204() {
    let server = MockServer::start(vec![Reply::empty(204)]).await;
    let client = client_for(&server);
    client.task_delete(&tokens(), "tl/1", "t1").await.unwrap();
    let reqs = server.records();
    assert_eq!(reqs[0].method, "DELETE");
    assert_eq!(reqs[0].path, "/tasks/lists/tl%2F1/tasks/t1");
    assert_eq!(reqs[0].header("authorization"), Some("Bearer test-access-token"));
}

#[tokio::test]
async fn tasks_404_maps_to_api_error() {
    let server = MockServer::start(vec![Reply::json(
        404,
        r#"{"error":{"code":404,"message":"Task list not found"}}"#,
    )])
    .await;
    let client = client_for(&server);
    let err = client.tasks(&tokens(), "nope").await.unwrap_err();
    assert_eq!(api_status(&err), Some((404, "Task list not found")));
}

// ---------- refresh / invalid_grant ----------

#[tokio::test]
async fn refresh_success_posts_form_and_returns_tokens() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"access_token":"fresh-access","expires_in":3600,"refresh_token":"rotated-refresh","token_type":"Bearer"}"#,
    )])
    .await;
    let client = client_for(&server);
    let before = chrono::Utc::now().timestamp();
    let toks = client.refresh("cid", "secret", "old-refresh").await.unwrap();
    let after = chrono::Utc::now().timestamp();

    assert_eq!(toks.access_token, "fresh-access");
    assert_eq!(toks.refresh_token.as_deref(), Some("rotated-refresh"));
    assert!(toks.expires_at >= before + 3600 && toks.expires_at <= after + 3600);

    let reqs = server.records();
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, "/token");
    let params = query_params(&reqs[0].body);
    let get = |k: &str| params.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    assert_eq!(get("grant_type"), Some("refresh_token"));
    assert_eq!(get("client_id"), Some("cid"));
    assert_eq!(get("client_secret"), Some("secret"));
    assert_eq!(get("refresh_token"), Some("old-refresh"));
    assert!(reqs[0].header("content-type").unwrap().starts_with("application/x-www-form-urlencoded"));
}

#[tokio::test]
async fn refresh_without_new_refresh_token_preserves_none() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"access_token":"fresh","expires_in":120}"#,
    )])
    .await;
    let client = client_for(&server);
    let toks = client.refresh("cid", "secret", "r").await.unwrap();
    assert!(toks.refresh_token.is_none());
    assert_eq!(toks.access_token, "fresh");
}

#[tokio::test]
async fn refresh_invalid_grant_maps_to_reauth() {
    let server = MockServer::start(vec![Reply::json(
        400,
        r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#,
    )])
    .await;
    let client = client_for(&server);
    let err = client.refresh("cid", "secret", "dead-refresh").await.unwrap_err();
    match &err {
        GoogleError::Reauth(code) => assert_eq!(code, "invalid_grant"),
        other => panic!("expected Reauth(invalid_grant), got {other:?}"),
    }
    assert_eq!(err.retry_in(), None);
    assert!(err.to_string().starts_with("reauth: "));
}

#[tokio::test]
async fn refresh_other_error_maps_to_api_with_status_and_retry_after() {
    let server = MockServer::start(vec![
        Reply::json(
            401,
            r#"{"error":"invalid_client","error_description":"Unauthorized"}"#,
        )
        .header("Retry-After", "9"),
        Reply::json(429, r#"{"error":"rate_limit_exceeded"}"#).header("Retry-After", "12"),
    ])
    .await;
    let client = client_for(&server);

    let err = client.refresh("cid", "secret", "r").await.unwrap_err();
    assert_eq!(api_status(&err), Some((401, "invalid_client")));
    assert_eq!(err.retry_in(), Some(9));

    let err = client.refresh("cid", "secret", "r").await.unwrap_err();
    assert_eq!(api_status(&err), Some((429, "rate_limit_exceeded")));
    assert_eq!(err.retry_in(), Some(12));
}

#[tokio::test]
async fn refresh_error_without_error_field_maps_to_unparseable_snippet() {
    let server = MockServer::start(vec![Reply::json(500, r#"{}"#)]).await;
    let client = client_for(&server);
    let err = client.refresh("cid", "secret", "r").await.unwrap_err();
    // JSON without an `error` field → the same bounded snippet as `check()`
    assert_eq!(
        api_status(&err),
        Some((500, "unparseable response (2 bytes): {}"))
    );
}

#[tokio::test]
async fn refresh_success_with_missing_access_token_is_auth_error() {
    let server = MockServer::start(vec![Reply::json(200, r#"{"expires_in":3600}"#)]).await;
    let client = client_for(&server);
    let err = client.refresh("cid", "secret", "r").await.unwrap_err();
    assert!(matches!(err, GoogleError::Auth(_)), "expected Auth(_), got {err:?}");
    assert_eq!(err.retry_in(), None);
}

// ---------- revoke ----------

#[tokio::test]
async fn revoke_posts_token_query_and_accepts_200() {
    let server = MockServer::start(vec![Reply::empty(200)]).await;
    let client = client_for(&server);
    client.revoke("refresh-tok").await.unwrap();
    let reqs = server.records();
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, "/revoke");
    assert_eq!(reqs[0].query_param("token").as_deref(), Some("refresh-tok"));
}

#[tokio::test]
async fn revoke_error_maps_to_api_error() {
    let server = MockServer::start(vec![Reply::json(
        400,
        r#"{"error":"invalid_token","error_description":"Token expired or revoked"}"#,
    )])
    .await;
    let client = client_for(&server);
    let err = client.revoke("tok").await.unwrap_err();
    assert_eq!(api_status(&err), Some((400, "invalid_token")));
}

// ---------- freeBusy (0.35.0 P35) ----------

#[tokio::test]
async fn free_busy_parses_busy_ranges_and_sends_the_body() {
    let server = MockServer::start(vec![Reply::json(
        200,
        r#"{"kind":"calendar#freeBusy",
            "calendars":{"work@group":{"busy":[
              {"start":"2026-12-16T07:30:00Z","end":"2026-12-16T09:00:00Z"},
              {"start":"2026-12-17T10:00:00+02:00","end":"2026-12-17T11:00:00+02:00"}]}}}"#,
    )])
    .await;
    let client = client_for(&server);
    let min = chrono::DateTime::parse_from_rfc3339("2026-12-16T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let max = chrono::DateTime::parse_from_rfc3339("2026-12-23T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let busy = client.free_busy(&tokens(), "work@group", min, max).await.unwrap();
    assert_eq!(busy.len(), 2);
    assert_eq!(
        busy[0].0,
        chrono::DateTime::parse_from_rfc3339("2026-12-16T07:30:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc)
    );
    assert_eq!(
        busy[0].1,
        chrono::DateTime::parse_from_rfc3339("2026-12-16T09:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc)
    );
    // +02:00 offset normalised to UTC
    assert_eq!(
        busy[1].0,
        chrono::DateTime::parse_from_rfc3339("2026-12-17T08:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc)
    );
    assert_eq!(
        busy[1].1,
        chrono::DateTime::parse_from_rfc3339("2026-12-17T09:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc)
    );
    let reqs = server.records();
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, "/calendar/freeBusy");
    let body = reqs[0].json_body();
    assert_eq!(body["items"][0]["id"], "work@group");
    assert_eq!(body["timeMin"], "2026-12-16T00:00:00+00:00");
    assert_eq!(body["timeMax"], "2026-12-23T00:00:00+00:00");
}

#[tokio::test]
async fn free_busy_missing_calendar_or_busy_yields_empty() {
    let server = MockServer::start(vec![Reply::json(200, r#"{"calendars":{"other":{}}}"#)]).await;
    let client = client_for(&server);
    let min = chrono::DateTime::parse_from_rfc3339("2026-12-16T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let busy = client.free_busy(&tokens(), "work@group", min, min).await.unwrap();
    assert!(busy.is_empty());
}

#[tokio::test]
async fn free_busy_error_maps_to_api_error() {
    let server = MockServer::start(vec![Reply::json(
        403,
        r#"{"error":{"code":403,"message":"Forbidden","errors":[{"reason":"forbidden"}]}}"#,
    )])
    .await;
    let client = client_for(&server);
    let min = chrono::DateTime::parse_from_rfc3339("2026-12-16T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let err = client.free_busy(&tokens(), "work@group", min, min).await.unwrap_err();
    assert_eq!(api_status(&err), Some((403, "Forbidden")));
}
