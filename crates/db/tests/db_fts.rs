//! Full-text search tests for `Db::search_all` (the search box path): FTS5
//! relevance ranking, insert/update/delete consistency through the
//! external-content triggers, the LIKE fallback for invalid FTS5 syntax,
//! unicode queries, and event + task + calendar coverage.

use chrono::TimeZone;
use gcalendar_core::models::{
    Account, AccountStatus, Calendar, Event, EventStatus, Provenance, Task, TaskList, TaskStatus,
    Visibility,
};
use gcalendar_db::{Db, SearchHit};

fn day(h: u32, mi: u32) -> chrono::DateTime<chrono::Utc> {
    chrono::Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
}

fn account(id: &str) -> Account {
    Account {
        id: id.into(),
        provider: "google".into(),
        account_email: format!("{id}@example.com"),
        display_name: None,
        is_primary: id == "a1",
        status: AccountStatus::Connected,
        created_at: day(8, 0),
        updated_at: day(8, 0),
        revoked_at: None,
    }
}

fn calendar(id: &str, acc: &str, summary: &str) -> Calendar {
    Calendar {
        id: id.into(),
        account_id: acc.into(),
        external_id: Some(format!("ext-{id}")),
        summary: summary.into(),
        description: None,
        time_zone: None,
        color_id: None,
        is_primary: false,
        is_selected: true,
        provenance: Provenance::Google,
        sync_token: None,
        etag: None,
        deleted_at: None,
    }
}

fn event(id: &str, acc: &str, cal: &str, summary: &str, description: Option<&str>, location: Option<&str>) -> Event {
    Event {
        id: id.into(),
        account_id: acc.into(),
        calendar_id: cal.into(),
        external_id: Some(format!("g-{id}")),
        source_key: None,
        summary: summary.into(),
        description: description.map(str::to_string),
        location: location.map(str::to_string),
        start: day(9, 0),
        end: day(10, 0),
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
    }
}

fn task_list(id: &str, acc: &str, title: &str) -> TaskList {
    TaskList {
        id: id.into(),
        account_id: acc.into(),
        external_id: Some(format!("ext-{id}")),
        title: title.into(),
        etag: None,
        deleted_at: None,
    }
}

fn task(id: &str, acc: &str, list: &str, title: &str, notes: Option<&str>) -> Task {
    Task {
        id: id.into(),
        account_id: acc.into(),
        task_list_id: list.into(),
        external_id: Some(format!("ext-{id}")),
        title: title.into(),
        notes: notes.map(str::to_string),
        status: TaskStatus::NeedsAction,
        due: None,
        parent_task_id: None,
        position: None,
        etag: None,
        deleted_at: None,
    }
}

fn seeded() -> Db {
    let db = Db::open_in_memory().unwrap();
    db.upsert_account(&account("a1")).unwrap();
    db.upsert_calendar(&calendar("c1", "a1", "Primary")).unwrap();
    db.upsert_task_list(&task_list("tl1", "a1", "Work")).unwrap();
    db
}

fn event_ids(hits: &[SearchHit]) -> Vec<String> {
    hits.iter().filter_map(|h| h.as_event().map(|e| e.id.clone())).collect()
}
fn task_ids(hits: &[SearchHit]) -> Vec<String> {
    hits.iter().filter_map(|h| h.as_task().map(|t| t.id.clone())).collect()
}
fn calendar_ids(hits: &[SearchHit]) -> Vec<String> {
    hits.iter().filter_map(|h| h.as_calendar().map(|c| c.id.clone())).collect()
}

// ---------- relevance: FTS matches beyond the title, rank-ordered ----------

/// A term only present in `description` matches; for a multi-token query a row
/// containing the term 3× outranks a row containing it once (BM25 via
/// `ORDER BY rank`).
#[test]
fn fts_returns_relevant_rows() {
    let db = seeded();
    // The search term appears in `description` only (not the summary).
    db.upsert_event(&event("e-desc", "a1", "c1", "Plain summary", Some("deep planning memo"), None)).unwrap();

    // Two rows for the rank assertion. Same length, same secondary term
    // ("meeting"); only the count of the primary term differs (1× vs 3×), so
    // BM25's term-frequency advantage (not document length) decides the order.
    db.upsert_event(&event("e-once", "a1", "c1", "planning meeting unrelated", None, None)).unwrap();
    db.upsert_event(&event("e-thrice", "a1", "c1", "planning planning planning meeting", None, None)).unwrap();

    // description-only term is found through FTS
    let hits = db.search_all("deep", None, 50).unwrap();
    assert_eq!(event_ids(&hits), vec!["e-desc".to_string()], "a term only in description must match");

    // multi-token query is rank-ordered: 3×-term row before the 1×-term row
    let hits = db.search_all("planning meeting", None, 50).unwrap();
    let ids = event_ids(&hits);
    assert_eq!(ids, vec!["e-thrice".to_string(), "e-once".to_string()],
        "row with term 3× must outrank row with term 1×: {ids:?}");
}

// ---------- consistency: FTS tracks the row lifecycle ----------

/// Update a summary to drop the term → no longer found; delete → gone;
/// re-insert → found again. Pins that the external-content triggers keep
/// `*_fts` in lockstep with the base table on every write path.
#[test]
fn fts_stays_consistent_through_update_and_delete() {
    let db = seeded();
    let mut e = event("e1", "a1", "c1", "Quarterly planning", None, None);
    db.upsert_event(&e).unwrap();

    // insert indexed
    assert_eq!(event_ids(&db.search_all("planning", None, 50).unwrap()), vec!["e1".to_string()]);

    // UPDATE drops the term: the au trigger removes the old tokens
    e.summary = "Retro".into();
    db.upsert_event(&e).unwrap();
    assert!(db.search_all("planning", None, 50).unwrap().is_empty(), "dropped term must not match after update");
    assert_eq!(event_ids(&db.search_all("retro", None, 50).unwrap()), vec!["e1".to_string()]);

    // soft delete hides from search but keeps the row (and the FTS entry)
    e.deleted_at = Some(day(12, 0));
    db.upsert_event(&e).unwrap();
    assert!(db.search_all("retro", None, 50).unwrap().is_empty(), "soft-deleted row must not surface");

    // re-insert (un-delete) brings it back
    e.deleted_at = None;
    e.summary = "Planning session".into();
    db.upsert_event(&e).unwrap();
    assert_eq!(event_ids(&db.search_all("planning", None, 50).unwrap()), vec!["e1".to_string()]);

    // hard DELETE: the ad trigger issues the external-content 'delete' form
    db.conn().execute("DELETE FROM events WHERE id='e1'", []).unwrap();
    assert!(db.search_all("planning", None, 50).unwrap().is_empty(), "hard-deleted row must be gone");
    let n: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM events_fts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0, "external-content FTS index must be empty after the delete");
}

// ---------- fallback for invalid FTS5 syntax ----------

/// `a AND` and a bare `(` are not valid FTS5 expressions. The store must fall
/// back to a `LIKE` substring search instead of erroring.
#[test]
fn fallback_on_fts_syntax_error() {
    let db = seeded();
    db.upsert_event(&event("e1", "a1", "c1", "Budget review", Some("quarterly and annual planning"), None)).unwrap();

    // "a AND" is not valid FTS5 (dangling AND). The LIKE fallback should
    // still return rows containing both words as substrings.
    let hits = db.search_all("a AND", None, 50).unwrap();
    assert!(!hits.is_empty(), "invalid-FTS query 'a AND' must fall back to LIKE and still return rows");
    // The fallback treats the words as substring terms ANDed; 'and' appears in
    // the description, so e1 is a sane hit.
    assert_eq!(event_ids(&hits), vec!["e1".to_string()]);

    // A bare '(' is also invalid FTS5; it must not error.
    let hits = db.search_all("(", None, 50).unwrap();
    // A lone '(' has no words to LIKE on, so an empty result is the sane outcome.
    assert!(hits.is_empty(), "bare '(' must fall back and return nothing, not error");

    // A valid FTS5 query still works after the fallback path is exercised.
    assert_eq!(event_ids(&db.search_all("budget", None, 50).unwrap()), vec!["e1".to_string()]);
}

/// The `LIKE` fallback is ASCII case-insensitive: an uppercase fallback word
/// still matches lowercase stored text (the `lower(column) LIKE ?` pair must
/// lower-case the pattern as well as the column).
#[test]
fn fallback_like_is_case_insensitive() {
    let db = seeded();
    db.upsert_event(&event("e1", "a1", "c1", "Budget review", Some("quarterly and annual planning"), None)).unwrap();

    // "REVIEW AND" is invalid FTS5 (dangling AND) → falls back to LIKE with
    // words ["review", "and"]. Both must match e1 even though the query words
    // are upper-case and the stored text is lower-case.
    let hits = db.search_all("REVIEW AND", None, 50).unwrap();
    assert_eq!(event_ids(&hits), vec!["e1".to_string()],
        "case-insensitive LIKE fallback must match 'REVIEW'/'AND' against stored 'review'/'and'");

    // And the single upper-case word still works through the normal FTS path
    // (FTS5 itself is case-insensitive via unicode61).
    assert_eq!(event_ids(&db.search_all("REVIEW", None, 50).unwrap()), vec!["e1".to_string()]);
}

// ---------- unicode ----------

/// A Cyrillic term in an event `location` is found via FTS5 (unicode61
/// preserves non-ASCII; case is folded).
#[test]
fn fts_matches_cyrillic_location() {
    let db = seeded();
    db.upsert_event(&event("e1", "a1", "c1", "Стандап", None, Some("синхронизация в офисе"))).unwrap();

    let hits = db.search_all("синхронизация", None, 50).unwrap();
    assert_eq!(event_ids(&hits), vec!["e1".to_string()], "Cyrillic location term must match");

    // case-insensitive (unicode61 folds case)
    let hits = db.search_all("СИНХРОНИЗАЦИЯ", None, 50).unwrap();
    assert_eq!(event_ids(&hits), vec!["e1".to_string()], "Cyrillic match must be case-insensitive");
}

// ---------- tasks + calendars coverage ----------

/// A task note match and a calendar summary match both surface through the
/// same `search_all` call.
#[test]
fn search_all_covers_tasks_and_calendars() {
    let db = seeded();
    db.upsert_calendar(&calendar("c-work", "a1", "Marketing weekly")).unwrap();
    db.upsert_task(&task("t1", "a1", "tl1", "Prepare deck", Some("include the marketing budget notes"))).unwrap();

    // task note match
    let hits = db.search_all("marketing", None, 50).unwrap();
    assert_eq!(task_ids(&hits), vec!["t1".to_string()], "task notes must be searchable");
    assert_eq!(calendar_ids(&hits), vec!["c-work".to_string()], "calendar summary must be searchable");

    // calendar-only term
    let hits = db.search_all("weekly", None, 50).unwrap();
    assert_eq!(calendar_ids(&hits), vec!["c-work".to_string()]);
    assert!(task_ids(&hits).is_empty());
}

// ---------- single-token vs multi-token ranking ----------

/// Documents the two ranking modes:
///   * a single-token query is a simple match ordered by insertion (rowid);
///   * a 2+ token query is ordered by `rank` (BM25), best match first.
#[test]
fn single_vs_multi_token_ranking_is_documented() {
    let db = seeded();
    // Insertion order: e-b (1× term) before e-a (3× term). Same length, same
    // secondary term so only the primary term's count differs.
    db.upsert_event(&event("e-b", "a1", "c1", "planning meeting unrelated", None, None)).unwrap();
    db.upsert_event(&event("e-a", "a1", "c1", "planning planning planning meeting", None, None)).unwrap();

    // Single token: simple match, insertion order (e-b first).
    let single = db.search_all("planning", None, 50).unwrap();
    assert_eq!(event_ids(&single), vec!["e-b".to_string(), "e-a".to_string()],
        "single-token = simple match in insertion order");

    // Multi-token: rank-ordered, so the 3×-term row (e-a) comes first.
    let multi = db.search_all("planning meeting", None, 50).unwrap();
    assert_eq!(event_ids(&multi), vec!["e-a".to_string(), "e-b".to_string()],
        "multi-token = BM25 rank order (3× term outranks 1×)");
}

// ---------- account scoping (FR-15) ----------

/// The palette must not leak another account's data: `search_all` with an
/// account filter returns only that account's hits.
#[test]
fn search_all_scopes_to_the_selected_account() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_account(&account("a1")).unwrap();
    db.upsert_account(&account("a2")).unwrap();
    db.upsert_calendar(&calendar("c1", "a1", "Alpha")).unwrap();
    db.upsert_calendar(&calendar("c2", "a2", "Alpha beta")).unwrap();
    db.upsert_event(&event("e1", "a1", "c1", "Gamma meeting", None, None)).unwrap();
    db.upsert_event(&event("e2", "a2", "c2", "Gamma session", None, None)).unwrap();

    // unscoped: both accounts
    let all = db.search_all("alpha", None, 50).unwrap();
    assert_eq!(all.len(), 2);

    // scoped to a1: only a1's calendar
    let scoped = db.search_all("alpha", Some("a1"), 50).unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].account_id(), "a1");

    // scoped to a2: only a2's calendar
    let scoped2 = db.search_all("alpha", Some("a2"), 50).unwrap();
    assert_eq!(scoped2.len(), 1);
    assert_eq!(scoped2[0].account_id(), "a2");

    // event scoping too
    let ev_all = db.search_all("gamma", None, 50).unwrap();
    assert_eq!(ev_all.len(), 2);
    let ev1 = db.search_all("gamma", Some("a1"), 50).unwrap();
    assert_eq!(ev1.len(), 1);
    assert_eq!(ev1[0].account_id(), "a1");
}

// ---------- empty query ----------

/// Empty / whitespace queries match nothing and never surface a raw FTS5
/// syntax error.
#[test]
fn search_all_empty_and_whitespace_queries_return_empty() {
    let db = seeded();
    db.upsert_event(&event("e1", "a1", "c1", "anything", Some("here"), None)).unwrap();
    assert!(db.search_all("", None, 50).unwrap().is_empty());
    assert!(db.search_all("   ", None, 50).unwrap().is_empty());
    assert!(db.search_all("\t\n", None, 50).unwrap().is_empty());
}

// ---------- V2 → V3 migration (existing stores gain calendars_fts) ----------

/// A store that already exists at schema V2 (events_fts / tasks_fts present,
/// no calendars_fts) is migrated to V3 on open: `calendars_fts` is created,
/// triggers installed, indexes rebuilt, and calendar summaries become
/// searchable through `search_all`.
#[test]
fn v2_store_upgrades_to_v3_and_calendars_become_searchable() {
    let dir = std::env::temp_dir().join(format!("gcal-fts-v2to3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.sqlite");
    let path_s = path.to_string_lossy().to_string();

    // 1) Build a store at the current schema and populate it.
    {
        let db = Db::open(&path_s).unwrap();
        db.upsert_account(&account("a1")).unwrap();
        db.upsert_calendar(&calendar("c1", "a1", "Marketing weekly")).unwrap();
        db.upsert_event(&event("e1", "a1", "c1", "Gamma meeting", None, None)).unwrap();
    }
    // 2) Downgrade it to a "legacy V2" shape: drop calendars_fts, version = 2.
    {
        let conn = rusqlite::Connection::open(&path_s).unwrap();
        conn.execute("DROP TABLE IF EXISTS calendars_fts", []).unwrap();
        conn.execute(
            "UPDATE settings SET value='2' WHERE key='_schema_version'",
            [],
        )
        .unwrap();
    }
    // 3) Reopen → migrate() must run the V2→V3 path.
    let db = Db::open(&path_s).unwrap();
    assert_eq!(
        db.setting("_schema_version").unwrap().as_deref(),
        Some("3".to_string().as_str()),
        "a V2 store must migrate to V3 on open"
    );
    // calendars_fts recreated and trigger installed.
    let has_cal_fts: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name='calendars_fts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(has_cal_fts, 1, "calendars_fts must be recreated");
    let has_trigger: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='trigger' AND name='cal_au'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(has_trigger, 1, "calendar update trigger must be reinstalled");
    // Calendar summary is now searchable through the full-text path.
    assert_eq!(calendar_ids(&db.search_all("marketing", None, 50).unwrap()), vec!["c1".to_string()]);
    // Existing event data + FTS survived the migration.
    assert_eq!(event_ids(&db.search_all("gamma", None, 50).unwrap()), vec!["e1".to_string()]);

    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Confirms the bundled SQLite was compiled with FTS5: the external-content
/// virtual tables exist and are queryable. If this fails at test time it means
/// a compile-flag problem and the LIKE path would be the interim.
#[test]
fn fts5_is_available_in_bundled_sqlite() {
    let db = seeded();
    db.upsert_event(&event("e1", "a1", "c1", "probe token", None, None)).unwrap();
    // The three external-content FTS tables must exist.
    let n_fts: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name IN ('events_fts','tasks_fts','calendars_fts')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n_fts, 3, "all three FTS5 virtual tables must exist");
    // A MATCH against each table works (FTS5 compiled in).
    assert_eq!(db.search_all("probe", None, 50).unwrap().len(), 1);
    let n: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM events_fts WHERE events_fts MATCH 'probe'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1, "FTS5 MATCH must be queryable");
}
