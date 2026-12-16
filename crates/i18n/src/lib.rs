//! N-locale engine (spec §5.7): BCP-47 registry, one message ID per string,
//! fallback chain requested → supported → en → key, ICU-style plural/select,
//! locale-aware formatting, pseudo-locale. UI, tray, taskbar and toasts share
//! these catalogs (single source of IDs).

use std::collections::HashMap;

use chrono::{Datelike, DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Launch locales + extensibility (additive).
pub const LAUNCH_LOCALES: &[&str] = &["en", "ru", "uk"];
/// Registry may grow without touching lookups.
pub const SUPPORTED_LOCALES: &[&str] = &["en", "ru", "uk", "de"];

pub fn is_supported(tag: &str) -> bool {
    SUPPORTED_LOCALES.contains(&tag)
}

/// requested → supported prefix match → "en"
pub fn resolve_locale(requested: Option<&str>) -> String {
    if let Some(r) = requested {
        let r = r.split('-').next().unwrap_or(r);
        if SUPPORTED_LOCALES.contains(&r) {
            return r.to_string();
        }
    }
    "en".to_string()
}

/// 24h for ru/uk/de, 12h default for en (per locale convention).
pub fn prefers_24h(tag: &str) -> bool {
    matches!(tag, "ru" | "uk" | "de")
}

/// First day of week: Monday (ISO) for every launch locale.
pub fn first_weekday(_tag: &str) -> u32 {
    1
}

/// Plural categories per CLDR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluralCategory {
    One,
    Few,
    Many,
    Other,
}

/// ICU plural rules for the launch locales (ru/uk: 1/2-4/5 forms).
pub fn plural(tag: &str, n: i64) -> PluralCategory {
    let n = n.unsigned_abs();
    match tag {
        "ru" | "uk" => {
            let n10 = n % 10;
            let n100 = n % 100;
            if n10 == 1 && n100 != 11 {
                PluralCategory::One
            } else if (2..=4).contains(&n10) && !(12..=14).contains(&n100) {
                PluralCategory::Few
            } else if n10 == 0 || (5..=9).contains(&n10) || (11..=14).contains(&n100) {
                PluralCategory::Many
            } else {
                PluralCategory::Other
            }
        }
        _ => {
            // en/de: one vs other
            if n == 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
    }
}

// ---------- message catalogs (single ID source) ----------

macro_rules! cat {
    ($($k:expr => $v:expr),* $(,)?) => {{
        let mut m: HashMap<&'static str, &'static str> = HashMap::new();
        $(m.insert($k, $v);)*
        m
    }};
}

fn en() -> HashMap<&'static str, &'static str> {
    cat! {
        "app.title" => "gcalendar",
        "view.month" => "Month",
        "view.week" => "Week",
        "view.day" => "Day",
        "view.agenda" => "Agenda",
        "today" => "Today",
        "all_accounts" => "All accounts",
        "accounts" => "Accounts",
        "add_account" => "Add account",
        "remove_account" => "Remove account",
        "default_account" => "Default account",
        "sync_now" => "Sync now",
        "sync.pending" => "{} pending change(s)",
        "sync.offline" => "Offline — changes saved locally",
        "sync.error" => "Sync error",
        "sync.reauth" => "Account needs re-authorization",
        "quickadd" => "Quick Add",
        "quickadd.time" => "Time range",
        "quickadd.all_day" => "All day",
        "quickadd.task" => "Task",
        "search" => "Search",
        "events" => "Events",
        "tasks" => "Tasks",
        "up_next" => "Up next",
        "no_events" => "No events",
        "join" => "Join",
        "snooze" => "Snooze",
        "location" => "Location",
        "open_map" => "Open in Google Maps",
        "conflict.title" => "Conflict detected",
        "conflict.restore" => "Restore local",
        "conflict.dismiss" => "Dismiss",
        "settings" => "Settings",
        "quit" => "Quit",
        "minutes_short" => "min",
        "hours_short" => "h",
        "days_short" => "d",
        "weeks_short" => "wk",
        "panel.calendars" => "Calendar",
        "panel.shortcuts" => "Shortcuts",
        "panel.sync" => "Sync",
        "panel.operate" => "Operate",
        "panel.theme" => "Theme",
        "panel.sidebar" => "Sidebar",
        "nav.prev" => "Previous",
        "nav.next" => "Next",
        "rrule.scope" => "this / this & following / all",
        "reminder.email" => "email",
        "reminder.popup" => "popup",
        "editor.summary" => "summary",
        "quickadd.enter" => "Enter",
        "login.needs_creds" => "sign-in needs GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET in the environment",
        "login.waiting" => "waiting for Google sign-in…",
        "login.timeout" => "sign-in timed out or was cancelled",
        "login.csrf" => "state mismatch (expected {}, got {}) — possible CSRF, sign in again",
        "login.exchange_failed" => "token exchange failed: {}",
        "login.userinfo_failed" => "could not resolve the signed-in profile: {}",
        "login.store_busy" => "sign-in ok but the store is busy: {}",
        "login.ok" => "signed in {}",
        "login.no_db" => "no database",
        "login.no_port" => "no free loopback port",
        // shortcuts panel (gcalendar_native::default_shortcuts ids)
        "shortcut.quick_add" => "Quick Add",
        "shortcut.search" => "Search",
        "shortcut.create" => "Create event",
        "shortcut.view_day" => "Day view",
        "shortcut.view_week" => "Week view",
        "shortcut.view_month" => "Month view",
        "shortcut.view_agenda" => "Agenda view",
        "shortcut.today" => "Today",
        "shortcut.toggle_sidebar" => "Toggle sidebar",
        "shortcut.sync_now" => "Sync now",
        "shortcut.dismiss" => "Dismiss",
        // period / status strip
        "period.agenda" => "{} +{}d",
        "status.line" => "{} | poll {}s | throttle {}s | backoff {} | outbox {} | conflicts {} ({}d) | snap {}′ | agenda {}d | tz {} | taskbar {} | policy {} | colors {}",
        "status.taskbar.on" => "on",
        "status.taskbar.off" => "off",
        "status.snoozed" => "{} (+{} min)",
        "policy.incremental" => "incremental",
        "policy.manual" => "manual",
        // sync thread status
        "sync.syncing" => "Syncing…",
        "sync.done" => "synced {} ({})",
        "sync.failed" => "{} failed",
        "sync.db_error" => "sync store error: {}",
        "sync.runtime_error" => "sync runtime error: {}",
        "sync.revoked" => "Access revoked",
        // detail panel
        "detail.snap_motion" => "Snap {} min · motion {}",
        "motion.full" => "full",
        "motion.minimal" => "minimal",
        "motion.off" => "off",
        "conflict.reason.both" => "both sides changed since the last pull",
        // validation (en values must match core::models::Event::validate)
        "validation.summary" => "summary is required",
        "validation.end_before_start" => "end must not be before start",
        "validation.reminders_max" => "at most 5 reminders per event",
        "validation.reminder_amount" => "reminder amount must be 0..=40320 minutes",
        "validation.color" => "color_id must be within the 11-color Google palette",
        // palette rows
        "palette.tasks" => "open tasks",
        // first-run data-location chooser (src/storage.rs)
        "storage.title" => "Where should gcalendar keep your data?",
        "storage.option.global" => "App data (all users)",
        "storage.option.user" => "User app data",
        "storage.option.portable" => "Next to the app",
        "storage.desc.global" => "Shared by every Windows user: {}",
        "storage.desc.user" => "Only for your Windows account: {}",
        "storage.desc.portable" => "A subfolder beside gcalendar.exe — good for a USB stick: {}",
        "storage.confirm" => "Use this location",
        "storage.cancel" => "Cancel",
        "storage.current" => "Data folder: {}",
        "storage.change" => "Change…",
        "storage.moved" => "Data moved to {}",
        "storage.move_failed" => "Could not move the data folder: {}",
        "storage.note" => "Calendar data stays in that folder; sign-in tokens always stay in the OS keyring.",
        "storage.warning" => "The chosen folder is not writable: {}",
        // attendee response statuses (Google sends these verbatim)
        "response.accepted" => "accepted",
        "response.declined" => "declined",
        "response.tentative" => "tentative",
        "response.needs_action" => "no reply yet",
        // Google palette colour names (11) — accessible names for the swatches
        "color.1" => "Tomato",
        "color.2" => "Flamingo",
        "color.3" => "Tangerine",
        "color.4" => "Banana",
        "color.5" => "Sage",
        "color.6" => "Basil",
        "color.7" => "Peacock",
        "color.8" => "Blueberry",
        "color.9" => "Lavender",
        "color.10" => "Grape",
        "color.11" => "Graphite",
    }
}

fn ru() -> HashMap<&'static str, &'static str> {
    cat! {
        "app.title" => "gcalendar",
        "view.month" => "Месяц",
        "view.week" => "Неделя",
        "view.day" => "День",
        "view.agenda" => "Повестка",
        "today" => "Сегодня",
        "all_accounts" => "Все аккаунты",
        "accounts" => "Аккаунты",
        "add_account" => "Добавить аккаунт",
        "remove_account" => "Удалить аккаунт",
        "default_account" => "Аккаунт по умолчанию",
        "sync_now" => "Синхронизировать",
        "sync.pending" => "Ожидают отправки: {}",
        "sync.offline" => "Автономно — изменения сохранены локально",
        "sync.error" => "Ошибка синхронизации",
        "sync.reauth" => "Требуется повторная авторизация",
        "quickadd" => "Быстрое добавление",
        "quickadd.time" => "Диапазон времени",
        "quickadd.all_day" => "Весь день",
        "quickadd.task" => "Задача",
        "search" => "Поиск",
        "events" => "События",
        "tasks" => "Задачи",
        "up_next" => "Далее",
        "no_events" => "Нет событий",
        "join" => "Подключиться",
        "snooze" => "Отложить",
        "location" => "Место",
        "open_map" => "Открыть в Google Maps",
        "conflict.title" => "Обнаружен конфликт",
        "conflict.restore" => "Восстановить локальное",
        "conflict.dismiss" => "Закрыть",
        "settings" => "Настройки",
        "quit" => "Выход",
        "minutes_short" => "мин",
        "hours_short" => "ч",
        "days_short" => "д",
        "weeks_short" => "нед",
        "panel.calendars" => "Календарь",
        "panel.shortcuts" => "Горячие клавиши",
        "panel.sync" => "Синхронизация",
        "panel.operate" => "Управление",
        "panel.theme" => "Тема",
        "panel.sidebar" => "Боковая панель",
        "nav.prev" => "Назад",
        "nav.next" => "Вперёд",
        "rrule.scope" => "это / это и следующие / все",
        "reminder.email" => "эл. почта",
        "reminder.popup" => "всплывающее",
        "editor.summary" => "название",
        "quickadd.enter" => "Ввод",
        "login.needs_creds" => "для входа нужны GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET в переменных окружения",
        "login.waiting" => "ожидание входа через Google…",
        "login.timeout" => "вход не выполнен или отменён",
        "login.csrf" => "несовпадение state (ожидалось {}, получено {}) — возможна CSRF-атака, войдите снова",
        "login.exchange_failed" => "не удалось обменять код на токен: {}",
        "login.userinfo_failed" => "не удалось получить профиль вошедшего пользователя: {}",
        "login.store_busy" => "вход выполнен, но хранилище занято: {}",
        "login.ok" => "выполнен вход: {}",
        "login.no_db" => "нет базы данных",
        "login.no_port" => "нет свободного локального порта",
        "shortcut.quick_add" => "Быстрое добавление",
        "shortcut.search" => "Поиск",
        "shortcut.create" => "Создать событие",
        "shortcut.view_day" => "Дневной режим",
        "shortcut.view_week" => "Недельный режим",
        "shortcut.view_month" => "Месячный режим",
        "shortcut.view_agenda" => "Режим повестки",
        "shortcut.today" => "Сегодня",
        "shortcut.toggle_sidebar" => "Боковая панель",
        "shortcut.sync_now" => "Синхронизировать",
        "shortcut.dismiss" => "Закрыть",
        "period.agenda" => "{} +{} дн.",
        "status.line" => "{} | опрос {} с | троттлинг {} с | backoff {} | исходящие {} | конфликты {} ({} дн.) | snap {}′ | повестка {} дн. | часовой пояс {} | панель задач {} | политика {} | цвета {}",
        "status.taskbar.on" => "вкл",
        "status.taskbar.off" => "выкл",
        "status.snoozed" => "{} (+{} мин)",
        "policy.incremental" => "инкрементально",
        "policy.manual" => "вручную",
        "sync.syncing" => "Синхронизация…",
        "sync.done" => "синхронизировано {} ({})",
        "sync.failed" => "ошибки: {}",
        "sync.db_error" => "ошибка хранилища синхронизации: {}",
        "sync.runtime_error" => "ошибка среды выполнения синхронизации: {}",
        "sync.revoked" => "Доступ отозван",
        "detail.snap_motion" => "шаг {} мин · анимация {}",
        "motion.full" => "полная",
        "motion.minimal" => "минимальная",
        "motion.off" => "выкл",
        "conflict.reason.both" => "обе стороны изменялись после последней синхронизации",
        "validation.summary" => "название обязательно",
        "validation.end_before_start" => "конец не может быть раньше начала",
        "validation.reminders_max" => "не более 5 напоминаний на событие",
        "validation.reminder_amount" => "значение напоминания должно быть в диапазоне 0..=40320 минут",
        "validation.color" => "color_id должен входить в палитру Google из 11 цветов",
        "palette.tasks" => "открытых задач",
        "storage.title" => "Где gcalendar будет хранить данные?",
        "storage.option.global" => "Данные приложения (все пользователи)",
        "storage.option.user" => "Данные пользователя",
        "storage.option.portable" => "Рядом с приложением",
        "storage.desc.global" => "Общие для всех пользователей Windows: {}",
        "storage.desc.user" => "Только для вашей учётной записи Windows: {}",
        "storage.desc.portable" => "Подпапка рядом с gcalendar.exe — удобно для флешки: {}",
        "storage.confirm" => "Использовать это место",
        "storage.cancel" => "Отмена",
        "storage.current" => "Папка данных: {}",
        "storage.change" => "Изменить…",
        "storage.moved" => "Данные перенесены в {}",
        "storage.move_failed" => "Не удалось перенести папку данных: {}",
        "storage.note" => "Данные календаря остаются в этой папке; токены входа всегда остаются в системном хранилище ключей.",
        "storage.warning" => "Выбранная папка недоступна для записи: {}",
        "response.accepted" => "принято",
        "response.declined" => "отклонено",
        "response.tentative" => "возможно",
        "response.needs_action" => "нет ответа",
        "color.1" => "Помидор",
        "color.2" => "Фламинго",
        "color.3" => "Мандарин",
        "color.4" => "Банан",
        "color.5" => "Шалфей",
        "color.6" => "Базилик",
        "color.7" => "Павлин",
        "color.8" => "Черника",
        "color.9" => "Лаванда",
        "color.10" => "Виноград",
        "color.11" => "Графит",
    }
}

fn uk() -> HashMap<&'static str, &'static str> {
    cat! {
        "app.title" => "gcalendar",
        "view.month" => "Місяць",
        "view.week" => "Тиждень",
        "view.day" => "День",
        "view.agenda" => "Порядок денний",
        "today" => "Сьогодні",
        "all_accounts" => "Усі акаунти",
        "accounts" => "Акаунти",
        "add_account" => "Додати акаунт",
        "remove_account" => "Видалити акаунт",
        "default_account" => "Акаунт за замовчуванням",
        "sync_now" => "Синхронізувати",
        "sync.pending" => "Очікують надсилання: {}",
        "sync.offline" => "Офлайн — зміни збережено локально",
        "sync.error" => "Помилка синхронізації",
        "sync.reauth" => "Потрібна повторна авторизація",
        "quickadd" => "Швидке додавання",
        "quickadd.time" => "Часовий діапазон",
        "quickadd.all_day" => "Весь день",
        "quickadd.task" => "Завдання",
        "search" => "Пошук",
        "events" => "Події",
        "tasks" => "Завдання",
        "up_next" => "Далі",
        "no_events" => "Немає подій",
        "join" => "Приєднатися",
        "snooze" => "Відкласти",
        "location" => "Місце",
        "open_map" => "Відкрити в Google Maps",
        "conflict.title" => "Виявлено конфлікт",
        "conflict.restore" => "Відновити локальне",
        "conflict.dismiss" => "Закрити",
        "settings" => "Налаштування",
        "quit" => "Вихід",
        "minutes_short" => "хв",
        "hours_short" => "год",
        "days_short" => "д",
        "weeks_short" => "тиж",
        "panel.calendars" => "Календар",
        "panel.shortcuts" => "Гарячі клавіші",
        "panel.sync" => "Синхронізація",
        "panel.operate" => "Керування",
        "panel.theme" => "Тема",
        "panel.sidebar" => "Бічна панель",
        "nav.prev" => "Назад",
        "nav.next" => "Вперед",
        "rrule.scope" => "це / це та наступні / усі",
        "reminder.email" => "ел. пошта",
        "reminder.popup" => "спливаюче",
        "editor.summary" => "назва",
        "quickadd.enter" => "Введення",
        "login.needs_creds" => "для входу потрібні GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET у змінних середовища",
        "login.waiting" => "очікування входу через Google…",
        "login.timeout" => "вхід не виконано або скасовано",
        "login.csrf" => "невідповідність state (очікувалося {}, отримано {}) — можлива CSRF-атака, увійдіть знову",
        "login.exchange_failed" => "не вдалося обміняти код на токен: {}",
        "login.userinfo_failed" => "не вдалося отримати профіль користувача: {}",
        "login.store_busy" => "вхід виконано, але сховище зайняте: {}",
        "login.ok" => "виконано вхід: {}",
        "login.no_db" => "немає бази даних",
        "login.no_port" => "немає вільного локального порту",
        "shortcut.quick_add" => "Швидке додавання",
        "shortcut.search" => "Пошук",
        "shortcut.create" => "Створити подію",
        "shortcut.view_day" => "Денний режим",
        "shortcut.view_week" => "Тижневий режим",
        "shortcut.view_month" => "Місячний режим",
        "shortcut.view_agenda" => "Режим порядку денного",
        "shortcut.today" => "Сьогодні",
        "shortcut.toggle_sidebar" => "Бічна панель",
        "shortcut.sync_now" => "Синхронізувати",
        "shortcut.dismiss" => "Закрити",
        "period.agenda" => "{} +{} дн.",
        "status.line" => "{} | опитування {} с | тротлінг {} с | backoff {} | вихідні {} | конфлікти {} ({} дн.) | snap {}′ | порядок {} дн. | часовий пояс {} | панель завдань {} | політика {} | кольори {}",
        "status.taskbar.on" => "увімк",
        "status.taskbar.off" => "вимк",
        "status.snoozed" => "{} (+{} хв)",
        "policy.incremental" => "інкрементально",
        "policy.manual" => "вручну",
        "sync.syncing" => "Синхронізація…",
        "sync.done" => "синхронізовано {} ({})",
        "sync.failed" => "помилки: {}",
        "sync.db_error" => "помилка сховища синхронізації: {}",
        "sync.runtime_error" => "помилка середовища виконання синхронізації: {}",
        "sync.revoked" => "Доступ відкликано",
        "detail.snap_motion" => "крок {} хв · анімація {}",
        "motion.full" => "повна",
        "motion.minimal" => "мінімальна",
        "motion.off" => "вимк",
        "conflict.reason.both" => "обидві сторони змінювались після останньої синхронізації",
        "validation.summary" => "назва обов’язкова",
        "validation.end_before_start" => "кінець не може бути раніше початку",
        "validation.reminders_max" => "не більше 5 нагадувань на подію",
        "validation.reminder_amount" => "значення нагадування має бути в діапазоні 0..=40320 хвилин",
        "validation.color" => "color_id має належати до палітри Google з 11 кольорів",
        "palette.tasks" => "відкритих завдань",
        "storage.title" => "Де gcalendar зберігатиме дані?",
        "storage.option.global" => "Дані програми (усі користувачі)",
        "storage.option.user" => "Дані користувача",
        "storage.option.portable" => "Поряд із застосунком",
        "storage.desc.global" => "Спільні для всіх користувачів Windows: {}",
        "storage.desc.user" => "Лише для вашого облікового запису Windows: {}",
        "storage.desc.portable" => "Тека поруч із gcalendar.exe — зручно для флешки: {}",
        "storage.confirm" => "Використовувати це місце",
        "storage.cancel" => "Скасувати",
        "storage.current" => "Тека даних: {}",
        "storage.change" => "Змінити…",
        "storage.moved" => "Дані перенесено до {}",
        "storage.move_failed" => "Не вдалося перенести теку даних: {}",
        "storage.note" => "Дані календаря залишаються в тій теці; токени входу завжди залишаються в системному сховищі ключів.",
        "storage.warning" => "Вибрану теку не вдалося відкрити для запису: {}",
        "response.accepted" => "прийнято",
        "response.declined" => "відхилено",
        "response.tentative" => "можливо",
        "response.needs_action" => "немає відповіді",
        "color.1" => "Помідор",
        "color.2" => "Фламінго",
        "color.3" => "Мандарин",
        "color.4" => "Банан",
        "color.5" => "Шавлія",
        "color.6" => "Базилік",
        "color.7" => "Павич",
        "color.8" => "Чорниця",
        "color.9" => "Лаванда",
        "color.10" => "Виноград",
        "color.11" => "Графіт",
    }
}

/// Native (tray/taskbar/toast) strings reuse the same IDs — no drift.
fn native_extra(tag: &str, key: &str) -> Option<&'static str> {
    if key != "native.placeholder" {
        return None;
    }
    match tag {
        "ru" => Some("Название события или задачи"),
        "uk" => Some("Назва події або завдання"),
        "de" => Some("Titel des Termins oder der Aufgabe"),
        _ => Some("Event or task title"),
    }
}

/// Locale month / weekday names for the long date form (§5.7).
fn month_name(tag: &str, m: u32) -> &'static str {
    const EN_M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const RU_M: [&str; 12] = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];
    const UK_M: [&str; 12] = ["січня", "лютого", "березня", "квітня", "травня", "червня", "липня", "серпня", "вересня", "жовтня", "листопада", "грудня"];
    const DE_M: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let i = (m.clamp(1, 12) - 1) as usize;
    match tag {
        "ru" => RU_M[i],
        "uk" => UK_M[i],
        "de" => DE_M[i],
        _ => EN_M[i],
    }
}

/// Month title for the month-view header: capitalized month name + year
/// (en "December 2026", ru "Декабрь 2026", uk "Грудень 2026", de
/// "Dezember 2026"). Uses a nominative/capitalized list — NOT the genitive
/// forms of `month_name()` used inside the long date form. Month is clamped
/// to 1..=12.
pub fn format_month(tag: &str, year: i32, month: u32) -> String {
    const EN_CAP: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const RU_CAP: [&str; 12] = ["Январь", "Февраль", "Март", "Апрель", "Май", "Июнь", "Июль", "Август", "Сентябрь", "Октябрь", "Ноябрь", "Декабрь"];
    const UK_CAP: [&str; 12] = ["Січень", "Лютий", "Березень", "Квітень", "Травень", "Червень", "Липень", "Серпень", "Вересень", "Жовтень", "Листопад", "Грудень"];
    const DE_CAP: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let i = (month.clamp(1, 12) - 1) as usize;
    let name = match tag {
        "ru" => RU_CAP[i],
        "uk" => UK_CAP[i],
        "de" => DE_CAP[i],
        _ => EN_CAP[i],
    };
    format!("{name} {year}")
}

/// Short weekday names per locale, shared by the long date form (§5.7) and
/// the time-grid / month headers (single ID source, no drift).
pub fn weekday_name(tag: &str, d: &NaiveDate) -> &'static str {
    const EN_W: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const RU_W: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
    const UK_W: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
    const DE_W: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
    let i = (d.weekday().num_days_from_monday()) as usize;
    match tag {
        "ru" => RU_W[i],
        "uk" => UK_W[i],
        "de" => DE_W[i],
        _ => EN_W[i],
    }
}

/// Long form: weekday + day + month name + year, then the time in the
/// locale's conventional clock (24 h for ru/uk/de, 12 h for en).
fn long_form(tag: &str, d: &DateTime<Utc>) -> String {
    let day = d.format("%d").to_string().trim_start_matches('0').to_string();
    let y = d.format("%Y").to_string();
    let month = month_name(tag, u32::from(d.month()));
    let wd = weekday_name(tag, &d.date_naive());
    if prefers_24h(tag) {
        format!("{wd}, {day} {month} {y}, {}", d.format("%H:%M"))
    } else {
        let h12 = d.format("%I").to_string().trim_start_matches('0').to_string();
        format!("{wd}, {day} {month} {y}, {h12}:{} {}", d.format("%M"), d.format("%p"))
    }
}

/// Additive `de` overlay: only translated keys, everything else falls back to en.
fn de_overlay() -> HashMap<&'static str, &'static str> {
    cat! {
        "view.month" => "Monat",
        "view.week" => "Woche",
        "view.day" => "Tag",
        "today" => "Heute",
        "panel.calendars" => "Kalender",
        "events" => "Ereignisse",
        "tasks" => "Aufgaben",
        "panel.shortcuts" => "Tastenkürzel",
        "panel.sync" => "Synchronisierung",
        "panel.operate" => "Bedienung",
        "panel.theme" => "Thema",
        "panel.sidebar" => "Seitenleiste",
        "nav.prev" => "Zurück",
        "nav.next" => "Weiter",
        "rrule.scope" => "dieser / dieser und folgende / alle",
        "reminder.email" => "E-Mail",
        "reminder.popup" => "Pop-up",
        "editor.summary" => "Titel",
        "quickadd.enter" => "Enter",
        "shortcut.quick_add" => "Schnell hinzufügen",
        "shortcut.search" => "Suchen",
        "shortcut.create" => "Termin erstellen",
        "shortcut.view_day" => "Tagesansicht",
        "shortcut.view_week" => "Wochenansicht",
        "shortcut.view_month" => "Monatsansicht",
        "shortcut.view_agenda" => "Agenda-Ansicht",
        "shortcut.today" => "Heute",
        "shortcut.toggle_sidebar" => "Seitenleiste umschalten",
        "shortcut.sync_now" => "Jetzt synchronisieren",
        "shortcut.dismiss" => "Schließen",
        "period.agenda" => "{} +{} T.",
        "status.line" => "{} | Abruf {} s | Drosselung {} s | Backoff {} | Outbox {} | Konflikte {} ({} T.) | Raster {}′ | Agenda {} T. | Zeitzone {} | Taskleiste {} | Richtlinie {} | Farben {}",
        "status.taskbar.on" => "ein",
        "status.taskbar.off" => "aus",
        "status.snoozed" => "{} (+{} Min.)",
        "policy.incremental" => "inkrementell",
        "policy.manual" => "manuell",
        "sync.syncing" => "Synchronisiere…",
        "sync.done" => "synchronisiert {} ({})",
        "sync.failed" => "Fehler: {}",
        "sync.db_error" => "Fehler im Synchronisierungsspeicher: {}",
        "sync.runtime_error" => "Laufzeitfehler der Synchronisierung: {}",
        "sync.revoked" => "Zugriff widerrufen",
        "detail.snap_motion" => "Raster {} Min. · Bewegung {}",
        "motion.full" => "voll",
        "motion.minimal" => "minimal",
        "motion.off" => "aus",
        "conflict.reason.both" => "beide Seiten haben sich seit dem letzten Abruf geändert",
        "validation.summary" => "Titel ist erforderlich",
        "validation.end_before_start" => "Ende darf nicht vor Beginn liegen",
        "validation.reminders_max" => "höchstens 5 Erinnerungen pro Termin",
        "validation.reminder_amount" => "Erinnerungswert muss zwischen 0..=40320 Minuten liegen",
        "validation.color" => "color_id muss innerhalb der 11-Farben-Google-Palette liegen",
        "palette.tasks" => "offene Aufgaben",
        "storage.title" => "Wo soll gcalendar Ihre Daten speichern?",
        "storage.option.global" => "Programm Daten (alle Benutzer)",
        "storage.option.user" => "Benutzer Daten",
        "storage.option.portable" => "Neben der App",
        "storage.desc.global" => "Für alle Windows-Benutzer: {}",
        "storage.desc.user" => "Nur für Ihr Windows-Konto: {}",
        "storage.desc.portable" => "Unterordner neben gcalendar.exe — praktisch für einen USB-Stick: {}",
        "storage.confirm" => "Diesen Ort verwenden",
        "storage.cancel" => "Abbrechen",
        "storage.current" => "Datenordner: {}",
        "storage.change" => "Ändern…",
        "storage.moved" => "Daten verschoben nach {}",
        "storage.move_failed" => "Datenordner konnte nicht verschoben werden: {}",
        "storage.note" => "Kalenderdaten bleiben in diesem Ordner; Anmelde-Tokens bleiben immer im Betriebssystem-Schlüsselbund.",
        "storage.warning" => "Der gewählte Ordner ist nicht beschreibbar: {}",
    }
}

/// Table for a supported locale: full launch catalogs, de as a partial overlay.
pub fn table(tag: &str) -> HashMap<&'static str, &'static str> {
    match tag {
        "ru" => ru(),
        "uk" => uk(),
        "de" => {
            let mut m = en();
            for (k, v) in de_overlay() {
                m.insert(k, v);
            }
            m
        }
        _ => en(),
    }
}

/// Lookup with fallback chain; `None` = caller shows the key itself.
pub fn tr(tag: &str, key: &str) -> Option<String> {
    let t = table(tag);
    if let Some(v) = t.get(key) {
        return Some((*v).to_string());
    }
    if tag != "en" {
        if let Some(v) = en().get(key) {
            return Some((*v).to_string());
        }
    }
    native_extra(tag, key).map(str::to_string)
}

/// Render a message, substituting positional `{}` placeholders in order.
pub fn fmt_msg(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    let mut i = 0;
    while let Some(c) = chars.next() {
        if c == '{' {
            if chars.peek() == Some(&'}') {
                chars.next();
                out.push_str(args.get(i).copied().unwrap_or(""));
                i += 1;
            } else {
                out.push(c);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Pseudo-locale: expand + mark boundaries for layout tests (FR-23).
pub fn pseudo(tag: &str) -> String {
    let base = table(tag);
    let mut parts: Vec<String> = base
        .iter()
        .map(|(k, v)| format!("[{k}»{v}]"))
        .collect();
    parts.sort();
    parts.join(" ")
}

// ---------- locale-aware formatting ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFormat {
    Short,
    Long,
}

pub fn format_datetime(tag: &str, d: &DateTime<Utc>, fmt: DateFormat) -> String {
    let y = d.format("%Y").to_string();
    let mo = d.format("%m").to_string();
    let day = d.format("%d").to_string();
    let hm = d.format("%H:%M").to_string();
    match tag {
        "ru" | "uk" | "de" => match fmt {
            DateFormat::Short => format!("{day}.{mo}.{y} {hm}"),
            DateFormat::Long => long_form(tag, d),
        },
        _ => {
            // en: 12h, M/D/Y
            let h12 = d.format("%I").to_string();
            let min = d.format("%M").to_string();
            let mer = if d.format("%p").to_string() == "PM" { "PM" } else { "AM" };
            match fmt {
                DateFormat::Short => format!(
                    "{}/{}/{y} {h12}:{min} {mer}",
                    mo.trim_start_matches('0'),
                    day.trim_start_matches('0'),
                    y = y,
                    h12 = h12.trim_start_matches('0'),
                ),
                DateFormat::Long => long_form(tag, d),
            }
        }
    }
}

/// Relative “in N min” with locale plural categories.
pub fn relative_minutes(tag: &str, n: i64) -> String {
    let unit = match (tag, plural(tag, n)) {
        ("ru", PluralCategory::One) => "минута",
        ("ru", PluralCategory::Few) => "минуты",
        ("ru", PluralCategory::Many) | ("ru", PluralCategory::Other) => "минут",
        ("uk", PluralCategory::One) => "хвилина",
        ("uk", PluralCategory::Few) => "хвилини",
        ("uk", PluralCategory::Many) | ("uk", PluralCategory::Other) => "хвилин",
        _ => "min",
    };
    format!("{n} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn registry_and_resolution() {
        assert_eq!(resolve_locale(Some("ru-UA")), "ru");
        assert_eq!(resolve_locale(Some("de")), "de");
        assert_eq!(resolve_locale(Some("xx")), "en"); // fallback
        assert_eq!(resolve_locale(None), "en");
        assert!(is_supported("uk"));
        assert!(!is_supported("zz"));
    }

    #[test]
    fn catalogs_have_identical_keys() {
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(e.len(), t.len(), "locale {tag} size mismatch");
            for k in e.keys() {
                assert!(t.contains_key(k), "{tag} missing {k}");
            }
            // the new panel/nav keys carry real translations in every launch locale
            let want = match *tag {
                "ru" => ("Календарь", "Горячие клавиши", "Синхронизация", "Управление", "Вперёд"),
                "uk" => ("Календар", "Гарячі клавіші", "Синхронізація", "Керування", "Вперед"),
                _ => ("Calendar", "Shortcuts", "Sync", "Operate", "Next"),
            };
            assert_eq!(t.get("panel.calendars").copied(), Some(want.0), "{tag} panel.calendars");
            assert_eq!(t.get("panel.shortcuts").copied(), Some(want.1), "{tag} panel.shortcuts");
            assert_eq!(t.get("panel.sync").copied(), Some(want.2), "{tag} panel.sync");
            assert_eq!(t.get("panel.operate").copied(), Some(want.3), "{tag} panel.operate");
            assert_eq!(t.get("nav.next").copied(), Some(want.4), "{tag} nav.next");
        }
        // de stays a partial overlay (no size check) but overrides the new keys too
        let de = table("de");
        assert_eq!(de.get("panel.calendars").copied(), Some("Kalender"));
        assert_eq!(de.get("panel.operate").copied(), Some("Bedienung"));
        assert_eq!(de.get("panel.shortcuts").copied(), Some("Tastenkürzel"));
        assert_eq!(de.get("nav.prev").copied(), Some("Zurück"));
        assert_eq!(de.get("rrule.scope").copied(), Some("dieser / dieser und folgende / alle"));
    }

    #[test]
    fn tr_fallback_chain() {
        assert_eq!(tr("ru", "today").unwrap(), "Сегодня");
        assert_eq!(tr("uk", "today").unwrap(), "Сьогодні");
        // de lacks "view.agenda"? we inserted only some; must fall back to en
        assert_eq!(tr("de", "today").unwrap(), "Heute");
        assert_eq!(tr("de", "sync.now_missing_x").is_none(), true);
    }

    #[test]
    fn native_strings_and_long_form() {
        assert_eq!(
            tr("ru", "native.placeholder").unwrap(),
            "Название события или задачи"
        );
        assert_eq!(
            tr("de", "native.placeholder").unwrap(),
            "Titel des Termins oder der Aufgabe"
        );
        // unknown tags fall through to the English native strings
        assert_eq!(tr("xx", "native.placeholder").unwrap(), "Event or task title");
        assert!(tr("en", "nope.not_there").is_none());

        let d = chrono::DateTime::parse_from_rfc3339("2026-12-15T09:15:00Z")
            .unwrap()
            .with_timezone(&Utc);
        // long form: weekday + month name, clock follows the locale convention
        assert_eq!(format_datetime("ru", &d, DateFormat::Long), "вт, 15 декабря 2026, 09:15");
        assert_eq!(format_datetime("uk", &d, DateFormat::Long), "вт, 15 грудня 2026, 09:15");
        assert_eq!(format_datetime("en", &d, DateFormat::Long), "Tue, 15 Dec 2026, 9:15 AM");
        // long and short are distinct forms now
        assert_ne!(
            format_datetime("de", &d, DateFormat::Short),
            format_datetime("de", &d, DateFormat::Long)
        );
    }

    #[test]
    fn plural_rules_ru_uk() {
        // ru/uk classics: 1 / 2-4 / 5
        assert_eq!(plural("ru", 1), PluralCategory::One);
        assert_eq!(plural("ru", 2), PluralCategory::Few);
        assert_eq!(plural("ru", 4), PluralCategory::Few);
        assert_eq!(plural("ru", 5), PluralCategory::Many);
        assert_eq!(plural("ru", 11), PluralCategory::Many);
        assert_eq!(plural("ru", 21), PluralCategory::One);
        assert_eq!(plural("ru", 24), PluralCategory::Few);
        assert_eq!(plural("uk", 5), PluralCategory::Many);
        assert_eq!(plural("en", 1), PluralCategory::One);
        assert_eq!(plural("en", 2), PluralCategory::Other);
    }

    #[test]
    fn formatting_follows_locale() {
        let d = Utc.with_ymd_and_hms(2026, 12, 15, 14, 5, 0).unwrap();
        assert_eq!(format_datetime("ru", &d, DateFormat::Short), "15.12.2026 14:05");
        assert_eq!(format_datetime("en", &d, DateFormat::Short), "12/15/2026 2:05 PM");
        assert_eq!(format_datetime("uk", &d, DateFormat::Short), "15.12.2026 14:05");
        assert!(prefers_24h("ru"));
        assert!(prefers_24h("de"));
        assert!(!prefers_24h("en"));
        // every registry locale starts the week on Monday
        for tag in SUPPORTED_LOCALES {
            assert_eq!(first_weekday(tag), 1, "{tag}");
        }
    }

    #[test]
    fn relative_forms() {
        assert_eq!(relative_minutes("ru", 1), "1 минута");
        assert_eq!(relative_minutes("ru", 2), "2 минуты");
        assert_eq!(relative_minutes("ru", 5), "5 минут");
        assert_eq!(relative_minutes("uk", 21), "21 хвилина");
        assert_eq!(relative_minutes("en", 3), "3 min");
    }

    #[test]
    fn message_placeholders() {
        assert_eq!(fmt_msg("Ожидают отправки: {}", &["3"]), "Ожидают отправки: 3");
        assert_eq!(fmt_msg("{} и {}", &["a", "b"]), "a и b");
        assert_eq!(fmt_msg("no args", &[]), "no args");
    }

    #[test]
    fn pseudo_expands_and_marks() {
        let p = pseudo("ru");
        assert!(p.contains("[today»Сегодня]"));
        assert!(p.len() > 100);
    }

    #[test]
    fn login_keys_exist_in_launch_locales() {
        let keys = [
            "login.needs_creds",
            "login.waiting",
            "login.timeout",
            "login.csrf",
            "login.exchange_failed",
            "login.userinfo_failed",
            "login.store_busy",
            "login.ok",
            "login.no_db",
            "login.no_port",
        ];
        // identical key sets across en/ru/uk
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(e.keys().collect::<std::collections::BTreeSet<_>>(), t.keys().collect::<std::collections::BTreeSet<_>>(), "{tag} key set differs from en");
            for k in keys {
                let v = t.get(k).copied();
                assert!(v.is_some_and(|s| !s.is_empty()), "{tag} missing {k}");
                assert_ne!(v, Some(k), "{tag} did not translate {k}");
            }
        }
        // ru/uk differ from en for every login string
        for k in keys {
            assert_ne!(tr("ru", k), tr("en", k), "ru {k}");
            assert_ne!(tr("uk", k), tr("en", k), "uk {k}");
            // de falls back to en for the partial overlay
            assert_eq!(tr("de", k), tr("en", k), "de {k}");
        }
        // placeholders render through fmt_msg
        assert_eq!(
            fmt_msg(&tr("en", "login.csrf").unwrap(), &["a", "b"]),
            "state mismatch (expected a, got b) — possible CSRF, sign in again"
        );
        assert_eq!(fmt_msg(&tr("en", "login.ok").unwrap(), &["me@x"]), "signed in me@x");
        assert_eq!(
            fmt_msg(&tr("en", "login.exchange_failed").unwrap(), &["boom"]),
            "token exchange failed: boom"
        );
    }

    #[test]
    fn launch_catalogs_have_identical_keys() {
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(
                e.keys().collect::<std::collections::BTreeSet<_>>(),
                t.keys().collect::<std::collections::BTreeSet<_>>(),
                "{tag} key set differs from en"
            );
        }
    }

    #[test]
    fn placeholder_counts_match_across_en_ru_uk() {
        fn count(s: &str) -> usize {
            s.matches("{}").count()
        }
        let e = en();
        for (k, v) in e {
            let want = count(v);
            for tag in ["ru", "uk"] {
                let t = table(tag);
                let got = count(t.get(k).copied().unwrap_or("<missing>"));
                assert_eq!(got, want, "{tag} placeholder count mismatch for {k}");
            }
        }
    }

    #[test]
    fn de_overlay_is_subset_and_falls_back_to_en() {
        let e = en();
        let overlay = de_overlay();
        let ov_keys: std::collections::BTreeSet<&str> = overlay.keys().copied().collect();
        let en_keys: std::collections::BTreeSet<&str> = e.keys().copied().collect();
        for k in &ov_keys {
            assert!(en_keys.contains(k), "de overlay key {k} missing in en");
        }
        // overlaid values are kept as-is
        let de = table("de");
        for (k, v) in &overlay {
            assert_eq!(de.get(k).copied(), Some(*v), "de overlay value mismatch for {k}");
        }
        // non-overlaid keys fall back to en
        assert_eq!(tr("de", "view.agenda").unwrap(), "Agenda");
        assert_eq!(tr("de", "login.ok").unwrap(), tr("en", "login.ok").unwrap());
    }

    #[test]
    fn no_indonesian_id_in_registry() {
        assert!(!LAUNCH_LOCALES.contains(&"id"));
        assert!(!SUPPORTED_LOCALES.contains(&"id"));
        assert!(!is_supported("id"));
        assert_eq!(resolve_locale(Some("id")), "en");
        assert_eq!(resolve_locale(Some("id-ID")), "en");
    }

    #[test]
    fn week_starts_monday_and_clock_format_follows_locale() {
        for tag in SUPPORTED_LOCALES {
            assert_eq!(first_weekday(tag), 1, "{tag} starts week on Monday");
        }
        assert!(!prefers_24h("en"));
        assert!(prefers_24h("ru"));
        assert!(prefers_24h("uk"));
        assert!(prefers_24h("de"));
    }

    #[test]
    fn weekday_names_nonempty_and_distinct_per_locale() {
        // 2026-12-14 is a Monday; 2026-12-20 is the following Sunday.
        let tags = ["en", "ru", "uk", "de"];
        let week: Vec<chrono::NaiveDate> = (0..7)
            .map(|i| chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap() + chrono::Duration::days(i))
            .collect();
        assert_eq!(week.len(), 7);
        for tag in tags {
            let names: Vec<String> = week.iter().map(|d| weekday_name(tag, d).to_string()).collect();
            assert!(names.iter().all(|n| !n.is_empty()), "{tag} empty weekday name");
            // distinct within the locale
            let unique: std::collections::BTreeSet<_> = names.iter().collect();
            assert_eq!(unique.len(), 7, "{tag} weekday names not distinct");
        }
        // concrete anchors: Monday -> Mon-like token, Sunday -> Sun-like token
        assert_eq!(weekday_name("en", &week[0]), "Mon");
        assert_eq!(weekday_name("en", &week[6]), "Sun");
        assert_eq!(weekday_name("ru", &week[0]), "пн");
        assert_eq!(weekday_name("uk", &week[0]), "пн");
        assert_eq!(weekday_name("de", &week[0]), "Mo");
        assert_eq!(weekday_name("de", &week[6]), "So");
        // different writing systems never collide
        assert_ne!(weekday_name("en", &week[0]), weekday_name("ru", &week[0]));
        assert_ne!(weekday_name("en", &week[0]), weekday_name("de", &week[0]));
    }

    #[test]
    fn relative_minutes_and_date_forms_do_not_panic_for_all_locales() {
        let d = Utc.with_ymd_and_hms(2026, 12, 15, 14, 5, 0).unwrap();
        for tag in SUPPORTED_LOCALES {
            let rel = relative_minutes(tag, 5);
            assert!(!rel.is_empty(), "{tag} relative_minutes");
            let short = format_datetime(tag, &d, DateFormat::Short);
            let long = format_datetime(tag, &d, DateFormat::Long);
            assert!(!short.is_empty(), "{tag} short date form");
            assert!(!long.is_empty(), "{tag} long date form");
            assert_ne!(short, long, "{tag} short and long forms must differ");
        }
        // zero, negative and very large values never panic
        for tag in SUPPORTED_LOCALES {
            for n in [0, 1, -1, -2, -21, 1_000_001] {
                assert!(!relative_minutes(tag, n).is_empty(), "{tag} relative_minutes({n})");
            }
        }
    }

    #[test]
    fn relative_minutes_negative_values_use_absolute_plural_rules() {
        // negatives are classified on the magnitude: -1 is one minutes, -2 few
        assert_eq!(relative_minutes("ru", -1), "-1 минута");
        assert_eq!(relative_minutes("ru", -2), "-2 минуты");
        assert_eq!(relative_minutes("ru", -5), "-5 минут");
        assert_eq!(relative_minutes("uk", -2), "-2 хвилини");
        assert_eq!(relative_minutes("en", -1), "-1 min");
        assert_eq!(relative_minutes("de", -1), "-1 min");
        assert_eq!(relative_minutes("ru", 0), "0 минут");
        assert_eq!(relative_minutes("en", 0), "0 min");
    }

    #[test]
    fn month_name_clamps_out_of_range_months() {
        // 1 and 12 are the boundaries; out-of-range months clamp
        assert_eq!(month_name("en", 1), "Jan");
        assert_eq!(month_name("en", 12), "Dec");
        assert_eq!(month_name("ru", 13), "декабря");
        assert_eq!(month_name("ru", 0), "января");
        assert_eq!(month_name("uk", 99), "грудня");
        assert_eq!(month_name("de", 0), "Januar");
    }

    #[test]
    fn new_status_sync_keys_exist_in_launch_locales() {
        let keys = [
            // shortcuts (gcalendar_native::default_shortcuts ids)
            "shortcut.quick_add",
            "shortcut.search",
            "shortcut.create",
            "shortcut.view_day",
            "shortcut.view_week",
            "shortcut.view_month",
            "shortcut.view_agenda",
            "shortcut.today",
            "shortcut.toggle_sidebar",
            "shortcut.sync_now",
            "shortcut.dismiss",
            // period / status strip
            "period.agenda",
            "status.line",
            "status.taskbar.on",
            "status.taskbar.off",
            "status.snoozed",
            "policy.incremental",
            "policy.manual",
            // sync thread
            "sync.syncing",
            "sync.done",
            "sync.failed",
            "sync.db_error",
            "sync.runtime_error",
            "sync.revoked",
            // detail panel
            "detail.snap_motion",
            "motion.full",
            "motion.minimal",
            "motion.off",
            "conflict.reason.both",
            // validation
            "validation.summary",
            "validation.end_before_start",
            "validation.reminders_max",
            "validation.reminder_amount",
            "validation.color",
        ];
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            for k in keys {
                let v = t.get(k).copied();
                assert!(v.is_some_and(|s| !s.is_empty()), "{tag} missing {k}");
            }
        }
        // authoritative en values + real ru/uk translations
        assert_eq!(tr("en", "shortcut.create").unwrap(), "Create event");
        assert_eq!(tr("ru", "shortcut.create").unwrap(), "Создать событие");
        assert_eq!(tr("uk", "shortcut.create").unwrap(), "Створити подію");
        assert_eq!(tr("en", "sync.revoked").unwrap(), "Access revoked");
        assert_eq!(tr("ru", "sync.revoked").unwrap(), "Доступ отозван");
        assert_eq!(tr("uk", "sync.revoked").unwrap(), "Доступ відкликано");
        assert_eq!(tr("en", "status.taskbar.on").unwrap(), "on");
        assert_eq!(tr("ru", "status.taskbar.off").unwrap(), "выкл");
        assert_eq!(tr("uk", "status.taskbar.on").unwrap(), "увімк");
        assert_eq!(tr("en", "policy.manual").unwrap(), "manual");
        assert_eq!(tr("ru", "policy.incremental").unwrap(), "инкрементально");
        assert_eq!(tr("uk", "policy.manual").unwrap(), "вручну");
        assert_eq!(tr("en", "motion.full").unwrap(), "full");
        assert_eq!(tr("ru", "motion.minimal").unwrap(), "минимальная");
        assert_eq!(tr("uk", "motion.off").unwrap(), "вимк");
        // validation en values must match the core validate() messages exactly
        assert_eq!(tr("en", "validation.summary").unwrap(), "summary is required");
        assert_eq!(
            tr("en", "validation.end_before_start").unwrap(),
            "end must not be before start"
        );
        assert_eq!(
            tr("en", "validation.reminders_max").unwrap(),
            "at most 5 reminders per event"
        );
        assert_eq!(
            tr("en", "validation.reminder_amount").unwrap(),
            "reminder amount must be 0..=40320 minutes"
        );
        assert_eq!(
            tr("en", "validation.color").unwrap(),
            "color_id must be within the 11-color Google palette"
        );
        assert_eq!(tr("ru", "validation.summary").unwrap(), "название обязательно");
        assert_eq!(tr("uk", "validation.summary").unwrap(), "назва обов’язкова");
    }

    #[test]
    fn status_line_has_thirteen_placeholders_in_every_locale() {
        for tag in SUPPORTED_LOCALES {
            let tpl = tr(tag, "status.line").unwrap();
            assert_eq!(tpl.matches("{}").count(), 13, "{tag} status.line arg count");
        }
        // end-to-end render in the documented argument order:
        // title, poll, throttle, backoff, outbox, conflicts, ttl_days, snap,
        // agenda_days, tz, taskbar, policy, colors
        let out = fmt_msg(
            &tr("en", "status.line").unwrap(),
            &[
                "gcalendar",
                "30",
                "90",
                "[30, 120, 300]",
                "2",
                "1",
                "14",
                "15",
                "7",
                "UTC",
                "on",
                "incremental",
                "11",
            ],
        );
        assert_eq!(
            out,
            "gcalendar | poll 30s | throttle 90s | backoff [30, 120, 300] | outbox 2 | conflicts 1 (14d) | snap 15′ | agenda 7d | tz UTC | taskbar on | policy incremental | colors 11"
        );
    }

    #[test]
    fn multi_arg_new_keys_render_with_positional_args() {
        assert_eq!(
            fmt_msg(&tr("en", "period.agenda").unwrap(), &["12/14/2026", "7"]),
            "12/14/2026 +7d"
        );
        assert_eq!(fmt_msg(&tr("ru", "period.agenda").unwrap(), &["14.12.2026", "7"]), "14.12.2026 +7 дн.");
        assert_eq!(fmt_msg(&tr("en", "status.snoozed").unwrap(), &["Snooze", "5"]), "Snooze (+5 min)");
        assert_eq!(fmt_msg(&tr("ru", "status.snoozed").unwrap(), &["Отложить", "10"]), "Отложить (+10 мин)");
        assert_eq!(
            fmt_msg(&tr("en", "sync.done").unwrap(), &["me@x", "15.12.2026 09:15"]),
            "synced me@x (15.12.2026 09:15)"
        );
        assert_eq!(fmt_msg(&tr("en", "sync.failed").unwrap(), &["a@x: boom; b@y: baz"]), "a@x: boom; b@y: baz failed");
        assert_eq!(
            fmt_msg(&tr("en", "sync.db_error").unwrap(), &["locked"]),
            "sync store error: locked"
        );
        assert_eq!(
            fmt_msg(&tr("en", "sync.runtime_error").unwrap(), &["rt broke"]),
            "sync runtime error: rt broke"
        );
        assert_eq!(
            fmt_msg(&tr("en", "detail.snap_motion").unwrap(), &["15", "full"]),
            "Snap 15 min · motion full"
        );
        assert_eq!(
            fmt_msg(&tr("uk", "detail.snap_motion").unwrap(), &["5", "вимк"]),
            "крок 5 хв · анімація вимк"
        );
    }

    #[test]
    fn format_month_titles_capitalized_per_locale() {
        // December anchors from the task spec
        assert_eq!(format_month("en", 2026, 12), "December 2026");
        assert_eq!(format_month("ru", 2026, 12), "Декабрь 2026");
        assert_eq!(format_month("uk", 2026, 12), "Грудень 2026");
        assert_eq!(format_month("de", 2026, 12), "Dezember 2026");
        // boundaries and a mid-year month
        assert_eq!(format_month("en", 2026, 1), "January 2026");
        assert_eq!(format_month("ru", 2026, 6), "Июнь 2026");
        assert_eq!(format_month("uk", 2026, 6), "Червень 2026");
        assert_eq!(format_month("de", 2026, 6), "Juni 2026");
        // nominative, never the genitive used by the long date form
        assert_ne!(format_month("ru", 2026, 12), "декабря 2026");
        // unknown tags fall back to the English capitalization
        assert_eq!(format_month("xx", 2026, 12), "December 2026");
    }

    #[test]
    fn format_month_clamps_out_of_range() {
        assert_eq!(format_month("en", 2026, 0), "January 2026");
        assert_eq!(format_month("en", 2026, 13), "December 2026");
        assert_eq!(format_month("ru", 2026, 99), "Декабрь 2026");
        assert_eq!(format_month("uk", 2026, 0), "Січень 2026");
        assert_eq!(format_month("de", 2026, u32::MAX), "Dezember 2026");
    }
}
