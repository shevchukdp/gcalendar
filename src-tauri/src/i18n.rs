use crate::models::Language;

pub struct NativeStrings {
    pub tray_open: &'static str,
    pub tray_quick_add: &'static str,
    pub tray_sync_now: &'static str,
    pub tray_quit: &'static str,
    pub taskbar_live_prefix: &'static str,
    pub taskbar_left_suffix: &'static str,
    pub taskbar_in_prefix: &'static str,
    pub taskbar_min_unit: &'static str,
    pub taskbar_tomorrow_prefix: &'static str,
    pub taskbar_free_today: &'static str,
    pub toast_join_meeting: &'static str,
    pub toast_snooze_fmt: &'static str,
    pub toast_now: &'static str,
    pub toast_in_minutes_fmt: &'static str,
    pub toast_in_progress: &'static str,
    pub toast_missed: &'static str,
    pub toast_all_day: &'static str,
    pub toast_tasks_title: &'static str,
    pub toast_tasks_body_fmt: &'static str,
}

pub const ID_STRINGS: NativeStrings = NativeStrings {
    tray_open: "Buka gcalendar",
    tray_quick_add: "Tambah Cepat ({shortcut})",
    tray_sync_now: "Sinkronkan Sekarang",
    tray_quit: "Keluar",
    taskbar_live_prefix: "Live:",
    taskbar_left_suffix: "sisa",
    taskbar_in_prefix: "",
    taskbar_min_unit: "mnt",
    taskbar_tomorrow_prefix: "Besok",
    taskbar_free_today: "Kosong hari ini",
    toast_join_meeting: "Gabung Meeting",
    toast_snooze_fmt: "Tunda {n} mnt",
    toast_now: "Mulai sekarang",
    toast_in_minutes_fmt: "{n} menit lagi",
    toast_in_progress: "Sedang berlangsung",
    toast_missed: "Terlewat",
    toast_all_day: "Sepanjang hari",
    toast_tasks_title: "Tugas Hari Ini",
    toast_tasks_body_fmt: "{n} tugas belum selesai hari ini",
};

pub const EN_STRINGS: NativeStrings = NativeStrings {
    tray_open: "Open gcalendar",
    tray_quick_add: "Quick-Add ({shortcut})",
    tray_sync_now: "Sync Now",
    tray_quit: "Quit",
    taskbar_live_prefix: "Live:",
    taskbar_left_suffix: "left",
    taskbar_in_prefix: "in ",
    taskbar_min_unit: "m",
    taskbar_tomorrow_prefix: "Tomorrow",
    taskbar_free_today: "Free today",
    toast_join_meeting: "Join Meeting",
    toast_snooze_fmt: "Snooze {n}m",
    toast_now: "Starting now",
    toast_in_minutes_fmt: "In {n} minutes",
    toast_in_progress: "In progress",
    toast_missed: "Missed",
    toast_all_day: "All day",
    toast_tasks_title: "Tasks Due Today",
    toast_tasks_body_fmt: "{n} incomplete tasks for today",
};

pub fn strings_for(lang: Language) -> &'static NativeStrings {
    match lang {
        Language::Id => &ID_STRINGS,
        Language::En => &EN_STRINGS,
    }
}
