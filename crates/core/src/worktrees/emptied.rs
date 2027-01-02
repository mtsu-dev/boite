//! What is in a worktree besides its commit, and how it is emptied.

use super::{CHECKOUT, make::random, removal::SAVED, seed};
use crate::{
    error::{Result, refuse},
    files,
    git::{Git, records},
};
use host::task::spawn_blocking;
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Empties a worktree that was moved aside down to what ties it to the repository, if git has all that is in it.
pub(super) async fn clear(git: &Git, path: &str, aside: &str, ignored: bool, began: bool) -> Result<()> {
    let folder = PathBuf::from(aside);
    // Its disk says what time it is, for the times of its files.
    let mark = folder.with_file_name("since");
    fs::write(&mark, "")?;
    let since = written(&fs::symlink_metadata(&mark)?);
    fs::remove_file(&mark)?;
    let left = Leftovers::of(git).await?;
    let changes = if began { left.changed.iter().any(|(state, _)| state != " D") } else { !left.changed.is_empty() };
    if changes || !left.untracked.is_empty() || !ignored && !left.ignored.is_empty() {
        refuse!("{path} has files that are not committed");
    }
    let staged = staged(git, &folder).await?;
    if let Some(hidden) = staged.hidden.first() {
        let hidden = String::from_utf8_lossy(hidden);
        refuse!("git status does not look at the tracked file {hidden} (assume-unchanged or skip-worktree)");
    }
    if let Some(last) = lost(git, &folder).await? {
        refuse!("the repository no longer has {last}: this may be its last copy");
    }
    let tracked = git.run(["ls-files", "-z"]).await?;
    let fuller = fuller(git, &folder, &tracked).await?;
    let tracked: Vec<_> = records(&tracked).map(|name| String::from_utf8_lossy(name).into_owned()).collect();
    has_no_seed(aside).await?;
    spawn_blocking(move || {
        if let Some(found) = repository_among(&folder, &left.ignored, &staged)? {
            let found = found.strip_prefix(&folder).unwrap_or(&found).display();
            refuse!("what git ignores in it holds a git repository ({found})");
        }
        for name in &left.ignored {
            // Files of another person of this computer, for one: only they can take them away.
            if let Err(error) = drop_all(&folder.join(name)) {
                refuse!("{} cannot be erased: {error}", name.display());
            }
        }
        for name in &tracked {
            drop_one(&folder, name, since, fuller.contains(name))?;
        }
        sweep(&folder)
    })
    .await?
}

/// When a file was last written, or took the place of another.
#[cfg(unix)]
fn written(found: &Metadata) -> SystemTime {
    use std::{os::unix::fs::MetadataExt, time::Duration};
    let placed = Duration::new(found.ctime().max(0) as u64, found.ctime_nsec().clamp(0, 999_999_999) as u32);
    found.modified().unwrap_or(SystemTime::UNIX_EPOCH).max(SystemTime::UNIX_EPOCH + placed)
}

#[cfg(not(unix))]
fn written(found: &Metadata) -> SystemTime {
    found.modified().unwrap_or(SystemTime::UNIX_EPOCH)
}

/// The files that a filter of the repository takes something from on their way into git, the output of a notebook for
/// one. Git calls them unchanged, and does not give that back.
async fn fuller(git: &Git, folder: &Path, tracked: &[u8]) -> Result<HashSet<String>> {
    let mut fuller = HashSet::new();
    if !git.clone().unfiltered().await?.1 {
        return Ok(fuller);
    }
    let filters = git.feed(["check-attr", "-z", "--stdin", "filter"], tracked).await?;
    let filters: Vec<_> = records(&filters).map(String::from_utf8_lossy).collect();
    for [name, _, filter] in filters.as_chunks().0 {
        // The large files of LFS stay in a store of their own.
        if ["unspecified", "unset", "set", "lfs"].contains(&&**filter) {
            continue;
        }
        let file = folder.join(&**name);
        if !fs::symlink_metadata(&file).is_ok_and(|found| found.is_file()) {
            continue;
        }
        let given = git.run(["cat-file", "--filters", &format!(":0:{name}")]).await?;
        if fs::read(&file)? != given {
            fuller.insert(name.to_string());
        }
    }
    Ok(fuller)
}

/// A file that git has goes. One that was written since git looked, or is `fuller` than what git has, is set aside, or
/// the worktree stays for it.
fn drop_one(folder: &Path, name: &str, since: SystemTime, fuller: bool) -> Result<()> {
    let file = folder.join(name);
    let Ok(found) = fs::symlink_metadata(&file) else { return Ok(()) };
    if found.is_dir() {
        return Ok(());
    }
    let is_late = written(&found) >= since;
    if fuller || is_late { save(folder, &file, is_late) } else { Ok(fs::remove_file(&file)?) }
}

/// Sets a file aside. It cannot leave a copy of a seed, which is a disk of its own, but for its bytes: whoever wrote in
/// it since goes on in the old one, so that one stays, and the worktree comes back.
fn save(folder: &Path, file: &Path, is_late: bool) -> Result<()> {
    if holds_nothing(&fs::symlink_metadata(file)?) {
        return Ok(fs::remove_file(file)?);
    }
    let own = folder.with_file_name(SAVED);
    let to = own.join(file.strip_prefix(folder)?);
    fs::create_dir_all(to.parent().unwrap_or(&to))?;
    let saved = match fs::rename(file, &to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices && !is_late => {
            fs::copy(file, &to).and_then(|_| fs::remove_file(file))
        }
        moved => moved,
    };
    if saved.is_err() {
        // A folder with something in it stays.
        let _ = to.ancestors().skip(1).take_while(|one| one.starts_with(&own)).try_for_each(fs::remove_dir);
    }
    Ok(saved?)
}

/// Whether it is there only for programs to talk through.
#[cfg(unix)]
fn holds_nothing(found: &Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    found.file_type().is_fifo() || found.file_type().is_socket()
}

#[cfg(not(unix))]
fn holds_nothing(_found: &Metadata) -> bool {
    false
}

/// Removes the folders that are empty by now. What is still in one came late.
fn sweep(folder: &Path) -> Result<()> {
    fn empty(root: &Path, folder: &Path) -> Result<()> {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                empty(root, &entry.path())?;
                fs::remove_dir(entry.path())?;
            } else if folder != root || entry.file_name() != ".git" {
                save(root, &entry.path(), true)?;
            }
        }
        Ok(())
    }
    empty(folder, folder)
}

fn drop_all(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        // A link goes, and never what it leads to.
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(_) => Ok(()),
    }
}

/// Whether `folder` is a git repository (`.git` entry, or when `bare` is true, a bare repository with `HEAD`,
/// `objects/`, and `refs/`). Never follows symbolic links.
pub(super) fn is_repository(folder: &Path, bare: bool) -> bool {
    if fs::symlink_metadata(folder.join(".git")).is_ok() {
        return true;
    }
    bare && fs::symlink_metadata(folder.join("HEAD")).is_ok_and(|found| found.is_file())
        && fs::symlink_metadata(folder.join("objects")).is_ok_and(|found| found.is_dir())
        && fs::symlink_metadata(folder.join("refs")).is_ok_and(|found| found.is_dir())
}

/// Another repository in what git ignores or leaves untracked, or around it: git can name the files of a bare one one by
/// one, as `mirror.git/HEAD`. That is somebody's work.
pub(super) fn repository_among<'a>(
    root: &Path,
    names: impl IntoIterator<Item = &'a PathBuf>,
    staged: &Staged,
) -> Result<Option<PathBuf>> {
    let mut known = HashSet::new();
    for name in names {
        let name = files::plain(name);
        for dir in name.ancestors().skip(1).take_while(|dir| !dir.as_os_str().is_empty()) {
            if !known.insert(dir.to_path_buf()) {
                break;
            }
            let path = files::plain(&root.join(dir));
            if is_repository(&path, !staged.tracks_bare(dir)) {
                return Ok(Some(path));
            }
        }
        if let Some(found) = repository_in(&files::plain(&root.join(name)))? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Takes the seed away of a worktree that was a project as well: git takes it for a repository, and nobody made it.
pub(super) async fn has_no_seed(folder: &str) -> Result<()> {
    let root = Path::new(folder).join(".boite/worktrees");
    Ok(spawn_blocking(move || seed::fell(&root)).await?)
}

/// It looks at all there is, as the removal that follows does.
pub(super) fn repository_in(folder: &Path) -> Result<Option<PathBuf>> {
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if !fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir()) {
            continue;
        }
        if is_repository(&folder, true) {
            return Ok(Some(folder));
        }
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => refuse!("cannot check {} for another repository: {error}", folder.display()),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => refuse!("cannot check {} for another repository: {error}", folder.display()),
            };
            if is_git_marker(&entry.file_name()) {
                return Ok(Some(folder));
            }
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => refuse!("cannot check {} for another repository: {error}", entry.path().display()),
            };
            if kind.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    Ok(None)
}

/// Tracked folders, tracked files, gitlinks (mode `160000`) and marks read from the index.
pub(super) struct Staged {
    pub dirs: std::collections::BTreeSet<PathBuf>,
    pub files: HashSet<PathBuf>,
    pub gitlinks: Vec<PathBuf>,
    /// The files that git was told not to look at: a change in one shows nowhere.
    pub hidden: Vec<Vec<u8>>,
}

impl Staged {
    /// Whether `dir` already tracks `HEAD`, `objects/...`, and `refs/...` in the outer index (for example, a
    /// committed bare-repository test fixture).
    pub fn tracks_bare(&self, dir: &Path) -> bool {
        self.files.contains(&dir.join("HEAD"))
            && self.dirs.contains(&dir.join("objects"))
            && self.dirs.contains(&dir.join("refs"))
    }
}

pub(super) async fn staged(git: &Git, folder: &Path) -> Result<Staged> {
    let output = git.run(["ls-files", "-v", "--stage", "-z"]).await?;
    let (mut dirs, mut files, mut gitlinks) = (std::collections::BTreeSet::new(), HashSet::new(), Vec::new());
    let mut hidden = vec![];
    for record in records(&output) {
        // A letter for its marks, then its mode.
        let (mark, Some(record)) = (record[0], record.get(2..)) else { continue };
        let Some(tab) = record.iter().position(|byte| *byte == b'\t') else { continue };
        let name = &record[tab + 1..];
        if mark.is_ascii_lowercase() || mark == b'S' && is_there(folder, name) {
            hidden.push(name.to_vec());
        }
        let path = files::plain(&path_from_bytes(name));
        let mut parent = path.parent();
        while let Some(dir) = parent.filter(|dir| !dir.as_os_str().is_empty()) {
            if !dirs.insert(dir.to_path_buf()) {
                break;
            }
            parent = dir.parent();
        }
        if record.starts_with(b"160000 ") {
            gitlinks.push(path);
        } else {
            files.insert(path);
        }
    }
    Ok(Staged { dirs, files, gitlinks, hidden })
}

fn is_git_marker(name: &OsStr) -> bool {
    name == ".git" || cfg!(any(windows, target_os = "macos")) && name.eq_ignore_ascii_case(".git")
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// What a worktree has that its commit has not.
#[derive(Default)]
pub(super) struct Leftovers {
    /// The two letters of git, and the file.
    pub changed: Vec<(String, PathBuf)>,
    pub untracked: Vec<PathBuf>,
    pub ignored: Vec<PathBuf>,
}

impl Leftovers {
    pub async fn of(git: &Git) -> Result<Self> {
        let status = ["status", "--porcelain=v1", "-z", "--untracked-files=normal", "--ignored=matching"];
        let output = git.run(status).await?;
        let (mut found, mut all) = (Self::default(), records(&output));
        while let Some(record) = all.next() {
            let (Some(state), Some(name)) = (record.get(..2), record.get(3..)) else { continue };
            match state {
                b"??" => found.untracked.push(path_from_bytes(name)),
                b"!!" => found.ignored.push(path_from_bytes(name)),
                _ => {
                    // The name it had comes next.
                    if state.contains(&b'R') || state.contains(&b'C') {
                        all.next();
                    }
                    found.changed.push((String::from_utf8_lossy(state).into_owned(), path_from_bytes(name)));
                }
            }
        }
        Ok(found)
    }

    /// Whether git calls this file changed or new, by how it is shown. A new folder stands for all that is in it.
    pub fn names(&self, file: &str) -> bool {
        let is_it = |name: &PathBuf| Path::new(file).starts_with(&*name.to_string_lossy());
        self.changed.iter().any(|(_, name)| is_it(name)) || self.untracked.iter().any(is_it)
    }
}

fn is_there(folder: &Path, name: &[u8]) -> bool {
    fs::symlink_metadata(folder.join(host::path_of(name))).is_ok()
}

/// One of the [`hidden`](Staged::hidden) files that is here and not as git has it. A copy of the index is asked: the
/// marks in it are the person's.
pub(super) async fn hidden_change(git: &Git, folder: &Path, hidden: &[Vec<u8>]) -> Result<Option<String>> {
    if hidden.is_empty() {
        return Ok(None);
    }
    let index = git.line(["rev-parse", "--path-format=absolute", "--git-path", "index"]).await?;
    let copy = PathBuf::from(format!("{index}.boite-{}", random()));
    let look = async {
        fs::copy(&index, &copy)?;
        // Git reads a file again that is as new as its index.
        fs::File::options().write(true).open(&copy)?.set_modified(fs::metadata(&index)?.modified()?)?;
        let (git, names) = (git.clone().with_index(copy.clone()), hidden.join(&0));
        for mark in ["--no-assume-unchanged", "--no-skip-worktree"] {
            git.feed(["update-index", mark, "-z", "--stdin"], &names).await?;
        }
        git.run(["ls-files", "--modified", "-z"]).await
    };
    let changed = look.await;
    let _ = fs::remove_file(&copy);
    let (changed, hidden) = (changed?, hidden.iter().map(Vec::as_slice).collect::<HashSet<_>>());
    let found = records(&changed).find(|name| hidden.contains(name) && is_there(folder, name));
    Ok(found.map(|name| String::from_utf8_lossy(name).into_owned()))
}

/// A file that is here, and that the repository cannot give back. A damaged one is an error, of which git may only speak
/// while it ends well.
async fn lost(git: &Git, folder: &Path) -> Result<Option<String>> {
    // It reads everything of the commit, and fetches nothing.
    let check =
        ["--no-replace-objects", "rev-list", "--quiet", "--verify-objects", "--no-walk", "--missing=print", "HEAD"];
    let output = git.clone().within(CHECKOUT).finish(check, &[]).await?;
    let said = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() || said.lines().any(|line| line.starts_with("error:")) {
        refuse!("git cannot read all of this commit: {}", said.lines().next().unwrap_or_default());
    }
    let lacking: HashSet<_> =
        output.stdout.split(|byte| *byte == b'\n').filter_map(|line| line.strip_prefix(b"?")).collect();
    if lacking.is_empty() {
        return Ok(None);
    }
    let output = git.run(["ls-files", "--stage", "-z"]).await?;
    let mut files = records(&output).filter_map(|record| {
        let end = record.iter().position(|byte| *byte == b'\t')?;
        let object = record[..end].split(|byte| *byte == b' ').nth(1)?;
        lacking.contains(object).then(|| String::from_utf8_lossy(&record[end + 1..]).into_owned())
    });
    Ok(files.find(|name| fs::symlink_metadata(folder.join(name)).is_ok()))
}
