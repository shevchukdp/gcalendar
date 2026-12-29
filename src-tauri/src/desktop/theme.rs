use crate::models::ThemeMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsThemeState {
    pub system_uses_light_theme: bool,
    pub apps_use_light_theme: bool,
}

impl Default for WindowsThemeState {
    fn default() -> Self {
        Self {
            system_uses_light_theme: false,
            apps_use_light_theme: true,
        }
    }
}

pub fn resolve_taskbar_is_dark(mode: ThemeMode, os_theme: WindowsThemeState) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => !os_theme.system_uses_light_theme,
    }
}

pub fn resolve_pill_is_dark(mode: ThemeMode, os_theme: WindowsThemeState) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => !os_theme.apps_use_light_theme,
    }
}

#[cfg(windows)]
pub fn read_windows_theme() -> WindowsThemeState {
    use std::ffi::c_void;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegGetValueW, RRF_RT_REG_DWORD};
    use windows::core::w;

    fn read_dword(value_name: windows::core::PCWSTR, default: bool) -> bool {
        let mut data: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                value_name,
                RRF_RT_REG_DWORD,
                None,
                Some((&mut data as *mut u32).cast::<c_void>()),
                Some(&mut size),
            )
        };
        if status == ERROR_SUCCESS {
            data != 0
        } else {
            default
        }
    }

    WindowsThemeState {
        system_uses_light_theme: read_dword(w!("SystemUsesLightTheme"), false),
        apps_use_light_theme: read_dword(w!("AppsUseLightTheme"), true),
    }
}

#[cfg(not(windows))]
pub fn read_windows_theme() -> WindowsThemeState {
    WindowsThemeState::default()
}
