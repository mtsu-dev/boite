//! A program that is to read a secret, on a system that keeps the programs of each conversation in a box of their own:
//! BoiteOS, whose `os` puts them there.
//!
//! That launcher can fail in ways of its own, and a value it was given would be lost with it. So a shell goes in front
//! of the program, wherever it lands. It says where that is and waits for a word of the core before it becomes the
//! program: only behind that word does the value follow.

use crate::{
    command::{Captured, capture_after},
    os::Report,
};
use anyhow::Result;
use std::{
    collections::BTreeMap,
    env,
    path::Path,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::{ChildStdout, Command},
};

const READY: &str = "boite-secret-pipe ready ";
/// `read` takes a byte at a time, so what follows the word is left whole for the program. Where that cannot start, the
/// last line repeats a number that only the core and this shell know. Where `sh` is bash, it says so only when told to
/// outlive a program that does not start.
const GATE: &str = r#"cd -- "$1" || exit 127
shift
printf 'boite-secret-pipe ready %s\n' "${BOITEOS_THREAD:-}"
IFS= read -r go || exit 126
case "$go" in 'go '?*) nonce=${go#go } ;; *) exit 126 ;; esac
trap 'printf "boite-secret-pipe %s unstarted\n" "$nonce"' EXIT
shopt -s execfail 2> /dev/null || :
exec "$@""#;

/// The launcher refused to report. Every one can do without, so it is not asked again.
static IS_OLD: AtomicBool = AtomicBool::new(false);

/// A program that is to read a secret.
pub struct Recipient<'a> {
    /// Where its conversation is. The launcher starts there, as it did for the agent, or it could take another box.
    pub home: &'a Path,
    pub folder: &'a Path,
    pub program: &'a str,
    pub args: &'a [String],
    /// What is set where the agent asked, if it said.
    pub env: Option<&'a BTreeMap<String, String>>,
}

/// How far it came.
pub enum Handed {
    Ran(Captured),
    /// The program never started: the launcher failed, or the shell found no such program.
    Unstarted(Captured),
    /// It would have run outside every box, and this launcher cannot say whether it should.
    Outside,
    /// This part of the system is too old for the other.
    Old(&'static str, Captured),
}

/// Has `os` start the program and gives it `value` once `may_go`, which is asked right before.
pub async fn hand(
    os: &str,
    to: &Recipient<'_>,
    value: &[u8],
    limit: Duration,
    most: usize,
    mut may_go: impl FnMut() -> bool,
) -> Result<Handed> {
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce)?;
    let nonce = format!("{:032x}", u128::from_ne_bytes(nonce));
    loop {
        let reports = !IS_OLD.load(Relaxed);
        let mut command = launch(os, to, reports);
        let report = reports.then(|| Report::open(&mut command)).transpose()?;
        let mut place = None;
        let greet = async |out: &mut BufReader<ChildStdout>| {
            let mut line = vec![];
            let _ = out.take(4096).read_until(b'\n', &mut line).await;
            let line = String::from_utf8_lossy(&line).into_owned();
            place = line.strip_prefix(READY).and_then(|place| place.strip_suffix('\n')).map(str::to_string);
            let is_right = place.as_ref().is_some_and(|place| reports || !place.is_empty());
            (is_right && may_go()).then(|| format!("go {nonce}\n").into_bytes())
        };
        let ran = capture_after(command, value, limit, most, || {}, Some(greet)).await?;
        if let Some(report) = report.filter(|_| ran.status.is_some_and(|status| status.code() == Some(125))) {
            match report.read().as_str() {
                "OD" => return Ok(Handed::Old("osd", ran)),
                "" if is_usage(&ran.stderr) => {
                    IS_OLD.store(true, Relaxed);
                    continue;
                }
                _ => {}
            }
        }
        let unstarted = format!("boite-secret-pipe {nonce} unstarted\n");
        return Ok(match place {
            Some(place) if place.is_empty() && !reports => Handed::Outside,
            Some(_) if ran.stdout != unstarted.as_bytes() => Handed::Ran(ran),
            _ => Handed::Unstarted(ran),
        });
    }
}

/// The launcher takes nothing from the agent but what says whose files these are.
fn launch(os: &str, to: &Recipient<'_>, reports: bool) -> Command {
    let mut command = Command::new(os);
    command.args(["agent", "exec"]);
    if reports {
        command.arg("--secret-pipe-report").arg(to.home);
    }
    command.args(["--", "/bin/sh", "-c", GATE, "secret-pipe"]).arg(to.folder).arg(to.program).args(to.args);
    command.current_dir(to.home).env_clear();
    if let Some(socket) = env::var_os("BOITEOS_AGENTS_SOCKET") {
        command.env("BOITEOS_AGENTS_SOCKET", socket);
    }
    for name in ["PATH", "XDG_CONFIG_HOME", "XDG_DATA_HOME"] {
        let value = to.env.map_or_else(|| env::var_os(name), |env| env.get(name).map(Into::into));
        if let Some(value) = value {
            command.env(name, value);
        }
    }
    command
}

/// What a launcher that does not know the flag answers, with those that it may know instead. A program may end with the
/// same code, whatever it says.
fn is_usage(said: &[u8]) -> bool {
    const USAGE: &str = "os agent exec -- <program> <args...>";
    let mut line = String::from_utf8_lossy(said).lines().next().unwrap_or_default().to_string();
    for known in ["[--secret-pipe <checkout>] ", "[--home <dir> --scratch <dir>] "] {
        line = line.replace(known, "");
    }
    line == format!("error: os agent exec: usage: {USAGE}; next: {USAGE}")
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process, sync::atomic::AtomicUsize};

    /// A launcher as the system has it: `flags` says what it knows, `lands` which box it names.
    const OS: &str = r#"#!/bin/sh
echo "$*" | head -n 1 >> "$XDG_DATA_HOME/launches"
pwd >> "$XDG_DATA_HOME/launches"
if [ "$3" = --secret-pipe-report ]; then
  [ -e "$XDG_DATA_HOME/osd-is-old" ] && { printf OD >&3; echo "error: unknown field" >&2; exit 125; }
  if [ -e "$XDG_DATA_HOME/reports" ]; then printf O >&3; exec 3>&-; shift 2; else
    echo 'error: os agent exec: usage: os agent exec -- <program> <args...>; next: os agent exec -- <program> <args...>' >&2
    exit 125
  fi
fi
shift 3
[ -e "$XDG_DATA_HOME/outside" ] || export BOITEOS_THREAD=mine
exec "$@"
"#;

    #[test]
    fn a_launcher_says_how_it_is_called_whatever_else_it_takes() {
        for flags in ["", "[--secret-pipe <checkout>] ", "[--home <dir> --scratch <dir>] "] {
            let usage = format!("os agent exec {flags}-- <program> <args...>");
            let next = "os agent exec -- <program> <args...>";
            assert!(is_usage(format!("error: os agent exec: usage: {usage}; next: {next}\n").as_bytes()), "{flags}");
        }
        assert!(!is_usage(b"error: os agent exec: no thread for this folder; next: os thread list\n"));
    }

    fn folder() -> PathBuf {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let folder = env::temp_dir().join(format!("boite-hand-{}-{}", process::id(), COUNT.fetch_add(1, Relaxed)));
        fs::create_dir_all(folder.join("home/sub")).unwrap();
        fs::write(folder.join("os"), OS).unwrap();
        fs::set_permissions(folder.join("os"), fs::Permissions::from_mode(0o755)).unwrap();
        crate::real(folder).unwrap()
    }

    #[tokio::test]
    async fn a_value_follows_only_a_program_that_starts_in_its_box() {
        let folder = folder();
        let env = BTreeMap::from([
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("XDG_DATA_HOME".into(), folder.display().to_string()),
            ("BOITEOS_THREAD".into(), "another".into()),
        ]);
        let os = folder.join("os").display().to_string();
        let run = async |program: &str, args: &[&str], may_go: bool| {
            let args: Vec<_> = args.iter().map(ToString::to_string).collect();
            let (home, sub) = (folder.join("home"), folder.join("home/sub"));
            let to = Recipient { home: &home, folder: &sub, program, args: &args, env: Some(&env) };
            hand(&os, &to, b"the value", Duration::from_secs(20), 1 << 20, || may_go).await.unwrap()
        };
        let said = |handed: Handed| match handed {
            Handed::Ran(ran) => format!("{:?} {}", ran.status.unwrap().code(), String::from_utf8_lossy(&ran.stdout)),
            Handed::Unstarted(_) => "unstarted".into(),
            Handed::Outside => "outside".into(),
            Handed::Old(part, ran) => format!("{part}: {}", String::from_utf8_lossy(&ran.stderr)),
        };
        let print = ["-c", "pwd; cat; exit 3"];
        let expected = format!("Some(3) {}/home/sub\nthe value", folder.display());

        fs::write(folder.join("osd-is-old"), "").unwrap();
        assert_eq!(said(run("sh", &print, true).await), "osd: error: unknown field\n");
        fs::remove_file(folder.join("osd-is-old")).unwrap();

        // One that reports knows where it may run.
        fs::write(folder.join("reports"), "").unwrap();
        assert_eq!(said(run("sh", &print, true).await), expected);
        fs::write(folder.join("outside"), "").unwrap();
        assert_eq!(said(run("sh", &print, true).await), expected);
        fs::remove_file(folder.join("reports")).unwrap();

        // One that does not is asked once whether it does.
        assert_eq!(said(run("sh", &print, true).await), "outside");
        fs::remove_file(folder.join("outside")).unwrap();
        assert_eq!(said(run("sh", &print, true).await), expected);
        assert_eq!(said(run("./no-such-program", &[], true).await), "unstarted");
        assert_eq!(said(run("sh", &print, false).await), "Some(126) ", "nobody said go");
        let launches = fs::read_to_string(folder.join("launches")).unwrap();
        let reported: Vec<_> = launches.lines().step_by(2).map(|line| line.contains("--secret-pipe-report")).collect();
        assert_eq!(reported, [true, true, true, true, false, false, false, false]);
        let home = folder.join("home").display().to_string();
        assert!(launches.lines().skip(1).step_by(2).all(|cwd| cwd == home), "{launches}");
        fs::remove_dir_all(&folder).unwrap();
    }
}
