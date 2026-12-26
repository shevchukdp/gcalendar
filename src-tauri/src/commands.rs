//! Tauri command families (spec §6.1): accounts.*, calendars/events.*,
//! tasks.*, sync.*, settings/locale.*, native/quick-add. All commands
//! consume typed IPC; no direct Google/DB access from the frontend.

use std::sync::Mutex;

use serde_json::{Value, json};
use tauri::State;

use gcalendar_core::models::{Account, AccountStatus, Event};
use gcalendar_core::nlp::{Confidence, NlpParse, RecurFreq};
use gcalendar_db::{CURRENT_SCHEMA_VERSION, Db};
use gcalendar_google::auth::OAuthTokens;
use gcalendar_google::client::HttpGoogle;
use gcalendar_google::token_store;
use gcalendar_sync::SyncEngine;

pub const KEYRING_SERVICE: &str = "com.gcalendar.desktop";
pub const GOOGLE_CLIENT_ID: &str = "GCAL_CLIENT_ID";
pub const GOOGLE_CLIENT_SECRET: &str = "GCAL_CLIENT_SECRET";

pub struct AppState {
    pub db: Db,
    pub locale: String,
    /// Internal `login.keyring_failed` state flag: true when the last auth
    /// keyring write/read failed (tokens lost, user must sign in again). No
    /// UI contract change in 0.3.0 — `accounts_add` also returns `keyring_ok`.
    pub keyring_failed: bool,
}

impl AppState {
    pub fn new(db: Db) -> Self {
        let locale = db
            .setting("ui_locale")
            .ok()
            .flatten()
            .unwrap_or_else(|| "en".into());
        // First-launch-after-upgrade: migrate legacy plaintext token files
        // sitting next to the database into the OS keyring, then zeroize/remove
        // them (shared logic + tests in `gcalendar_google::token_store`).
        let mut keyring_failed = false;
        if let Some(dir) = db
            .path()
            .and_then(|p| std::path::Path::new(p).parent())
            .map(|p| p.to_path_buf())
        {
            let report =
                token_store::migrate_legacy_tokens_in_dirs(&token_store::KeyringBackend, &[dir]);
            if !report.files_removed.is_empty() {
                eprintln!(
                    "gcalendar: migrated {} legacy OAuth account(s) to the OS keyring",
                    report.migrated_accounts.len()
                );
            }
            if !report.is_clean() {
                eprintln!(
                    "gcalendar: legacy OAuth token migration incomplete ({} issue(s)); will retry next launch",
                    report.errors.len()
                );
            }
            keyring_failed = !report.failed_accounts.is_empty();
        }
        AppState { db, locale, keyring_failed }
    }

    pub fn locale(&self) -> String {
        self.locale.clone()
    }

    pub fn sync_now_blocking(&mut self) {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(self.sync_now_impl());
    }

    async fn sync_now_impl(&mut self) {
        let client = HttpGoogle::new();
        let (cid, sec) = client_creds();
        let accounts = self.db.list_accounts().unwrap_or_default();
        let engine = SyncEngine::new(&self.db, &client);
        // Tick-start maintenance (spec §5.6): sweep conflict rows past their
        // 30-day retention once per cycle, before any account is flushed or
        // pulled. This is the production caller of `Db::prune_conflicts` (which
        // previously had no production caller). Best-effort: a sweep failure
        // must not abort the cycle.
        if let Err(e) = engine.prune_expired_conflicts(chrono::Utc::now()) {
            eprintln!("gcalendar: conflict prune skipped this tick: {e}");
        }
        for a in accounts {
            if let Some(mut tokens) = load_tokens(&a.id) {
                // Proactive refresh (spec §5.5): if the token is expired (or
                // inside the 30 s margin) refresh it *before* any API call,
                // reusing the same grant the 401 path uses. Best-effort and
                // per-account: a transient grant failure keeps the old token and
                // lets the sync run (the reactive 401 path recovers); a *dead*
                // grant (invalid_grant) marks the account Reauth and stops its
                // work this pass, exactly like the 401 path.
                if engine.maybe_refresh(&a.id, &mut tokens, &cid, &sec).await.is_err() {
                    continue;
                }
                // Push first, then pull: pulling while local ops are pending
                // would manufacture a conflict for every locally edited entity
                // (the eframe shell flushes in the same order).
                let _ = engine.flush_outbox(&a.id, &mut tokens, &cid, &sec).await;
                let _ = engine.pull_account(&a.id, &mut tokens, &cid, &sec).await;
                let _ = save_tokens(&a.id, &tokens);
                let _ = self.db.conn().execute(
                    "UPDATE accounts SET status='connected', updated_at=?2 WHERE id=?1",
                    rusqlite::params![a.id, chrono::Utc::now().to_rfc3339()],
                );
            }
        }
    }
}

fn client_creds() -> (String, String) {
    (
        std::env::var("GOOGLE_CLIENT_ID").unwrap_or_else(|_| GOOGLE_CLIENT_ID.into()),
        std::env::var("GOOGLE_CLIENT_SECRET").unwrap_or_else(|_| GOOGLE_CLIENT_SECRET.into()),
    )
}

// ---------- keyring (namespaced per account, spec §5.5) ----------
// Storage IO lives in `gcalendar_google::token_store` (shared with the eframe
// shell and unit-tested against an in-memory backend); these wrappers keep the
// commands' `Option`-based fallback shape: a keyring failure means "no tokens"
// (prompt re-login), never a crash and never a plaintext fallback.

fn load_tokens(account_id: &str) -> Option<OAuthTokens> {
    token_store::load_tokens_from_keyring(account_id).ok().flatten()
}

fn save_tokens(account_id: &str, t: &OAuthTokens) -> Option<()> {
    token_store::save_tokens_to_keyring(account_id, t).ok()
}

fn delete_tokens(account_id: &str) {
    let _ = token_store::delete_tokens_from_keyring(account_id);
}

// ---------- accounts ----------

#[tauri::command]
pub fn accounts_list(state: State<'_, Mutex<AppState>>) -> Result<Vec<Account>, String> {
    let st = state.lock().map_err(err)?;
    accounts_json(&st.db)
}

/// `accounts_list` body; the model's serde shape *is* the IPC contract.
fn accounts_json(db: &Db) -> Result<Vec<Account>, String> {
    db.list_accounts().map_err(err)
}

/// `accounts_add` body: the model's serde shape (the same IPC contract
/// `accounts_list` emits, unchanged) plus `keyring_ok` — `false` when the
/// OAuth tokens could not be written to the OS keyring, i.e. the account row
/// exists but the tokens are lost and the account will need to sign in again.
fn account_json(account: &Account, keyring_ok: bool) -> Value {
    let mut v = serde_json::to_value(account).unwrap_or_default();
    if let Value::Object(map) = &mut v {
        map.insert("keyring_ok".into(), json!(keyring_ok));
    }
    v
}

#[tauri::command]
pub async fn accounts_add(
    state: State<'_, Mutex<AppState>>,
    client_id: String,
) -> Result<Value, String> {
    // 1) PKCE + state, 2) open authorize URL, 3) loopback capture, 4) exchange.
    // Snapshot the shell locale before the first await: the command future
    // must stay Send, and the guard cannot be held across the OAuth flow.
    let locale = {
        let st = state.lock().map_err(err)?;
        st.locale()
    };
    let pkce = gcalendar_google::auth::Pkce::new();
    let req_state = gcalendar_google::auth::make_state();
    // Ephemeral loopback port (RFC 8252 §7.3): bind 0, hand the number to
    // the authorize URL and the callback listener.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
        .ok_or_else(|| localize_error(&locale, "no free loopback port"))?;
    let url = gcalendar_google::auth::build_authorize_url(&client_id, port, &pkce, &req_state);
    if let Some(w) = app_open_url(&url) {
        let _ = w;
    }
    let r = tokio::task::spawn_blocking(move || {
        gcalendar_google::auth::wait_loopback(port, 120_000)
    })
    .await
    .map_err(|e| err(e))?
    .ok_or("no OAuth callback")?;
    // A rejection (`?error=...`) bounces back before any code is issued —
    // surface the fix steps instead of a bare "state mismatch".
    if let Some(e) = &r.error {
        return Err(if e == "access_denied" {
            tr_msg(&locale, "login.access_denied", &[])
        } else {
            tr_msg(&locale, "login.oauth_error", &[e.as_str()])
        });
    }
    let code = r.code.ok_or("no OAuth callback")?;
    if r.state.as_deref() != Some(req_state.as_str()) {
        return Err("state mismatch".into());
    }
    let (cid, sec) = client_creds();
    let tokens = exchange_code(&locale, &cid, &sec, &code, &pkce.verifier, port).await?;
    let (email, name) = fetch_userinfo(&locale, &tokens.access_token).await?;
    if email.is_empty() {
        return Err(localize_error(
            &locale,
            "userinfo: could not resolve the signed-in profile",
        ));
    }
    let now = chrono::Utc::now();
    let account = Account {
        // unified mint shared with the eframe shell (`acc-<epoch-nanos>`);
        // existing uuid-shaped rows stay valid — ids are opaque, and the
        // keyring key format (`account:<id>/oauth_tokens`) is unchanged.
        id: gcalendar_native::new_account_id(),
        provider: "google".into(),
        account_email: email,
        display_name: name,
        is_primary: {
            let st = state.lock().map_err(err)?;
            st.db.list_accounts().map(|v| v.is_empty()).unwrap_or(true)
        },
        status: AccountStatus::Connected,
        created_at: now,
        updated_at: now,
        revoked_at: None,
    };
    // The row is created even when the keyring write fails (the eframe shell
    // behaves the same), so the frontend needs to see the failure instead of
    // a silent "row created, tokens lost": `keyring_ok: false` lets the UI
    // push a re-sign-in. Success stays success either way — the account row
    // and profile are real; only the token store failed.
    let keyring_ok = save_tokens(&account.id, &tokens).is_some();
    let mut st = state.lock().map_err(err)?;
    st.keyring_failed = !keyring_ok;
    st.db.upsert_account(&account).map_err(err)?;
    Ok(account_json(&account, keyring_ok))
}

#[tauri::command]
pub fn accounts_remove(state: State<'_, Mutex<AppState>>, id: String) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    // FR-18: revoke the grant at Google before the credential goes away, so
    // the token cannot be used from another device after removal.
    if let Some(tokens) = load_tokens(&id) {
        if let Some(rt) = tokens.refresh_token.as_deref() {
            let rt = rt.to_string();
            std::thread::spawn(move || {
                let Ok(rt_run) = tokio::runtime::Builder::new_current_thread().enable_all().build()
                else {
                    return;
                };
                use gcalendar_google::client::GoogleApi;
                let _ = rt_run.block_on(HttpGoogle::new().revoke(&rt));
            });
        }
    }
    delete_tokens(&id);
    st.db.remove_account(&id).map_err(err)
}

#[tauri::command]
pub fn accounts_set_primary(state: State<'_, Mutex<AppState>>, id: String) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    st.db
        .conn()
        .execute(
            "UPDATE accounts SET is_primary = CASE WHEN id=?1 THEN 1 ELSE 0 END",
            rusqlite::params![id],
        )
        .map_err(err)?;
    Ok(())
}

// ---------- calendars / events ----------

#[tauri::command]
pub fn calendars_list(
    state: State<'_, Mutex<AppState>>,
    account_ids: Option<Vec<String>>,
) -> Result<Vec<Value>, String> {
    let st = state.lock().map_err(err)?;
    calendars_json(&st.db, account_ids)
}

/// `calendars_list` body. `timeZone` is the camelCase key the UI reads.
fn calendars_json(db: &Db, account_ids: Option<Vec<String>>) -> Result<Vec<Value>, String> {
    // empty filter means "all accounts" (spec §5.4 default_account_id is optional)
    let cals = match db.list_calendars(account_ids.as_deref()) {
        Ok(v) if !v.is_empty() => v,
        _ => db.list_calendars(None).map_err(err)?,
    };
    let mut out = Vec::with_capacity(cals.len());
    for c in &cals {
        // D16: Quick Add may only target calendars the account can write to.
        // The V2 schema stores the Google calendarList accessRole; expose it as
        // camelCase so the Svelte card can filter owner/writer calendars.
        let access_role = db
            .calendar_access_role(&c.id)
            .map_err(err)?
            .unwrap_or_else(|| "owner".into());
        out.push(json!({
            "id": c.id, "accountId": c.external_id, "account": c.account_id,
            "summary": c.summary, "timeZone": c.time_zone,
            // D33: the form-modal fields — description + 11-color palette slot.
            "description": c.description, "colorId": c.color_id,
            "primary": c.is_primary, "selected": c.is_selected,
            "accessRole": access_role
        }));
    }
    Ok(out)
}

// ---------- calendar form (D33) ----------

/// D33: create or update a calendar from the form modal. `id == None` creates
/// a local calendar (`cal-local-{n}`, next free number, under the primary —
/// else first — account, mirroring `import_ics`); `id == Some(..)` updates the
/// editable fields of an existing calendar in place, preserving its identity
/// (external id, provenance, primary/selection flags, access role). Returns
/// the calendar id.
///
/// No outbox op is enqueued: the sync engine's `exec_op` handles only
/// `event`/`task` entities and calendar fields never sync back to Google (the
/// only calendar write is `calendar_patch` for default reminders), so the
/// save is store-local by design.
#[tauri::command]
pub fn calendar_save(
    state: State<'_, Mutex<AppState>>,
    id: Option<String>,
    name: String,
    description: Option<String>,
    color_id: Option<u8>,
    time_zone: Option<String>,
) -> Result<String, String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    calendar_save_in(
        &st.db,
        &locale,
        id.as_deref(),
        &name,
        description.as_deref(),
        color_id,
        time_zone.as_deref(),
    )
}

/// The `calendar_save` body — testable without a Tauri runtime (mirrors the
/// `quick_add_in_locale` split).
fn calendar_save_in(
    db: &Db,
    locale: &str,
    id: Option<&str>,
    name: &str,
    description: Option<&str>,
    color_id: Option<u8>,
    time_zone: Option<&str>,
) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(localize_validation(locale, "summary is required"));
    }
    let description = trimmed_non_empty(description).map(str::to_string);
    let time_zone = trimmed_non_empty(time_zone).map(str::to_string);
    let cal = match trimmed_non_empty(id) {
        Some(id) => {
            // Update: load the stored row and edit it in place so the Google
            // identity, provenance and selection state survive the upsert.
            let existing = db
                .list_calendars(None)
                .map_err(err)?
                .into_iter()
                .find(|c| c.id == id)
                .ok_or_else(|| format!("calendar not found: {id}"))?;
            let mut cal = existing;
            cal.summary = name.to_string();
            cal.description = description;
            cal.color_id = color_id;
            cal.time_zone = time_zone;
            cal
        }
        None => {
            // Create: local provenance under the primary (else first) account.
            let accounts = db.list_accounts().map_err(err)?;
            let account = accounts
                .iter()
                .find(|a| a.is_primary)
                .or_else(|| accounts.first())
                .ok_or_else(|| "no account to create a calendar in".to_string())?;
            let taken: Vec<String> = db
                .list_calendars(None)
                .map_err(err)?
                .into_iter()
                .map(|c| c.id)
                .collect();
            // Review blocker: scan from 1 upward (shared pure helper), NOT
            // from `taken.len() + 1` — with [c1, cal-local-1] present the
            // free slot is cal-local-2, not cal-local-3.
            let new_id = gcalendar_core::models::next_local_calendar_id(&taken);
            gcalendar_core::models::Calendar {
                id: new_id,
                account_id: account.id.clone(),
                external_id: None,
                summary: name.to_string(),
                description,
                time_zone,
                color_id,
                is_primary: false,
                is_selected: true,
                provenance: gcalendar_core::models::Provenance::Local,
                sync_token: None,
                etag: None,
                deleted_at: None,
            }
        }
    };
    // Same validation entries as events_create — Calendar::validate mirrors
    // Event's rules (summary required, palette slot 1..=11 or custom colours 12+).
    for p in cal.validate() {
        return Err(localize_validation(locale, &p));
    }
    db.upsert_calendar(&cal).map_err(err)?;
    // D33 swatch pair: background = the chosen palette hex, foreground = the
    // 0.35-luminance WCAG pick. No color chosen → columns keep their values.
    if let Some(cid) = cal.color_id {
        // 0.11.0: custom colour slots (id 12+) — the `custom_colors`
        // settings row (a JSON array of hex strings, the same shape the UI
        // writes). Hoisted above the branch so a resolved `&str` borrow
        // outlives the swatch calls below (E0597).
        let customs = db
            .setting("custom_colors")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .map(|v| gcalendar_core::palette::sanitize_custom_colors(&v))
            .unwrap_or_default();
        let bg: &str = if (1..=11).contains(&cid) {
            gcalendar_core::palette::EVENT_HEXES[(cid - 1) as usize]
        } else {
            let idx = (cid as usize).saturating_sub(gcalendar_core::palette::FIRST_CUSTOM_ID as usize);
            customs
                .get(idx)
                .map(|s| s.as_str())
                .unwrap_or(gcalendar_core::palette::EVENT_HEXES[10])
        };
        let fg = gcalendar_core::palette::calendar_foreground(bg);
        db.set_calendar_colors(&cal.id, bg, fg).map_err(err)?;
    }
    Ok(cal.id)
}

#[tauri::command]
pub fn events_list(
    state: State<'_, Mutex<AppState>>,
    account_ids: Option<Vec<String>>,
    from: String,
    to: String,
) -> Result<Vec<Value>, String> {
    let st = state.lock().map_err(err)?;
    events_json(&st.db, account_ids, &from, &to)
}

/// `events_list` body: window-filtered rows in the emitted camelCase shape.
fn events_json(
    db: &Db,
    account_ids: Option<Vec<String>>,
    from: &str,
    to: &str,
) -> Result<Vec<Value>, String> {
    let f = parse_dt(from);
    let t = parse_dt(to);
    let evs = db.list_events(account_ids.as_deref(), f, t).map_err(err)?;
    Ok(evs
        .iter()
        .map(|e| {
            json!({
                "id": e.id, "account": e.account_id, "calendar": e.calendar_id,
                "summary": e.summary, "start": e.start.to_rfc3339(), "end": e.end.to_rfc3339(),
                "allDay": e.all_day, "location": e.location, "mapsUrl": e.maps_url(),
                "conferences": e.conferences.iter().map(|c| json!({"name": c.name, "uri": c.entry_point})).collect::<Vec<_>>(),
                "rrule": e.rrule
            })
        })
        .collect())
}

#[tauri::command]
pub fn events_create(
    state: State<'_, Mutex<AppState>>,
    account_id: String,
    calendar_id: String,
    payload: Value,
) -> Result<String, String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let e = event_from_json(&payload, &account_id, &calendar_id)?;
    for p in e.validate() {
        return Err(localize_validation(&locale, &p));
    }
    st.db.upsert_event(&e).map_err(err)?;
    st.db
        .enqueue(
            &account_id,
            "event",
            &e.id,
            "insert",
            &uuid_v4(),
            Some(&google_event_payload(&e)),
            None,
            0,
        )
        .map_err(err)?;
    Ok(e.id)
}

#[tauri::command]
pub fn events_update(
    state: State<'_, Mutex<AppState>>,
    account_id: String,
    payload: Value,
) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let id = payload
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| localize_error(&locale, "id required"))?;
    // Merge with the stored row first: a UI edit payload rarely echoes the
    // Google identity or attendee list, and those must survive an update.
    // An unknown id is an error (an update never fabricates a row), and an
    // event belonging to another account is invisible here (multi-account
    // isolation: commands are scoped by the `account_id` argument).
    let old = find_event_for(&st.db, id, &locale)?;
    if old.account_id != account_id {
        return Err("event does not belong to account".into());
    }
    let cal = payload
        .get("calendarId")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| old.calendar_id.clone());
    let mut e = event_from_json(&payload, &account_id, &cal)?;
    {
        let o = &old;
        if e.external_id.is_none() {
            e.external_id = o.external_id.clone();
        }
        if payload.get("etag").is_none() {
            e.etag = o.etag.clone();
        }
        if payload.get("recurringEventId").is_none() {
            e.recurring_event_id = o.recurring_event_id.clone();
        }
        if payload.get("originalStartTime").is_none() {
            e.original_start_time = o.original_start_time.clone();
        }
        if payload.get("attendees").is_none() {
            e.attendees = o.attendees.clone();
        }
        if payload.get("organizer").is_none() {
            e.organizer = o.organizer.clone();
        }
        if payload.get("description").is_none() {
            e.description = o.description.clone();
        }
        if payload.get("location").is_none() {
            e.location = o.location.clone();
        }
        if payload.get("rrule").is_none() {
            e.rrule = o.rrule.clone();
        }
        if payload.get("startTimeZone").is_none() {
            e.start_timezone = o.start_timezone.clone();
        }
        if payload.get("endTimeZone").is_none() {
            e.end_timezone = o.end_timezone.clone();
        }
        if payload.get("exdates").is_none() {
            e.exdates = o.exdates.clone();
        }
        if payload.get("rdates").is_none() {
            e.rdates = o.rdates.clone();
        }
        if payload.get("status").is_none() {
            e.status = o.status;
        }
        if payload.get("visibility").is_none() {
            e.visibility = o.visibility;
        }
        // A rename-only payload must not drop the schedule, reminders or the
        // conference link either: the window and those lists survive unless
        // the payload spells them out (an explicit `[]` still clears).
        if payload.get("start").is_none() {
            e.start = o.start;
        }
        if payload.get("end").is_none() {
            e.end = o.end;
        }
        if payload.get("allDay").is_none() {
            e.all_day = o.all_day;
        }
        if payload.get("reminders").is_none() {
            e.reminders = o.reminders.clone();
        }
        if payload.get("conferences").is_none() {
            e.conferences = o.conferences.clone();
        }
        if payload.get("colorId").is_none() {
            e.color_id = o.color_id;
        }
    }
    // Same gate as `events_create`: a merged row must stay valid before it is
    // stored or queued.
    for p in e.validate() {
        return Err(localize_validation(&locale, &p));
    }
    st.db.upsert_event(&e).map_err(err)?;
    st.db
        .enqueue(
            &account_id,
            "event",
            id,
            "update",
            &uuid_v4(),
            Some(&google_event_payload(&e)),
            None,
            0,
        )
        .map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn events_delete(
    state: State<'_, Mutex<AppState>>,
    account_id: String,
    id: String,
    external_id: Option<String>,
) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let now = chrono::Utc::now();
    // Scoped by account: a delete for account A must never touch account B's
    // rows, and an id that matches nothing here is an error, not a no-op.
    let n = st.db.conn().execute(
        "UPDATE events SET deleted_at=?2 WHERE id=?1 AND account_id=?3",
        rusqlite::params![id, now.to_rfc3339(), account_id],
    )
    .map_err(err)?;
    if n == 0 {
        return Err(localize_error(&locale, "event not found"));
    }
    st.db
        .enqueue(
            &account_id,
            "event",
            external_id.as_deref().unwrap_or(&id),
            "delete",
            &uuid_v4(),
            Some(r#"{"calendarId":"primary"}"#),
            None,
            0,
        )
        .map_err(err)?;
    Ok(())
}

/// Move between calendars — works within and across accounts (both are
/// local rows; Google move is queued per account, spec §6.1).
#[tauri::command]
pub fn events_move(
    state: State<'_, Mutex<AppState>>,
    id: String,
    target_calendar_id: String,
) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let e = find_event_for(&st.db, &id, &locale)?;
    let plan = gcalendar_core::models::transfer::move_plan(&e, &target_calendar_id);
    let moved = match plan {
        gcalendar_core::models::transfer::Plan::Moved(m) => m,
        gcalendar_core::models::transfer::Plan::Copied(_) => return Err("plan mismatch".into()),
    };
    st.db.upsert_event(&moved).map_err(err)?;
    st.db
        .enqueue(
            &e.account_id,
            "event",
            e.external_id.as_deref().unwrap_or(&e.id),
            "move",
            &uuid_v4(),
            Some(
                &json!({"calendarId": e.calendar_id, "destination": target_calendar_id})
                    .to_string(),
            ),
            None,
            0,
        )
        .map_err(err)?;
    Ok(())
}

/// Copy an event into another calendar (possibly another account).
#[tauri::command]
pub fn events_copy(
    state: State<'_, Mutex<AppState>>,
    id: String,
    target_calendar_id: String,
    target_account_id: String,
) -> Result<String, String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let e = find_event_for(&st.db, &id, &locale)?;
    let new_id = uuid_v4();
    let plan = gcalendar_core::models::transfer::copy_plan(&e, &target_calendar_id, new_id.clone());
    let copy = match plan {
        gcalendar_core::models::transfer::Plan::Copied(c) => c,
        gcalendar_core::models::transfer::Plan::Moved(_) => return Err("plan mismatch".into()),
    };
    let mut copy = copy;
    copy.account_id = target_account_id.clone();
    st.db.upsert_event(&copy).map_err(err)?;
    st.db
        .enqueue(
            &target_account_id,
            "event",
            &new_id,
            "insert",
            &uuid_v4(),
            Some(&google_event_payload(&copy)),
            None,
            0,
        )
        .map_err(err)?;
    Ok(new_id)
}

// ---------- tasks ----------

#[tauri::command]
pub fn task_lists_list(state: State<'_, Mutex<AppState>>) -> Result<Vec<Value>, String> {
    let st = state.lock().map_err(err)?;
    let mut st_rows = st
        .db
        .conn()
        .prepare("SELECT id, account_id, external_id, title FROM task_lists WHERE deleted_at IS NULL")
        .map_err(err)?;
    let rows = st_rows
        .query_map([], |r| {
            Ok(json!({"id": r.get::<_, String>(0)?, "account": r.get::<_, String>(1)?,
                      "externalId": r.get::<_, Option<String>>(2)?, "title": r.get::<_, String>(3)?}))
        })
        .map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}

#[tauri::command]
pub fn tasks_list(state: State<'_, Mutex<AppState>>, task_list_id: String) -> Result<Vec<Value>, String> {
    let st = state.lock().map_err(err)?;
    let tasks = st.db.list_tasks(&task_list_id).map_err(err)?;
    Ok(tasks
        .iter()
        .map(|t| {
            json!({"id": t.id, "title": t.title, "done": t.status == gcalendar_core::models::TaskStatus::Completed,
                   "due": t.due.map(|d| d.to_rfc3339()), "parent": t.parent_task_id})
        })
        .collect())
}

#[tauri::command]
pub fn tasks_set(
    state: State<'_, Mutex<AppState>>,
    account_id: String,
    task_list_id: String,
    id: String,
    title: String,
    done: bool,
) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    let task = gcalendar_core::models::Task {
        id: id.clone(),
        account_id: account_id.clone(),
        task_list_id: task_list_id.clone(),
        external_id: None,
        title,
        notes: None,
        status: if done {
            gcalendar_core::models::TaskStatus::Completed
        } else {
            gcalendar_core::models::TaskStatus::NeedsAction
        },
        due: None,
        parent_task_id: None,
        position: None,
        etag: None,
        deleted_at: None,
    };
    st.db.upsert_task(&task).map_err(err)?;
    st.db
        .enqueue(
            &account_id,
            "task",
            &id,
            "update",
            &uuid_v4(),
            Some(&json!({"taskListId": task_list_id, "title": task.title, "status": if done {"completed"} else {"needsAction"}}).to_string()),
            None,
            0,
        )
        .map_err(err)?;
    Ok(())
}

/// Snooze a task's due date one rung up the task ladder (step indexes the
/// reminder ladder; `gcalendar_core::policy::snooze_new_due` maps it to
/// +1h/+4h/+12h/+1d). Durable like `tasks_set`: upsert + one `task/update`
/// outbox op carrying the new due.
#[tauri::command]
pub fn tasks_snooze(state: State<'_, Mutex<AppState>>, task_id: String, step: usize) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    let lists = st.db.list_task_lists(None).map_err(err)?;
    let mut found: Option<gcalendar_core::models::Task> = None;
    for l in &lists {
        if let Some(t) = st
            .db
            .list_tasks(&l.id)
            .map_err(err)?
            .into_iter()
            .find(|t| t.id == task_id)
        {
            found = Some(t);
            break;
        }
    }
    let Some(mut task) = found else {
        return Err("task not found".into());
    };
    let Some(due) = task.due else {
        return Err("task has no due date".into());
    };
    task.due = Some(gcalendar_core::policy::snooze_new_due(due, step));
    st.db.upsert_task(&task).map_err(err)?;
    let payload = json!({
        "taskListId": task.task_list_id,
        "title": task.title,
        "status": if task.status == gcalendar_core::models::TaskStatus::Completed { "completed" } else { "needsAction" },
        "due": task.due.map(|d| d.to_rfc3339()),
    });
    st.db
        .enqueue(
            &task.account_id,
            "task",
            &task.id,
            "update",
            &uuid_v4(),
            Some(&payload.to_string()),
            None,
            0,
        )
        .map_err(err)?;
    Ok(())
}

// ---------- demo → Google migration ----------

/// Promote (`true`) or discard (`false`) every demo row in one DB transaction.
/// The executor's counts are the IPC contract; discard intentionally uses the
/// same entry point with `promote = false`.
#[tauri::command]
pub fn migrate_demo_rows(
    state: State<'_, Mutex<AppState>>,
    promote: bool,
) -> Result<Value, String> {
    let mut st = state.lock().map_err(err)?;
    let result = st.db.migrate_demo_rows(promote).map_err(err)?;
    Ok(json!({
        "promoted": result.promoted,
        "discarded": result.discarded,
    }))
}

// ---------- sync / conflicts ----------

#[tauri::command]
pub fn sync_now(state: State<'_, Mutex<AppState>>) -> Result<Value, String> {
    // the guard is dropped before the runtime is created, so the command stays `Send`
    let mut st = state.lock().map_err(err)?;
    st.sync_now_blocking();
    Ok(json!({"ok": true}))
}

#[tauri::command]
pub fn sync_status(state: State<'_, Mutex<AppState>>, account_id: String) -> Result<Value, String> {
    let st = state.lock().map_err(err)?;
    sync_status_json(&st.db, &account_id)
}

/// `sync_status` body. `state` is null for an unknown account id.
fn sync_status_json(db: &Db, account_id: &str) -> Result<Value, String> {
    let pending = db.pending_ops(account_id).map_err(err)?.len();
    let accounts = db.list_accounts().map_err(err)?;
    let acct = accounts.into_iter().find(|a| a.id == account_id);
    Ok(json!({
        "pending": pending,
        "state": acct.map(|a| format!("{:?}", a.status).to_lowercase()),
    }))
}

#[tauri::command]
pub fn conflicts_list(state: State<'_, Mutex<AppState>>, account_id: Option<String>) -> Result<Vec<Value>, String> {
    let st = state.lock().map_err(err)?;
    conflicts_json(&st.db, account_id.as_deref())
}

/// `conflicts_list` body. The read filters out rows past their 30-day
/// retention (spec §5.6), so expired conflicts never reach the UI; the rows
/// themselves are physically removed by the tick-start sweep —
/// `SyncEngine::prune_expired_conflicts` (see `sync_now_impl`), which runs once
/// per sync cycle before any account is flushed or pulled. The filter and the
/// sweep are independent, so the list stays correct even between sweeps.
fn conflicts_json(db: &Db, account_id: Option<&str>) -> Result<Vec<Value>, String> {
    let now = chrono::Utc::now();
    let cs = db.list_conflicts(account_id).map_err(err)?;
    Ok(cs
        .iter()
        .filter(|c| c.expires_at > now)
        .map(|c| {
            json!({"id": c.id, "account": c.account_id, "entity": c.entity,
                   "reason": c.reason, "expiresAt": c.expires_at.to_rfc3339()})
        })
        .collect())
}

#[tauri::command]
pub fn conflicts_resolve(
    state: State<'_, Mutex<AppState>>,
    id: String,
    keep_local: bool,
) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    resolve_conflict_in(&st.db, &id, keep_local)
        .map_err(|e| localize_error(&locale, &e))
}

/// `resolve_conflict` — the command name the SvelteKit UI calls (spec §6):
/// `side` "remote" accepts the remote version, anything else (including
/// omitted) keeps the local snapshot. Same body as `conflicts_resolve`.
#[tauri::command]
pub fn resolve_conflict(
    state: State<'_, Mutex<AppState>>,
    id: String,
    side: Option<String>,
) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    resolve_conflict_in(&st.db, &id, side.as_deref() != Some("remote"))
        .map_err(|e| localize_error(&locale, &e))
}

/// `conflicts_resolve` body: keep-local re-enqueues the local snapshot
/// (spec §5.6), then the conflict row is dropped either way.
fn resolve_conflict_in(db: &Db, id: &str, keep_local: bool) -> Result<(), String> {
    let cs = db.list_conflicts(None).map_err(err)?;
    let c = cs.into_iter().find(|c| c.id == id).ok_or("no such conflict")?;
    if keep_local {
        // restore = re-enqueue local snapshot with current identity (spec §5.6)
        db
            .enqueue(&c.account_id, "event", &c.entity, "update", &uuid_v4(), Some(&c.local_json), None, 0)
            .map_err(err)?;
    }
    db
        .conn()
        .execute("DELETE FROM sync_conflicts WHERE id=?1", rusqlite::params![id])
        .map_err(err)?;
    Ok(())
}

// ---------- settings / i18n ----------

#[tauri::command]
pub fn settings_get(state: State<'_, Mutex<AppState>>, key: String) -> Result<Option<String>, String> {
    let st = state.lock().map_err(err)?;
    st.db.setting(&key).map_err(err)
}

#[tauri::command]
pub fn settings_update(state: State<'_, Mutex<AppState>>, key: String, value: String) -> Result<(), String> {
    let mut st = state.lock().map_err(err)?;
    // `ui_locale` is read back into the webviews, so it is normalised through
    // the i18n registry: only a supported tag can ever be stored or rendered.
    let value = if key == "ui_locale" {
        let resolved = gcalendar_i18n::resolve_locale(Some(&value));
        st.locale = resolved.clone();
        resolved
    } else {
        value
    };
    st.db.set_setting(&key, &value).map_err(err)?;
    // 0.23.0: keep the process-wide proxy in sync when the shell writes the
    // row. The row stores whatever the UI sent (the main binary's drawer
    // gate commits validated values only); an unparseable value degrades
    // safely — the client build logs and talks direct.
    if key == "proxy_url" {
        gcalendar_google::client::set_http_proxy(if value.trim().is_empty() {
            None
        } else {
            Some(value)
        });
    }
    Ok(())
}

#[tauri::command]
pub fn locale_set(state: State<'_, Mutex<AppState>>, tag: String) -> Result<String, String> {
    let mut st = state.lock().map_err(err)?;
    let resolved = gcalendar_i18n::resolve_locale(Some(&tag));
    st.db.set_setting("ui_locale", &resolved).map_err(err)?;
    st.locale = resolved.clone();
    Ok(resolved)
}

#[tauri::command]
pub fn locale_list() -> Vec<String> {
    gcalendar_i18n::SUPPORTED_LOCALES.iter().map(|s| s.to_string()).collect()
}

// ---------- quick add (FR-13/14) ----------

#[tauri::command]
pub fn quick_add(
    state: State<'_, Mutex<AppState>>,
    mode: String,
    account_id: String,
    calendar_id: String,
    text: String,
    start: Option<String>,
    end: Option<String>,
    location: Option<String>,
    task_list_id: Option<String>,
    notes: Option<String>,
    due: Option<String>,
) -> Result<String, String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    quick_add_in_locale(
        &locale,
        &st.db,
        &mode,
        &account_id,
        &calendar_id,
        &text,
        start.as_deref(),
        end.as_deref(),
        location.as_deref(),
        task_list_id.as_deref(),
        notes.as_deref(),
        due.as_deref(),
    )
}

/// `quick_add` body (FR-13/14): one local row plus its outbox op. Test-only
/// non-localized wrapper (the command itself uses `quick_add_in_locale`).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn quick_add_in(
    db: &Db,
    mode: &str,
    account_id: &str,
    calendar_id: &str,
    text: &str,
    start: Option<&str>,
    end: Option<&str>,
) -> Result<String, String> {
    quick_add_in_locale(
        "en",
        db,
        mode,
        account_id,
        calendar_id,
        text,
        start,
        end,
        None,
        None,
        None,
        None,
    )
}

fn trimmed_non_empty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// Localized `quick_add` body. The locale is a snapshot of `AppState::locale`
/// (the same value updated by `locale_set` / `settings_update`).
#[allow(clippy::too_many_arguments)]
fn quick_add_in_locale(
    locale: &str,
    db: &Db,
    mode: &str,
    account_id: &str,
    calendar_id: &str,
    text: &str,
    start: Option<&str>,
    end: Option<&str>,
    location: Option<&str>,
    task_list_id: Option<&str>,
    notes: Option<&str>,
    due: Option<&str>,
) -> Result<String, String> {
    if mode == "task" {
        if text.trim().is_empty() {
            return Err(localize_validation(locale, "summary is required"));
        }
        // D16: task creation targets the picked task list, falling back to the
        // account's first list (then the first visible list) like Quick Add.
        let list_id = trimmed_non_empty(task_list_id)
            .map(str::to_string)
            .or_else(|| {
                db.list_task_lists(Some(&[account_id.to_string()]))
                    .ok()
                    .and_then(|lists| lists.first().map(|l| l.id.clone()))
            })
            .or_else(|| {
                db.list_task_lists(None)
                    .ok()
                    .and_then(|lists| lists.first().map(|l| l.id.clone()))
            })
            .unwrap_or_else(|| "default".to_string());
        let id = uuid_v4();
        let task = gcalendar_core::models::Task {
            id: id.clone(),
            account_id: account_id.to_string(),
            task_list_id: list_id.clone(),
            external_id: None,
            title: text.trim().to_string(),
            notes: trimmed_non_empty(notes).map(str::to_string),
            status: gcalendar_core::models::TaskStatus::NeedsAction,
            due: trimmed_non_empty(due)
                .or_else(|| trimmed_non_empty(start))
                .map(parse_dt),
            parent_task_id: None,
            position: None,
            etag: None,
            deleted_at: None,
        };
        db.upsert_task(&task).map_err(err)?;
        let mut payload = json!({
            "taskListId": list_id,
            "title": task.title,
            "status": "needsAction"
        });
        if let Some(d) = task.due {
            payload["due"] = json!(d.to_rfc3339());
        }
        if let Some(n) = &task.notes {
            payload["notes"] = json!(n);
        }
        db.enqueue(
            &account_id.to_string(),
            "task",
            &id,
            "insert",
            &uuid_v4(),
            Some(&payload.to_string()),
            None,
            0,
        )
        .map_err(err)?;
        return Ok(id);
    }
    let now = chrono::Utc::now();
    let (start, end) = match mode {
        "time" => {
            // the length is measured from the given start, so a past `start`
            // still yields end > start (spec §5.4 quick add = 30 min)
            let s = start.map(parse_dt).unwrap_or(now);
            (s, end.map(parse_dt).unwrap_or(s + chrono::Duration::minutes(30)))
        }
        "all_day" => {
            let s = start.map(parse_dt).unwrap_or(now);
            (s, s + chrono::Duration::days(1))
        }
        _ => {
            let s = start.map(parse_dt).unwrap_or(now);
            (s, s + chrono::Duration::minutes(15))
        }
    };
    let id = uuid_v4();
    let e = Event {
        id: id.clone(),
        account_id: account_id.to_string(),
        calendar_id: calendar_id.to_string(),
        external_id: None,
        source_key: None,
        summary: text.to_string(),
        description: None,
        location: trimmed_non_empty(location).map(str::to_string),
        start,
        end,
        all_day: mode == "all_day",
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
        status: gcalendar_core::models::EventStatus::Confirmed,
        visibility: gcalendar_core::models::Visibility::Default,
        color_id: None,
        etag: None,
        deleted_at: None,
    };
    let problems = e.validate();
    if !problems.is_empty() {
        // Match the eframe shell: every core validation message is mapped to
        // its `validation.*` catalog entry before the problems are joined.
        let localized: Vec<String> = problems
            .iter()
            .map(|problem| localize_validation(locale, problem))
            .collect();
        return Err(localized.join("; "));
    }
    db.upsert_event(&e).map_err(err)?;
    db
        .enqueue(&account_id.to_string(), "event", &id, "insert", &uuid_v4(), Some(&google_event_payload(&e)), None, 0)
        .map_err(err)?;
    Ok(id)
}

/// Display zone committed by settings, falling back to the first calendar's
/// time zone exactly like the eframe shell materialises `display_tz`.
fn shell_display_tz(db: &Db) -> Option<String> {
    db.setting("display_timezone")
        .ok()
        .flatten()
        .or_else(|| {
            db.list_calendars(None)
                .ok()
                .and_then(|cals| cals.into_iter().find_map(|c| c.time_zone))
        })
}

/// Wall-clock reading in the display zone honouring the locale's 12/24 h rule.
fn quickadd_hm(locale: &str, tz: Option<&str>, d: &chrono::DateTime<chrono::Utc>) -> String {
    let n = gcalendar_core::policy::local_naive(tz, d);
    let (h, m) = (chrono::Timelike::hour(&n), chrono::Timelike::minute(&n));
    if gcalendar_i18n::prefers_24h(locale) {
        format!("{h:02}:{m:02}")
    } else {
        let mer = if h >= 12 { "PM" } else { "AM" };
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h12}:{m:02} {mer}")
    }
}

/// Concrete date for an ISO weekday (1 = Mon … 7 = Sun), used to resolve the
/// `weekday_name` catalog entry for a weekly recurrence hint.
fn iso_weekday_date(now: chrono::DateTime<chrono::Utc>, iso: u32) -> chrono::NaiveDate {
    use chrono::Datelike;
    let target = iso.clamp(1, 7);
    let mut d = now.date_naive();
    let mut c = d.weekday().num_days_from_monday() as u32 + 1;
    for _ in 0..7 {
        if c == target {
            return d;
        }
        d = d + chrono::Duration::days(1);
        c = if c == 7 { 1 } else { c + 1 };
    }
    d
}

/// Compact parse receipt matching the eframe `quickadd_receipt` wording: time
/// range/all-day + date, recurrence hint, calendar hint, location hint and any
/// localized parser warnings. All strings come from the shared `nlp.*` keys.
fn quickadd_receipt(
    locale: &str,
    tz: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
    p: &NlpParse,
) -> String {
    let tr = |k: &str| gcalendar_i18n::tr(locale, k).unwrap_or_else(|| k.to_string());
    let mut parts: Vec<String> = Vec::new();
    let today = gcalendar_core::policy::local_date(tz, &now);
    if p.all_day {
        let mut seg = tr("nlp.receipt.all_day");
        if let Some(s) = p.start {
            let day = gcalendar_i18n::format_datetime(
                locale,
                &s,
                gcalendar_i18n::DateFormat::Short,
            );
            seg = format!("{seg} · {day}");
        }
        parts.push(seg);
    } else if let (Some(s), Some(e)) = (p.start, p.end) {
        let when = gcalendar_i18n::fmt_msg(
            &tr("nlp.receipt.when"),
            &[&quickadd_hm(locale, tz, &s), &quickadd_hm(locale, tz, &e)],
        );
        let day = gcalendar_core::policy::local_date(tz, &s);
        if day != today {
            let d = gcalendar_i18n::format_datetime(
                locale,
                &s,
                gcalendar_i18n::DateFormat::Short,
            );
            parts.push(format!("{d} · {when}"));
        } else {
            parts.push(when);
        }
    }
    if let Some(h) = p.recurrence_hint {
        let phrase = match (h.freq, h.byday) {
            (RecurFreq::Daily, _) => tr("nlp.recur.daily"),
            (RecurFreq::Weekly, Some(d)) => {
                let name = gcalendar_i18n::weekday_name(locale, &iso_weekday_date(now, d));
                gcalendar_i18n::fmt_msg(&tr("nlp.recur.weekly_on"), &[name])
            }
            (RecurFreq::Weekly, None) => tr("nlp.recur.weekly"),
        };
        let phrase = match h.count {
            Some(n) => format!(
                "{phrase} {}",
                gcalendar_i18n::fmt_msg(&tr("nlp.recur.count"), &[&n.to_string()])
            ),
            None => phrase,
        };
        parts.push(gcalendar_i18n::fmt_msg(&tr("nlp.receipt.repeats"), &[&phrase]));
    }
    if let Some(c) = &p.calendar_hint {
        parts.push(gcalendar_i18n::fmt_msg(&tr("nlp.receipt.calendar"), &[c]));
    }
    if let Some(l) = &p.location {
        parts.push(gcalendar_i18n::fmt_msg(&tr("nlp.receipt.location"), &[l]));
    }
    for w in &p.warnings {
        parts.push(tr(w));
    }
    parts.join(" · ")
}

/// D16 NL quick-add parse IPC: step-1 receipt + structured parse for the
/// Svelte card. Empty text and explicit all-day mode return null, matching the
/// eframe dialog's `quickadd_nlp` skip rule.
#[tauri::command]
pub fn quick_add_parse(
    state: State<'_, Mutex<AppState>>,
    text: String,
    mode: Option<String>,
) -> Result<Value, String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let trimmed = text.trim();
    if trimmed.is_empty() || mode.as_deref() == Some("all_day") {
        return Ok(Value::Null);
    }
    let now = chrono::Utc::now();
    let tz = shell_display_tz(&st.db);
    let p = gcalendar_core::nlp::parse_quick_add(
        trimmed,
        &locale,
        now,
        tz.as_deref().unwrap_or(""),
    );
    let receipt = quickadd_receipt(&locale, tz.as_deref(), now, &p);
    let confidence = match p.confidence {
        Confidence::Low => "low",
        Confidence::Medium => "medium",
        Confidence::High => "high",
    };
    let recurrence_hint = p.recurrence_hint.map(|h| {
        let freq = match h.freq {
            RecurFreq::Daily => "daily",
            RecurFreq::Weekly => "weekly",
        };
        json!({
            "freq": freq,
            "byday": h.byday,
            "count": h.count,
            "rrule": h.to_rrule()
        })
    });
    Ok(json!({
        "receipt": receipt,
        "confidence": confidence,
        "title": p.title,
        "start": p.start.map(|d| d.to_rfc3339()),
        "end": p.end.map(|d| d.to_rfc3339()),
        "allDay": p.all_day,
        "durationMinutes": p.duration_minutes,
        "recurrenceHint": recurrence_hint,
        "calendarHint": p.calendar_hint,
        "location": p.location,
        "warnings": p.warnings
    }))
}

// ---------- remaining §6.1 families ----------

/// `accounts.getStatus`: sanitized per-account health, never tokens.
#[tauri::command]
pub fn accounts_get_status(
    state: State<'_, Mutex<AppState>>,
    id: String,
) -> Result<Value, String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let a = st
        .db
        .list_accounts()
        .map_err(err)?
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(|| localize_error(&locale, "no such account"))?;
    let pending = st.db.pending_ops(&id).map_err(err)?.len();
    Ok(json!({
        "id": a.id,
        "email": a.account_email,
        "primary": a.is_primary,
        "state": format!("{:?}", a.status).to_lowercase(),
        "pendingChanges": pending,
        "lastSync": st.db.setting(&format!("last_sync:{id}")).ok().flatten(),
    }))
}

/// `events.splitSeries` — this / this-and-following as one transaction group
/// (spec §5.6: all steps complete or the group stays blocked).
#[tauri::command]
pub fn events_split_series(
    state: State<'_, Mutex<AppState>>,
    account_id: String,
    id: String,
    occurrence: String,
    payload: Value,
) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let master = find_event_for(&st.db, &id, &locale)?;
    // The split rows belong to the master's account; a command scoped to
    // another account must not reshape this series (multi-account isolation).
    if master.account_id != account_id {
        return Err("event does not belong to account".into());
    }
    let cut = parse_dt(&occurrence);
    let mut edits = event_from_json(&payload, &account_id, &master.calendar_id)?;
    // An edit without an explicit recurrence keeps the series' own RRULE.
    if edits.rrule.is_none() {
        edits.rrule = master.rrule.clone();
    }
    let split = gcalendar_core::recurrence::split_this_and_following(&master, cut, edits);
    let group = uuid_v4();
    for (step, mut ev) in [split.this, split.new_master].into_iter().enumerate() {
        // Detached split rows are new local entities: inheriting the master's
        // Google identity would violate ux_events_account_external (and the
        // old master row still owns that identity).
        if ev.id != master.id {
            ev.external_id = None;
            ev.source_key = None;
            ev.etag = None;
        }
        st.db.upsert_event(&ev).map_err(err)?;
        st.db
            .enqueue(
                &account_id,
                "event",
                &ev.id,
                "insert",
                &uuid_v4(),
                Some(&google_event_payload(&ev)),
                Some(&group),
                step as i64,
            )
            .map_err(err)?;
    }
    Ok(())
}

/// `sync.backup`: checkpointed copy next to the store. The frontend may only
/// choose a *directory*; the file name is fixed by the shell, so a compromised
/// renderer cannot make the app overwrite an arbitrary path.
#[tauri::command]
pub fn sync_backup(state: State<'_, Mutex<AppState>>, dir: Option<String>) -> Result<String, String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let target = match dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => {
            let p = std::path::Path::new(d);
            if !p.is_dir() {
                return Err(tr_msg(&locale, "err.not_directory", &[d]));
            }
            p.join("gcalendar.db.bak")
        }
        None => match st.db.path() {
            Some(p) => std::path::Path::new(p).with_extension("db.bak").to_path_buf(),
            None => return Err("no database".into()),
        },
    };
    let out = target.to_string_lossy().to_string();
    st.db.backup_to(&out).map_err(err)?;
    Ok(out)
}

// ---------- iCal (.ics) export/import (spec: FR-ics) ----------

/// `export_ics`: occurrences of the given account (or all accounts when
/// `account_id` is empty) inside `[from, to]` as one expanded .ics document
/// (each occurrence a single VEVENT — the same range the eframe header menu
/// exports). The target directory is caller-supplied (the shell picks the
/// file name), mirroring `sync_backup`. Returns the file path written.
#[tauri::command]
pub fn export_ics(
    state: State<'_, Mutex<AppState>>,
    account_id: String,
    from: String,
    to: String,
    dir: Option<String>,
) -> Result<String, String> {
    let st = state.lock().map_err(err)?;
    let locale = st.locale();
    let from = parse_dt(&from);
    let to = parse_dt(&to);
    let scope = if account_id.trim().is_empty() {
        None
    } else {
        Some(vec![account_id.trim().to_string()])
    };
    let events = st.db.list_events(scope.as_deref(), from, to).map_err(err)?;
    let doc = gcalendar_core::export_ics_expanded(&events, from, to);
    // A store with no events still yields a valid (empty) calendar document.
    let target = match dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => {
            let p = std::path::Path::new(d);
            if !p.is_dir() {
                return Err(tr_msg(&locale, "err.not_directory", &[d]));
            }
            p.join(ics_file_name(from))
        }
        None => match st.db.path() {
            Some(p) => {
                std::path::Path::new(p)
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .join(ics_file_name(from))
            }
            None => std::env::temp_dir().join(ics_file_name(from)),
        },
    };
    let out = target.to_string_lossy().to_string();
    std::fs::write(&target, doc).map_err(err)?;
    Ok(out)
}

/// `import_ics`: parse the file at `path` and merge every parseable VEVENT as
/// a new local row in the shell store (provenance Local: no external id,
/// source key or etag — the model has no provenance field, matching
/// `transfer::copy_plan`). Account = primary, else first; calendar = the
/// account's first, else `cal-local`. Returns the number of events stored.
#[tauri::command]
pub fn import_ics(state: State<'_, Mutex<AppState>>, path: String) -> Result<u32, String> {
    let st = state.lock().map_err(err)?;
    let content = std::fs::read_to_string(&path).map_err(err)?;
    let imp = gcalendar_core::parse_ics(&content);
    if imp.events.is_empty() {
        return Err("no importable events in file".into());
    }
    let accounts = st.db.list_accounts().map_err(err)?;
    let account = accounts
        .iter()
        .find(|a| a.is_primary)
        .or_else(|| accounts.first())
        .ok_or_else(|| "no account to import into".to_string())?;
    let calendars = st.db.list_calendars(Some(&[account.id.clone()])).map_err(err)?;
    let calendar = calendars
        .first()
        .map(|c| c.id.clone())
        .unwrap_or_else(|| "cal-local".to_string());
    let mut imported = 0u32;
    for (i, draft) in imp.events.iter().enumerate() {
        let mut e = draft.event.clone();
        // A file UID would collide with `ux_events_account_external` on a
        // re-import of the same file: drafts are new local rows, so the
        // identity is always fresh and the draft id is only a fallback.
        e.id = format!("local-ics-{}-{}", uuid_v4(), i);
        e.account_id = account.id.clone();
        e.calendar_id = calendar.clone();
        e.external_id = None;
        e.source_key = None;
        e.etag = None;
        let problems = e.validate();
        if !problems.is_empty() {
            continue; // per-event rejection, never a whole-file failure
        }
        st.db.upsert_event(&e).map_err(err)?;
        st.db
            .enqueue(
                &account.id,
                "event",
                &e.id,
                "insert",
                &uuid_v4(),
                Some(&google_event_payload(&e)),
                None,
                0,
            )
            .map_err(err)?;
        imported += 1;
    }
    if imported == 0 {
        return Err("no importable events in file".into());
    }
    Ok(imported)
}

/// Stable, human file name for an exported range: `gcalendar-YYYY-MM-DD.ics`.
fn ics_file_name(from: chrono::DateTime<chrono::Utc>) -> String {
    format!("gcalendar-{}.ics", from.format("%Y-%m-%d"))
}

/// `native.showToast`: reminder plan for one event, localized by the
/// caller.
///
/// Theme A1: when a reminder fires with `method_popup`, the plan also
/// drives a native toast (`toast_winrt::show_toast` — WinRT on Windows, a
/// no-op elsewhere). Best-effort: a display failure is only logged, the
/// plan (the command's contract, return shape unchanged) is always
/// returned. The WinRT hop runs *after* the state lock is dropped — the
/// deep-link click path takes the same lock, so we never hold it across a
/// blocking Windows call.
#[tauri::command]
pub fn native_show_toast(
    state: State<'_, Mutex<AppState>>,
    event_id: String,
) -> Result<Vec<Value>, String> {
    let (plan, ev, locale) = {
        let st = state.lock().map_err(err)?;
        let locale = st.locale();
        let ev = find_event_for(&st.db, &event_id, &locale)?;
        let starts = gcalendar_core::expand_occurrences(
            &ev,
            chrono::DateTime::<chrono::Utc>::MIN_UTC,
            chrono::DateTime::<chrono::Utc>::MAX_UTC,
        );
        let plan: Vec<Value> = gcalendar_native::schedule_for(&ev, &starts)
            .iter()
            .map(|r| {
                json!({
                    "dedupeKey": r.dedupe_key,
                    "fireAt": r.fire_at.to_rfc3339(),
                    "popup": r.method_popup,
                    "actions": r.actions,
                })
            })
            .collect();
        (plan, ev, locale)
    };
    if plan.iter().any(|r| r.get("popup").and_then(Value::as_bool) == Some(true)) {
        if let Err(e) = crate::toast_winrt::show_toast(&toast_spec_for_event(&ev), &locale) {
            eprintln!("gcalendar: native toast failed (plan still returned): {e}");
        }
    }
    Ok(plan)
}

/// Toast spec for an event (the display layer takes a `ToastSpec`, not an
/// `Event`). Platform classifier is a 0.2 feature, so `select_primary_action`
/// gets `None` — a conference without a classified platform falls back to
/// `Join(Other("video"))` per the pinned precedence rules.
fn toast_spec_for_event(ev: &Event) -> gcalendar_native::toast::ToastSpec {
    use gcalendar_native::toast::{select_primary_action, ReminderState, ToastSpec};
    // The reminder is firing now: in-progress once the event has started,
    // lead time before it (missed/tomorrow lanes are 0.2).
    let state = if ev.start <= chrono::Utc::now() {
        ReminderState::InProgress
    } else {
        ReminderState::Lead
    };
    ToastSpec {
        event_summary: ev.summary.clone(),
        event_start: ev.start,
        event_end: ev.end,
        state,
        action: select_primary_action(ev, None),
        event_id: ev.id.clone(),
    }
}

/// `native.taskbar.setEnabled` — behind a flag with a tray fallback (§5.8).
#[tauri::command]
pub fn native_taskbar_set_enabled(
    state: State<'_, Mutex<AppState>>,
    on: bool,
) -> Result<String, String> {
    let st = state.lock().map_err(err)?;
    st.db
        .set_setting("taskbar_enabled", if on { "1" } else { "0" })
        .map_err(err)?;
    let spike_ok = st
        .db
        .setting("taskbar_spike_ok")
        .ok()
        .flatten()
        .map(|v| v == "1")
        .unwrap_or(true);
    Ok(format!("{:?}", gcalendar_native::taskbar_decision(on, spike_ok)))
}

/// `shortcuts.set`: one binding per app profile, stored with the rest.
/// Rebinding the popover binding (`id == "global"`) is applied live to the
/// OS-level hotkey; other profiles feed the 0.2 per-profile quick-add hotkey.
#[tauri::command]
pub fn shortcuts_set<R: tauri::Runtime>(
    state: State<'_, Mutex<AppState>>,
    app: tauri::AppHandle<R>,
    id: String,
    combo: String,
) -> Result<(), String> {
    let st = state.lock().map_err(err)?;
    st.db
        .set_setting(&format!("shortcut:{id}"), &combo)
        .map_err(err)?;
    drop(st);
    if id == "global" {
        crate::reapply_global_shortcut(&app);
    }
    Ok(())
}

// ---------- helpers ----------

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Render a catalog message for the shell's active locale.
fn tr_msg(locale: &str, key: &str, args: &[&str]) -> String {
    let template = gcalendar_i18n::tr(locale, key).unwrap_or_else(|| key.to_string());
    gcalendar_i18n::fmt_msg(&template, args)
}

/// Maps `core::models::Event::validate` messages onto the same `validation.*`
/// entries used by the eframe shell.
fn localize_validation(locale: &str, msg: &str) -> String {
    let key = match msg {
        "summary is required" => "validation.summary",
        "end must not be before start" => "validation.end_before_start",
        "at most 5 reminders per event" => "validation.reminders_max",
        "reminder amount must be 0..=40320 minutes" => "validation.reminder_amount",
        "color_id must be within the 11-color Google palette" => "validation.color",
        _ => return msg.to_string(),
    };
    tr_msg(locale, key, &[])
}

/// Localize the stable command errors that can cross the IPC boundary.
/// `AppState::locale` is the shell's existing locale context and is updated by
/// `locale_set` / `settings_update`; helpers without `State` receive a snapshot.
fn localize_error(locale: &str, msg: &str) -> String {
    match msg {
        "no free loopback port" => tr_msg(locale, "err.no_port", &[]),
        "userinfo: could not resolve the signed-in profile" => {
            tr_msg(locale, "err.userinfo_failed", &[])
        }
        "id required" => tr_msg(locale, "err.id_required", &[]),
        "no such conflict" => tr_msg(locale, "err.no_conflict", &[]),
        "no such account" => tr_msg(locale, "err.no_account", &[]),
        "event not found" => tr_msg(locale, "err.event_not_found", &[]),
        "summary is required"
        | "end must not be before start"
        | "at most 5 reminders per event"
        | "reminder amount must be 0..=40320 minutes"
        | "color_id must be within the 11-color Google palette" => {
            localize_validation(locale, msg)
        }
        _ => msg.to_string(),
    }
}

fn parse_dt(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&chrono::Utc))
        .unwrap_or_else(|_| chrono::Utc::now())
}

fn uuid_v4() -> String {
    use rand::RngExt;
    let mut b = [0u8; 16];
    rand::rng().fill(&mut b);
    format!("{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9])
}

fn find_event(db: &Db, id: &str) -> Result<Event, String> {
    db.list_events(None, chrono::DateTime::<chrono::Utc>::MIN_UTC, chrono::DateTime::<chrono::Utc>::MAX_UTC)
        .map_err(err)?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| "event not found".to_string())
}

/// `find_event` with the command error localized for the active shell locale.
fn find_event_for(db: &Db, id: &str, locale: &str) -> Result<Event, String> {
    find_event(db, id).map_err(|e| localize_error(locale, &e))
}

fn event_from_json(v: &Value, account_id: &str, calendar_id: &str) -> Result<Event, String> {
    // A `colorId` beyond u8 must be refused, not truncated: `260 as u8` would
    // silently become palette slot 4 and slip past `Event::validate`.
    let color_id = match v.get("colorId").and_then(|x| x.as_u64()) {
        Some(x) if x <= u8::MAX as u64 => Some(x as u8),
        Some(_) => return Err("colorId out of range".into()),
        None => None,
    };
    Ok(Event {
        id: v.get("id").and_then(|x| x.as_str()).map(str::to_string).unwrap_or_else(uuid_v4),
        account_id: account_id.to_string(),
        calendar_id: calendar_id.to_string(),
        external_id: v.get("externalId").and_then(|x| x.as_str()).map(str::to_string),
        source_key: None,
        summary: v.get("summary").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        description: v.get("description").and_then(|x| x.as_str()).map(str::to_string),
        location: v.get("location").and_then(|x| x.as_str()).map(str::to_string),
        start: parse_dt(v.get("start").and_then(|x| x.as_str()).unwrap_or("1970-01-01T00:00:00Z")),
        end: parse_dt(v.get("end").and_then(|x| x.as_str()).unwrap_or("1970-01-01T00:00:00Z")),
        all_day: v.get("allDay").and_then(|x| x.as_bool()).unwrap_or(false),
        start_timezone: v.get("startTimeZone").and_then(|x| x.as_str()).map(str::to_string),
        end_timezone: v.get("endTimeZone").and_then(|x| x.as_str()).map(str::to_string),
        rrule: v.get("rrule").and_then(|x| x.as_str()).map(str::to_string),
        exdates: v.get("exdates").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        rdates: v.get("rdates").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        recurring_event_id: None,
        original_start_time: None,
        reminders: v.get("reminders").cloned().and_then(|r| serde_json::from_value(r).ok()).unwrap_or_default(),
        attendees: vec![],
        organizer: None,
        conferences: v.get("conferences").cloned().and_then(|c| serde_json::from_value(c).ok()).unwrap_or_default(),
        status: gcalendar_core::models::EventStatus::Confirmed,
        visibility: gcalendar_core::models::Visibility::Default,
        color_id,
        etag: None,
        deleted_at: None,
    })
}

fn google_event_payload(e: &Event) -> String {
    let mut o = serde_json::Map::new();
    o.insert("calendarId".into(), json!(e.calendar_id));
    if !e.summary.is_empty() {
        o.insert("summary".into(), json!(e.summary));
    }
    if let Some(d) = &e.description {
        o.insert("description".into(), json!(d));
    }
    if let Some(l) = &e.location {
        o.insert("location".into(), json!(l));
    }
    if e.all_day {
        o.insert("start".into(), json!({"date": e.start.format("%Y-%m-%d").to_string()}));
        o.insert("end".into(), json!({"date": (e.end + chrono::Duration::days(1)).format("%Y-%m-%d").to_string()}));
    } else {
        o.insert("start".into(), json!({"dateTime": e.start.to_rfc3339()}));
        o.insert("end".into(), json!({"dateTime": e.end.to_rfc3339()}));
    }
    if let Some(rr) = &e.rrule {
        o.insert("recurrence".into(), json!([rr]));
    }
    if !e.exdates.is_empty() {
        o.insert("exDates".into(), json!(e.exdates));
    }
    if !e.reminders.is_empty() {
        o.insert("reminders".into(), json!({
            "useDefault": false,
            "overrides": e.reminders.iter().map(|r| json!({
                "method": match r.method { gcalendar_core::models::ReminderMethod::Popup => "popup", _ => "email" },
                "minutes": r.minutes_before()
            })).collect::<Vec<_>>()
        }));
    }
    if !e.attendees.is_empty() {
        o.insert("attendees".into(), json!(e.attendees.iter().map(|a| json!({"email": a.email, "optional": a.optional})).collect::<Vec<_>>()));
    }
    if !e.conferences.is_empty() {
        o.insert("conferenceData".into(), json!({
            "createRequest": {"requestId": uuid_v4(), "conferenceSolutionKey": {"type": "hangoutsMeet"}}
        }));
    }
    if let Some(c) = e.color_id {
        o.insert("colorId".into(), json!(c.to_string()));
    }
    serde_json::to_string(&Value::Object(o)).unwrap_or_else(|_| "{}".into())
}

fn app_open_url(url: &str) -> Option<()> {
    // Only https links are ever opened: conference/maps URLs come from remote
    // data, and `javascript:`/`file:`/`data:` must never reach a handler.
    if !url.trim().starts_with("https://") {
        return None;
    }
    // Open via the default browser without extra deps.
    #[cfg(windows)]
    {
        // `rundll32 url.dll,FileProtocolHandler <url>` spawns the handler
        // directly. Going through `cmd /c start "" <url>` would split the URL
        // at every unquoted `&` (dropping `redirect_uri`/`scope`) and let cmd
        // expand `%xx` sequences.
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
        Some(())
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
        Some(())
    }
}

async fn exchange_code(
    locale: &str,
    client_id: &str,
    client_secret: &str,
    code: &str,
    verifier: &str,
    port: u16,
) -> Result<OAuthTokens, String> {
    // shared implementation (gcalendar_google::auth) — one source of truth.
    // 0.23.0: the shared client builder, so sign-in honours the process-wide
    // proxy setting like every other Google-bound request.
    let client = gcalendar_google::client::http_client();
    gcalendar_google::auth::exchange_code(
        &client, client_id, client_secret, code, verifier, port,
    )
    .await
    .map_err(|e| {
        let detail = e.to_string();
        tr_msg(locale, "err.network", &[&detail])
    })
}

async fn fetch_userinfo(
    locale: &str,
    access: &str,
) -> Result<(String, Option<String>), String> {
    // 0.23.0: shared client builder — honours the process-wide proxy setting.
    let client = gcalendar_google::client::http_client();
    gcalendar_google::auth::fetch_userinfo(&client, access)
        .await
        .map_err(|e| {
            let detail = e.to_string();
            tr_msg(locale, "err.network", &[&detail])
        })
}

// ---------- tests (spec §6.1 IPC contract) ----------

/// Hide the keep-alive popover window that invoked this command (header X,
/// Esc on step 1). The window is hidden, never destroyed, so the tray item,
/// deskband and global hotkey can show it again.
#[tauri::command]
pub fn popover_hide<R: tauri::Runtime>(window: tauri::WebviewWindow<R>) -> Result<(), String> {
    window.hide().map_err(err)
}

/// True when `open_window` targets the keep-alive popover: `window` may name
/// `popover` / `pill-popover`, or the boolean `popover` flag may be set.
fn open_window_is_popover(window: Option<&str>, popover: Option<bool>) -> bool {
    match window {
        Some("popover") | Some("pill-popover") => true,
        Some(_) => false,
        None => popover.unwrap_or(false),
    }
}

/// Shared body of the `open_window` command and the `gcal://event` deep link
/// (D15 notification focus). Shows the target window, then emits:
///
/// * `popover-shown` — always for a popover target, so the frontend clears
///   any stale notification focus;
/// * `popover-focus` — only when a focused event id is supplied, with
///   `{ focusEventId, focusInstanceStart }`.
pub fn open_window_impl<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    window: Option<&str>,
    popover: Option<bool>,
    focus_event_id: Option<String>,
    focus_instance_start: Option<String>,
) -> Result<(), String> {
    use tauri::{Emitter, Manager};

    let is_popover = open_window_is_popover(window, popover);
    let candidates: Vec<&str> = if is_popover {
        // D7 keep-alive tray popover; the legacy `popover` window is a fallback.
        vec!["pill-popover", "popover"]
    } else {
        vec![window.unwrap_or("main")]
    };
    let w = candidates
        .iter()
        .find_map(|label| app.get_webview_window(label))
        .ok_or_else(|| format!("window not found: {}", candidates.join("/")))?;
    w.show().map_err(err)?;
    let _ = w.set_focus();
    if is_popover {
        let _ = app.emit("popover-shown", json!({}));
        let focus_id = focus_event_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(focus_event_id) = focus_id {
            let focus_instance_start = focus_instance_start
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let _ = app.emit(
                "popover-focus",
                json!({
                    "focusEventId": focus_event_id,
                    "focusInstanceStart": focus_instance_start,
                }),
            );
        }
    }
    Ok(())
}

/// `open_window` — show a shell window, optionally with notification focus.
///
/// The popover target (`window: "popover"` or `popover: true`) is the D7
/// keep-alive tray popover; `focusEventId` / `focusInstanceStart` are the
/// D15 notification-focus payload forwarded to the Svelte surface via the
/// `popover-shown` → `popover-focus` event pair.
#[tauri::command]
pub fn open_window<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    window: Option<String>,
    popover: Option<bool>,
    focus_event_id: Option<String>,
    focus_instance_start: Option<String>,
) -> Result<(), String> {
    open_window_impl(
        &app,
        window.as_deref(),
        popover,
        focus_event_id,
        focus_instance_start,
    )
}

/// Deep-link entry (D15): toast action `open` → show the popover focused on
/// the notification's event occurrence.
pub fn open_popover_with_focus<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    focus_event_id: String,
    focus_instance_start: Option<String>,
) -> Result<(), String> {
    open_window_impl(
        app,
        Some("popover"),
        None,
        Some(focus_event_id),
        focus_instance_start,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use gcalendar_core::models::{Calendar, Conference, Provenance};
    use tauri::Manager;

    const DAY: &str = "2026-12-15";

    fn dt(h: u32, mi: u32) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
    }

    fn account_row() -> Account {
        Account {
            id: "a1".into(),
            provider: "google".into(),
            account_email: "u@example.com".into(),
            display_name: Some("U".into()),
            is_primary: true,
            status: AccountStatus::Connected,
            created_at: dt(9, 0),
            updated_at: dt(9, 0),
            revoked_at: None,
        }
    }

    fn calendar_row() -> Calendar {
        Calendar {
            id: "c1".into(),
            account_id: "a1".into(),
            external_id: Some("primary".into()),
            summary: "Primary".into(),
            description: None,
            time_zone: Some("Europe/Kyiv".into()),
            color_id: None,
            is_primary: true,
            is_selected: true,
            provenance: Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn event_row(id: &str, start: chrono::DateTime<chrono::Utc>, end: chrono::DateTime<chrono::Utc>) -> Event {
        Event {
            id: id.into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: Some(format!("g-{id}")),
            source_key: None,
            summary: format!("E{id}"),
            description: Some("desc".into()),
            location: Some("Kyiv".into()),
            start,
            end,
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: Some("FREQ=DAILY".into()),
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![Conference {
                name: "Meet".into(),
                entry_point: "https://meet.google.com/abc-defg".into(),
            }],
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    /// In-memory store with the one account every FK points at.
    fn db_with_account() -> Db {
        let db = Db::open_in_memory().unwrap();
        db.upsert_account(&account_row()).unwrap();
        db
    }

    fn state() -> Mutex<AppState> {
        Mutex::new(AppState::new(db_with_account()))
    }

    /// Sorted key list of an emitted object, for exact contract comparisons.
    fn keys(v: &Value) -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    }

    /// Mock app for the `#[tauri::command]` wrappers: a managed `Mutex<AppState>`
    /// holding an already-seeded store, so a command runs without a WebView.
    fn mock_app(db: Db) -> tauri::App<tauri::test::MockRuntime> {
        tauri::test::mock_builder()
            .manage(Mutex::new(AppState::new(db)))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap()
    }

    /// Calendar in another account, for the cross-account and filter tests.
    fn add_calendar(db: &Db, calendar_id: &str, account_id: &str) {
        db.upsert_calendar(&Calendar {
            id: calendar_id.into(),
            account_id: account_id.into(),
            external_id: Some(format!("ext-{calendar_id}")),
            summary: format!("Cal {calendar_id}"),
            description: None,
            time_zone: Some("UTC".into()),
            color_id: None,
            is_primary: false,
            is_selected: true,
            provenance: Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        })
        .unwrap();
    }

    /// Second account (plus its calendar), e.g. a reauth one.
    fn add_account(db: &Db, account_id: &str, calendar_id: &str, status: AccountStatus) {
        db.upsert_account(&Account {
            id: account_id.into(),
            provider: "google".into(),
            account_email: format!("{account_id}@example.com"),
            display_name: Some(account_id.into()),
            is_primary: false,
            status,
            created_at: dt(9, 0),
            updated_at: dt(9, 0),
            revoked_at: None,
        })
        .unwrap();
        add_calendar(db, calendar_id, account_id);
    }

    /// `event_row` scoped to an explicit account/calendar.
    fn event_row_in(
        id: &str,
        account_id: &str,
        calendar_id: &str,
        start: chrono::DateTime<chrono::Utc>,
        end: chrono::DateTime<chrono::Utc>,
    ) -> Event {
        let mut e = event_row(id, start, end);
        e.account_id = account_id.into();
        e.calendar_id = calendar_id.into();
        e
    }

    /// Pending outbox rows as `(entity, entity_id, action, payload, tx_group, step)`.
    fn outbox(app: &tauri::App<tauri::test::MockRuntime>, account_id: &str) -> Vec<(String, String, String, Option<String>, Option<String>, i64)> {
        with_db(app, |db| {
            db.pending_ops(account_id)
                .unwrap()
                .into_iter()
                .map(|(_seq, entity, entity_id, action, payload, group, step)| {
                    (entity, entity_id, action, payload, group, step)
                })
                .collect()
        })
    }

    /// Read (or seed) the mock store without keeping the guard alive: a command
    /// takes the same lock, so a held guard would deadlock the test.
    fn with_db<T>(app: &tauri::App<tauri::test::MockRuntime>, f: impl FnOnce(&Db) -> T) -> T {
        let st = app.state::<Mutex<AppState>>();
        let guard = st.lock().unwrap();
        f(&guard.db)
    }

    #[test]
    fn accounts_list_emits_snake_case_fields() {
        let st = state();
        let accs = accounts_json(&st.lock().unwrap().db).unwrap();
        assert_eq!(accs.len(), 1);
        let row = serde_json::to_value(&accs).unwrap();
        let row = &row[0];
        for k in ["id", "account_email", "is_primary", "status"] {
            assert!(row.get(k).is_some(), "missing key {k}");
        }
        assert_eq!(row["id"], "a1");
        assert_eq!(row["account_email"], "u@example.com");
        assert_eq!(row["is_primary"], true);
        assert_eq!(row["status"], "connected"); // enum serializes lowercase
        // snake_case only: the frontend interfaces read these names
        assert!(row.get("accountEmail").is_none());
        assert!(row.get("isPrimary").is_none());
    }

    #[test]
    fn accounts_add_json_flags_keyring_failure_without_losing_the_row_shape() {
        // The keyring here is the real OS credential store (this suite has no
        // fake for it) and `accounts_add` needs a live OAuth loopback, so the
        // failure contract is pinned at the smallest testable boundary: the
        // JSON the frontend receives — full `Account` shape plus `keyring_ok`.
        let acc = account_row();
        let ok = account_json(&acc, true);
        assert_eq!(ok["keyring_ok"], json!(true));
        assert_eq!(ok["id"], "a1");
        assert_eq!(ok["account_email"], "u@example.com");
        assert_eq!(ok["status"], "connected");
        // a keyring failure still returns the row (it exists in the DB) but
        // flags the lost tokens — success with `keyring_ok: false`, not an error
        let lost = account_json(&acc, false);
        assert_eq!(lost["keyring_ok"], json!(false));
        assert_eq!(lost["id"], "a1");
        assert_eq!(lost["account_email"], "u@example.com");
        // the flag is purely additive: same keys in both cases, model shape + 1
        assert_eq!(keys(&ok), keys(&lost));
        assert_eq!(keys(&ok).len(), keys(&serde_json::to_value(&acc).unwrap()).len() + 1);
    }

    #[test]
    fn unified_account_ids_keep_the_eframe_shape_and_the_keyring_key_contract() {
        // Both shells mint through `gcalendar_native::new_account_id`, so a
        // Tauri-created row keeps the eframe shape `acc-<epoch-nanos>` and
        // stays readable by both shells (the keyring key format is unchanged).
        // The eframe binary cannot be imported into this suite; the shared
        // generator is the smallest testable boundary for the cross-shell pin.
        let id = gcalendar_native::new_account_id();
        let tail = id.trim_prefix("acc-");
        assert!(!tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()), "{id}");
        assert_eq!(
            gcalendar_native::keyring_token_key(&id),
            format!("account:{id}/oauth_tokens")
        );
    }

    #[test]
    fn events_list_window_and_emitted_keys() {
        let st = state();
        let db = &st.lock().unwrap().db;
        db.upsert_calendar(&calendar_row()).unwrap();
        db.upsert_event(&event_row("e1", dt(9, 0), dt(9, 15))).unwrap();
        // outside the requested window -> filtered out by the same SQL path
        db.upsert_event(&event_row("e2", dt(23, 30), dt(23, 45))).unwrap();

        let out = events_json(db, None, &format!("{DAY}T00:00:00Z"), &format!("{DAY}T12:00:00Z")).unwrap();
        assert_eq!(out.len(), 1);
        let e = &out[0];
        assert_eq!(
            keys(e),
            [
                "account", "allDay", "calendar", "conferences", "end", "id", "location",
                "mapsUrl", "rrule", "start", "summary"
            ]
        );
        assert_eq!(e["id"], "e1");
        assert_eq!(e["account"], "a1");
        assert_eq!(e["calendar"], "c1");
        assert_eq!(e["summary"], "Ee1");
        assert_eq!(e["allDay"], false);
        assert_eq!(e["location"], "Kyiv");
        assert_eq!(e["rrule"], "FREQ=DAILY");
        assert!(e["start"].as_str().unwrap().starts_with("2026-12-15T09:00:00"));
        assert!(e["mapsUrl"]
            .as_str()
            .unwrap()
            .starts_with("https://www.google.com/maps/search/?api=1&query="));
        // conferences carry exactly `name` + `uri` (uri is the entry_point)
        let conf = &e["conferences"][0];
        assert_eq!(keys(conf), ["name", "uri"]);
        assert_eq!(conf["name"], "Meet");
        assert_eq!(conf["uri"], "https://meet.google.com/abc-defg");
        assert!(conf.get("entry_point").is_none());

        // account filter is honoured by the same body
        let scoped = events_json(db, Some(vec!["a1".into()]), &format!("{DAY}T00:00:00Z"), &format!("{DAY}T23:59:59Z")).unwrap();
        assert_eq!(scoped.len(), 2);
        assert!(events_json(db, Some(vec!["nope".into()]), &format!("{DAY}T00:00:00Z"), &format!("{DAY}T23:59:59Z"))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn calendars_list_emits_time_zone() {
        let st = state();
        let db = &st.lock().unwrap().db;
        db.upsert_calendar(&calendar_row()).unwrap();
        let out = calendars_json(db, None).unwrap();
        assert_eq!(out.len(), 1);
        let c = &out[0];
        assert_eq!(
            keys(c),
            [
                "accessRole", "account", "accountId", "colorId", "description", "id",
                "primary", "selected", "summary", "timeZone"
            ]
        );
        assert_eq!(c["id"], "c1");
        assert_eq!(c["accountId"], "primary"); // external id
        assert_eq!(c["account"], "a1");
        assert_eq!(c["summary"], "Primary");
        assert_eq!(c["timeZone"], "Europe/Kyiv"); // the key demo mode omitted
        // D33 form fields: unset on a pulled row, camelCase colorId.
        assert!(c["description"].is_null());
        assert!(c["colorId"].is_null());
        assert_eq!(c["primary"], true);
        assert_eq!(c["selected"], true);
        // schema default role is owner; Quick Add filters owner/writer
        assert_eq!(c["accessRole"], "owner");
    }

    #[test]
    fn calendars_list_emits_description_and_color_id() {
        let st = state();
        let db = &st.lock().unwrap().db;
        let mut c = calendar_row();
        c.description = Some("Team sync notes".into());
        c.color_id = Some(7);
        db.upsert_calendar(&c).unwrap();
        let out = calendars_json(db, None).unwrap();
        assert_eq!(out[0]["description"], "Team sync notes");
        assert_eq!(out[0]["colorId"], 7);
    }

    // ---------- D33: calendar_save (form modal create/edit) ----------

    #[test]
    fn calendar_save_creates_a_local_calendar_with_the_next_free_id() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap(); // c1
        // an existing cal-local-1 forces the next free number to 2
        let mut taken = calendar_row();
        taken.id = "cal-local-1".into();
        taken.external_id = None;
        taken.is_primary = false;
        taken.provenance = Provenance::Local;
        db.upsert_calendar(&taken).unwrap();

        let id = calendar_save_in(
            &db,
            "en",
            None,
            "  Team  ",
            Some("Weekly sync notes"),
            Some(7),
            Some("Europe/Kyiv"),
        )
        .unwrap();
        assert_eq!(id, "cal-local-2");

        let cals = db.list_calendars(None).unwrap();
        let c = cals.iter().find(|c| c.id == id).unwrap();
        assert_eq!(c.summary, "Team"); // trimmed
        assert_eq!(c.description.as_deref(), Some("Weekly sync notes"));
        assert_eq!(c.color_id, Some(7));
        assert_eq!(c.time_zone.as_deref(), Some("Europe/Kyiv"));
        assert_eq!(c.account_id, "a1"); // primary account
        assert_eq!(c.provenance, Provenance::Local);
        assert!(c.external_id.is_none());
        assert!(!c.is_primary);
        assert!(c.is_selected);
        // the swatch pair lands in the bg/fg columns: slot 7 = #039BE5
        // (luminance < 0.35 → light foreground #FFFFFF)
        let (bg, fg): (String, String) = db
            .conn()
            .query_row(
                "SELECT background_color, foreground_color FROM calendars WHERE id=?1",
                rusqlite::params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(bg, gcalendar_core::palette::EVENT_HEXES[6]);
        assert_eq!(fg, gcalendar_core::palette::calendar_foreground(&bg));
        // no outbox op: calendar fields never sync back to Google
        assert!(db.pending_ops("a1").unwrap().is_empty());
    }

    #[test]
    fn calendar_save_update_preserves_identity_and_selection() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap(); // c1: Google, external "primary"
        db.set_calendar_access_role("c1", Some("writer")).unwrap();

        let id =
            calendar_save_in(&db, "en", Some("c1"), "Renamed", None, None, None).unwrap();
        assert_eq!(id, "c1");
        let c = db.list_calendars(None).unwrap().remove(0);
        assert_eq!(c.summary, "Renamed");
        assert_eq!(c.description, None);
        assert_eq!(c.color_id, None);
        // identity + flags + access role survive the in-place edit
        assert_eq!(c.external_id.as_deref(), Some("primary"));
        assert_eq!(c.provenance, Provenance::Google);
        assert!(c.is_primary);
        assert!(c.is_selected);
        assert_eq!(db.calendar_access_role("c1").unwrap().as_deref(), Some("writer"));
    }

    #[test]
    fn calendar_save_rejects_blank_name_and_out_of_range_color() {
        let db = db_with_account();
        assert_eq!(
            calendar_save_in(&db, "en", None, "   ", None, None, None).unwrap_err(),
            "summary is required"
        );
        // 0.11.0: custom colour ids (12+) are valid; slot 0 is not.
        let stored = calendar_save_in(&db, "en", None, "X", None, Some(12), None).unwrap();
        db.remove_calendar(&stored).unwrap();
        assert_eq!(
            calendar_save_in(&db, "en", None, "X", None, Some(0), None).unwrap_err(),
            "color_id must be within the 11-color Google palette"
        );
        // nothing was stored
        assert!(db.list_calendars(None).unwrap().is_empty());
    }

    #[test]
    fn calendar_save_update_of_unknown_or_deleted_id_fails() {
        let db = db_with_account();
        assert!(
            calendar_save_in(&db, "en", Some("nope"), "X", None, None, None)
                .unwrap_err()
                .contains("calendar not found")
        );
        // a removed calendar is not editable through the form
        db.upsert_calendar(&calendar_row()).unwrap();
        db.remove_calendar("c1").unwrap();
        assert!(
            calendar_save_in(&db, "en", Some("c1"), "X", None, None, None)
                .unwrap_err()
                .contains("calendar not found")
        );
    }

    #[test]
    fn calendar_save_requires_an_account_to_create_into() {
        let db = Db::open_in_memory().unwrap(); // no accounts at all
        assert_eq!(
            calendar_save_in(&db, "en", None, "X", None, None, None).unwrap_err(),
            "no account to create a calendar in"
        );
    }

    #[test]
    fn calendar_save_command_round_trips_through_the_store() {
        let db = db_with_account();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();
        let id = calendar_save(
            s.clone(),
            None,
            "Team".into(),
            Some("notes".into()),
            Some(4),
            Some("Europe/Kyiv".into()),
        )
        .unwrap();
        assert_eq!(id, "cal-local-1");
        let out = with_db(&app, |db| calendars_json(db, None).unwrap());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["summary"], "Team");
        assert_eq!(out[0]["description"], "notes");
        assert_eq!(out[0]["colorId"], 4);
        // blank name is refused at the command boundary too
        assert_eq!(
            calendar_save(s.clone(), None, " ".into(), None, None, None).unwrap_err(),
            "summary is required"
        );
    }

    #[test]
    fn calendars_list_emits_writer_and_reader_access_roles() {
        let st = state();
        let db = &st.lock().unwrap().db;
        db.upsert_calendar(&calendar_row()).unwrap();
        db.set_calendar_access_role("c1", Some("writer")).unwrap();
        assert_eq!(calendars_json(db, None).unwrap()[0]["accessRole"], "writer");
        db.set_calendar_access_role("c1", Some("reader")).unwrap();
        assert_eq!(calendars_json(db, None).unwrap()[0]["accessRole"], "reader");
        db.set_calendar_access_role("c1", Some("owner")).unwrap();
        assert_eq!(calendars_json(db, None).unwrap()[0]["accessRole"], "owner");
    }

    #[test]
    fn quick_add_parse_returns_nlp_receipt_and_fields() {
        let app = mock_app(db_with_account());
        let s = app.state::<Mutex<AppState>>();
        let parse = |text: &str, mode: Option<&str>| {
            quick_add_parse(s.clone(), text.to_string(), mode.map(str::to_string)).unwrap()
        };
        assert_eq!(parse("", None), Value::Null);
        assert_eq!(parse("Anything", Some("all_day")), Value::Null);
        // "tomorrow 9:00" parses a concrete date-time and strips it from title
        let row = parse("tomorrow 9:00 standup", Some("time"));
        assert!(row["receipt"].as_str().unwrap().contains("9:00"));
        assert_eq!(row["confidence"], "medium");
        assert_eq!(row["title"], "standup");
        assert!(row["start"].is_string());
        assert!(row["end"].is_string());
        assert_eq!(row["allDay"], false);
        // day-word-only input is an all-day receipt with a concrete start
        let day = parse("tomorrow", None);
        assert_eq!(day["allDay"], true);
        assert_eq!(day["confidence"], "high");
    }

    #[test]
    fn sync_status_reports_pending_count_and_state() {
        let st = state();
        let db = &st.lock().unwrap().db;
        db.enqueue("a1", "event", "e1", "insert", "k1", None, None, 0).unwrap();
        db.enqueue("a1", "event", "e2", "update", "k2", None, None, 0).unwrap();

        let v = sync_status_json(db, "a1").unwrap();
        assert_eq!(keys(&v), ["pending", "state"]);
        assert_eq!(v["pending"].as_i64(), Some(2)); // number, not string
        assert_eq!(v["state"], "connected"); // lowercase enum
        assert!(v["state"].as_str().unwrap().to_lowercase() == v["state"].as_str().unwrap());

        let unknown = sync_status_json(db, "nope").unwrap();
        assert_eq!(unknown["pending"].as_i64(), Some(0));
        assert!(unknown["state"].is_null());
    }

    #[test]
    fn conflicts_list_and_resolve_keep_local() {
        let st = state();
        let db = &st.lock().unwrap().db;
        db.put_conflict(&gcalendar_core::policy::ConflictRecord {
            id: "k1".into(),
            account_id: "a1".into(),
            entity: "event:e1".into(),
            reason: "both changed".into(),
            local_json: "{\"summary\":\"local\"}".into(),
            remote_json: "{\"summary\":\"remote\"}".into(),
            created_at: dt(9, 0),
            expires_at: dt(9, 0) + chrono::Duration::days(30),
        })
        .unwrap();

        let list = conflicts_json(db, Some("a1")).unwrap();
        assert_eq!(list.len(), 1);
        let c = &list[0];
        assert_eq!(keys(c), ["account", "entity", "expiresAt", "id", "reason"]);
        assert_eq!(c["id"], "k1");
        assert_eq!(c["account"], "a1");
        assert_eq!(c["entity"], "event:e1");
        assert_eq!(c["reason"], "both changed");
        // created 2026-12-15T09:00:00Z + 30-day retention (spec §5.6)
        assert!(c["expiresAt"].as_str().unwrap().starts_with("2027-01-14T09:00:00"));

        resolve_conflict_in(db, "k1", true).unwrap();
        assert!(conflicts_json(db, None).unwrap().is_empty());
        // keep-local re-enqueued exactly one outbox op carrying the local snapshot
        let ops = db.pending_ops("a1").unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].1, "event");
        assert_eq!(ops[0].3, "update");
        assert_eq!(ops[0].4.as_deref(), Some("{\"summary\":\"local\"}"));
        // unknown id is an error, not a silent no-op
        assert_eq!(resolve_conflict_in(db, "k1", true).unwrap_err(), "no such conflict");
    }

    #[test]
    fn settings_round_trip_drives_locale() {
        let st = state();
        let db = &st.lock().unwrap().db;
        // `settings_get` / `settings_update` are these two Db calls
        assert_eq!(db.setting("ui_locale").unwrap(), None);
        db.set_setting("ui_locale", "uk").unwrap();
        assert_eq!(db.setting("ui_locale").unwrap().as_deref(), Some("uk"));
        db.set_setting("ui_locale", "de").unwrap(); // INSERT OR REPLACE, no dup
        assert_eq!(db.setting("ui_locale").unwrap().as_deref(), Some("de"));
        assert_eq!(db.setting("missing").unwrap(), None);
        // the shell reads the same key when it builds its state
        assert_eq!(AppState::new(db_with_account()).locale(), "en");
        let stored = Db::open_in_memory().unwrap();
        stored.set_setting("ui_locale", "de").unwrap();
        assert_eq!(AppState::new(stored).locale(), "de");
    }

    #[test]
    fn locale_list_matches_the_frontend_catalog() {
        assert_eq!(locale_list(), vec!["en", "ru", "uk", "de"]);
    }

    #[test]
    fn command_errors_follow_the_active_locale() {
        let app = mock_app(db_with_account());
        let s = app.state::<Mutex<AppState>>();
        locale_set(s.clone(), "ru".into()).unwrap();

        assert_eq!(
            events_update(s.clone(), "a1".into(), json!({"summary": "No id"}))
                .unwrap_err(),
            "требуется идентификатор"
        );
        assert_eq!(
            resolve_conflict(s.clone(), "missing".into(), None).unwrap_err(),
            "конфликт не найден"
        );
        assert_eq!(
            accounts_get_status(s.clone(), "missing".into()).unwrap_err(),
            "аккаунт не найден"
        );
        assert_eq!(
            events_delete(s.clone(), "a1".into(), "missing".into(), None).unwrap_err(),
            "событие не найдено"
        );

        // Quick Add uses the same validation mapping as the eframe shell.
        let validation = quick_add(
            s.clone(),
            "time".into(),
            "a1".into(),
            "c1".into(),
            "   ".into(),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(validation, "название обязательно");
        assert_eq!(
            validation,
            gcalendar_i18n::tr("ru", "validation.summary").unwrap()
        );

        let file = std::env::temp_dir().join(format!("gcal-shell-i18n-{}.txt", uuid_v4()));
        std::fs::write(&file, b"x").unwrap();
        let path = file.to_string_lossy().to_string();
        assert_eq!(
            sync_backup(s.clone(), Some(path.clone())).unwrap_err(),
            format!("не каталог: {path}")
        );
        let _ = std::fs::remove_file(&file);

        // OAuth paths are not practical to force in this suite; pin their
        // stable catalog mappings at the same helper boundary.
        assert_eq!(
            localize_error("ru", "no free loopback port"),
            "нет свободного локального порта"
        );
        assert_eq!(
            localize_error(
                "ru",
                "userinfo: could not resolve the signed-in profile"
            ),
            "не удалось получить профиль вошедшего пользователя"
        );
        assert_eq!(
            tr_msg("ru", "err.network", &["offline"]),
            "ошибка сети: offline"
        );
    }

    #[test]
    fn quick_add_time_mode_stores_timed_event() {
        let st = state();
        let db = &st.lock().unwrap().db;
        let id = quick_add_in_locale(
            "en",
            db,
            "time",
            "a1",
            "c1",
            "Standup",
            Some("2026-12-15T09:00:00Z"),
            Some("2026-12-15T09:45:00Z"),
            Some("Room"),
            None,
            None,
            None,
        )
        .unwrap();
        assert!(!id.is_empty());
        let e = find_event(db, &id).unwrap();
        assert_eq!(e.summary, "Standup");
        assert_eq!(e.account_id, "a1");
        assert_eq!(e.calendar_id, "c1");
        assert_eq!(e.location.as_deref(), Some("Room"));
        assert!(!e.all_day);
        assert_eq!(e.reminders.len(), 0);
        assert_eq!((e.end - e.start).num_minutes(), 45);
        // one outbox op per quick add
        assert_eq!(db.pending_ops("a1").unwrap().len(), 1);
    }

    #[test]
    fn quick_add_all_day_mode_sets_all_day_flag() {
        let st = state();
        let db = &st.lock().unwrap().db;
        let id = quick_add_in(db, "all_day", "a1", "c1", "Holiday", Some("2026-12-15T00:00:00Z"), None).unwrap();
        let e = find_event(db, &id).unwrap();
        assert!(e.all_day);
        assert_eq!(e.reminders.len(), 0);
        // all-day spans exactly one day and ignores the omitted end
        assert_eq!((e.end - e.start).num_days(), 1);
    }

    #[test]
    fn quick_add_task_mode_and_default_windows() {
        let st = state();
        let db = &st.lock().unwrap().db;
        db.upsert_task_list(&gcalendar_core::models::TaskList {
            id: "tl1".into(),
            account_id: "a1".into(),
            external_id: None,
            title: "Tasks".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        // D16 task mode creates a task in the picked list (due/notes carried),
        // never an event row.
        let id = quick_add_in_locale(
            "en",
            db,
            "task",
            "a1",
            "c1",
            "Ship",
            None,
            None,
            Some("Office"),
            Some("tl1"),
            Some("pack it"),
            Some("2026-12-15T10:00:00Z"),
        )
        .unwrap();
        assert!(find_event(db, &id).is_err());
        let tasks = db.list_tasks("tl1").unwrap();
        let task = tasks.iter().find(|t| t.id == id).unwrap();
        assert_eq!(task.title, "Ship");
        assert_eq!(task.notes.as_deref(), Some("pack it"));
        assert_eq!(task.due, Some(dt(10, 0)));
        assert_eq!(db.pending_ops("a1").unwrap().len(), 1);

        // no bounds at all: mode-driven default durations
        let timed = find_event(db, &quick_add_in(db, "time", "a1", "c1", "T", None, None).unwrap()).unwrap();
        assert_eq!((timed.end - timed.start).num_minutes(), 30);
        let day = find_event(db, &quick_add_in(db, "all_day", "a1", "c1", "A", None, None).unwrap()).unwrap();
        assert!(day.all_day);
        assert_eq!((day.end - day.start).num_days(), 1);
        assert_eq!(db.pending_ops("a1").unwrap().len(), 3);
    }

    #[test]
    fn commands_read_the_same_state_through_the_guard() {
        // the `#[tauri::command]` wrappers must not diverge from the bodies
        let app = tauri::test::mock_builder()
            .manage(Mutex::new(AppState::new(db_with_account())))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let s = app.state::<Mutex<AppState>>();

        assert_eq!(accounts_list(s.clone()).unwrap().len(), 1);
        assert_eq!(locale_list().len(), 4);
        assert!(calendars_list(s.clone(), None).unwrap().is_empty());
        assert!(events_list(
            s.clone(),
            None,
            format!("{DAY}T00:00:00Z"),
            format!("{DAY}T23:59:59Z")
        )
        .unwrap()
        .is_empty());

        // settings_get / settings_update / locale_set share the settings table
        assert_eq!(settings_get(s.clone(), "ui_locale".into()).unwrap(), None);
        settings_update(s.clone(), "ui_locale".into(), "de".into()).unwrap();
        assert_eq!(
            settings_get(s.clone(), "ui_locale".into()).unwrap().as_deref(),
            Some("de")
        );
        assert_eq!(locale_set(s.clone(), "uk-UA".into()).unwrap(), "uk");
        assert_eq!(s.lock().unwrap().locale(), "uk");

        // quick_add then events_list, end to end through the wrappers
        let id = quick_add(
            s.clone(),
            "time".into(),
            "a1".into(),
            "c1".into(),
            "Via wrapper".into(),
            Some(format!("{DAY}T09:00:00Z")),
            Some(format!("{DAY}T09:30:00Z")),
            Some("Room".into()),
            None,
            None,
            None,
        )
        .unwrap();
        assert!(!id.is_empty());
        let evs = events_list(
            s.clone(),
            Some(vec!["a1".into()]),
            format!("{DAY}T00:00:00Z"),
            format!("{DAY}T23:59:59Z"),
        )
        .unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0]["id"], id.clone());
        assert_eq!(evs[0]["summary"], "Via wrapper");
        assert_eq!(sync_status(s.clone(), "a1".into()).unwrap()["pending"], 1);
        assert_eq!(keys(&sync_status(s, "nope".into()).unwrap()), ["pending", "state"]);
    }

    // ---------- event write commands: wrapper -> body -> outbox ----------

    #[test]
    fn events_create_validates_then_stores_and_queues_insert() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();

        let id = events_create(
            s.clone(),
            "a1".into(),
            "c1".into(),
            json!({"summary": "Created", "start": "2026-12-15T10:00:00Z", "end": "2026-12-15T10:30:00Z"}),
        )
        .unwrap();
        let e = with_db(&app, |db| find_event(db, &id)).unwrap();
        assert_eq!(e.summary, "Created");
        assert_eq!((e.end - e.start).num_minutes(), 30);
        // the command layer owns identity: account/calendar come from args, not payload
        assert_eq!((e.account_id.as_str(), e.calendar_id.as_str()), ("a1", "c1"));
        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 1);
        assert_eq!((ops[0].0.as_str(), ops[0].1.as_str(), ops[0].2.as_str()), ("event", id.as_str(), "insert"));
        let payload: Value = serde_json::from_str(ops[0].3.as_deref().unwrap()).unwrap();
        assert_eq!(payload["calendarId"], "c1");
        assert_eq!(payload["summary"], "Created");

        // validation runs before any write: an empty summary never reaches the store
        let err = events_create(
            s,
            "a1".into(),
            "c1".into(),
            json!({"summary": "  ", "start": "2026-12-15T10:00:00Z", "end": "2026-12-15T10:30:00Z"}),
        )
        .unwrap_err();
        assert_eq!(err, "summary is required");
        assert_eq!(
            with_db(&app, |db| db
                .list_events(None, chrono::DateTime::<chrono::Utc>::MIN_UTC, chrono::DateTime::<chrono::Utc>::MAX_UTC)
                .unwrap()
                .len()),
            1
        );
    }

    #[test]
    fn events_update_requires_id_and_queues_update() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        db.upsert_event(&event_row("e1", dt(9, 0), dt(9, 30))).unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();

        events_update(
            s.clone(),
            "a1".into(),
            json!({"id": "e1", "externalId": "g-e1", "calendarId": "c1", "summary": "Renamed", "start": "2026-12-15T11:00:00Z", "end": "2026-12-15T11:45:00Z"}),
        )
        .unwrap();
        let e = with_db(&app, |db| find_event(db, "e1")).unwrap();
        assert_eq!(e.summary, "Renamed");
        assert_eq!((e.end - e.start).num_minutes(), 45);
        assert_eq!(e.external_id.as_deref(), Some("g-e1")); // identity survives when the payload echoes it

        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 1);
        assert_eq!((ops[0].0.as_str(), ops[0].1.as_str(), ops[0].2.as_str()), ("event", "e1", "update"));

        // no id, no update: the command refuses instead of creating a duplicate
        assert_eq!(
            events_update(s, "a1".into(), json!({"summary": "No id"})).unwrap_err(),
            "id required"
        );
    }

    #[test]
    fn events_delete_soft_deletes_and_queues_delete_with_external_id() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        db.upsert_event(&event_row("e1", dt(9, 0), dt(9, 30))).unwrap();
        let app = mock_app(db);

        events_delete(
            app.state::<Mutex<AppState>>().clone(),
            "a1".into(),
            "e1".into(),
            Some("g-e1".into()),
        )
        .unwrap();

        // gone from every read path (deleted_at IS NULL), still a local row for history
        assert!(with_db(&app, |db| find_event(db, "e1")).is_err());
        let row = with_db(&app, |db| {
            db.conn()
                .query_row("SELECT deleted_at FROM events WHERE id=?1", rusqlite::params!["e1"], |r| r.get::<_, Option<String>>(0))
                .unwrap()
        });
        assert!(row.is_some());

        // the Google op names the remote id, not the local one (spec §5.6)
        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 1);
        assert_eq!((ops[0].0.as_str(), ops[0].1.as_str(), ops[0].2.as_str()), ("event", "g-e1", "delete"));
        assert_eq!(ops[0].3.as_deref(), Some(r#"{"calendarId":"primary"}"#));
    }

    #[test]
    fn events_move_changes_calendar_and_queues_a_move_op() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        add_calendar(&db, "c2", "a1");
        db.upsert_event(&event_row("e1", dt(9, 0), dt(9, 30))).unwrap();
        let app = mock_app(db);

        events_move(
            app.state::<Mutex<AppState>>().clone(),
            "e1".into(),
            "c2".into(),
        )
        .unwrap();

        let (e, remaining) = with_db(&app, |db| (
            find_event(db, "e1").unwrap(),
            events_json(db, None, &format!("{DAY}T00:00:00Z"), &format!("{DAY}T23:59:59Z")).unwrap(),
        ));
        assert_eq!(e.calendar_id, "c2");
        // a move keeps the same local and remote identity (only the calendar changes)
        assert_eq!((e.id.as_str(), e.account_id.as_str(), e.external_id.as_deref()), ("e1", "a1", Some("g-e1")));
        assert_eq!(remaining.len(), 1);

        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 1);
        assert_eq!((ops[0].0.as_str(), ops[0].1.as_str(), ops[0].2.as_str()), ("event", "g-e1", "move"));
        let payload: Value = serde_json::from_str(ops[0].3.as_deref().unwrap()).unwrap();
        assert_eq!(payload["calendarId"], "c1"); // source
        assert_eq!(payload["destination"], "c2");

        // unknown id is an error, not a silent success
        assert_eq!(
            events_move(app.state::<Mutex<AppState>>(), "nope".into(), "c2".into()).unwrap_err(),
            "event not found"
        );
    }

    #[test]
    fn events_copy_across_accounts_gives_the_copy_a_fresh_identity() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        add_account(&db, "a2", "c2", AccountStatus::Connected);
        db.upsert_event(&event_row("e1", dt(9, 0), dt(9, 30))).unwrap();
        let app = mock_app(db);

        let new_id = events_copy(
            app.state::<Mutex<AppState>>().clone(),
            "e1".into(),
            "c2".into(),
            "a2".into(),
        )
        .unwrap();
        assert!(!new_id.is_empty());
        assert_ne!(new_id, "e1");

        let (copy, orig) = with_db(&app, |db| (find_event(db, &new_id).unwrap(), find_event(db, "e1").unwrap()));
        assert_eq!((copy.account_id.as_str(), copy.calendar_id.as_str()), ("a2", "c2"));
        assert_eq!(copy.summary, "Ee1"); // content carries over
        assert!(copy.external_id.is_none()); // until it gets its own Google id
        assert!(copy.etag.is_none());
        // the original is untouched
        assert_eq!((orig.account_id.as_str(), orig.calendar_id.as_str()), ("a1", "c1"));

        // the copy is queued in the *destination* account only
        let ops = outbox(&app, "a2");
        assert_eq!(ops.len(), 1);
        assert_eq!((ops[0].0.as_str(), ops[0].1.as_str(), ops[0].2.as_str()), ("event", new_id.as_str(), "insert"));
        assert!(outbox(&app, "a1").is_empty());
    }

    #[test]
    fn events_split_series_writes_one_transaction_group() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        // A Google-sourced recurring master (external_id Some): the detached
        // `this` / `new_master` rows must not inherit that identity, or the
        // insert collides with the master under ux_events_account_external.
        let master = event_row("m1", dt(15, 9), dt(15, 9) + chrono::Duration::minutes(30));
        assert!(master.external_id.is_some());
        db.upsert_event(&master).unwrap();
        let app = mock_app(db);

        events_split_series(
            app.state::<Mutex<AppState>>().clone(),
            "a1".into(),
            "m1".into(),
            "2026-12-16T09:00:00Z".into(),
            // the new master's fields come from the payload, rrule included
            json!({"summary": "Edited", "rrule": "FREQ=DAILY", "start": "2026-12-16T09:00:00Z", "end": "2026-12-16T09:30:00Z"}),
        )
        .unwrap();

        let (this, next) = with_db(&app, |db| (find_event(db, "m1-this").unwrap(), find_event(db, "m1-next").unwrap()));
        // `this` is a single detached occurrence of the old series (FR-7)
        assert!(this.rrule.is_none());
        assert_eq!(this.recurring_event_id.as_deref(), Some("m1"));
        assert_eq!(this.summary, "Em1"); // the master's own text, unchanged
        assert_eq!(this.start, chrono::DateTime::parse_from_rfc3339("2026-12-16T09:00:00Z").unwrap());
        assert_eq!((this.end - this.start).num_minutes(), 30); // duration preserved
        assert!(this.external_id.is_none());
        // the new master continues from the cut with the edits applied
        assert_eq!(next.summary, "Edited");
        assert!(next.external_id.is_none());
        let rr = next.rrule.as_deref().unwrap();
        assert!(rr.starts_with("FREQ=DAILY;UNTIL=20261216T090000Z"), "series not closed at the cut: {rr}");
        assert!(!rr.contains(";;"), "doubled separator in rrule: {rr}");
        assert!(next.recurring_event_id.is_none());
        // the master row itself is left alone: `this`/`new_master` carry the split
        let (master, remaining) = with_db(&app, |db| (
            find_event(db, "m1").unwrap(),
            db.list_events(None, chrono::DateTime::<chrono::Utc>::MIN_UTC, chrono::DateTime::<chrono::Utc>::MAX_UTC).unwrap().len(),
        ));
        assert_eq!(master.external_id.as_deref(), Some("g-m1"));
        assert_eq!(master.rrule.as_deref(), Some("FREQ=DAILY"));
        assert_eq!(remaining, 3); // master + this + new master

        // both steps share one tx group and an explicit step order (spec §5.6)
        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0].1, "m1-this");
        assert_eq!(ops[1].1, "m1-next");
        assert!(ops[0].4.is_some() && ops[0].4 == ops[1].4, "split steps must share a tx group");
        assert_eq!((ops[0].5, ops[1].5), (0, 1));
        assert!(ops.iter().all(|o| o.2 == "insert"));
    }

    #[test]
    fn events_split_series_keeps_series_rrule_when_edit_omits_it() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        let master = event_row("m2", dt(15, 9), dt(15, 9) + chrono::Duration::minutes(30));
        db.upsert_event(&master).unwrap();
        let app = mock_app(db);

        // The editor payload changes only the summary; the recurrence must
        // survive on the continuation master instead of turning into a one-off.
        events_split_series(
            app.state::<Mutex<AppState>>().clone(),
            "a1".into(),
            "m2".into(),
            "2026-12-16T09:00:00Z".into(),
            json!({"summary": "Renamed"}),
        )
        .unwrap();

        let next = with_db(&app, |db| find_event(db, "m2-next")).unwrap();
        assert_eq!(next.summary, "Renamed");
        assert_eq!(
            next.rrule.as_deref(),
            Some("FREQ=DAILY;UNTIL=20261216T090000Z")
        );
        assert_eq!((next.end - next.start).num_minutes(), 30);
    }

    #[test]
    fn events_update_keeps_google_identity_and_fields_the_payload_omits() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        let mut row = event_row("e1", dt(15, 9), dt(15, 9) + chrono::Duration::minutes(30));
        row.etag = Some("etag-1".into());
        row.attendees = vec![gcalendar_core::models::Attendee {
            email: "ana@example.com".into(),
            display_name: Some("Ana".into()),
            response_status: Some("accepted".into()),
            optional: false,
        }];
        row.organizer = Some("boss@example.com".into());
        row.recurring_event_id = Some("series-9".into());
        row.original_start_time = Some("20261215T150000Z".into());
        row.start_timezone = Some("Europe/Kyiv".into());
        row.end_timezone = Some("Europe/Kyiv".into());
        row.exdates = vec!["20261222T150000Z".into()];
        row.rdates = vec!["20261224T150000Z".into()];
        row.status = gcalendar_core::models::EventStatus::Tentative;
        row.visibility = gcalendar_core::models::Visibility::Public;
        row.color_id = Some(7);
        row.reminders = vec![gcalendar_core::models::Reminder {
            method: gcalendar_core::models::ReminderMethod::Popup,
            amount: 10,
            unit: gcalendar_core::models::ReminderUnit::Minute,
        }];
        db.upsert_event(&row).unwrap();
        let app = mock_app(db);

        // A plain UI edit: no externalId, no etag, no attendees, no calendarId,
        // no organizer, no recurrence details, no timezone, no status/visibility.
        events_update(
            app.state::<Mutex<AppState>>().clone(),
            "a1".into(),
            json!({"id": "e1", "summary": "Renamed", "start": "2026-12-15T11:00:00Z", "end": "2026-12-15T11:45:00Z"}),
        )
        .unwrap();

        let e = with_db(&app, |db| find_event(db, "e1")).unwrap();
        assert_eq!(e.summary, "Renamed");
        assert_eq!(e.external_id.as_deref(), Some("g-e1"));
        assert_eq!(e.etag.as_deref(), Some("etag-1"));
        // the calendar falls back to the stored row when the payload omits it
        assert_eq!(e.calendar_id, "c1");
        assert_eq!(e.attendees.len(), 1);
        assert_eq!(e.attendees[0].email, "ana@example.com");
        assert_eq!(e.organizer.as_deref(), Some("boss@example.com"));
        assert_eq!(e.recurring_event_id.as_deref(), Some("series-9"));
        assert_eq!(e.original_start_time.as_deref(), Some("20261215T150000Z"));
        assert_eq!(e.start_timezone.as_deref(), Some("Europe/Kyiv"));
        assert_eq!(e.end_timezone.as_deref(), Some("Europe/Kyiv"));
        assert_eq!(e.exdates, vec!["20261222T150000Z".to_string()]);
        assert_eq!(e.rdates, vec!["20261224T150000Z".to_string()]);
        assert_eq!(e.status, gcalendar_core::models::EventStatus::Tentative);
        assert_eq!(e.visibility, gcalendar_core::models::Visibility::Public);
        assert_eq!(e.color_id, Some(7));
        assert_eq!(e.reminders.len(), 1);
        assert_eq!(e.reminders[0].minutes_before(), 10);
        assert_eq!(e.rrule.as_deref(), Some("FREQ=DAILY"));
        assert_eq!(e.description.as_deref(), Some("desc"));
        // the conference link survives a rename too
        assert_eq!(e.conferences.len(), 1);
        assert_eq!(e.conferences[0].name, "Meet");

        // An omitted window keeps the stored one: a rename must not collapse
        // the event into the epoch (or reset the day flag).
        events_update(
            app.state::<Mutex<AppState>>().clone(),
            "a1".into(),
            json!({"id": "e1", "summary": "Renamed again"}),
        )
        .unwrap();
        let e = with_db(&app, |db| find_event(db, "e1")).unwrap();
        assert_eq!(e.summary, "Renamed again");
        assert_eq!(e.start, chrono::DateTime::parse_from_rfc3339("2026-12-15T11:00:00Z").unwrap());
        assert_eq!((e.end - e.start).num_minutes(), 45);
        assert!(!e.all_day);

        // An explicit empty list clears (the merge only fills omitted keys).
        events_update(
            app.state::<Mutex<AppState>>().clone(),
            "a1".into(),
            json!({"id": "e1", "summary": "Cleared", "exdates": [], "reminders": []}),
        )
        .unwrap();
        let e = with_db(&app, |db| find_event(db, "e1")).unwrap();
        assert!(e.exdates.is_empty());
        assert!(e.reminders.is_empty());
        // ...while omitted keys still survive
        assert_eq!(e.rdates, vec!["20261224T150000Z".to_string()]);
    }

    // ---------- accounts getStatus / remove / setPrimary ----------

    #[test]
    fn accounts_get_status_reports_health_and_never_tokens() {
        let db = db_with_account();
        add_account(&db, "a2", "c2", AccountStatus::Reauth);
        db.enqueue("a1", "event", "e1", "insert", "k1", None, None, 0).unwrap();
        db.set_setting("last_sync:a1", "2026-12-15T08:00:00Z").unwrap();
        let app = mock_app(db);

        let v = accounts_get_status(app.state::<Mutex<AppState>>().clone(), "a1".into()).unwrap();
        assert_eq!(
            keys(&v),
            ["email", "id", "lastSync", "pendingChanges", "primary", "state"]
        );
        assert_eq!(v["id"], "a1");
        assert_eq!(v["email"], "u@example.com");
        assert_eq!(v["primary"], true);
        assert_eq!(v["state"], "connected");
        assert_eq!(v["pendingChanges"].as_i64(), Some(1));
        assert_eq!(v["lastSync"], "2026-12-15T08:00:00Z");
        // no credential material leaks through IPC
        for leaked in ["tokens", "token", "refresh", "secret", "oauth"] {
            assert!(!v.as_object().unwrap().keys().any(|k| k.contains(leaked)), "leaked {leaked}");
        }

        // per-account state is the account's own, not the primary's
        let other = accounts_get_status(app.state::<Mutex<AppState>>().clone(), "a2".into()).unwrap();
        assert_eq!(other["state"], "reauth");
        assert_eq!(other["primary"], false);
        assert!(other["lastSync"].is_null()); // never synced
        assert_eq!(other["pendingChanges"].as_i64(), Some(0));

        assert_eq!(
            accounts_get_status(app.state::<Mutex<AppState>>(), "nope".into()).unwrap_err(),
            "no such account"
        );
    }

    #[test]
    fn accounts_remove_cascades_and_set_primary_keeps_one_primary() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        add_account(&db, "a2", "c2", AccountStatus::Connected);
        db.upsert_event(&event_row_in("e1", "a1", "c1", dt(9, 0), dt(9, 30))).unwrap();
        db.upsert_event(&event_row_in("e2", "a2", "c2", dt(10, 0), dt(10, 30))).unwrap();
        db.enqueue("a2", "event", "e2", "insert", "k1", None, None, 0).unwrap();
        let app = mock_app(db);

        // remove is destructive for that account's rows only (spec §5.5)
        accounts_remove(app.state::<Mutex<AppState>>().clone(), "a2".into()).unwrap();
        let accs = with_db(&app, |db| accounts_json(db).unwrap());
        assert_eq!(accs.iter().map(|a| a.id.clone()).collect::<Vec<_>>(), vec!["a1".to_string()]);
        let (e2, e1, cals) = with_db(&app, |db| (find_event(db, "e2"), find_event(db, "e1"), calendars_json(db, None).unwrap().len()));
        assert!(e2.is_err()); // its events went with it
        assert!(e1.is_ok());
        assert_eq!(cals, 1);
        assert!(outbox(&app, "a2").is_empty());

        // setPrimary flips exactly one row
        accounts_set_primary(app.state::<Mutex<AppState>>().clone(), "a1".into()).unwrap();
        let accs = with_db(&app, |db| accounts_json(db).unwrap());
        assert_eq!(accs.iter().filter(|a| a.is_primary).count(), 1);
    }

    // ---------- tasks ----------

    #[test]
    fn tasks_wrappers_round_trip_and_queue_task_updates() {
        let db = db_with_account();
        db.upsert_task_list(&gcalendar_core::models::TaskList {
            id: "tl1".into(),
            account_id: "a1".into(),
            external_id: Some("ext-tl".into()),
            title: "Errands".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();

        let lists = task_lists_list(s.clone()).unwrap();
        assert_eq!(lists.len(), 1);
        assert_eq!(keys(&lists[0]), ["account", "externalId", "id", "title"]);
        assert_eq!(lists[0]["title"], "Errands");
        assert_eq!(lists[0]["account"], "a1");

        tasks_set(s.clone(), "a1".into(), "tl1".into(), "t1".into(), "Buy milk".into(), false).unwrap();
        let tasks = tasks_list(s.clone(), "tl1".into()).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(keys(&tasks[0]), ["done", "due", "id", "parent", "title"]);
        assert_eq!(tasks[0]["title"], "Buy milk");
        assert_eq!(tasks[0]["done"], false);
        assert!(tasks[0]["due"].is_null());
        assert!(tasks[0]["parent"].is_null());

        // same id, now completed: the wrapper updates in place, it never duplicates
        tasks_set(s.clone(), "a1".into(), "tl1".into(), "t1".into(), "Buy milk".into(), true).unwrap();
        let tasks = tasks_list(s.clone(), "tl1".into()).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0]["done"], true);

        // each call queued one task op carrying the Google status spelling
        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 2);
        assert!(ops.iter().all(|o| (&*o.0, &*o.2) == ("task", "update")));
        let first: Value = serde_json::from_str(ops[0].3.as_deref().unwrap()).unwrap();
        assert_eq!(first["taskListId"], "tl1");
        assert_eq!(first["title"], "Buy milk");
        assert_eq!(first["status"], "needsAction");
        let second: Value = serde_json::from_str(ops[1].3.as_deref().unwrap()).unwrap();
        assert_eq!(second["status"], "completed");

        // an unknown list reads as empty rather than an error
        assert!(tasks_list(s, "nope".into()).unwrap().is_empty());
    }

    #[test]
    fn tasks_snooze_advances_due_and_queues_update() {
        let db = db_with_account();
        db.upsert_task_list(&gcalendar_core::models::TaskList {
            id: "tl1".into(),
            account_id: "a1".into(),
            external_id: None,
            title: "Errands".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        let due = chrono::DateTime::parse_from_rfc3339("2026-12-15T09:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        db.upsert_task(&gcalendar_core::models::Task {
            id: "t1".into(),
            account_id: "a1".into(),
            task_list_id: "tl1".into(),
            external_id: None,
            title: "Buy milk".into(),
            notes: None,
            status: gcalendar_core::models::TaskStatus::NeedsAction,
            due: Some(due),
            parent_task_id: None,
            position: None,
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();

        // step 0 = first rung of the task ladder = +1h (time-of-day preserved)
        tasks_snooze(s.clone(), "t1".into(), 0).unwrap();
        let tasks = tasks_list(s.clone(), "tl1".into()).unwrap();
        let new_due = tasks[0]["due"].as_str().unwrap();
        assert_eq!(
            chrono::DateTime::parse_from_rfc3339(new_due).unwrap(),
            due + chrono::Duration::hours(1)
        );
        // durable outbox op for Google carrying the new due
        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 1);
        assert_eq!((ops[0].0.as_str(), ops[0].2.as_str()), ("task", "update"));
        let payload: Value = serde_json::from_str(ops[0].3.as_deref().unwrap()).unwrap();
        assert_eq!(payload["due"], "2026-12-15T10:00:00+00:00");
        // unknown task id → error, no op queued beyond the first
        assert!(tasks_snooze(s, "ghost".into(), 0).is_err());
        assert_eq!(outbox(&app, "a1").len(), 1);
    }

    #[test]
    fn conflicts_resolve_discard_side_removes_without_reenqueueing() {
        let db = db_with_account();
        db.put_conflict(&gcalendar_core::policy::ConflictRecord {
            id: "k1".into(),
            account_id: "a1".into(),
            entity: "event:e1".into(),
            reason: "both changed".into(),
            local_json: "{\"summary\":\"local\"}".into(),
            remote_json: "{\"summary\":\"remote\"}".into(),
            created_at: dt(9, 0),
            expires_at: dt(9, 0) + chrono::Duration::days(30),
        })
        .unwrap();
        let app = mock_app(db);

        // keep_local=false accepts the remote version: nothing is pushed back
        conflicts_resolve(app.state::<Mutex<AppState>>().clone(), "k1".into(), false).unwrap();
        assert!(with_db(&app, |db| conflicts_json(db, None).unwrap()).is_empty());
        assert!(outbox(&app, "a1").is_empty());
    }

    #[test]
    fn calendars_list_filter_falls_back_to_all_accounts() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        add_account(&db, "a2", "c2", AccountStatus::Connected);
        let app = mock_app(db);

        // explicit account scope
        let scoped = with_db(&app, |db| calendars_json(db, Some(vec!["a1".into()])).unwrap());
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0]["id"], "c1");
        let scoped = with_db(&app, |db| calendars_json(db, Some(vec!["a1".into(), "a2".into()])).unwrap());
        assert_eq!(scoped.len(), 2);

        // an empty filter means "all accounts" (spec §5.4 default_account_id is optional),
        // and an id that matches nothing falls back the same way instead of showing nothing
        assert_eq!(with_db(&app, |db| calendars_json(db, Some(vec![])).unwrap().len()), 2);
        assert_eq!(with_db(&app, |db| calendars_json(db, Some(vec!["nope".into()])).unwrap().len()), 2);
        assert_eq!(calendars_list(app.state::<Mutex<AppState>>(), None).unwrap().len(), 2);
    }

    // ---------- pure IPC translation helpers ----------

    #[test]
    fn event_from_json_maps_the_camel_case_ipc_shape() {
        let e = event_from_json(
            &json!({
                "id": "e9",
                "externalId": "g-e9",
                "summary": "Deep dive",
                "description": "notes",
                "location": "Kyiv, UA",
                "start": "2026-12-15T14:00:00Z",
                "end": "2026-12-15T15:00:00Z",
                "allDay": false,
                "startTimeZone": "Europe/Kyiv",
                "endTimeZone": "Europe/Kyiv",
                "rrule": "FREQ=WEEKLY",
                "exdates": ["20261222T140000Z"],
                "rdates": ["20261224T140000Z"],
                "colorId": 7,
                "reminders": [{"method": "popup", "amount": 10, "unit": "minute"}],
                "conferences": [{"name": "Meet", "entry_point": "https://meet.google.com/xyz"}]
            }),
            "a1",
            "c1",
        )
        .unwrap();
        assert_eq!((e.id.as_str(), e.external_id.as_deref()), ("e9", Some("g-e9")));
        assert_eq!((e.account_id.as_str(), e.calendar_id.as_str()), ("a1", "c1"));
        assert_eq!((e.start, e.end), (dt(14, 0), dt(15, 0)));
        assert_eq!(e.location.as_deref(), Some("Kyiv, UA"));
        assert_eq!(e.start_timezone.as_deref(), Some("Europe/Kyiv"));
        assert_eq!(e.rrule.as_deref(), Some("FREQ=WEEKLY"));
        assert_eq!(e.exdates, ["20261222T140000Z"]);
        assert_eq!(e.rdates, ["20261224T140000Z"]);
        assert_eq!(e.color_id, Some(7));
        assert_eq!(e.reminders[0].minutes_before(), 10);
        assert_eq!(e.conferences[0].entry_point, "https://meet.google.com/xyz");
        assert!(e.validate().is_empty());

        // a missing id is generated locally; a malformed date never aborts the call
        let loose = event_from_json(&json!({"summary": "Loose", "start": "not-a-date"}), "a1", "c1").unwrap();
        assert!(!loose.id.is_empty());
        assert!(loose.exdates.is_empty() && loose.rdates.is_empty());
        assert!(loose.color_id.is_none());

        // an inverted window is the store's job to reject, phrased once for the UI
        let inverted = event_from_json(
            &json!({"summary": "Backwards", "start": "2026-12-15T15:00:00Z", "end": "2026-12-15T14:00:00Z"}),
            "a1",
            "c1",
        )
        .unwrap();
        assert_eq!(inverted.validate(), vec!["end must not be before start".to_string()]);
    }

    #[test]
    fn google_event_payload_uses_google_shapes_for_timed_and_all_day_events() {
        let timed = event_from_json(
            &json!({
                "summary": "Sync",
                "start": "2026-12-15T09:00:00Z",
                "end": "2026-12-15T09:30:00Z",
                "location": "Kyiv",
                "rrule": "FREQ=DAILY",
                "exdates": ["20261220T090000Z"],
                "colorId": 4,
                "reminders": [{"method": "email", "amount": 1, "unit": "day"}],
                "conferences": [{"name": "Meet", "entry_point": "https://meet.google.com/abc"}]
            }),
            "a1",
            "c1",
        )
        .unwrap();
        let v: Value = serde_json::from_str(&google_event_payload(&timed)).unwrap();
        assert_eq!(v["calendarId"], "c1");
        assert_eq!(v["summary"], "Sync");
        assert_eq!(v["location"], "Kyiv");
        assert_eq!(v["start"]["dateTime"], "2026-12-15T09:00:00+00:00");
        assert_eq!(v["recurrence"], json!(["FREQ=DAILY"]));
        assert_eq!(v["exDates"], json!(["20261220T090000Z"]));
        assert_eq!(v["colorId"], "4"); // Google wants a string slot
        assert_eq!(v["reminders"]["useDefault"], false);
        assert_eq!(v["reminders"]["overrides"][0]["method"], "email");
        assert_eq!(v["reminders"]["overrides"][0]["minutes"], 1440);
        assert!(v["conferenceData"]["createRequest"]["conferenceSolutionKey"]["type"] == "hangoutsMeet");

        // all-day events use `date` and Google's exclusive end (start day + 1)
        let all_day = event_from_json(
            &json!({"summary": "Holiday", "start": "2026-12-15T00:00:00Z", "end": "2026-12-15T00:00:00Z", "allDay": true}),
            "a1",
            "c1",
        )
        .unwrap();
        let v: Value = serde_json::from_str(&google_event_payload(&all_day)).unwrap();
        assert_eq!(v["start"]["date"], "2026-12-15");
        assert_eq!(v["end"]["date"], "2026-12-16");
        assert!(v.get("reminders").is_none()); // no reminders -> no override block
        assert!(v.get("recurrence").is_none());

        // Google rejects an empty summary, so the field is simply omitted
        let blank = event_from_json(&json!({"summary": ""}), "a1", "c1").unwrap();
        let v: Value = serde_json::from_str(&google_event_payload(&blank)).unwrap();
        assert!(v.get("summary").is_none());
    }

    // ---------- native / settings / backup surfaces ----------

    #[test]
    fn native_show_toast_emits_the_reminder_plan_for_one_event() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        let mut e = event_row("e1", dt(9, 0), dt(9, 30));
        e.rrule = None; // one occurrence keeps the plan deterministic
        e.reminders = vec![gcalendar_core::models::Reminder {
            method: gcalendar_core::models::ReminderMethod::Popup,
            amount: 10,
            unit: gcalendar_core::models::ReminderUnit::Minute,
        }];
        db.upsert_event(&e).unwrap();
        let app = mock_app(db);

        let plan = native_show_toast(app.state::<Mutex<AppState>>().clone(), "e1".into()).unwrap();
        assert_eq!(plan.len(), 1);
        let r = &plan[0];
        assert_eq!(keys(r), ["actions", "dedupeKey", "fireAt", "popup"]);
        assert!(r["popup"].as_bool().unwrap());
        assert_eq!(r["actions"], json!(["open", "join:Meet"])); // join only because a conference exists
        let fire_at = chrono::DateTime::parse_from_rfc3339(r["fireAt"].as_str().unwrap()).unwrap();
        assert_eq!(fire_at, dt(8, 50)); // 10 minutes before the start
        // key is account|calendar|event|instance|reminder-index (FR-16)
        let key = r["dedupeKey"].as_str().unwrap();
        assert!(key.starts_with("a1|c1|e1|") && key.ends_with("|0"));

        assert_eq!(
            native_show_toast(app.state::<Mutex<AppState>>(), "nope".into()).unwrap_err(),
            "event not found"
        );
    }

    /// Theme A1: the display layer is best-effort (no-op off-Windows,
    /// logged on failure) — the plan shape must not depend on it.
    #[test]
    fn native_show_toast_still_returns_the_plan_when_toast_display_is_a_noop() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        let mut e = event_row("e2", dt(9, 0), dt(9, 30));
        e.rrule = None; // one occurrence keeps the plan deterministic
        e.conferences = vec![]; // no conference → no join action in the plan
        e.reminders = vec![gcalendar_core::models::Reminder {
            method: gcalendar_core::models::ReminderMethod::Popup,
            amount: 15,
            unit: gcalendar_core::models::ReminderUnit::Minute,
        }];
        db.upsert_event(&e).unwrap();
        let app = mock_app(db);

        // popup method → the display path is taken (and must not change
        // the contract)
        let plan = native_show_toast(app.state::<Mutex<AppState>>().clone(), "e2".into()).unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(keys(&plan[0]), ["actions", "dedupeKey", "fireAt", "popup"]);
        assert!(plan[0]["popup"].as_bool().unwrap());
        // no conference on this event → no join action in the plan
        assert_eq!(plan[0]["actions"], json!(["open"]));
        assert_eq!(
            chrono::DateTime::parse_from_rfc3339(plan[0]["fireAt"].as_str().unwrap()).unwrap(),
            dt(8, 45)
        );

        // the spec handed to the display layer is deterministic (0.2
        // platform classifier = None; the test event has a location, so
        // the pinned precedence gives GoToLocation)
        let spec = toast_spec_for_event(&e);
        assert_eq!(spec.event_id, "e2");
        assert!(matches!(
            spec.action,
            gcalendar_native::toast::ToastAction::GoToLocation
        ));
    }

    #[test]
    fn native_taskbar_set_enabled_persists_the_flag_and_falls_back() {
        let app = mock_app(db_with_account());

        assert_eq!(
            native_taskbar_set_enabled(app.state::<Mutex<AppState>>().clone(), true).unwrap(),
            "Ready"
        );
        assert_eq!(with_db(&app, |db| db.setting("taskbar_enabled").unwrap()).as_deref(), Some("1"));
        assert_eq!(
            native_taskbar_set_enabled(app.state::<Mutex<AppState>>().clone(), false).unwrap(),
            "Disabled"
        );
        assert_eq!(with_db(&app, |db| db.setting("taskbar_enabled").unwrap()).as_deref(), Some("0"));

        // spike failed earlier -> the flag alone is not enough, tray takes over (§5.8)
        with_db(&app, |db| db.set_setting("taskbar_spike_ok", "0").unwrap());
        assert_eq!(
            native_taskbar_set_enabled(app.state::<Mutex<AppState>>(), true).unwrap(),
            "FallbackToTray"
        );
    }

    #[test]
    fn shortcuts_set_stores_one_binding_per_profile_and_locale_set_falls_back_to_en() {
        let app = mock_app(db_with_account());
        let s = app.state::<Mutex<AppState>>();

        shortcuts_set(s.clone(), app.handle().clone(), "global".into(), "Ctrl+Alt+N".into()).unwrap();
        shortcuts_set(s.clone(), app.handle().clone(), "work".into(), "Ctrl+Alt+M".into()).unwrap();
        assert_eq!(
            settings_get(s.clone(), "shortcut:global".into()).unwrap().as_deref(),
            Some("Ctrl+Alt+N")
        );
        assert_eq!(
            settings_get(s.clone(), "shortcut:work".into()).unwrap().as_deref(),
            Some("Ctrl+Alt+M")
        );

        // BCP-47 tags resolve to a supported locale; anything else lands on "en"
        assert_eq!(locale_set(s.clone(), "de-AT".into()).unwrap(), "de");
        assert_eq!(locale_set(s.clone(), "fr-FR".into()).unwrap(), "en");
        assert_eq!(s.lock().unwrap().locale(), "en");
        assert_eq!(
            settings_get(s, "ui_locale".into()).unwrap().as_deref(),
            Some("en")
        );
    }

    #[test]
    fn sync_backup_writes_a_json_snapshot_for_an_in_memory_store() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        db.upsert_event(&event_row("e1", dt(9, 0), dt(9, 30))).unwrap();
        // The frontend chooses a directory; the shell fixes the file name.
        let dir = std::env::temp_dir().join(format!("gcal-shell-backup-{}", uuid_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir_str = dir.to_string_lossy().to_string();

        let returned =
            sync_backup(mock_app(db).state::<Mutex<AppState>>(), Some(dir_str.clone())).unwrap();
        assert_eq!(returned, dir.join("gcalendar.db.bak").to_string_lossy());

        let snapshot: Value =
            serde_json::from_str(&std::fs::read_to_string(&returned).unwrap()).unwrap();
        // 0.5.3: versioned document `{ version, tables }` — rows live under
        // `tables` (a map keyed by table name), not at the top level.
        assert_eq!(keys(&snapshot), ["tables", "version"]);
        let tables = &snapshot["tables"];
        assert_eq!(tables["events"].as_array().unwrap().len(), 1);
        assert_eq!(
            tables["accounts"].as_array().unwrap()[0]["account_email"],
            "u@example.com"
        );
        assert_eq!(snapshot["version"], CURRENT_SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_backup_rejects_paths_that_are_not_directories() {
        let db = db_with_account();
        let file = std::env::temp_dir().join(format!("gcal-shell-notdir-{}.txt", uuid_v4()));
        std::fs::write(&file, b"x").unwrap();
        let res = sync_backup(
            mock_app(db).state::<Mutex<AppState>>(),
            Some(file.to_string_lossy().to_string()),
        );
        assert!(res.is_err(), "a file path must not be accepted");
        let _ = std::fs::remove_file(&file);
    }

    // ---------- iCal (.ics) export/import ----------

    /// A tiny .ics document with two VEVENTs (one all-day, one UTC-time) and
    /// a VEVENT without a SUMMARY that must be skipped with a warning.
    const ICS_TWO_EVENTS: &str = "\
BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//gcalendar//gcalendar 0.1.0//EN
BEGIN:VEVENT
UID:t-ics-1
DTSTART:20261215T100000Z
DTEND:20261215T103000Z
SUMMARY:Imported timed
DESCRIPTION:with a, comma
END:VEVENT
BEGIN:VEVENT
UID:t-ics-2
DTSTART;VALUE=DATE:20261220
SUMMARY:Imported all-day
END:VEVENT
BEGIN:VEVENT
DTSTART:20261216T090000Z
END:VEVENT
END:VCALENDAR
";

    #[test]
    fn export_ics_command_writes_an_expanded_range_file() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        // a daily series inside the requested window → three single VEVENTs
        db.upsert_event(&event_row("e1", dt(9, 0), dt(9, 30))).unwrap();
        let dir = std::env::temp_dir().join(format!("gcal-shell-ics-{}", uuid_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let returned = export_ics(
            mock_app(db).state::<Mutex<AppState>>(),
            "a1".into(),
            "2026-12-15T00:00:00Z".into(),
            "2026-12-17T23:59:59Z".into(),
            Some(dir.to_string_lossy().to_string()),
        )
        .unwrap();
        assert!(returned.ends_with(".ics"), "{returned}");
        assert!(std::path::Path::new(&returned).is_file());
        let doc = std::fs::read_to_string(&returned).unwrap();
        assert!(doc.starts_with("BEGIN:VCALENDAR\n"));
        assert!(doc.contains("PRODID:-//gcalendar//gcalendar 0.1.0//EN"));
        // a daily series inside the 15th–17th window → three single VEVENTs
        assert_eq!(doc.matches("BEGIN:VEVENT").count(), 3);
        assert!(!doc.contains("RRULE:"));
        for d in ["20261215", "20261216", "20261217"] {
            assert!(doc.contains(&format!("DTSTART:{d}T090000")), "missing {d}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_ics_command_rejects_a_non_directory() {
        let db = db_with_account();
        let file = std::env::temp_dir().join(format!("gcal-shell-ics-notdir-{}.txt", uuid_v4()));
        std::fs::write(&file, b"x").unwrap();
        let res = export_ics(
            mock_app(db).state::<Mutex<AppState>>(),
            "a1".into(),
            "2026-12-15T00:00:00Z".into(),
            "2026-12-16T00:00:00Z".into(),
            Some(file.to_string_lossy().to_string()),
        );
        assert!(res.is_err());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn import_ics_command_stores_local_rows_with_their_identity_cleared() {
        let p = std::env::temp_dir().join(format!("gcal-shell-import-{}.ics", uuid_v4()));
        std::fs::write(&p, ICS_TWO_EVENTS).unwrap();

        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        let app = mock_app(db);
        let n = import_ics(app.state::<Mutex<AppState>>(), p.to_string_lossy().to_string())
            .unwrap();
        assert_eq!(n, 2, "the SUMMARY-less VEVENT must be skipped");

        // `app.state()` returns a temporary `Ref`; bind it first so the
        // lock guard below has a stable owner.
        let state_ref = app.state::<Mutex<AppState>>();
        let st = state_ref.lock().unwrap();
        let evs = st
            .db
            .list_events(None, chrono::DateTime::<chrono::Utc>::MIN_UTC, chrono::DateTime::<chrono::Utc>::MAX_UTC)
            .unwrap();
        let imported = evs.iter().filter(|e| e.id.starts_with("local-ics-")).collect::<Vec<_>>();
        assert_eq!(imported.len(), 2);
        for e in &imported {
            // provenance Local: no Google identity, no sync token
            assert!(e.external_id.is_none(), "uid must not leak into external_id");
            assert!(e.source_key.is_none());
            assert!(e.etag.is_none());
            assert_eq!(e.account_id, "a1");
            assert_eq!(e.calendar_id, "c1");
        }
        // the timed event kept its instant, zone-free (Z suffix)
        let timed = imported.iter().find(|e| e.summary == "Imported timed").unwrap();
        assert_eq!(timed.start, dt(10, 0));
        assert_eq!(timed.end, dt(10, 30));
        assert_eq!(timed.description.as_deref(), Some("with a, comma"));
        assert!(!timed.all_day);
        // the all-day event spans one day at UTC midnight
        let all_day = imported.iter().find(|e| e.summary == "Imported all-day").unwrap();
        assert!(all_day.all_day);
        assert_eq!(all_day.start, chrono::Utc.with_ymd_and_hms(2026, 12, 20, 0, 0, 0).unwrap());
        assert_eq!(all_day.end, chrono::Utc.with_ymd_and_hms(2026, 12, 21, 0, 0, 0).unwrap());
        // every imported row queued its outbox insert op
        assert_eq!(st.db.pending_ops("a1").unwrap().len(), 2);
        drop(st);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn import_ics_command_fails_cleanly_without_an_account_or_with_a_bad_file() {
        // no account rows → FK would refuse the insert, so fail early
        let db = Db::open_in_memory().unwrap();
        let ics_path = std::env::temp_dir().join(format!("gcal-shell-import-{}.ics", uuid_v4()));
        std::fs::write(&ics_path, ICS_TWO_EVENTS).unwrap();
        let res = import_ics(mock_app(db).state::<Mutex<AppState>>(), ics_path.to_string_lossy().to_string());
        assert!(res.is_err(), "no account → no import");

        // a missing file is a plain error string, not a panic
        let db = db_with_account();
        let res = import_ics(
            mock_app(db).state::<Mutex<AppState>>(),
            std::env::temp_dir().join("definitely-not-here-ics.ics").to_string_lossy().to_string(),
        );
        assert!(res.is_err());
        let _ = std::fs::remove_file(&ics_path);
    }

    #[test]
    fn quick_add_rejects_inverted_windows_and_blank_text() {
        let db = db_with_account();
        // an explicit end before the start is refused, phrased for the UI
        let err = quick_add_in(
            &db,
            "time",
            "a1",
            "c1",
            "Backwards",
            Some("2026-12-15T10:00:00Z"),
            Some("2026-12-15T09:00:00Z"),
        )
        .unwrap_err();
        assert_eq!(err, "end must not be before start");
        // nothing was stored and nothing was queued
        assert!(db.pending_ops("a1").unwrap().is_empty());
        assert!(find_event(&db, "e1").is_err());

        let err = quick_add_in(&db, "time", "a1", "c1", "   ", None, None).unwrap_err();
        assert_eq!(err, "summary is required");
        assert!(db.pending_ops("a1").unwrap().is_empty());
    }

    // ---------- multi-account isolation ----------

    #[test]
    fn commands_never_cross_account_boundaries() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        add_account(&db, "a2", "c2", AccountStatus::Connected);
        db.upsert_event(&event_row_in("e1", "a1", "c1", dt(9, 0), dt(9, 30))).unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();

        // a read scoped to account B never sees account A's rows
        let evs = events_list(
            s.clone(),
            Some(vec!["a2".into()]),
            format!("{DAY}T00:00:00Z"),
            format!("{DAY}T23:59:59Z"),
        )
        .unwrap();
        assert!(evs.is_empty());

        // writes scoped to account B fail cleanly and change nothing of A's
        assert_eq!(
            events_update(
                s.clone(),
                "a2".into(),
                json!({"id": "e1", "summary": "Hijacked", "start": "2026-12-15T11:00:00Z", "end": "2026-12-15T11:30:00Z"})
            )
            .unwrap_err(),
            "event does not belong to account"
        );
        assert_eq!(
            events_delete(s.clone(), "a2".into(), "e1".into(), None).unwrap_err(),
            "event not found"
        );
        assert_eq!(
            events_split_series(
                s.clone(),
                "a2".into(),
                "e1".into(),
                "2026-12-16T09:00:00Z".into(),
                json!({"summary": "Hijacked"})
            )
            .unwrap_err(),
            "event does not belong to account"
        );
        let e = with_db(&app, |db| find_event(db, "e1")).unwrap();
        assert_eq!((e.summary.as_str(), e.account_id.as_str(), e.calendar_id.as_str()), ("Ee1", "a1", "c1"));
        assert!(
            !with_db(&app, |db| db
                .list_events(None, chrono::DateTime::<chrono::Utc>::MIN_UTC, chrono::DateTime::<chrono::Utc>::MAX_UTC)
                .unwrap()
                .iter()
                .any(|e| e.id == "e1-this")),
            "split rows leaked into another account"
        );
        assert!(outbox(&app, "a2").is_empty());

        // an unknown account id is a structured error (FK), never a panic,
        // and nothing lands in the store
        let err = events_create(
            s.clone(),
            "ghost".into(),
            "c1".into(),
            json!({"summary": "Ghost", "start": "2026-12-15T10:00:00Z", "end": "2026-12-15T10:30:00Z"}),
        )
        .unwrap_err();
        assert!(err.to_lowercase().contains("foreign key"), "unexpected error: {err}");
        assert!(quick_add(
            s.clone(),
            "time".into(),
            "ghost".into(),
            "c1".into(),
            "Ghost".into(),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .is_err());
        assert!(tasks_set(s.clone(), "ghost".into(), "tl1".into(), "t1".into(), "Ghost".into(), false).is_err());
        assert!(with_db(&app, |db| db.pending_ops("ghost").unwrap().is_empty()));
        assert!(with_db(&app, |db| db
            .list_events(None, chrono::DateTime::<chrono::Utc>::MIN_UTC, chrono::DateTime::<chrono::Utc>::MAX_UTC)
            .unwrap()
            .iter()
            .all(|e| e.account_id == "a1")));
    }

    #[test]
    fn events_update_refuses_unknown_ids_instead_of_fabricating_rows() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();

        // an update for an id that does not exist is an error: it must never
        // create a new row behind the caller's back
        assert_eq!(
            events_update(
                s.clone(),
                "a1".into(),
                json!({"id": "nope", "summary": "Born as an update", "start": "2026-12-15T10:00:00Z", "end": "2026-12-15T10:30:00Z"})
            )
            .unwrap_err(),
            "event not found"
        );
        assert!(with_db(&app, |db| find_event(db, "nope").is_err()));
        assert!(outbox(&app, "a1").is_empty());
    }

    // ---------- offline outbox ----------

    #[test]
    fn outbox_keeps_seq_order_and_failed_ops_keep_local_edits() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();

        // create then edit: the outbox replays in insertion order ...
        let id = events_create(
            s.clone(),
            "a1".into(),
            "c1".into(),
            json!({"summary": "Draft", "start": "2026-12-15T10:00:00Z", "end": "2026-12-15T10:30:00Z"}),
        )
        .unwrap();
        events_update(
            s.clone(),
            "a1".into(),
            json!({"id": id, "summary": "Final", "start": "2026-12-15T10:00:00Z", "end": "2026-12-15T11:00:00Z"}),
        )
        .unwrap();
        let seqs: Vec<i64> = with_db(&app, |db| db.pending_ops("a1").unwrap().iter().map(|o| o.0).collect());
        assert_eq!(seqs.len(), 2);
        assert!(seqs.windows(2).all(|w| w[0] < w[1]), "pending_ops must be seq-ordered");
        let ops = outbox(&app, "a1");
        assert_eq!((ops[0].2.as_str(), ops[1].2.as_str()), ("insert", "update"));
        let payload: Value = serde_json::from_str(ops[1].3.as_deref().unwrap()).unwrap();
        assert_eq!(payload["summary"], "Final");

        // a push failure marks the op failed with bookkeeping ...
        let seq = seqs[1];
        with_db(&app, |db| db.mark_op(seq, "failed", Some("429 rate limited")).unwrap());
        let (count, retry_after, error) = with_db(&app, |db| db.op_retry_state(seq).unwrap()).unwrap();
        assert_eq!(count, 1);
        assert_eq!(error.as_deref(), Some("429 rate limited"));
        assert!(retry_after.is_none());

        // ... but the op stays queued and the local edit is never lost
        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 2, "a failed op must stay pending for the next flush");
        assert_eq!(with_db(&app, |db| find_event(db, &id)).unwrap().summary, "Final");

        // record_retry bumps the counter and stores the server's Retry-After
        let when = chrono::Utc::now() + chrono::Duration::seconds(30);
        assert_eq!(with_db(&app, |db| db.record_retry(seq, when, Some("still failing")).unwrap()), 2);
        let (count, retry_after, error) = with_db(&app, |db| db.op_retry_state(seq).unwrap()).unwrap();
        assert_eq!(count, 2);
        assert_eq!(error.as_deref(), Some("still failing"));
        assert!(retry_after.is_some());
    }

    #[test]
    fn split_series_tx_group_completes_or_blocks_as_one() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        for m in ["m1", "m2"] {
            db.upsert_event(&event_row(m, dt(15, 9), dt(15, 9) + chrono::Duration::minutes(30))).unwrap();
        }
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();
        for m in ["m1", "m2"] {
            events_split_series(
                s.clone(),
                "a1".into(),
                m.into(),
                "2026-12-16T09:00:00Z".into(),
                json!({"summary": "Edited"}),
            )
            .unwrap();
        }
        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 4);
        let groups: Vec<Option<String>> = ops.iter().map(|o| o.4.clone()).collect();
        assert_eq!(groups[0], groups[1], "the two steps of one split share a group");
        assert_ne!(groups[0], groups[2], "different splits get different groups");

        // one group fails -> all of its steps leave the queue together
        // (spec §5.6: the group stays blocked, it is never half-applied)
        let g0 = groups[0].clone().unwrap();
        assert_eq!(with_db(&app, |db| db.fail_group(&g0, "network down").unwrap()), 2);
        assert_eq!(outbox(&app, "a1").len(), 2, "blocked steps drop out of the pending window");

        // one group completes -> all of its steps leave together
        let g1 = groups[2].clone().unwrap();
        assert_eq!(with_db(&app, |db| db.complete_group(&g1).unwrap()), 2);
        assert!(outbox(&app, "a1").is_empty());
    }

    // ---------- settings ----------

    #[test]
    fn settings_round_trip_covers_locale_timezone_account_and_policy() {
        let app = mock_app(db_with_account());
        let s = app.state::<Mutex<AppState>>();
        // the §5.4 key set the eframe app seeds, through the same table
        for (k, v) in [
            ("ui_locale", "uk"),
            ("display_timezone", "Europe/Kyiv"),
            ("default_account_id", "a1"),
            ("sync_policy", "incremental"),
            ("taskbar_enabled", "1"),
        ] {
            assert_eq!(settings_get(s.clone(), k.into()).unwrap(), None, "{k} starts unset");
            settings_update(s.clone(), k.into(), v.into()).unwrap();
            assert_eq!(settings_get(s.clone(), k.into()).unwrap().as_deref(), Some(v), "{k} round-trips");
        }
        // overwrite in place, no duplicate rows
        settings_update(s.clone(), "sync_policy".into(), "manual".into()).unwrap();
        assert_eq!(settings_get(s.clone(), "sync_policy".into()).unwrap().as_deref(), Some("manual"));
        // an unknown key reads as None, never an error
        assert_eq!(settings_get(s, "no_such_key".into()).unwrap(), None);
    }

    // ---------- conflicts: 30-day TTL ----------

    #[test]
    fn conflicts_list_hides_expired_rows() {
        let db = db_with_account();
        let now = chrono::Utc::now();
        let rec = |id: &str, expires: chrono::DateTime<chrono::Utc>| gcalendar_core::policy::ConflictRecord {
            id: id.into(),
            account_id: "a1".into(),
            entity: "event:e1".into(),
            reason: "both changed".into(),
            local_json: "{}".into(),
            remote_json: "{}".into(),
            created_at: now - chrono::Duration::days(40),
            expires_at: expires,
        };
        db.put_conflict(&rec("live", now + chrono::Duration::days(30))).unwrap();
        db.put_conflict(&rec("stale", now - chrono::Duration::days(10))).unwrap();
        let app = mock_app(db);

        // only the unexpired row is listed (eframe counts `expires_at > now`)
        let list = conflicts_list(app.state::<Mutex<AppState>>().clone(), None).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], "live");

        // ...but dismissing an expired conflict still works: the row is
        // removed rather than left stuck behind the TTL filter
        conflicts_resolve(app.state::<Mutex<AppState>>().clone(), "stale".into(), false).unwrap();
        let left = with_db(&app, |db| {
            db.conn()
                .query_row("SELECT count(*) FROM sync_conflicts WHERE id='stale'", [], |r| r.get::<_, i64>(0))
                .unwrap()
        });
        assert_eq!(left, 0);
    }

    #[test]
    fn resolve_conflict_alias_maps_side_to_keep_local() {
        let db = db_with_account();
        let rec = |id: &str| gcalendar_core::policy::ConflictRecord {
            id: id.into(),
            account_id: "a1".into(),
            entity: "event:e1".into(),
            reason: "both changed".into(),
            local_json: "{\"summary\":\"local\"}".into(),
            remote_json: "{\"summary\":\"remote\"}".into(),
            created_at: dt(9, 0),
            expires_at: chrono::Utc::now() + chrono::Duration::days(30),
        };
        db.put_conflict(&rec("k1")).unwrap();
        db.put_conflict(&rec("k2")).unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();

        // side "remote" accepts the remote version: nothing is pushed back
        resolve_conflict(s.clone(), "k1".into(), Some("remote".into())).unwrap();
        assert!(outbox(&app, "a1").is_empty());
        // an omitted side (like the UI's restore button) keeps local
        resolve_conflict(s.clone(), "k2".into(), None).unwrap();
        let ops = outbox(&app, "a1");
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].3.as_deref(), Some("{\"summary\":\"local\"}"));
        // both rows are gone
        assert!(with_db(&app, |db| conflicts_json(db, None).unwrap()).is_empty());
        // unknown id stays a clear error
        assert_eq!(resolve_conflict(s, "nope".into(), None).unwrap_err(), "no such conflict");
    }

    // ---------- validation ----------

    #[test]
    fn invalid_payloads_produce_structured_errors_not_panics() {
        let db = db_with_account();
        db.upsert_calendar(&calendar_row()).unwrap();
        db.upsert_event(&event_row("e1", dt(9, 0), dt(9, 30))).unwrap();
        let app = mock_app(db);
        let s = app.state::<Mutex<AppState>>();
        let mk = |extra: Value| {
            let mut base =
                json!({"summary": "Valid", "start": "2026-12-15T10:00:00Z", "end": "2026-12-15T10:30:00Z"});
            // the case's own fields win over the defaults
            if let (Some(b), Some(x)) = (base.as_object_mut(), extra.as_object()) {
                for (k, v) in x {
                    b.insert(k.clone(), v.clone());
                }
            }
            base
        };

        assert_eq!(
            events_create(s.clone(), "a1".into(), "c1".into(), mk(json!({"summary": "  "}))).unwrap_err(),
            "summary is required"
        );
        assert_eq!(
            events_create(
                s.clone(),
                "a1".into(),
                "c1".into(),
                mk(json!({"start": "2026-12-15T11:00:00Z", "end": "2026-12-15T10:00:00Z"}))
            )
            .unwrap_err(),
            "end must not be before start"
        );
        let many: Vec<Value> = (0..6)
            .map(|_| json!({"method": "popup", "amount": 5, "unit": "minute"}))
            .collect();
        assert_eq!(
            events_create(s.clone(), "a1".into(), "c1".into(), mk(json!({"reminders": many}))).unwrap_err(),
            "at most 5 reminders per event"
        );
        assert_eq!(
            events_create(
                s.clone(),
                "a1".into(),
                "c1".into(),
                mk(json!({"reminders": [{"method": "popup", "amount": -1, "unit": "minute"}]}))
            )
            .unwrap_err(),
            "reminder amount must be 0..=40320 minutes"
        );
        // 0.11.0: custom colour ids (12+) pass validation; 0 is out of range
        assert_eq!(
            events_create(s.clone(), "a1".into(), "c1".into(), mk(json!({"colorId": 0}))).unwrap_err(),
            "color_id must be within the 11-color Google palette"
        );
        // a colorId beyond u8 is refused, not truncated into the palette
        assert_eq!(
            events_create(s.clone(), "a1".into(), "c1".into(), mk(json!({"colorId": 260}))).unwrap_err(),
            "colorId out of range"
        );
        // nothing from the rejected payloads was stored or queued: the only
        // event in the store is the pre-seeded `e1`
        assert!(outbox(&app, "a1").is_empty());
        let stored: Vec<String> = with_db(&app, |db| db
            .list_events(None, chrono::DateTime::<chrono::Utc>::MIN_UTC, chrono::DateTime::<chrono::Utc>::MAX_UTC)
            .unwrap()
            .into_iter()
            .map(|e| e.id)
            .collect());
        assert_eq!(stored, vec!["e1".to_string()]);

        // `events_update` runs the same gate on the merged row, before writing
        assert_eq!(
            events_update(
                s.clone(),
                "a1".into(),
                json!({"id": "e1", "summary": "x", "start": "2026-12-15T12:00:00Z", "end": "2026-12-15T11:00:00Z"})
            )
            .unwrap_err(),
            "end must not be before start"
        );
        let e = with_db(&app, |db| find_event(db, "e1")).unwrap();
        assert_eq!(e.summary, "Ee1"); // the stored row is untouched
        assert!(outbox(&app, "a1").is_empty());
    }

    // ---------- D15: notification-focus window routing ----------

    #[test]
    fn open_window_targets_the_popover_for_notification_focus() {
        assert!(open_window_is_popover(Some("popover"), None));
        assert!(open_window_is_popover(Some("pill-popover"), None));
        assert!(open_window_is_popover(None, Some(true)));
        assert!(!open_window_is_popover(None, None));
        assert!(!open_window_is_popover(Some("main"), Some(true)));
        // Mock app has no windows: a missing target is reported, never panics.
        let app = mock_app(db_with_account());
        assert_eq!(
            open_window(
                app.handle().clone(),
                None,
                Some(true),
                Some("e1".into()),
                Some("2026-12-15T10:00:00Z".into()),
            )
            .unwrap_err(),
            "window not found: pill-popover/popover"
        );
    }
}
