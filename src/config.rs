//! Settings on disk. The session key is kept in a separate, encrypted file and
//! never enters this struct, so it can be sent to the window as is.
use crate::theme::Theme;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    Auto,
    English,
    #[default]
    Ukrainian,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub lang: Lang,
    /// Also switch the FunPay account to the app's language, so that game names,
    /// statuses and FunPay's own messages arrive translated.
    pub translate_site: bool,
    pub poll_secs: f32,
    /// Start with Windows, hidden in the tray, so the account shows as online.
    pub stay_online: bool,
    pub notify: bool,
    /// Show the message text in notifications, not only who wrote.
    pub notify_text: bool,
    /// A built-in sound name, `none`, or a path to a .wav/.mp3 file.
    pub sound: String,
    pub volume: f32,
    pub auto_raise: bool,
    /// Sections the user excluded from raising.
    pub raise_skip: Vec<i64>,
    pub muted: Vec<i64>,
    pub templates: Vec<Template>,
    pub theme: String,
    pub themes: Vec<Theme>,
    /// Color buyers by how many orders they made.
    pub ranks: bool,
    pub window: [f32; 2],
    pub tray_hint_shown: bool,
    /// Whether installing or the first sign-in already switched `stay_online` on.
    pub online_set_up: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lang: Lang::default(),
            translate_site: false,
            poll_secs: 4.0,
            stay_online: false,
            notify: true,
            notify_text: true,
            sound: "drop".into(),
            volume: 0.8,
            auto_raise: false,
            raise_skip: vec![],
            muted: vec![],
            templates: vec![
                Template {
                    name: "Привіт".into(), text: "Привіт, {name}! Чим можу допомогти?".into()
                },
                Template {
                    name: "Дякую".into(),
                    text: "Дякую за замовлення, {name}! Якщо все працює, підтвердіть його, будь ласка.".into(),
                },
            ],
            theme: if crate::platform::system_is_dark() { "Classic dark" } else { "Classic" }.into(),
            themes: vec![],
            ranks: true,
            window: [980.0, 660.0],
            tray_hint_shown: false,
            online_set_up: false,
        }
    }
}

impl Config {
    pub fn poll_secs(&self) -> f32 {
        if self.poll_secs.is_finite() { self.poll_secs.clamp(2.0, 30.0) } else { 4.0 }
    }

    pub fn active_theme(&self) -> Theme {
        Theme::presets().into_iter().chain(self.themes.iter().cloned()).find(|t| t.name == self.theme).unwrap_or_default()
    }

    pub fn load() -> Self {
        std::fs::read(dir().join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            write_atomic("config.json", &json);
        }
    }

    pub fn apply_lang(&self) {
        crate::i18n::set_ukrainian(match self.lang {
            Lang::Auto => crate::platform::system_is_ukrainian(),
            Lang::English => false,
            Lang::Ukrainian => true,
        });
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("FUNPAY_TRAY_DIR")
        .or_else(|| std::env::var_os("APPDATA"))
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("FunPayTray")
}

/// Writes next to the target and renames, so a crash never leaves half a file.
fn write_atomic(name: &str, bytes: &[u8]) {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    let tmp = d.join(format!("{name}.tmp"));
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, d.join(name));
    }
}

pub fn load_key() -> Option<String> {
    let raw = std::fs::read(dir().join("session.dat")).ok()?;
    String::from_utf8(crate::platform::unprotect(&raw)?).ok().filter(|k| !k.is_empty())
}

pub fn save_key(key: &str) -> bool {
    match crate::platform::protect(key.as_bytes()) {
        Some(blob) => {
            write_atomic("session.dat", &blob);
            true
        }
        None => false,
    }
}

pub fn forget_key() {
    let _ = std::fs::remove_file(dir().join("session.dat"));
}

/// Deletes everything this program has saved.
pub fn wipe() {
    for name in ["session.dat", "config.json", "icon.png", "crash.log"] {
        let _ = std::fs::remove_file(dir().join(name));
    }
    let _ = std::fs::remove_dir(dir());
}
