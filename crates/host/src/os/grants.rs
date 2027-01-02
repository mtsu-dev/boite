//! What a fenced agent may open, which each system then holds it to. Where one cannot, nothing starts.

use super::Fence;
use std::{
    collections::BTreeSet,
    env, fs, io,
    path::{Path, PathBuf},
};

/// The tools a project is built with, wherever a person has them.
const TOOLS: [&str; 5] = ["node", "bun", "cargo", "rustc", "rustup"];
const SYSTEM: [&str; 15] = [
    "/usr",
    "/bin",
    "/lib",
    "/lib64",
    "/sbin",
    "/etc/ld.so.cache",
    "/etc/localtime",
    "/etc/ssl/certs",
    "/etc/hosts",
    "/etc/nsswitch.conf",
    "/etc/resolv.conf",
    "/etc/passwd",
    "/dev/urandom",
    "/dev/random",
    "/dev/zero",
];
const MODULES: &str = "node_modules";

/// All that it can read, and what of that it can change. The names of the other files are no secret.
pub struct Grants {
    pub read: BTreeSet<PathBuf>,
    pub write: Vec<PathBuf>,
}

impl Grants {
    pub fn of(fence: &Fence) -> Result<Self, String> {
        let real = |path: &Path| crate::real(path).map_err(|error| told(path, &error));
        let (cwd, home) = (real(&fence.cwd)?, real(&fence.home)?);
        // An account that came from another Boite is still in the folder of that one.
        let its_data = home.ancestors().nth(2).unwrap_or(&home).to_owned();
        let data = [real(&fence.data)?, its_data];
        let holds = |inside: &Path| inside.starts_with(&cwd);
        let is_theirs = data.iter().any(|data| holds(data) || cwd.starts_with(data) && !fence.is_ours);
        if fence.home.is_symlink() || env::home_dir().is_some_and(|person| holds(&person)) || is_theirs {
            return Err("dsh requires an isolated account and a project outside the Boite data directory".into());
        }
        let program = real(Path::new(&fence.program))?;
        // What it is made of is beside it.
        let modules = program.ancestors().filter(|folder| folder.ends_with(MODULES)).last();
        let runtime = modules.unwrap_or(&program).to_owned();
        if data.iter().any(|data| data.starts_with(&runtime)) {
            return Err("Install dsh outside the Boite data directory".into());
        }
        let tools = TOOLS.iter().filter_map(|name| crate::locate(name));
        let others = tools.chain(SYSTEM.iter().map(PathBuf::from)).filter_map(|path| crate::real(path).ok());
        let mut read: BTreeSet<_> = others.filter(|path| !data.iter().any(|data| touch(path, data))).collect();
        read.extend([runtime, real(&fence.boite)?]);
        let mut write = vec![cwd, home, real(&fence.scratch)?, "/dev/null".into()];
        // Of the project as Boite knows it: never what a file in the folder of the agent leads to.
        let kept = fence.project.as_ref().and_then(|project| Some(crate::real(project).ok()?.join(".git")));
        let is_folder = |path: &PathBuf| fs::symlink_metadata(path).is_ok_and(|about| about.is_dir());
        write.extend(kept.filter(|kept| is_folder(kept) && !data.iter().any(|data| touch(kept, data))));
        Ok(Self { read, write })
    }
}

/// Node reads the settings of OpenSSL before it runs anything, and stops when it may not: it is given empty ones.
pub fn openssl() -> Vec<(String, Option<String>)> {
    vec![("OPENSSL_CONF".into(), Some("/dev/null".into()))]
}

/// Whether one of two folders is in the other.
fn touch(one: &Path, other: &Path) -> bool {
    one.starts_with(other) || other.starts_with(one)
}

pub fn told(path: &Path, error: &io::Error) -> String {
    format!("{}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_reaches_its_project_and_its_account_and_nothing_of_the_others() {
        let root = crate::real(env::temp_dir()).unwrap().join(format!("boite-fence-{}", std::process::id()));
        let folder = |name: &str| {
            let path = root.join(name);
            fs::create_dir_all(&path).unwrap();
            path
        };
        let program = folder("lib/node_modules/@deepseek-ai/dsh/lib").join("bin.js");
        fs::write(&program, "").unwrap();
        let fence = Fence {
            program: program.to_string_lossy().into_owned(),
            args: vec![],
            cwd: folder("tree"),
            project: Some(folder("project")),
            is_ours: false,
            home: folder("data/accounts/one"),
            scratch: folder("data/dsh/thr"),
            data: folder("data"),
            boite: program.clone(),
            launcher: None,
        };
        folder("project/.git");
        let grants = Grants::of(&fence).unwrap();
        assert!(grants.read.contains(&root.join("lib/node_modules")));
        let written: Vec<_> = grants.write.iter().filter_map(|path| path.strip_prefix(&root).ok()).collect();
        assert_eq!(written, ["tree", "data/accounts/one", "data/dsh/thr", "project/.git"].map(Path::new));
        // Its folder holds the data of Boite, or the other way round.
        for cwd in [&root, &root.join("data"), &root.join("data/dsh")] {
            assert!(Grants::of(&Fence { cwd: cwd.clone(), ..fence.clone() }).is_err(), "{}", cwd.display());
        }
        let ours = Fence { cwd: folder("data/incognito/one"), is_ours: true, ..fence.clone() };
        assert!(Grants::of(&ours).is_ok() && Grants::of(&Fence { cwd: root.join("data"), ..ours }).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
