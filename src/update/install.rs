//! Install-mode detection and elevated installer launch (Windows).

use std::path::Path;

use super::{UpdateError, UpdateErrorKind};

/// Inno Setup uninstall key written by `installer/RFM.iss`.
const UNINSTALL_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{B6D6C6F8-5A4B-4D0B-9B2F-6E1C2A7D9F11}_is1";
const INSTALL_LOCATION_VALUE: &str = "InstallLocation";

/// How the currently running executable was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallMode {
    /// Installed by `RFM-Setup.exe`; in-app updates can run the installer.
    Installed,
    /// Portable single-file executable; only open the releases page.
    Portable,
}

/// Detects whether the current executable lives in the Inno Setup install
/// directory.
pub fn detect_install_mode() -> InstallMode {
    #[cfg(windows)]
    {
        if let Ok(exe) = std::env::current_exe()
            && is_installed_executable(&exe)
        {
            return InstallMode::Installed;
        }
    }
    InstallMode::Portable
}

/// Whether `exe` is located below an install location recorded in the Inno
/// Setup uninstall entries.
pub fn is_installed_executable(exe: &Path) -> bool {
    let Some(dir) = exe.parent() else {
        return false;
    };
    let locations = registry_install_locations();
    matches_install_location(&locations, dir)
}

/// Pure comparison helper (unit tested).
pub fn matches_install_location(locations: &[std::path::PathBuf], exe_dir: &Path) -> bool {
    locations
        .iter()
        .any(|location| same_path(location, exe_dir))
}

fn same_path(a: &Path, b: &Path) -> bool {
    let normalize = |path: &Path| {
        std::fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase()
    };
    normalize(a) == normalize(b)
}

#[cfg(windows)]
fn registry_install_locations() -> Vec<std::path::PathBuf> {
    use std::ffi::c_void;
    use std::path::PathBuf;

    const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    const HKEY_CURRENT_USER: usize = 0x8000_0001;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const RRF_RT_REG_EXPAND_SZ: u32 = 0x0000_0004;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const KEY_WOW64_32KEY: u32 = 0x0200;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            hkey: *mut c_void,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            value_type: *mut u32,
            data: *mut c_void,
            data_len: *mut u32,
        ) -> i32;
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let subkey = wide(UNINSTALL_SUBKEY);
    let value = wide(INSTALL_LOCATION_VALUE);
    let mut locations = Vec::new();
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | view;
            let mut size: u32 = 0;
            let status = unsafe {
                RegGetValueW(
                    root as *mut c_void,
                    subkey.as_ptr(),
                    value.as_ptr(),
                    flags,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut size,
                )
            };
            if status != 0 || size == 0 {
                continue;
            }
            let mut buffer = vec![0u16; (size as usize).div_ceil(2) + 1];
            let mut read = (buffer.len() * std::mem::size_of::<u16>()) as u32;
            let status = unsafe {
                RegGetValueW(
                    root as *mut c_void,
                    subkey.as_ptr(),
                    value.as_ptr(),
                    flags,
                    std::ptr::null_mut(),
                    buffer.as_mut_ptr().cast::<c_void>(),
                    &mut read,
                )
            };
            if status != 0 {
                continue;
            }
            if let Some(end) = buffer.iter().position(|&ch| ch == 0) {
                buffer.truncate(end);
            }
            let text = String::from_utf16_lossy(&buffer);
            if !text.trim().is_empty() {
                locations.push(PathBuf::from(text.trim()));
            }
        }
    }
    locations
}

#[cfg(not(windows))]
fn registry_install_locations() -> Vec<std::path::PathBuf> {
    Vec::new()
}

/// Launches the downloaded Inno Setup installer elevated (`runas`, UAC) with
/// `/SILENT /CLOSEAPPLICATIONS /NORESTART`. The caller exits afterwards.
#[cfg(windows)]
pub fn launch_installer(path: &Path) -> Result<(), UpdateError> {
    use std::ffi::c_void;

    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
    const SW_SHOWNORMAL: i32 = 1;
    const ERROR_CANCELLED: i32 = 1223;
    const MANAGED_INSTALL_MARKER: &str = "/SILENT /CLOSEAPPLICATIONS /NORESTART";

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut c_void,
        lp_id_list: *mut c_void,
        lp_class: *const u16,
        hkey_class: *mut c_void,
        dw_hot_key: u32,
        h_icon_or_monitor: *mut c_void,
        h_process: *mut c_void,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteExW(exec_info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
        fn CoUninitialize();
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    if !path.is_file() {
        return Err(UpdateError::new(
            UpdateErrorKind::Install,
            "找不到已下载的更新安装包，请重新下载",
        ));
    }

    let verb = wide("runas");
    let file = wide(&path.to_string_lossy());
    let parameters = wide(MANAGED_INSTALL_MARKER);
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: std::ptr::null_mut(),
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: parameters.as_ptr(),
        lp_directory: std::ptr::null(),
        n_show: SW_SHOWNORMAL,
        h_inst_app: std::ptr::null_mut(),
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: std::ptr::null_mut(),
        dw_hot_key: 0,
        h_icon_or_monitor: std::ptr::null_mut(),
        h_process: std::ptr::null_mut(),
    };
    // ShellExecuteEx can delegate to shell extensions; initialise COM on this
    // thread when possible (S_OK = 0, S_FALSE = 1, failures are negative).
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    let init_result = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
    let ok = unsafe { ShellExecuteExW(&mut info) };
    if init_result >= 0 {
        unsafe {
            CoUninitialize();
        }
    }
    if ok == 0 {
        let error = std::io::Error::last_os_error();
        let code = error.raw_os_error().unwrap_or(0);
        if code == ERROR_CANCELLED {
            return Err(UpdateError::new(UpdateErrorKind::Install, "已取消安装更新"));
        }
        return Err(UpdateError::new(
            UpdateErrorKind::Install,
            format!("无法启动安装程序（错误 {code}），请手动运行下载的安装包"),
        ));
    }
    if !info.h_process.is_null() {
        unsafe {
            CloseHandle(info.h_process);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn launch_installer(_path: &Path) -> Result<(), UpdateError> {
    Err(UpdateError::new(
        UpdateErrorKind::Unsupported,
        "当前平台不支持应用内更新",
    ))
}
