#![cfg_attr(windows, windows_subsystem = "windows")]
//! FunPay Tray: an unofficial, fully native FunPay client for Windows.
//!
//! One executable, two roles. Started normally it is the tray service. The
//! service starts a second copy with `--ui` for the window, and that copy ends
//! when the window closes, which returns all of its memory to the system.

mod api;
mod config;
mod core;
mod html;
mod i18n;
mod iconart;
mod model;
mod offers;
mod order;
mod page;
mod parse;
mod platform;
mod site;
mod sound;
mod theme;
mod ui;
mod update;
mod withdraw;

use std::io::Write;

/// A program without a console has nowhere to print to, so crashes go to a file.
fn log_crashes() {
    std::panic::set_hook(Box::new(|info| {
        let path = config::dir().join("crash.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{} v{}: {info}", model::now_unix(), env!("CARGO_PKG_VERSION"));
        }
        eprintln!("{info}");
    }));
}

fn main() {
    log_crashes();
    let has = |flag: &str| std::env::args().skip(1).any(|a| a == flag);
    if has("--ui") {
        ui::run();
        return;
    }
    if has("--uninstall") {
        return platform::uninstall(has("--quiet"));
    }
    if has("--remove") {
        return platform::remove(has("--wipe"), has("--quiet"));
    }
    if platform::install(has("--tray"), has("--updated")) {
        return;
    }
    if !platform::first_instance() {
        return;
    }
    let core = core::Core::start();
    if has("--installed") {
        core.set_up_autostart();
    }
    if core.stay_online() {
        platform::set_autostart(true);
    }
    platform::run_tray(&core, has("--tray"));
}
