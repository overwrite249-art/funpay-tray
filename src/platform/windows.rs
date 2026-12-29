use super::Pick;
use crate::core::{Alert, Core};
use crate::i18n::t;
use crate::model::now_unix;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
use windows::Win32::Media::Multimedia::mciSendStringW;
use windows::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCryptHash, CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, IInspectable, Interface, PCWSTR, PWSTR, w};

pub(super) const APP_ID: &str = "FunPayTray";
pub(super) const CLASS: PCWSTR = w!("FunPayTrayWindow");
const WM_TRAY: u32 = WM_APP + 1;
const WM_SHOW: u32 = WM_APP + 2;
const WM_REFRESH: u32 = WM_APP + 3;
const TRIM_TIMER: usize = 1;
const HOTKEY: i32 = 1;

static CORE: OnceLock<Arc<Core>> = OnceLock::new();
static TRAY: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
/// Clicks only reach notifications that are still alive.
static TOASTS: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn tray_hwnd() -> HWND {
    HWND(TRAY.load(Relaxed) as *mut _)
}

pub fn system_is_ukrainian() -> bool {
    const LANG_UKRAINIAN: u16 = 0x22;
    unsafe { GetUserDefaultUILanguage() & 0x3ff == LANG_UKRAINIAN }
}

/// The "app mode" from Windows' color settings.
pub fn system_is_dark() -> bool {
    let (mut light, mut size) = (1u32, 4u32);
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        );
    }
    light == 0
}

// ---- secrets ----

fn blob_op(
    data: &[u8],
    f: impl Fn(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    f(&input, &mut out).ok()?;
    if out.pbData.is_null() {
        return None;
    }
    unsafe {
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        Some(v)
    }
}

/// Encrypts for the current Windows user (DPAPI). Other users and other
/// computers cannot decrypt the result.
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    blob_op(data, |i, o| unsafe { CryptProtectData(i, PCWSTR::null(), None, None, None, 1, o) })
}

pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    blob_op(data, |i, o| unsafe { CryptUnprotectData(i, None, None, None, None, 1, o) })
}

/// Lowercase hex.
pub fn sha256(data: &[u8]) -> Option<String> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) }.ok().ok()?;
    Some(out.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn local_hour() -> u32 {
    unsafe { GetLocalTime() }.wHour.into()
}

// ---- registry ----

pub(super) fn reg_set(key: &str, name: &str, value: &str) {
    let v = wide(value);
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(v.as_ptr().cast()),
            (v.len() * 2) as u32,
        );
    }
}

/// Adds or removes the per-user startup entry.
pub fn set_autostart(on: bool) {
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    if on {
        if let Ok(exe) = std::env::current_exe() {
            reg_set(RUN, APP_ID, &format!("\"{}\" --tray", exe.display()));
        }
    } else {
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &HSTRING::from(APP_ID));
        }
    }
}

// ---- notifications ----

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push('\n'),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub fn notify(a: &Alert) {
    if toast(a).is_err() {
        balloon(a);
    }
}

fn toast(a: &Alert) -> windows::core::Result<()> {
    // Keeps Windows' notification library loaded. The calls below cache pointers
    // into it, but the thread that shows a toast may end right after.
    static LOADED: OnceLock<bool> = OnceLock::new();
    LOADED.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok());
    let body: String = a.body.chars().take(400).collect();
    let actions = if a.chat.is_some() {
        format!(
            r#"<actions><input id="reply" type="text" placeHolderContent="{}"/><action content="{}" arguments="reply" hint-inputId="reply"/></actions>"#,
            escape(t("Reply…", "Відповісти…")),
            escape(t("Send", "Надіслати")),
        )
    } else {
        String::new()
    };
    // Silent, because the app plays the sound the user picked.
    let xml = format!(
        r#"<toast launch="open"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{actions}<audio silent="true"/></toast>"#,
        escape(&a.title),
        escape(&body),
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    if let Some(chat) = a.chat {
        // A newer message from the same person replaces the older notification.
        toast.SetTag(&HSTRING::from(chat.to_string()))?;
        toast.SetGroup(&HSTRING::from("chat"))?;
    }
    let chat = a.chat;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
        let Some(core) = CORE.get() else { return Ok(()) };
        let args = args.ok().and_then(|a| a.cast::<ToastActivatedEventArgs>());
        let is_reply = args.as_ref().is_ok_and(|a| a.Arguments().is_ok_and(|s| s == "reply"));
        match (is_reply, chat) {
            (true, Some(chat)) => {
                let text = args
                    .and_then(|a| a.UserInput())
                    .and_then(|i| i.Lookup(&HSTRING::from("reply")))
                    .and_then(|v| v.cast::<IPropertyValue>())
                    .and_then(|v| v.GetString())
                    .unwrap_or_default();
                core.reply(chat, &text.to_string_lossy());
            }
            _ => core.show_window(chat),
        }
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)?;
    let mut keep = TOASTS.lock().unwrap();
    if keep.len() >= 12 {
        keep.remove(0);
    }
    keep.push(toast);
    Ok(())
}

/// The older notification style, for systems where toasts are unavailable.
fn balloon(a: &Alert) {
    let mut d = icon_data();
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_NONE | NIIF_NOSOUND;
    copy_to(&mut d.szInfoTitle, &a.title);
    copy_to(&mut d.szInfo, if a.body.is_empty() { " " } else { &a.body });
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

fn copy_to(dst: &mut [u16], s: &str) {
    let max = dst.len() - 1;
    let mut n = 0;
    for c in s.chars() {
        let mut b = [0u16; 2];
        let e = c.encode_utf16(&mut b);
        if n + e.len() > max {
            break;
        }
        dst[n..n + e.len()].copy_from_slice(e);
        n += e.len();
    }
    dst[n] = 0;
}

// ---- sound ----

pub fn play_sound(name: &str, volume: f32) {
    let (name, volume) = (name.to_owned(), volume.clamp(0.0, 1.0));
    if name == "none" || volume == 0.0 {
        return;
    }
    let _ = std::thread::Builder::new().spawn(move || {
        if let Some(wav) = crate::sound::wav(&name, volume) {
            unsafe {
                let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_SYNC | SND_NODEFAULT);
            }
            return;
        }
        // A file of the user's: MCI plays both .wav and .mp3 without extra code.
        if name.contains('"') || !std::path::Path::new(&name).is_file() {
            return;
        }
        let alias = format!("fpt{}", now_unix());
        let mci = |cmd: String| unsafe { mciSendStringW(&HSTRING::from(cmd), None, None) == 0 };
        if mci(format!("open \"{name}\" type mpegvideo alias {alias}")) {
            mci(format!("setaudio {alias} volume to {}", (volume * 1000.0) as u32));
            mci(format!("play {alias} wait"));
            mci(format!("close {alias}"));
        }
    });
}

// ---- windows ----

pub fn allow_foreground(pid: u32) {
    unsafe {
        let _ = AllowSetForegroundWindow(pid);
    }
}

/// Whether the window the user is working in belongs to this process.
pub fn is_foreground(pid: u32) -> Option<bool> {
    unsafe {
        let mut owner = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner));
        Some(owner == pid)
    }
}

/// Hands unused memory back to Windows.
pub fn trim_memory() {
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// The part of the main screen the taskbar leaves free, as x, y, width and
/// height. Call before the window exists: the process is not DPI aware yet, so
/// Windows answers in the scaled units the window size uses.
pub fn work_area() -> Option<[f32; 4]> {
    let mut r = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut r).cast()), Default::default()) }.ok()?;
    (r.right > r.left && r.bottom > r.top)
        .then(|| [r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32])
}

/// Colors the native title bar to match the theme (Windows 11; older versions
/// only follow the dark/light part).
pub fn style_window(hwnd: isize, bg: [u8; 3], fg: [u8; 3], dark: bool) {
    let h = HWND(hwnd as *mut _);
    let bgr = |c: [u8; 3]| u32::from_le_bytes([c[0], c[1], c[2], 0]);
    let set = |attr, v: u32| unsafe {
        let _ = DwmSetWindowAttribute(h, attr, std::ptr::from_ref(&v).cast(), 4);
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, dark.into());
    set(DWMWA_CAPTION_COLOR, bgr(bg));
    set(DWMWA_TEXT_COLOR, bgr(fg));
}

pub fn fatal(msg: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(msg), w!("FunPay Tray"), MB_ICONERROR);
    }
}

pub fn open_url(url: &str) {
    // Never hand anything but a web address to the shell.
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Opens a page this app has written itself, in the browser.
pub fn open_page(file: &std::path::Path) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(file.as_os_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Blocks until the dialog closes; call it off the UI thread.
pub fn pick_file(what: Pick, owner: isize) -> Option<String> {
    let filter = match what {
        Pick::Sound => format!("{} (*.wav, *.mp3)\0*.wav;*.mp3\0\0", t("Sound", "Звук")),
        Pick::Picture => {
            format!("{} (*.png, *.jpg, *.gif, *.webp)\0*.png;*.jpg;*.jpeg;*.gif;*.webp\0\0", t("Image", "Зображення"))
        }
        Pick::Csv => "CSV (*.csv)\0*.csv\0\0".to_owned(),
    };
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let mut buf = vec![0u16; 2048];
    if what == Pick::Csv {
        copy_to(&mut buf, t("funpay-orders.csv", "funpay-замовлення.csv"));
    }
    let mut o = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner as *mut _),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrDefExt: if what == Pick::Csv { w!("csv") } else { PCWSTR::null() },
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_HIDEREADONLY,
        ..Default::default()
    };
    let ok = unsafe {
        if what == Pick::Csv {
            o.Flags |= OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
            GetSaveFileNameW(&mut o)
        } else {
            o.Flags |= OFN_FILEMUSTEXIST;
            GetOpenFileNameW(&mut o)
        }
    };
    let len = buf.iter().position(|&c| c == 0)?;
    (ok.as_bool() && len > 0).then(|| String::from_utf16_lossy(&buf[..len]))
}

// ---- tray ----

/// `false` if the app already runs; the running copy is asked to show itself.
pub fn first_instance() -> bool {
    unsafe {
        // The handle is kept open on purpose until the process ends.
        let handle = CreateMutexW(None, false, w!("Local\\FunPayTray"));
        if handle.is_err() || GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        if let Ok(h) = FindWindowW(CLASS, PCWSTR::null()) {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            allow_foreground(pid);
            let _ = PostMessageW(Some(h), WM_SHOW, WPARAM(0), LPARAM(0));
        }
        false
    }
}

fn icon_data() -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: tray_hwnd(), uID: 1, ..Default::default() }
}

fn make_icon(core: &Core) -> Option<HICON> {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64);
    let mut px = crate::iconart::icon_rgba(size as u32, core.unread(), !core.online());
    px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    let mask = vec![0u8; (size * size) as usize];
    unsafe { CreateIcon(None, size, size, 1, 32, mask.as_ptr(), px.as_ptr()).ok() }
}

fn update_icon(add: bool) {
    let Some(core) = CORE.get() else { return };
    let mut d = icon_data();
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    d.uCallbackMessage = WM_TRAY;
    let icon = make_icon(core);
    d.hIcon = icon.unwrap_or_default();
    copy_to(&mut d.szTip, &core.summary());
    unsafe {
        if add {
            let _ = Shell_NotifyIconW(NIM_ADD, &d);
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
        } else {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
        if let Some(i) = icon {
            let _ = DestroyIcon(i);
        }
    }
}

pub fn refresh_tray() {
    if TRAY.load(Relaxed) != 0 {
        unsafe {
            let _ = PostMessageW(Some(tray_hwnd()), WM_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

fn show_menu(hwnd: HWND, core: &Arc<Core>) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let item = |id: usize, checked: bool, text: &str| {
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, flags, id, &HSTRING::from(text));
        };
        let line = || {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        };
        item(1, false, t("Open", "Відкрити"));
        let _ = SetMenuDefaultItem(menu, 1, 0);
        line();
        item(2, core.muted(), t("Mute for an hour", "Без сповіщень годину"));
        item(3, core.auto_raise(), t("Raise offers automatically", "Автопідняття пропозицій"));
        item(4, core.stay_online(), t("Online while the PC is on", "Онлайн, поки ПК увімкнено"));
        line();
        item(5, false, t("Quit", "Вийти"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu would not close on an outside click.
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match id.0 {
            1 => core.show_window(None),
            2 => core.set_mute(if core.muted() { None } else { Some(now_unix() + 3600) }),
            3 => core.change_cfg(|c| c.auto_raise = !c.auto_raise),
            4 => core.change_cfg(|c| c.stay_online = !c.stay_online),
            5 => {
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

/// Ctrl+Alt+F. If another program already owns it, nothing happens.
fn set_hotkey(hwnd: HWND, on: bool) {
    static SET: AtomicBool = AtomicBool::new(false);
    if SET.swap(on, Relaxed) == on {
        return;
    }
    unsafe {
        let _ = if on {
            RegisterHotKey(Some(hwnd), HOTKEY, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(b'F'))
        } else {
            UnregisterHotKey(Some(hwnd), HOTKEY)
        };
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(core) = CORE.get() else { return unsafe { DefWindowProcW(hwnd, msg, wp, lp) } };
    match msg {
        WM_TRAY => match (lp.0 as u32) & 0xffff {
            NIN_SELECT | NIN_BALLOONUSERCLICK => core.show_window(None),
            WM_CONTEXTMENU => show_menu(hwnd, core),
            _ => {}
        },
        WM_SHOW => core.show_window(None),
        WM_REFRESH => {
            update_icon(false);
            set_hotkey(hwnd, core.hotkey());
        }
        WM_HOTKEY => core.show_window(None),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC => {
            // Back from sleep: reconnect now instead of waiting for the timer.
            core.wake();
            return LRESULT(1);
        }
        WM_TIMER if wp.0 == TRIM_TIMER => unsafe {
            trim_memory();
            SetTimer(Some(hwnd), TRIM_TIMER, 10 * 60 * 1000, None);
        },
        WM_DESTROY => unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data());
            PostQuitMessage(0);
        },
        m if TASKBAR_CREATED.get() == Some(&m) => update_icon(true),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Shows the tray icon and blocks until the user quits.
pub fn run_tray(core: &Arc<Core>, hidden: bool) {
    let _ = CORE.set(core.clone());
    // Lets notifications carry the app's name without installing a shortcut.
    let about = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
    reg_set(&about, "DisplayName", "FunPay Tray");
    let icon = crate::config::dir().join("icon.png");
    let _ = std::fs::create_dir_all(crate::config::dir());
    let drawn = crate::iconart::icon_rgba(96, 0, false);
    if image::save_buffer(&icon, &drawn, 96, 96, image::ExtendedColorType::Rgba8).is_ok() {
        reg_set(&about, "IconUri", &icon.to_string_lossy());
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID));
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let module = GetModuleHandleW(None).unwrap_or_default();
        let class =
            WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("FunPay Tray"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        ) else {
            return fatal(t("Cannot create the tray icon", "Не вдалося створити іконку в треї"));
        };
        TRAY.store(hwnd.0 as isize, Relaxed);
        update_icon(true);
        set_hotkey(hwnd, core.hotkey());
        SetTimer(Some(hwnd), TRIM_TIMER, 20_000, None);
        if !hidden {
            core.show_window(None);
        }
        if std::env::args().any(|a| a == "--installed") {
            notify(&Alert {
                chat: None,
                title: t("FunPay Tray is installed", "FunPay Tray встановлено").into(),
                body: t(
                    "It's in the Start menu and on the desktop, and starts with Windows. To remove it, open Settings, Apps.",
                    "Він є в меню «Пуск» і на робочому столі та запускається з Windows. Видалити: Налаштування, Програми.",
                )
                .into(),
            });
        }
        if std::env::args().any(|a| a == "--updated") {
            notify(&Alert {
                chat: None,
                title: format!(
                    "{} {}",
                    t("FunPay Tray is now version", "FunPay Tray оновлено до версії"),
                    env!("CARGO_PKG_VERSION")
                ),
                body: t("What's new is on GitHub, under Releases.", "Що нового: на GitHub у розділі Releases.").into(),
            });
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        TRAY.store(0, Relaxed);
    }
    core.close_window();
}
