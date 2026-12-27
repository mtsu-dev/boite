//! The surroundings a core starts in: those of the session of the person, whatever opened the window.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};
use tokio::process::Command;

/// Where the programs of agents are put, under the home of the person.
const OWN: [&str; 4] = [".local/bin", ".bun/bin", ".cargo/bin", ".npm-global/bin"];
const SHARED: [&str; 4] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
/// What an AppImage says of itself, which no program that an agent starts is in.
const IMAGE: [&str; 4] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD"];

/// A menu does not read what a terminal reads at its start: without this, no agent of the person is found.
pub fn give(command: &mut Command) {
    if let Some(path) = path(env::var_os("PATH"), env::home_dir().as_deref()) {
        command.env("PATH", path);
    }
    for name in IMAGE {
        command.env_remove(name);
    }
}

/// The order that was given, then the usual folders it lacks.
fn path(given: Option<OsString>, home: Option<&Path>) -> Option<OsString> {
    let mut folders: Vec<PathBuf> = given.iter().flat_map(env::split_paths).collect();
    let own = home.into_iter().flat_map(|home| OWN.map(|folder| home.join(folder)));
    for folder in own.chain(SHARED.map(PathBuf::from)) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    env::join_paths(folders).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_of_the_person_are_found_after_those_the_session_names() {
        let found = path(Some("/usr/bin:/bin:/home/one/.cargo/bin".into()), Some(Path::new("/home/one")));
        let wanted = "/usr/bin:/bin:/home/one/.cargo/bin:/home/one/.local/bin:/home/one/.bun/bin:\
            /home/one/.npm-global/bin:/opt/homebrew/bin:/usr/local/bin";
        assert_eq!(found, Some(wanted.into()));
    }

    #[test]
    fn a_core_does_not_say_it_is_in_an_image() {
        let mut command = Command::new("core");
        give(&mut command);
        let gone: Vec<_> = command.as_std().get_envs().filter(|(_, value)| value.is_none()).collect();
        assert_eq!(gone.len(), IMAGE.len());
    }
}
