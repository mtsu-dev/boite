//! The Boite desktop shell. Nothing here but the window, the tray, and the
//! local core: every decision the product makes lives in the core or the UI.

use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::Mutex;
mod attachments;
#[cfg(test)]
mod acl;
mod attachment_download;
mod autostart;
mod browser;
mod browser_control;
mod channel;
mod choices;
mod closing;
mod dropped;
mod failure;
mod instance;
mod local_core;
mod local_files;
mod material;
mod platform;
mod presence;
mod quota_window;
mod quit_confirmation;
mod resident;
mod shell_log;
mod update_stop;
mod update_throttle;
mod tray;
mod updater;
mod watchdog;
mod window;
mod whip;

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, Webview, WindowEvent};
use watchdog::Seen;

use channel::Channel;
use closing::{close_to_tray_or_default, hides_on_close, CloseBehavior};
use failure::{record_failure, FAILURE_LOG};
use local_core::{resolve_data_dir, start_core, CoreState, Launch};
use tray::{build_tray, request_quit, tray_shown};
use window::{build_main_window, hidden, hide_main, show_main, Reveal};

// A concurrent POSIX spawn can briefly inherit a flock until exec closes its
// descriptor. Keep process creation separate from tests asserting lock release.
#[cfg(test)]
pub(crate) static PROCESS_TEST_LOCK: Mutex<()> = Mutex::new(());

/// One failed test must not fail every later one with a poisoned lock.
#[cfg(test)]
pub(crate) fn process_test_guard() -> std::sync::MutexGuard<'static, ()> {
    PROCESS_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A system toast for a thread. On Windows a click returns the thread ID to
/// the UI through `notification://open`. Linux waits for `notify-send`, away
/// from the window's thread.
#[cfg_attr(target_os = "linux", tauri::command(async))]
#[cfg_attr(not(target_os = "linux"), tauri::command)]
fn notify(app: AppHandle, webview: Webview, title: String, body: String, thread_id: String) -> Result<(), String> {
    quota_window::only_ui(&webview)?;
    platform::notify(app, title, body, thread_id)
        .inspect_err(|error| shell_log::warn("window", "shell.notify.failed", error.clone(), json!({})))
}

/// Whether `notify` can show a toast on this machine: false on a Linux desktop
/// without a `notify-send` that runs, where the UI turns the switch off and
/// says so.
#[cfg_attr(target_os = "linux", tauri::command(async))]
#[cfg_attr(not(target_os = "linux"), tauri::command)]
fn notify_supported(webview: Webview) -> Result<bool, String> {
    quota_window::only_ui(&webview)?;
    Ok(platform::notify_supported())
}

/// Set by an update just before `app.restart()`. On Linux and macOS the
/// restart starts the new shell while the old one still holds `shell.lock`:
/// the new one would wake the exiting one and quit, leaving no window. It
/// waits for the lock instead, and the variable goes no further than here.
const RESTARTED_AFTER_UPDATE: &str = "BOITE_RESTARTED_AFTER_UPDATE";

/// The invoke handler, plus the command names the watchdog reports, from one
/// list so a new command cannot be registered without being timed.
macro_rules! shell_commands {
    ($($first:ident $(:: $rest:ident)*),* $(,)?) => {
        (invoke_handler(tauri::generate_handler![$($first $(:: $rest)*),*]), [$(stringify!($first $(:: $rest)*)),*])
    };
}

/// Gives the handler closure the type `invoke_handler` would have inferred.
fn invoke_handler<F: Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static>(handler: F) -> F { handler }

fn channel_label(channel: Channel) -> &'static str {
    match channel { Channel::Stable => "stable", Channel::Dev => "dev" }
}

/// How long one startup step took on the thread that ran it.
fn phase(name: &'static str, started: std::time::Instant) {
    let took = started.elapsed();
    shell_log::timed(shell_log::Level::Info, "startup", "shell.startup.phase",
        format!("startup phase {name} took {} ms", took.as_millis()), took, json!({ "phase": name }));
}

// One expansion: on macOS generate_context also embeds the application plist.
fn shell_context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

pub fn run() {
    let launched = std::time::Instant::now();
    // `run` is on the main thread: the watchdog names it in a hang dump.
    platform::watch::remember_main_thread();
    platform::before_webview();
    // The channel is read here and nowhere else: the compiled bundle identifier
    // is the only thing that says which install this executable is. Nothing
    // from here to the end of this block may panic: there is no window yet,
    // so a panic here is the app not starting with nothing the user can see.
    let context = shell_context();
    let channel = Channel::of_identifier(&context.config().identifier);
    let directory = resolve_data_dir(channel);
    // The shell log starts once this process owns the data directory (or runs without the lock):
    // a second launch only forwards to the running shell and must not write into its files.
    let context_took = launched.elapsed();
    let start_log = |instance_took: std::time::Duration| {
        shell_log::init(&directory);
        let (os, os_build) = platform::watch::os_build();
        shell_log::info("startup", "shell.start", format!("Boite shell {} ({}) starting on {os} {os_build} {}",
            context.package_info().version, channel_label(channel), std::env::consts::ARCH), json!({
            "version": context.package_info().version.to_string(), "channel": channel_label(channel), "os": os, "osBuild": os_build,
            "arch": std::env::consts::ARCH, "pid": std::process::id(), "hidden": hidden(),
        }));
        shell_log::timed(shell_log::Level::Info, "startup", "shell.startup.phase",
            format!("startup phase context took {} ms", context_took.as_millis()), context_took, json!({ "phase": "context" }));
        shell_log::timed(shell_log::Level::Info, "startup", "shell.startup.phase",
            format!("startup phase instance took {} ms", instance_took.as_millis()), instance_took, json!({ "phase": "instance" }));
    };
    let instance_started = std::time::Instant::now();
    // Linux and macOS restart through `app.restart()`, which sets the
    // variable; on Windows the installer starts the new shell and says so in
    // its arguments.
    #[cfg(windows)]
    let webview_relaunch = platform::watch::take_webview_relaunch();
    #[cfg(not(windows))]
    let webview_relaunch: Option<bool> = None;
    let restarted = webview_relaunch.is_none() && (std::env::var_os(RESTARTED_AFTER_UPDATE).is_some()
        || autostart::restarted_by_installer(std::env::args_os()));
    std::env::remove_var(RESTARTED_AFTER_UPDATE);
    // Started by the login entry: the core starts, the window waits in the tray.
    // An update that installed by itself restarts into the tray, as a login start does.
    let at_login = autostart::launched_at_login(std::env::args_os(), restarted);
    let _instance = match instance::acquire_or_wake(&directory, restarted || webview_relaunch.is_some(), !hidden() && !at_login) {
        Ok(Some(file)) => { start_log(instance_started.elapsed()); Some(file) }
        // Another instance already owns this data directory: it shows its
        // window, which may be in the tray or behind others, and this process
        // has nothing left to do. Automation never raises a window, and
        // neither does a login start finding Boite already running.
        Ok(None) => {
            eprintln!("[shell] another shell already owns this data directory; exiting");
            return;
        }
        Err(error) => {
            eprintln!(
                "[shell] the shell instance lock could not be acquired: {error}; continuing without single-instance protection"
            );
            start_log(instance_started.elapsed());
            shell_log::warn("startup", "shell.instance.unlocked",
                format!("the shell instance lock could not be acquired: {error}; continuing without single-instance protection"), json!({}));
            None
        }
    };
    // Only the owner of the lock may answer a second launch: without the lock
    // two shells would share one wake file.
    let owns_directory = _instance.is_some();
    let in_background = webview_relaunch.unwrap_or_else(|| at_login || (owns_directory && autostart::quiet_restart(&directory, restarted)));
    // Every later panic leaves a line where the user can find it.
    let failures = directory.clone();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        shell_log::error("shell", "shell.panic", format!("the shell panicked on thread {name}: {info}"), json!({ "thread": name }));
        shell_log::flush(std::time::Duration::from_millis(500));
        record_failure(&failures, &format!("the shell panicked: {info}"));
        previous_hook(info);
    }));
    let failures = directory.clone();
    let preferences_path = directory.join("shell-settings.json");
    let kept_choices = choices::Choices::in_directory(&directory);
    let close_to_tray = close_to_tray_or_default(&preferences_path);
    let login_item = platform::login::login_program().map(|program| platform::login::LoginItem {
        name: context.package_info().name.clone(),
        identifier: context.config().identifier.clone(),
        program,
    });
    let app_updater = updater::AppUpdater::new(context.package_info().version.to_string(), directory.clone(),
        updater::replaceable_package() && !cfg!(debug_assertions)
            && channel == Channel::Stable && !hidden());

    let (commands, command_names) = shell_commands![
        local_core::core_endpoint,
        local_core::core_restart,
        local_core::core_starting,
        local_files::client_path_info,
        local_files::open_client_path,
        local_files::reveal_client_path,
        attachments::save_attachment,
        dropped::dropped_entries,
        dropped::dropped_file,
        attachment_download::save_attachment_url,
        window::shell_ready,
        window::show_window,
        whip::whip_window,
        tray::quit_shell,
        tray::quit_guard,
        notify,
        notify_supported,
        presence::user_presence,
        choices::remember_choices,
        closing::close_behavior,
        autostart::launch_at_login,
        updater::app_update_status,
        updater::app_update_check,
        updater::app_update_moved_seen,
        updater::app_update_download,
        updater::app_update_install,
        updater::app_update_install_quietly,
        updater::app_update_cancel_install,
        quota_window::quota_window,
        material::window_material,
        material::window_material_supported,
        tray::tray_labels,
        browser::browser_create,
        browser::browser_navigate,
        browser::browser_back,
        browser::browser_forward,
        browser::browser_reload,
        browser::browser_set_bounds,
        browser::browser_set_zoom,
        browser::browser_annotate,
        browser::browser_highlight,
        browser::browser_destroy,
        browser::browser_profile_delete,
        browser_control::browser_protocol,
        browser_control::browser_protocol_events,
        browser_control::browser_cookies,
        browser_control::browser_set_cookies,
        browser_control::browser_screencast_start,
        browser_control::browser_screencast_stop,
    ];
    watchdog::register_commands(&command_names);
    let built = std::time::Instant::now();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(app_updater)
        .manage(Reveal::default())
        .manage(dropped::Dropped::default())
        .manage(whip::WhipState::default())
        .manage(quota_window::HoverState::default())
        .manage(kept_choices)
        .manage(CloseBehavior { enabled: AtomicBool::new(close_to_tray), path: preferences_path })
        .invoke_handler(move |invoke| {
            // A synchronous command runs inside this call, on the main thread.
            let _running = watchdog::begin(invoke.message.command());
            commands(invoke)
        })
        .setup(move |app| {
            // From the process start to here: the context, the instance lock, the
            // command table, Tauri's builder and its event loop.
            phase("pre-setup", launched);
            let setup = std::time::Instant::now();
            #[cfg(target_os = "macos")]
            platform::macos_notifications::setup();
            let handle = app.handle().clone();
            match login_item {
                Ok(item) => { app.manage(item); }
                Err(error) => eprintln!("[shell] starting at login cannot be offered: {error}"),
            }
            // Decided before anything can reveal the window: the tray is built
            // after it, and a start with no tray shows the window below.
            let in_tray = autostart::starts_in_tray(in_background, true, hidden());
            if in_tray { handle.state::<Reveal>().stay_hidden(); }
            let launch = Launch::new(channel, directory.clone(), handle.path().resource_dir().ok(),
                handle.package_info().version.to_string());
            app.manage(tray::QuitGuard::default());
            app.manage(CoreState::new(launch));
            // As soon as it can, so the core starts while WebView2 does: building
            // the window holds this thread for several hundred milliseconds, and
            // the core used to wait behind it for no reason (bench/startup.ts).
            start_core(&handle);
            phase("core-dispatch", setup);
            let log_webview_version = || match tauri::webview_version() {
                Ok(version) => shell_log::info("startup", "shell.webview", format!("web view runtime {version}"), json!({ "webviewVersion": version })),
                Err(error) => shell_log::warn("startup", "shell.webview", format!("the web view runtime version is unknown: {error}"), json!({})),
            };
            // On macOS, wry 0.57 calls `NSBundle::unload` on `com.apple.WebKit`,
            // which must stay synchronous before `WKWebView` creation.
            #[cfg(target_os = "macos")]
            log_webview_version();
            #[cfg(not(target_os = "macos"))]
            let _ = std::thread::Builder::new().name("shell-webview-version".into()).spawn(log_webview_version);
            #[cfg(target_os = "macos")]
            window::install_macos_menu(&handle, channel)?;
            let building = std::time::Instant::now();
            let window = build_main_window(&handle, channel, in_tray)?;
            phase("main-window", building);
            platform::watch::remember_main_window(&window);
            platform::watch::watch_webview(&window);
            // Only the paths of the last drag on this window can be read back.
            dropped::watch(&window);
            watchdog::start(handle.clone());
            if !hidden() {
                let tray = std::time::Instant::now();
                // The window works without a tray: closing it then quits.
                if let Err(error) = build_tray(&handle, channel) {
                    record_failure(&directory, &format!("the tray icon could not be created, so closing the window quits Boite: {error}"));
                    shell_log::error("tray", "shell.tray.failed",
                        format!("the tray icon could not be created, so closing the window quits Boite: {error}"), json!({}));
                }
                phase("tray", tray);
            }
            if in_tray {
                if autostart::starts_in_tray(in_background, tray_shown(&handle), hidden()) {
                    // Nothing on screen: the page does not paint until the tray shows it.
                    watchdog::set_quiet(true);
                    browser::park_all(&handle);
                    window::main_memory(&handle, true);
                } else { show_main(&handle); }
            }

            let closing = handle.clone();
            let resized = window.clone();
            let monitor = std::sync::Mutex::new(None::<String>);
            let minimized = AtomicBool::new(false);
            window.on_window_event(move |event| match event {
                WindowEvent::CloseRequested { api, .. } => {
                    watchdog::saw(Seen::CloseRequested);
                    api.prevent_close();
                    let enabled = closing.state::<CloseBehavior>().enabled.load(Ordering::Acquire);
                    let shown = tray_shown(&closing);
                    let hides = hides_on_close(enabled, shown, hidden());
                    shell_log::info("window", "shell.window.close-requested",
                        if hides { "closing the window hides it to the tray" } else { "closing the window quits Boite" },
                        json!({ "behavior": if hides { "hide" } else { "quit" }, "closeToTray": enabled, "trayShown": shown }));
                    if hides { hide_main(&closing); }
                    else { request_quit(&closing); }
                }
                // Minimizing does not hide the webviews. Lower the main page's
                // memory target and park the panels until the window is restored.
                WindowEvent::Resized(size) => {
                    watchdog::saw(Seen::Resized);
                    let now_minimized = resized.is_minimized().unwrap_or(false);
                    if now_minimized != minimized.swap(now_minimized, Ordering::Relaxed) {
                        #[cfg(windows)]
                        window::sync_main_memory(&closing, &resized, now_minimized);
                        watchdog::follow(&resized.as_ref().window());
                        watchdog::saw(Seen::Minimized);
                        shell_log::info("window", if now_minimized { "shell.window.minimized" } else { "shell.window.restored" },
                            if now_minimized { "the window was minimized".to_string() } else { format!("the window was restored at {}x{}", size.width, size.height) },
                            json!({ "width": size.width, "height": size.height }));
                    }
                    if now_minimized { browser::park_all(&closing); }
                    else if resized.is_visible().unwrap_or(false) { browser::unpark_all(&closing); }
                }
                WindowEvent::Focused(focused) => {
                    if *focused {
                        let is_minimized = resized.is_minimized().unwrap_or(false);
                        #[cfg(windows)]
                        window::sync_main_memory(&closing, &resized, is_minimized);
                        if !is_minimized && resized.is_visible().unwrap_or(true) {
                            watchdog::set_quiet(false);
                        }
                    } else { watchdog::follow(&resized.as_ref().window()); }
                    watchdog::saw(if *focused { Seen::Focused } else { Seen::Blurred });
                    shell_log::debug("window", "shell.window.focus", if *focused { "the window gained focus" } else { "the window lost focus" },
                        json!({ "focused": focused }));
                    // The page pauses its endless animations behind another
                    // application (packages/ui/src/lib/at-rest.ts) and asks
                    // `user_presence` which window is in front: this is the
                    // cue, since a webview's own blur misses some switches.
                    if let Err(error) = closing.emit_to(browser::MAIN_LABEL, "window://focus", *focused) {
                        eprintln!("[shell] the focus change could not be emitted: {error}");
                    }
                }
                WindowEvent::Moved(_) => {
                    watchdog::saw(Seen::Moved);
                    // A monitor change without a scale change says nothing else.
                    let name = resized.current_monitor().ok().flatten().map(|found| found.name().cloned().unwrap_or_default());
                    if let (Some(name), Ok(mut last)) = (name, monitor.try_lock()) {
                        if last.as_deref() != Some(name.as_str()) {
                            if last.is_some() {
                                shell_log::info("window", "shell.window.monitor", format!("the window moved to monitor {name}"), json!({ "monitor": name }));
                            }
                            *last = Some(name);
                        }
                    }
                }
                WindowEvent::ScaleFactorChanged { scale_factor, new_inner_size, .. } => {
                    watchdog::saw(Seen::ScaleChanged);
                    shell_log::info("window", "shell.window.scale", format!("the window scale changed to {scale_factor}, inner size {}x{}",
                        new_inner_size.width, new_inner_size.height),
                        json!({ "scale": scale_factor, "width": new_inner_size.width, "height": new_inner_size.height }));
                }
                WindowEvent::ThemeChanged(_) => watchdog::saw(Seen::ThemeChanged),
                _ => watchdog::saw(Seen::Other),
            });
            if owns_directory {
                let waking = handle.clone();
                if let Err(error) = instance::listen(&directory, move || {
                    let app = waking.clone();
                    waking.run_on_main_thread(move || show_main(&app)).is_ok()
                }) {
                    eprintln!("[shell] a second launch will not bring this window back: {error}");
                }
            }
            phase("setup", setup);
            Ok(())
        })
        .build(context);
    phase("build", built);
    // A broken WebView2 install, a profile directory that cannot be written:
    // setup fails with the window never built. Say so where the user looks.
    let app = match app {
        Ok(app) => app,
        Err(error) => {
            let text = format!("Boite could not start: {error}");
            record_failure(&failures, &text);
            shell_log::error("startup", "shell.startup.failed", text.clone(), json!({}));
            shell_log::flush(std::time::Duration::from_secs(1));
            if !hidden() {
                let repair = if cfg!(windows) {
                    "\n\nRepairing or reinstalling the Microsoft Edge WebView2 Runtime often fixes it: https://developer.microsoft.com/microsoft-edge/webview2/"
                } else { "" };
                platform::alert("Boite", &format!("{text}\n\nThis is written in {}.{repair}", failures.join(FAILURE_LOG).display()));
            }
            std::process::exit(1);
        }
    };
    app.run(move |app, event| match event {
            tauri::RunEvent::ExitRequested { api, code, .. } if code.is_none() => {
                shell_log::info("shell", "shell.exit-requested", "the last window closed; asking whether to quit", json!({}));
                api.prevent_exit();
                request_quit(app);
            }
            tauri::RunEvent::Exit => {
                app.state::<quota_window::HoverState>().cancel_release();
                if let Some(state) = app.try_state::<CoreState>() {
                    state.kill_child();
                }
                shell_log::info("shell", "shell.exit", format!("the shell exits after {} s", launched.elapsed().as_secs()),
                    json!({ "uptimeMs": launched.elapsed().as_millis() as u64 }));
                shell_log::flush(std::time::Duration::from_secs(1));
            }
            // A click on the dock icon.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show_main(app),
            _ => {}
        });
}
