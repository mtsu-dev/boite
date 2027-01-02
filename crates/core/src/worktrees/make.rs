//! Worktrees that are made: where, on which branch, from which commit.

use crate::{
    App, contacts,
    error::{Error, Result, log, refuse},
    git::Git,
    projects,
    router::Ctx,
    settings::settings,
    store::{Db, Tx},
    team::far,
    token, workflows,
};
use api::{ThreadId, projects::Project, settings::WorktreeStorage, threads::Thread, worktrees::Start};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::fs;

use super::{
    CHECKOUT,
    base::commit,
    gate, listed,
    remote::{self, Hurry},
    removal::is_aside,
    seed::{self, Wanted},
    undo::{self, take_back, undo},
};

/// The longest branch name a person may choose.
const LONGEST: usize = 48;
/// What the name of a branch of ours begins with.
pub(super) const PREFIX: &str = "boite/";
/// How often a name is tried again with a number.
const TRIES: usize = 20;

/// What a new worktree is to be.
#[derive(Default)]
pub struct New {
    /// The name of its branch, when somebody chose one.
    pub branch: Option<String>,
    /// The commit it starts from. What the project itself starts from, when nobody says.
    pub start: Option<Start>,
    /// Who may not wait for what the remote says, and from when.
    pub hurry: Hurry,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Made {
    pub path: String,
    pub branch: String,
    pub start: Start,
}

/// Makes a worktree of a project, on a new branch, for `change`. If that is refused, there never was one.
pub async fn add<T>(
    ctx: Ctx,
    project: &Project,
    new: New,
    change: impl FnOnce(&mut Tx, &Made) -> Result<T>,
) -> Result<T> {
    let made = plan(ctx.app, project, new).await?;
    carry_out(ctx.app, &project.path, &made).await?;
    let changed = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| change(tx, &made));
    if changed.is_err()
        && let Err(error) = undo(ctx.app, &project.path, &made).await
    {
        log!("the worktree {} stays: {}", made.path, error.problem().message);
    }
    changed
}

/// Chooses all of a new worktree, and makes nothing yet.
pub async fn plan(app: &'static App, project: &Project, New { branch, start, hurry }: New) -> Result<Made> {
    projects::there_is(app, project).await?;
    if !listed::has_git(project).await {
        refuse!(
            { "says": "worktree-git", "folder": project.path, "projectId": project.id, "path": project.path },
            "{} is not a git repository: a worktree needs one",
            project.path
        );
    }
    let git = Git::at(&project.path);
    if let Some(branch) = &branch {
        fits(&git, branch).await?;
    }
    let start = match start {
        Some(start) => start,
        None => remote::newest(app, &git, project, hurry).await?,
    };
    let _alone = gate(app, &project.path).await;
    let root = app.read(|view| root(view, project))?;
    let (branch, path) = free(&git, project, &root, branch).await?;
    hide(project, &root).await?;
    Ok(Made { path: path.to_string_lossy().into_owned(), branch, start })
}

/// Makes one that was planned, in the repository of `project`.
pub async fn carry_out(app: &'static App, project: &str, made: &Made) -> Result<()> {
    let (path, commit, branch) = (&*made.path, &*made.start.commit, &*made.branch);
    let git = Git::at(project).of_person().within(CHECKOUT);
    // Many can be copied at once.
    let hatched = seed::hatch(&git, project, path, commit).await;
    let _alone = gate(app, project).await;
    // Another may have been made since, and that one stays.
    refuse_taken(&git, project, branch, Path::new(path)).await?;
    let options = ["--no-track", "-b", branch];
    let wanted = Wanted { path, options: &options, what: commit, commit, new: Some((branch, commit)) };
    if let Some(hatched) = hatched
        && hatched.settle(&git, &wanted).await
    {
        seed::grow(app, project, Path::new(path));
        return Ok(());
    }
    let workers = seed::workers(&git).await?;
    let add = ["worktree", "add", "--quiet"].into_iter().chain(options).chain(["--", path, commit]);
    let added = git.finish(workers.iter().copied().chain(add), &[]).await;
    if added.as_ref().is_ok_and(|added| added.status.success()) {
        seed::grow(app, project, Path::new(path));
        return Ok(());
    }
    // A hook of the person can have written something in it.
    let _ = take_back(&git, project, made).await;
    let added = added?;
    let said = String::from_utf8_lossy(&added.stderr).trim().to_string();
    let code = added.status.code().unwrap_or(-1);
    let why = if said.is_empty() { format!("exit {code}") } else { said };
    refuse!(
        {
            "says": "worktree-add", "project": project, "why": why, "path": project, "branch": made.branch,
            "worktree": made.path
        },
        "git worktree add failed in {project}: {why}"
    )
}

async fn has(git: &Git, branch: &str) -> Result<bool> {
    Ok(commit(git, &format!("refs/heads/{branch}")).await?.is_some())
}

async fn refuse_taken(git: &Git, project: &str, branch: &str, path: &Path) -> Result<()> {
    if has(git, branch).await? {
        refuse!(
            { "says": "branch-taken", "branch": branch, "project": project, "path": project },
            "branch {branch} already exists in {project}"
        );
    }
    if path.symlink_metadata().is_ok() {
        refuse!(
            { "says": "branch-folder", "folder": path.display().to_string(), "path": path, "branch": branch },
            "{} already exists: pick another branch name",
            path.display()
        );
    }
    Ok(())
}

/// The branch of a new worktree and its folder, which nobody has yet.
async fn free(git: &Git, project: &Project, root: &Path, wanted: Option<String>) -> Result<(String, PathBuf)> {
    if let Some(branch) = wanted {
        let path = root.join(folder_name(branch.strip_prefix(PREFIX).unwrap_or(&branch)));
        refuse_taken(git, &project.path, &branch, &path).await?;
        return Ok((branch, path));
    }
    // It gets a better name later, and a folder keeps the one it has.
    let own = format!("wt-{}", random());
    for n in 1..=TRIES {
        let name = if n == 1 { own.clone() } else { format!("{own}-{n}") };
        let (branch, path) = (format!("{PREFIX}{name}"), root.join(&name));
        if !has(git, &branch).await? && path.symlink_metadata().is_err() {
            return Ok((branch, path));
        }
    }
    refuse!("{TRIES} worktrees already carry the generated name {own}: try creating the thread again")
}

/// Where the worktree of a branch goes.
pub async fn place(app: &'static App, project: &Project, branch: &str) -> Result<PathBuf> {
    let root = app.read(|view| root(view, project))?;
    hide(project, &root).await?;
    let name = folder_name(branch.strip_prefix(PREFIX).unwrap_or(branch));
    let path = root.join(&name);
    Ok(if fs::try_exists(&path).await? { root.join(format!("{name}-{}", random())) } else { path })
}

/// Refuses a branch name that a person cannot have.
async fn fits(git: &Git, branch: &str) -> Result<()> {
    if branch.trim().is_empty() || branch.contains(char::is_whitespace) {
        refuse!(
            { "says": "branch-spaces", "branch": branch },
            "\"{branch}\" is not a branch name: no spaces, not empty"
        );
    }
    let length = branch.encode_utf16().count();
    if length > LONGEST {
        refuse!(
            {
                "field": "branch",
                "expected": format!("at most {LONGEST} characters"),
                "maxLength": LONGEST,
                "actualLength": length
            },
            "branch must be at most {LONGEST} characters; received {length}"
        );
    }
    if git.ask(["check-ref-format", "--branch", branch]).await?.is_none() {
        refuse!(
            { "says": "branch-odd", "branch": branch },
            "\"{branch}\" is not a branch name that git takes"
        );
    }
    Ok(())
}

/// Names the branch the core made up for a conversation, unless somebody else has a use for the name it has.
pub async fn name_branch(app: &'static App, thread: &Thread, old: &str, slug: &str) -> Result<()> {
    let Some(project) = thread.project_id else { return Ok(()) };
    let git = Git::at(&thread.cwd);
    let _alone = gate(app, &app.read(|view| view.get::<Project>(project))?.path).await;
    let here = git.ask(["symbolic-ref", "--quiet", "--short", "HEAD"]).await?;
    // Its name is known elsewhere once it was pushed.
    let (local, remote) = (format!("refs/heads/{old}"), format!("refs/remotes/*/{old}"));
    let shared = git
        .line([
            "for-each-ref",
            "--format=%(if:equals=refs/heads)%(refname:rstrip=-2)%(then)%(upstream)%(else)%(refname)%(end)",
            &local,
            &remote,
        ])
        .await?;
    if here.as_deref() != Some(old) || !shared.is_empty() {
        return Ok(());
    }
    let mut names = (1..=TRIES).map(|n| {
        let suffix = if n == 1 { String::new() } else { format!("-{n}") };
        let room = LONGEST - PREFIX.len() - suffix.len();
        format!("{PREFIX}{}{suffix}", slug[..slug.len().min(room)].trim_end_matches('-'))
    });
    let new = loop {
        let Some(name) = names.next() else {
            refuse!("cannot name {old}: {TRIES} branches already carry the name {slug}");
        };
        if commit(&git, &format!("refs/heads/{name}")).await?.is_none() {
            break name;
        }
    };
    git.clone().of_person().run(["branch", "-m", old, &new]).await?;
    follow(app, &thread.cwd, old, &new)
}

/// The conversations of a folder say the new name of its branch. One more can come in while they are looked for.
fn follow(app: &'static App, cwd: &str, old: &str, new: &str) -> Result<()> {
    let holders = "SELECT id FROM threads WHERE data ->> 'cwd' = ?1 AND data ->> 'branch' = ?2";
    loop {
        let found = app.read(|view| view.all(holders, (cwd, old), |row| row.get::<_, ThreadId>(0)))?;
        if found.is_empty() {
            return Ok(());
        }
        app.write(|tx| {
            for id in found {
                if tx.find::<Thread>(id)?.is_some_and(|it| it.cwd == cwd && it.branch.as_deref() == Some(old)) {
                    tx.edit(id, |thread: &mut Thread| {
                        (thread.branch, thread.branch_naming_pending) = (Some(new.into()), false);
                    })?;
                }
            }
            Ok(())
        })?;
    }
}

pub fn random() -> String {
    token::id::<8>("")
}

/// Letters every branch and folder can have.
fn slug(text: &str) -> String {
    let words = text.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-").to_lowercase()
}

/// The same, no longer than a folder should be called.
fn folder_name(text: &str) -> String {
    let slug = slug(text);
    let slug = slug[..slug.len().min(40)].trim_end_matches('-');
    if slug.is_empty() { "thread".into() } else { slug.into() }
}

/// The folder in a project that has its worktrees, unless the settings name another.
pub(super) fn own_root(project: &Project) -> PathBuf {
    Path::new(&project.path).join(".boite").join("worktrees")
}

/// The folder that has the worktrees of a project, as the settings say.
pub fn root(db: &Db, project: &Project) -> Result<PathBuf> {
    Ok(match settings(db)?.worktree_storage {
        WorktreeStorage::Shared { directory } => {
            let name = Path::new(&project.path).file_name().unwrap_or_default().to_string_lossy();
            Path::new(&directory.0).join(format!("{}-{}", folder_name(&name), project.id))
        }
        WorktreeStorage::Project { .. } => own_root(project),
    })
}

/// Makes the folder that has the worktrees of a project, and keeps it out of what git says of that project.
pub(super) async fn hide(project: &Project, root: &Path) -> Result<()> {
    let own = Path::new(&project.path).join(".boite");
    if !root.starts_with(&own) {
        fs::create_dir_all(root).await?;
        return exclude(project, root).await;
    }
    // One that leads elsewhere is the person's, and so is what is there.
    let is_link = fs::symlink_metadata(&own).await.is_ok_and(|found| found.is_symlink());
    fs::create_dir_all(root).await?;
    if !is_link && fs::symlink_metadata(own.join(".gitignore")).await.is_err() {
        fs::write(own.join(".gitignore"), "*\n").await?;
    }
    Ok(())
}

/// Names a shared folder that is inside the project in the list of the repository that nobody commits.
async fn exclude(project: &Project, root: &Path) -> Result<()> {
    let (own, root) = (listed::key(&project.path), listed::key(root));
    let Some(inside) = root.strip_prefix(&own).ok().filter(|inside| !inside.as_os_str().is_empty()) else {
        return Ok(());
    };
    let git = Git::at(&project.path);
    if git.ask(["check-ignore", "--quiet", &root.join("worktree").to_string_lossy()]).await?.is_some() {
        return Ok(());
    }
    let list = PathBuf::from(git.line(["rev-parse", "--path-format=absolute", "--git-path", "info/exclude"]).await?);
    let known = fs::read_to_string(&list).await.unwrap_or_default();
    let mut line = String::from("/");
    for letter in inside.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/").chars() {
        // Git reads these as a pattern.
        if "\\*?[ ".contains(letter) {
            line.push('\\');
        }
        line.push(letter);
    }
    if known.lines().any(|known| known == line) {
        return Ok(());
    }
    fs::create_dir_all(list.parent().unwrap_or(&own)).await?;
    let end = if known.is_empty() || known.ends_with('\n') { "" } else { "\n" };
    Ok(fs::write(&list, format!("{known}{end}{line}\n")).await?)
}

/// The commit a folder of a project is at. Not asked while a branch takes another name: for a moment it has none.
pub async fn head(app: &'static App, project: &Project, folder: &str) -> Result<Option<String>> {
    let _alone = gate(app, &project.path).await;
    commit(&Git::at(folder), "HEAD").await
}

enum From {
    Commit(String),
    /// What this folder is at.
    Folder(String),
}

/// Where a new branch of a subagent starts, at its first turn or after one that left nothing: with what its parent has
/// now, or what the project has here if that works in another one or on another machine. A step of a workflow that is
/// tried again starts from where it did.
fn base(db: &Db, project: &Project, thread: &Thread) -> Result<Option<From>> {
    if thread.worktree_start.is_none()
        && let Some(commit) = workflows::start_before(db, thread.id)?
    {
        return Ok(Some(From::Commit(commit)));
    }
    let folder = match thread.parent_thread_id {
        Some(parent) => {
            let parent = db.get::<Thread>(parent)?;
            Some(if parent.project_id == thread.project_id { parent.cwd } else { project.path.clone() })
        }
        None => far::guest(db, thread.id)?.map(|_| project.path.clone()),
    };
    Ok(folder.map(From::Folder))
}

/// Says what a worktree starts from before git makes it: this core may end first, and what its agent leaves there is
/// counted from here.
fn will_start(app: &'static App, thread: &Thread, commit: &str) -> Result<()> {
    let start = Start { commit: commit.into(), fallback: None, diverged: None };
    app.write(|tx| tx.edit(thread.id, |thread: &mut Thread| thread.worktree_start = Some(start))).map(drop)
}

/// Refuses a branch that another folder has checked out: a commit in one would be undone by the next one in the other.
/// The `--force` that a folder needs which git still lists, and that is gone, has git pass over this.
async fn refuse_elsewhere(project: &Project, thread: &Thread, branch: &str) -> Result<()> {
    let own = listed::key(&thread.cwd);
    let all = listed::read(&project.path).await?;
    let has_it = |one: &&listed::Listed| {
        one.branch.as_deref() == Some(branch) && one.key != own && !is_aside(&one.path) && Path::new(&one.path).exists()
    };
    let Some(other) = all.iter().find(has_it) else { return Ok(()) };
    refuse!(
        {
            "says": "branch-elsewhere", "branch": branch, "folder": other.path, "path": thread.cwd,
            "threadId": thread.id, "field": "branch", "expected": "a branch that no other folder has checked out"
        },
        "the branch {branch} of this conversation is checked out in {}: switch that folder to another branch first",
        other.path
    );
}

/// Whether that is why a worktree did not come back.
pub(super) fn is_elsewhere(error: &Error) -> bool {
    error.problem().data.is_some_and(|data| data["says"] == "branch-elsewhere")
}

/// Checks the branch of a conversation out where its worktree was, or is to be. Gives the commit it starts from when the
/// branch is new, and `None` when it cannot.
pub(super) async fn back(
    app: &'static App,
    project: Option<&Project>,
    thread: &Thread,
) -> Result<Option<Option<String>>> {
    let (Some(project), Some(branch)) = (project, &thread.branch) else { return Ok(None) };
    let _alone = gate(app, &project.path).await;
    let git = Git::at(&project.path).of_person().within(CHECKOUT);
    let folder = Path::new(&thread.cwd);
    let was_part = undo::is_part(folder);
    let is_part = was_part && undo::stays_part(folder).await?;
    let known = commit(&git, &format!("refs/heads/{branch}")).await.ok().flatten();
    let is_new = thread.worktree_removed.as_ref().map_or(thread.worktree_start.is_none(), |gone| gone.branch_deleted);
    // Made with that part of a worktree, the branch has nothing of its own yet.
    let mut start = if was_part && is_new { known.clone() } else { None };
    if is_part {
        undo::clear(&git, &thread.cwd).await?;
    } else if folder.is_dir() {
        // It was on its way out, and came back, or git had the rest.
        return Ok(Some(start));
    }
    // One that outlives its core has nobody to talk to, and would fail as it tries.
    let (path, mut options) = (&*thread.cwd, vec!["--force"]);
    if known.is_some() {
        // It is asked for by its name.
        refuse_elsewhere(project, thread, branch).await?;
    } else if let Some(from) = app.read(|view| base(view, project, thread))? {
        let from = match (app.read(|view| contacts::base(view, thread.id))?, from) {
            (Some(commit), _) | (None, From::Commit(commit)) => Some(commit),
            (None, From::Folder(folder)) => commit(&Git::at(folder), "HEAD").await?,
        };
        let Some(from) = from else { return Ok(None) };
        let head = start.insert(from);
        will_start(app, thread, head)?;
        options.extend(["--no-track", "-b", branch]);
    } else if thread.worktree_removed.as_ref().is_some_and(|removed| removed.branch_deleted) {
        // All it had is in the default branch by now.
        let head = start.insert(remote::newest(app, &git, project, None).await?.commit);
        will_start(app, thread, head)?;
        options.extend(["--no-track", "-b", branch]);
    } else {
        return Ok(None);
    }
    let (what, commit) = match (&known, &start) {
        (Some(commit), _) => (&**branch, commit),
        (None, Some(head)) => (&**head, head),
        (None, None) => return Ok(None),
    };
    let root = app.read(|view| root(view, project))?;
    if folder.starts_with(&root) {
        hide(project, &root).await?;
    }
    let mut made = false;
    let is_beside = folder.parent() == Some(&root);
    if is_beside && let Some(hatched) = seed::hatch(&git, &project.path, path, commit).await {
        let new = known.is_none().then_some((&**branch, &**commit));
        made = hatched.settle(&git, &Wanted { path, options: &options, what, commit, new }).await;
    }
    if !made {
        let args: Vec<_> = ["worktree", "add", "--quiet"].into_iter().chain(options).chain([path, what]).collect();
        made = git.ask(&args).await?.is_some();
        if !made && undo::unlock(&git, branch).await {
            made = git.ask(args).await?.is_some();
        }
    }
    if made && is_beside {
        seed::grow(app, &project.path, folder);
    }
    Ok(made.then_some(start))
}
