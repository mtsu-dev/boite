//! What the models of an account were read from: the file of its provider, the program that listed them, and the
//! configuration where a person adds some. A program replaced in its place and a file edited in a terminal give another list, and nobody says so.

use super::{
    Provider,
    find::{behind, wrapped},
};
use crate::{
    accounts::{linked, share},
    token,
};
use api::accounts::Account;
use percent_encoding::percent_decode_str;
use sha2::{Digest, Sha256};
use std::{
    env,
    path::{Path, PathBuf},
};

/// The variable that says where pi keeps what it knows.
const PI: &str = "PI_CODING_AGENT_DIR";

/// What all of it is now. No file is read: each stands for where it leads, its size and its dates.
pub fn origin(provider: &Provider, account: &Account) -> String {
    let files: Vec<_> = programs(provider, account).into_iter().chain(sources(provider, account)).collect();
    let as_they_are = files.iter().map(|file| (file, host::real(file).ok(), host::stamp(file)));
    token::hex(Sha256::digest(format!("{} {:?}", provider.text, as_they_are.collect::<Vec<_>>())))
}

fn programs(provider: &Provider, account: &Account) -> Vec<PathBuf> {
    if linked::is_it(account) {
        return provider.linked.iter().map(PathBuf::from).collect();
    }
    let Ok(program) = provider.installed() else { return vec![] };
    let copies = wrapped(&program.path).into_iter().chain([program.path.clone()]);
    let mut files: Vec<PathBuf> = copies.flat_map(|copy| [behind(&copy).into(), copy.into()]).collect();
    files.extend(program.script.as_ref().map(PathBuf::from));
    // Such a script stays as it was when what it starts beside it is replaced.
    let is_script = |file: &Path| {
        file.extension().is_some_and(|end| ["cmd", "bat", "ps1"].iter().any(|script| end.eq_ignore_ascii_case(script)))
    };
    let beside: Vec<_> = files.iter().filter(|file| is_script(file)).filter_map(|file| file.parent()).collect();
    let beside: Vec<PathBuf> = beside.into_iter().map(Into::into).collect();
    files.extend(beside);
    files
}

/// The files that its descriptor names. Of one that an account of its own shares with the person, theirs counts too:
/// the account only gets it when its agent starts.
fn sources(provider: &Provider, account: &Account) -> Vec<PathBuf> {
    let folder = account.isolation_dir.as_deref();
    let mut files = vec![];
    let mut add = |variable: &str, path: &str| {
        let own = folder.and_then(|folder| share::own(provider, Path::new(folder), variable));
        let is_shared = |path: &str| {
            let shared = provider.shared.iter().filter(|shared| shared.variable == variable);
            shared.flat_map(|shared| &shared.paths).any(|shared| Path::new(path).starts_with(shared))
        };
        let person = share::home(provider, variable).filter(|_| own.is_none() || is_shared(path));
        let is_of_pi = variable == PI;
        let homes = own.into_iter().chain(person).map(|home| if is_of_pi { read_by_pi(home) } else { home });
        files.extend(homes.map(|home| home.join(path)));
    };
    for source in &provider.model_sources {
        if let Some(variable) = &source.variable {
            add(variable, &source.path);
        }
    }
    // Every pi reads it, whatever its descriptor says.
    if provider.profile.isolation.contains_key(PI) {
        add(PI, "models.json");
    }
    let home = env::home_dir();
    let at_home = provider.model_sources.iter().filter(|source| source.variable.is_none());
    files.extend(at_home.filter_map(|source| Some(home.as_ref()?.join(source.path.strip_prefix("~/")?))));
    // One that follows the folder the agent works in is nobody's in particular.
    files.retain(|file| file.is_absolute());
    files
}

/// Pi takes a home written as `~` and an address of a file, which mean nothing to the system.
pub(super) fn read_by_pi(folder: PathBuf) -> PathBuf {
    let Some(text) = folder.to_str() else { return folder };
    if let Some(path) = text.strip_prefix("file://") {
        let path = percent_decode_str(path).decode_utf8_lossy();
        // `/C:/pi` is on a drive.
        let on_a_drive = path.strip_prefix('/').filter(|path| cfg!(windows) && path.get(1..2) == Some(":"));
        return on_a_drive.unwrap_or(&path).into();
    }
    let inside = text.strip_prefix('~').filter(|inside| inside.is_empty() || inside.starts_with('/'));
    let home = inside.and_then(|inside| Some(env::home_dir()?.join(inside.trim_start_matches('/'))));
    home.unwrap_or(folder)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_pi_is_where_pi_reads_it() {
        let home = env::home_dir().unwrap();
        for (written, read) in [
            ("~/external", home.join("external")),
            ("~", home.clone()),
            ("file:///srv/pi", "/srv/pi".into()),
            ("file:///srv/my%20pi", "/srv/my pi".into()),
            ("/srv/pi", "/srv/pi".into()),
            ("~other/pi", "~other/pi".into()),
            // It follows the folder that pi starts in.
            ("relative/agent", "relative/agent".into()),
        ] {
            assert_eq!(read_by_pi(written.into()), read);
        }
    }
}
