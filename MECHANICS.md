# gcalendar — verified mechanics

Rebuild package: `gcalendar` (eframe binary `gcalendar.exe`, workspace crates `core`, `db`,
`google`, `sync`, `native`, `i18n` + Tauri v2 shell in `src-tauri`).
Credits: reference target `Tempora` — x86_64 PE, 10,767,360 bytes,
sha256 `280ad3266cfea42b59866245017f1db73e7d1e41fefa6b9611200a1dc67264ce`, entry `0x1406c8360`.
The reference is a Tauri v2 + WebView2 app (`Tauri App`, `__TAURI_BUNDLE_TYPE_VAR_NSS`,
`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`).

Values below were read out of the image (`.rdata` strings, raw bytes, instruction immediates).
`function` columns give the address in the same image. *estimated* = not present as a constant.

## Storage (evidence `ev_b8f2c717861a792a0a277e27af9ec86118337ed173aa84c76993cb516bc95813`, `ev_bcd5a260a7b2752961d179f1172560a8bff2b49b159dd35cf89a914b35ebc0de`)

The whole schema is one DDL blob starting at **`0x1409587f0`** (74 data references, e.g. from
`sub_1402c3d9c`, `sub_140380724`, `sub_1402c04fd`), preceded by the two reminder error strings and
the 19-byte `PRAGMA user_version`. It defines **9 tables + 2 FTS5 tables + 6 triggers**:

| # | Object | Notes read from the DDL |
|---|---|---|
| 1 | `calendars` | `background_color` DEFAULT `'#1A73E8'`, `foreground_color` DEFAULT `'#FFFFFF'`, `access_role` IN (`owner`,`writer`,`reader`,`freeBusyReader`) DEFAULT `owner`, `is_primary` DEFAULT 0, `is_selected` DEFAULT 1, `default_reminders_json`/`all_day_default_reminders_json` DEFAULT `'[]'`, `provenance` IN (`demo`,`local`,`google`); indexes on `provenance` and partial `is_selected` |
| 2 | `events` | `calendar_id` → `calendars(id)` ON DELETE CASCADE; `status` IN (`confirmed`,`tentative`,`cancelled`); `self_rsvp` IN (`needsAction`,`accepted`,`tentative`,`declined`); `pending_send_updates` IN (`all`,`externalOnly`,`none`); `visibility` DEFAULT `default`, `transparency` DEFAULT `opaque`, `start_tz`/`end_tz` DEFAULT `UTC`; partial indexes on (`calendar_id`,`start_at`), (`recurring_event_id`,`original_start_time`), `rrule IS NOT NULL`, `provenance` |
| 3 | `fired_reminders` | PK `(event_id, instance_start, reminder_minutes)`, plus `fired_at` — dedupe across restart/sleep |
| 4 | `snoozed_reminders` | `id` PK, `event_id`, `instance_start`, `fire_at`, `fired` DEFAULT 0, `created_at`; partial index `(fired, fire_at) WHERE fired = 0` |
| 5 | `task_lists` | `is_default` DEFAULT 0, `provenance` CHECK as above |
| 6 | `tasks` | `task_list_id` → `task_lists(id)` ON DELETE CASCADE; `status` IN (`needsAction`,`completed`); `position`, `due_date`, `parent_task_id`; partial indexes on (`task_list_id`,`status`) and `due_date` |
| 7 | `sync_queue` | `status` IN (`pending`,`in_flight`,`failed`,`blocked`) DEFAULT `pending`; `entity_type` IN (`calendar`,`event`,`task_list`,`task`); `action` IN (`create`,`update`,`patch`,`delete`,`rsvp`,`reparent_exception`); `txn_group_id` + `step_index`; `retry_count`, `retry_after`, `last_error`; indexes `(status, created_at, txn_group_id, step_index)`, `(txn_group_id, step_index)`, `(entity_type, entity_id)` |
| 8 | `sync_conflicts` | LWW pair `local_snapshot_json`/`remote_snapshot_json`, `reason`, `status` IN (`open`,`restored`,`dismissed`), `expires_at`; comment in the DDL: **30-day retention + 1-click restore**; index `(status, created_at DESC)` |
| 9 | `settings` | key/value JSON: `key` PK, `value_json`, `updated_at` |
| 10 | `events_fts` / `tasks_fts` | FTS5 external-content tables (`content='events'` / `content='tasks'`, `content_rowid='rowid'`, `tokenize='unicode61 remove_diacritics 2'`); `events_fts` indexes `summary, description, location`, `tasks_fts` indexes `title, notes`; `*_ai` / `*_ad` / `*_au` triggers maintain them |

Opening the store executes one PRAGMA batch (`.rdata` at `0x14095b070`):
`PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;`
The schema version is read with `PRAGMA user_version` (string at `0x140958835`, used by
`sub_140518c28` and the repo functions above); the numeric value is not written as an immediate.

App settings are a single JSON row keyed **`app_settings`** (12-byte key at `0x14095321c`), read by
`sub_1402b6b04` and written by `sub_1402c229c` / serializer `sub_1402c264e`
(evidence `ev_689871bab869bdb2484fe2db0c24c65c8b206e3c843c19679a0670adec6e4a9a`).

| Value | Number | Unit | Source / address |
|---|---|---|---|
| Tables in the reference schema | 9 | tables | DDL blob `0x1409587f0` |
| FTS5 virtual tables | 2 | tables | `events_fts`, `tasks_fts` |
| FTS sync triggers | 6 | triggers | `events_ai/ad/au`, `tasks_ai/ad/au` |
| `busy_timeout` | 5000 | ms | PRAGMA batch `0x14095b0e5` |
| Conflict retention | 30 | days | DDL comment "30-day retention"; `CONFLICT_TTL_DAYS` |
| `snoozeMinutes` default | 5 | minutes | `sub_1402b8d29` (`mov *(uint32_t*)(rsi+0x48), 5`) |
| `dailyTasksReminderTime` default | `08:30` | local | `sub_1402b8d29` |
| `quickAddShortcut` default | `Ctrl+Alt+N` | combo | `sub_1402b8d29` |
| Quick-add timed length | 30 | minutes | shell `submit_quick_add` (start + 30 min) |

## Limits (evidence `ev_de99460ebb36d13ca2a2a66bc1d23f5da72a788e65521da3440254fe68b3398d`, `ev_bcd5a260a7b2752961d179f1172560a8bff2b49b159dd35cf89a914b35ebc0de`)

| Value | Number | Unit | Source / address |
|---|---|---|---|
| Max reminders per event | 5 | items | `sub_1403ed87c`: `cmp r8, 5` then "Max 5 reminders allowed" (len `0x17`) |
| Max reminder offset | 40320 | minutes (4 weeks) | `sub_1403ed87c`, "Max reminder offset is 40320 minutes (4 weeks)" (len `0x2e`) |
| Occurrence expansion cap | 1000 | instances | `gcalendar_core::recurrence::OCCURRENCE_LIMIT` |
| Drag/resize snap | 15 | minutes | `gcalendar_core::policy::snap_minutes` |
| Calendar colour palette | 6 | hex constants | `.rdata` `0x140958549…`: `#3F51B5 #616161 #039BE5 #F4511E #F6BF26 #1A73E8`; the rebuild keeps the Google API `color_id` slots 1..=11 as `ui::GOOGLE_PALETTE` (11 colours, Tomato … Graphite) |

## Sync (evidence `ev_1c0c99d73456c0918cf6679e40530a30268a7ea91cd91b6a7d140f3d347f46f9`, `ev_e335ea738f273229730845ecbdb6c499678e859e7224ef40e7b72972f5f64e6b`, `ev_005389480240f36a6cbad35371980f55a92afb75a237ec8d72f13156d5f3094b`, `ev_6e01f70976630a9feedbc9e8976da1d4bd9726daee9f8fb48d459758905fcccc`)

| Value | Number | Unit | Source / address |
|---|---|---|---|
| Retry backoff ladder | 10, 30, 120, 600, 1800 | seconds | u64[5] at `0x1409321e0`; only data xref `0x140420fc2` in `sub_14041c815`, index `min(attempt, 4)` (`0x140420fb7`–`0x140420fc9`) |
| `maxResults` (events) | 250 | items | `sub_14042de88` @`0x14042e16d`, string "250" at `0x14093234b` |
| `maxResults` (calendar list) | 250 | items | `sub_1403c8139` @`0x1403c8304` (same "250" string) |
| `singleEvents` | `false` | flag | `sub_14042de88` @`0x14042e0e1` |
| Paging / cursor keys | `pageToken`, `nextPageToken`, `syncToken`, `nextSyncToken` | json | `0x140931951`, `0x14092865a`, `0x1409268b7`, `0x140928667`; list-response deserializer `sub_14042fcc0` |
| Record deserializer | 18 fields | — | `sub_140453ec2` (`id`,`summary`,`description`,`timeZone`,`colorId`,`backgroundColor`,`foregroundColor`,`accessRole`,`isPrimary`,`isSelected`,`defaultReminders`,`allDayDefaultReminders`,`provenance`,`hasSyncToken`,`updatedAt`,`syncToken`,`etag`,`deletedAt`), 1 caller `sub_140423c6b`; entity dispatch `sub_140433ce5` |
| 429 handling | `retry-after` wins over the ladder | header | `0x14090097b` (`sub_1400716a2`, `sub_14007d2cf`); `next_delay` in `gcalendar-sync` |
| 410 handling | clear cursor, full resync | — | "Gone (410): " at `0x14095e11a` |
| Timestamp format | `%Y-%m-%dT%H:%M:%S%.3fZ` | — | `0x14095b0f9` |
| iCal formats | `%Y%m%d`, `%Y%m%dT%H%M%SZ`, `DTSTART:`, `RRULE:` | — | DDL/palette block around `0x1409584e0` |
| Endpoints | `https://www.googleapis.com/calendar/v3`, `https://tasks.googleapis.com/tasks/v1`, `https://oauth2.googleapis.com/token`, `https://oauth2.googleapis.com/revoke` | urls | `.rdata` near `sub_140418da7`; `gcalendar_google::client` (`CALENDAR_BASE`/`TASKS_BASE`/`TOKEN_URL`/`REVOKE_URL`) |
| Keyring service | `com.tempora.desktop` | id | `0x14092e99f`, 5 refs (`sub_1403af820`, `sub_1403b95c9`, `sub_1403bba92`, `sub_1403bbbc4`, `sub_1404864d2`); this build uses `com.gcalendar.desktop` |
| Keyring key | `account:<id>/oauth_tokens` | pattern | `gcalendar_native::keyring_token_key`; per-account namespace, tokens never in SQLite |
| Poll interval | 180 | seconds | *estimated* — no matching immediate/data constant found; from spec §5.6 |
| Pull throttle | 15 | seconds | *estimated* — same; `PULL_THROTTLE_SECS` |
| Snooze ladder | 1, 5, 10, 30 | minutes | `gcalendar_native::SNOOZE_STEPS`, repeatable per dedupe key |

## Views / shell

| Value | Number | Unit | Source / address |
|---|---|---|---|
| `defaultView` values | `day`, `week`, `month`, `agenda` | enum | `0x140926d5b…0x140926d64`, parsed in `sub_1402c264e` |
| `theme` values | `system`, `light`, `dark` | enum | `.rdata` block at `0x140926c80` |
| `density` values | `comfortable`, `compact` | enum | same block |
| `animationMode` values | `full`, `minimal`, `off` | enum | same block |
| `taskbarPlacement` values | `auto`, `left_edge`, `before_notification_area`, `before_start_button` | enum | same block |
| First rendered hour | 06:00 | local | *estimated* (`ui::FIRST_HOUR` = 6; grid window spans 06:00–23:00) |
| Last rendered hour | 22:00 | local | *estimated* (`ui::LAST_HOUR` = 22; the last row covers 22:00–23:00) |
| Hour row height | 42 | px | *estimated* |
| Month cell entries | 3 | entries | `month_view`: `take(3)` then a `+N` overflow line |
| Agenda span | 21 | days | `GCalendarApp::agenda_days` default |
| Window inner size | 1180×720 | px | `ViewportBuilder::with_inner_size` |
| Window minimum | 900×560 | px | `ViewportBuilder::with_min_inner_size` |
| Quick Add length snap | 30 | minutes | `submit_quick_add`: `snap(30)` on the start time |
| Screenshot frames | 120 | frames | `SCREENSHOT_FRAMES` (rebuild only) |
| Launch locales | en, ru, uk | tags | `gcalendar_i18n::LAUNCH_LOCALES` |
| Registry locales | en, ru, uk, de | tags | `gcalendar_i18n::SUPPORTED_LOCALES`; `de` is a **complete** catalog (verified against en by `de_is_complete_against_en`); the `ui_locale` setting is normalised through `gcalendar_i18n::resolve_locale` |

## CLI (rebuild only)

| Value | Number | Unit | Source / behaviour |
|---|---|---|---|
| `--screenshot <path.png>` | — | flag | renders the demo snapshot from an in-memory store; missing/empty path exits with code 2 |
| `--view` values | `month`, `week`, `day`, `agenda` | enum | invalid value exits with code 2 |
| `--locale` values | `en`, `ru`, `uk`, `de` | tags | overrides the stored `ui_locale` for the run |
| `--data-dir <dir>` | — | flag | overrides the storage-location chooser; `GCAL_DATA_DIR` does the same from the environment |
| Storage pointer file | `%APPDATA%\gcalendar\location.json` | path | written by the first-run chooser (`src/storage.rs`) |

## Schema version in this rebuild

`gcalendar_db::CURRENT_SCHEMA_VERSION = 3`, stored as `settings('_schema_version','3')`. V1 is the
reference shape above (account-agnostic); V2 adds `accounts` plus `account_id` / `external_id` /
`source_key` on every Google entity, and opens a V1 file in place with a count-checked backfill.
The extra `accounts` table is an intentional difference from the target (spec §5.4/§5.5). V3 adds
the `calendars_fts` FTS5 external-content table (+ its `cal_ai` / `cal_ad` / `cal_au` triggers) so
calendar names are searchable through the unified `search_all` query; the V2→V3 migration
recreates the missing FTS table, reinstalls all FTS triggers and rebuilds every FTS index.

## Boot/wake catch-up scheduler (pure, `crates/native/src/scheduler.rs`)

| Value | Number | Unit | Source / behaviour |
|---|---|---|---|
| Sleep-drift threshold | 45 | s | `gcalendar_native::scheduler::SLEEP_DRIFT_SECS`: drift = wall elapsed − monotonic elapsed (negative → 0, i.e. a backwards monotonic epoch counts as sleep); **strictly greater than** 45 s ⇒ sleep/catch-up tick, exactly 45 s ⇒ normal tick |
| Drop window (shell default) | 10 | minutes | `CatchUpInput::drop_after_mins`; a row more than `drop_after_mins` past its `due_at` (strict) is discarded as `MissedBeyondDrop` — the boundary itself still fires |
| Per-row filter order | — | — | `AlreadyFired` → `MissedBeyondDrop` → not-yet-due (fires on neither) → `Stale` (catch-up pass only: `due_at < today_start_utc`, where `today_start_utc` is the local midnight resolved by the shell — the module does no tz math) |
| Normal tick | — | — | no dedup, input order preserved; late-but-in-window rows fire late (the same-day rule is a catch-up-only concept) |
| Catch-up dedup | — | — | per event: the surviving row with the **largest** `offset_mins` fires; the rest are `MultiOffsetDedup`; ties go to the first `dedupe_key` in lexicographic order; dedup applies only to rows that survive the fired/missed/stale filters |
| Dedupe key format | — | — | `dedupe_key_for(event_id, offset_mins, day)` = `{event_id}\|{offset_mins}\|{day:%F}` (e.g. `eventX\|10\|2026-12-15`; negative offsets format as `-5`) |

## NL quick-add parser (pure, `crates/core/src/nlp.rs`)

| Value | Number | Unit | Source / behaviour |
|---|---|---|---|
| Default event duration for a parsed clock | 60 | minutes | `gcalendar_core::nlp::DEFAULT_EVENT_MINUTES`: a wall clock without an explicit `/duration` anchors `end = start + 60 min` (the plain, unparsed quick-add dialog keeps its own `now → now+snap(30)` default — the parser only acts when it parsed a time) |
| Confidence levels | 3 | — | **High** = explicit time range / all-day day word / clock + explicit duration; **Medium** = anything temporal that needs inference (default duration, or day/duration words without a wall clock, which leaves `start: None`); **Low** = no temporal parse at all (whole input stays the title; `start`/`end` stay `None`) |
| Locale strictness | — | — | day words, soft times, recurrence words and word-unit durations resolve **only in their own locale** (pinned both ways: `heute` is de-only, `завтра` ru-only, `сегодня` en-only…); structural syntax (clocks, ranges, `#tag`, `@loc`, letter units `m/min/h/hr`) is universal; locale tags normalise like i18n (`ru-UA` → ru, unknown → en) |
| Weekday resolution | — | — | a weekday name resolves to the next occurrence **including today**; `будни`/`будні`/workdays resolve to the next Mon–Fri day **strictly after** today |
| Receiving the parse | — | — | the quick-add receipt (en/ru/uk/de `nlp.receipt.*`/`nlp.recur.*` keys) shows the parsed when/repeats/calendar/location; **High/Medium** override the dialog's `(start, end, all_day)` on submit — typed text beats a dragged grid slot; **Low** leaves the existing dialog defaults untouched; `#calendar` hints match the account's calendars case-insensitively |

## Unresolved

1. Numeric value written through `PRAGMA user_version` (the image only reads it back as text).
2. Poll/throttle immediates (180 / 15) — see *estimated* rows above.
3. Taskbar band height and tray popover geometry (second WebView2 viewport).

## Evidence ids

* `ev_b8f2c717861a792a0a277e27af9ec86118337ed173aa84c76993cb516bc95813` — schema DDL blob
* `ev_bcd5a260a7b2752961d179f1172560a8bff2b49b159dd35cf89a914b35ebc0de` — reminder/PRAGMA string block
* `ev_de99460ebb36d13ca2a2a66bc1d23f5da72a788e65521da3440254fe68b3398d` — reminder validator `sub_1403ed87c`
* `ev_e335ea738f273229730845ecbdb6c499678e859e7224ef40e7b72972f5f64e6b` — backoff ladder bytes at `0x1409321e0`
* `ev_1c0c99d73456c0918cf6679e40530a30268a7ea91cd91b6a7d140f3d347f46f9` — ladder use site in `sub_14041c815`
* `ev_005389480240f36a6cbad35371980f55a92afb75a237ec8d72f13156d5f3094b` — pull query params in `sub_14042de88`
* `ev_689871bab869bdb2484fe2db0c24c65c8b206e3c843c19679a0670adec6e4a9a` — settings serializer `sub_1402c264e`
* `ev_6e01f70976630a9feedbc9e8976da1d4bd9726daee9f8fb48d459758905fcccc` — keyring service id
* `ev_62a32f31c8526c44e6c5255c3e083cf506eeec1e2c02565ad2eed0c39a9bb264` — syncToken / nextSyncToken
* `ev_15d85107c542e13f75f5241b9a9432f63525fc8e4169d9125de73a64c3a7f4e9` — pull response parsing
* `ev_53e35eaea4abfa87744eb8744b832f80e555748541b0ed166cf3b1ee3270b24d` — pull function dossier
* `ev_f8c7ea396dc8f5d5f286435ee97422b654fad1043d8e1d1f88fa76eda2e654a7` — keyring triage
* `ev_b2c3caa9a5d724dc22eb4fc5834d5935667d33adf0395a6ecadda038768a7df3` — first triage
