//! Short commands: `git status` and the like, run by whoever needs the answer.

use crate::os::Group;
use anyhow::{Context, Result, bail};
use std::{
    env,
    ffi::OsStr,
    future::Ready,
    io,
    path::{Path, PathBuf},
    process::{ExitStatus, Output, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdout, Command},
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
    within(name, &env::var_os("PATH")?).next()
}

/// The same, on a `PATH` of its own.
pub fn locate_on(name: &str, path: &OsStr) -> Option<PathBuf> {
    within(name, path).next()
}

/// The same for what is started with arguments of its own, which `cmd` would take apart: the scripts that start a
/// program on Windows are passed over. The error is the first of them, if there is nothing else of that name.
pub fn locate_program(name: &str) -> Result<PathBuf, Option<PathBuf>> {
    let path = env::var_os("PATH").unwrap_or_default();
    within(name, &path).find(|path| !crate::os::is_script(path)).ok_or_else(|| locate(name))
}

/// All that a name stands for, the first one first.
pub fn places(name: &str) -> impl Iterator<Item = PathBuf> {
    within(name, &env::var_os("PATH").unwrap_or_default())
}

fn within<'a>(name: &'a str, path: &OsStr) -> impl Iterator<Item = PathBuf> + use<'a> {
    let folders: Vec<_> = env::split_paths(path).collect();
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

/// What a command says first, before it is given anything. Gives what goes in front of its input, or nothing at all when
/// it is to have none.
type Greet = fn(&mut BufReader<ChildStdout>) -> Ready<Option<Vec<u8>>>;

/// Runs a command for whoever waits for it: all it started ends with it at its limit, and when nobody waits any more.
/// Of each output it keeps the first `most` bytes. `started` is called once it runs.
pub async fn capture(
    command: Command,
    input: &[u8],
    limit: Duration,
    most: usize,
    started: impl FnOnce(),
) -> Result<Captured> {
    capture_after(command, input, limit, most, started, None::<Greet>).await
}

/// The same for one that is not given its input before it said something: `greet` reads that.
pub async fn capture_after(
    mut command: Command,
    input: &[u8],
    limit: Duration,
    most: usize,
    started: impl FnOnce(),
    greet: Option<impl AsyncFnOnce(&mut BufReader<ChildStdout>) -> Option<Vec<u8>>>,
) -> Result<Captured> {
    let program = command.as_std().get_program().to_string_lossy().into_owned();
    command.stdin(if input.is_empty() && greet.is_none() { Stdio::null() } else { Stdio::piped() });
    command.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let (mut child, group) = Group::spawn(&mut command, None).with_context(|| format!("could not run {program}"))?;
    let mut group = Leash(Some(group));
    started();
    let (out, err) = (child.stdout.take().expect("it is piped"), child.stderr.take().expect("it is piped"));
    let (mut stdout, mut stderr, stdin) = (vec![], vec![], child.stdin.take());
    let talk = async {
        let mut out = BufReader::new(out);
        let first = match greet {
            Some(greet) => greet(&mut out).await,
            None => Some(vec![]),
        };
        let feed = async move {
            // One that ends before it read everything says why itself.
            if let (Some(mut stdin), Some(first)) = (stdin, first)
                && stdin.write_all(&first).await.is_ok()
            {
                let _ = stdin.write_all(input).await;
            }
        };
        tokio::join!(feed, keep(out, &mut stdout, most)).1
    };
    let work = async { tokio::join!(child.wait(), talk, keep(err, &mut stderr, most)) };
    let (status, is_cut) = match timeout(limit, work).await {
        Ok((status, out, err)) => {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, net::TcpStream, process, thread};
    use tokio::net::TcpListener;

    /// This program again, for one of the tests that others start.
    fn part(name: &str) -> Command {
        let mut command = Command::new(env::current_exe().unwrap());
        command.args(["--ignored", "--exact", "--nocapture"]).arg(format!("command::tests::{name}"));
        command
    }

    #[tokio::test]
    async fn at_its_limit_a_command_ends_with_all_it_started() {
        let door = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut command = part("leaves_a_helper");
        command.env("DOOR", door.local_addr().unwrap().to_string());
        let captured = capture(command, b"", Duration::from_secs(4), 4, || {});
        let (captured, helper) = tokio::join!(captured, door.accept());
        // It ended at once, and its helper holds its output.
        let captured = captured.unwrap();
        assert!(captured.status.is_none() && captured.stdout.len() == 4);
        let mut helper = helper.unwrap().0;
        let left = timeout(Duration::from_secs(10), helper.read(&mut [0])).await;
        assert!(matches!(left, Ok(Ok(0) | Err(_))), "the helper is still there");
    }

    #[test]
    #[ignore = "it is what the test above starts"]
    #[expect(clippy::zombie_processes, reason = "it leaves it behind on purpose")]
    fn leaves_a_helper() {
        part("holds_on").as_std_mut().spawn().unwrap();
    }

    #[test]
    #[ignore = "it is what the test above starts"]
    fn holds_on() {
        let _held = TcpStream::connect(env::var("DOOR").unwrap()).unwrap();
        thread::sleep(Duration::from_secs(60));
    }

    #[tokio::test]
    async fn a_name_stands_for_the_first_program_and_no_folder() {
        let this = env::current_exe().unwrap();
        let first = env::temp_dir().join(format!("boite-command-{}", process::id()));
        fs::create_dir_all(first.join(this.file_name().unwrap())).unwrap();
        let mut command = part("finds_itself");
        command.env("PATH", env::join_paths([&*first, this.parent().unwrap()]).unwrap());
        let found = run(command, b"", Duration::from_secs(20)).await.unwrap();
        fs::remove_dir_all(first).unwrap();
        assert!(found.status.success(), "{}", String::from_utf8_lossy(&found.stdout));
    }

    #[test]
    #[ignore = "it is what the test above starts"]
    fn finds_itself() {
        let this = env::current_exe().unwrap();
        assert_eq!(locate(this.file_stem().unwrap().to_str().unwrap()), Some(this));
    }
}
