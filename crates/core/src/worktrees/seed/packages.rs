//! The packages of a seed. Another folder of the project has them already, and no package manager runs for it.

use crate::{
    error::{Error, Result, refuse},
    files,
    git::{Git, behind, records},
    worktrees::{CHECKOUT, listed, removal},
};
use host::task::spawn_blocking;
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, SystemTime},
};

/// The lockfiles that can be read here.
const LOCKS: [&str; 3] = ["bun.lock", "package-lock.json", "pnpm-lock.yaml"];
const FOLDER: &str = "node_modules";
/// What package managers have there under a hidden name. Tools put what they build under others, and that stays out:
/// packages with one that is not known are not taken at all.
const HIDDEN: [&str; 7] = [
    ".bin",
    ".bun",
    ".pnpm",
    ".modules.yaml",
    ".package-lock.json",
    ".package-map.json",
    ".pnpm-workspace-state-v1.json",
];
const BUILT: [&str; 2] = [".cache", ".vite"];
/// Packages that changed since are still being installed, for all one knows.
const SETTLED: Duration = Duration::from_secs(60);

/// A lockfile of the seed, and the folders whose packages it names.
struct Lock {
    name: String,
    /// What git calls its content.
    content: String,
    homes: Vec<PathBuf>,
}

/// Copies the packages that the lockfiles of a seed ask for from a folder of the project that has just these. Gives the
/// folders they are in, and the lockfiles.
pub(super) async fn bring(project: &str, at: &Git, seed: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let (mut folders, mut names) = (vec![], vec![]);
    let locks = locks(&at.run(["ls-files", "--stage", "-z"]).await?);
    if locks.is_empty() {
        return Ok((folders, names));
    }
    let all = listed::read(project).await?;
    let owners: Vec<_> = all.iter().map(|one| &one.path).filter(|path| !removal::is_aside(path)).collect();
    for lock in locks {
        for owner in &owners {
            if let Some(brought) = take(at, &lock, Path::new(owner), seed).await? {
                folders.extend(brought);
                names.push(lock.name);
                break;
            }
        }
    }
    Ok((folders, names))
}

/// Whether git would show nothing of these folders.
pub(super) async fn are_ignored(at: &Git, folders: &[String]) -> Result<bool> {
    let shown = ["ls-files", "--others", "--exclude-standard", "--directory", "--no-empty-directory", "--"];
    let shown = shown.into_iter().chain(folders.iter().map(String::as_str));
    Ok(folders.is_empty() || at.run(shown).await?.is_empty())
}

fn locks(staged: &[u8]) -> Vec<Lock> {
    let mut locks: BTreeMap<PathBuf, Vec<Lock>> = BTreeMap::new();
    let mut homes = vec![];
    for record in records(staged).map(String::from_utf8_lossy) {
        let Some((about, name)) = record.split_once('\t') else { continue };
        let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
        let content = about.split(' ').nth(1).unwrap_or_default();
        // A link is no lockfile.
        if !about.starts_with("100") || folder.split('/').any(|part| part == FOLDER) {
            continue;
        }
        if LOCKS.contains(&file) {
            let lock = Lock { name: name.into(), content: content.into(), homes: vec![] };
            locks.entry(folder.into()).or_default().push(lock);
        } else if file == "package.json" {
            homes.push(PathBuf::from(folder));
        }
    }
    // Two in one folder do not say which of them counts.
    for home in homes {
        let scope = home.ancestors().find(|above| locks.contains_key(*above)).map(Path::to_path_buf);
        if let Some([lock]) = scope.and_then(|scope| locks.get_mut(&scope)).map(Vec::as_mut_slice) {
            lock.homes.push(home);
        }
    }
    locks.into_values().flatten().filter(|lock| !lock.homes.is_empty()).collect()
}

/// Copies them from one folder, or leaves the seed as it was.
async fn take(at: &Git, lock: &Lock, owner: &Path, seed: &Path) -> Result<Option<Vec<String>>> {
    let has = |home: &&PathBuf| is_folder(&owner.join(home).join(FOLDER));
    let homes: Vec<_> = lock.homes.iter().filter(has).cloned().collect();
    if homes.is_empty() || !is_locked(lock, owner).await? || !is_whole(lock, owner).await? {
        return Ok(None);
    }
    let copied = async {
        for home in &homes {
            copy(&owner.join(home).join(FOLDER), &seed.join(home).join(FOLDER)).await?;
        }
        let folders: Vec<_> = homes.iter().map(|home| home.join(FOLDER).to_string_lossy().into_owned()).collect();
        // Somebody can have installed others meanwhile.
        let is_right =
            is_locked(lock, owner).await? && is_whole(lock, seed).await? && are_ignored(at, &folders).await?;
        Ok::<_, Error>(is_right.then_some(folders))
    };
    if let Ok(Some(folders)) = copied.await {
        return Ok(Some(folders));
    }
    let seed = seed.to_path_buf();
    spawn_blocking(move || homes.iter().try_for_each(|home| host::remove_folder(&seed.join(home).join(FOLDER))))
        .await??;
    Ok(None)
}

fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|found| found.is_dir())
}

/// Whether the lockfile there has the same content, as git counts it.
async fn is_locked(lock: &Lock, owner: &Path) -> Result<bool> {
    if !owner.join(&lock.name).symlink_metadata().is_ok_and(|found| found.is_file()) {
        return Ok(false);
    }
    let git = Git::at(owner).unfiltered().await?.0;
    Ok(git.ask(["hash-object", "--", &lock.name]).await?.is_some_and(|content| content == lock.content))
}

async fn copy(from: &Path, to: &Path) -> Result<()> {
    let written = fs::metadata(from)?.modified()?;
    if written > SystemTime::now() - SETTLED {
        refuse!("{} changed a moment ago", from.display());
    }
    let mut command = behind("cp");
    command.args(["--archive", "--reflink=always", "--target-directory"]).arg(to).arg("--");
    let mut is_empty = true;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if BUILT.iter().any(|built| name.starts_with(built)) {
            continue;
        }
        if name.starts_with('.') && !HIDDEN.contains(&&*name) {
            refuse!("{} is not of a package manager", entry.path().display());
        }
        command.arg(entry.path());
        is_empty = false;
    }
    fs::create_dir(to)?;
    if !is_empty && !host::run(command, &[], CHECKOUT).await?.status.success() {
        refuse!("{} cannot be copied", from.display());
    }
    Ok(File::open(to)?.set_modified(written)?)
}

/// Whether all packages are there that the project asks for and that they ask for themselves, each in a version that
/// the lockfile names.
async fn is_whole(lock: &Lock, folder: &Path) -> Result<bool> {
    let top = host::real(folder.join(&lock.name).parent().unwrap_or(folder))?;
    let homes: Vec<_> = lock.homes.iter().map(|home| files::plain(&folder.join(home))).collect();
    let lock = folder.join(&lock.name);
    spawn_blocking(move || {
        let Some(known) = named(&lock, &fs::read_to_string(&lock)?) else { return Ok(false) };
        // One that lacks a folder of the commit has not all of them.
        let Ok(homes) = homes.iter().map(host::real).collect::<std::io::Result<BTreeSet<_>>>() else {
            return Ok(false);
        };
        // A folder that is a link leads to packages of somebody else.
        Ok(homes.iter().all(|home| home.starts_with(&top)) && lacks_none(&top, homes, &known))
    })
    .await?
}

/// Every package that a lockfile names, with its version.
fn named(lock: &Path, text: &str) -> Option<HashSet<String>> {
    static BUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^\s+"[^"]+": \["([^"]+)""#).expect("it is one"));
    static PNPM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^  '?/?((?:@[^/\s']+/)?[^@\s']+@[^:'(\s]+)").expect("it is one"));
    let all = |pattern: &Regex| pattern.captures_iter(text).map(|found| found[1].to_string()).collect();
    match lock.file_name()?.to_str()? {
        "bun.lock" => Some(all(&BUN)),
        "pnpm-lock.yaml" => Some(all(&PNPM)),
        _ => {
            let lock: Value = serde_json::from_str(text).ok()?;
            let name = |(place, about): (&String, &Value)| {
                let (_, name) = place.rsplit_once("node_modules/")?;
                Some(format!("{}@{}", about["name"].as_str().unwrap_or(name), about["version"].as_str()?))
            };
            Some(lock["packages"].as_object()?.iter().filter_map(name).collect())
        }
    }
}

fn lacks_none(top: &Path, homes: BTreeSet<PathBuf>, known: &HashSet<String>) -> bool {
    let read = |folder: &Path| serde_json::from_slice::<Value>(&fs::read(folder.join("package.json")).ok()?).ok();
    let mut seen: HashSet<_> = homes.iter().cloned().collect();
    let mut left: Vec<_> = homes.iter().cloned().collect();
    while let Some(folder) = left.pop() {
        let Some(own) = read(&folder) else { return false };
        let asked = |kind: &str| own[kind].as_object().into_iter().flat_map(|all| all.keys());
        let more = homes.contains(&folder).then(|| asked("devDependencies"));
        for name in asked("dependencies").chain(more.into_iter().flatten()) {
            // One that is not for this system is not there.
            if own["optionalDependencies"].get(name).is_some() {
                continue;
            }
            let Some(there) = found(top, &folder, name) else { return false };
            if !seen.insert(there.clone()) {
                continue;
            }
            let is_package = there.strip_prefix(top).is_ok_and(|inside| inside.iter().any(|part| part == FOLDER));
            if is_package {
                let Some(about) = read(&there) else { return false };
                let [name, version] = ["name", "version"].map(|key| about[key].as_str().unwrap_or_default());
                if !known.contains(&format!("{name}@{version}")) {
                    return false;
                }
            }
            left.push(there);
        }
    }
    true
}

/// Where a package really is that is asked for in a folder: in the nearest one above that has it, and never outside.
fn found(top: &Path, folder: &Path, name: &str) -> Option<PathBuf> {
    let above = folder.ancestors().take_while(|above| above.starts_with(top));
    let mut places = above.filter(|above| !above.ends_with(FOLDER)).map(|above| above.join(FOLDER).join(name));
    let there = host::real(places.find(|place| place.symlink_metadata().is_ok())?).ok()?;
    (there != top && there.starts_with(top)).then_some(there)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lockfile_names_its_packages_with_their_versions() {
        let bun = r#"{
  "workspaces": { "": { "dependencies": { "left": "1" } } },
  "packages": {
    "@up/right": ["@up/right@2.0.0", "", { "dependencies": { "left": "^1" } }, "sha512-a=="],
    "left": ["left@1.0.0", "", {}, "sha512-b=="],
  }
}"#;
        let pnpm = "packages:\n\n  '@up/right@2.0.0':\n    resolution: {integrity: a}\n\n  left@1.0.0:\n\nsnapshots:\n\n  '@up/right@2.0.0(left@1.0.0)':\n    dependencies:\n      left: 1.0.0\n";
        let npm = r#"{ "packages": { "": {}, "node_modules/left": { "version": "1.0.0" },
            "node_modules/left/node_modules/@up/right": { "version": "2.0.0" } } }"#;
        for (file, text) in [("bun.lock", bun), ("pnpm-lock.yaml", pnpm), ("package-lock.json", npm)] {
            let named = named(Path::new(file), text).unwrap();
            assert_eq!(named, ["@up/right@2.0.0", "left@1.0.0"].map(String::from).into(), "{file}");
        }
    }

    #[tokio::test]
    async fn a_folder_that_lacks_one_of_the_commit_has_not_all_packages() {
        let base = std::env::temp_dir().join(format!("boite-packages-{}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("package.json"), "{}").unwrap();
        fs::write(base.join("package-lock.json"), r#"{ "packages": {} }"#).unwrap();
        let mut lock = Lock { name: "package-lock.json".into(), content: String::new(), homes: vec!["".into()] };
        assert!(is_whole(&lock, &base).await.unwrap());
        lock.homes.push("apps/web".into());
        assert!(!is_whole(&lock, &base).await.unwrap());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn each_folder_belongs_to_the_nearest_lockfile_and_two_beside_one_another_count_for_none() {
        let staged = [
            "bun.lock",
            "package.json",
            "apps/web/package.json",
            "tool/package-lock.json",
            "tool/package.json",
            "odd/bun.lock",
            "odd/pnpm-lock.yaml",
            "odd/package.json",
            "node_modules/left/package.json",
        ];
        let staged: String = staged.iter().map(|name| format!("100644 abc 0\t{name}\0")).collect();
        let locks = locks(staged.as_bytes());
        let found: Vec<_> = locks
            .iter()
            .map(|lock| (&*lock.name, lock.homes.iter().map(|home| home.to_str().unwrap()).collect::<Vec<_>>()))
            .collect();
        assert_eq!(found, [("bun.lock", vec!["", "apps/web"]), ("tool/package-lock.json", vec!["tool"])]);
    }
}
