//! Search filters (0.4.0 advanced search): the pure post-filter half.
//!
//! The FTS/LIKE path in `gcalendar-db::Db::search_all` finds candidate rows;
//! the UI picks a scope (calendar, date window, colour) and this module
//! narrows the hits deterministically. Pure, no I/O — and `gcalendar-core`
//! does not depend on `gcalendar-db` (the crate graph runs the other way),
//! so the filter is generic over the hit type via a small [`HitView`]
//! adapter that callers (the db crate / the app) fill in.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Post-filter over full-text search hits (0.4.0). Pure data — the same
/// struct is serialized into the `saved_searches.filter_json` column, so
/// this serde shape is part of the persistence contract.
/// `#[serde(default)]` (0.7.0): a filter row written before a dimension
/// existed (no `color_ids` key) still parses — the missing field falls
/// back to `Default` (an empty list = "no restriction" for that
/// dimension), so saved searches keep working across schema growth.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchFilter {
    /// Non-empty = keep only hits owned by one of these calendars.
    pub calendar_ids: Vec<String>,
    /// Inclusive lower bound on the hit's time (event start / task due).
    pub from: Option<DateTime<Utc>>,
    /// Inclusive upper bound.
    pub to: Option<DateTime<Utc>>,
    /// Non-empty = keep only hits carrying one of these palette slots.
    pub color_ids: Vec<u8>,
}

impl SearchFilter {
    /// An empty filter is a pass-through: nothing to check.
    pub fn is_empty(&self) -> bool {
        self.calendar_ids.is_empty()
            && self.from.is_none()
            && self.to.is_none()
            && self.color_ids.is_empty()
    }

    /// One hit against the filter; all active dimensions must pass (AND).
    fn matches(&self, v: &HitView) -> bool {
        // Calendar scope: hits without an owning calendar (tasks) drop out
        // whenever the scope is active; a calendar hit reports its own id,
        // so a scoped search still surfaces the calendar itself.
        if !self.calendar_ids.is_empty()
            && !v
                .calendar_id
                .as_deref()
                .is_some_and(|c| self.calendar_ids.iter().any(|x| x == c))
        {
            return false;
        }
        // Date window (inclusive on both ends). Any bound active drops hits
        // with no time anchor — they have nothing to place in the window.
        if let Some(t) = v.time {
            if let Some(from) = self.from
                && t < from
            {
                return false;
            }
            if let Some(to) = self.to
                && t > to
            {
                return false;
            }
        } else if self.from.is_some() || self.to.is_some() {
            return false;
        }
        // Colour scope: hits on the calendar-default colour drop out.
        if !self.color_ids.is_empty()
            && !v
                .color_id
                .is_some_and(|c| self.color_ids.iter().any(|x| *x == c))
        {
            return false;
        }
        true
    }
}

/// Minimal view of a search hit the filter can see. The caller adapts its
/// own hit type to this (see `gcalendar_db::search_hit_view` for the
/// `SearchHit` adapter).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HitView {
    /// Owning calendar; `None` for entity kinds that have none (tasks) and
    /// for calendar hits (they report their own id).
    pub calendar_id: Option<String>,
    /// Event start / task due; `None` = no time anchor.
    pub time: Option<DateTime<Utc>>,
    /// 11-colour palette slot; `None` = calendar default.
    pub color_id: Option<u8>,
}

/// Pure post-filter over search hits (0.4.0): `hits` narrowed by `f`, with
/// `view` adapting each hit to the [`HitView`] the filter reads. An empty
/// filter returns the input cloned (pass-through), so callers can invoke it
/// unconditionally.
pub fn filter_hits<H: Clone>(hits: &[H], f: &SearchFilter, view: impl Fn(&H) -> HitView) -> Vec<H> {
    if f.is_empty() {
        return hits.to_vec();
    }
    hits.iter()
        .filter(|h| f.matches(&view(h)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t(h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 22, h, 0, 0).unwrap()
    }

    /// Local stand-in for a search hit: (calendar, time, colour).
    #[derive(Clone, Debug)]
    struct H {
        cal: Option<String>,
        time: Option<DateTime<Utc>>,
        color: Option<u8>,
    }

    fn h(cal: Option<&str>, time: Option<DateTime<Utc>>, color: Option<u8>) -> H {
        H {
            cal: cal.map(str::to_string),
            time,
            color,
        }
    }

    fn view(x: &H) -> HitView {
        HitView {
            calendar_id: x.cal.clone(),
            time: x.time,
            color_id: x.color,
        }
    }

    #[test]
    fn empty_filter_is_a_passthrough() {
        let hits = vec![
            h(Some("c1"), Some(t(9)), Some(1)),
            h(None, None, None),
        ];
        let out = filter_hits(&hits, &SearchFilter::default(), view);
        assert_eq!(out.len(), 2);
        assert!(SearchFilter::default().is_empty());
        // And on empty input too.
        let none: Vec<H> = filter_hits(&[], &SearchFilter::default(), view);
        assert!(none.is_empty());
    }

    #[test]
    fn date_window_boundaries_are_inclusive() {
        let hits = vec![
            h(Some("c1"), Some(t(8)), None),  // before `from` — out
            h(Some("c1"), Some(t(9)), None),  // == from — in
            h(Some("c1"), Some(t(12)), None), // mid-window — in
            h(Some("c1"), Some(t(15)), None), // == to — in
            h(Some("c1"), Some(t(16)), None), // after `to` — out
            h(Some("c1"), None, None),         // no time anchor, bounds set — out
        ];
        let f = SearchFilter {
            from: Some(t(9)),
            to: Some(t(15)),
            ..Default::default()
        };
        let out = filter_hits(&hits, &f, view);
        assert_eq!(out.len(), 3);
        assert_eq!(
            out.iter().map(|x| x.time).collect::<Vec<_>>(),
            vec![Some(t(9)), Some(t(12)), Some(t(15))]
        );
    }

    #[test]
    fn open_ended_windows_keep_anchored_hits_only() {
        let hits = vec![
            h(Some("c1"), Some(t(2)), None),
            h(Some("c1"), Some(t(20)), None),
            h(None, None, None),
        ];
        // Lower bound only (the 7d/30d chips shape: `from = now - N days`).
        let f = SearchFilter {
            from: Some(t(9)),
            ..Default::default()
        };
        let out = filter_hits(&hits, &f, view);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].time, Some(t(20)));
        // Upper bound only drops later hits and the unanchored one.
        let f2 = SearchFilter {
            to: Some(t(9)),
            ..Default::default()
        };
        let out2 = filter_hits(&hits, &f2, view);
        assert_eq!(out2.len(), 1);
        assert_eq!(out2[0].time, Some(t(2)));
    }

    #[test]
    fn calendar_scope_keeps_only_scoped_hits() {
        let hits = vec![
            h(Some("c1"), Some(t(9)), None),
            h(Some("c2"), Some(t(9)), None),
            h(None, Some(t(9)), None), // task: no owning calendar — drops
        ];
        let f = SearchFilter {
            calendar_ids: vec!["c1".into()],
            ..Default::default()
        };
        let out = filter_hits(&hits, &f, view);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].cal.as_deref(), Some("c1"));
        // Multiple ids OR within the scope.
        let f2 = SearchFilter {
            calendar_ids: vec!["c2".into(), "c3".into()],
            ..Default::default()
        };
        let out2 = filter_hits(&hits, &f2, view);
        assert_eq!(out2.len(), 1);
        assert_eq!(out2[0].cal.as_deref(), Some("c2"));
    }

    #[test]
    fn color_scope_keeps_only_matching_slots() {
        let hits = vec![
            h(Some("c1"), Some(t(9)), Some(1)),
            h(Some("c1"), Some(t(9)), Some(7)),
            h(Some("c1"), Some(t(9)), None), // palette default — drops
            h(None, None, Some(1)),
        ];
        let f = SearchFilter {
            color_ids: vec![1],
            ..Default::default()
        };
        let out = filter_hits(&hits, &f, view);
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|x| x.color == Some(1)));
    }

    #[test]
    fn combined_dimensions_are_anded() {
        let hits = vec![
            h(Some("c1"), Some(t(9)), Some(1)),  // passes all three
            h(Some("c2"), Some(t(9)), Some(1)),  // wrong calendar
            h(Some("c1"), Some(t(20)), Some(1)), // outside window
            h(Some("c1"), Some(t(9)), Some(7)),  // wrong colour
            h(None, Some(t(9)), None),           // no calendar, no colour
        ];
        let f = SearchFilter {
            calendar_ids: vec!["c1".into()],
            from: Some(t(9)),
            to: Some(t(15)),
            color_ids: vec![1],
            ..Default::default()
        };
        assert!(!f.is_empty());
        let out = filter_hits(&hits, &f, view);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].cal.as_deref(), Some("c1"));
        assert_eq!(out[0].color, Some(1));
    }

    #[test]
    fn hits_preserve_input_order() {
        let hits = vec![
            h(Some("c3"), Some(t(5)), Some(2)),
            h(Some("c1"), Some(t(5)), Some(2)),
            h(Some("c2"), Some(t(5)), Some(2)),
        ];
        let f = SearchFilter {
            calendar_ids: vec!["c2".into(), "c1".into()],
            ..Default::default()
        };
        let out = filter_hits(&hits, &f, view);
        // Input order is preserved (the scope list is not re-sorted).
        assert_eq!(
            out.iter().map(|x| x.cal.as_deref()).collect::<Vec<_>>(),
            vec![Some("c1"), Some("c2")]
        );
    }

    /// 0.7.0: filter rows written before a dimension existed (no `color_ids`
    /// key) must still parse — the field defaults to empty, which is the
    /// "no colour restriction" shape.
    #[test]
    fn legacy_filter_json_without_color_ids_deserializes() {
        let f: SearchFilter =
            serde_json::from_str(r#"{"calendar_ids":["c1"],"from":"2026-12-22T09:00:00Z","to":null}"#)
                .unwrap();
        assert_eq!(f.calendar_ids, vec!["c1".to_string()]);
        assert_eq!(f.from, Some(t(9)));
        assert!(f.to.is_none());
        assert!(f.color_ids.is_empty());
        // An empty colour list is the pass-through: only the calendar
        // dimension above is active.
        let hits = vec![
            h(Some("c1"), Some(t(9)), Some(3)), // any colour survives
            h(Some("c2"), Some(t(9)), None),     // wrong calendar — out
        ];
        assert_eq!(filter_hits(&hits, &f, view).len(), 1);
    }

    /// 0.7.0: the colour dimension round-trips through the persisted JSON
    /// shape (saved searches).
    #[test]
    fn color_ids_round_trip_through_json() {
        let f = SearchFilter {
            color_ids: vec![7, 1],
            ..Default::default()
        };
        let json = serde_json::to_string(&f).unwrap();
        assert!(json.contains("\"color_ids\":[7,1]"));
        let back: SearchFilter = serde_json::from_str(&json).unwrap();
        assert_eq!(back, f);
        // Explicit empty list also parses (the UI clears with `[]`, not by
        // omitting the key).
        let none: SearchFilter = serde_json::from_str(r#"{"color_ids":[]}"#).unwrap();
        assert!(none.is_empty());
    }
}
