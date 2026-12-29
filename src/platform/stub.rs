use super::Pick;
use crate::core::{Alert, Core};
use std::sync::Arc;

pub fn system_is_ukrainian() -> bool {
    std::env::var("LANG").is_ok_and(|l| l.starts_with("uk"))
}

pub fn system_is_dark() -> bool {
    false
}

/// Development only: there is no DPAPI here, so the key is stored as is.
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

pub fn set_autostart(on: bool) {
    eprintln!("[autostart] {on}");
}

pub fn notify(a: &Alert) {
    eprintln!("[notify] {:?} {} | {}", a.chat, a.title, a.body);
}

pub fn play_sound(name: &str, volume: f32) {
    eprintln!("[sound] {name} {volume} {:?} bytes", crate::sound::wav(name, volume).map(|w| w.len()));
}

pub fn refresh_tray() {}
pub fn allow_foreground(_pid: u32) {}
pub fn trim_memory() {}
pub fn work_area() -> Option<[f32; 4]> {
    None
}
pub fn is_foreground(_pid: u32) -> Option<bool> {
    None
}
pub fn style_window(_hwnd: isize, _bg: [u8; 3], _fg: [u8; 3], _dark: bool) {}

pub fn fatal(msg: &str) {
    eprintln!("{msg}");
}

pub fn open_url(url: &str) {
    eprintln!("[open] {url}");
}

pub fn open_page(file: &std::path::Path) {
    eprintln!("[open page] {}", file.display());
}

/// Test scripts choose the file ahead of time.
pub fn pick_file(what: Pick, _owner: isize) -> Option<String> {
    std::env::var(format!("FUNPAY_TRAY_PICK_{what:?}").to_uppercase()).ok()
}

/// Test scripts choose the hour.
pub fn local_hour() -> u32 {
    std::env::var("FUNPAY_TRAY_HOUR").ok().and_then(|h| h.parse().ok()).unwrap_or(12)
}

pub fn sha256(data: &[u8]) -> Option<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut c = Command::new("sha256sum").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
    c.stdin.take()?.write_all(data).ok()?;
    Some(String::from_utf8(c.wait_with_output().ok()?.stdout).ok()?.get(..64)?.to_owned())
}

pub fn install(_hidden: bool, _updated: bool) -> bool {
    false
}
pub fn uninstall(_quiet: bool) {}
pub fn remove(_wipe: bool, _quiet: bool) {}

pub fn first_instance() -> bool {
    true
}

pub fn run_tray(core: &Arc<Core>, hidden: bool) {
    if !hidden {
        core.show_window(None);
    }
    let mut line = String::new();
    while std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
        match line.trim() {
            "show" => core.show_window(None),
            "close" => core.close_window(),
            "quit" => break,
            _ => eprintln!("{}", core.summary()),
        }
        line.clear();
    }
    core.close_window();
}
