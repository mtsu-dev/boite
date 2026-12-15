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
    if let Ok(path) = std::env::join_paths(paths) { command.env("PATH", path); }
    if let Some(appdir) = std::env::var_os("APPDIR").filter(|_| std::env::var_os("APPIMAGE").is_some()) {
        for (name, value) in appimage_scrub(std::path::Path::new(&appdir), std::env::var_os("XDG_DATA_DIRS")) {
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

/// What the AppImage runtime and its GTK hook export for the shell's own
/// WebKitGTK. The core would hand them to every agent, and a GTK program an
/// agent starts (`xdg-open`, a browser, a GUI test) would load the bundle's
/// modules and schemas against the system's libraries, from a mount that goes
/// away with the AppImage.
const APPIMAGE_ONLY: [&str; 14] = [
    "APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_DATA_PREFIX", "GTK_THEME", "GTK_EXE_PREFIX", "GTK_PATH",
    "GTK_IM_MODULE_FILE", "GDK_PIXBUF_MODULE_FILE", "GIO_MODULE_DIR", "GSETTINGS_SCHEMA_DIR", "GI_TYPELIB_PATH",
    "LINUXDEPLOY",
];

/// The core's environment changes inside an AppImage: every variable above
/// removed, and `XDG_DATA_DIRS` without the entries inside the mount.
pub(crate) fn appimage_scrub(appdir: &std::path::Path, data_dirs: Option<std::ffi::OsString>) -> Vec<(&'static str, Option<std::ffi::OsString>)> {
    let mut changes: Vec<_> = APPIMAGE_ONLY.iter().map(|name| (*name, None)).collect();
    if let Some(dirs) = data_dirs {
        let kept: Vec<_> = std::env::split_paths(&dirs).filter(|dir| !dir.starts_with(appdir)).collect();
        changes.push(("XDG_DATA_DIRS", if kept.is_empty() { None } else { std::env::join_paths(kept).ok() }));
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

    #[test]
    fn agents_never_inherit_the_appimage_gtk_environment() {
        let appdir = std::path::Path::new("/tmp/.mount_BoiteAb12");
        let changes = appimage_scrub(appdir, Some("/tmp/.mount_BoiteAb12/usr/share:/usr/local/share:/usr/share".into()));
        assert!(changes.contains(&("GIO_MODULE_DIR", None)));
        assert!(changes.contains(&("APPIMAGE", None)));
        assert!(changes.contains(&("XDG_DATA_DIRS", Some("/usr/local/share:/usr/share".into()))));
        let only_bundle = appimage_scrub(appdir, Some("/tmp/.mount_BoiteAb12/usr/share".into()));
        assert!(only_bundle.contains(&("XDG_DATA_DIRS", None)));
        assert!(!appimage_scrub(appdir, None).iter().any(|(name, _)| *name == "XDG_DATA_DIRS"));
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
