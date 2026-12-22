//! Short commands: `git status` and the like, run by whoever needs the answer.

use crate::os::Group;
use anyhow::{Context, Result, bail};
use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;

/// How a command ended, and what it said.
pub struct Finished {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Finished {
    /// Its output, or its complaint as the error.
    pub fn text(self) -> Result<String> {
        if self.ok { Ok(self.stdout) } else { bail!("{}", self.stderr.trim()) }
    }
}

/// The program a name stands for: the first one `PATH` leads to.
pub fn locate(name: &str) -> Option<PathBuf> {
    let folders = env::var_os("PATH")?;
    env::split_paths(&folders)
        .flat_map(|folder| crate::os::names(name).map(move |name| folder.join(name)))
        .find(|path| crate::os::is_program(path))
}

/// Runs a command to its end, which `limit` puts a term to. It reads nothing and never shows a window.
pub async fn command(cwd: &Path, program: &str, args: &[&str], limit: Duration) -> Result<Finished> {
    let mut command = Command::new(program);
    command.args(args).current_dir(cwd).stdin(Stdio::null()).kill_on_drop(true);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let (child, group) = Group::spawn(&mut command).with_context(|| format!("could not run {program}"))?;
    let Ok(output) = tokio::time::timeout(limit, child.wait_with_output()).await else {
        group.end();
        bail!("{program} was still running after {} s", limit.as_secs());
    };
    let output = output?;
    Ok(Finished {
        ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}
