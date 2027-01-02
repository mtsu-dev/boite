//! The processes of a Mac, as its library `libproc` shows them.

use crate::{
    os::{
        Moved, Process as Shown,
        unix::family::{Process, SHARED},
    },
    server::Counts,
};
use libc::{
    CTL_KERN, KERN_PROCARGS2, PROC_PIDTBSDINFO, PROC_PIDVNODEPATHINFO, RUSAGE_INFO_V4, SZOMB, proc_bsdinfo,
    proc_vnodepathinfo, rusage_info_v4,
};
use rustix::process::{Pid, getpid};
use std::{
    ffi::OsString,
    mem::zeroed,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    ptr::{from_mut, null_mut},
    sync::LazyLock,
    time::{Duration, UNIX_EPOCH},
};

/// How the core hears of the processes of an agent, in the words of the contract and in ours.
pub const FOLLOWS: (&str, &str, &str) =
    ("poll", "port-failed", "every process of an agent, at each look: to hear of the shortest too is Windows-only");

/// The longest that the words and the variables of a program can be together.
const WORDS: usize = 1 << 20;

pub fn processes() -> Vec<Process> {
    pids().filter_map(of).collect()
}

fn pids() -> impl Iterator<Item = Pid> {
    // SAFETY: without a place to write to, it only says how many there are.
    let count = unsafe { libc::proc_listallpids(null_mut(), 0) };
    // A few more may start meanwhile.
    let mut pids = vec![0_i32; usize::try_from(count).unwrap_or(0) + 64];
    // SAFETY: the system writes no more than the size it is given.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size_of_val(&pids[..]) as i32) };
    pids.truncate(usize::try_from(count).unwrap_or(0));
    pids.into_iter().filter_map(Pid::from_raw)
}

/// The folder that each git works in. The system says it only of those of the same user.
pub fn git_places() -> impl Iterator<Item = PathBuf> {
    pids().filter(|pid| program(*pid).is_some_and(|program| program.ends_with("git"))).filter_map(place)
}

fn place(pid: Pid) -> Option<PathBuf> {
    let size = size_of::<proc_vnodepathinfo>() as i32;
    // SAFETY: it is made of numbers, and the system writes no more than the size it is given.
    let (about, wrote) = unsafe {
        let mut about: proc_vnodepathinfo = zeroed();
        let wrote = libc::proc_pidinfo(pid.as_raw_pid(), PROC_PIDVNODEPATHINFO, 0, from_mut(&mut about).cast(), size);
        (about, wrote)
    };
    let path = about.pvi_cdir.vip_path.as_flattened().iter().map(|letter| letter.cast_unsigned());
    let path: Vec<_> = path.take_while(|letter| *letter != 0).collect();
    (wrote == size && !path.is_empty()).then(|| OsString::from_vec(path).into())
}

pub fn of(pid: Pid) -> Option<Process> {
    let size = size_of::<proc_bsdinfo>() as i32;
    // SAFETY: it is made of numbers, and the system writes no more than the size it is given.
    let (about, wrote) = unsafe {
        let mut about: proc_bsdinfo = zeroed();
        let wrote = libc::proc_pidinfo(pid.as_raw_pid(), PROC_PIDTBSDINFO, 0, from_mut(&mut about).cast(), size);
        (about, wrote)
    };
    (wrote == size).then(|| Process {
        pid,
        parent: about.pbi_ppid.cast_signed(),
        group: about.pbi_pgid.cast_signed(),
        busy: used(pid).as_ref().map(busy).unwrap_or_default(),
        born: about.pbi_start_tvsec * 1_000_000 + about.pbi_start_tvusec,
        dead: about.pbi_status == SZOMB,
    })
}

/// What a program that starts now would have as its `born`.
pub fn now() -> u64 {
    UNIX_EPOCH.elapsed().map_or(0, |since| since.as_micros() as u64)
}

/// How this run of a program is told from a later one that was given its number.
pub fn start_key() -> Option<String> {
    Some(of(getpid())?.born.to_string())
}

/// Whether it was started with this variable. The system tells nobody those of its own programs.
fn has(pid: Pid, wanted: &str) -> bool {
    started_with(pid).is_some_and(|(_, variables)| variables.iter().any(|variable| variable == wanted))
}

/// Whether it works for every conversation of its agent.
pub fn is_shared(pid: Pid) -> bool {
    has(pid, SHARED)
}

/// What an app has that the system opened for a program of ours, with the number of that one.
pub const APP: &str = "BOITE_APP";

/// Whether it is such an app of this one.
pub fn is_app_of(pid: Pid, leader: Pid) -> bool {
    has(pid, &format!("{APP}={}", leader.as_raw_pid()))
}

/// The system lets nobody say which program it should end first.
pub fn prepare(_leader: Pid) {}

/// What the system counts against a process, and shows as its memory.
pub fn memory(pid: Pid) -> Option<u64> {
    Some(used(pid)?.ri_phys_footprint)
}

/// A process as a person sees it, or `None` once it is gone.
pub fn shown(process: Process) -> Option<Shown> {
    let used = used(process.pid)?;
    let line = started_with(process.pid).map(|(words, _)| words.join(" "));
    Some(Shown {
        pid: process.pid.as_raw_pid().cast_unsigned(),
        parent: u32::try_from(process.parent).ok(),
        program: program(process.pid)?.to_string_lossy().into(),
        line: line.filter(|line| !line.is_empty()),
        since: process.born / 1000,
        busy: busy(&used).as_millis() as u64,
        memory: used.ri_phys_footprint,
        peak: Some(used.ri_lifetime_max_phys_footprint),
        moved: Some(used.ri_diskio_bytesread + used.ri_diskio_byteswritten),
        ended: None,
    })
}

pub(super) fn program(pid: Pid) -> Option<PathBuf> {
    let mut path = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the system writes no more than the size it is given.
    let wrote = unsafe { libc::proc_pidpath(pid.as_raw_pid(), path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(wrote).ok().filter(|wrote| *wrote > 0)?);
    Some(OsString::from_vec(path).into())
}

/// What the processes of each of these families moved. The system counts the disks for a process, and the network for
/// nobody but itself.
pub fn traffic(families: &[Vec<Pid>]) -> Vec<Moved> {
    let count = |pid: &Pid| {
        let used = used(*pid)?;
        Some((pid.as_raw_pid().cast_unsigned().into(), [used.ri_diskio_bytesread, used.ri_diskio_byteswritten]))
    };
    let disk = |family: &Vec<Pid>| {
        Some(family.iter().filter_map(count).collect()).filter(|counts: &Counts| !counts.is_empty())
    };
    families.iter().map(|family| Moved { disk: disk(family), network: None }).collect()
}

/// What it used so far. The system says it only of those of the same user.
fn used(pid: Pid) -> Option<rusage_info_v4> {
    // SAFETY: it is made of numbers, and what the system writes is as large as this version of it.
    unsafe {
        let mut used: rusage_info_v4 = zeroed();
        (libc::proc_pid_rusage(pid.as_raw_pid(), RUSAGE_INFO_V4, from_mut(&mut used).cast()) == 0).then_some(used)
    }
}

/// How long it kept a processor, with the children it buried.
fn busy(used: &rusage_info_v4) -> Duration {
    #[repr(C)]
    struct Pace {
        numer: u32,
        denom: u32,
    }
    unsafe extern "C" {
        fn mach_timebase_info(pace: *mut Pace) -> i32;
    }
    /// How many billionths of a second a tick of this processor lasts.
    static PACE: LazyLock<Pace> = LazyLock::new(|| {
        let mut pace = Pace { numer: 1, denom: 1 };
        // SAFETY: the system writes these two numbers.
        unsafe { mach_timebase_info(&raw mut pace) };
        pace
    });
    let ticks = used.ri_user_time + used.ri_system_time + used.ri_child_user_time + used.ri_child_system_time;
    Duration::from_nanos((u128::from(ticks) * u128::from(PACE.numer) / u128::from(PACE.denom.max(1))) as u64)
}

/// The words a process was started with, and its variables where the system tells them.
pub(super) fn started_with(pid: Pid) -> Option<(Vec<String>, Vec<String>)> {
    let mut asked = [CTL_KERN, KERN_PROCARGS2, pid.as_raw_pid()];
    let (mut text, mut length) = (vec![0_u8; WORDS], WORDS);
    // SAFETY: the system writes no more than the size it is given, and says how much that was.
    let failed =
        unsafe { libc::sysctl(asked.as_mut_ptr(), 3, text.as_mut_ptr().cast(), &raw mut length, null_mut(), 0) };
    text.truncate(length);
    if failed == 0 { parse(&text) } else { None }
}

/// How many words there are, the path of the program, zeros, then the words and the variables, each with a zero at its
/// end.
fn parse(text: &[u8]) -> Option<(Vec<String>, Vec<String>)> {
    let (count, rest) = text.split_first_chunk()?;
    let rest = &rest[rest.iter().position(|byte| *byte == 0)?..];
    let rest = &rest[rest.iter().position(|byte| *byte != 0)?..];
    let mut words: Vec<_> = rest.split(|byte| *byte == 0).map(|word| String::from_utf8_lossy(word).into()).collect();
    let variables = words.split_off(usize::try_from(i32::from_ne_bytes(*count)).ok()?.min(words.len()));
    Some((words, variables))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env::current_exe,
        io::{Write, stdin},
        process::{Command, Stdio},
    };

    #[test]
    fn words_come_before_variables() {
        let mut text = 2_i32.to_ne_bytes().to_vec();
        text.extend(b"/bin/sleep\0\0\0\0\0sleep\x0010\0A=b\0C=\0\0");
        let (words, variables) = parse(&text).unwrap();
        assert_eq!(words, ["sleep", "10"]);
        assert_eq!(variables[..2], ["A=b", "C="]);
    }

    #[test]
    fn what_hermes_shares_comes_from_nobody() {
        for (name, is_so) in [("HERMES_HOME", false), ("HERMES_GATEWAY_DETACHED", true)] {
            let mut command = Command::new(current_exe().unwrap());
            // What runs the tests may have it.
            command.args(["--ignored", "waits_for_its_end"]).env_remove("HERMES_GATEWAY_DETACHED").env(name, "1");
            let mut child = command.stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
            let pid = Pid::from_child(&child);
            assert_eq!(is_shared(pid), is_so, "{name}");
            drop(child.stdin.take());
            assert!(child.wait().unwrap().success());
        }
    }

    #[test]
    #[ignore = "it is what the test above starts"]
    fn waits_for_its_end() {
        stdin().read_line(&mut String::new()).unwrap();
    }

    #[test]
    fn this_one_is_among_all() {
        let own = processes().into_iter().find(|process| process.pid == getpid()).expect("itself");
        let seen = shown(own).expect("it runs");
        assert!(!own.dead && own.busy > Duration::ZERO && seen.memory > 1 << 20, "{own:?} {seen:?}");
        assert_eq!(PathBuf::from(&seen.program), crate::real(current_exe().unwrap()).unwrap());
        assert!(seen.line.is_some_and(|line| line.starts_with(&std::env::args().next().unwrap())));
    }

    #[test]
    fn what_is_written_to_a_disk_counts() {
        let wrote = || traffic(&[vec![getpid()]]).remove(0).disk.unwrap().values().map(|[_, wrote]| wrote).sum::<u64>();
        let (before, path) = (wrote(), current_exe().unwrap().with_extension("written"));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(&vec![7; 1 << 20]).unwrap();
        file.sync_all().unwrap();
        let after = wrote();
        std::fs::remove_file(path).unwrap();
        assert!(after >= before + (1 << 20), "{before} {after}");
    }
}
