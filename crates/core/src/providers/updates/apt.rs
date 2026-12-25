//! Agents of a package manager that lives in a folder of the person: apt, as Termux has it on a phone. The one of a
//! whole system wants an administrator, which the core is not.

use super::read::{Call, PATIENCE};
use crate::{
    App,
    error::{Result, refuse},
    providers::{find::real, newest::version_in},
    words,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::OwnedMutexGuard;

/// How long the list of what there is may take, over the line of a phone.
const LIST: Duration = Duration::from_secs(2 * 60);

/// The package that brought a program.
#[derive(Clone, Serialize, Deserialize)]
pub struct Package {
    prefix: PathBuf,
    name: String,
}

impl Package {
    pub fn of(program: &str) -> Option<Self> {
        let real = real(program);
        // The last folder is the root, where the system has its own.
        let mut above = real.ancestors().skip(1).filter(|folder| folder.parent().is_some());
        let prefix =
            above.find(|folder| folder.join("var/lib/dpkg/info").is_dir() && folder.join("bin/apt-get").is_file())?;
        let kept = prefix.join("var/lib/dpkg");
        let has = |list: &Path| {
            let lines = fs::read_to_string(list).unwrap_or_default();
            lines.lines().any(|line| line.trim() == program || Path::new(line.trim()) == real)
        };
        let of = |list: &Path| Some(Self { prefix: prefix.into(), name: list.file_stem()?.to_str()?.into() });
        if !host::can_write(&kept) {
            return None;
        }
        // It is most often called as its program is, and there are hundreds of others.
        let named = kept.join("info").join(real.file_name()?).with_added_extension("list");
        if has(&named) {
            return of(&named);
        }
        let all = fs::read_dir(kept.join("info")).ok()?.filter_map(|entry| Some(entry.ok()?.path()));
        all.filter(|path| path.extension().is_some_and(|end| end == "list"))
            .find(|path| has(path))
            .and_then(|path| of(&path))
    }

    fn call(&self, program: &str, args: &[&str]) -> Call {
        // Nobody is there to answer it, and what it says is read in English.
        let env = [("DEBIAN_FRONTEND", "noninteractive"), ("LC_ALL", "C")];
        Call {
            program: self.prefix.join("bin").join(program).to_string_lossy().into_owned(),
            args: args.iter().map(ToString::to_string).collect(),
            env: env.into_iter().map(|(name, value)| (name.into(), Some(value.into()))).collect(),
            label: format!("{program} {}", args.join(" ")),
        }
    }

    /// Waits for its turn: apt refuses to work twice at a time.
    pub async fn alone(&self, app: &App) -> OwnedMutexGuard<()> {
        app.providers.publishers.lock(self.prefix.to_string_lossy().into_owned()).await
    }

    /// What it would install, by a list that was read `since` then. `name` is that of the agent, and it is its turn.
    pub async fn latest(&self, app: &App, name: &str, since: Instant) -> Result<String> {
        let listed = app.providers.listed.lock().get(&self.prefix).copied();
        // Two agents of one check need the list only once.
        if listed.is_none_or(|listed| listed < since) {
            let said = self.call("apt-get", &["update"]).hear(app, name, LIST).await?;
            // It ends well when it reached nobody, and keeps the old list: that would read as nothing new.
            let failed = said.lines().find(|line| line.starts_with("E: ") || line.starts_with("W: Failed to fetch "));
            if let Some(why) = failed {
                refuse!("`apt-get update` could not read the package index: {}", words::start(why, 300));
            }
            app.providers.listed.lock().insert(self.prefix.clone(), Instant::now());
        }
        let said = self.call("apt-cache", &["policy", &self.name]).hear(app, name, PATIENCE).await?;
        let named = said.lines().find_map(|line| line.trim().strip_prefix("Candidate:")).map(str::trim);
        match named.filter(|named| *named != "(none)").and_then(|named| version_in(&published(named))) {
            Some(version) => Ok(version),
            None => refuse!("apt names no release of {} in {}", self.name, self.prefix.display()),
        }
    }

    /// Only this package, and never over a setting that somebody changed.
    pub fn upgrade(&self) -> Call {
        let keep = ["-o", "Dpkg::Options::=--force-confdef", "-o", "Dpkg::Options::=--force-confold"];
        self.call("apt-get", &[&["install", "--only-upgrade", "-y"], &keep[..], &[&*self.name]].concat())
    }
}

/// The version of a package as its publisher writes it: without the count of its packager before and after it, and with
/// `-` where Debian has `~` for what comes before a release.
fn published(version: &str) -> String {
    let version = version.split_once(':').map_or(version, |(_, version)| version);
    let version = version.rsplit_once('-').map_or(version, |(version, _)| version);
    version.replace('~', "-")
}

#[cfg(test)]
mod tests {
    use super::published;

    #[test]
    fn a_version_of_a_package_is_that_of_its_publisher() {
        let cases = [("1:0.166.0-2", "0.166.0"), ("0.166.0", "0.166.0"), ("2.0.0~beta.1-1", "2.0.0-beta.1")];
        for (version, expected) in cases {
            assert_eq!(published(version), expected);
        }
    }
}
