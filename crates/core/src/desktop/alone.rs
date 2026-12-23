//! Programs that run once for each person. Where a desktop is in the session of the person, such a program would hand
//! its window to the copy that runs there. One that takes a profile is given its own, and another waits until the
//! person closed theirs.

use crate::error::{Result, refuse};
use std::{fs, path::Path};

/// Chromium, and what is built on it.
const CHROMIUM: [&str; 19] = [
    "chrome",
    "google chrome",
    "chromium",
    "chromium-browser",
    "msedge",
    "microsoft edge",
    "brave",
    "brave browser",
    "vivaldi",
    "opera",
    "thorium",
    "electron",
    "code",
    "code - insiders",
    "visual studio code",
    "visual studio code - insiders",
    "cursor",
    "windsurf",
    "codium",
];
const FIREFOX: [&str; 4] = ["firefox", "librewolf", "waterfox", "zen"];
/// Those that take none.
const ONCE: [&str; 21] = [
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
    "whatsapp",
];

/// The names a program goes by: that of its file, and on macOS that of its bundle first.
fn names(program: &str) -> Vec<String> {
    let file = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
    let bundle = program.split_once(".app/Contents/MacOS/").and_then(|(bundle, _)| bundle.rsplit('/').next());
    let file = [".exe", ".cmd", ".bat"].iter().find_map(|end| file.strip_suffix(end)).unwrap_or(&file);
    bundle.map(str::to_lowercase).into_iter().chain([file.into()]).collect()
}

/// The arguments that make a copy of its own of `program`, whose profile is in `folder`. `others` are the programs that
/// run outside of this desktop.
pub fn apart(
    program: &str,
    args: Vec<String>,
    folder: &Path,
    others: impl FnOnce() -> Vec<String>,
) -> Result<Vec<String>> {
    let known = |name: &&String| [&CHROMIUM[..], &FIREFOX, &ONCE].iter().any(|all| all.contains(&name.as_str()));
    let goes_by = names(program);
    let name = goes_by.iter().find(known).or(goes_by.first()).map_or(program, String::as_str);
    let has = |options: &[&str]| {
        let is_one = |arg: &String| options.contains(&arg.split('=').next().unwrap_or(arg));
        args.iter().any(is_one)
    };
    let own = || -> Result<String> {
        let profile = folder.join("profiles").join(name);
        fs::create_dir_all(&profile)?;
        Ok(profile.to_string_lossy().into_owned())
    };
    let more = if name == "explorer" {
        refuse!("explorer opens its windows in that of the user. Run the program that opens the file or the folder.")
    } else if name == "open" {
        refuse!(
            "open starts programs in front of the user, and Boite does not follow them. Run the app, such as Safari."
        )
    } else if ONCE.contains(&name) && others().iter().any(|other| names(other).iter().any(|other| other == name)) {
        refuse!(
            "{name} runs already on the desktop of the user, and would open its window there. Close it first, or use another program."
        )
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
        let theirs =
            || vec![r"C:\Windows\Notepad.exe".to_string(), "/Applications/Slack.app/Contents/MacOS/Electron".into()];
        let start = |line: &str| -> Result<String> {
            let mut words = line.split(' ').map(String::from);
            let program = words.next().unwrap();
            let args = apart(&program, words.collect(), &folder, theirs)?;
            Ok(args.join(" ").replace(&*folder.to_string_lossy(), "own").replace('\\', "/"))
        };
        let own = "--user-data-dir=own/profiles/chrome page.html";
        assert_eq!(start(r"C:\Programs\Chrome.exe page.html").unwrap(), own);
        assert_eq!(start("code --user-data-dir=mine").unwrap(), "--user-data-dir=mine");
        assert_eq!(start("firefox").unwrap(), "-no-remote -profile own/profiles/firefox");
        assert_eq!(start("firefox -P mine").unwrap(), "-no-remote -P mine");
        assert_eq!(start("mytool --fast").unwrap(), "--fast");
        assert!(start("notepad.exe a.txt").is_err() && start("slack").is_err() && start("explorer").is_err());
        assert_eq!(start("mspaint a.png").unwrap(), "a.png");
        assert!(folder.join("profiles/firefox").is_dir());
        fs::remove_dir_all(folder).unwrap();
    }
}
