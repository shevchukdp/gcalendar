//! Pure markdown parser for Obsidian daily notes (ROADMAP-0.3 Phase 1).
//!
//! The parser is a **pure function over `&str`** — no filesystem, no clock,
//! no app state — so every rule below is unit-testable in isolation. The
//! vault scanner ([`crate::vault`]) supplies the calendar date (from the
//! `YYYY-MM-DD.md` filename) around these structures.
//!
//! Extraction rules (INSPIRATION-PLAN §8 Phase 1):
//! - **events** — time-bearing headings (`## 14:00 …`), list items
//!   (`- 14:00 …`) and `> [!event]` callout blocks;
//! - **tasks** — `- [ ]` / `- [x]` checklist items, plus Obsidian-Tasks
//!   emoji dates (`📅` due, `⏳` scheduled, `🛫` start, `✅` done, `➕`
//!   created);
//! - **links** — wikilinks `[[Note|alias]]` (incl. `![[embeds]]`) and
//!   markdown links `[text](url)`;
//! - **frontmatter** — the YAML block between the leading `---` fences.
//!
//! Parsing runs on `comrak` (CommonMark AST) with the Obsidian-flavoured
//! extensions the crate ships: `ofm_callouts` (`> [!type]` blocks),
//! `tasklist` (GFM `- [ ]`), `wikilinks_title_after_pipe` (`[[Note|alias]]`)
//! and `front_matter_delimiter` (`---` fences). Frontmatter YAML values are
//! decoded with `serde_yaml`.

use std::collections::BTreeMap;

use chrono::{NaiveDate, NaiveTime};
use comrak::Arena;
use comrak::nodes::{NodeValue, Node};
use comrak::{Options, parse_document};

/// One event extracted from a note (no date — the scanner stamps it from the
/// daily-note filename).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocEvent {
    /// The event title (the text after the `HH:MM` prefix, or the callout
    /// title). Never empty.
    pub title: String,
    /// Wall-clock start parsed from a `HH:MM` prefix, when present.
    pub start: Option<NaiveTime>,
}

/// One checklist task extracted from a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocTask {
    /// The task text with the Obsidian-Tasks emoji dates stripped.
    pub title: String,
    /// `- [x]` checked **or** a `✅` done marker.
    pub done: bool,
    /// Obsidian-Tasks `📅 YYYY-MM-DD` (due).
    pub due: Option<NaiveDate>,
    /// Obsidian-Tasks `⏳ YYYY-MM-DD` (scheduled).
    pub scheduled: Option<NaiveDate>,
    /// Obsidian-Tasks `🛫 YYYY-MM-DD` (start).
    pub started: Option<NaiveDate>,
}

/// One wikilink or markdown link found anywhere in the note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocLink {
    /// Wikilink target (`Note`) or markdown URL.
    pub target: String,
    /// Display text when it differs from the target (`[[Note|alias]]`).
    pub alias: Option<String>,
    /// `true` for `![[embeds]]`.
    pub embed: bool,
}

/// The structured result of [`parse_note`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoteDoc {
    /// YAML frontmatter scalars (nested/complex values are YAML-rendered).
    pub front_matter: BTreeMap<String, String>,
    /// Time-bearing headings / list items / `[!event]` callouts.
    pub events: Vec<DocEvent>,
    /// Checklist items (with Obsidian-Tasks emoji dates stripped).
    pub tasks: Vec<DocTask>,
    /// Wikilinks + markdown links, in document order.
    pub links: Vec<DocLink>,
}

/// Parse one markdown note into its structured parts. Pure — no FS, no clock.
pub fn parse_note(markdown: &str) -> NoteDoc {
    let mut options = Options::default();
    options.extension.front_matter_delimiter = Some("---".to_string());
    options.extension.tasklist = true;
    options.extension.ofm_callouts = true;
    options.extension.wikilinks_title_after_pipe = true;
    let arena = Arena::new();
    let root = parse_document(&arena, markdown, &options);
    let mut doc = NoteDoc::default();
    walk(root, &mut doc);
    doc
}

/// Single recursive pass over the AST: block semantics are recognised at the
/// node that carries them, links are collected at any depth.
fn walk(node: Node<'_>, doc: &mut NoteDoc) {
    match &node.data().value {
        NodeValue::FrontMatter(raw) => {
            doc.front_matter = parse_front_matter(raw);
        }
        NodeValue::Heading(_) => {
            if let Some((start, title)) = parse_time_prefix(&node_text(node)) {
                doc.events.push(DocEvent { title, start: Some(start) });
            }
        }
        NodeValue::TaskItem(item) => {
            let done = item.symbol.is_some();
            let (title, dates) = strip_task_dates(&own_text(node));
            let done = done || dates.done_marker;
            doc.tasks.push(DocTask {
                title: title.trim().to_string(),
                done,
                due: dates.due,
                scheduled: dates.scheduled,
                started: dates.started,
            });
        }
        NodeValue::Item(_) => {
            // `- 14:00 …` list item → event (checklist items are TaskItem).
            if let Some((start, title)) = parse_time_prefix(&own_text(node)) {
                doc.events.push(DocEvent { title, start: Some(start) });
            }
        }
        NodeValue::Callout(callout) => {
            // `> [!event] …` — only the `event` type is a calendar event.
            if callout.callout_type.eq_ignore_ascii_case("event") {
                let title = callout_title(node);
                match parse_time_prefix(&title) {
                    Some((start, rest)) => doc
                        .events
                        .push(DocEvent { title: rest, start: Some(start) }),
                    None if !title.trim().is_empty() => doc.events.push(DocEvent {
                        title: title.trim().to_string(),
                        start: None,
                    }),
                    None => {}
                }
            }
        }
        NodeValue::WikiLink(link) => {
            let label = node_text(node);
            let alias = if label.is_empty() || label == link.url {
                None
            } else {
                Some(label)
            };
            doc.links.push(DocLink {
                target: link.url.clone(),
                alias,
                embed: link.embed,
            });
        }
        NodeValue::Link(link) => {
            let label = node_text(node);
            doc.links.push(DocLink {
                target: link.url.clone(),
                alias: if label.is_empty() { None } else { Some(label) },
                embed: false,
            });
        }
        _ => {}
    }
    for child in node.children() {
        walk(child, doc);
    }
}

/// The text of a list item's own paragraphs — nested items/lists are skipped
/// so a parent task's title never swallows its subtasks.
fn own_text(node: Node<'_>) -> String {
    let mut out = String::new();
    for child in node.children() {
        match &child.data().value {
            NodeValue::Item(_) | NodeValue::TaskItem(_) | NodeValue::List(_) => {}
            _ => collect_text(child, &mut out),
        }
    }
    out
}

/// Concatenated plain text of a node's inline subtree.
fn collect_text(node: Node<'_>, out: &mut String) {
    match &node.data().value {
        NodeValue::Text(t) => out.push_str(t),
        NodeValue::Code(t) => out.push_str(t.literal.as_str()),
        NodeValue::SoftBreak | NodeValue::LineBreak => out.push(' '),
        _ => {}
    }
    for child in node.children() {
        collect_text(child, out);
    }
}

fn node_text(node: Node<'_>) -> String {
    let mut out = String::new();
    collect_text(node, &mut out);
    out
}

/// A callout's custom title (`CalloutTitle` child) or, failing that, its
/// first paragraph.
fn callout_title(node: Node<'_>) -> String {
    for child in node.children() {
        if matches!(&child.data().value, NodeValue::CalloutTitle) {
            return node_text(child);
        }
    }
    for child in node.children() {
        if matches!(&child.data().value, NodeValue::Paragraph) {
            return node_text(child);
        }
    }
    String::new()
}

/// `HH:MM` (24 h, strict 2-digit) prefix + the rest as title. `None` when the
/// text does not start with a valid clock time or carries no title.
fn parse_time_prefix(text: &str) -> Option<(NaiveTime, String)> {
    let mut it = text.trim_start().splitn(2, |c: char| c.is_ascii_whitespace());
    let first = it.next()?;
    let (h, m) = first.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    let start = NaiveTime::from_hms_opt(h, m, 0)?;
    let title = it.next().unwrap_or("").trim().to_string();
    if title.is_empty() {
        return None;
    }
    Some((start, title))
}

/// Obsidian-Tasks emoji date markers stripped from a task title.
#[derive(Debug, Default)]
struct TaskDates {
    due: Option<NaiveDate>,
    scheduled: Option<NaiveDate>,
    started: Option<NaiveDate>,
    done_marker: bool,
}

/// Split a task title into (clean title, emoji dates). Recognised markers:
/// `📅` due, `⏳` scheduled, `🛫` start, `✅` done, `➕` created (dropped —
/// gcalendar has no created-date slot). A marker followed by a `YYYY-MM-DD`
/// token consumes it; a bare `✅` still marks the task done.
fn strip_task_dates(title: &str) -> (String, TaskDates) {
    let mut out: Vec<&str> = Vec::new();
    let mut dates = TaskDates::default();
    let mut marker: Option<&'static str> = None;
    for tok in title.split_whitespace() {
        if let Some(m) = marker.take() {
            if let Ok(d) = NaiveDate::parse_from_str(tok, "%Y-%m-%d") {
                match m {
                    "due" => dates.due = Some(d),
                    "scheduled" => dates.scheduled = Some(d),
                    "started" => dates.started = Some(d),
                    _ => {} // created: its date is dropped with the marker
                }
                continue;
            }
            // malformed marker (no valid date after it) → keep both verbatim
            out.push(marker_emoji(m));
            out.push(tok);
            continue;
        }
        match tok {
            "📅" => marker = Some("due"),
            "⏳" => marker = Some("scheduled"),
            "🛫" => marker = Some("started"),
            "➕" => marker = Some("created"),
            "✅" => dates.done_marker = true,
            _ => out.push(tok),
        }
    }
    (out.join(" "), dates)
}

fn marker_emoji(marker: &str) -> &'static str {
    match marker {
        "due" => "📅",
        "scheduled" => "⏳",
        "started" => "🛫",
        _ => "➕",
    }
}

/// YAML frontmatter → flat string map (scalars verbatim; sequences/mappings
/// YAML-rendered so the daily-note panel can show them on one line).
fn parse_front_matter(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut yaml = String::new();
    let mut in_fence = false;
    for line in raw.lines() {
        if line.trim() == "---" {
            if !in_fence {
                in_fence = true;
                continue;
            }
            break;
        }
        if in_fence {
            yaml.push_str(line);
            yaml.push('\n');
        }
    }
    let Ok(value) = serde_yaml::from_str::<serde_yaml::Value>(&yaml) else {
        return map;
    };
    let serde_yaml::Value::Mapping(mapping) = value else {
        return map;
    };
    for (k, v) in mapping {
        let Some(key) = k.as_str() else { continue };
        map.insert(key.to_string(), yaml_to_string(&v));
    }
    map
}

fn yaml_to_string(value: &serde_yaml::Value) -> String {
    use serde_yaml::Value;
    match value {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => serde_yaml::to_string(other)
            .unwrap_or_default()
            .trim()
            .to_string(),
    }
}

/// Replace wikilinks and markdown links with their display text (used by the
/// read-only daily-note panel). `[[Note|alias]]` → `alias`, `[[Note]]` →
/// `Note`, `![[embed]]` → dropped, `[text](url)` → `text`. Pure.
pub fn clean_inline_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        // Earliest of "[[" (wikilink) and "[" (markdown-link candidate).
        let wiki = rest.find("[[");
        let single = rest.find('[');
        let use_wiki = match (wiki, single) {
            (Some(w), Some(s)) => w <= s,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => {
                out.push_str(rest);
                break;
            }
        };
        if use_wiki {
            let w = wiki.unwrap();
            let embed = w > 0 && rest.as_bytes()[w - 1] == b'!';
            if embed {
                out.push_str(&rest[..w - 1]); // drop the "!"
            } else {
                out.push_str(&rest[..w]);
            }
            let after = &rest[w + 2..];
            match after.find("]]") {
                Some(end) => {
                    let inner = &after[..end];
                    if !embed {
                        let display = inner.rsplit('|').next().unwrap_or(inner).trim();
                        out.push_str(display);
                    }
                    rest = &rest[w + 2 + end + 2..];
                }
                None => {
                    // unterminated wikilink — keep the remainder verbatim
                    if embed {
                        out.push('!');
                    }
                    out.push_str(&rest[w..]);
                    break;
                }
            }
        } else {
            let m = single.unwrap();
            match markdown_link_span(rest, m) {
                Some((label_end, dest_end)) => {
                    out.push_str(&rest[..m]);
                    out.push_str(rest[m + 1..label_end].trim());
                    rest = &rest[dest_end + 1..];
                }
                None => {
                    out.push_str(&rest[..=m]);
                    rest = &rest[m + 1..];
                }
            }
        }
    }
    out
}

/// For a `[` at `open`: the label-end and dest-end offsets of a well-formed
/// `[label](dest)` (flat, no nested brackets); `None` when the shape fails.
fn markdown_link_span(text: &str, open: usize) -> Option<(usize, usize)> {
    let close = text[open + 1..].find(']').map(|i| open + 1 + i)?;
    let after = text[close + 1..].strip_prefix('(')?;
    let dest_close = after.find(')')?;
    Some((close, close + 2 + dest_close))
}

/// Strip the YAML frontmatter block (leading `---` … `---` fences) from a raw
/// note, returning the body. Unterminated fences → the whole content is the
/// body. Pure.
pub fn strip_front_matter_for_body(content: &str) -> &str {
    let mut consumed = 0usize;
    let mut first = true;
    for line in content.split_inclusive('\n') {
        let is_delim = line.trim() == "---";
        if first {
            first = false;
            if !is_delim {
                return content;
            }
            consumed += line.len();
            continue;
        }
        consumed += line.len();
        if is_delim {
            return &content[consumed..];
        }
    }
    content
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }
    fn date(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn heading_with_time_is_an_event() {
        let doc = parse_note("# Day\n\n## 14:00 Standup with [[team]]\n");
        assert_eq!(doc.events.len(), 1);
        assert_eq!(doc.events[0].title, "Standup with team");
        assert_eq!(doc.events[0].start, Some(time(14, 0)));
    }

    #[test]
    fn list_item_with_time_is_an_event() {
        let doc = parse_note("- 09:30 Dentist\n- plain note\n");
        assert_eq!(doc.events.len(), 1);
        assert_eq!(doc.events[0].title, "Dentist");
        assert_eq!(doc.events[0].start, Some(time(9, 30)));
    }

    #[test]
    fn heading_without_valid_time_is_not_an_event() {
        let doc = parse_note("## Groceries\n## 25:00 invalid\n## 14:005 too-long\n");
        assert!(doc.events.is_empty(), "{:?}", doc.events);
    }

    #[test]
    fn event_callout_is_an_event() {
        let doc = parse_note("> [!event] 16:00 Review session\n> Details here\n");
        assert_eq!(doc.events.len(), 1);
        assert_eq!(doc.events[0].title, "Review session");
        assert_eq!(doc.events[0].start, Some(time(16, 0)));
    }

    #[test]
    fn non_event_callout_is_ignored() {
        let doc = parse_note("> [!note] Some note\n> [!warning] Careful\n");
        assert!(doc.events.is_empty());
    }

    #[test]
    fn checklist_items_are_tasks() {
        let doc = parse_note("- [ ] buy milk\n- [x] done thing\n");
        assert_eq!(doc.tasks.len(), 2);
        assert_eq!(doc.tasks[0].title, "buy milk");
        assert!(!doc.tasks[0].done);
        assert_eq!(doc.tasks[1].title, "done thing");
        assert!(doc.tasks[1].done);
    }

    #[test]
    fn obsidian_tasks_emoji_dates_are_parsed_and_stripped() {
        let doc = parse_note("- [ ] ship release 📅 2026-12-20 ⏳ 2026-12-19 ✅\n");
        assert_eq!(doc.tasks.len(), 1);
        let t = &doc.tasks[0];
        assert_eq!(t.title, "ship release");
        assert_eq!(t.due, Some(date("2026-12-20")));
        assert_eq!(t.scheduled, Some(date("2026-12-19")));
        assert!(t.done, "✅ marks the task done");
    }

    #[test]
    fn started_and_created_markers() {
        let doc = parse_note("- [ ] plan 🛫 2026-12-21 ➕ 2026-12-01\n");
        let t = &doc.tasks[0];
        assert_eq!(t.title, "plan");
        assert_eq!(t.started, Some(date("2026-12-21")));
        assert!(!t.done);
    }

    #[test]
    fn wikilinks_carry_target_and_alias() {
        let doc = parse_note("See [[Project X|the project]] and [[Solo]].\n");
        assert_eq!(doc.links.len(), 2);
        assert_eq!(doc.links[0].target, "Project X");
        assert_eq!(doc.links[0].alias.as_deref(), Some("the project"));
        assert_eq!(doc.links[1].target, "Solo");
        assert_eq!(doc.links[1].alias, None);
    }

    #[test]
    fn embed_wikilinks_are_flagged() {
        let doc = parse_note("![[diagram.png]]\n");
        assert_eq!(doc.links.len(), 1);
        assert!(doc.links[0].embed);
        assert_eq!(doc.links[0].target, "diagram.png");
    }

    #[test]
    fn markdown_links_are_collected() {
        let doc = parse_note("Docs at [Google](https://example.com).\n");
        assert_eq!(doc.links.len(), 1);
        assert_eq!(doc.links[0].target, "https://example.com");
        assert_eq!(doc.links[0].alias.as_deref(), Some("Google"));
        assert!(!doc.links[0].embed);
    }

    #[test]
    fn frontmatter_scalars_are_flat() {
        let doc = parse_note("---\ntags: [work, calendar]\ndone: true\nrank: 3\ntitle: My day\n---\n\n# Body\n");
        assert_eq!(doc.front_matter.get("title").map(String::as_str), Some("My day"));
        assert_eq!(doc.front_matter.get("done").map(String::as_str), Some("true"));
        assert_eq!(doc.front_matter.get("rank").map(String::as_str), Some("3"));
        assert!(doc.front_matter.get("tags").is_some_and(|v| v.contains("work")));
    }

    #[test]
    fn invalid_frontmatter_is_tolerated() {
        let doc = parse_note("---\n: : not yaml\n---\n\n## 10:00 still works\n");
        assert!(doc.front_matter.is_empty());
        assert_eq!(doc.events.len(), 1);
    }

    #[test]
    fn empty_note_is_empty_doc() {
        let doc = parse_note("");
        assert_eq!(doc, NoteDoc::default());
    }

    #[test]
    fn clean_inline_links_replaces_display_text() {
        assert_eq!(clean_inline_links("a [[Note|alias]] b"), "a alias b");
        assert_eq!(clean_inline_links("a [[Note]] b"), "a Note b");
        assert_eq!(clean_inline_links("![[img.png]] done"), " done");
        assert_eq!(clean_inline_links("[text](https://x.y)"), "text");
        assert_eq!(clean_inline_links("no links here"), "no links here");
        assert_eq!(clean_inline_links("unterminated [[Note"), "unterminated [[Note");
    }

    #[test]
    fn time_prefix_rejects_malformed_times() {
        assert!(parse_time_prefix("9:30 morning").is_none()); // 1-digit hour
        assert!(parse_time_prefix("14:00").is_none()); // no title
        assert_eq!(
            parse_time_prefix("00:00 Midnight"),
            Some((time(0, 0), "Midnight".into()))
        );
    }
}
