//! OS integration. The shell's orchestration and IPC authorization stay outside it.
mod paths;
mod local_paths;
#[cfg(test)]
mod notification_tests;
#[cfg(unix)]
pub(crate) mod file_identity;
pub(crate) use local_paths::require_client_path;
pub(crate) use paths::default_data_dir;

#[cfg(target_os = "macos")]
pub(crate) mod macos_notifications;
#[cfg(target_os = "macos")]
pub(crate) mod macos_window;

#[cfg(windows)]
#[path = "windows_job.rs"]
pub(crate) mod job;
#[cfg(not(windows))]
#[path = "posix_job.rs"]
pub(crate) mod job;

#[cfg(windows)]
#[path = "windows_process.rs"]
pub(crate) mod process;
#[cfg(not(windows))]
#[path = "posix_process.rs"]
pub(crate) mod process;

#[cfg(windows)]
#[path = "windows_watch.rs"]
pub(crate) mod watch;
#[cfg(not(windows))]
#[path = "posix_watch.rs"]
pub(crate) mod watch;

#[cfg(windows)]
pub(crate) mod dwm;
#[cfg(windows)]
pub(crate) mod windows;
#[cfg(windows)]
pub(crate) mod windows_installer;
#[cfg(windows)]
pub(crate) use windows::{alert, before_webview, foreground, idle_ms, memory_level, notify, notify_supported, prepare_command, suspend, tune_main_webview};
#[cfg(not(windows))]
mod posix;
#[cfg(not(windows))]
pub(crate) use posix::{alert, before_webview, foreground, idle_ms, memory_level, prepare_command, suspend, tune_main_webview};
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) use posix::{notify, notify_supported};
#[cfg(target_os = "macos")]
pub(crate) fn notify(app: tauri::AppHandle, title: String, body: String, _thread_id: String) -> Result<(), String> {
    app.run_on_main_thread(move || macos_notifications::notify(title, body))
        .map_err(|error| error.to_string())
}
// A bare development executable skips delivery and keeps the saved preference.
#[cfg(target_os = "macos")]
pub(crate) fn notify_supported() -> bool { true }

pub(crate) mod appbars;
#[cfg(windows)]
pub(crate) mod browser_control;
#[cfg(windows)]
pub(crate) mod browser_diagnostics;
#[cfg(windows)]
pub(crate) mod browser_events;
#[cfg(windows)]
pub(crate) mod browser_page;
#[cfg(windows)]
pub(crate) mod browser_screencast;
#[cfg(windows)]
pub(crate) mod webview_profiles;
pub(crate) mod login;
pub(crate) mod region;
pub(crate) mod tray_host;

pub(crate) fn open_file(path: &std::path::Path) -> Result<(), String> {
    tauri_plugin_opener::open_path(path, None::<&str>)
        .map_err(|error| format!("path {}: {error}", path.display()))
}
