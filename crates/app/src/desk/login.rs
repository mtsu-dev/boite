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

/// What an earlier Boite left out when it was told to start by itself.
#[cfg(target_os = "linux")]
pub fn keep() {
    if is_on() {
        system::keep();
    }
}

#[cfg(windows)]
mod system {
    use super::ALONE;
    use std::{io, path::Path};
    use windows_registry::CURRENT_USER;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Where the task manager writes down what was turned off there.
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "Boite";

    pub fn is_on(own: &Path) -> bool {
        // Read as the system keeps it: what a program prints of it has the letters of the console.
        let line = CURRENT_USER.open(RUN).and_then(|key| key.get_string(NAME));
        let names = |line: String| line.to_lowercase().contains(&own.display().to_string().to_lowercase());
        // Its first byte is odd when it is off.
        let approved = CURRENT_USER.open(APPROVED).and_then(|key| key.get_value(NAME));
        let is_off = approved.is_ok_and(|kept| kept.first().is_some_and(|first| first % 2 == 1));
        line.is_ok_and(names) && !is_off
    }

    pub fn add(own: &Path) -> io::Result<()> {
        CURRENT_USER.create(RUN)?.set_string(NAME, format!("\"{}\" {ALONE}", own.display()))?;
        // It may have been turned off there.
        remove_from(APPROVED)
    }

    pub fn remove() -> io::Result<()> {
        remove_from(RUN)
    }

    fn remove_from(key: &str) -> io::Result<()> {
        let removed = CURRENT_USER.options().read().write().open(key).and_then(|key| key.remove_value(NAME));
        // One that was not there is no failure.
        let is_there = || CURRENT_USER.open(key).and_then(|key| key.get_type(NAME)).is_ok();
        match removed {
            Err(error) if is_there() => Err(error.into()),
            _ => Ok(()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_path_with_accents_is_known_again() {
            // The registry is that of the account, so only a machine of a try is changed.
            if std::env::var_os("CI").is_none() {
                return;
            }
            let own = Path::new(r"C:\Users\Élodie Œuvré\Boite\boite-app.exe");
            add(own).unwrap();
            assert!(is_on(own));
            assert!(!is_on(Path::new(r"C:\Users\Elodie\Boite\boite-app.exe")));
            // As the task manager does.
            let off = [3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
            let approved = CURRENT_USER.create(APPROVED).unwrap();
            approved.set_bytes(NAME, windows_registry::Type::Bytes, &off).unwrap();
            assert!(!is_on(own), "it was turned off there");
            add(own).unwrap();
            assert!(is_on(own));
            remove().unwrap();
            assert!(!is_on(own));
            remove().unwrap();
        }
    }
}

#[cfg(not(windows))]
mod system {
    use super::ALONE;
    use std::{
        env, fs, io,
        path::{Path, PathBuf},
    };

    /// A desktop may have systemd start it, which ends all of a service when the kernel ends one program of it for its
    /// memory. A heavy page would take the core along, and nothing starts that again.
    #[cfg(target_os = "linux")]
    const SERVICE: &str = "systemd/user/app-com.boite.two@autostart.service.d";
    /// Comes before what a person adds there, which counts then.
    #[cfg(target_os = "linux")]
    const STAYS: &str = "00-boite.conf";
    #[cfg(target_os = "linux")]
    const POLICY: &str = "[Service]\nOOMPolicy=continue\n";

    fn home() -> io::Result<PathBuf> {
        env::var_os("HOME").map(PathBuf::from).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    /// Where the programs of a person keep their settings.
    fn settings() -> io::Result<PathBuf> {
        let said = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
        said.map_or_else(|| Ok(home()?.join(".config")), Ok)
    }

    fn entry() -> io::Result<PathBuf> {
        if cfg!(target_os = "macos") {
            return Ok(home()?.join("Library/LaunchAgents/com.boite.two.plist"));
        }
        Ok(settings()?.join("autostart/com.boite.two.desktop"))
    }

    /// Not where there is something for that service: a person may have taken this out of it.
    #[cfg(target_os = "linux")]
    pub fn keep() {
        if settings().is_ok_and(|settings| !settings.join(SERVICE).exists()) {
            stays();
        }
    }

    /// Boite starts without it too, so that it is no failure of the switch.
    #[cfg(target_os = "linux")]
    fn stays() {
        let written = settings().and_then(|settings| {
            let folder = settings.join(SERVICE);
            fs::create_dir_all(&folder)?;
            let file = folder.join(STAYS);
            if file.exists() { Ok(()) } else { fs::write(file, POLICY) }
        });
        if let Err(error) = written {
            eprintln!("boite: a start at sign-in ends as a whole when the memory runs out: {error}");
        }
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
        fs::write(entry, written)?;
        #[cfg(target_os = "linux")]
        stays();
        Ok(())
    }

    pub fn remove() -> io::Result<()> {
        let gone = fs::remove_file(entry()?);
        // One that a person changed is theirs. Left behind it does nothing, for want of the service.
        #[cfg(target_os = "linux")]
        if let Ok(folder) = settings().map(|settings| settings.join(SERVICE))
            && fs::read_to_string(folder.join(STAYS)).is_ok_and(|text| text == POLICY)
        {
            let _ = fs::remove_file(folder.join(STAYS)).and_then(|()| fs::remove_dir(folder));
        }
        gone.or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
    }
}
