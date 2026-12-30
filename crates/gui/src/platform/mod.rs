//! The parts of the GUI that depend on the operating system (A-27). The views use the constants and do
//! not name a system. Each system gives the same names, so the compiler finds what a new system
//! does not have. `kartaro_core::platform` has the processes, the shell and the files.
//! Doc: docs/gui/system/platforms.md

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) mod tray;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) use linux::*;
#[cfg(target_os = "macos")]
pub(crate) use macos::*;
#[cfg(target_os = "windows")]
pub(crate) use windows::*;

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Kartaro has no `platform` module for this system. See crates/gui/src/platform/mod.rs.");
