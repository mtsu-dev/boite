//! Programs that run once for each person. On Windows a hidden desktop is in the session of the person: such a program
//! would hand its window to the copy that runs there, on their screen. One that takes a profile is given its own.

use crate::error::{Result, refuse};
use std::{fs, path::Path};

/// Chromium, and what is built on it.
const CHROMIUM: [&str; 13] = [
    "chrome",
    "chromium",
    "msedge",
    "brave",
    "vivaldi",
    "opera",
    "thorium",
    "electron",
    "code",
    "code - insiders",
    "cursor",
    "windsurf",
    "codium",
];
const FIREFOX: [&str; 4] = ["firefox", "librewolf", "waterfox", "zen"];
/// Those that take none.
const ONCE: [&str; 21] = [
    "explorer",
    "notepad",
    "calc",
    "calculatorapp",
    "mspaint",
    "winword",
    "excel",
    "powerpnt",
    "outlook",
    "onenote",
    "msteams",
    "ms-teams",
    "teams",
    "discord",
    "slack",
    "spotify",
    "steam",
    "obsidian",
    "windowsterminal",
    "wt",
    "telegram",
];

/// The arguments that make a copy of its own of `program`, whose profile is in `folder`.
pub fn apart(program: &str, args: Vec<String>, folder: &Path) -> Result<Vec<String>> {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    let has = |options: &[&str]| {
        let is_one = |arg: &String| options.contains(&arg.split('=').next().unwrap_or(arg));
        args.iter().any(is_one)
    };
    let own = || -> Result<String> {
        let profile = folder.join("profiles").join(name);
        fs::create_dir_all(&profile)?;
        Ok(profile.to_string_lossy().into_owned())
    };
    let more = if ONCE.contains(&name) {
        refuse!("{name} would open its window in the copy that the user runs, on their screen. Use another program.")
    } else if CHROMIUM.contains(&name) && !has(&["--user-data-dir"]) {
        vec![format!("--user-data-dir={}", own()?)]
    } else if FIREFOX.contains(&name) && !has(&["-profile", "--profile", "-P"]) {
        vec!["-no-remote".into(), "-profile".into(), own()?]
    } else if FIREFOX.contains(&name) {
        vec!["-no-remote".into()]
    } else {
        vec![]
    };
    Ok(more.into_iter().chain(args).collect())
}

#[cfg(test)]
mod tests {
    use super::apart;
    use crate::error::Result;
    use std::{env, fs, process};

    #[test]
    fn a_program_that_runs_once_never_joins_the_copy_of_the_person() {
        let folder = env::temp_dir().join(format!("boite-apart-{}", process::id()));
        let start = |line: &str| -> Result<String> {
            let mut words = line.split(' ').map(String::from);
            let program = words.next().unwrap();
            let args = apart(&program, words.collect(), &folder)?;
            Ok(args.join(" ").replace(&*folder.to_string_lossy(), "own").replace('\\', "/"))
        };
        let own = "--user-data-dir=own/profiles/chrome page.html";
        assert_eq!(start(r"C:\Programs\Chrome.exe page.html").unwrap(), own);
        assert_eq!(start("code --user-data-dir=mine").unwrap(), "--user-data-dir=mine");
        assert_eq!(start("firefox").unwrap(), "-no-remote -profile own/profiles/firefox");
        assert_eq!(start("firefox -P mine").unwrap(), "-no-remote -P mine");
        assert_eq!(start("mytool --fast").unwrap(), "--fast");
        assert!(start("notepad.exe a.txt").is_err() && start("explorer").is_err());
        assert!(folder.join("profiles/firefox").is_dir());
        fs::remove_dir_all(folder).unwrap();
    }
}
