//! The walls of a closed room on Linux: bubblewrap, which needs no rights, and a [filter](super::filter) of what may be
//! asked of the kernel. Never `sudo`, never a program that borrows rights, never a weaker room.

use super::filter::filter;
use crate::{
    command::{Captured, capture, locate},
    os::{Look, look},
    sandbox::{Room, overlap},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;

/// The oldest that has what is asked of it here.
const OLDEST: [u32; 3] = [0, 13, 1];
/// What everybody may read of a system.
const PUBLIC: [&str; 8] =
    ["/usr/bin", "/usr/lib", "/usr/lib64", "/usr/include", "/usr/share", "/lib", "/lib64", "/bin"];
const VARIABLES: [(&str, &str); 11] = [
    ("PATH", "/usr/bin:/bin"),
    ("HOME", "/home/tool"),
    ("TMPDIR", "/tmp"),
    ("XDG_CONFIG_HOME", "/home/tool/.config"),
    ("XDG_CACHE_HOME", "/home/tool/.cache"),
    ("XDG_DATA_HOME", "/home/tool/.local/share"),
    ("LANG", "C.UTF-8"),
    ("LC_ALL", "C.UTF-8"),
    ("CI", "1"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
];
/// Says yes from inside when the walls hold: it sees a system and its folder, and cannot make a room of its own.
const TRY: &str = "test -r /proc/self/status && test -d \"$HOME\" && test -w . && command -v unshare >/dev/null \
                   && ! unshare -Ur true 2>/dev/null && printf protected-native-ready";
const PATIENCE: Duration = Duration::from_secs(20);

pub struct Walls {
    bwrap: PathBuf,
    /// What tells the launcher from another that takes its place.
    seen: Look,
    filter: PathBuf,
}

impl Walls {
    pub fn are_there() -> bool {
        launcher().is_some_and(|path| path.exists())
    }

    pub async fn raise(room: &Room) -> Result<Self> {
        let public = |path: &Path| PUBLIC.iter().any(|public| overlap(Path::new(public), path));
        if room.secrets.iter().any(|secret| public(secret)) {
            bail!(
                "execution.credentialPaths: credential files cannot overlap the public system toolchain; use an isolated toolchain"
            );
        }
        ensure!(!public(&room.shown_at), "execution.checkout: project must be outside the public system toolchain");
        let bwrap = launcher().context("execution.linux.bwrap: bubblewrap >= 0.13.1 is required; install the userspace helper described in docs/internals/contacts.md")?;
        let bwrap = bwrap.canonicalize().context("execution.linux.bwrap: the launcher cannot be found")?;
        let (seen, mode) = (look(&bwrap)?, fs::metadata(&bwrap)?.permissions().mode());
        if !seen.is_file() || mode & 0o111 == 0 || mode & 0o6000 != 0 {
            bail!("execution.linux.bwrap: expected an executable without setuid/setgid permissions");
        }
        let mut version = Command::new(&bwrap);
        version.arg("--version").current_dir(&room.scratch);
        let (code, said, _) = answer(version).await?;
        let is_recent = said.trim_end().strip_prefix("bubblewrap ").and_then(numbers).is_some_and(|it| it >= OLDEST);
        ensure!(code == Some(0) && is_recent, "execution.linux.bwrap: expected maintained bubblewrap >= 0.13.1");
        let walls = Self { bwrap, seen, filter: room.scratch.join("tool-seccomp.bpf") };
        let mut file = fs::File::options().write(true).create_new(true).mode(0o400).open(&walls.filter)?;
        std::io::Write::write_all(&mut file, &filter()?)?;
        drop(file);
        let args = ["-c".into(), TRY.into()];
        let (code, said, wrong) = answer(walls.command(room, "/bin/sh", &args, &room.shown_at, &room.folder)?).await?;
        if code != Some(0) || said != "protected-native-ready" {
            let (code, wrong) = (code.map_or("signal".into(), |code| code.to_string()), wrong.trim());
            bail!(
                "execution.linux.namespaces: native protected launch failed (exit {code}): {wrong}; no unprotected fallback"
            );
        }
        Ok(walls)
    }

    pub fn command(&self, room: &Room, program: &str, args: &[String], cwd: &Path, _real: &Path) -> Result<Command> {
        ensure!(look(&self.bwrap)? == self.seen, "execution.linux.bwrap: captured launcher changed");
        // The shell opens the filter and hands it on by its number. What it is given is data to it, and runs only
        // once the walls stand.
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec 3<\"$1\"; shift; exec \"$@\"", "boite-tool-bootstrap"]);
        command.arg(&self.filter).arg(&self.bwrap);
        command.args(["--unshare-all", "--unshare-user", "--unshare-pid", "--unshare-net", "--seccomp", "3"]);
        command.args(["--new-session", "--die-with-parent", "--cap-drop", "ALL", "--hostname", "boite-tool"]);
        command.arg("--clearenv");
        for path in PUBLIC.map(Path::new) {
            // A system whose `/bin` is a link keeps it so.
            match path.canonicalize() {
                Ok(real) if real == path => command.arg("--ro-bind").args([path, path]),
                Ok(real) => command.arg("--symlink").args([real.as_path(), path]),
                Err(_) => continue,
            };
        }
        command.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--dir", "/home/tool"]);
        command.arg("--bind").args([&room.folder, &room.shown_at]);
        for file in &room.fixed {
            command.arg("--ro-bind").args([room.folder.join(file), room.shown_at.join(file)]);
        }
        VARIABLES.iter().for_each(|(name, value)| {
            command.args(["--setenv", name, value]);
        });
        command.arg("--chdir").arg(cwd).arg("--").arg(program).args(args);
        command.current_dir(&room.scratch).env_clear().envs(VARIABLES);
        Ok(command)
    }

    pub fn fall(&self) -> Result<()> {
        Ok(())
    }
}

fn launcher() -> Option<PathBuf> {
    env::var_os("BOITE_BWRAP_PATH").filter(|path| !path.is_empty()).map(PathBuf::from).or_else(|| locate("bwrap"))
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let numbers = version.split('.').map(|number| number.parse().ok()).collect::<Option<Vec<_>>>()?;
    numbers.try_into().ok()
}

/// How a command of ours ended, and what it said.
async fn answer(command: Command) -> Result<(Option<i32>, String, String)> {
    let Captured { status, stdout, stderr, .. } = capture(command, &[], PATIENCE, 64 << 10, || {}).await?;
    let text = |said: Vec<u8>| String::from_utf8_lossy(&said).into_owned();
    Ok((status.and_then(|status| status.code()), text(stdout), text(stderr)))
}
