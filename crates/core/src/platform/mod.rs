//! All the code that depends on the operating system (A-27). The other modules call these functions and
//! do not name a system. Each system gives the same names, so the compiler finds what a new system
//! does not have. There are no business rules here.
//!
//! - Processes: `spawn_tree`, `ask_tree_to_stop`, `kill_tree`, `tree_alive`, `process_running`,
//!   `command_of`, `all_commands`, `leave_console`. A process tree is an agent or a check with all its children.
//! - Shell: `shell_command`, `quote`, `script_text`, `script_path`, `new_script_path`, `script_program`, `login_shell_path`,
//!   `shell_ready`, `use_shell`.
//! - Files: `user_home`, `env_path`, `program_in`, `make_executable`, `make_private`, `create_private`,
//!   `restrict_to_user`, `real_path`, `root_dir`, `random_bytes`,
//!   `open_log`, `current_exe`.
//! - `ipc`: the connection to the GUI.
//! - Sandbox: `sandbox_ready`, `sandbox_exec`. Linux and macOS have one.
//! - Desktop: `open_terminal`, `TERMINAL_APPS`, `OPTIONAL_PROGRAMS`.
//! - `ChangeSignal`: the signal of a write in the data folder.
//!
//! Doc: docs/architecture/crates.md

// Also in the tests of the other systems, because it only makes settings.
#[cfg(any(target_os = "macos", all(test, unix)))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod codex_sandbox;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod docker;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod no_sandbox;
mod posix_script;
#[cfg(target_os = "linux")]
mod process_linux;
#[cfg(target_os = "macos")]
mod process_macos;
#[cfg(target_os = "linux")]
mod sandbox_linux;
#[cfg(target_os = "macos")]
mod sandbox_macos;
// Also in the tests of the other systems, because it only makes text.
#[cfg(any(target_os = "macos", all(test, unix)))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod seatbelt;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "windows")]
pub use no_sandbox::*;
#[cfg(target_os = "linux")]
pub use process_linux::*;
#[cfg(target_os = "macos")]
pub use process_macos::*;
#[cfg(target_os = "linux")]
pub use sandbox_linux::*;
#[cfg(target_os = "macos")]
pub use sandbox_macos::*;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use unix::*;
#[cfg(target_os = "windows")]
pub use windows::*;

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Kartaro has no `platform` module for this system. See crates/core/src/platform/mod.rs.");
