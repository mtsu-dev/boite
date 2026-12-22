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
    }
    for directory in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
        let path = std::path::PathBuf::from(directory);
        if !paths.contains(&path) { paths.push(path); }
    }
    let path = std::env::join_paths(paths).ok();
    if let Some(path) = &path { command.env("PATH", path); }
    if let Some(appdir) = std::env::var_os("APPDIR").filter(|_| std::env::var_os("APPIMAGE").is_some()) {
        let inherited = |name: &str| if name == "PATH" { path.clone() } else { std::env::var_os(name) };
        for (name, value) in appimage_scrub(std::path::Path::new(&appdir), inherited) {
            match value { Some(value) => { command.env(name, value); } None => { command.env_remove(name); } }
        }
    }
    drop_own_dmabuf(command, DMABUF_OFF_BY_SHELL.load(std::sync::atomic::Ordering::Relaxed));
}

/// True once the shell itself turned the DMA-BUF renderer off for its own
/// webview: a value the user exported stays theirs and reaches the agents.
static DMABUF_OFF_BY_SHELL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The renderer choice is for the shell's window only. An agent that starts a
/// WebKitGTK program (a browser, a GUI test) must see the system's default.
fn drop_own_dmabuf(command: &mut Command, set_by_shell: bool) {
    if set_by_shell { command.env_remove("WEBKIT_DISABLE_DMABUF_RENDERER"); }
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

pub(crate) fn foreground(window: &tauri::Window) -> bool {
    window.is_focused().unwrap_or(false)
}
#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn the_dmabuf_renderer_goes_off_on_nvidia_and_in_an_appimage_unless_the_user_chose() {
        let env = |set: &'static [(&'static str, &'static str)]| move |name: &str| set.iter().find(|(key, _)| *key == name).map(|(_, value)| std::ffi::OsString::from(value));
        let nvidia = |path: &std::path::Path| path == std::path::Path::new("/proc/driver/nvidia/version");
        let no_file = |_: &std::path::Path| false;
        assert!(!disable_dmabuf(env(&[]), no_file));
        assert!(disable_dmabuf(env(&[]), nvidia));
        assert!(disable_dmabuf(env(&[("APPIMAGE", "/tmp/Boite.AppImage")]), no_file));
        assert!(disable_dmabuf(env(&[("APPDIR", "/tmp/.mount_BoiteAb12")]), no_file));
        assert!(!disable_dmabuf(env(&[("WEBKIT_DISABLE_DMABUF_RENDERER", "0"), ("APPIMAGE", "/tmp/Boite.AppImage")]), nvidia));
        assert!(!disable_dmabuf(env(&[("WEBKIT_DISABLE_DMABUF_RENDERER", "1")]), no_file));
    }

    #[test]
    fn the_shells_own_renderer_choice_never_reaches_an_agent() {
        let removed = |command: &Command| command.get_envs().any(|(name, value)| name == "WEBKIT_DISABLE_DMABUF_RENDERER" && value.is_none());
        let mut ours = Command::new("true");
        drop_own_dmabuf(&mut ours, true);
        assert!(removed(&ours));
        let mut users = Command::new("true");
        drop_own_dmabuf(&mut users, false);
        assert!(!removed(&users));
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_notification_passes_its_text_as_arguments_and_never_as_script() {
        let args = |command: &Command| command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let linux = notify_command("-t \"x\"", "body; rm -rf ~");
        assert_eq!(linux.get_program(), "notify-send");
        assert_eq!(args(&linux), ["--app-name=Boite", "--", "-t \"x\"", "body; rm -rf ~"]);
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
    let _ = command.status();
}

fn which(name: &str) -> Option<std::path::PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(name)).find(|path| path.is_file())
}

pub(crate) fn before_webview() {
    if cfg!(target_os = "linux") && disable_dmabuf(|name| std::env::var_os(name), |path| path.exists()) {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        DMABUF_OFF_BY_SHELL.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// WebKitGTK's DMA-BUF renderer paints an empty window on the NVIDIA
/// proprietary driver, and inside an AppImage it costs several times the CPU
/// of the .deb on an animated page. A value the user set, even `0`, wins.
pub(crate) fn disable_dmabuf(var: impl Fn(&str) -> Option<std::ffi::OsString>, exists: impl Fn(&std::path::Path) -> bool) -> bool {
    var("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
        && (var("APPIMAGE").is_some() || var("APPDIR").is_some() || exists(std::path::Path::new("/proc/driver/nvidia/version")))
}

/// Send a desktop notification via libnotify. A click does not open the
/// thread. The UI turns the switch off if `notify-send` is unavailable.
#[cfg(not(target_os = "macos"))]
pub(crate) fn notify(_app: AppHandle, title: String, body: String, _thread_id: String) -> Result<(), String> {
    let mut command = notify_command(&title, &body);
    let mut child = command.spawn().map_err(|error| format!("{:?} could not start: {error}", command.get_program()))?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

/// A Linux desktop needs libnotify's `notify-send` on the PATH.
#[cfg(not(target_os = "macos"))]
pub(crate) fn notify_supported() -> bool {
    which("notify-send").is_some()
}

#[cfg(not(target_os = "macos"))]
fn notify_command(title: &str, body: &str) -> Command {
    let mut command = Command::new("notify-send");
    // `--` so a title that starts with a dash is not read as an option.
    command.args(["--app-name=Boite", "--", title, body]);
    command
}

/// An AppleScript string literal: its backslashes and quotes escaped, line
/// breaks as spaces, so the text cannot end the literal and run as script.
fn applescript_string(value: &str) -> String {
    let flat: String = value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    format!("\"{}\"", flat.replace('\\', "\\\\").replace('"', "\\\""))
}
