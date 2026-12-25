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
    /// The folder of its files.
    at: String,
}

/// The releases page. GitHub's API would answer in one request, but it only
/// allows 60 an hour per internet address, which many people may share.
fn source() -> String {
    #[cfg(any(debug_assertions, feature = "mock"))]
    if let Ok(base) = std::env::var("FUNPAY_TRAY_UPDATES") {
        return base;
    }
    format!("https://github.com/{REPO}/releases")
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

/// Sooner than usual after a check that failed.
pub fn again() -> Duration {
    every().min(Duration::from_secs(20 * 60))
}

pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    parts(a) > parts(b)
}

/// The version in the address `…/releases/latest` leads to.
fn parse(page: &str, base: &str) -> Option<Release> {
    let tag = page.strip_prefix(base)?.strip_prefix("/tag/")?;
    let version = tag.strip_prefix('v')?;
    let plain = !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    plain.then(|| Release { version: version.into(), at: format!("{base}/download/{tag}") })
}

/// The checksum from a line like `<64 hex digits> *funpay-tray.exe`.
fn checksum(line: &str) -> Option<String> {
    let sum = line.split_whitespace().next()?;
    (sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit())).then(|| sum.to_lowercase())
}

fn status(code: u16) -> String {
    match code {
        403 | 429 => t("GitHub asks to try later", "GitHub просить спробувати пізніше").into(),
        _ => format!("GitHub: {code}"),
    }
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    let mut res = api::downloader(!testing()).get(url).call().map_err(|e| e.to_string())?;
    if res.status().as_u16() != 200 {
        return Err(status(res.status().as_u16()));
    }
    res.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

/// The newest release if it is newer than this program.
pub fn look() -> Result<Option<Release>, String> {
    let base = source();
    let res = api::agent(0).get(format!("{base}/latest")).call().map_err(|e| e.to_string())?;
    let code = res.status().as_u16();
    if !(300..400).contains(&code) {
        return Err(status(code));
    }
    let page = res.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default();
    let r = parse(page, &base).ok_or_else(|| t("GitHub shows no release", "GitHub не показує випуску").to_owned())?;
    Ok(newer(&r.version, env!("CARGO_PKG_VERSION")).then_some(r))
}

fn folder() -> PathBuf {
    config::dir().join("update")
}

/// Downloads a release and returns the file once its checksum is right.
pub fn download(r: &Release) -> Result<PathBuf, String> {
    let sum = checksum(&String::from_utf8_lossy(&get(&format!("{}/{FILE}.sha256", r.at))?));
    let bytes = get(&format!("{}/{FILE}", r.at))?;
    if sum.is_none() || platform::sha256(&bytes) != sum {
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
    fn only_our_own_releases_are_taken() {
        let base = "https://github.com/overwrite249-art/funpay-tray/releases";
        let r = parse(&format!("{base}/tag/v1.2.3"), base).unwrap();
        assert_eq!((r.version.as_str(), r.at), ("1.2.3", format!("{base}/download/v1.2.3")));
        for bad in [
            "https://evil.example/releases/tag/v9.9.9".to_owned(),
            base.to_owned(),
            format!("{base}/tag/v1/../../x"),
            format!("{base}/tag/v"),
        ] {
            assert_eq!(parse(&bad, base), None, "{bad}");
        }
    }

    #[test]
    fn checksums() {
        let sum = "aB".repeat(32);
        assert_eq!(checksum(&format!("{sum} *funpay-tray.exe\n")), Some(sum.to_lowercase()));
        assert_eq!(checksum("Not Found"), None);
        assert_eq!(checksum(""), None);
    }
}
