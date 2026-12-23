//! Short commands: `git status` and the like, run by whoever needs the answer.

use crate::os::Group;
use anyhow::{Context, Result, bail};
use std::{
    env, io,
    path::{Path, PathBuf},
    process::{ExitStatus, Output, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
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
    places(name).next()
}

/// The same for what is started with arguments of its own, which `cmd` would take apart: the scripts that start a
/// program on Windows are passed over. The error is the first of them, if there is nothing else of that name.
pub fn locate_program(name: &str) -> Result<PathBuf, Option<PathBuf>> {
    places(name).find(|path| !crate::os::is_script(path)).ok_or_else(|| locate(name))
}

fn places(name: &str) -> impl Iterator<Item = PathBuf> {
    let folders = env::var_os("PATH").unwrap_or_default();
    let folders: Vec<_> = env::split_paths(&folders).collect();
    let all = folders.into_iter().flat_map(move |folder| crate::os::names(name).map(move |name| folder.join(name)));
    all.filter(|path| crate::os::is_program(path))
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
pub async fn run(command: Command, input: &[u8], limit: Duration) -> Result<Output> {
    let program = command.as_std().get_program().to_string_lossy().into_owned();
    let Captured { status, stdout, stderr, .. } = capture(command, input, limit, usize::MAX, || {}).await?;
    let Some(status) = status else {
        // One that waits for a person has said what for, at once.
        let said = [stdout, stderr].map(|said| String::from_utf8_lossy(&said[..said.len().min(2048)]).into_owned());
        bail!("{program} was still running after {} s. {}", limit.as_secs(), said.join("\n").trim());
    };
    Ok(Output { status, stdout, stderr })
}

/// How far a command came.
pub struct Captured {
    /// `None` for one that was still running at its limit.
    pub status: Option<ExitStatus>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// It said more than was wanted.
    pub is_cut: bool,
}

/// Runs a command for whoever waits for it: all it started ends with it at its limit, and when nobody waits any more.
/// Of each output it keeps the first `most` bytes. `started` is called once it runs.
pub async fn capture(
    mut command: Command,
    input: &[u8],
    limit: Duration,
    most: usize,
    started: impl FnOnce(),
) -> Result<Captured> {
    let program = command.as_std().get_program().to_string_lossy().into_owned();
    command.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() });
    command.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let (mut child, group) = Group::spawn(&mut command, None).with_context(|| format!("could not run {program}"))?;
    let mut group = Leash(Some(group));
    started();
    let (out, err) = (child.stdout.take().expect("it is piped"), child.stderr.take().expect("it is piped"));
    let (mut stdout, mut stderr, stdin) = (vec![], vec![], child.stdin.take());
    let feed = async move {
        // One that ends before it read everything says why itself.
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(input).await;
        }
    };
    let work = async { tokio::join!(feed, child.wait(), keep(out, &mut stdout, most), keep(err, &mut stderr, most)) };
    let (status, is_cut) = match timeout(limit, work).await {
        Ok((_, status, out, err)) => {
            // What it leaves behind on purpose may stay.
            group.0 = None;
            (Some(status?), out? | err?)
        }
        Err(_) => (None, false),
    };
    Ok(Captured { status, stdout, stderr, is_cut })
}

/// Ends what is left of a command, unless it is let go.
struct Leash(Option<Group>);

impl Drop for Leash {
    fn drop(&mut self) {
        if let Some(group) = &self.0 {
            group.end();
        }
    }
}

/// Reads all there is, or its writer would wait, and keeps the start of it. Gives whether there was more.
async fn keep(mut from: impl AsyncRead + Unpin, kept: &mut Vec<u8>, most: usize) -> io::Result<bool> {
    let mut piece = vec![0; 16 << 10];
    let mut is_cut = false;
    loop {
        match from.read(&mut piece).await? {
            0 => return Ok(is_cut),
            read => {
                let room = read.min(most - kept.len());
                kept.extend_from_slice(&piece[..room]);
                is_cut |= room < read;
            }
        }
    }
}
