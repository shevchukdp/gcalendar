//! Tick-start conflict pruning (spec §5.6 30-day retention), integration level.
//!
//! Why this file (choice documented per the task):
//!
//! `SyncEngine` *owns* the `&Db` handle, so the engine test harness CAN reach
//! the store directly — no need to drop down to `crates/db/tests` for a pure
//! row-count assertion (that lighter check lives in `src/lib.rs` as
//! `prune_expired_conflicts_deletes_only_expired`). What this file adds is the
//! *cycle* framing: it composes the exact order the shells run a sync tick —
//! `prune_expired_conflicts` at the start, then the pull pass — and proves the
//! sweep is part of a real cycle rather than an isolated `Db` call. A pure
//! HTTP mock (as in `http_e2e.rs`) cannot observe the DB, so the body here is a
//! no-op `GoogleApi` fake standing in for the pull.
//!
//! Pinned expectation: `Db::prune_conflicts(now)` deletes rows with
//! `expires_at <= now` (global, not per-account) and returns the row count. The
//! engine's `prune_expired_conflicts` is the production caller of that method.

use chrono::{DateTime, Utc};
use gcalendar_core::models::{Account, AccountStatus};
use gcalendar_db::Db;
use gcalendar_google::auth::OAuthTokens;
use gcalendar_google::client::{GoogleApi, GoogleError, PullOutcome};
use gcalendar_google::dto::{GCalendarItem, GEvent, GTask, GTaskList};
use gcalendar_sync::SyncEngine;

// ---------- fixtures ----------

fn seed_db() -> Db {
    let db = Db::open_in_memory().unwrap();
    db.upsert_account(&Account {
        id: "a1".into(),
        provider: "google".into(),
        account_email: "u@e.c".into(),
        display_name: None,
        is_primary: true,
        status: AccountStatus::Connected,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        revoked_at: None,
    })
    .unwrap();
    db
}

fn conflict(id: &str, entity: &str, expires_at: DateTime<Utc>) -> gcalendar_core::policy::ConflictRecord {
    let created_at = expires_at - chrono::Duration::days(30);
    gcalendar_core::policy::ConflictRecord {
        id: id.into(),
        account_id: "a1".into(),
        entity: entity.into(),
        reason: "both changed since last sync".into(),
        local_json: r#"{"summary":"local"}"#.into(),
        remote_json: r#"{"summary":"remote"}"#.into(),
        created_at,
        expires_at,
    }
}

fn ids(db: &Db) -> Vec<String> {
    db.list_conflicts(Some("a1"))
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect()
}

// ---------- a no-op Google: the pull runs but changes nothing ----------

struct Noop;

impl GoogleApi for Noop {
    async fn calendar_list(&self, _: &OAuthTokens, _: Option<&str>) -> Result<(Vec<GCalendarItem>, Option<String>), GoogleError> {
        Ok((vec![], None))
    }
    async fn events_list(&self, _: &OAuthTokens, _: &str, _: Option<&str>) -> Result<PullOutcome, GoogleError> {
        Ok(PullOutcome::Full { items: vec![], next_sync_token: None })
    }
    async fn event_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>, _: Option<gcalendar_google::dto::SendUpdates>) -> Result<GEvent, GoogleError> {
        Ok(GEvent::default())
    }
    async fn event_delete(&self, _: &OAuthTokens, _: &str, _: &str, _: Option<gcalendar_google::dto::SendUpdates>) -> Result<(), GoogleError> {
        Ok(())
    }
    async fn event_move(&self, _: &OAuthTokens, _: &str, _: &str, _: &str) -> Result<GEvent, GoogleError> {
        Ok(GEvent::default())
    }
    async fn calendar_patch(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<(), GoogleError> {
        Ok(())
    }
    async fn task_lists(&self, _: &OAuthTokens) -> Result<Vec<GTaskList>, GoogleError> {
        Ok(vec![])
    }
    async fn tasks(&self, _: &OAuthTokens, _: &str) -> Result<Vec<GTask>, GoogleError> {
        Ok(vec![])
    }
    async fn task_upsert(&self, _: &OAuthTokens, _: &str, _: serde_json::Value, _: Option<&str>) -> Result<GTask, GoogleError> {
        Ok(GTask::default())
    }
    async fn refresh(&self, _: &str, _: &str, _: &str) -> Result<OAuthTokens, GoogleError> {
        Err(GoogleError::Auth("no refresh in prune test".into()))
    }
    async fn revoke(&self, _: &str) -> Result<(), GoogleError> {
        Ok(())
    }
}

// ---------- tests ----------

/// The task's acceptance scenario, framed as a real cycle: two conflict rows
/// (one past its `expires_at`, one still live). After a tick-start sweep plus
/// the pull pass, exactly the expired one is gone; the live one survives.
#[tokio::test]
async fn tick_start_prunes_only_the_expired_conflict() {
    let db = seed_db();
    let engine = SyncEngine::new(&db, &Noop);
    let mut t = OAuthTokens { access_token: "a1".into(), refresh_token: Some("r1".into()), expires_at: 0 };

    let now = Utc::now();
    db.put_conflict(&conflict("cf-expired", "event:g0", now - chrono::Duration::hours(2)))
        .unwrap();
    db.put_conflict(&conflict("cf-live", "event:g1", now + chrono::Duration::days(15)))
        .unwrap();
    assert_eq!(ids(&db).len(), 2, "both seeded");

    // the shell's tick order: prune at the start, then flush + pull
    let pruned = engine.prune_expired_conflicts(now).unwrap();
    assert_eq!(pruned, 1, "the sweep reports exactly the expired row");
    engine.pull_account("a1", &mut t, "cid", "sec").await.unwrap();

    let rest = ids(&db);
    assert_eq!(rest, vec!["cf-live".to_string()], "only the live conflict remains: {rest:?}");

    // the sweep is idempotent across cycles: a second tick removes nothing
    assert_eq!(engine.prune_expired_conflicts(Utc::now()).unwrap(), 0);
    assert_eq!(ids(&db), vec!["cf-live".to_string()]);
}

/// Boundary pinned to `prune_conflicts`' `expires_at <= now` semantics: a row
/// whose expiry equals `now` is treated as expired (inclusive boundary), so a
/// "just lapsed" conflict is swept on the very next tick.
#[tokio::test]
async fn boundary_expiry_equal_to_now_is_pruned() {
    let db = seed_db();
    let engine = SyncEngine::new(&db, &Noop);
    let now = Utc::now();
    db.put_conflict(&conflict("cf-edge", "event:g2", now)).unwrap();
    db.put_conflict(&conflict("cf-fresh", "event:g3", now + chrono::Duration::seconds(1)))
        .unwrap();

    assert_eq!(engine.prune_expired_conflicts(now).unwrap(), 1);
    assert_eq!(ids(&db), vec!["cf-fresh".to_string()]);
}
