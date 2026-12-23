//! The files of a conversation, from the repository of one machine into that of another: the commits that one lacks,
//! then what is staged, what is not, and what git does not follow, each as a patch.

use super::offer::{Commit, Identity, MOST, Match, ROOTS, Work, too_large};
use crate::{
    error::{Error, Result, refuse},
    git::{Git, records},
    snapshot::Repository,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::fs;

/// How long git may take over a whole repository.
const CHECKOUT: Duration = Duration::from_secs(120);
/// How far back a commit that both machines have is looked for. The last few are all named, those before by leaps.
const DEEP: &str = "--max-count=4096";
const RECENT: usize = 32;
/// The name of a tree without files, in either format of git.
const NOTHING: [&str; 2] =
    ["4b825dc642cb6eb9a060e54bf8d69288fbee4904", "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"];
const PATCH: [&str; 8] = [
    "diff",
    "--binary",
    "--full-index",
    "--no-renames",
    "--no-ext-diff",
    "--no-textconv",
    "--ita-invisible-in-index",
    "--ignore-submodules=none",
];
const PREFIXES: [&str; 2] = ["--src-prefix=a/", "--dst-prefix=b/"];

/// The place of a conversation here, noted before it is made so that it can be taken back.
#[derive(Clone, Serialize, Deserialize)]
pub struct Place {
    pub project: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    pub head: String,
    /// The files as they came, once all of them did.
    pub tree: Option<String>,
}

/// What a project is on any machine, and the commit it is at if it is a repository.
pub async fn identity(project: &Path) -> Result<(Identity, Option<Commit>)> {
    if !fs::try_exists(project.join(".git")).await? {
        let name = project.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        return Ok((Identity::Folder { name }, None));
    }
    let git = Git::at(project);
    let head = git.line(["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    let roots = git.line(["rev-list", "--max-parents=0", &head]).await?;
    let roots = roots.lines().take(ROOTS).map(commit).collect::<Result<_>>()?;
    Ok((Identity::Git { remote: remote(&git).await?, roots }, Some(commit(&head)?)))
}

fn commit(name: &str) -> Result<Commit> {
    Ok(Commit::try_from(name.to_string()).map_err(anyhow::Error::msg)?)
}

/// `host/owner/name` of its `origin`, or of its first remote.
async fn remote(git: &Git) -> Result<Option<String>> {
    let known = git.ask(["config", "--local", "--get-regexp", r"^remote\..*\.url$"]).await?.unwrap_or_default();
    let mut remotes: Vec<_> = known.lines().filter_map(|line| line.split_once(' ')).collect();
    remotes.sort_by_key(|(name, _)| *name != "remote.origin.url");
    Ok(remotes.first().and_then(|(_, url)| normalized(url)))
}

/// Two clones of one repository read the same, whichever way each goes to it, and nothing tells who goes there.
fn normalized(url: &str) -> Option<String> {
    let (host, path) = match url.trim().split_once("://") {
        Some(("file", _)) => return None,
        Some((_, rest)) => rest.split_once('/')?,
        None => url.trim().split_once(':').filter(|(host, path)| host.len() > 1 && !path.starts_with('/'))?,
    };
    let host = host.rsplit('@').next()?.split(':').next()?;
    let path = path.split(['?', '#']).next()?.replace('\\', "/");
    let path = path.trim_matches('/');
    let path =
        path.get(..path.len().saturating_sub(4)).filter(|_| path.to_lowercase().ends_with(".git")).unwrap_or(path);
    let is_host = !host.is_empty() && host.bytes().all(|it| it.is_ascii_alphanumeric() || b".-".contains(&it));
    (is_host && !path.is_empty()).then(|| format!("{host}/{path}").to_lowercase())
}

/// Commits under a checkout that another machine may have too, the last first.
pub async fn candidates(cwd: &Path) -> Result<Vec<Commit>> {
    let all = Git::at(cwd).line(["rev-list", "--first-parent", DEEP, "HEAD"]).await?;
    let all: Vec<_> = all.lines().collect();
    let last = all.len().saturating_sub(1);
    let named = all.iter().enumerate().filter(|(i, _)| *i < RECENT || i.is_power_of_two() || *i == last);
    named.map(|(_, name)| commit(name)).collect()
}

/// The first of them that a repository has.
pub async fn known(project: &Path, candidates: &[Commit]) -> Result<Option<Commit>> {
    let names: String = candidates.iter().map(|it| format!("{}\n", it.0)).collect();
    if names.is_empty() {
        return Ok(None);
    }
    let kinds = Git::at(project).feed(["cat-file", "--batch-check=%(objecttype)"], names.as_bytes()).await?;
    let kinds = String::from_utf8_lossy(&kinds);
    let found = candidates.iter().zip(kinds.lines()).find(|(_, kind)| *kind == "commit");
    Ok(found.map(|(commit, _)| commit.clone()))
}

/// Everything a folder has that a machine lacks which has the project as `there`. It is made in `scratch`.
pub async fn pack(project: &Path, cwd: &Path, there: &Match, scratch: &Path) -> Result<(Work, Vec<u8>)> {
    let git = Git::at(cwd).within(CHECKOUT);
    let whose = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let (own, theirs) = (git.line(whose).await?, Git::at(project).line(whose).await?);
    if host::real(theirs)? != host::real(own)? {
        refuse!("The thread is working in a different Git repository from its project");
    }
    let top = PathBuf::from(git.line(["rev-parse", "--show-toplevel"]).await?);
    let under = host::real(cwd)?;
    let under = under.strip_prefix(host::real(&top)?)?;
    let subdirectory = under.iter().map(|name| name.to_string_lossy()).collect::<Vec<_>>().join("/");
    let git = Git::at(&top).within(CHECKOUT);
    refuse_unfit(&git).await?;
    let head = commit(&git.line(["rev-parse", "--verify", "HEAD^{commit}"]).await?)?;
    let branch = git.ask(["symbolic-ref", "--quiet", "--short", "HEAD"]).await?;

    fs::create_dir_all(scratch).await?;
    let files = ["commits", "staged", "unstaged", "untracked"].map(|name| scratch.join(name));
    bundle(&git, &head, there, &files[0]).await?;
    let into = |file: &Path| format!("--output={}", file.display());
    let patch = PATCH.into_iter().chain(PREFIXES);
    git.run(patch.clone().chain([&*into(&files[1]), "--cached", "HEAD", "--"])).await?;
    git.run(patch.clone().chain([&*into(&files[2]), "--"])).await?;
    let others = others(&git, &top).await?;
    if !others.is_empty() {
        let raw = git.with_index(scratch.join("index"));
        raw.feed(as_they_are(&["update-index", "--add", "-z", "--stdin"], &head), &others).await?;
        let output = into(&files[3]);
        raw.run(patch.chain([&*output, "--cached", nothing(&head), "--"])).await?;
    }
    let mut sizes = [0; 4];
    for (size, file) in sizes.iter_mut().zip(&files) {
        *size = fs::metadata(file).await.map_or(0, |found| found.len() as usize);
    }
    let work = Work { head, branch, subdirectory, sizes };
    work.check()?;
    let mut data = Vec::with_capacity(sizes.iter().sum());
    for (file, _) in files.iter().zip(sizes).filter(|(_, size)| *size > 0) {
        data.extend(fs::read(file).await?);
    }
    Ok((work, data))
}

/// What no patch can carry.
async fn refuse_unfit(git: &Git) -> Result<()> {
    if !git.run(["ls-files", "--unmerged", "-z"]).await?.is_empty() {
        refuse!("Finish or undo the merge in this folder before moving this thread");
    }
    for of in [&["--cached", "HEAD"][..], &[]] {
        let changed = ["diff", "--raw", "--no-renames", "--ignore-submodules=none", "-z"];
        let changed = git.run(changed.iter().chain(of)).await?;
        if records(&changed).any(|record| record.starts_with(b":") && record.windows(6).any(|mode| mode == b"160000")) {
            refuse!("Commit and push the changes of the submodules before moving this thread");
        }
    }
    Ok(())
}

/// The names of the files that git does not follow, each with a zero after it.
async fn others(git: &Git, top: &Path) -> Result<Vec<u8>> {
    let others = git.run(["ls-files", "--others", "--exclude-standard", "-z"]).await?;
    let mut bytes = 0;
    for name in records(&others) {
        let Ok(name) = str::from_utf8(name) else {
            refuse!("The name of {} is not text: rename it before moving this thread", String::from_utf8_lossy(name));
        };
        if name.ends_with('/') {
            refuse!("{name} is a Git repository of its own: move it out of this folder before moving this thread");
        }
        bytes += fs::symlink_metadata(top.join(name)).await?.len();
    }
    // A patch is compressed, but no work of a person shrinks this much.
    if bytes > 16 * MOST as u64 {
        return Err(too_large());
    }
    Ok(others)
}

/// Writes the commits up to `head` that the other machine lacks into a file, if there are any.
async fn bundle(git: &Git, head: &Commit, there: &Match, file: &Path) -> Result<()> {
    // It names a commit it has, which this one may never have seen.
    let known = there.base.as_ref().or(there.head.as_ref());
    let known = match known {
        Some(known) if git.ask(["cat-file", "-e", &format!("{}^{{commit}}", known.0)]).await?.is_some() => &known.0,
        _ => "",
    };
    let has_all = !known.is_empty() && git.ask(["merge-base", "--is-ancestor", &head.0, known]).await?.is_some();
    if !has_all {
        let file = file.to_string_lossy();
        let but = (!known.is_empty()).then(|| format!("^{known}"));
        let args = ["bundle", "create", "--quiet", &*file, "HEAD"].into_iter().chain(but.as_deref());
        git.run(args).await?;
    }
    Ok(())
}

/// The empty tree of a repository that names its commits like this one.
fn nothing(head: &Commit) -> &'static str {
    NOTHING[usize::from(head.0.len() == 64)]
}

/// Has git leave every byte of a file alone, whatever it is told to do to line endings and the like.
fn as_they_are(args: &[&str], head: &Commit) -> Vec<String> {
    let attributes = format!("attr.tree={}", nothing(head));
    let settings = [&*attributes, "core.attributesFile=/dev/null", "core.autocrlf=false", "core.eol=lf"];
    let settings = settings.into_iter().flat_map(|setting| ["-c", setting]);
    settings.chain(args.iter().copied()).map(String::from).collect()
}

/// A branch that nobody has here: the one it had there, or one of its own.
pub async fn free_branch(project: &Path, wanted: Option<&str>, own: &str) -> Result<String> {
    let taken = Git::at(project).line(["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads"]).await?;
    // Each is a file, so none stands under another, and some disks take capitals for small letters.
    let taken: Vec<_> = taken.lines().map(|name| format!("{}/", name.to_lowercase())).collect();
    let is_free = |name: &String| {
        let name = format!("{}/", name.to_lowercase());
        !taken.iter().any(|other| other.starts_with(&name) || name.starts_with(other))
    };
    let is_plain = |name: &&str| {
        name.len() <= 63
            && name.starts_with(|first: char| first.is_ascii_alphanumeric())
            && name.chars().all(|it| it.is_ascii_alphanumeric() || "_./-".contains(it))
    };
    if let Some(wanted) = wanted.filter(is_plain).map(String::from).filter(is_free)
        && Git::at(project).ask(["check-ref-format", "--branch", &wanted]).await?.is_some()
    {
        return Ok(wanted);
    }
    let own = [format!("boite/moved-{own}"), format!("boite-moved-{own}")];
    own.into_iter().find(is_free).ok_or_else(|| Error::Refused("This move has a branch here already".into()))
}

/// Makes the files of another machine again in a worktree of their own.
pub async fn unpack(place: &Place, work: &Work, data: &[u8], scratch: &Path) -> Result<String> {
    if data.len() != work.sizes.iter().sum::<usize>() {
        refuse!("The Git work did not arrive whole");
    }
    let (commits, rest) = data.split_at(work.sizes[0]);
    let (staged, rest) = rest.split_at(work.sizes[1]);
    let (unstaged, untracked) = rest.split_at(work.sizes[2]);
    let project = Git::at(&place.project).within(CHECKOUT);
    if !commits.is_empty() {
        let file = scratch.join("commits");
        fs::write(&file, commits).await?;
        let file = file.to_string_lossy();
        if project.line(["bundle", "list-heads", &file]).await? != format!("{} HEAD", place.head) {
            refuse!("The commits that arrived are not those that were announced");
        }
        project.run(["bundle", "unbundle", &file]).await?;
    }
    let path = place.path.to_string_lossy();
    project.run(["worktree", "add", "--quiet", "--no-track", "-b", &place.branch, &path, &place.head]).await?;
    let git = Git::at(&place.path).within(CHECKOUT);
    let apply = ["apply", "--whitespace=nowarn", "-"];
    if !staged.is_empty() {
        git.feed(["apply", "--index", "--whitespace=nowarn", "-"], staged).await?;
    }
    if !unstaged.is_empty() {
        git.feed(apply, unstaged).await?;
        // Nothing else is new here yet: these are the files that were to be added.
        let new = git.run(["ls-files", "--others", "-z"]).await?;
        if !new.is_empty() {
            let named = ["add", "--intent-to-add", "--force", "--pathspec-from-file=-", "--pathspec-file-nul"];
            git.feed(["--literal-pathspecs"].into_iter().chain(named), &new).await?;
        }
    }
    if !untracked.is_empty() {
        git.feed(as_they_are(&apply, &work.head), untracked).await?;
    }
    Ok(Repository::open(&place.path).await?.snapshot().await?.tree)
}

/// The folder the agent works in, if it is one inside the worktree.
pub async fn inside(place: &Place, subdirectory: &str) -> Result<PathBuf> {
    // Without the separator that an empty name leaves at its end.
    let (root, cwd) = (host::real(&place.path)?, place.path.join(subdirectory).components().collect::<PathBuf>());
    match host::real(&cwd) {
        Ok(found) if found.starts_with(&root) && fs::metadata(&cwd).await?.is_dir() => Ok(cwd),
        _ => refuse!("workspace.subdirectory: there is no such folder in the worktree"),
    }
}

/// Whether nobody touched a place since its files came.
pub async fn is_untouched(place: &Place) -> bool {
    let git = Git::at(&place.path);
    let now = async {
        let branch = git.ask(["symbolic-ref", "--quiet", "--short", "HEAD"]).await?;
        let head = git.ask(["rev-parse", "--verify", "--quiet", "HEAD"]).await?;
        Ok::<_, Error>((branch, head, Repository::open(&place.path).await?.snapshot().await?.tree))
    };
    now.await.is_ok_and(|(branch, head, tree)| {
        branch.as_ref() == Some(&place.branch) && head.as_ref() == Some(&place.head) && place.tree == Some(tree)
    })
}

/// Takes a place back that nobody was ever shown. One that somebody works in all the same stays.
pub async fn remove(place: &Place) -> Result<()> {
    let is_there = fs::try_exists(&place.path).await?;
    if is_there && place.tree.is_some() && !is_untouched(place).await {
        refuse!("{} was changed since it came, so it stays", place.path.display());
    }
    let git = Git::at(&place.project).within(CHECKOUT);
    if is_there {
        git.run(["worktree", "remove", "--force", "--force", &place.path.to_string_lossy()]).await?;
    }
    let name = format!("refs/heads/{}", place.branch);
    if git.ask(["rev-parse", "--verify", "--quiet", &name]).await?.as_ref() == Some(&place.head) {
        git.run(["update-ref", "-d", &name, &place.head]).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_is_the_same_however_it_is_reached() {
        let same = [
            "https://github.com/Owner/Repo.git",
            "https://user:key@github.com/owner/repo",
            "git@github.com:owner/repo.git",
            "ssh://git@github.com:22/owner/repo.git/",
            "github.com:owner/repo",
        ];
        for url in same {
            assert_eq!(normalized(url).as_deref(), Some("github.com/owner/repo"), "{url}");
        }
        for url in ["/srv/repo.git", "C:\\repo", "C:/repo", "file:///srv/repo", "../repo", ""] {
            assert_eq!(normalized(url), None, "{url}");
        }
    }
}
