//! Finds new releases on GitHub and downloads them. Installing is the job of
//! the downloaded program itself: started once, it replaces the old copy.
//!
//! Nothing about the account is part of these requests.
use crate::i18n::t;
use crate::model::now_unix;
use crate::{api, config, platform};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

const REPO: &str = "overwrite249-art/funpay-tray";
const FILE: &str = "funpay-tray.exe";
const STATE: &str = "update.json";
/// A release that did not take is not installed again by itself for this long.
const PATIENCE: i64 = 24 * 3600;

#[derive(Debug, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    sha256: String,
}

/// `(where to ask, what download addresses must start with)`
fn source() -> (String, String) {
    #[cfg(any(debug_assertions, feature = "mock"))]
    if let Ok(base) = std::env::var("FUNPAY_TRAY_UPDATES") {
        return (format!("{base}/latest"), format!("{base}/"));
    }
    (format!("https://api.github.com/repos/{REPO}/releases/latest"), format!("https://github.com/{REPO}/releases/download/"))
}

fn testing() -> bool {
    cfg!(any(debug_assertions, feature = "mock")) && std::env::var_os("FUNPAY_TRAY_UPDATES").is_some()
}

/// Development builds leave themselves alone.
pub fn enabled() -> bool {
    testing() || !cfg!(any(debug_assertions, feature = "mock"))
}

pub fn first_check() -> Duration {
    Duration::from_secs(if testing() { 3 } else { 60 })
}

pub fn every() -> Duration {
    Duration::from_secs(if testing() { 3 } else { 6 * 3600 })
}

pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    parts(a) > parts(b)
}

fn parse(v: &Value, from: &str) -> Option<Release> {
    if v["draft"] == true || v["prerelease"] == true {
        return None;
    }
    let file = v["assets"].as_array()?.iter().find(|a| a["name"] == FILE)?;
    let url = file["browser_download_url"].as_str().filter(|u| u.starts_with(from))?;
    let sha256 = file["digest"].as_str()?.strip_prefix("sha256:").filter(|h| h.len() == 64)?;
    let version = v["tag_name"].as_str()?.trim_start_matches('v');
    Some(Release { version: version.into(), url: url.into(), sha256: sha256.to_lowercase() })
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    let mut res = api::downloader(!testing()).get(url).call().map_err(|e| e.to_string())?;
    let status = res.status().as_u16();
    if status != 200 {
        return Err(format!("GitHub: {status}"));
    }
    res.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

/// The newest release if it is newer than this program.
pub fn look() -> Result<Option<Release>, String> {
    let (ask, from) = source();
    let v: Value = serde_json::from_slice(&get(&ask)?).map_err(|e| e.to_string())?;
    let r = parse(&v, &from).ok_or_else(|| t("the release has no usable file", "у випуску немає потрібного файлу").to_owned())?;
    Ok(newer(&r.version, env!("CARGO_PKG_VERSION")).then_some(r))
}

fn folder() -> PathBuf {
    config::dir().join("update")
}

/// Downloads a release and returns the file once its checksum is right.
pub fn download(r: &Release) -> Result<PathBuf, String> {
    let bytes = get(&r.url)?;
    if platform::sha256(&bytes).as_deref() != Some(&r.sha256) {
        return Err(t("the downloaded file is damaged", "завантажений файл пошкоджено").into());
    }
    let path = folder().join(FILE);
    std::fs::create_dir_all(folder()).and_then(|()| std::fs::write(&path, bytes)).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Removes what the last update left behind.
pub fn clean() {
    let _ = std::fs::remove_file(folder().join(FILE));
    let _ = std::fs::remove_dir(folder());
}

/// Remembers an attempt; `false` if this version was already tried lately.
pub fn may_try(version: &str) -> bool {
    let old: Value = config::read(STATE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if old["version"] == version && now_unix() - old["at"].as_i64().unwrap_or(0) < PATIENCE {
        return false;
    }
    config::write(STATE, json!({"version": version, "at": now_unix()}).to_string().as_bytes());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0", "0.9.9") && !newer("0.3.0", "0.3.0") && !newer("junk", "0.1.0"));
    }

    #[test]
    fn only_our_own_checked_files_are_taken() {
        let from = "https://github.com/overwrite249-art/funpay-tray/releases/download/";
        let sum = "AB".repeat(32);
        let release = |url: &str, digest: &str| {
            json!({"tag_name": "v1.2.3", "draft": false, "prerelease": false, "assets": [
                {"name": "funpay-tray.exe.sha256", "browser_download_url": "x"},
                {"name": "funpay-tray.exe", "browser_download_url": url, "digest": digest}]})
        };
        let good = parse(&release(&format!("{from}v1.2.3/funpay-tray.exe"), &format!("sha256:{sum}")), from).unwrap();
        assert_eq!((good.version.as_str(), good.sha256.as_str()), ("1.2.3", sum.to_lowercase().as_str()));
        assert_eq!(parse(&release("https://evil.example/funpay-tray.exe", &format!("sha256:{sum}")), from), None);
        assert_eq!(parse(&release(&format!("{from}v1.2.3/funpay-tray.exe"), ""), from), None);
        let mut draft = release(&format!("{from}v1.2.3/funpay-tray.exe"), &format!("sha256:{sum}"));
        draft["prerelease"] = true.into();
        assert_eq!(parse(&draft, from), None);
    }
}
