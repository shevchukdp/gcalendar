//! Filesystem watch for the read-only vault connector (ROADMAP-0.3 Phase 1).
//!
//! A thin `notify` wrapper: one watcher thread per started connector, every
//! `.md`/`.markdown` event forwarded as a single `()` tick over an mpsc
//! channel. The app drains the channel in its logic pass and debounces the
//! rescan (see `GCalendarApp::poll_vault`) — the watcher itself never parses
//! anything, so a save storm cannot stall the UI.
//!
//! `notify` is pure Rust on every supported target (inotify on Linux,
//! ReadDirectoryChangesW on Windows, FSEvents on macOS) — no C dependency,
//! cross-compile safe (AGENTS.md "C Dependencies").

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use notify::Watcher as _;

/// A running vault watch: keeps the `notify` watcher alive and exposes the
/// change ticks. Dropping it stops the watch.
pub struct VaultWatcher {
    rx: mpsc::Receiver<()>,
    // Keeping the watcher alive is the whole point — dropping it would tear
    // down the OS watch. Named `_watcher` so nothing "uses" it by accident.
    _watcher: notify::RecommendedWatcher,
}

impl VaultWatcher {
    /// Watch `roots` recursively. Every markdown FS event (create/modify/
    /// remove) is forwarded as one tick; non-markdown events are dropped.
    pub fn start(roots: &[PathBuf]) -> notify::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(
            move |res: notify::Result<notify::Event>| {
                if let Ok(event) = res
                    && event.paths.iter().any(|p| is_markdown(p))
                {
                    // A closed receiver means the app dropped the watcher —
                    // the watch tears down on its own; ignore the send error.
                    let _ = tx.send(());
                }
            },
        )?;
        for root in roots {
            watcher.watch(root, notify::RecursiveMode::Recursive)?;
        }
        Ok(Self {
            rx,
            _watcher: watcher,
        })
    }

    /// Drain every pending tick; `true` when at least one markdown FS event
    /// arrived since the last call.
    pub fn drain(&self) -> bool {
        let mut any = false;
        while self.rx.try_recv().is_ok() {
            any = true;
        }
        any
    }
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown")
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn unique_temp_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "gcal-obsidian-watch-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ))
    }

    /// Poll `drain` until a tick is seen or `budget` elapses. notify backends
    /// (inotify/FSEvents/ReadDirectoryChangesW) deliver asynchronously and
    /// macOS/Windows CI runners can take longer than a 1 s budget.
    fn wait_for_tick(watcher: &VaultWatcher, budget: Duration) -> bool {
        let until = Instant::now() + budget;
        loop {
            if watcher.drain() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn watcher_reports_markdown_changes_and_drains() {
        let dir = unique_temp_dir("changes");
        std::fs::create_dir_all(&dir).unwrap();
        let watcher = VaultWatcher::start(std::slice::from_ref(&dir)).unwrap();
        // No event yet → nothing to drain.
        assert!(!watcher.drain());
        // A markdown write must eventually surface as a tick.
        let note = dir.join("2026-12-20.md");
        std::fs::write(&note, "## 14:00 test\n").unwrap();
        assert!(
            wait_for_tick(&watcher, Duration::from_secs(5)),
            "markdown write must raise a watch tick within 5 seconds"
        );
        // one write can emit several backend events (create/modify/metadata);
        // wait for a poll that drains to an empty queue.
        let settle_until = Instant::now() + Duration::from_secs(2);
        let mut drained_empty = false;
        while Instant::now() < settle_until {
            std::thread::sleep(Duration::from_millis(50));
            if !watcher.drain() {
                drained_empty = true;
                break;
            }
        }
        assert!(drained_empty, "watcher ticks must settle to an empty queue");
        drop(watcher);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn start_on_missing_root_is_an_error() {
        let missing = unique_temp_dir("missing-root");
        let res = VaultWatcher::start(std::slice::from_ref(&missing));
        assert!(res.is_err());
    }
}
