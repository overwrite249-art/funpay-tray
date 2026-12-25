//! Installs the program for the current user, without admin rights: a copy in
//! `%LOCALAPPDATA%\Programs`, shortcuts, and an entry in Windows' list of apps.
use super::windows::{APP_ID, CLASS, allow_foreground, reg_set, set_autostart};
use crate::config::{self, Config};
use crate::i18n::t;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserProgramFiles, IShellLinkW, KF_FLAG_CREATE, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HSTRING, Interface, PCWSTR, w};

const NAME: &str = "FunPay Tray";
const EXE: &str = "funpay-tray.exe";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\FunPayTray";

fn folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).ok()?;
        let path = OsString::from_wide(p.as_wide()).into();
        CoTaskMemFree(Some(p.0.cast()));
        Some(path)
    }
}

fn home() -> Option<PathBuf> {
    Some(folder(&FOLDERID_UserProgramFiles)?.join(NAME))
}

fn link_in(id: &GUID) -> Option<PathBuf> {
    Some(folder(id)?.join(format!("{NAME}.lnk")))
}

fn same(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn parts(version: &str) -> Vec<u32> {
    version.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

fn installed_version() -> String {
    let mut buf = [0u16; 32];
    let mut size = size_of_val(&buf) as u32;
    unsafe {
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(ENTRY),
            w!("DisplayVersion"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        );
        if r != ERROR_SUCCESS {
            return String::new();
        }
    }
    String::from_utf16_lossy(&buf).trim_end_matches('\0').to_owned()
}

/// Asks a running copy to quit and waits until it has.
fn close_running() {
    unsafe {
        let Ok(h) = FindWindowW(CLASS, PCWSTR::null()) else { return };
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid);
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        if let Ok(p) = process {
            WaitForSingleObject(p, 10_000);
            let _ = CloseHandle(p);
        }
    }
}

/// Repeats until it works: a copy that is closing holds its file a little longer.
fn retry(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..40 {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

fn shortcut(at: &Path, exe: &Path) -> windows::core::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe.as_os_str()))?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
    }
}

fn register(exe: &Path, first: bool, bytes: usize) {
    let path = exe.display().to_string();
    let dir = exe.parent().unwrap_or(exe).display().to_string();
    for (name, value) in [
        ("DisplayName", NAME),
        ("DisplayVersion", VERSION),
        ("DisplayIcon", &path),
        ("InstallLocation", &dir),
        ("Publisher", "overwrite249-art"),
        ("URLInfoAbout", "https://github.com/overwrite249-art/funpay-tray"),
        ("UninstallString", &format!("\"{path}\" --uninstall")),
        ("QuietUninstallString", &format!("\"{path}\" --uninstall --quiet")),
    ] {
        reg_set(ENTRY, name, value);
    }
    for (name, value) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", bytes as u32 / 1024)] {
        unsafe {
            let data = Some(std::ptr::from_ref(&value).cast());
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(ENTRY), &HSTRING::from(name), REG_DWORD.0, data, 4);
        }
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    if let Some(at) = link_in(&FOLDERID_Programs) {
        let _ = shortcut(&at, exe);
    }
    // Once only: whoever deletes the desktop icon does not want it back after an update.
    if let (true, Some(at)) = (first, link_in(&FOLDERID_Desktop)) {
        let _ = shortcut(&at, exe);
    }
}

/// Installs or updates, then starts the installed copy. `true` means that copy
/// has taken over; `false` means this one should carry on where it is.
pub fn install(hidden: bool, updated: bool) -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let (Some(home), Ok(me)) = (home(), std::env::current_exe()) else { return false };
    let exe = home.join(EXE);
    if same(&me, &exe) {
        return false;
    }
    let Ok(new) = std::fs::read(&me) else { return false };
    let first = !exe.exists();
    // An old download must not replace a newer installed version.
    if first || parts(&installed_version()) <= parts(VERSION) {
        if first || std::fs::read(&exe).ok().as_ref() != Some(&new) {
            close_running();
            let next = exe.with_extension("new");
            let written = std::fs::create_dir_all(&home).is_ok() && std::fs::write(&next, &new).is_ok();
            if !written || !retry(|| std::fs::rename(&next, &exe).is_ok()) {
                let _ = std::fs::remove_file(&next);
                // The old copy was closed for this, so bring it back.
                return !first && start(&exe, false, hidden, false);
            }
        }
        register(&exe, first, new.len());
    }
    start(&exe, first, hidden, updated)
}

fn start(exe: &Path, first: bool, hidden: bool, updated: bool) -> bool {
    let mut cmd = Command::new(exe);
    for (on, flag) in [(first, "--installed"), (hidden, "--tray"), (updated && !first, "--updated")] {
        if on {
            cmd.arg(flag);
        }
    }
    let child = cmd.spawn();
    if let Ok(c) = &child {
        allow_foreground(c.id());
    }
    child.is_ok()
}

/// Started from Windows' list of apps.
pub fn uninstall(quiet: bool) {
    Config::load().apply_lang();
    let mut wipe = quiet;
    if !quiet {
        let ask = t(
            "Remove FunPay Tray.\n\nAlso delete its settings and the saved FunPay key?",
            "Видалення FunPay Tray.\n\nВидалити також налаштування і збережений ключ FunPay?",
        );
        let answer = unsafe { MessageBoxW(None, &HSTRING::from(ask), w!("FunPay Tray"), MB_YESNOCANCEL | MB_ICONQUESTION) };
        if answer != IDYES && answer != IDNO {
            return;
        }
        wipe = answer == IDYES;
    }
    // A running program cannot delete its own file, so a temporary copy does it.
    let helper = std::env::temp_dir().join("funpay-tray-uninstall.exe");
    let Ok(me) = std::env::current_exe() else { return };
    if std::fs::copy(&me, &helper).is_err() {
        return;
    }
    let mut cmd = Command::new(&helper);
    cmd.arg("--remove");
    for (on, flag) in [(wipe, "--wipe"), (quiet, "--quiet")] {
        if on {
            cmd.arg(flag);
        }
    }
    let _ = cmd.spawn();
}

/// The second half of uninstalling, run by the temporary copy.
pub fn remove(wipe: bool, quiet: bool) {
    Config::load().apply_lang();
    close_running();
    set_autostart(false);
    for at in [link_in(&FOLDERID_Programs), link_in(&FOLDERID_Desktop)].into_iter().flatten() {
        let _ = std::fs::remove_file(at);
    }
    let gone = home().is_none_or(|home| {
        let exe = home.join(EXE);
        let gone = retry(|| !exe.exists() || std::fs::remove_file(&exe).is_ok());
        let _ = std::fs::remove_dir(&home);
        gone
    });
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(ENTRY));
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"Software\Classes\AppUserModelId\{APP_ID}")));
    }
    if wipe {
        config::wipe();
    }
    if !quiet {
        let text = if gone {
            t("FunPay Tray has been removed.", "FunPay Tray видалено.")
        } else {
            t(
                "FunPay Tray is still open somewhere, so its file could not be deleted.",
                "FunPay Tray досі десь відкритий, тому його файл не вдалося видалити.",
            )
        };
        unsafe {
            MessageBoxW(None, &HSTRING::from(text), w!("FunPay Tray"), MB_ICONINFORMATION);
        }
    }
}
