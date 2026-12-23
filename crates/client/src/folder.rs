use anyhow::{Context, Result, bail};
use std::{
    env,
    path::{Path, PathBuf},
};

/// The data folder of the core of this machine: the one that is `asked` for, that of `BOITE_DATA_DIR`, or the one that
/// Boite has always had, by the name of its `channel`.
pub fn data_dir(asked: Option<&str>, channel: &str) -> Result<PathBuf> {
    let named = asked.map(Into::into).or_else(|| env::var_os("BOITE_DATA_DIR"));
    if let Some(folder) = named.filter(|folder| !folder.is_empty()) {
        return Ok(folder.into());
    }
    let home = env::home_dir().context("this user has no home folder: set BOITE_DATA_DIR")?;
    let folder = usual(&home, env::consts::OS, channel, |name| env::var_os(name).map(PathBuf::from));
    // Whoever builds Boite lives in one, and a build of theirs has to stay out of it.
    if cfg!(debug_assertions) {
        bail!(
            "this is a debug build, and {} is where a real Boite keeps everything. \
             Name another folder with --data-dir <folder> or BOITE_DATA_DIR.",
            folder.display()
        );
    }
    Ok(folder)
}

fn usual(home: &Path, system: &str, channel: &str, named: impl Fn(&str) -> Option<PathBuf>) -> PathBuf {
    let name = if channel == "dev" { "boite2-dev" } else { "boite2" };
    match system {
        "windows" => named("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData/Local")).join(name),
        "macos" => home.join("Library/Application Support").join(name),
        _ => {
            let old = home.join(".local/share").join(name);
            let Some(new) = named("XDG_DATA_HOME").filter(|folder| folder.is_absolute()) else { return old };
            // Boite did not always look at that variable, and what it kept until then stays where it is.
            let (new, is_used) = (new.join(name), |folder: &Path| folder.join("journal.db").exists());
            if is_used(&old) && !is_used(&new) { old } else { new }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn it_is_the_folder_that_boite_has_always_had() {
        let base = env::temp_dir().join(format!("boite-usual-{}", std::process::id()));
        let (home, share) = (base.join("home"), base.join("share"));
        let given = |name: &str| (name == "XDG_DATA_HOME").then(|| share.clone());
        let old = home.join(".local/share/boite2");
        assert_eq!(usual(&home, "linux", "stable", |_| None), old);
        assert_eq!(usual(&home, "linux", "stable", |_| Some("here".into())), old, "nobody knows where that is");
        assert_eq!(usual(&home, "linux", "stable", given), share.join("boite2"));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("journal.db"), "").unwrap();
        assert_eq!(usual(&home, "linux", "stable", given), old, "its journal is there");
        assert_eq!(usual(&home, "linux", "dev", given), share.join("boite2-dev"));
        assert_eq!(usual(&home, "macos", "stable", given), home.join("Library/Application Support/boite2"));
        assert_eq!(usual(&home, "windows", "stable", |_| None), home.join("AppData/Local/boite2"));
        fs::remove_dir_all(&base).unwrap();
    }
}
