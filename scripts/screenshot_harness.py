#!/usr/bin/env python3
"""Headless screenshot harness for the gcalendar GM3 Svelte GUI.

Serves the built Vite frontend (`dist/`) on localhost and opens each entry page
(`index.html`, `popover.html`, `quickadd.html`) in a headless Chromium browser.
A page init script installs a deterministic `window.__TAURI_INTERNALS__` mock
backed by an in-memory demo snapshot, so the real GM3 components render without
Tauri, network, keyring, or database access.

Usage:
  python3 scripts/screenshot_harness.py all [outdir]
  python3 scripts/screenshot_harness.py features [outdir]
  python3 scripts/screenshot_harness.py one --view week --locale en --out shot.png

Requires `npm run build` (dist/) and Python `playwright` with a Chromium binary
available (or SCREENSHOT_CHROME pointing at an executable).
"""

from __future__ import annotations

import argparse
import functools
import http.server
import json
import os
import socketserver
import sys
import threading
from dataclasses import dataclass
from datetime import datetime, timedelta, timezone
from pathlib import Path
from zoneinfo import ZoneInfo

REPO_ROOT = Path(__file__).resolve().parent.parent
DIST_DIR = REPO_ROOT / "dist"
TZ = ZoneInfo("Europe/Kyiv")
PNG_MIN_BYTES = 20480
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"


@dataclass(frozen=True)
class Frame:
    filename: str
    page: str
    view: str
    locale: str
    width: int = 1180
    height: int = 720
    scenario: str = "standard"


STANDARD_FRAMES = [
    Frame("screenshot.png", "index.html", "week", "en"),
    Frame("screenshot-week.png", "index.html", "week", "en"),
    Frame("screenshot-month.png", "index.html", "month", "en"),
    Frame("screenshot-day.png", "index.html", "day", "en"),
    Frame("screenshot-agenda.png", "index.html", "agenda", "en"),
    Frame("screenshot-ru.png", "index.html", "week", "ru"),
    Frame("screenshot-de.png", "index.html", "month", "de"),
]

FEATURE_FRAMES = [
    Frame("screenshot-logwindow.png", "index.html", "week", "en", scenario="logwindow"),
    Frame("screenshot-obsidian.png", "index.html", "agenda", "en", scenario="obsidian"),
    Frame(
        "screenshot-obsidian-settings.png",
        "index.html",
        "week",
        "en",
        1180,
        2500,
        scenario="settingsobsidian",
    ),
    Frame("screenshot-share.png", "index.html", "week", "en", scenario="calendarmenu"),
    Frame("screenshot-detail-join.png", "index.html", "week", "en", scenario="detailjoin"),
    Frame(
        "screenshot-reminder.png",
        "popover.html",
        "week",
        "en",
        380,
        540,
        scenario="reminderpopover",
    ),
]

ALL_FRAMES = STANDARD_FRAMES + FEATURE_FRAMES
VIEWS = ("month", "week", "day", "agenda")
LOCALES = ("en", "ru", "uk", "de")

WEEKDAY_CODES = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]

_DEMO_NOW = datetime.now(TZ).replace(microsecond=0)


def reset_demo_now() -> None:
    global _DEMO_NOW
    _DEMO_NOW = datetime.now(TZ).replace(microsecond=0)


def local_iso(dt: datetime) -> str:
    return dt.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def demo_snapshot(scenario: str, locale: str, view: str) -> dict:
    now_local = _DEMO_NOW
    today = now_local.date()
    tomorrow = today + timedelta(days=1)
    day_after = today + timedelta(days=2)
    now_utc = now_local.astimezone(timezone.utc)
    now_iso = local_iso(now_local)
    today_ymd = today.isoformat()
    tomorrow_ymd = tomorrow.isoformat()

    meet_start = local_iso(now_local + timedelta(minutes=40))
    meet_end = local_iso(now_local + timedelta(minutes=85))
    kuliah_start = local_iso(
        datetime.combine(today, datetime.min.time().replace(hour=9, minute=0), TZ)
    )
    kuliah_end = local_iso(
        datetime.combine(today, datetime.min.time().replace(hour=10, minute=40), TZ)
    )
    gym_start = local_iso(
        datetime.combine(today, datetime.min.time().replace(hour=17, minute=30), TZ)
    )
    gym_end = local_iso(
        datetime.combine(today, datetime.min.time().replace(hour=18, minute=30), TZ)
    )
    workshop_start = local_iso(
        datetime.combine(tomorrow, datetime.min.time().replace(hour=14, minute=0), TZ)
    )
    workshop_end = local_iso(
        datetime.combine(tomorrow, datetime.min.time().replace(hour=15, minute=30), TZ)
    )

    weekday_code = WEEKDAY_CODES[today.weekday()]
    alt_code = WEEKDAY_CODES[(today + timedelta(days=2)).weekday()]
    recurring_rrule = f"FREQ=WEEKLY;BYDAY={weekday_code},{alt_code}"

    calendars = [
        {
            "id": "demo_cal_kuliah",
            "summary": "Kuliah",
            "description": "Jadwal perkuliahan, lab, dan asistensi / Class schedule & labs",
            "timeZone": "Europe/Kyiv",
            "colorId": "16",
            "backgroundColor": "#4986E7",
            "foregroundColor": "#FFFFFF",
            "accessRole": "owner",
            "isPrimary": True,
            "isSelected": True,
            "defaultReminders": [
                {"method": "popup", "minutes": 30},
                {"method": "popup", "minutes": 10},
            ],
            "allDayDefaultReminders": [{"method": "popup", "minutes": 540}],
            "provenance": "demo",
            "hasSyncToken": False,
            "updatedAt": now_iso,
        },
        {
            "id": "demo_cal_event",
            "summary": "Event",
            "description": "Seminar, webinar, dan acara komunitas / Events & workshops",
            "timeZone": "Europe/Kyiv",
            "colorId": "4",
            "backgroundColor": "#FA573C",
            "foregroundColor": "#FFFFFF",
            "accessRole": "owner",
            "isPrimary": False,
            "isSelected": True,
            "defaultReminders": [
                {"method": "popup", "minutes": 1440},
                {"method": "popup", "minutes": 120},
                {"method": "popup", "minutes": 15},
            ],
            "allDayDefaultReminders": [{"method": "popup", "minutes": 900}],
            "provenance": "demo",
            "hasSyncToken": False,
            "updatedAt": now_iso,
        },
        {
            "id": "demo_cal_pribadi",
            "summary": "Pribadi",
            "description": "Agenda pribadi dan olahraga / Personal & fitness",
            "timeZone": "Europe/Kyiv",
            "colorId": "8",
            "backgroundColor": "#16A765",
            "foregroundColor": "#FFFFFF",
            "accessRole": "owner",
            "isPrimary": False,
            "isSelected": True,
            "defaultReminders": [{"method": "popup", "minutes": 15}],
            "allDayDefaultReminders": [],
            "provenance": "demo",
            "hasSyncToken": False,
            "updatedAt": now_iso,
        },
        {
            "id": "demo_cal_libur",
            "summary": "Hari Libur",
            "description": "Hari libur nasional (hening) / National holidays (silent)",
            "timeZone": "Europe/Kyiv",
            "colorId": "7",
            "backgroundColor": "#42D692",
            "foregroundColor": "#1D1D1D",
            "accessRole": "reader",
            "isPrimary": False,
            "isSelected": True,
            "defaultReminders": [],
            "allDayDefaultReminders": [],
            "provenance": "demo",
            "hasSyncToken": False,
            "updatedAt": now_iso,
        },
    ]

    def ev(
        event_id: str,
        cal_id: str,
        summary: str,
        description: str,
        location: str,
        start: str,
        end: str,
        color_hex: str,
        *,
        color_id: str | None = None,
        all_day: bool = False,
        rrule: str | None = None,
        meeting_url: str | None = None,
        meeting_provider: str | None = None,
        self_rsvp: str = "accepted",
        organizer: bool = True,
        attendees: list | None = None,
        reminders: list | None = None,
        use_default: bool = True,
    ):
        inst_key = f"{event_id}::{start}"
        effective = reminders or (
            [{"method": "popup", "minutes": 10}] if meeting_url else []
        )
        return {
            "instanceKey": inst_key,
            "eventId": event_id,
            "masterEventId": None,
            "calendarId": cal_id,
            "summary": summary,
            "description": description,
            "location": location,
            "startAt": start,
            "endAt": end,
            "startTz": "Europe/Kyiv",
            "endTz": "Europe/Kyiv",
            "isAllDay": all_day,
            "colorId": color_id,
            "effectiveColorHex": color_hex,
            "status": "confirmed",
            "visibility": "default",
            "transparency": "opaque",
            "rrule": rrule,
            "isRecurring": bool(rrule),
            "isException": False,
            "originalStartTime": None,
            "useDefaultReminders": use_default,
            "remindersOverrides": [],
            "effectiveReminders": effective,
            "organizerEmail": "anda@example.com" if organizer else None,
            "organizerDisplayName": "Anda" if organizer else None,
            "isOrganizer": organizer,
            "guestsCanModify": False,
            "canEditSchedule": organizer,
            "selfRsvp": self_rsvp,
            "attendees": attendees or [],
            "meetingUrl": meeting_url,
            "meetingProvider": meeting_provider,
            "pendingMeet": False,
            "pendingSendUpdates": None,
            "provenance": "demo",
            "updatedAt": now_iso,
        }

    attendees_meet = [
        {
            "email": "anda@example.com",
            "displayName": "Anda",
            "responseStatus": "accepted",
            "organizer": True,
            "isSelf": True,
            "optional": False,
        },
        {
            "email": "rekan.tim@example.com",
            "displayName": "Rekan Tim",
            "responseStatus": "accepted",
            "organizer": False,
            "isSelf": False,
            "optional": False,
        },
    ]
    events = [
        ev(
            "demo_evt_meet_sync",
            "demo_cal_kuliah",
            "Sync Proyek & Review UI",
            "Diskusi progres mingguan & widget fallback.\nJoin: https://meet.google.com/demo-gcal-sync",
            "Google Meet",
            meet_start,
            meet_end,
            "#039BE5",
            color_id="7",
            meeting_url="https://meet.google.com/demo-gcal-sync",
            meeting_provider="meet",
            attendees=attendees_meet,
        ),
        ev(
            "demo_evt_kuliah_algo",
            "demo_cal_kuliah",
            "Kuliah Algoritma & Struktur Data",
            "Materi graf, pohon seimbang, dan pemrograman dinamis.",
            "Gedung Labtek V · R. 302",
            kuliah_start,
            kuliah_end,
            "#4986E7",
            rrule=recurring_rrule,
        ),
        ev(
            "demo_evt_workshop",
            "demo_cal_event",
            "Tech Talk & System Design Meetup",
            "Sesi berbagi arsitektur desktop hemat RAM.\nLink: https://zoom.us/j/9876543210",
            "Zoom Webinar",
            workshop_start,
            workshop_end,
            "#FA573C",
            meeting_url="https://zoom.us/j/9876543210",
            meeting_provider="zoom",
        ),
        ev(
            "demo_evt_pribadi_gym",
            "demo_cal_pribadi",
            "Olahraga Sore / Gym",
            "Latihan kardio & peregangan 45 menit.",
            "Fitness Center",
            gym_start,
            gym_end,
            "#16A765",
        ),
        ev(
            "demo_evt_libur_allday",
            "demo_cal_libur",
            "Hari Libur Nasional (Contoh Hening)",
            "Contoh acara sepanjang hari tanpa notifikasi pengingat.",
            "",
            day_after.isoformat(),
            (day_after + timedelta(days=1)).isoformat(),
            "#42D692",
            all_day=True,
            use_default=False,
        ),
    ]

    task_lists = [
        {
            "id": "demo_tl_default",
            "title": "Tugas Saya",
            "isDefault": True,
            "provenance": "demo",
            "updatedAt": now_iso,
        }
    ]
    tasks = [
        {
            "id": "demo_task_algo",
            "taskListId": "demo_tl_default",
            "title": "Kumpulkan tugas Algoritma Graf",
            "notes": "Upload laporan PDF sebelum pukul 23:59.",
            "dueDate": today_ymd,
            "status": "needsAction",
            "completedAt": None,
            "position": "0001",
            "parentTaskId": None,
            "provenance": "demo",
            "updatedAt": now_iso,
        },
        {
            "id": "demo_task_slides",
            "taskListId": "demo_tl_default",
            "title": "Susun slide demo rilis",
            "notes": "Tambahkan sorotan utama dan langkah verifikasi.",
            "dueDate": tomorrow_ymd,
            "status": "needsAction",
            "completedAt": None,
            "position": "0002",
            "parentTaskId": None,
            "provenance": "demo",
            "updatedAt": now_iso,
        },
        {
            "id": "demo_task_done",
            "taskListId": "demo_tl_default",
            "title": "Uji jendela pengaturan",
            "notes": "",
            "dueDate": today_ymd,
            "status": "completed",
            "completedAt": now_iso,
            "position": "0003",
            "parentTaskId": None,
            "provenance": "demo",
            "updatedAt": now_iso,
        },
    ]

    templates = [
        {
            "id": "demo_tpl_sync",
            "name": "Meeting sync",
            "title": "Sync Proyek & Review UI",
            "description": "Diskusi progres mingguan",
            "location": "Google Meet",
            "durationMinutes": 45,
            "colorId": "7",
            "calendarId": "demo_cal_kuliah",
            "recurrence": None,
            "remindersJson": '{"reminders":[{"method":"popup","minutes":10}]}',
            "createdAt": now_iso,
        }
    ]

    settings = {
        "headerTitle": None,
        "proxyUrl": "",
        "obsidianEnabled": scenario in ("obsidian", "settingsobsidian"),
        "obsidianVaultPath": "/home/demo/Vault" if scenario in ("obsidian", "settingsobsidian") else "",
        "obsidianNoteFolder": "Daily" if scenario in ("obsidian", "settingsobsidian") else "",
        "language": locale,
        "theme": "light",
        "density": "comfortable",
        "animationMode": "off",
        "defaultView": view,
        "weekStartsOn": 1,
        "timeFormat": "24h",
        "quickAddShortcut": "Ctrl+Alt+N",
        "autostart": True,
        "snoozeMinutes": 5,
        "dailyTasksReminderEnabled": True,
        "dailyTasksReminderTime": "08:00",
        "taskbarWidgetEnabled": True,
        "taskbarPlacement": "auto",
        "showTasksInAllDay": True,
        "leftSidebarOpen": True,
        "rightSidebarOpen": False,
        "logWindow": scenario == "logwindow",
    }

    conflicts = []
    sync_issues = []
    sync_log_lines = []
    if scenario in ("logwindow", "settingsobsidian"):
        conflicts = [
            {
                "id": "conflict_demo_1",
                "entityType": "event",
                "entityId": "demo_evt_meet_sync",
                "summary": "Sync Proyek & Review UI",
                "localSnapshotJson": json.dumps(
                    {"summary": "Sync lokal", "location": "Google Meet"}
                ),
                "remoteSnapshotJson": json.dumps(
                    {"summary": "Sync dari Google", "location": "Google Meet"}
                ),
                "reason": "Perubahan lokal dan Google bersamaan",
                "status": "open",
                "createdAt": f"{today_ymd}T06:15:00Z",
                "expiresAt": f"{day_after.isoformat()}T06:15:00Z",
            }
        ]
        sync_issues = [
            {
                "scope": "calendar",
                "targetId": "demo_cal_kuliah",
                "message": "HTTP 410 Gone — jadwal resinkronisasi penuh",
                "firstSeen": f"{today_ymd}T06:10:00Z",
                "lastSeen": f"{today_ymd}T06:12:00Z",
            }
        ]
        sync_log_lines = [
            {
                "loggedAt": f"{today_ymd}T06:10:00Z",
                "line": "pull demo_cal_kuliah: syncToken kedaluwarsa (410 Gone), resync penuh",
            },
            {
                "loggedAt": f"{today_ymd}T06:11:00Z",
                "line": "pull demo_cal_event: 2 acara diperbarui",
            },
            {
                "loggedAt": f"{today_ymd}T06:12:00Z",
                "line": "flush_queue: 2 perubahan tertunda dikirim",
            },
        ]

    obsidian_status = {
        "enabled": scenario in ("obsidian", "settingsobsidian"),
        "vaultError": None,
        "snapshot": None,
    }
    if scenario in ("obsidian", "settingsobsidian"):
        obsidian_status["snapshot"] = {
            "events": [
                {
                    "date": today_ymd,
                    "title": "Weekly review note",
                    "start": "16:00",
                    "source": "Projects/Weekly Review.md",
                },
                {
                    "date": tomorrow_ymd,
                    "title": "Release checklist",
                    "start": "10:00",
                    "source": "Projects/Release.md",
                },
            ],
            "tasks": [
                {
                    "title": "Prepare release notes",
                    "done": False,
                    "due": tomorrow_ymd,
                    "source": "Projects/Release.md",
                },
                {
                    "title": "Review vault links",
                    "done": False,
                    "due": today_ymd,
                    "source": "Projects/Weekly Review.md",
                },
            ],
            "dailyNote": {
                "date": today_ymd,
                "source": f"Daily/{today_ymd}.md",
                "lines": [
                    {"kind": "heading", "text": "Daily plan", "level": 2, "done": None},
                    {
                        "kind": "task",
                        "text": "Review release checklist",
                        "level": None,
                        "done": False,
                    },
                    {"kind": "bullet", "text": "Keep vault read-only", "level": None, "done": None},
                ],
            },
            "dailyNotesScanned": 1,
        }

    pending_focus = None
    if scenario == "detailjoin":
        pending_focus = {
            "eventId": "demo_evt_meet_sync",
            "instanceStart": meet_start,
            "action": "open",
        }
    elif scenario == "reminderpopover":
        pending_focus = {
            "eventId": "demo_evt_meet_sync",
            "instanceStart": meet_start,
            "action": "open",
        }

    sync = {
        "state": "idle",
        "lastSyncedAt": local_iso(now_utc).replace("T", " ").rstrip("Z")
        if scenario != "logwindow"
        else f"{today_ymd} 06:12",
        "pendingQueueCount": 2 if conflicts else 0,
        "openConflictsCount": len(conflicts),
        "lastError": None,
    }

    bootstrap = {
        "settings": settings,
        "calendars": calendars,
        "taskLists": task_lists,
        "oauth": {
            "state": "disconnected",
            "accountEmail": None,
            "accountName": None,
            "hasClientCredentials": False,
            "clientIdPreview": None,
            "lastError": None,
        },
        "sync": sync,
        "taskbarHost": {
            "mode": "docked",
            "width": 250.0,
            "height": 44.0,
            "dpi": 96,
            "reason": None,
        },
        "pendingMigration": None,
        "pendingFocus": pending_focus,
        "isDemoMode": True,
        "localTimeZone": "Europe/Kyiv",
    }

    state = {
        "settings": settings,
        "events": events,
        "tasks": tasks,
        "taskLists": task_lists,
        "conflicts": conflicts,
        "syncIssues": sync_issues,
        "syncLogLines": sync_log_lines,
        "obsidian": obsidian_status,
        "busyRanges": [],
        "templates": templates,
        "savedSearches": [],
        "sync": sync,
        "taskbarHost": bootstrap["taskbarHost"],
    }
    return {"bootstrap": bootstrap, "state": state}


MOCK_SCRIPT_SUFFIX = r"""
(() => {
  const BOOT = __BOOT_JSON__;
  const STATE = __STATE_JSON__;
  const LABEL = __PAGE_LABEL__;
  const FIXED_NOW = __FIXED_NOW__;
  Date.now = () => FIXED_NOW;
  let callbackSeq = 1;
  const callbacks = {};
  const clone = (value) => JSON.parse(JSON.stringify(value));

  window.__TAURI_INTERNALS__ = {
    metadata: {
      currentWindow: { label: LABEL },
      currentWebview: { label: LABEL },
      windows: [{ label: LABEL }],
      webviews: [{ label: LABEL }],
    },
    callbacks,
    transformCallback(callback, once = false) {
      const id = callbackSeq++;
      callbacks[id] = callback;
      return id;
    },
    unregisterCallback(id) {
      delete callbacks[id];
    },
    convertFileSrc(filePath) {
      return filePath;
    },
    invoke: async (cmd, args = {}) => {
      switch (cmd) {
        case 'plugin:event|listen':
          return callbackSeq++;
        case 'plugin:event|unlisten':
          return null;
        case 'plugin:webview|listen_event':
          return callbackSeq++;
        case 'get_bootstrap_state':
          return clone(BOOT);
        case 'query_event_instances':
          return clone(STATE.events);
        case 'list_tasks':
          return clone(STATE.tasks);
        case 'list_task_lists':
          return clone(STATE.taskLists);
        case 'list_conflicts':
          return clone(
            STATE.conflicts.filter(
              (conflict) => args.includeResolved || conflict.status === 'open'
            )
          );
        case 'list_sync_issues':
          return clone(STATE.syncIssues);
        case 'list_sync_log_lines':
          return clone(STATE.syncLogLines);
        case 'obsidian_status':
        case 'obsidian_rescan':
          return clone(STATE.obsidian);
        case 'get_busy_ranges':
          return clone(STATE.busyRanges);
        case 'get_settings':
          return clone(STATE.settings);
        case 'update_settings':
          Object.assign(STATE.settings, args.patch || {});
          return clone(STATE.settings);
        case 'list_event_templates':
          return clone(STATE.templates);
        case 'list_saved_searches':
          return clone(STATE.savedSearches);
        case 'get_sync_status':
          return clone(STATE.sync);
        case 'get_taskbar_host_status':
          return clone(STATE.taskbarHost);
        case 'default_backup_path':
          return 'C:\\Users\\gcalendar\\Backups\\gcalendar-backup.json';
        case 'export_backup':
          return { version: 5, tables: { events: 5, tasks: 3 } };
        case 'inspect_backup':
          return { version: 5, tables: { events: 5 }, unknownTables: 0, rowTotal: 5 };
        case 'restore_backup':
          return { version: 5, tables: { events: 5 }, skippedUnknownTables: 0 };
        case 'save_saved_search':
          return 'saved-demo';
        case 'save_event_template':
          return 'tpl-demo';
        case 'open_window':
        case 'close_current_window':
        case 'sync_now':
        case 'oauth_start':
        case 'oauth_status':
        case 'oauth_disconnect':
        case 'obsidian_rescan':
        case 'snooze_reminder':
        case 'test_toast_notification':
        case 'import_ics':
        case 'export_ics':
          return null;
        default:
          return null;
      }
    },
  };
})();
"""


def build_mock_script(snapshot: dict, page_label: str) -> str:
    fixed_now_ms = int(_DEMO_NOW.astimezone(timezone.utc).timestamp() * 1000)
    return MOCK_SCRIPT_SUFFIX.replace("__BOOT_JSON__", json.dumps(snapshot["bootstrap"])) \
        .replace("__STATE_JSON__", json.dumps(snapshot["state"])) \
        .replace("__PAGE_LABEL__", json.dumps(page_label)) \
        .replace("__FIXED_NOW__", str(fixed_now_ms))


class _QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format, *args):
        return


class _ThreadingServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True


def start_static_server() -> tuple[_ThreadingServer, str]:
    handler = functools.partial(_QuietHandler, directory=str(DIST_DIR))
    server = _ThreadingServer(("127.0.0.1", 0), handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    host, port = server.server_address[:2]
    return server, f"http://{host}:{port}"


def find_chrome_executable() -> str | None:
    override = os.environ.get("SCREENSHOT_CHROME")
    if override and Path(override).is_file():
        return override
    roots = [Path.home() / ".cache" / "ms-playwright"]
    env_root = os.environ.get("PLAYWRIGHT_BROWSERS_PATH")
    if env_root:
        roots.append(Path(env_root))
    roots.append(Path("/root/.cache/ms-playwright"))
    patterns = (
        "chromium_headless_shell-*/chrome-headless-shell-linux-*/chrome-headless-shell",
        "chromium_headless_shell-*/chrome-linux*/headless_shell",
        "chromium-*/chrome-linux*/chrome",
    )
    for root in roots:
        if not root.is_dir():
            continue
        for pattern in patterns:
            matches = sorted(root.glob(pattern))
            if matches:
                return str(matches[-1])
    return None


def validate_png(path: Path, expected_width: int, expected_height: int) -> tuple[bool, str]:
    if not path.is_file():
        return False, "file not written"
    data = path.read_bytes()
    if len(data) <= PNG_MIN_BYTES:
        return False, f"suspiciously small ({len(data)} bytes)"
    if not data.startswith(PNG_MAGIC):
        return False, "not a PNG"
    if len(data) < 24:
        return False, "truncated PNG header"
    width = int.from_bytes(data[16:20], "big")
    height = int.from_bytes(data[20:24], "big")
    if width != expected_width or height != expected_height:
        return False, f"dimensions {width}x{height} != {expected_width}x{expected_height}"
    return True, "ok"


def page_label_for(page_file: str) -> str:
    if page_file == "popover.html":
        return "popover"
    if page_file == "quickadd.html":
        return "quickadd"
    return "main"


def dispatch_calendar_menu(page) -> None:
    result = page.evaluate(
        """
        () => {
          const buttons = Array.from(document.querySelectorAll('button'));
          const target =
            buttons.find((b) =>
              (b.getAttribute('aria-label') || '').includes('Calendar options: Kuliah')
            ) ||
            buttons.find((b) => b.textContent.trim().startsWith('Kuliah'));
          if (!target) return false;
          target.dispatchEvent(
            new MouseEvent('contextmenu', {
              bubbles: true,
              cancelable: true,
              clientX: 220,
              clientY: 260,
              view: window,
            })
          );
          return true;
        }
        """
    )
    if not result:
        raise RuntimeError("calendar row button not found for context menu dispatch")


def capture_frame(browser, frame: Frame, out_path: Path, base_url: str) -> tuple[bool, str]:
    snapshot = demo_snapshot(frame.scenario, frame.locale, frame.view)
    label = page_label_for(frame.page)
    context = browser.new_context(
        viewport={"width": frame.width, "height": frame.height},
        device_scale_factor=1,
        color_scheme="light",
        locale="en-US",
        timezone_id="Europe/Kyiv",
    )
    context.add_init_script(build_mock_script(snapshot, label))
    page = context.new_page()
    try:
        page.goto(f"{base_url}/{frame.page}", wait_until="load", timeout=15000)
        page.wait_for_selector("header", timeout=15000)
        page.evaluate("async () => { await document.fonts.ready; }")

        if frame.scenario == "standard":
            page.wait_for_timeout(700)
        elif frame.scenario == "logwindow":
            page.wait_for_selector(
                'aside[aria-labelledby="sync-log-title"]', timeout=8000
            )
            page.wait_for_timeout(400)
        elif frame.scenario == "obsidian":
            page.wait_for_selector("[data-vault-card]", timeout=8000)
            page.wait_for_timeout(500)
        elif frame.scenario == "settingsobsidian":
            page.locator('button[aria-label="Settings"]').click(timeout=5000)
            page.wait_for_selector('aside[aria-label="Settings & Sync"]', timeout=6000)
            page.wait_for_timeout(400)
        elif frame.scenario == "calendarmenu":
            dispatch_calendar_menu(page)
            page.wait_for_selector("[data-calendar-context-menu]", timeout=6000)
            page.wait_for_timeout(300)
        elif frame.scenario == "detailjoin":
            page.wait_for_selector('aside[aria-label="Event Details"]', timeout=8000)
            page.wait_for_timeout(400)
        elif frame.scenario == "reminderpopover":
            page.wait_for_selector("text=From Notification", timeout=8000)
            page.wait_for_timeout(400)
        else:
            page.wait_for_timeout(500)

        out_path.parent.mkdir(parents=True, exist_ok=True)
        if out_path.exists():
            out_path.unlink()
        page.screenshot(path=str(out_path), type="png")
        ok, reason = validate_png(out_path, frame.width, frame.height)
        if ok:
            return True, f"ok {out_path.stat().st_size}"
        return False, reason
    except Exception as exc:
        return False, f"capture failed: {exc}"
    finally:
        page.close()
        context.close()


def print_row(name: str, result: tuple[bool, str]) -> None:
    ok, detail = result
    if ok:
        size = detail.split(" ", 1)[1] if detail.startswith("ok ") else "?"
        print(f"{name:<34} {size:>8}  ok")
    else:
        print(f"{name:<34} {'-':>8}  FAIL ({detail})")


def usage_error(message: str) -> int:
    print(f"screenshot_harness.py: {message}", file=sys.stderr)
    return 2


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(add_help=True)
    parser.add_argument("mode", choices=("all", "features", "one"))
    parser.add_argument("outdir", nargs="?", default=None)
    parser.add_argument("--view", choices=VIEWS)
    parser.add_argument("--locale", choices=LOCALES, default="en")
    parser.add_argument("--out")
    args = parser.parse_args(argv)

    if not (DIST_DIR / "index.html").is_file():
        return usage_error("dist/index.html not found — run `npm run build` first")

    try:
        from playwright.sync_api import sync_playwright
    except Exception as exc:
        return usage_error(f"Python playwright is not available: {exc}")

    frames: list[Frame]
    outdir: Path
    single_out: Path | None = None
    if args.mode == "all":
        frames = STANDARD_FRAMES
        outdir = Path(args.outdir) if args.outdir else REPO_ROOT / "docs"
    elif args.mode == "features":
        frames = FEATURE_FRAMES
        outdir = Path(args.outdir) if args.outdir else REPO_ROOT / "docs"
    else:
        if not args.view:
            return usage_error("one: --view is required")
        outdir = REPO_ROOT / "docs"
        if args.out:
            single_out = Path(args.out)
        elif args.outdir:
            single_out = Path(args.outdir)
        else:
            single_out = REPO_ROOT / "docs" / f"screenshot-{args.view}.png"
        if single_out.suffix != ".png":
            single_out = single_out.with_suffix(".png")
        frames = [
            Frame(
                single_out.name,
                "index.html",
                args.view,
                args.locale,
                1180,
                720,
            )
        ]

    chrome_path = find_chrome_executable()
    server, base_url = start_static_server()
    failed = 0
    total = 0
    print(f"capturing GM3 GUI frames from {base_url} ...", file=sys.stderr)
    try:
        with sync_playwright() as playwright:
            launch_args = ["--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage"]
            try:
                if chrome_path:
                    browser = playwright.chromium.launch(
                        headless=True,
                        executable_path=chrome_path,
                        args=launch_args,
                    )
                else:
                    browser = playwright.chromium.launch(headless=True, args=launch_args)
            except Exception as exc:
                server.shutdown()
                return usage_error(
                    f"could not launch headless Chromium ({exc}); install Playwright "
                    "Chromium or set SCREENSHOT_CHROME"
                )
            try:
                for frame in frames:
                    total += 1
                    out_path = single_out if single_out is not None else outdir / frame.filename
                    result = capture_frame(browser, frame, out_path, base_url)
                    print_row(frame.filename, result)
                    if not result[0]:
                        failed += 1
            finally:
                browser.close()
    finally:
        server.shutdown()

    print()
    if failed > 0:
        print(f"{total - failed}/{total} captures ok.", file=sys.stderr)
        return 1
    print(f"{total}/{total} captures ok.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
