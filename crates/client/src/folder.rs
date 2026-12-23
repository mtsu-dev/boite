//! Where a core keeps what it knows, for whoever has to find it.

use anyhow::{Context, Result};
use std::{
    env,
    path::{Path, PathBuf},
};

/// The folder that was `given`, or `BOITE_DATA_DIR`, or the one of every day. `dev` is for the Boite beside that one.
pub fn data(given: Option<&Path>, dev: bool) -> Result<PathBuf> {
    let named = env::var_os("BOITE_DATA_DIR").map(PathBuf::from);
    if let Some(folder) = given.map(Path::to_path_buf).or(named).filter(|folder| !folder.as_os_str().is_empty()) {
        return Ok(folder);
    }
    let home = env::home_dir().context("this user has no home folder: set BOITE_DATA_DIR")?;
    let shared = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    // A program under work never opens the folder of every day.
    let name = if cfg!(debug_assertions) { "boite3" } else { "boite2" };
    let name = if dev { format!("{name}-dev") } else { name.into() };
    Ok(match env::consts::OS {
        "windows" => env::var_os("LOCALAPPDATA").map_or_else(|| home.join("AppData/Local"), PathBuf::from).join(name),
        "macos" => home.join("Library/Application Support").join(name),
        _ => chosen(&home.join(".local/share"), shared.as_deref(), &name),
    })
}

/// The one that `XDG_DATA_HOME` asks for, unless conversations are only where Boite had them before it heard of that.
fn chosen(usual: &Path, shared: Option<&Path>, name: &str) -> PathBuf {
    let has = |folder: &Path| ["journal.db", "boite.db"].iter().any(|journal| folder.join(journal).exists());
    let usual = usual.join(name);
    let shared = shared.filter(|shared| shared.is_absolute()).map(|shared| shared.join(name));
    shared.filter(|shared| has(shared) || !has(&usual)).unwrap_or(usual)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn conversations_stay_where_they_were() {
        let root = env::temp_dir().join(format!("boite-folder-{}", std::process::id()));
        let (usual, shared) = (root.join("usual"), root.join("shared"));
        let of = |shared| chosen(&usual, shared, "boite2");
        assert_eq!(of(None), usual.join("boite2"));
        assert_eq!(of(Some(Path::new("not/absolute"))), usual.join("boite2"));
        assert_eq!(of(Some(&shared)), shared.join("boite2"));
        for (folder, expected) in [(&usual, &usual), (&shared, &shared)] {
            fs::create_dir_all(folder.join("boite2")).unwrap();
            fs::write(folder.join("boite2/journal.db"), "").unwrap();
            assert_eq!(of(Some(&shared)), expected.join("boite2"));
        }
        fs::remove_dir_all(root).unwrap();
    }
}
