use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;

use crate::db::Db;
use crate::models::{
    AccessRole, AccountRecord, AccountStatus, AppError, Attendee, CalendarRecord, EventRecord,
    EventStatus, Provenance, ReminderMethod, ReminderRule, RsvpStatus, TaskListRecord, TaskRecord,
    TaskStatus,
};

fn local_to_utc_iso(tz: Tz, date: NaiveDate, hour: u32, min: u32) -> String {
    let naive = date.and_time(NaiveTime::from_hms_opt(hour, min, 0).expect("valid time"));
    let dt = match tz.from_local_datetime(&naive) {
        LocalResult::Single(d) => d.with_timezone(&Utc),
        LocalResult::Ambiguous(d, _) => d.with_timezone(&Utc),
        LocalResult::None => naive.and_utc(),
    };
    dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn weekday_to_rrule_code(wd: chrono::Weekday) -> &'static str {
    match wd {
        chrono::Weekday::Mon => "MO",
        chrono::Weekday::Tue => "TU",
        chrono::Weekday::Wed => "WE",
        chrono::Weekday::Thu => "TH",
        chrono::Weekday::Fri => "FR",
        chrono::Weekday::Sat => "SA",
        chrono::Weekday::Sun => "SU",
    }
}

pub fn ensure_demo_seed_if_empty(db: &Db, now: DateTime<Utc>) -> Result<bool, AppError> {
    if matches!(
        db.get_setting_raw("demo_wiped")?.as_deref(),
        Some("true") | Some("\"true\"")
    ) {
        return Ok(false);
    }

    {
        let conn = db.conn.lock().map_err(|_| AppError::db("DB lock poisoned"))?;
        let cal_count: i64 = conn.query_row("SELECT COUNT(*) FROM calendars", [], |r| r.get(0))?;
        let tl_count: i64 = conn.query_row("SELECT COUNT(*) FROM task_lists", [], |r| r.get(0))?;
        if cal_count > 0 || tl_count > 0 {
            return Ok(false);
        }
    }

    let local_tz_name = iana_time_zone::get_timezone().unwrap_or_else(|_| "Asia/Jakarta".to_string());
    let tz: Tz = local_tz_name.parse().unwrap_or(chrono_tz::Asia::Jakarta);
    let tz_str = tz.name().to_string();
    let local_now = now.with_timezone(&tz);
    let today = local_now.date_naive();
    let tomorrow = today + Duration::days(1);
    let day_after = today + Duration::days(2);
    let now_iso = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();

    db.insert_account_if_missing(&AccountRecord {
        id: "local".to_string(),
        provider: "local".to_string(),
        account_email: "local".to_string(),
        display_name: None,
        is_primary: false,
        status: AccountStatus::Connected,
        created_at: now_iso.clone(),
        updated_at: now_iso.clone(),
        revoked_at: None,
    })?;

    let calendars = vec![
        CalendarRecord {
            id: "demo_cal_kuliah".to_string(),
            summary: "Kuliah".to_string(),
            description: "Jadwal perkuliahan, lab, dan asistensi / Class schedule & labs".to_string(),
            time_zone: tz_str.clone(),
            color_id: Some("16".to_string()),
            background_color: "#4986E7".to_string(),
            foreground_color: "#FFFFFF".to_string(),
            access_role: AccessRole::Owner,
            is_primary: true,
            is_selected: true,
            default_reminders: vec![
                ReminderRule { method: ReminderMethod::Popup, minutes: 30 },
                ReminderRule { method: ReminderMethod::Popup, minutes: 10 },
            ],
            all_day_default_reminders: vec![ReminderRule { method: ReminderMethod::Popup, minutes: 540 }],
            provenance: Provenance::Demo,
            has_sync_token: false,
            updated_at: now_iso.clone(),
            sync_token: None,
            etag: None,
            deleted_at: None,
        },
        CalendarRecord {
            id: "demo_cal_event".to_string(),
            summary: "Event".to_string(),
            description: "Seminar, webinar, dan acara komunitas / Events & workshops".to_string(),
            time_zone: tz_str.clone(),
            color_id: Some("4".to_string()),
            background_color: "#FA573C".to_string(),
            foreground_color: "#FFFFFF".to_string(),
            access_role: AccessRole::Owner,
            is_primary: false,
            is_selected: true,
            default_reminders: vec![
                ReminderRule { method: ReminderMethod::Popup, minutes: 1440 },
                ReminderRule { method: ReminderMethod::Popup, minutes: 120 },
                ReminderRule { method: ReminderMethod::Popup, minutes: 15 },
            ],
            all_day_default_reminders: vec![ReminderRule { method: ReminderMethod::Popup, minutes: 900 }],
            provenance: Provenance::Demo,
            has_sync_token: false,
            updated_at: now_iso.clone(),
            sync_token: None,
            etag: None,
            deleted_at: None,
        },
        CalendarRecord {
            id: "demo_cal_pribadi".to_string(),
            summary: "Pribadi".to_string(),
            description: "Agenda pribadi dan olahraga / Personal & fitness".to_string(),
            time_zone: tz_str.clone(),
            color_id: Some("8".to_string()),
            background_color: "#16A765".to_string(),
            foreground_color: "#FFFFFF".to_string(),
            access_role: AccessRole::Owner,
            is_primary: false,
            is_selected: true,
            default_reminders: vec![ReminderRule { method: ReminderMethod::Popup, minutes: 15 }],
            all_day_default_reminders: vec![],
            provenance: Provenance::Demo,
            has_sync_token: false,
            updated_at: now_iso.clone(),
            sync_token: None,
            etag: None,
            deleted_at: None,
        },
        CalendarRecord {
            id: "demo_cal_libur".to_string(),
            summary: "Hari Libur".to_string(),
            description: "Hari libur nasional (hening) / National holidays (silent)".to_string(),
            time_zone: tz_str.clone(),
            color_id: Some("7".to_string()),
            background_color: "#42D692".to_string(),
            foreground_color: "#1D1D1D".to_string(),
            access_role: AccessRole::Reader,
            is_primary: false,
            is_selected: true,
            default_reminders: vec![],
            all_day_default_reminders: vec![],
            provenance: Provenance::Demo,
            has_sync_token: false,
            updated_at: now_iso.clone(),
            sync_token: None,
            etag: None,
            deleted_at: None,
        },
    ];

    for cal in &calendars {
        db.upsert_calendar(cal)?;
    }

    // Create realistic demo events anchored near `now` + today/tomorrow
    let meet_start = (now + Duration::minutes(40)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let meet_end = (now + Duration::minutes(85)).format("%Y-%m-%dT%H:%M:%SZ").to_string();

    let weekday_code = weekday_to_rrule_code(today.weekday());
    let alt_weekday = weekday_to_rrule_code((today + Duration::days(2)).weekday());
    let recurring_rrule = format!("FREQ=WEEKLY;BYDAY={weekday_code},{alt_weekday}");

    let events = vec![
        EventRecord {
            id: "demo_evt_meet_sync".to_string(),
            calendar_id: "demo_cal_kuliah".to_string(),
            ical_uid: Some("demo-meet-sync@gcalendar.local".to_string()),
            summary: "Sync Proyek & Review UI".to_string(),
            description: "Diskusi progres mingguan & demo taskbar widget.\nJoin: https://meet.google.com/demo-gcal-sync".to_string(),
            location: "Google Meet".to_string(),
            start_at: meet_start,
            end_at: meet_end,
            start_tz: tz_str.clone(),
            end_tz: tz_str.clone(),
            is_all_day: false,
            color_id: Some("7".to_string()),
            status: EventStatus::Confirmed,
            visibility: "default".to_string(),
            transparency: "opaque".to_string(),
            rrule: None,
            exdate: vec![],
            rdate: vec![],
            recurring_event_id: None,
            original_start_time: None,
            use_default_reminders: true,
            reminders_overrides: vec![],
            organizer_email: Some("anda@example.com".to_string()),
            organizer_display_name: Some("Anda".to_string()),
            is_organizer: true,
            guests_can_modify: false,
            self_rsvp: RsvpStatus::Accepted,
            attendees: vec![
                Attendee {
                    email: "anda@example.com".to_string(),
                    display_name: Some("Anda".to_string()),
                    response_status: RsvpStatus::Accepted,
                    organizer: true,
                    is_self: true,
                    optional: false,
                },
                Attendee {
                    email: "rekan.tim@example.com".to_string(),
                    display_name: Some("Rekan Tim".to_string()),
                    response_status: RsvpStatus::Accepted,
                    organizer: false,
                    is_self: false,
                    optional: false,
                },
            ],
            conference_url: Some("https://meet.google.com/demo-gcal-sync".to_string()),
            conference_data_json: None,
            pending_meet: false,
            pending_send_updates: None,
            provenance: Provenance::Demo,
            etag: None,
            updated_at: now_iso.clone(),
            deleted_at: None,
        },
        EventRecord {
            id: "demo_evt_kuliah_algo".to_string(),
            calendar_id: "demo_cal_kuliah".to_string(),
            ical_uid: Some("demo-kuliah-algo@gcalendar.local".to_string()),
            summary: "Kuliah Algoritma & Struktur Data".to_string(),
            description: "Materi graf, pohon seimbang, dan pemrograman dinamis.".to_string(),
            location: "Gedung Labtek V · R. 302".to_string(),
            start_at: local_to_utc_iso(tz, today, 9, 0),
            end_at: local_to_utc_iso(tz, today, 10, 40),
            start_tz: tz_str.clone(),
            end_tz: tz_str.clone(),
            is_all_day: false,
            color_id: None,
            status: EventStatus::Confirmed,
            visibility: "default".to_string(),
            transparency: "opaque".to_string(),
            rrule: Some(recurring_rrule),
            exdate: vec![],
            rdate: vec![],
            recurring_event_id: None,
            original_start_time: None,
            use_default_reminders: true,
            reminders_overrides: vec![],
            organizer_email: Some("anda@example.com".to_string()),
            organizer_display_name: Some("Anda".to_string()),
            is_organizer: true,
            guests_can_modify: false,
            self_rsvp: RsvpStatus::Accepted,
            attendees: vec![],
            conference_url: None,
            conference_data_json: None,
            pending_meet: false,
            pending_send_updates: None,
            provenance: Provenance::Demo,
            etag: None,
            updated_at: now_iso.clone(),
            deleted_at: None,
        },
        EventRecord {
            id: "demo_evt_workshop".to_string(),
            calendar_id: "demo_cal_event".to_string(),
            ical_uid: Some("demo-workshop@gcalendar.local".to_string()),
            summary: "Tech Talk & System Design Meetup".to_string(),
            description: "Sesi berbagi arsitektur desktop hemat RAM.\nLink: https://zoom.us/j/9876543210".to_string(),
            location: "Zoom Webinar".to_string(),
            start_at: local_to_utc_iso(tz, tomorrow, 14, 0),
            end_at: local_to_utc_iso(tz, tomorrow, 15, 30),
            start_tz: tz_str.clone(),
            end_tz: tz_str.clone(),
            is_all_day: false,
            color_id: None,
            status: EventStatus::Confirmed,
            visibility: "default".to_string(),
            transparency: "opaque".to_string(),
            rrule: None,
            exdate: vec![],
            rdate: vec![],
            recurring_event_id: None,
            original_start_time: None,
            use_default_reminders: true,
            reminders_overrides: vec![],
            organizer_email: Some("komunitas@example.com".to_string()),
            organizer_display_name: Some("Panitia Acara".to_string()),
            is_organizer: false,
            guests_can_modify: false,
            self_rsvp: RsvpStatus::NeedsAction,
            attendees: vec![
                Attendee {
                    email: "komunitas@example.com".to_string(),
                    display_name: Some("Panitia Acara".to_string()),
                    response_status: RsvpStatus::Accepted,
                    organizer: true,
                    is_self: false,
                    optional: false,
                },
                Attendee {
                    email: "anda@example.com".to_string(),
                    display_name: Some("Anda".to_string()),
                    response_status: RsvpStatus::NeedsAction,
                    organizer: false,
                    is_self: true,
                    optional: false,
                },
            ],
            conference_url: Some("https://zoom.us/j/9876543210".to_string()),
            conference_data_json: None,
            pending_meet: false,
            pending_send_updates: None,
            provenance: Provenance::Demo,
            etag: None,
            updated_at: now_iso.clone(),
            deleted_at: None,
        },
        EventRecord {
            id: "demo_evt_pribadi_gym".to_string(),
            calendar_id: "demo_cal_pribadi".to_string(),
            ical_uid: Some("demo-pribadi-gym@gcalendar.local".to_string()),
            summary: "Olahraga Sore / Gym".to_string(),
            description: "Latihan kardio & peregangan 45 menit.".to_string(),
            location: "Fitness Center".to_string(),
            start_at: local_to_utc_iso(tz, today, 17, 30),
            end_at: local_to_utc_iso(tz, today, 18, 30),
            start_tz: tz_str.clone(),
            end_tz: tz_str.clone(),
            is_all_day: false,
            color_id: None,
            status: EventStatus::Confirmed,
            visibility: "default".to_string(),
            transparency: "opaque".to_string(),
            rrule: None,
            exdate: vec![],
            rdate: vec![],
            recurring_event_id: None,
            original_start_time: None,
            use_default_reminders: true,
            reminders_overrides: vec![],
            organizer_email: Some("anda@example.com".to_string()),
            organizer_display_name: Some("Anda".to_string()),
            is_organizer: true,
            guests_can_modify: false,
            self_rsvp: RsvpStatus::Accepted,
            attendees: vec![],
            conference_url: None,
            conference_data_json: None,
            pending_meet: false,
            pending_send_updates: None,
            provenance: Provenance::Demo,
            etag: None,
            updated_at: now_iso.clone(),
            deleted_at: None,
        },
        EventRecord {
            id: "demo_evt_libur_allday".to_string(),
            calendar_id: "demo_cal_libur".to_string(),
            ical_uid: Some("demo-libur@gcalendar.local".to_string()),
            summary: "Hari Libur Nasional (Contoh Hening)".to_string(),
            description: "Contoh acara sepanjang hari tanpa notifikasi pengingat.".to_string(),
            location: String::new(),
            start_at: day_after.format("%Y-%m-%d").to_string(),
            end_at: (day_after + Duration::days(1)).format("%Y-%m-%d").to_string(),
            start_tz: tz_str.clone(),
            end_tz: tz_str,
            is_all_day: true,
            color_id: None,
            status: EventStatus::Confirmed,
            visibility: "default".to_string(),
            transparency: "transparent".to_string(),
            rrule: None,
            exdate: vec![],
            rdate: vec![],
            recurring_event_id: None,
            original_start_time: None,
            use_default_reminders: false,
            reminders_overrides: vec![],
            organizer_email: None,
            organizer_display_name: None,
            is_organizer: false,
            guests_can_modify: false,
            self_rsvp: RsvpStatus::Accepted,
            attendees: vec![],
            conference_url: None,
            conference_data_json: None,
            pending_meet: false,
            pending_send_updates: None,
            provenance: Provenance::Demo,
            etag: None,
            updated_at: now_iso.clone(),
            deleted_at: None,
        },
    ];

    for ev in &events {
        db.upsert_event(ev)?;
    }

    let task_list = TaskListRecord {
        id: "demo_tl_default".to_string(),
        title: "Tugas Saya".to_string(),
        is_default: true,
        provenance: Provenance::Demo,
        updated_at: now_iso.clone(),
        etag: None,
        deleted_at: None,
    };
    db.upsert_task_list(&task_list)?;

    let tasks = vec![
        TaskRecord {
            id: "demo_task_algo".to_string(),
            task_list_id: "demo_tl_default".to_string(),
            title: "Kumpulkan tugas Algoritma Graf".to_string(),
            notes: "Upload laporan PDF sebelum pukul 23:59.".to_string(),
            due_date: Some(today.format("%Y-%m-%d").to_string()),
            status: TaskStatus::NeedsAction,
            completed_at: None,
            position: "0001".to_string(),
            parent_task_id: None,
            provenance: Provenance::Demo,
            updated_at: now_iso.clone(),
            etag: None,
            deleted_at: None,
        },
        TaskRecord {
            id: "demo_task_slides".to_string(),
            task_list_id: "demo_tl_default".to_string(),
            title: "Siapkan slide presentasi proyek".to_string(),
            notes: "Ringkas metrik memori background < 50 MB.".to_string(),
            due_date: Some(tomorrow.format("%Y-%m-%d").to_string()),
            status: TaskStatus::NeedsAction,
            completed_at: None,
            position: "0002".to_string(),
            parent_task_id: None,
            provenance: Provenance::Demo,
            updated_at: now_iso.clone(),
            etag: None,
            deleted_at: None,
        },
        TaskRecord {
            id: "demo_task_done".to_string(),
            task_list_id: "demo_tl_default".to_string(),
            title: "Cek jadwal ruang rapat mingguan".to_string(),
            notes: String::new(),
            due_date: None,
            status: TaskStatus::Completed,
            completed_at: Some(now_iso.clone()),
            position: "0003".to_string(),
            parent_task_id: None,
            provenance: Provenance::Demo,
            updated_at: now_iso,
            etag: None,
            deleted_at: None,
        },
    ];

    for t in &tasks {
        db.upsert_task(t)?;
    }

    Ok(true)
}
