//! What a paired device may read and add: the work of the projects, and no login, key or data of Boite on the way. A
//! phone that is lost or lent takes none of them along.

use super::place::{landing, real};
use crate::{
    App,
    accounts::kept,
    error::{Error, Result, refuse},
    router::Ctx,
    worktrees,
};
use api::{ThreadId, projects::Project};
use serde_json::json;
use std::{
    env,
    path::{Path, PathBuf},
};

/// Folders of the home folder that hold logins, wherever a project was added. `AppData` and `Library` have those of
/// every app.
const LOGINS: &[&str] = &[
    ".aws",
    ".azure",
    ".cache/opencode-v2",
    ".cargo",
    ".claude",
    ".codex",
    ".config/chromium",
    ".config/gcloud",
    ".config/gh",
    ".config/google-chrome",
    ".config/muse",
    ".config/opencode",
    ".config/opencode-v2",
    ".config/rclone",
    ".docker",
    ".dsh",
    ".gemini",
    ".gnupg",
    ".grok",
    ".hermes",
    ".kube",
    ".local/share/keyrings",
    ".local/share/muse",
    ".local/share/opencode",
    ".local/share/opencode-v2",
    ".local/state/muse",
    ".local/state/opencode-v2",
    ".mozilla",
    ".password-store",
    ".pi",
    ".ssh",
    ".vibe",
    "appdata",
    "library",
];
/// The drives that macOS keeps in `Library` are folders like others.
const DRIVES: [&str; 2] = ["library/cloudstorage", "library/mobile documents"];
/// Folders that hold keys wherever they are.
const KEYS: [&str; 7] = [".git", ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker"];

/// Refuses a conversation whose folder is not in its project, nor in a worktree of it: a link may have moved since.
pub fn may_look(app: &'static App, thread: ThreadId, cwd: &Path) -> Result<()> {
    let rules = Rules::of(app, cwd)?;
    if !rules.roots.iter().any(|root| rules.cwd.starts_with(root)) {
        let why = "a paired device reads only inside the thread's project or its worktrees, not";
        refuse!({ "threadId": thread }, "{why} {}", cwd.display());
    }
    match rules.login_of(&rules.cwd) {
        Some(login) => Err(holds_logins(&login, cwd)),
        None => Ok(()),
    }
}

/// Whether the caller may have a file of the folder.
pub fn allowed(ctx: Ctx, cwd: &Path, path: &Path) -> Result<()> {
    if !ctx.caller.is_guest() {
        return Ok(());
    }
    // One that leads out is refused by whoever reads it.
    let Some(leads) = landing(path) else { return Ok(()) };
    let rules = Rules::of(ctx.app, cwd)?;
    if leads.starts_with(&rules.cwd) { rules.check(&leads, path, ctx.app) } else { Ok(()) }
}

/// The same for a file as it was at a commit. Git reads the name that is written there, not where a link leads by now:
/// both have to be allowed.
pub fn was_allowed(ctx: Ctx, cwd: &Path, relative: &str) -> Result<()> {
    if !ctx.caller.is_guest() {
        return Ok(());
    }
    let rules = Rules::of(ctx.app, cwd)?;
    let path = cwd.join(relative);
    for leads in [Some(rules.cwd.join(relative)), landing(&path)] {
        let Some(leads) = leads.filter(|leads| leads.starts_with(&rules.cwd)) else {
            let why = "at HEAD: it is outside the thread's working directory";
            refuse!({ "path": path }, "a paired device does not read {} {why}", path.display());
        };
        rules.check(&leads, &path, ctx.app)?;
    }
    Ok(())
}

/// Whether a device may add a folder: it reads there from then on.
pub fn may_add(app: &'static App, folder: &Path) -> Result<()> {
    let rules = Rules { cwd: real(folder), roots: vec![], ..Rules::of(app, folder)? };
    let refused = |why: String, expected: String| {
        let data = json!({ "field": "path", "path": folder, "reason": "device-kept", "expected": expected });
        Err(Error::Because(format!("a paired device does not add {why}"), data))
    };
    let (shown, own, home) = (folder.display(), &rules.cwd, &rules.home);
    if own.starts_with(&rules.data) {
        let why = format!("boite's data folder, or a folder inside it, as a project: {shown}");
        return refused(why, "a folder outside boite's data folder".into());
    }
    if home.starts_with(own) || own.parent().is_none() {
        let why = "since it holds every login on this machine; add a folder inside it, or add";
        let home = home.display();
        return refused(
            format!(
                "the home folder, a folder that contains it or a disk root as a project, {why} {shown} on the owner's machine"
            ),
            format!("a folder inside {home}, not {home} itself or a parent of it"),
        );
    }
    let has = || {
        let path = small(own.strip_prefix(home).ok()?) + "/";
        LOGINS.iter().find(|login| login.starts_with(&path)).map(ToString::to_string)
    };
    let keys = "a folder that holds keys or tokens as a project";
    if let Some(login) = rules.login_of(own).or_else(has) {
        let why = format!("{keys}: the home folder's {login} holds logins; add {shown} on the owner's machine");
        return refused(why, format!("a folder outside the home folder's {login}"));
    }
    if own.iter().any(|part| is_one_of(&KEYS, part)) || is_login(app, folder, own, true)? {
        let expected = format!("a folder outside {}", KEYS.join(", "));
        return refused(format!("{keys}; add {shown} on the owner's machine"), expected);
    }
    Ok(())
}

/// The folders that decide, each where its links lead.
struct Rules {
    cwd: PathBuf,
    /// The project and the worktrees of the conversations that work in the folder.
    roots: Vec<PathBuf>,
    home: PathBuf,
    data: PathBuf,
    /// Windows keeps it under `AppData`. It holds no login.
    temporary: PathBuf,
}

impl Rules {
    fn of(app: &'static App, cwd: &Path) -> Result<Self> {
        let roots = app.read(|view| {
            let of = "WHERE id IN (SELECT data ->> 'projectId' FROM threads WHERE data ->> 'cwd' = ?1)";
            let mut roots = vec![];
            for project in view.rows::<Project>(of, [cwd.to_string_lossy()])? {
                roots.push(worktrees::root(view, &project)?);
                roots.push(project.path.into());
            }
            Ok(roots)
        })?;
        Ok(Self {
            cwd: real(cwd),
            roots: roots.iter().map(|root| real(root)).collect(),
            home: real(&env::home_dir().unwrap_or_default()),
            data: real(&app.dir),
            temporary: real(&env::temp_dir()),
        })
    }

    fn check(&self, leads: &Path, path: &Path, app: &'static App) -> Result<()> {
        let shown = path.display();
        let is_work = |root: &PathBuf| *root != self.data && root.starts_with(&self.data) && leads.starts_with(root);
        if leads.starts_with(&self.data) && !self.roots.iter().any(is_work) {
            refuse!({ "path": path }, "a paired device does not read boite's data folder: {shown}");
        }
        // A project that is the home folder, or holds it, has the settings and the history of every program.
        let has_home = self.roots.iter().chain([&self.cwd]).any(|root| self.home.starts_with(root));
        if let Some(login) = if has_home { self.hidden(leads) } else { self.login_of(leads) } {
            return Err(holds_logins(&login, path));
        }
        let inside = leads.strip_prefix(&self.cwd).unwrap_or(leads);
        let is_secret = leads.file_name().is_some_and(|name| is_secret(&name.to_string_lossy()));
        if is_secret || inside.iter().any(|part| is_one_of(&KEYS, part)) || is_login(app, path, leads, false)? {
            refuse!({ "path": path }, "a paired device does not read credential files; open {shown} on the owner's machine");
        }
        Ok(())
    }

    /// The folder of logins that a path is in, wherever the project is.
    fn login_of(&self, path: &Path) -> Option<String> {
        if [&self.temporary, &self.data].iter().any(|other| path.starts_with(other)) {
            return None;
        }
        let inside = small(path.strip_prefix(&self.home).ok()?);
        let is_in =
            |folder: &&str| inside.strip_prefix(*folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        if DRIVES.iter().any(is_in) {
            return None;
        }
        LOGINS.iter().find(|login| is_in(login)).map(ToString::to_string)
    }

    /// The hidden entry of the home folder that a path is in: a new program brings a new one.
    fn hidden(&self, path: &Path) -> Option<String> {
        let inside = small(path.strip_prefix(&self.home).ok()?);
        let first = inside.split('/').next()?;
        let is_kept = first.starts_with('.') || ["appdata", "library"].contains(&first);
        let is_open = path.starts_with(&self.temporary) || DRIVES.iter().any(|drive| inside.starts_with(drive));
        (is_kept && !is_open).then(|| first.into())
    }
}

fn holds_logins(login: &str, path: &Path) -> Error {
    let why = format!(
        "a paired device does not read credential files (the home folder's {login} holds logins); open {} on the owner's machine",
        path.display()
    );
    Error::Because(why, json!({ "path": path, "expected": format!("a path outside the home folder's {login}") }))
}

/// Whether an agent keeps a login there, wherever its variables and its accounts put it.
fn is_login(app: &'static App, path: &Path, leads: &Path, adding: bool) -> Result<bool> {
    let logins = kept::logins(app, adding)?;
    Ok(logins.folders.iter().any(|folder| path.starts_with(folder) || leads.starts_with(real(folder)))
        || logins.files.iter().any(|file| path == file || leads == real(file)))
}

/// A path in small letters, with `/`.
fn small(path: &Path) -> String {
    path.iter().map(|part| part.to_string_lossy().to_lowercase()).collect::<Vec<_>>().join("/")
}

fn is_one_of(names: &[&str], name: &std::ffi::OsStr) -> bool {
    names.iter().any(|known| name.eq_ignore_ascii_case(known))
}

/// Whether a file of this name holds a password, a token or a key. An example of one does not.
fn is_secret(name: &str) -> bool {
    const NAMES: [&str; 13] = [
        ".envrc",
        ".dev.vars",
        ".netrc",
        "_netrc",
        ".npmrc",
        ".pypirc",
        ".pgpass",
        ".htpasswd",
        ".git-credentials",
        ".credentials.json",
        "credentials",
        "credentials.json",
        ".env",
    ];
    const ENDS: [&str; 10] =
        [".tfvars", ".tfstate", ".tfstate.backup", ".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".kdbx"];
    let name = name.to_lowercase();
    let key = name.strip_suffix(".pub").unwrap_or(&name).strip_prefix("id_");
    let is_env = name.strip_prefix(".env.").is_some_and(|rest| {
        let last = rest.rsplit('.').next().unwrap_or_default();
        rest.split('.').all(|part| !part.is_empty()) && !["example", "sample", "template"].contains(&last)
    });
    NAMES.contains(&&*name)
        || is_env
        || key.is_some_and(|key| ["rsa", "dsa", "ecdsa", "ed25519"].contains(&key))
        || ENDS.iter().any(|end| name.strip_suffix(end).is_some_and(|start| !start.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_tells_a_secret() {
        for name in
            [".env", ".env.local", ".ENV.production.local", "id_ed25519", "id_rsa.pub", "a.pem", "x.tfstate.backup"]
        {
            assert!(is_secret(name), "{name}");
        }
        for name in [".env.example", ".env.local.sample", "env", ".environment", ".pem", "id_card", "a.tfvars.example"]
        {
            assert!(!is_secret(name), "{name}");
        }
    }

    #[test]
    fn the_home_folder_keeps_its_logins() {
        let home = PathBuf::from("/people/one");
        let rules = Rules {
            cwd: home.clone(),
            roots: vec![],
            data: home.join(".local/share/boite2"),
            temporary: "/tmp".into(),
            home: home.clone(),
        };
        for (path, login, hidden) in [
            (".codex/auth.json", Some(".codex"), Some(".codex")),
            (".config/gh/hosts.yml", Some(".config/gh"), Some(".config")),
            (".config/nvim/init.lua", None, Some(".config")),
            (".worktrees/site/a.ts", None, Some(".worktrees")),
            ("Library/Keychains/a", Some("library"), Some("library")),
            ("Library/CloudStorage/Drive/a", None, None),
            (".local/share/boite2/worktrees/a", None, Some(".local")),
            ("notes/todo.md", None, None),
        ] {
            assert_eq!(rules.login_of(&home.join(path)).as_deref(), login, "{path}");
            assert_eq!(rules.hidden(&home.join(path)).as_deref(), hidden, "{path}");
        }
    }
}
