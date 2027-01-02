//! What a paired device reads of this machine: the folder of a conversation where Boite keeps its work, and no login or
//! key in it. A phone that is lost or lent carries none away.

use super::place::{folder, landing, real};
use crate::{
    App,
    accounts::share,
    error::{Error, Result},
    router::Ctx,
    worktrees,
};
use api::{ThreadId, accounts::Account, projects::Project, threads::Thread};
use host::task::spawn_blocking;
use serde_json::json;
use std::{
    collections::HashMap,
    env,
    ffi::OsStr,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// Folders of the home folder that hold the logins of one program each, whatever folder around them is a project.
const STORES: [&str; 32] = [
    ".codex",
    ".claude",
    ".dsh",
    ".gemini",
    ".grok",
    ".hermes",
    ".pi",
    ".vibe",
    ".password-store",
    ".mozilla",
    ".config/gh",
    ".config/rclone",
    ".config/google-chrome",
    ".config/chromium",
    ".config/muse",
    ".local/share/muse",
    ".local/state/muse",
    ".config/opencode",
    ".local/share/opencode",
    ".config/opencode-v2",
    ".local/share/opencode-v2",
    ".local/state/opencode-v2",
    ".cache/opencode-v2",
    ".local/share/keyrings",
    "AppData/Local/hermes",
    "AppData/Roaming/GitHub CLI",
    "AppData/Roaming/Mozilla/Firefox",
    "AppData/Local/Google/Chrome/User Data",
    "AppData/Local/Chromium/User Data",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Chromium",
    "Library/Application Support/Firefox",
];
/// More of those. No project is made of one or inside one, by a device or for it. `AppData` and `Library` are whole:
/// every program of Windows and macOS keeps its logins there.
const LOGINS: [&str; 10] =
    [".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".cargo", ".config/gcloud", "AppData", "Library"];
/// Folders that hold keys wherever they are.
const KEYS: [&str; 7] = [".git", ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker"];
/// Files that hold keys. An example of one, such as `.env.example`, does not.
const FILES: [&str; 12] = [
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
];
const ENDINGS: [&str; 10] =
    [".tfvars", ".tfstate", ".tfstate.backup", ".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".kdbx"];
/// What cloud drives are called in the `Library` of macOS.
const DRIVES: [&str; 2] = ["cloudstorage", "mobile documents"];

/// Where this machine keeps what no device may carry away.
struct Kept {
    /// What Boite itself keeps.
    data: PathBuf,
    home: PathBuf,
    temporary: PathBuf,
    /// Folders of logins, by both the name and the place it leads to.
    stores: Vec<PathBuf>,
    /// Files that hold one, and nothing beside them.
    files: Vec<PathBuf>,
}

/// Whoever reads the folder of a conversation, and what they are kept from there.
#[derive(Clone)]
pub struct Reader(Option<Arc<Guest>>);

struct Guest {
    thread: ThreadId,
    base: PathBuf,
    /// The project of the conversation, and where its worktrees are.
    roots: Vec<PathBuf>,
    kept: Kept,
}

/// The folder a conversation works in, and what whoever asks may read there. Refuses a device when that conversation
/// works elsewhere than in its project.
pub async fn folder_for(ctx: Ctx, thread: ThreadId) -> Result<(PathBuf, Reader)> {
    let cwd = folder(ctx.app, thread).await?;
    let guest = if ctx.caller.is_guest() {
        let cwd = cwd.clone();
        Some(Arc::new(spawn_blocking(move || Guest::of(ctx.app, thread, &cwd)).await??))
    } else {
        None
    };
    Ok((cwd, Reader(guest)))
}

impl Reader {
    /// Refuses what this reader is kept from. What is outside of the folder is for whoever reads it to refuse.
    pub fn may(&self, path: &Path) -> Result<()> {
        let Some(guest) = &self.0 else { return Ok(()) };
        match landing(path).filter(|target| target.starts_with(&guest.base)) {
            Some(target) => guest.check(&target, path),
            None => Ok(()),
        }
    }

    /// The same for a file as the last commit has it. Git goes by the name in there, and not by where a link of today
    /// leads: `.aws/notes` is what it was when `.aws` leads to a folder like any other since. `relative` is from the
    /// folder of the conversation.
    pub fn may_recall(&self, relative: &str) -> Result<()> {
        let Some(guest) = &self.0 else { return Ok(()) };
        let recorded = guest.base.join(relative);
        // Where a link to nothing leads, nobody knows.
        for target in [Some(recorded.clone()), landing(&recorded)] {
            let Some(target) = target.filter(|target| target.starts_with(&guest.base)) else {
                let why = "it is outside the thread's working directory";
                return Err(guest.refusal(format!("a paired device does not read {relative} at HEAD: {why}")));
            };
            guest.check(&target, &recorded)?;
        }
        Ok(())
    }
}

impl Guest {
    fn of(app: &'static App, thread: ThreadId, cwd: &Path) -> Result<Self> {
        let roots = app.read(|view| {
            let project = view.get::<Thread>(thread)?.project_id.map(|id| view.get::<Project>(id)).transpose()?;
            let Some(project) = project else { return Ok(vec![]) };
            Ok(vec![real(Path::new(&project.path)), real(&worktrees::root(view, &project)?)])
        })?;
        let guest = Self { thread, base: real(cwd), roots, kept: Kept::of(app, false)? };
        if !guest.roots.iter().any(|root| guest.base.starts_with(root)) {
            let what = "a paired device reads only inside the thread's project or its worktrees, not";
            return Err(guest.refusal(format!("{what} {}", cwd.display())));
        }
        match guest.kept.login_around(&guest.base) {
            Some(login) => Err(guest.has_login(&login, cwd)),
            None => Ok(guest),
        }
    }

    fn refusal(&self, message: String) -> Error {
        Error::Because(message, json!({ "threadId": self.thread }))
    }

    fn has_login(&self, login: &str, path: &Path) -> Error {
        let why = format!("the home folder's {login} holds logins");
        let expected = format!("a path outside the home folder's {login}");
        Error::Because(
            format!(
                "a paired device does not read credential files ({why}); open {} on the owner's machine",
                path.display()
            ),
            json!({ "threadId": self.thread, "path": path, "expected": expected }),
        )
    }

    /// `target` is where `path` leads, inside the folder of the conversation.
    fn check(&self, target: &Path, path: &Path) -> Result<()> {
        let Kept { data, home, .. } = &self.kept;
        let is_work = |root: &PathBuf| root != data && root.starts_with(data) && target.starts_with(root);
        if target.starts_with(data) && !self.roots.iter().any(is_work) {
            return Err(self.refusal(format!("a paired device does not read boite's data folder: {}", path.display())));
        }
        // Around the home folder everything hidden in it is kept, for a new program brings a new folder. The owner who
        // made a project of something in there meant that.
        let is_around_home = self.roots.iter().chain([&self.base]).any(|root| home.starts_with(root));
        let login = if is_around_home { self.kept.hidden(target) } else { self.kept.login_around(target) };
        if let Some(login) = login {
            return Err(self.has_login(&login, path));
        }
        let inside = target.strip_prefix(&self.base).unwrap_or(target);
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        if self.kept.is_login(path, target) || has_keys(inside) || is_secret(&name) {
            let what = "a paired device does not read credential files; open";
            return Err(self.refusal(format!("{what} {} on the owner's machine", path.display())));
        }
        Ok(())
    }
}

impl Kept {
    /// For a project, the folder right around a login is kept too: a project made of it would be all about that.
    fn of(app: &'static App, is_for_project: bool) -> Result<Self> {
        let home = env::home_dir().unwrap_or_default();
        let mut stores: Vec<_> = STORES.iter().map(|store| home.join(store)).collect();
        let mut files = vec![];
        for provider in app.providers.all() {
            let logins = share::logins(&provider);
            stores.extend(logins.folders);
            for file in logins.files {
                let around = file.parent().filter(|around| is_for_project && *around != logins.home);
                files.extend(around.map(Into::into));
                files.push(file);
            }
        }
        let accounts = app.read(|view| view.rows::<Account>("", []))?;
        stores.extend(accounts.into_iter().filter_map(|account| account.isolation_dir).map(PathBuf::from));
        for paths in [&mut stores, &mut files] {
            let led: Vec<_> = paths.iter().map(|path| real(path)).collect();
            paths.extend(led);
        }
        Ok(Self { data: real(&app.dir), home: real(&home), temporary: real(&env::temp_dir()), stores, files })
    }

    fn is_login(&self, path: &Path, target: &Path) -> bool {
        self.stores.iter().any(|store| path.starts_with(store) || target.starts_with(store))
            || self.files.iter().any(|file| path == file || target == file)
    }

    /// Whether a folder is, or is in, one where logins are.
    fn has_login(&self, folder: &Path, target: &Path) -> bool {
        self.login_around(target).is_some()
            || self.stores.iter().any(|store| folder.starts_with(store) || target.starts_with(store))
    }

    /// Whether a folder is none that a device browses. `target` is where it leads.
    fn is_kept(&self, folder: &Path, target: &Path) -> bool {
        target.starts_with(&self.data) || self.has_login(folder, target) || has_keys(target)
    }

    /// The parts of a path in the home folder, unless nobody keeps a login there.
    fn in_home(&self, target: &Path) -> Option<Vec<String>> {
        let inside = target.strip_prefix(&self.home).ok().filter(|_| !target.starts_with(&self.temporary))?;
        let parts: Vec<_> = parts(inside).collect();
        let is_drive = parts.len() > 1
            && parts[0].eq_ignore_ascii_case("library")
            && DRIVES.iter().any(|drive| parts[1].eq_ignore_ascii_case(drive));
        (!is_drive).then_some(parts)
    }

    /// What is hidden in the home folder and has the target in it.
    fn hidden(&self, target: &Path) -> Option<String> {
        let first = self.in_home(target)?.into_iter().next()?;
        let is_hidden = first.starts_with('.') || ["appdata", "library"].contains(&&*first.to_lowercase());
        is_hidden.then_some(first)
    }

    /// The known folder of logins that has the target in it, whatever is a project. What Boite keeps is looked at apart.
    fn login_around(&self, target: &Path) -> Option<String> {
        let parts = self.in_home(target).filter(|_| !target.starts_with(&self.data))?;
        let is_in = |login: &&&str| {
            let login: Vec<_> = login.split('/').collect();
            login.len() <= parts.len() && login.iter().zip(&parts).all(|(login, part)| part.eq_ignore_ascii_case(login))
        };
        STORES.iter().chain(&LOGINS).find(is_in).map(|login| (*login).into())
    }

    /// The known folder of logins that a folder of the home folder has in it.
    fn login_within(&self, target: &Path) -> Option<&'static str> {
        let is_in_home = target.starts_with(&self.home) && target != self.home;
        STORES.iter().chain(&LOGINS).find(|login| is_in_home && self.home.join(login).starts_with(target)).copied()
    }
}

/// What a caller is told the names of, without any of it being opened: to a device, nothing that it may not read.
pub struct Names(Option<Told>);

struct Told {
    /// The folder they are in, and where it leads.
    folder: PathBuf,
    base: PathBuf,
    kept: Kept,
}

impl Names {
    pub fn of(ctx: Ctx, folder: &Path) -> Result<Self> {
        if !ctx.caller.is_guest() {
            return Ok(Self(None));
        }
        Ok(Self(Some(Told { folder: folder.into(), base: real(folder), kept: Kept::of(ctx.app, false)? })))
    }

    /// Refuses a folder that is or is in one of logins. The home folder is none: what a device may add is in there.
    pub fn may_browse(&self, folder: &Path) -> Result<()> {
        let Some(Told { kept, .. }) = &self.0 else { return Ok(()) };
        if kept.is_kept(folder, &real(folder)) {
            let expected = "a folder outside boite's data folder and the folders that hold logins";
            return Err(Error::Because(
                format!("a paired device does not browse {}; open it on the owner's machine", folder.display()),
                json!({ "field": "path", "path": folder, "reason": "device-kept", "expected": expected }),
            ));
        }
        Ok(())
    }

    /// Whether a folder that is in this one, and no link, is named. Nothing looks at it: a drive of the network that
    /// answers no more would hold up all the others.
    pub fn has_folder(&self, name: &OsStr) -> bool {
        let Some(Told { folder, base, kept }) = &self.0 else { return true };
        !kept.is_kept(&folder.join(name), &base.join(name))
    }

    /// The files of a project that are named, given from its folder. Each folder is looked at once.
    pub fn filter<'a>(&self) -> impl FnMut(&'a str) -> bool {
        let mut folders = HashMap::<&str, bool>::new();
        move |file| {
            let Some(told) = &self.0 else { return true };
            let (folder, name) = file.rsplit_once('/').unwrap_or(("", file));
            *folders.entry(folder).or_insert_with(|| told.has(folder))
                && !is_secret(name)
                && ![&told.folder, &told.base].iter().any(|root| told.kept.files.contains(&root.join(file)))
        }
    }
}

impl Told {
    /// The same rules as [`Guest::check`], for a project.
    fn has(&self, folder: &str) -> bool {
        let Self { base, kept, .. } = self;
        let target = base.join(folder);
        let is_work = base != &kept.data && base.starts_with(&kept.data);
        let is_hidden = kept.home.starts_with(base) && kept.hidden(&target).is_some();
        (is_work || !target.starts_with(&kept.data))
            && !is_hidden
            && !kept.has_login(&self.folder.join(folder), &target)
            && !has_keys(Path::new(folder))
    }
}

/// Refuses a folder that a device adds as a project, for it would read all of it from then on.
pub fn refuse_project(app: &'static App, folder: &Path) -> Result<()> {
    let kept = Kept::of(app, true)?;
    let target = landing(folder).unwrap_or_else(|| folder.into());
    let shown = folder.display();
    let refuse = |why: String, expected: String| {
        let data = json!({ "field": "path", "path": folder, "reason": "device-kept", "expected": expected });
        Err(Error::Because(format!("a paired device does not add {why}"), data))
    };
    if target.starts_with(&kept.data) {
        let why = format!("boite's data folder, or a folder inside it, as a project: {shown}");
        return refuse(why, "a folder outside boite's data folder".into());
    }
    if kept.home.starts_with(&target) || target.parent().is_none() {
        let why = "the home folder, a folder that contains it or a disk root as a project, since it holds every login";
        let home = kept.home.display();
        return refuse(
            format!("{why} on this machine; add a folder inside it, or add {shown} on the owner's machine"),
            format!("a folder inside {home}, not {home} itself or a parent of it"),
        );
    }
    let keys = "a folder that holds keys or tokens as a project";
    if let Some(login) = kept.login_around(&target).or_else(|| kept.login_within(&target).map(Into::into)) {
        return refuse(
            format!("{keys}: the home folder's {login} holds logins; add {shown} on the owner's machine"),
            format!("a folder outside the home folder's {login}"),
        );
    }
    if kept.is_login(folder, &target) || has_keys(&target) {
        let expected = format!("a folder outside {}", KEYS.join(", "));
        return refuse(format!("{keys}; add {shown} on the owner's machine"), expected);
    }
    Ok(())
}

fn parts(path: &Path) -> impl Iterator<Item = String> {
    path.components().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
        _ => None,
    })
}

fn has_keys(path: &Path) -> bool {
    parts(path).any(|part| KEYS.contains(&&*part.to_lowercase()))
}

fn is_secret(name: &str) -> bool {
    let name = name.to_lowercase();
    let key = name.strip_prefix("id_").map(|key| key.strip_suffix(".pub").unwrap_or(key));
    // `.env.local`, and `.env.example.local` too: only what ends as an example is one.
    let is_settings = name.strip_prefix(".env").is_some_and(|rest| {
        let is_example = [".example", ".sample", ".template"].iter().any(|end| rest.ends_with(end));
        rest.is_empty() || rest.starts_with('.') && !is_example
    });
    is_settings
        || FILES.contains(&&*name)
        || key.is_some_and(|key| ["rsa", "dsa", "ecdsa", "ed25519"].contains(&key))
        || ENDINGS.iter().any(|end| name.strip_suffix(end).is_some_and(|stem| !stem.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_keys_is_known_by_its_name() {
        let secrets = ".env .env.local .ENV.Production .env.example.local .envrc _netrc credentials id_ed25519 id_rsa.pub \
            server.pem Release.JKS main.tfvars terraform.tfstate.backup";
        for name in secrets.split_whitespace() {
            assert!(is_secret(name), "{name}");
        }
        let plain = ".env.example .env.sample .env.template .environment id_card.png key .key.txt pem.rs main.tfvars.example \
            credentials.md";
        for name in plain.split_whitespace() {
            assert!(!is_secret(name), "{name}");
        }
    }

    #[test]
    fn the_logins_of_the_home_folder_are_known_around_and_within() {
        let kept = Kept {
            data: "/home/a/.boite".into(),
            home: "/home/a".into(),
            temporary: "/home/a/AppData/Local/Temp".into(),
            stores: vec![],
            files: vec![],
        };
        for (path, hidden, around) in [
            ("/home/a/work/app", None, None),
            ("/home/a/.ssh/keys", Some(".ssh"), Some(".ssh")),
            ("/home/a/.Config/GH/hosts.yml", Some(".Config"), Some(".config/gh")),
            ("/home/a/.worktrees/app", Some(".worktrees"), None),
            ("/home/a/Library/CloudStorage/Drive/app", None, None),
            ("/home/a/Library/Keychains", Some("Library"), Some("Library")),
            ("/home/a/AppData/Local/Temp/app", None, None),
            ("/home/b/.ssh", None, None),
        ] {
            assert_eq!(kept.hidden(Path::new(path)).as_deref(), hidden, "{path}");
            assert_eq!(kept.login_around(Path::new(path)).as_deref(), around, "{path}");
        }
        assert_eq!(kept.login_within(Path::new("/home/a/.config")), Some(".config/gh"));
        assert_eq!(kept.login_within(Path::new("/home/a/work")), None);
    }
}
