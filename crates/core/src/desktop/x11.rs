//! A desktop on Linux: an X server that draws in memory, a session bus of its own with the accessibility bus behind it,
//! and a window manager. No program on it can reach the screen, the bus or the sound of the person.

use super::{
    Made,
    programs::{env, ready},
};
use crate::App;
use host::{Child, Host, Spec};
use std::{
    collections::BTreeMap,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

/// What it takes, and the package that has each.
const TOOLS: [(&str, &str); 4] =
    [("Xvfb", "xvfb"), ("dbus-daemon", "dbus-daemon"), ("at-spi-bus-launcher", "at-spi2-core"), ("openbox", "openbox")];
/// Where a system keeps what is not for a person to start.
const HIDDEN: [&str; 4] = ["/usr/libexec", "/usr/lib/at-spi2-core", "/usr/lib", "/usr/lib64"];
/// What the window manager says once the screen is its own.
const READY: &str = "boite-desktop-ready";
/// The folders a program looks for, each named after the variable that leads to it.
const FOLDERS: [(&str, &str); 6] = [
    ("HOME", "home"),
    ("XDG_CONFIG_HOME", "config"),
    ("XDG_CACHE_HOME", "cache"),
    ("XDG_DATA_HOME", "data"),
    ("XDG_STATE_HOME", "state"),
    ("XDG_RUNTIME_DIR", "runtime"),
];

/// The programs in the order of `TOOLS`, or the packages that are missing.
pub fn find() -> Result<Vec<PathBuf>, Vec<&'static str>> {
    let hidden = |name| HIDDEN.iter().map(|folder| Path::new(folder).join(name)).find(|path| path.is_file());
    let found = TOOLS.map(|(name, package)| host::locate(name).or_else(|| hidden(name)).ok_or(package));
    let missing: Vec<_> = found.iter().filter_map(|found| found.as_ref().err().copied()).collect();
    if missing.is_empty() { Ok(found.into_iter().flatten().collect()) } else { Err(missing) }
}

/// Starts it, each part once the one before is ready. `parts` has those that run, whatever happens.
pub async fn make(
    app: &'static App,
    folder: &Path,
    tools: &[PathBuf],
    size: (u32, u32),
    parts: &mut Vec<Child>,
) -> anyhow::Result<Made> {
    let [xvfb, bus, accessibility, openbox] = tools else { anyhow::bail!("a program of it is missing") };
    for name in FOLDERS.map(|(_, name)| name).into_iter().chain(["agent-desktop"]) {
        host::private_folder(&folder.join(name))?;
    }
    let cookie = folder.join("Xauthority");
    host::private_file(&cookie)?.write_all(&authority(&api::random::<16>("")))?;
    fs::create_dir(folder.join("services"))?;
    let service = format!("[D-BUS Service]\nName=org.a11y.Bus\nExec={}\n", accessibility.display());
    fs::write(folder.join("services/org.a11y.Bus.service"), service)?;
    fs::write(folder.join("bus.conf"), bus_config(folder))?;

    let mut around = environment(folder);
    let (screen, cookie) = (format!("{}x{}x24", size.0, size.1), cookie.to_string_lossy());
    // It takes a display that is free, and says which once it can be talked to.
    let args = ["-displayfd", "1", "-screen", "0", &screen, "-nolisten", "tcp", "-auth", &cookie];
    parts.push(start(app, folder, xvfb, &args, &around)?);
    let number = ready(parts, "Xvfb", |line| line.trim().parse::<u32>().ok()).await?;
    let display = format!(":{number}");
    around.insert("DISPLAY".into(), display.clone());

    let config = format!("--config-file={}", folder.join("bus.conf").display());
    parts.push(start(app, folder, bus, &[&config, "--nofork", "--print-address=1"], &around)?);
    let address =
        ready(parts, "dbus-daemon", |line| line.starts_with("unix:").then(|| line.trim().to_string())).await?;
    around.insert("DBUS_SESSION_BUS_ADDRESS".into(), address);

    // It runs this once it manages the screen.
    let say = format!("echo {READY}");
    parts.push(start(app, folder, openbox, &["--sm-disable", "--startup", &say], &around)?);
    ready(parts, "openbox", |line| (line.trim() == READY).then_some(())).await?;
    Ok((display, size, around))
}

fn start(
    app: &App,
    folder: &Path,
    program: &Path,
    args: &[&str],
    around: &BTreeMap<String, String>,
) -> anyhow::Result<Child> {
    let spec = Spec {
        program: program.to_string_lossy().into_owned(),
        args: args.iter().map(ToString::to_string).collect(),
        env: env(around),
        cwd: folder.to_string_lossy().into_owned(),
        ..Spec::default()
    };
    Ok(app.host.spawn(Host::new_child()?, spec))
}

/// What a program needs to live here. An empty one is removed: what leads to the session of the person.
fn environment(folder: &Path) -> BTreeMap<String, String> {
    let at = |name: &str| folder.join(name).to_string_lossy().into_owned();
    let gone = [
        "DBUS_SESSION_BUS_ADDRESS",
        "AT_SPI_BUS_ADDRESS",
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "SESSION_MANAGER",
        "DESKTOP_STARTUP_ID",
        "NO_AT_BRIDGE",
    ];
    let set = [
        ("XDG_SESSION_TYPE", "x11"),
        ("GDK_BACKEND", "x11"),
        ("QT_QPA_PLATFORM", "xcb"),
        // GTK finds the accessibility bus by itself. Qt, Chromium and Electron wait to be told.
        ("QT_ACCESSIBILITY", "1"),
        ("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1"),
        ("ACCESSIBILITY_ENABLED", "1"),
        ("SDL_AUDIODRIVER", "dummy"),
    ];
    // There is no such socket, so nothing is heard.
    let silent = at("no-sound");
    let paths =
        [("XAUTHORITY", at("Xauthority")), ("PULSE_SERVER", format!("unix:{silent}")), ("PIPEWIRE_REMOTE", silent)];
    // A program that runs once for each user looks for itself in these: it never finds the one of the person.
    let folders = FOLDERS.map(|(name, folder)| (name, at(folder)));
    let all = gone.map(|name| (name, String::new())).into_iter().chain(set.map(|(name, value)| (name, value.into())));
    all.chain(paths).chain(folders).map(|(name, value)| (name.into(), value)).collect()
}

/// The key of the display, for any address: without it, every account of this machine could look at it and type in it.
fn authority(cookie: &[u8]) -> Vec<u8> {
    const ANY: u16 = 0xffff;
    let fields: [&[u8]; 4] = [b"", b"", b"MIT-MAGIC-COOKIE-1", cookie];
    let long = |field: &[u8]| [&(field.len() as u16).to_be_bytes(), field].concat();
    ANY.to_be_bytes().into_iter().chain(fields.into_iter().flat_map(long)).collect()
}

/// It starts one thing when it is asked for: the accessibility bus. No keyring, portal or notice ever opens over what an
/// agent looks at.
fn bus_config(folder: &Path) -> String {
    let folder = folder.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir={folder}</listen>
  <servicedir>{folder}/services</servicedir>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#
    )
}
