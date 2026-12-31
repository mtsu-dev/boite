//! The surroundings a core starts in: those of the session of the person, whatever opened the window.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
};
use tokio::process::Command;

/// Where the programs of agents are put, under the home of the person.
const OWN: [&str; 4] = [".local/bin", ".bun/bin", ".cargo/bin", ".npm-global/bin"];
const SHARED: [&str; 4] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
/// The same for what keeps versions of Node or packages, which only a terminal has on its path. Those that are there.
const KEPT: [&str; 7] = [
    ".volta/bin",
    "Library/Application Support/fnm/aliases/default/bin",
    ".local/share/fnm/aliases/default/bin",
    ".local/share/mise/shims",
    ".asdf/shims",
    "Library/pnpm",
    ".local/share/pnpm",
];
const PORTS: &str = "/opt/local/bin";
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
    let versions = home.into_iter().flat_map(kept);
    let ports = Path::new(PORTS).is_dir().then(|| PORTS.into());
    for folder in own.chain(versions).chain(SHARED.map(PathBuf::from)).chain(ports) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    env::join_paths(folders).ok()
}

/// The folders of `KEPT` under this home. nvm has none for the version in use, so its newest one stands for it.
fn kept(home: &Path) -> Vec<PathBuf> {
    let numbers = |name: &OsStr| -> Option<Vec<u32>> {
        name.to_str()?.strip_prefix('v')?.split('.').map(|part| part.parse().ok()).collect()
    };
    let versions = fs::read_dir(home.join(".nvm/versions/node")).into_iter().flatten().flatten();
    let newest = versions.max_by_key(|version| numbers(&version.file_name())).map(|version| version.path().join("bin"));
    KEPT.map(|folder| home.join(folder)).into_iter().chain(newest).filter(|folder| folder.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_of_the_person_are_found_after_those_the_session_names() {
        let found = path(Some("/usr/bin:/bin:/home/one/.cargo/bin".into()), Some(Path::new("/home/one")));
        let wanted = "/usr/bin:/bin:/home/one/.cargo/bin:/home/one/.local/bin:/home/one/.bun/bin:\
            /home/one/.npm-global/bin:/opt/homebrew/bin:/usr/local/bin";
        assert!(found.unwrap().into_string().unwrap().starts_with(wanted));
    }

    #[test]
    fn what_a_keeper_of_versions_installed_is_found() {
        let home = env::temp_dir().join(format!("boite-app-versions-{}", std::process::id()));
        for folder in [".volta/bin", ".nvm/versions/node/v9.11.2/bin", ".nvm/versions/node/v22.4.0/bin"] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        let wanted = [".volta/bin", ".nvm/versions/node/v22.4.0/bin"].map(|folder| home.join(folder));
        let (found, all) = (kept(&home), path(None, Some(&home)).unwrap());
        fs::remove_dir_all(&home).unwrap();
        assert_eq!(found, wanted);
        let all: Vec<_> = env::split_paths(&all).collect();
        assert!(wanted.iter().all(|folder| all.contains(folder)), "{all:?}");
    }

    #[test]
    fn a_core_does_not_say_it_is_in_an_image() {
        let mut command = Command::new("core");
        give(&mut command);
        let gone: Vec<_> = command.as_std().get_envs().filter(|(_, value)| value.is_none()).collect();
        assert_eq!(gone.len(), IMAGE.len());
    }
}
