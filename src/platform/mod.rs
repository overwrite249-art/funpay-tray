//! Everything that talks to the operating system directly.
//! Windows is the target; the other backend only exists so the window and the
//! service can be developed and tested on Linux.
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;
#[cfg(windows)]
mod install;
#[cfg(windows)]
pub use self::install::*;

#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use self::stub::*;

/// What a file dialog is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Sound,
    Picture,
    Csv,
}
