//! Short commands: `git status` and the like, run by whoever needs the answer.

use crate::{os::Group, task::spawn_blocking};
use anyhow::{Context, Result, bail};
use std::{
    env,
    ffi::OsStr,
    future::Ready,
    io, mem,
    path::{Path, PathBuf},
    pin::pin,
    process::{ExitStatus, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    thread::{self, JoinHandle, sleep},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStderr, ChildStdout, Command},
    time::timeout,
};

/// What a command that is asked to end has for putting away what it holds.
const GRACE: Duration = Duration::from_secs(2);
/// How many were asked to, and are still there.
static LEAVING: AtomicUsize = AtomicUsize::new(0);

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
/// It is asked to first, unless it is one to [`kill_on_drop`](Command::kill_on_drop). Of each output it keeps the first
/// `most` bytes. `started` is called once it runs.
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
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let grace = if command.get_kill_on_drop() { Duration::ZERO } else { GRACE };
    let (mut child, group) = Group::brief(&mut command).with_context(|| format!("could not run {program}"))?;
    let outputs = (child.stdout.take().map(BufReader::new), child.stderr.take());
    let mut leash = Leash { group: Some(group), grace, outputs };
    started();
    let Leash { group, outputs: (Some(out), Some(err)), .. } = &mut leash else { unreachable!("they are piped") };
    let (mut stdout, mut stderr, stdin) = (vec![], vec![], child.stdin.take());
    let talk = async {
        let first = match greet {
            Some(greet) => greet(out).await,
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
    let (status, is_cut) = {
        let mut work = pin!(async { tokio::join!(child.wait(), talk, keep(err, &mut stderr, most)) });
        match timeout(limit, &mut work).await {
            Ok((status, out, err)) => {
                // What it leaves behind on purpose may stay.
                *group = None;
                (Some(status?), out? | err?)
            }
            Err(_) => {
                // Its caller may look at once at what it held.
                let ends = end(group.take(), grace, ());
                let mut over = pin!(spawn_blocking(|| ends.map(JoinHandle::join)));
                tokio::select! {
                    _ = &mut over => {}
                    _ = work => drop(over.await),
                }
                (None, false)
            }
        }
    };
    Ok(Captured { status, stdout, stderr, is_cut })
}

/// Ends what is left of a command, unless it is let go.
struct Leash {
    group: Option<Group>,
    grace: Duration,
    outputs: (Option<BufReader<ChildStdout>>, Option<ChildStderr>),
}

impl Drop for Leash {
    fn drop(&mut self) {
        end(self.group.take(), self.grace, mem::take(&mut self.outputs));
    }
}

/// Ends all of a command. Git that is killed in the middle of a change leaves its lock, and nobody gets past that: one
/// that was asked takes it away. A shell says that it was ended, and dies of it when nobody holds its `outputs` any
/// more. Gives what is over once all of it has ended, if that takes a moment.
fn end(group: Option<Group>, grace: Duration, outputs: impl Send + 'static) -> Option<JoinHandle<()>> {
    let group = group?;
    if grace.is_zero() || !group.ask() {
        group.end();
        return None;
    }
    LEAVING.fetch_add(1, Relaxed);
    let mut leaving = Leaving(Some(group));
    let ends = move || {
        if let Some(group) = leaving.0.take() {
            group.finish(grace, false);
        }
        drop(outputs);
    };
    // The runtime may be going.
    thread::Builder::new().spawn(ends).ok()
}

/// A command that was asked to end. It ends at once when the system gives no thread to wait on.
struct Leaving(Option<Group>);

impl Drop for Leaving {
    fn drop(&mut self) {
        if let Some(group) = self.0.take() {
            group.end();
        }
        LEAVING.fetch_sub(1, Relaxed);
    }
}

/// Waits for the commands that this program cuts as it ends. One that does not hear is only ended after its grace.
pub fn settle() {
    let late = Instant::now() + GRACE + Duration::from_secs(1);
    while LEAVING.load(Relaxed) > 0 && Instant::now() < late {
        sleep(Duration::from_millis(5));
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
    use std::{fs, net::TcpStream, process};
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

    /// In a program of its own: one that another test starts meanwhile would hold the script open, and it is refused then.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_script_that_names_no_shell_runs() {
        let said = part("runs_a_script").output().await.unwrap();
        let told = [said.stdout, said.stderr].concat();
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&told));
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "it is what the test above starts"]
    async fn runs_a_script() {
        let script = env::temp_dir().join(format!("boite-bare-{}", process::id()));
        // By another program: one that a test starts meanwhile would hold what this one writes, and it could not run.
        let writes = ["-c", "echo 'echo \"$1\"' > \"$0\""];
        assert!(process::Command::new("sh").args(writes).arg(&script).status().unwrap().success());
        crate::make_program(&script).unwrap();
        let mut command = Command::new(&script);
        command.arg("here");
        let said = run(command, b"", Duration::from_secs(30)).await.unwrap().stdout;
        fs::remove_file(&script).unwrap();
        assert_eq!(said, b"here\n");
    }

    /// In a program of its own: the other tests here start some that need a copy.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_command_starts_without_a_copy_of_this_program() {
        let said = part("starts_another").output().await.unwrap();
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
    }

    /// How many pages of memory the system had to give this thread, or to give again.
    #[cfg(target_os = "linux")]
    fn faults() -> u64 {
        let stat = fs::read_to_string("/proc/thread-self/stat").unwrap();
        stat.rsplit(')').next().unwrap().split_whitespace().nth(7).unwrap().parse().unwrap()
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "it is what the test above starts"]
    async fn starts_another() {
        if fs::File::open("/dev/tty").is_ok() {
            // Where there is a terminal, a copy is the only way: see `Group::brief`.
            return;
        }
        let mut memory = vec![1_u8; 64 << 20];
        let captured = capture(part("says_nothing"), b"", Duration::from_secs(30), 4, || {
            let before = faults();
            memory.iter_mut().step_by(4096).for_each(|byte| *byte = 2);
            let again = faults() - before;
            // After a copy it is each of the 16,384, or each of the 32 where they are large ones.
            assert!(again < 8, "{again} pages were asked for again");
        });
        assert!(captured.await.unwrap().status.unwrap().success());
        assert!(memory.iter().step_by(4096).all(|byte| *byte == 2));
    }

    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "it is what the test above starts"]
    fn says_nothing() {}

    #[test]
    #[ignore = "it is what the first test starts"]
    #[expect(clippy::zombie_processes, reason = "it leaves it behind on purpose")]
    fn leaves_a_helper() {
        let helper = part("holds_on");
        let mut deaf = Command::new("sh");
        deaf.args(["-c", "trap '' TERM; exec \"$@\"", "sh"]).arg(helper.as_std().get_program());
        deaf.args(helper.as_std().get_args());
        let mut helper = if cfg!(unix) { deaf } else { helper };
        helper.as_std_mut().spawn().unwrap();
    }

    #[test]
    #[ignore = "it is what the test above starts"]
    fn holds_on() {
        let _held = TcpStream::connect(env::var("DOOR").unwrap()).unwrap();
        sleep(Duration::from_secs(60));
    }

    /// Git does so with its locks.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_command_that_is_cut_puts_away_what_it_holds() {
        let held = env::temp_dir().join(format!("boite-command-{}-held", process::id()));
        let holds = |is_killed| {
            let mut command = Command::new("sh");
            command.args(["-c", "trap 'rm \"$0\"; exit' TERM; : > \"$0\"; while :; do sleep 0.1; done"]);
            command.arg(&held).kill_on_drop(is_killed);
            command
        };
        let is_there = async |wanted: bool| {
            let seen = async {
                while held.exists() != wanted {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            timeout(Duration::from_secs(10), seen).await.expect("it holds something, and puts it away");
        };
        for is_at_its_limit in [true, false] {
            let limit = Duration::from_secs(if is_at_its_limit { 2 } else { 60 });
            let ran = run(holds(false), b"", limit);
            if is_at_its_limit {
                let (ran, ()) = tokio::join!(ran, is_there(true));
                assert!(ran.is_err() && !held.exists());
            } else {
                tokio::select! { _ = ran => unreachable!(), () = is_there(true) => {} }
                settle();
                assert!(!held.exists(), "nobody waits for it any more");
            }
        }
        // What asks for it is not asked.
        assert!(run(holds(true), b"", Duration::from_secs(2)).await.is_err());
        assert!(held.exists());
        fs::remove_file(held).unwrap();
    }

    /// A script has what it starts in its background ignore Ctrl+C, and a desktop lets a program open few files.
    #[cfg(unix)]
    #[tokio::test]
    async fn what_boite_starts_hears_ctrl_c_and_may_open_many_files() {
        let boite = part("begins_and_starts_one");
        let mut command = Command::new("sh");
        command.args(["-c", "trap '' INT; ulimit -Sn 200; exec \"$@\"", "sh"]).arg(boite.as_std().get_program());
        command.args(boite.as_std().get_args());
        let said = run(command, b"", Duration::from_secs(20)).await.unwrap();
        let said = String::from_utf8_lossy(&said.stdout);
        let files = said.lines().find_map(|line| line.strip_prefix("files ")?.parse::<u64>().ok());
        assert!(files.is_some_and(|files| files > 200) && !said.contains("deaf"), "{said}");
    }

    /// It would wait for a person to close it.
    #[cfg(windows)]
    #[test]
    fn what_boite_starts_opens_no_window_when_it_breaks() {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_DEFAULT_ERROR_MODE;
        let mut boite = part("begins_and_starts_one").into_std();
        let said = boite.creation_flags(CREATE_DEFAULT_ERROR_MODE).output().unwrap().stdout;
        let said = String::from_utf8_lossy(&said);
        assert!(said.contains("error mode 0x8003"), "{said}");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "it is what the test below starts"]
    fn says_its_error_mode() {
        println!("\nerror mode {:#x}", crate::os::error_mode());
    }

    #[tokio::test]
    #[ignore = "it is what the test above starts"]
    async fn begins_and_starts_one() {
        crate::os::begin();
        let mut shell = Command::new("sh");
        shell.args(["-c", "echo files $(ulimit -Sn); kill -INT $$; echo deaf"]);
        let command = if cfg!(unix) { shell } else { part("says_its_error_mode") };
        let said = run(command, b"", Duration::from_secs(10)).await.unwrap();
        println!("\n{}", String::from_utf8_lossy(&said.stdout));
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
