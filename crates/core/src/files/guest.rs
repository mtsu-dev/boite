//! What a paired device may have of the files of a conversation: a phone that is lost or lent carries no login away.

use super::place::real;
use crate::{
    App, accounts,
    error::{Error, Result, refuse},
    router::Ctx,
    worktrees,
};
use api::{ThreadId, projects::Project, threads::Thread};
use std::{
    env,
    path::{Path, PathBuf},
};

/// What the programs of a person keep their logins and keys in, in the home folder. `AppData` and `Library` hold those
/// of every program there.
const LOGINS: &[&str] = &[
    ".aws",
    ".azure",
    ".cache/opencode-v2",
    ".cargo",
    ".claude",
    ".claude.json",
    ".codex",
    ".config/chromium",
    ".config/gcloud",
    ".config/gh",
    ".config/google-chrome",
    ".config/muse",
    ".config/opencode",
    ".config/opencode-v2",
    ".config/rclone",
    ".copilot",
    ".cursor",
    ".docker",
    ".dsh",
    ".gemini",
    ".git-credentials",
    ".gnupg",
    ".grok",
    ".hermes",
    ".kimi",
    ".kube",
    ".local/share/keyrings",
    ".local/share/muse",
    ".local/share/opencode",
    ".local/share/opencode-v2",
    ".local/state/muse",
    ".local/state/opencode-v2",
    ".mozilla",
    ".netrc",
    ".npmrc",
    ".password-store",
    ".pi",
    ".qwen",
    ".ssh",
    ".vibe",
    "appdata",
    "library",
];
/// What macOS keeps of a cloud in `Library`.
const CLOUDS: [&str; 2] = ["library/cloudstorage", "library/mobile documents"];

/// Folders and files that hold keys wherever they are.
const FOLDERS: [&str; 7] = [".git", ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker"];
const FILES: [&str; 12] = [
    ".credentials.json",
    ".dev.vars",
    ".envrc",
    ".git-credentials",
    ".htpasswd",
    ".netrc",
    ".npmrc",
    ".pgpass",
    ".pypirc",
    "_netrc",
    "credentials",
    "credentials.json",
];
const ENDS: [&str; 10] =
    [".tfvars", ".tfstate", ".tfstate.backup", ".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".kdbx"];

/// Whether a folder is in one that holds logins, or has one in it.
pub fn holds_logins(app: &'static App, folder: &Path) -> bool {
    let folder = real(folder);
    let home = real(&env::home_dir().unwrap_or_default());
    let known = LOGINS.iter().map(|login| home.join(login)).chain([real(&app.dir)]);
    login(app, &home, &folder).is_some()
        || known.chain(homes(app)).any(|login| folder.starts_with(&login) || login.starts_with(&folder))
}

/// The folder of the home folder that holds the login a path leads to.
fn login(app: &'static App, home: &Path, path: &Path) -> Option<&'static str> {
    if path.starts_with(real(&env::temp_dir())) || path.starts_with(real(&app.dir)) {
        return None;
    }
    let path = path.strip_prefix(home).ok()?.to_string_lossy().replace('\\', "/").to_lowercase();
    let is_in = |folder: &&str| path.strip_prefix(*folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    if CLOUDS.iter().any(&is_in) { None } else { LOGINS.iter().copied().find(is_in) }
}

/// The folders where the agents here have their logins, wherever a person moved them.
fn homes(app: &'static App) -> Vec<PathBuf> {
    accounts::homes(app).unwrap_or_default().iter().map(|home| real(home)).collect()
}

/// Whether the caller may have a file of a conversation. The device of a guest has it where that conversation belongs:
/// in its project or in a worktree of it, and never one that holds a login.
pub fn allowed(ctx: Ctx, thread: ThreadId, path: &Path) -> Result<()> {
    if !ctx.caller.is_guest() {
        return Ok(());
    }
    let (cwd, roots) = ctx.app.read(|view| {
        let thread = view.find::<Thread>(thread)?.ok_or_else(|| Error::missing("conversation", thread))?;
        let project = thread.project_id.map(|project| view.find::<Project>(project)).transpose()?.flatten();
        let roots = match &project {
            Some(project) => vec![real(Path::new(&project.path)), real(&worktrees::root(view, project)?)],
            None => vec![],
        };
        Ok::<_, Error>((real(Path::new(&thread.cwd)), roots))
    })?;
    let shown = path.display();
    if !roots.iter().any(|root| cwd.starts_with(root)) {
        refuse!(
            "A paired device reads only inside the project of a conversation or its worktrees, not {}.",
            cwd.display()
        );
    }
    let data = real(&ctx.app.dir);
    let is_kept = |path: &Path| {
        let own = |root: &&PathBuf| **root != data && root.starts_with(&data) && path.starts_with(root);
        path.starts_with(&data) && !roots.iter().any(|root| own(&root))
    };
    let home = real(&env::home_dir().unwrap_or_default());
    let homes = homes(ctx.app);
    // A name says what a file was, even where a link of today leads elsewhere.
    for path in [path, &real(path)] {
        if is_kept(path) {
            refuse!("A paired device does not read Boite's data folder: {shown}.");
        }
        if let Some(login) = login(ctx.app, &home, path) {
            refuse!(
                "A paired device does not read credential files (the home folder's {login} holds logins): open {shown} \
                 on the machine itself."
            );
        }
        if homes.iter().any(|home| path.starts_with(home))
            || (roots.iter().any(|root| home.starts_with(root)) && is_hidden(&home, path))
            || holds_keys(path.strip_prefix(&cwd).unwrap_or(path))
        {
            refuse!("A paired device does not read credential files: open {shown} on the machine itself.");
        }
    }
    Ok(())
}

/// What is hidden in a home folder may hold the login of a program that nobody here knows.
fn is_hidden(home: &Path, path: &Path) -> bool {
    let inside = path.strip_prefix(home).ok().and_then(|inside| inside.iter().next());
    inside.is_some_and(|name| name.to_string_lossy().starts_with('.')) && !path.starts_with(real(&env::temp_dir()))
}

/// Whether a path in the folder of a conversation is that of a key or a token, by its names. The templates that a
/// project shares have none.
fn holds_keys(path: &Path) -> bool {
    let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy().to_lowercase()).collect();
    let Some(name) = parts.last() else { return false };
    let template = |part: &str| matches!(part, "" | "example" | "sample" | "template");
    let is_env = name.strip_prefix(".env").is_some_and(|rest| {
        rest.is_empty() || rest.strip_prefix('.').is_some_and(|rest| !rest.split('.').any(template))
    });
    let key = name.strip_suffix(".pub").unwrap_or(name).strip_prefix("id_");
    parts.iter().any(|part| FOLDERS.contains(&&**part))
        || is_env
        || FILES.contains(&&**name)
        || key.is_some_and(|kind| matches!(kind, "rsa" | "dsa" | "ecdsa" | "ed25519"))
        || ENDS.iter().any(|end| name.strip_suffix(end).is_some_and(|stem| !stem.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_known_by_its_name() {
        for name in
            [".env", ".ENV.local", "a/.git/config", "id_rsa", "id_ed25519.pub", "b/server.pem", "x.tfstate.backup"]
        {
            assert!(holds_keys(Path::new(name)), "{name}");
        }
        for name in [
            "",
            ".env.example",
            ".env.local.sample",
            ".environment",
            "a.tfvars.example",
            "keys.md",
            ".pem",
            ".gitignore",
        ] {
            assert!(!holds_keys(Path::new(name)), "{name}");
        }
    }
}
