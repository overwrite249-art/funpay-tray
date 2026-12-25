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
mod parse;
mod platform;
mod sound;
mod theme;
mod ui;

fn main() {
    let has = |flag: &str| std::env::args().skip(1).any(|a| a == flag);
    if has("--ui") {
        ui::run();
        return;
    }
    if !platform::first_instance() {
        return;
    }
    let core = core::Core::start();
    if core.stay_online() {
        // The .exe may have been moved since the last start.
        platform::set_autostart(true);
    }
    platform::run_tray(&core, has("--tray"));
}
