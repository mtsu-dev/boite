//! Short commands: `git status` and the like, run by whoever needs the answer.

use crate::os::Group;
use anyhow::{Context, Result, bail};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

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
    command.args(args).current_dir(cwd);
    let output = run(command, &[], limit).await?;
    Ok(Finished {
        ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// The same for a command that wants more than arguments: it reads `input`, and its output is bytes. What it started
/// goes with it when it takes too long.
pub async fn run(mut command: Command, input: &[u8], limit: Duration) -> Result<Output> {
    let program = command.as_std().get_program().to_string_lossy().into_owned();
    command.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() });
    command.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let (mut child, group) = Group::spawn(&mut command).with_context(|| format!("could not run {program}"))?;
    let (mut out, mut err) = (child.stdout.take().expect("it is piped"), child.stderr.take().expect("it is piped"));
    let (mut stdout, mut stderr, stdin) = (vec![], vec![], child.stdin.take());
    let feed = async move {
        // One that ends before it read everything says why itself.
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(input).await;
        }
    };
    let work = async { tokio::join!(feed, child.wait(), out.read_to_end(&mut stdout), err.read_to_end(&mut stderr)) };
    let Ok((_, status, out, err)) = timeout(limit, work).await else {
        group.end();
        // One that waits for a person has said what for, at once.
        let said = [stdout, stderr].map(|said| String::from_utf8_lossy(&said[..said.len().min(2048)]).into_owned());
        bail!("{program} was still running after {} s. {}", limit.as_secs(), said.join("\n").trim());
    };
    out.and(err)?;
    Ok(Output { status: status?, stdout, stderr })
}
