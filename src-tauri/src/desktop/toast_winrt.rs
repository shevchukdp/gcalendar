use tauri::AppHandle;
use tauri_plugin_deep_link::DeepLinkExt;

use crate::models::AppError;

pub const APP_AUMID: &str = "com.gcalendar.desktop";

pub fn ensure_toast_registration(app: &AppHandle) {
    let _ = app.deep_link().register_all();

    #[cfg(windows)]
    win_impl::ensure_windows_aumid(app);
}

#[cfg(windows)]
pub fn dispatch_toast_xml(
    xml: &str,
    tag: Option<&str>,
    group: Option<&str>,
) -> Result<(), AppError> {
    win_impl::dispatch_toast_xml(xml, tag, group)
}

#[cfg(not(windows))]
pub fn dispatch_toast_xml(
    _xml: &str,
    _tag: Option<&str>,
    _group: Option<&str>,
) -> Result<(), AppError> {
    Ok(())
}

#[cfg(windows)]
mod win_impl {
    use std::path::PathBuf;

    use tauri::{AppHandle, Manager};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, REG_SZ, RegCloseKey, RegCreateKeyW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows::core::{HSTRING, PCWSTR, w};

    use crate::desktop::d2d_renderer::utf16_z;
    use crate::models::AppError;

    use super::APP_AUMID;

    fn start_menu_lnk_exists() -> bool {
        let Ok(appdata) = std::env::var("APPDATA") else {
            return false;
        };
        let programs = PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        programs.join("gcalendar.lnk").is_file()
            || programs.join("gcalendar").join("gcalendar.lnk").is_file()
    }

    fn resolve_icon_path(app: &AppHandle) -> Option<String> {
        if let Ok(res_dir) = app.path().resource_dir() {
            let ico = res_dir.join("icons").join("icon.ico");
            if ico.is_file() {
                return Some(ico.to_string_lossy().into_owned());
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                let dev_ico = parent
                    .parent()
                    .and_then(|p| p.parent())
                    .map(|p| p.join("icons").join("icon.ico"));
                if let Some(p) = dev_ico {
                    if p.is_file() {
                        return Some(p.to_string_lossy().into_owned());
                    }
                }
            }
            return Some(exe.to_string_lossy().into_owned());
        }
        None
    }

    fn write_reg_sz(hkey: HKEY, name: &str, value: &str) {
        let name_u16 = utf16_z(name);
        let val_u16 = utf16_z(value);
        let bytes = unsafe {
            std::slice::from_raw_parts(
                val_u16.as_ptr().cast::<u8>(),
                val_u16.len() * std::mem::size_of::<u16>(),
            )
        };
        unsafe {
            let _ = RegSetValueExW(
                hkey,
                PCWSTR(name_u16.as_ptr()),
                None,
                REG_SZ,
                Some(bytes),
            );
        }
    }

    pub fn ensure_windows_aumid(app: &AppHandle) {
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(w!("com.gcalendar.desktop"));
        }

        if start_menu_lnk_exists() {
            return;
        }

        let subkey = utf16_z(&format!("Software\\Classes\\AppUserModelId\\{APP_AUMID}"));
        let mut hkey = HKEY::default();
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut hkey) };
        if status == ERROR_SUCCESS {
            write_reg_sz(hkey, "DisplayName", "gcalendar");
            if let Some(icon) = resolve_icon_path(app) {
                write_reg_sz(hkey, "IconUri", &icon);
            }
            unsafe {
                let _ = RegCloseKey(hkey);
            }
        }
    }

    struct ComGuard {
        should_uninit: bool,
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub fn dispatch_toast_xml(
        xml: &str,
        tag: Option<&str>,
        group: Option<&str>,
    ) -> Result<(), AppError> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _com_guard = ComGuard {
            should_uninit: hr.is_ok(),
        };

        let doc = XmlDocument::new()
            .map_err(|e| AppError::desktop(format!("XmlDocument::new failed: {e}")))?;
        doc.LoadXml(&HSTRING::from(xml))
            .map_err(|e| AppError::desktop(format!("XmlDocument::LoadXml failed: {e}")))?;

        let toast = ToastNotification::CreateToastNotification(&doc).map_err(|e| {
            AppError::desktop(format!("CreateToastNotification failed: {e}"))
        })?;

        if let Some(raw_tag) = tag {
            let short = if raw_tag.len() <= 60 {
                raw_tag.to_string()
            } else {
                use sha2::{Digest, Sha256};
                let digest = Sha256::digest(raw_tag.as_bytes());
                digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
            };
            let _ = toast.SetTag(&HSTRING::from(short));
        }
        if let Some(raw_group) = group {
            let short: String = raw_group.chars().take(60).collect();
            let _ = toast.SetGroup(&HSTRING::from(short));
        }

        let notifier =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_AUMID))
                .map_err(|e| {
                    AppError::desktop(format!("CreateToastNotifierWithId failed: {e}"))
                })?;

        notifier
            .Show(&toast)
            .map_err(|e| AppError::desktop(format!("ToastNotifier::Show failed: {e}")))?;
        Ok(())
    }
}
