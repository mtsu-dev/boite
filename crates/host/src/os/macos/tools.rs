//! The developer tools of Apple. A Mac comes without them, but with a `git`, a `python3`, an `xcrun` and more in
//! `/usr/bin` that only pass the call on. While the tools are not there, each call of one opens a window of the system
//! that offers to install them, for anything an agent or Boite tries.

use crate::command::{locate, places};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// What names their folder to the programs of `/usr/bin`. One that leads nowhere makes them fail at once, with no
/// window.
const VARIABLE: &str = "DEVELOPER_DIR";
/// Where the system installs them: what the variable names in the meantime is true from then on.
const FOLDER: &str = "/Library/Developer/CommandLineTools";
const XCODE: &str = "/Applications/Xcode.app/Contents/Developer";
/// The one `xcode-select` chose.
const CHOSEN: &str = "/var/db/xcode_select_link";
const PASSES_ON: &str = "/usr/bin/git";
/// Where the package managers put a git, which a program started from the Dock may not have on its `PATH`.
const OTHERS: [&str; 3] = ["/opt/homebrew/bin/git", "/usr/local/bin/git", "/opt/local/bin/git"];

/// Whether the variable is ours: no choice of the person, and nothing to keep once the tools are there.
static HUSHED: AtomicBool = AtomicBool::new(false);

/// Keeps that window shut for all that this program starts. For the first lines of a program.
pub fn hush_tools() {
    let named = env::var_os(VARIABLE);
    // The core that this one takes the place of has set it too.
    let is_ours = named.as_ref().is_some_and(|named| named == FOLDER);
    HUSHED.store(is_ours, Ordering::Relaxed);
    if named.is_none() && !has_tools() {
        // SAFETY: a program calls it before it starts any thread, so nobody reads the environment meanwhile.
        unsafe { env::set_var(VARIABLE, FOLDER) };
        HUSHED.store(true, Ordering::Relaxed);
    }
}

/// The variable of [`hush_tools`], and what it is for a program that starts now: nothing once the tools are there. The
/// host may be older than this core, and then it has none to hand on.
pub fn hushed() -> Option<(&'static str, Option<&'static str>)> {
    HUSHED.load(Ordering::Relaxed).then(|| (VARIABLE, (!has_tools()).then_some(FOLDER)))
}

pub fn has_tools() -> bool {
    tools().is_some()
}

fn tools() -> Option<PathBuf> {
    let named = env::var_os(VARIABLE).filter(|_| !HUSHED.load(Ordering::Relaxed)).map(PathBuf::from);
    let usual = [CHOSEN, XCODE, FOLDER].map(PathBuf::from);
    named.into_iter().chain(usual).find(|folder| is_program(&folder.join("usr/bin/git")))
}

fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|about| about.is_file())
}

/// The program to start for `git`: never the one that would open the window. Where there is no other, it is one that
/// does not exist, which is what whoever starts it has words for.
pub fn git() -> PathBuf {
    let others = || places("git").chain(OTHERS.map(PathBuf::from)).filter(|path| is_program(path));
    chosen(locate("git"), tools(), others)
}

fn chosen<I: Iterator<Item = PathBuf>>(
    first: Option<PathBuf>,
    tools: Option<PathBuf>,
    others: impl FnOnce() -> I,
) -> PathBuf {
    let passes_on = |path: &PathBuf| path == Path::new(PASSES_ON);
    match (first.filter(|path| !passes_on(path)), tools) {
        (Some(own), _) => own,
        // What it would pass the call on to, without the process in between.
        (None, Some(tools)) => tools.join("usr/bin/git"),
        (None, None) => others().find(|path| !passes_on(path)).unwrap_or_else(|| Path::new(FOLDER).join("usr/bin/git")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_is_never_what_opens_a_window() {
        let path = |text: &str| Some(PathBuf::from(text));
        let git = |first: &str, tools: Option<PathBuf>, others: &[&str]| {
            chosen(path(first), tools, || others.iter().map(PathBuf::from)).to_string_lossy().into_owned()
        };
        let brew = "/opt/homebrew/bin/git";
        assert_eq!(git(brew, None, &[]), brew);
        assert_eq!(git(brew, path(XCODE), &[]), brew);
        assert_eq!(git(PASSES_ON, path(XCODE), &[brew]), format!("{XCODE}/usr/bin/git"));
        assert_eq!(git(PASSES_ON, None, &[PASSES_ON, brew]), brew);
        assert_eq!(git(PASSES_ON, None, &[PASSES_ON]), format!("{FOLDER}/usr/bin/git"));
    }
}
