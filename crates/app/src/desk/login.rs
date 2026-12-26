//! Whether Boite starts when the person signs in, as the system itself keeps it: they may change it there too.

use std::{env, io, path::PathBuf};

/// Given to a window that starts by itself, and waits beside the clock.
pub const ALONE: &str = "--autostart";

/// This program, wherever it was put. One in an image is known by the image.
fn own() -> io::Result<PathBuf> {
    env::var_os("APPIMAGE").map_or_else(env::current_exe, |image| Ok(image.into()))
}

pub fn is_on() -> bool {
    own().is_ok_and(|own| system::is_on(&own))
}

pub fn set(on: bool) -> io::Result<()> {
    if on { system::add(&own()?) } else { system::remove() }
}

#[cfg(windows)]
mod system {
    use super::ALONE;
    use std::{
        io,
        os::windows::process::CommandExt,
        path::Path,
        process::{Command, Output},
    };

    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    /// Where the task manager writes down what was turned off there.
    const APPROVED: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "Boite";
    const NO_CONSOLE: u32 = 0x0800_0000;

    fn reg(does: &str, key: &str, rest: &[&str]) -> io::Result<Output> {
        Command::new("reg.exe").args([does, key, "/v", NAME]).args(rest).creation_flags(NO_CONSOLE).output()
    }

    fn read(key: &str) -> Option<String> {
        let found = reg("query", key, &[]).ok().filter(|found| found.status.success())?;
        Some(String::from_utf8_lossy(&found.stdout).into_owned())
    }

    pub fn is_on(own: &Path) -> bool {
        let names = |found: String| found.to_lowercase().contains(&own.display().to_string().to_lowercase());
        // Its first byte is odd when it is off.
        let off = |found: String| {
            let bytes = found.split("REG_BINARY").nth(1).unwrap_or_default().trim().to_string();
            bytes.get(1..2).and_then(|digit| u8::from_str_radix(digit, 16).ok()).is_some_and(|digit| digit % 2 == 1)
        };
        read(RUN).is_some_and(names) && !read(APPROVED).is_some_and(off)
    }

    pub fn add(own: &Path) -> io::Result<()> {
        let line = format!("\"{}\" {ALONE}", own.display());
        let made = reg("add", RUN, &["/t", "REG_SZ", "/d", &line, "/f"])?;
        if !made.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&made.stderr).trim().to_string()));
        }
        // It may have been turned off there.
        reg("delete", APPROVED, &["/f"]).map(drop)
    }

    pub fn remove() -> io::Result<()> {
        reg("delete", RUN, &["/f"])?;
        if read(RUN).is_some() { Err(io::Error::other("the registry keeps it")) } else { Ok(()) }
    }
}

#[cfg(not(windows))]
mod system {
    use super::ALONE;
    use std::{
        env, fs, io,
        path::{Path, PathBuf},
    };

    fn entry() -> io::Result<PathBuf> {
        let home = env::var_os("HOME").map(PathBuf::from).ok_or(io::ErrorKind::NotFound)?;
        if cfg!(target_os = "macos") {
            return Ok(home.join("Library/LaunchAgents/com.boite.two.plist"));
        }
        let settings = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
        Ok(settings.unwrap_or_else(|| home.join(".config")).join("autostart/com.boite.two.desktop"))
    }

    /// What starts it, as each system writes it.
    fn line(own: &Path) -> String {
        let own = own.display().to_string();
        if cfg!(target_os = "macos") {
            return own.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        }
        let mut quoted = String::from("Exec=\"");
        for letter in own.chars() {
            match letter {
                '"' | '`' | '$' => quoted.extend(['\\', '\\', letter]),
                '\\' => quoted.push_str(r"\\\\"),
                '%' => quoted.push_str("%%"),
                _ => quoted.push(letter),
            }
        }
        quoted + "\" " + ALONE
    }

    pub fn is_on(own: &Path) -> bool {
        let Some(found) = entry().ok().and_then(|entry| fs::read_to_string(entry).ok()) else { return false };
        let off = ["Hidden=true", "X-GNOME-Autostart-enabled=false"];
        found.contains(&line(own)) && !found.lines().any(|line| off.contains(&line.trim()))
    }

    pub fn add(own: &Path) -> io::Result<()> {
        let (entry, line) = (entry()?, line(own));
        fs::create_dir_all(entry.parent().ok_or(io::ErrorKind::NotFound)?)?;
        let written = if cfg!(target_os = "macos") {
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.boite.two</string>
  <key>ProgramArguments</key><array><string>{line}</string><string>{ALONE}</string></array>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
            )
        } else {
            format!("[Desktop Entry]\nType=Application\nName=Boite\n{line}\nTerminal=false\n")
        };
        fs::write(entry, written)
    }

    pub fn remove() -> io::Result<()> {
        match fs::remove_file(entry()?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}
