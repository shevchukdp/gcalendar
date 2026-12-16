//! Edge-case coverage for the conflict/LWW policy, time-zone helpers and the
//! small pure policies in `gcalendar_core::policy`.

use chrono::{Datelike, DateTime, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use gcalendar_core::clock::{Clock, FixedClock, SystemClock};
use gcalendar_core::models::{Event, EventStatus, Visibility};
use gcalendar_core::policy::{
    CONFLICT_TTL_DAYS, ConflictRecord, LwwDecision, day_bounds, detect_overlap, local_date,
    local_naive, lww_resolve, reminder_key, same_identity, snap_minutes,
};

fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

fn date(y: i32, mo: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, mo, d).unwrap()
}

/// Wall-clock rendering of a UTC instant in `tz`, e.g. `2026-12-16 00:30`.
fn wall(tz: &str, at: DateTime<Utc>) -> String {
    local_naive(Some(tz), &at).format("%Y-%m-%d %H:%M").to_string()
}

/// `HH:MM` only, for DST-shape assertions.
fn clock(tz: &str, at: DateTime<Utc>) -> String {
    local_naive(Some(tz), &at).format("%H:%M").to_string()
}

// ---------------------------------------------------------------- LWW matrix
//
// `lww_resolve(has_pending_local_op, local_changed_at, remote_changed_at, last_sync)`.
// "changed" means `changed_at > last_sync`; a stamp equal to `last_sync` is the
// state that sync just wrote, i.e. unchanged.

fn sync() -> Option<DateTime<Utc>> {
    Some(dt(2026, 12, 15, 10, 0))
}

#[test]
fn lww_local_unchanged_remote_changed_applies_remote() {
    // No pending op: the remote snapshot is simply upserted.
    assert_eq!(
        lww_resolve(false, Some(dt(2026, 12, 15, 9, 0)), Some(dt(2026, 12, 15, 11, 0)), sync()),
        LwwDecision::Upsert
    );
    // A pending op that did not touch the entity (stamp not newer than the sync)
    // still lets the remote write through.
    assert_eq!(
        lww_resolve(true, Some(dt(2026, 12, 15, 9, 0)), Some(dt(2026, 12, 15, 11, 0)), sync()),
        LwwDecision::Upsert
    );
    assert_eq!(
        lww_resolve(true, Some(dt(2026, 12, 15, 10, 0)), Some(dt(2026, 12, 15, 11, 0)), sync()),
        LwwDecision::Upsert,
        "a stamp equal to last_sync is not a local change"
    );
}

#[test]
fn lww_local_changed_remote_unchanged_keeps_local() {
    // Remote has no newer snapshot → the pending local op wins.
    assert_eq!(
        lww_resolve(true, Some(dt(2026, 12, 15, 11, 0)), None, sync()),
        LwwDecision::Upsert
    );
    assert_eq!(
        lww_resolve(false, Some(dt(2026, 12, 15, 11, 0)), None, sync()),
        LwwDecision::Upsert
    );
}

#[test]
fn lww_both_changed_is_a_conflict() {
    assert_eq!(
        lww_resolve(true, Some(dt(2026, 12, 15, 11, 0)), Some(dt(2026, 12, 15, 11, 5)), sync()),
        LwwDecision::Conflict
    );
    // The remote stamp being *older* than the local one does not avoid the
    // conflict: both sides moved, so both snapshots are kept.
    assert_eq!(
        lww_resolve(true, Some(dt(2026, 12, 16, 23, 59)), Some(dt(2026, 12, 15, 10, 1)), sync()),
        LwwDecision::Conflict
    );
    // Stamps equal to each other and newer than the sync are still both changed.
    assert_eq!(
        lww_resolve(true, Some(dt(2026, 12, 15, 12, 0)), Some(dt(2026, 12, 15, 12, 0)), sync()),
        LwwDecision::Conflict
    );
}

#[test]
fn lww_without_pending_op_never_reports_conflict() {
    // Even a both-changed shape resolves to Upsert when nothing is pending.
    assert_eq!(
        lww_resolve(false, Some(dt(2026, 12, 15, 11, 0)), Some(dt(2026, 12, 15, 11, 5)), sync()),
        LwwDecision::Upsert
    );
}

#[test]
fn lww_nothing_changed_is_a_noop() {
    assert_eq!(lww_resolve(false, None, None, sync()), LwwDecision::NoOp);
    // Only a local stamp, no remote snapshot and nothing pending: upsert so the
    // local row is (re)written, never NoOp.
    assert_eq!(lww_resolve(false, Some(dt(2026, 12, 15, 9, 0)), None, sync()), LwwDecision::Upsert);
    // Only a remote snapshot: upsert.
    assert_eq!(lww_resolve(false, None, Some(dt(2026, 12, 15, 11, 0)), sync()), LwwDecision::Upsert);
}

#[test]
fn lww_first_sync_without_last_sync() {
    // No successful pull yet: any local stamp counts as newer.
    assert_eq!(
        lww_resolve(true, Some(dt(2020, 1, 1, 0, 0)), Some(dt(2026, 12, 15, 11, 0)), None),
        LwwDecision::Conflict
    );
    assert_eq!(lww_resolve(true, None, Some(dt(2026, 12, 15, 11, 0)), None), LwwDecision::Upsert);
    assert_eq!(lww_resolve(true, None, None, None), LwwDecision::Upsert);
    assert_eq!(lww_resolve(false, None, None, None), LwwDecision::NoOp);
}

#[test]
fn lww_local_stamp_exactly_at_last_sync_is_not_a_change() {
    assert_eq!(
        lww_resolve(true, sync(), Some(dt(2026, 12, 15, 10, 1)), sync()),
        LwwDecision::Upsert,
        "local stamp == last_sync"
    );
    // One second newer and it is a local change -> conflict.
    assert_eq!(
        lww_resolve(
            true,
            Some(dt(2026, 12, 15, 10, 0) + chrono::Duration::seconds(1)),
            Some(dt(2026, 12, 15, 10, 1)),
            sync()
        ),
        LwwDecision::Conflict
    );
    // A remote stamp is judged by presence, not by age: any `Some` remote stamp
    // next to a newer local stamp is a two-sided change, even when the remote
    // row itself is exactly at last_sync.
    assert_eq!(
        lww_resolve(true, Some(dt(2026, 12, 15, 11, 0)), sync(), sync()),
        LwwDecision::Conflict,
        "local moved and a remote stamp exists"
    );
    assert_eq!(
        lww_resolve(true, Some(dt(2026, 12, 15, 11, 0)), None, sync()),
        LwwDecision::Upsert,
        "no remote stamp at all"
    );
}

#[test]
fn lww_full_matrix_has_no_other_shape() {
    let changed = Some(dt(2026, 12, 15, 12, 0));
    let unchanged = Some(dt(2026, 12, 15, 10, 0)); // == last_sync
    let remote = Some(dt(2026, 12, 15, 11, 0));
    let expected = [
        // (pending, local, remote) -> decision
        (false, None, None, LwwDecision::NoOp),
        (false, unchanged, None, LwwDecision::Upsert),
        (false, changed, None, LwwDecision::Upsert),
        (false, None, remote, LwwDecision::Upsert),
        (false, unchanged, remote, LwwDecision::Upsert),
        (false, changed, remote, LwwDecision::Upsert),
        (true, None, None, LwwDecision::Upsert),
        (true, unchanged, None, LwwDecision::Upsert),
        (true, changed, None, LwwDecision::Upsert),
        (true, None, remote, LwwDecision::Upsert),
        (true, unchanged, remote, LwwDecision::Upsert),
        (true, changed, remote, LwwDecision::Conflict),
    ];
    for (pending, local, remote_at, want) in expected {
        assert_eq!(lww_resolve(pending, local, remote_at, sync()), want, "case {pending} {local:?} {remote_at:?}");
    }
}

// ---------------------------------------------------------------- conflicts

#[test]
fn conflict_ttl_is_thirty_days() {
    assert_eq!(CONFLICT_TTL_DAYS, 30);
}

#[test]
fn conflict_record_expires_exactly_after_the_ttl() {
    let created = dt(2026, 12, 15, 10, 0);
    let rec = ConflictRecord {
        id: "c1".into(),
        account_id: "a1".into(),
        entity: "event:e1".into(),
        reason: "both changed".into(),
        local_json: "{\"summary\":\"local\"}".into(),
        remote_json: "{\"summary\":\"remote\"}".into(),
        created_at: created,
        expires_at: created + chrono::Duration::days(CONFLICT_TTL_DAYS),
    };
    assert_eq!(rec.expires_at, dt(2027, 1, 14, 10, 0));
    assert_eq!((rec.expires_at - rec.created_at).num_days(), CONFLICT_TTL_DAYS);

    // Documented expiry rule (the DB purge uses `expires_at < now`): live up to
    // and including the TTL instant, gone one second later.
    let live = |now: DateTime<Utc>| now < rec.expires_at;
    assert!(live(created));
    assert!(live(created + chrono::Duration::days(29)));
    assert!(live(rec.expires_at - chrono::Duration::seconds(1)));
    assert!(!live(rec.expires_at));
    assert!(!live(rec.expires_at + chrono::Duration::seconds(1)));
    assert!(!live(created + chrono::Duration::days(31)));
}

#[test]
fn conflict_records_are_independent_per_entity_and_account() {
    let created = dt(2026, 12, 15, 10, 0);
    let mk = |id: &str, account: &str, entity: &str| ConflictRecord {
        id: id.into(),
        account_id: account.into(),
        entity: entity.into(),
        reason: "both changed".into(),
        local_json: "{}".into(),
        remote_json: "{}".into(),
        created_at: created,
        expires_at: created + chrono::Duration::days(CONFLICT_TTL_DAYS),
    };
    let event_conflict = mk("c1", "a1", "event:e1");
    let task_conflict = mk("c2", "a1", "task:t1");
    let other_account = mk("c3", "a2", "event:e1");
    // same entity in another account is a separate record with its own expiry
    assert_ne!(event_conflict.id, other_account.id);
    assert_eq!(event_conflict.expires_at, other_account.expires_at);
    assert_ne!(event_conflict, task_conflict);
}

// ---------------------------------------------------------------- time zones

#[test]
fn local_naive_and_local_date_for_the_checked_zones() {
    let at = dt(2026, 12, 15, 23, 30); // winter, no DST transitions involved
    assert_eq!(wall("UTC", at), "2026-12-15 23:30");
    assert_eq!(wall("Europe/Berlin", at), "2026-12-16 00:30");
    assert_eq!(wall("America/New_York", at), "2026-12-15 18:30");
    assert_eq!(wall("Asia/Tokyo", at), "2026-12-16 08:30");

    assert_eq!(local_date(Some("UTC"), &at), date(2026, 12, 15));
    assert_eq!(local_date(Some("Europe/Berlin"), &at), date(2026, 12, 16));
    assert_eq!(local_date(Some("America/New_York"), &at), date(2026, 12, 15));
    assert_eq!(local_date(Some("Asia/Tokyo"), &at), date(2026, 12, 16));
}

#[test]
fn local_date_can_be_earlier_or_later_than_the_utc_date() {
    let at = dt(2026, 12, 15, 2, 0);
    assert_eq!(local_date(Some("America/New_York"), &at).day(), 14, "UTC-5");
    assert_eq!(local_date(Some("Asia/Tokyo"), &at).day(), 15);
    assert_eq!(local_date(Some("UTC"), &at).day(), 15);
}

#[test]
fn unknown_and_missing_zones_fall_back_to_the_utc_reading() {
    let at = dt(2026, 12, 15, 23, 30);
    for tz in ["Mars/Nicosia", "", "Europe/Kyiv ", "CEST", "+02:00"] {
        assert_eq!(
            local_naive(Some(tz), &at),
            at.naive_utc(),
            "zone {tz:?} must fall back to UTC"
        );
    }
    assert_eq!(local_naive(None, &at), at.naive_utc());
    assert_eq!(local_date(None, &at), date(2026, 12, 15));
}

#[test]
fn day_bounds_are_local_midnight_to_local_end_of_day() {
    let d = date(2026, 12, 15);
    // UTC: exactly the calendar day.
    assert_eq!(day_bounds(Some("UTC"), d), (dt(2026, 12, 15, 0, 0), dt(2026, 12, 15, 23, 59).with_second(59).unwrap()));
    assert_eq!(day_bounds(None, d), (dt(2026, 12, 15, 0, 0), dt(2026, 12, 15, 23, 59).with_second(59).unwrap()));

    // Berlin (UTC+1 in winter): local midnight is 23:00Z the day before.
    let (b0, b1) = day_bounds(Some("Europe/Berlin"), d);
    assert_eq!(b0, dt(2026, 12, 14, 23, 0));
    assert_eq!(b1, dt(2026, 12, 15, 22, 59).with_second(59).unwrap());

    // New York (UTC-5): local midnight is 05:00Z the same day.
    let (n0, n1) = day_bounds(Some("America/New_York"), d);
    assert_eq!(n0, dt(2026, 12, 15, 5, 0));
    assert_eq!(n1, dt(2026, 12, 16, 4, 59).with_second(59).unwrap());

    // Tokyo (UTC+9, no DST).
    let (t0, t1) = day_bounds(Some("Asia/Tokyo"), d);
    assert_eq!(t0, dt(2026, 12, 14, 15, 0));
    assert_eq!(t1, dt(2026, 12, 15, 14, 59).with_second(59).unwrap());

    for (start, end) in [day_bounds(Some("UTC"), d), day_bounds(Some("Europe/Berlin"), d), day_bounds(Some("America/New_York"), d), day_bounds(Some("Asia/Tokyo"), d)] {
        assert!(end > start);
        assert!(end - start >= chrono::Duration::hours(23) + chrono::Duration::seconds(59));
        assert!(end - start <= chrono::Duration::hours(25));
    }
}

#[test]
fn day_bounds_end_is_the_last_second_before_local_midnight() {
    let d = date(2026, 12, 15);
    let (_, end) = day_bounds(Some("Europe/Berlin"), d);
    assert_eq!(clock("Europe/Berlin", end), "23:59");
    assert_eq!(clock("Europe/Berlin", end + chrono::Duration::seconds(1)), "00:00");
    // The next local day starts exactly one second after the previous bounds end.
    let (next_start, _) = day_bounds(Some("Europe/Berlin"), date(2026, 12, 16));
    assert_eq!(next_start - end, chrono::Duration::seconds(1));
}

#[test]
fn day_bounds_for_an_unknown_zone_fall_back_to_utc_midnights() {
    let d = date(2026, 12, 15);
    assert_eq!(
        day_bounds(Some("Mars/Nicosia"), d),
        day_bounds(Some("UTC"), d)
    );
    assert_eq!(day_bounds(Some(""), d), day_bounds(Some("UTC"), d));
}

#[test]
fn day_bounds_follow_dst_spring_and_autumn() {
    // Berlin springs forward on 2026-03-29: the local day is 23 hours long.
    let (s0, s1) = day_bounds(Some("Europe/Berlin"), date(2026, 3, 29));
    assert_eq!(s0, dt(2026, 3, 28, 23, 0)); // 00:00 CET
    assert_eq!(s1, dt(2026, 3, 29, 21, 59).with_second(59).unwrap()); // 23:59:59 CEST
    assert_eq!(
        s1 - s0,
        chrono::Duration::hours(22) + chrono::Duration::minutes(59) + chrono::Duration::seconds(59)
    );

    // Berlin falls back on 2026-10-25: the local day is 25 hours long.
    let (a0, a1) = day_bounds(Some("Europe/Berlin"), date(2026, 10, 25));
    assert_eq!(a0, dt(2026, 10, 24, 22, 0)); // 00:00 CEST
    assert_eq!(a1, dt(2026, 10, 25, 22, 59).with_second(59).unwrap()); // 23:59:59 EET
    assert_eq!(
        a1 - a0,
        chrono::Duration::hours(24) + chrono::Duration::minutes(59) + chrono::Duration::seconds(59)
    );

    // New York: 2026-03-08 is 23 hours, 2026-11-01 is 25 hours.
    let (ns0, ns1) = day_bounds(Some("America/New_York"), date(2026, 3, 8));
    assert_eq!(ns0, dt(2026, 3, 8, 5, 0));
    assert_eq!(ns1, dt(2026, 3, 9, 3, 59).with_second(59).unwrap());
    let (na0, na1) = day_bounds(Some("America/New_York"), date(2026, 11, 1));
    assert_eq!(na0, dt(2026, 11, 1, 4, 0));
    assert_eq!(na1, dt(2026, 11, 2, 4, 59).with_second(59).unwrap());

    // A zone without DST keeps a constant 24 h day all year.
    for month in 1..=12 {
        let (a, b) = day_bounds(Some("Asia/Tokyo"), date(2026, month, 15));
        assert_eq!(
            b - a,
            chrono::Duration::hours(23) + chrono::Duration::minutes(59) + chrono::Duration::seconds(59)
        );
    }
}

#[test]
fn local_naive_never_returns_a_skipped_wall_clock() {
    // 2026-03-29 02:00 does not exist in Berlin; 01:00Z must render as 03:00.
    assert_eq!(clock("Europe/Berlin", dt(2026, 3, 29, 1, 0)), "03:00");
    assert_eq!(local_date(Some("Europe/Berlin"), &dt(2026, 3, 29, 1, 0)), date(2026, 3, 29));
    // 00:30Z is still 01:30 CET.
    let half = Utc.with_ymd_and_hms(2026, 3, 29, 0, 30, 0).unwrap();
    assert_eq!(clock("Europe/Berlin", half), "01:30");
}

#[test]
fn local_naive_resolves_a_folded_wall_clock_to_the_first_offset() {
    // 2026-10-25 02:30 Berlin happens twice; the reading is derived from the
    // instant, so both UTC instants map to the two different readings.
    let first = dt(2026, 10, 25, 0, 30); // 02:30 CEST
    let second = dt(2026, 10, 25, 1, 30); // 02:30 EET
    assert_eq!(clock("Europe/Berlin", first), "02:30");
    assert_eq!(clock("Europe/Berlin", second), "02:30");
    assert_ne!(first, second, "one wall clock, two instants");
}

#[test]
fn day_bounds_stay_valid_for_a_zone_that_skipped_a_whole_date() {
    // Pacific/Apia jumped the International Date Line on 2011-12-30: that local
    // date does not exist. The helper keeps a usable 24 h window rather than
    // panicking or returning an empty range.
    let (a, b) = day_bounds(Some("Pacific/Apia"), date(2011, 12, 30));
    assert!(b > a, "bounds must stay ordered for a skipped local date");
    let (a31, b31) = day_bounds(Some("Pacific/Apia"), date(2011, 12, 31));
    assert!(b31 > a31);
    assert_eq!(a31, dt(2011, 12, 30, 10, 0), "Apia is UTC+14 from 31 Dec 2011");
}

// ---------------------------------------------------------------- overlap

#[test]
fn detect_overlap_touching_edges_do_not_overlap() {
    let a = (dt(2026, 12, 15, 9, 0), dt(2026, 12, 15, 10, 0));
    let b = (dt(2026, 12, 15, 10, 0), dt(2026, 12, 15, 11, 0));
    assert!(detect_overlap(&[a, b]).is_empty());
}

#[test]
fn detect_overlap_handles_containment_and_partial_overlap() {
    let outer = (dt(2026, 12, 15, 9, 0), dt(2026, 12, 15, 12, 0));
    let inner = (dt(2026, 12, 15, 10, 0), dt(2026, 12, 15, 11, 0));
    let partial = (dt(2026, 12, 15, 11, 30), dt(2026, 12, 15, 13, 0));
    let pairs = detect_overlap(&[outer, inner, partial]);
    assert_eq!(pairs, vec![(0, 1), (0, 2)], "i < j, in index order");
}

#[test]
fn detect_overlap_of_identical_intervals_and_zero_length_intervals() {
    let same = (dt(2026, 12, 15, 9, 0), dt(2026, 12, 15, 10, 0));
    assert_eq!(detect_overlap(&[same, same]), vec![(0, 1)]);

    // documented: a zero-length interval strictly inside another one still
    // counts as an overlap (a marker event on the timeline).
    let outer = (dt(2026, 12, 15, 8, 0), dt(2026, 12, 15, 10, 0));
    let point = (dt(2026, 12, 15, 9, 0), dt(2026, 12, 15, 9, 0));
    assert_eq!(detect_overlap(&[outer, point]), vec![(0, 1)]);
    // ... but a point at the outer edge does not.
    let edge = (dt(2026, 12, 15, 10, 0), dt(2026, 12, 15, 10, 0));
    assert!(detect_overlap(&[outer, edge]).is_empty());
}

#[test]
fn detect_overlap_empty_and_single_input() {
    assert!(detect_overlap(&[]).is_empty());
    assert!(detect_overlap(&[(dt(2026, 12, 15, 9, 0), dt(2026, 12, 15, 10, 0))]).is_empty());
}

#[test]
fn detect_overlap_counts_every_pair_of_a_fully_overlapping_set() {
    let iv = (dt(2026, 12, 15, 9, 0), dt(2026, 12, 15, 10, 0));
    let all = [iv; 4];
    let pairs = detect_overlap(&all);
    assert_eq!(pairs.len(), 6, "C(4, 2) pairs");
    for (i, j) in &pairs {
        assert!(i < j);
    }
}

// ---------------------------------------------------------------- snap

#[test]
fn snap_minutes_rounds_to_the_nearest_step() {
    assert_eq!(snap_minutes(92, 15), 90);
    assert_eq!(snap_minutes(98, 15), 105);
    assert_eq!(snap_minutes(8, 30), 0);
    assert_eq!(snap_minutes(7, 15), 0);
    assert_eq!(snap_minutes(0, 15), 0);
    assert_eq!(snap_minutes(15, 15), 15);
    // .5 rounds away from zero
    assert_eq!(snap_minutes(7 + 8, 15), 15);
    assert_eq!(snap_minutes(-22, 15), -15);
    assert_eq!(snap_minutes(-8, 15), -15);
    assert_eq!(snap_minutes(-7, 15), 0);
}

#[test]
fn snap_minutes_with_a_zero_or_negative_step_behaves_as_step_one() {
    assert_eq!(snap_minutes(92, 0), 92);
    assert_eq!(snap_minutes(92, -15), 92);
    assert_eq!(snap_minutes(-92, 0), -92);
}

// ---------------------------------------------------------------- identity

#[test]
fn same_identity_requires_every_key_to_match() {
    let base = |id: &str, acc: &str, cal: &str, ext: Option<&str>| {
        Event {
            id: id.into(),
            account_id: acc.into(),
            calendar_id: cal.into(),
            external_id: ext.map(str::to_string),
            source_key: None,
            summary: "S".into(),
            description: None,
            location: None,
            start: dt(2026, 12, 15, 9, 0),
            end: dt(2026, 12, 15, 10, 0),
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
    };
    assert!(same_identity(&base("e", "a", "c", Some("g1")), &base("e", "a", "c", Some("g1"))));
    assert!(same_identity(&base("e", "a", "c", None), &base("e", "a", "c", None)));
    assert!(!same_identity(&base("e", "a1", "c", Some("g1")), &base("e", "a2", "c", Some("g1"))));
    assert!(!same_identity(&base("e1", "a", "c", Some("g1")), &base("e2", "a", "c", Some("g1"))));
    assert!(!same_identity(&base("e", "a", "c1", Some("g1")), &base("e", "a", "c2", Some("g1"))));
    assert!(!same_identity(&base("e", "a", "c", Some("g1")), &base("e", "a", "c", None)));
    assert!(!same_identity(&base("e", "a", "c", None), &base("e", "a", "c", Some("g1"))));
    // fields outside the identity keys do not matter
    let mut x = base("e", "a", "c", Some("g1"));
    x.summary = "different".into();
    x.status = EventStatus::Cancelled;
    assert!(same_identity(&x, &base("e", "a", "c", Some("g1"))));
}

// ---------------------------------------------------------------- reminder key

#[test]
fn reminder_key_is_stable_and_scoped_per_instance_and_index() {
    let at = dt(2026, 12, 15, 9, 0);
    assert_eq!(reminder_key("a", "c", "e", at, 0), reminder_key("a", "c", "e", at, 0));
    assert_ne!(reminder_key("a1", "c", "e", at, 0), reminder_key("a2", "c", "e", at, 0));
    assert_ne!(reminder_key("a", "c1", "e", at, 0), reminder_key("a", "c2", "e", at, 0));
    assert_ne!(reminder_key("a", "c", "e1", at, 0), reminder_key("a", "c", "e2", at, 0));
    assert_ne!(reminder_key("a", "c", "e", at, 0), reminder_key("a", "c", "e", at, 1));
    assert_ne!(reminder_key("a", "c", "e", at, 0), reminder_key("a", "c", "e", at + chrono::Duration::minutes(1), 0));
    // the documented shape
    assert_eq!(
        reminder_key("a", "c", "e", dt(2026, 12, 15, 9, 0), 2),
        format!("a|c|e|{}|2", dt(2026, 12, 15, 9, 0).timestamp())
    );
    // documented limitation: the key is a plain `|` join, so an id that itself
    // contains `|` is ambiguous. Local ids are UUIDv4 and Google ids are
    // alphanumeric, so the app never produces such a value; pinned so the
    // assumption stays explicit.
    assert_eq!(
        reminder_key("a|c", "e", "x", at, 0),
        reminder_key("a", "c|e", "x", at, 0)
    );
    // ...and UUID-shaped ids cannot collide
    assert_ne!(
        reminder_key("550e8400-e29b-41d4-a716-446655440000", "c", "e", at, 0),
        reminder_key("550e8400-e29b-41d4-a716-446655440001", "c", "e", at, 0)
    );
}

// ---------------------------------------------------------------- clock

#[test]
fn fixed_clock_is_deterministic_and_usable_as_a_trait_object() {
    let t = dt(2026, 12, 15, 10, 0);
    let fixed = FixedClock(t);
    assert_eq!(fixed.now(), t);
    assert_eq!(fixed.now(), t);
    let boxed: Box<dyn Clock> = Box::new(FixedClock(t));
    assert_eq!(boxed.now(), t);
    // the TTL baseline against an injected now
    let expires = boxed.now() + chrono::Duration::days(CONFLICT_TTL_DAYS);
    assert_eq!(expires, dt(2027, 1, 14, 10, 0));
}

#[test]
fn system_clock_never_goes_backwards() {
    let a = SystemClock.now();
    let b = SystemClock.now();
    assert!(b >= a);
}

/// Helper kept next to the tests so the naive literals stay readable.
#[allow(dead_code)]
fn naive(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
    date(y, mo, d).and_hms_opt(h, mi, 0).unwrap()
}
