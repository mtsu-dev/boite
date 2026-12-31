use std::process::Command;
#[cfg(not(target_os = "macos"))]
use tauri::AppHandle;

pub(crate) fn prepare_command(command: &mut Command) {
    // Finder and desktop launchers do not inherit interactive shell startup files.
    // Preserve the caller's order, then add common native CLI installation paths.
    let mut paths: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        for relative in [".local/bin", ".bun/bin", ".cargo/bin", ".npm-global/bin"] {
            let path = home.join(relative);
            if !paths.contains(&path) { paths.push(path); }
        }
        for path in kept_by_managers(&home) {
            if !paths.contains(&path) { paths.push(path); }
        }
    }
    for directory in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
        let path = std::path::PathBuf::from(directory);
        if !paths.contains(&path) { paths.push(path); }
    }
    let path = std::env::join_paths(paths).ok();
    if let Some(path) = &path { command.env("PATH", path); }
    leave_own_environment(command, |name| if name == "PATH" { path.clone() } else { std::env::var_os(name) });
}

/// Where the managers of Node versions and of packages put the programs of a
/// person. Only a shell that read its startup files has these on its `PATH`:
/// an agent that `npm` of nvm installed would not be found, nor its `node`.
fn kept_by_managers(home: &std::path::Path) -> Vec<std::path::PathBuf> {
    let numbers = |name: &std::ffi::OsStr| -> Option<Vec<u32>> {
        name.to_str()?.strip_prefix('v')?.split('.').map(|part| part.parse().ok()).collect()
    };
    // nvm has no folder for the version in use, so the newest one stands for it.
    let installed = std::fs::read_dir(home.join(".nvm/versions/node")).into_iter().flatten().flatten();
    let newest = installed.max_by_key(|version| numbers(&version.file_name())).map(|version| version.path().join("bin"));
    let shared = [
        ".volta/bin",
        "Library/Application Support/fnm/aliases/default/bin",
        ".local/share/fnm/aliases/default/bin",
        ".local/share/mise/shims",
        ".asdf/shims",
        "Library/pnpm",
        ".local/share/pnpm",
    ];
    let shared = shared.into_iter().map(|relative| home.join(relative));
    shared.chain(newest).chain(["/opt/local/bin".into()]).filter(|path| path.is_dir()).collect()
}

/// A program of the system runs in the environment of the user's session:
/// without what the AppImage exports for its bundle, nor what the shell set
/// for its own webview. `var` is what the command inherits.
fn leave_own_environment(command: &mut Command, var: impl Fn(&str) -> Option<std::ffi::OsString>) {
    if let Some(appdir) = var("APPDIR").filter(|_| var("APPIMAGE").is_some()) {
        for (name, value) in appimage_scrub(std::path::Path::new(&appdir), var) {
            match value { Some(value) => { command.env(name, value); } None => { command.env_remove(name); } }
        }
    }
    drop_own_renderer(command, SET_FOR_WEBVIEW.get().map_or(&[], Vec::as_slice));
}

/// The renderer variables the shell set for its own webview: a value the user
/// exported is not among them, stays theirs and reaches the agents.
static SET_FOR_WEBVIEW: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();

/// The renderer choice is for the shell's window only. An agent that starts a
/// WebKitGTK program (a browser, a GUI test) must see the system's default.
fn drop_own_renderer(command: &mut Command, set_by_shell: &[&str]) {
    for name in set_by_shell { command.env_remove(name); }
}

/// What the AppImage runtime, its `AppRun` and its GTK hook export for the
/// shell's own WebKitGTK. The core would hand them to every agent, and a GTK
/// program an agent starts (`xdg-open`, a browser, a GUI test) would load the
/// bundle's modules and schemas against the system's libraries, from a mount
/// that goes away with the AppImage. `PYTHONHOME` alone stops every Python:
/// it looks for its standard library in the mount, which has none.
const APPIMAGE_ONLY: [&str; 16] = [
    "APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_DATA_PREFIX", "GTK_THEME", "GTK_EXE_PREFIX", "GTK_PATH",
    "GTK_IM_MODULE_FILE", "GDK_PIXBUF_MODULE_FILE", "GIO_MODULE_DIR", "GSETTINGS_SCHEMA_DIR", "GI_TYPELIB_PATH",
    "LINUXDEPLOY", "PYTHONHOME", "PYTHONDONTWRITEBYTECODE",
];

/// The lists `AppRun` puts the mount's own directories in front of. With its
/// `LD_LIBRARY_PATH`, a system program loads the bundle's older libraries: a
/// distribution's `node` then misses a symbol and never starts.
const APPIMAGE_LISTS: [&str; 8] = [
    "PATH", "LD_LIBRARY_PATH", "PYTHONPATH", "PERLLIB", "QT_PLUGIN_PATH", "GST_PLUGIN_SYSTEM_PATH",
    "GST_PLUGIN_SYSTEM_PATH_1_0", "XDG_DATA_DIRS",
];

/// The core's environment changes inside an AppImage: every variable of
/// `APPIMAGE_ONLY` removed, and each list without the entries inside the mount.
/// `AppRun` leaves an empty entry where the user had set nothing, and the
/// loader reads an empty one as the current directory: it goes too.
pub(crate) fn appimage_scrub(appdir: &std::path::Path, inherited: impl Fn(&str) -> Option<std::ffi::OsString>) -> Vec<(&'static str, Option<std::ffi::OsString>)> {
    let mut changes: Vec<_> = APPIMAGE_ONLY.iter().map(|name| (*name, None)).collect();
    for name in APPIMAGE_LISTS {
        let Some(list) = inherited(name) else { continue };
        let kept: Vec<_> = std::env::split_paths(&list).filter(|dir| !dir.as_os_str().is_empty() && !dir.starts_with(appdir)).collect();
        changes.push((name, if kept.is_empty() { None } else { std::env::join_paths(kept).ok() }));
    }
    changes
}

/// The OS gives no session-wide idle time the shell can read everywhere here.
pub(crate) fn idle_ms() -> Option<u64> { None }

/// WebKitGTK and WKWebView offer no memory level for one page.
pub(crate) fn memory_level<R: tauri::Runtime>(_webview: &tauri::Webview<R>, _low: bool) {}

/// WebKit has no call to put a hidden page to sleep.
pub(crate) fn suspend<R: tauri::Runtime>(_webview: &tauri::Webview<R>) {}

/// Main-webview settings specific to WebView2 on Windows.
pub(crate) fn tune_main_webview<R: tauri::Runtime>(_webview: &tauri::Webview<R>) {}

pub(crate) fn foreground<R: tauri::Runtime>(window: &tauri::Window<R>) -> bool {
    window.is_focused().unwrap_or(false)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_of_the_version_managers_that_are_there_are_searched() {
        let home = std::env::temp_dir().join(format!("boite-managers-{}", std::process::id()));
        for folder in [".volta/bin", ".nvm/versions/node/v9.11.2/bin", ".nvm/versions/node/v22.4.0/bin", ".nvm/versions/node/old"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        let mut found = kept_by_managers(&home);
        std::fs::remove_dir_all(&home).unwrap();
        found.retain(|path| path.starts_with(&home));
        assert_eq!(found, [home.join(".volta/bin"), home.join(".nvm/versions/node/v22.4.0/bin")]);
    }

    /// What `AppRun` and its GTK hook export from the mount `m`, `own` being what the user's session had set.
    fn exported_by_the_appimage(m: &str, own: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
        let own = |name: &str| own.iter().find(|(key, _)| *key == name).map_or("", |(_, value)| *value).to_owned();
        let mut env: std::collections::HashMap<String, String> = [
            ("APPDIR", m.to_owned()), ("APPIMAGE", "/home/user/Boite.AppImage".into()),
            ("PYTHONHOME", format!("{m}/usr/")), ("PYTHONDONTWRITEBYTECODE", "1".into()),
            ("GIO_MODULE_DIR", format!("{m}//usr/lib/gio/modules")), ("GTK_PATH", format!("{m}//usr/lib/gtk-3.0")),
            ("GSETTINGS_SCHEMA_DIR", format!("{m}//usr/share/glib-2.0/schemas")),
        ].map(|(name, value)| (name.to_owned(), value)).into();
        for (name, inside) in [
            ("PATH", ["usr/bin/", "usr/sbin/"]), ("LD_LIBRARY_PATH", ["usr/lib/", "usr/lib/x86_64-linux-gnu/"]),
            ("PYTHONPATH", ["usr/share/pyshared/", "usr/share/pyshared/"]), ("PERLLIB", ["usr/share/perl5/", "usr/lib/perl5/"]),
            ("QT_PLUGIN_PATH", ["usr/lib/qt4/plugins/", "usr/lib/qt5/plugins/"]), ("XDG_DATA_DIRS", ["usr/share", "usr/share/"]),
            ("GST_PLUGIN_SYSTEM_PATH", ["usr/lib/gstreamer", "usr/lib/gstreamer"]), ("GST_PLUGIN_SYSTEM_PATH_1_0", ["usr/lib/gstreamer-1.0", "usr/lib/gstreamer-1.0"]),
        ] {
            // An unset variable leaves an empty entry at the end, as AppRun writes it.
            env.insert(name.to_owned(), format!("{m}/{}:{m}/{}:{}", inside[0], inside[1], own(name)));
        }
        env
    }

    fn scrubbed(m: &str, mut env: std::collections::HashMap<String, String>) -> std::collections::HashMap<String, String> {
        for (name, value) in appimage_scrub(std::path::Path::new(m), |name| env.get(name).map(std::ffi::OsString::from)) {
            match value { Some(value) => { env.insert(name.to_owned(), value.into_string().unwrap()); } None => { env.remove(name); } }
        }
        env
    }

    #[test]
    fn agents_never_inherit_the_appimage_environment() {
        let m = "/tmp/.mount_BoiteAb12";
        let left = scrubbed(m, exported_by_the_appimage(m, &[("PATH", "/usr/local/bin:/usr/bin")]));
        // A system program would load the bundle's libraries, or a Python look for its own modules in the mount.
        assert_eq!(left, [("PATH".to_owned(), "/usr/local/bin:/usr/bin".to_owned())].into());
    }

    #[test]
    fn what_the_user_set_outlives_the_appimage_environment() {
        let m = "/tmp/.mount_BoiteAb12";
        let own = [
            ("PATH", "/usr/bin"), ("LD_LIBRARY_PATH", "/opt/cuda/lib:/opt/oracle/lib"), ("PYTHONPATH", "/home/user/py"), ("PERLLIB", "/home/user/perl"),
            ("QT_PLUGIN_PATH", "/opt/qt/plugins"), ("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
            ("GST_PLUGIN_SYSTEM_PATH", "/opt/gst"), ("GST_PLUGIN_SYSTEM_PATH_1_0", "/opt/gst-1.0"),
        ];
        let left = scrubbed(m, exported_by_the_appimage(m, &own));
        assert_eq!(left, own.map(|(name, value)| (name.to_owned(), value.to_owned())).into());
        // Nothing to filter, nothing changed.
        assert!(!appimage_scrub(std::path::Path::new(m), |_| None).iter().any(|(name, _)| APPIMAGE_LISTS.contains(name)));
    }

    const NVIDIA: &str = "NVRM version: NVIDIA UNIX x86_64 Kernel Module  620.85  Tue Nov 10 18:21:19 UTC 2026\nGCC version: gcc 15.2.1\n";

    fn chosen(set: &[(&str, &str)], driver: Option<&str>) -> Vec<(&'static str, &'static str)> {
        let var = |name: &str| set.iter().find(|(key, _)| *key == name).map(|(_, value)| std::ffi::OsString::from(value));
        renderer(var, driver.map(str::to_owned))
    }

    #[test]
    fn the_window_is_drawn_by_the_processor_where_the_card_is_not_known_to_do_it() {
        const OFF: [(&str, &str); 1] = [("WEBKIT_DISABLE_DMABUF_RENDERER", "1")];
        let older = NVIDIA.replace("620.85", "595.10");
        assert!(chosen(&[], None).is_empty());
        assert_eq!(chosen(&[], Some(NVIDIA)), OFF, "on X11");
        assert_eq!(chosen(&[("WAYLAND_DISPLAY", "wayland-1"), ("GDK_BACKEND", "x11")], Some(NVIDIA)), OFF, "on X11 by choice");
        assert_eq!(chosen(&[("WAYLAND_DISPLAY", "wayland-1")], Some(&older)), OFF);
        assert_eq!(chosen(&[("WAYLAND_DISPLAY", "wayland-1")], Some("")), OFF, "a driver that does not say its version");
        assert_eq!(chosen(&[("APPIMAGE", "/tmp/Boite.AppImage"), ("WAYLAND_DISPLAY", "wayland-1")], None), OFF);
        assert_eq!(chosen(&[("APPDIR", "/tmp/.mount_BoiteAb12")], None), OFF);
    }

    #[test]
    fn an_nvidia_card_draws_the_window_on_wayland() {
        let card = [("WEBKIT_FORCE_DMABUF_RENDERER", "1"), ("__NV_DISABLE_EXPLICIT_SYNC", "1")];
        let open = NVIDIA.replace("x86_64 Kernel Module", "Open Kernel Module for x86_64").replace("620.85", "631.2.1");
        for driver in [NVIDIA, &open] {
            assert_eq!(chosen(&[("WAYLAND_DISPLAY", "wayland-1"), ("GDK_BACKEND", "wayland,x11")], Some(driver)), card);
            assert_eq!(chosen(&[("WAYLAND_DISPLAY", "wayland-1"), ("APPIMAGE", "/tmp/Boite.AppImage")], Some(driver)), card);
        }
        let own = [("WAYLAND_DISPLAY", "wayland-1"), ("__NV_DISABLE_EXPLICIT_SYNC", "0")];
        assert_eq!(chosen(&own, Some(NVIDIA)), card[..1], "what the user set stays");
    }

    #[test]
    fn a_renderer_the_user_chose_wins() {
        for own in [("WEBKIT_DISABLE_DMABUF_RENDERER", "0"), ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"), ("WEBKIT_FORCE_DMABUF_RENDERER", "0")] {
            for driver in [None, Some(NVIDIA)] {
                assert!(chosen(&[own, ("APPIMAGE", "/tmp/Boite.AppImage"), ("WAYLAND_DISPLAY", "wayland-1")], driver).is_empty(), "{own:?}");
            }
        }
    }

    #[test]
    fn the_shells_own_renderer_choice_never_reaches_an_agent() {
        let removed = |command: &Command| command.get_envs().filter(|(_, value)| value.is_none()).map(|(name, _)| name.to_owned()).collect::<Vec<_>>();
        let mut ours = Command::new("true");
        drop_own_renderer(&mut ours, &["WEBKIT_FORCE_DMABUF_RENDERER", "__NV_DISABLE_EXPLICIT_SYNC"]);
        assert_eq!(removed(&ours), ["WEBKIT_FORCE_DMABUF_RENDERER", "__NV_DISABLE_EXPLICIT_SYNC"]);
        let mut users = Command::new("true");
        drop_own_renderer(&mut users, &[]);
        assert!(removed(&users).is_empty());
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_notification_passes_its_text_as_arguments_and_never_as_script() {
        let args = |command: &Command| command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let linux = notify_command(&["--", "-t \"x\"", "body; rm -rf ~"], |_| None);
        assert_eq!(linux.get_program(), "notify-send");
        assert_eq!(args(&linux), ["--app-name=Boite", "--", "-t \"x\"", "body; rm -rf ~"]);
    }

    /// The system's `notify-send` would load the glib of the bundle, and miss a symbol of its own.
    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_notification_leaves_the_libraries_of_the_appimage() {
        let m = "/tmp/.mount_BoiteAb12";
        let env = exported_by_the_appimage(m, &[("PATH", "/usr/bin"), ("LD_LIBRARY_PATH", "/opt/cuda/lib")]);
        let command = notify_command(&["--version"], |name| env.get(name).map(std::ffi::OsString::from));
        let given = |name: &str| command.get_envs().find(|(key, _)| *key == name).map(|(_, value)| value.map(|value| value.to_str().unwrap()));
        assert_eq!(given("LD_LIBRARY_PATH"), Some(Some("/opt/cuda/lib")));
        assert_eq!(given("GIO_MODULE_DIR"), Some(None));
        assert_eq!(given("PATH"), Some(Some("/usr/bin")));
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_notification_that_was_not_sent_says_why() {
        let run = |script: &str| { let mut sh = Command::new("sh"); sh.args(["-c", script]); delivered(&mut sh) };
        assert_eq!(run("true"), Ok(()));
        assert_eq!(run("echo 'undefined symbol' >&2; exit 127"), Err("\"sh\" failed (exit status: 127): undefined symbol".into()));
        assert!(delivered(&mut Command::new("boite-has-no-such-program")).unwrap_err().contains("could not start"));
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_notification_service_that_hangs_holds_nobody_else() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).build().unwrap();
        runtime.spawn(async { delivered(Command::new("sleep").arg("5")) });
        let (tell, told) = std::sync::mpsc::channel();
        runtime.spawn(async move { tell.send(()) });
        assert_eq!(told.recv_timeout(std::time::Duration::from_secs(3)), Ok(()));
        runtime.shutdown_background();
        let since = std::time::Instant::now();
        assert!(delivered(Command::new("sleep").arg("30")).unwrap_err().ends_with("did not answer within 5 s"));
        assert!(since.elapsed() < std::time::Duration::from_secs(10));
    }
}

/// A shell that cannot start has no window of its own, and a launch from the
/// dock or a desktop menu has no terminal: the system's own dialog says why.
/// Linux uses zenity or kdialog when one is installed; without either, the
/// log file and stderr are all there is.
pub(crate) fn alert(title: &str, text: &str) {
    eprintln!("[shell] {text}");
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("osascript");
        command.arg("-e").arg(format!("display alert {} message {} as critical", applescript_string(title), applescript_string(text)));
        command
    } else if let Some(zenity) = which("zenity") {
        let mut command = Command::new(zenity);
        command.args(["--error", "--no-markup", "--title", title, "--text", text]);
        command
    } else if let Some(kdialog) = which("kdialog") {
        let mut command = Command::new(kdialog);
        command.args(["--title", title, "--error", text]);
        command
    } else {
        return;
    };
    leave_own_environment(&mut command, |name| std::env::var_os(name));
    let _ = command.status();
}

fn which(name: &str) -> Option<std::path::PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(name)).find(|path| path.is_file())
}

pub(crate) fn before_webview() {
    if !cfg!(target_os = "linux") { return; }
    let chosen = renderer(|name| std::env::var_os(name), std::fs::read_to_string("/proc/driver/nvidia/version").ok());
    for (name, value) in &chosen { std::env::set_var(name, value); }
    let _ = SET_FOR_WEBVIEW.set(chosen.into_iter().map(|(name, _)| name).collect());
}

/// The first NVIDIA driver the DMA-BUF renderer was seen to work on.
const NVIDIA_DRAWS_SINCE: u32 = 620;

/// What the window is drawn with. `driver` is what the NVIDIA proprietary
/// driver says of itself. WebKitGTK turns its DMA-BUF renderer off on that
/// driver, whose older versions paint an empty window, and the processor then
/// draws everything. On Wayland a recent one draws it, without explicit sync,
/// with which the connection to the compositor ends in `Error 71`. Inside an
/// AppImage on another card that renderer costs several times the CPU of the
/// .deb on an animated page. A renderer the user chose, even `0`, wins.
fn renderer(var: impl Fn(&str) -> Option<std::ffi::OsString>, driver: Option<String>) -> Vec<(&'static str, &'static str)> {
    if ["WEBKIT_DISABLE_DMABUF_RENDERER", "WEBKIT_FORCE_DMABUF_RENDERER"].iter().any(|name| var(name).is_some()) { return vec![]; }
    let wayland = var("WAYLAND_DISPLAY").is_some() && var("GDK_BACKEND").is_none_or(|chosen| chosen.to_string_lossy().contains("wayland"));
    let version = |text: &String| text.split_whitespace().find_map(|word| word.split_once('.')?.0.parse::<u32>().ok());
    if wayland && driver.as_ref().and_then(version).is_some_and(|major| major >= NVIDIA_DRAWS_SINCE) {
        let mut chosen = vec![("WEBKIT_FORCE_DMABUF_RENDERER", "1"), ("__NV_DISABLE_EXPLICIT_SYNC", "1")];
        chosen.retain(|(name, _)| var(name).is_none());
        return chosen;
    }
    let slower = driver.is_some() || var("APPIMAGE").is_some() || var("APPDIR").is_some();
    if slower { vec![("WEBKIT_DISABLE_DMABUF_RENDERER", "1")] } else { vec![] }
}

/// Send a desktop notification via libnotify, and wait until it is taken. A
/// click does not open the thread.
#[cfg(not(target_os = "macos"))]
pub(crate) fn notify(_app: AppHandle, title: String, body: String, _thread_id: String) -> Result<(), String> {
    // `--` so a title that starts with a dash is not read as an option.
    delivered(&mut notify_command(&["--", &title, &body], |name| std::env::var_os(name)))
}

/// A Linux desktop needs a `notify-send` of libnotify that runs. The UI turns
/// the switch off without one.
#[cfg(not(target_os = "macos"))]
pub(crate) fn notify_supported() -> bool {
    delivered(&mut notify_command(&["--version"], |name| std::env::var_os(name))).is_ok()
}

#[cfg(not(target_os = "macos"))]
fn notify_command(args: &[&str], var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Command {
    let mut command = Command::new("notify-send");
    command.arg("--app-name=Boite").args(args);
    leave_own_environment(&mut command, var);
    command
}

/// How long a notification service has to take a notice.
#[cfg(not(target_os = "macos"))]
const ANSWERS_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(not(target_os = "macos"))]
fn delivered(command: &mut Command) -> Result<(), String> {
    let program = command.get_program().to_owned();
    let failed = |error: std::io::Error| format!("{program:?} could not start: {error}");
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
    // A notification service that hangs is waited for on a thread of its own, and not for good.
    let ran = tokio::task::block_in_place(|| {
        let mut child = command.spawn().map_err(failed)?;
        let since = std::time::Instant::now();
        while child.try_wait().map_err(failed)?.is_none() {
            if since.elapsed() > ANSWERS_WITHIN {
                let _ = child.kill().and_then(|()| child.wait());
                return Err(format!("{program:?} did not answer within {} s", ANSWERS_WITHIN.as_secs()));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        child.wait_with_output().map_err(failed)
    })?;
    if ran.status.success() { return Ok(()); }
    Err(format!("{program:?} failed ({}): {}", ran.status, String::from_utf8_lossy(&ran.stderr).trim()))
}

/// An AppleScript string literal: its backslashes and quotes escaped, line
/// breaks as spaces, so the text cannot end the literal and run as script.
fn applescript_string(value: &str) -> String {
    let flat: String = value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    format!("\"{}\"", flat.replace('\\', "\\\\").replace('"', "\\\""))
}
