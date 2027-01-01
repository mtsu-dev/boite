//! A child and everything that comes from it.

use super::{
    super::{Process as Shown, Usage},
    Group,
    system::{handed, is_app_of, is_shared, memory, now, of, prepare, processes, shown},
};
use rustix::{
    io::Errno,
    process::{Pid, Resource, Rlimit, Signal, getrlimit, kill_process, setrlimit, setsid, test_kill_process_group},
};
use std::{
    fs::File,
    io,
    mem::zeroed,
    os::unix::process::CommandExt,
    process,
    ptr::null,
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
    thread::sleep,
    time::{Duration, Instant},
};
use tokio::process::{Child, Command};

/// What the core and the host do first, for themselves and all they start: they may have as many files open as the
/// system allows. Most desktops hold a program to 1,024 and that of macOS to 256, which a server that watches a project
/// soon uses up.
pub fn begin() {
    let limit = getrlimit(Resource::Nofile);
    // macOS names no end to it, and may refuse a number over one that it does not tell.
    for most in [limit.maximum.unwrap_or(1 << 20), 10_240] {
        let more = Rlimit { current: Some(most), ..limit };
        if limit.current.is_none_or(|now| now >= most) || setrlimit(Resource::Nofile, more).is_ok() {
            break;
        }
    }
    // What a script starts in its background ignores Ctrl+C, and all that starts here would ignore it as well. One that
    // is heard, if only to do nothing, is not handed on.
    extern "C" fn nothing(_: libc::c_int) {}
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM] {
        // SAFETY: `now` is made of numbers alone, and what hears the signal does nothing, which it may at any moment.
        unsafe {
            let mut now: libc::sigaction = zeroed();
            if libc::sigaction(signal, null(), &mut now) == 0 && now.sa_sigaction == libc::SIG_IGN {
                libc::signal(signal, nothing as extern "C" fn(libc::c_int) as libc::sighandler_t);
            }
        }
    }
}

/// What Hermes gives the one program that runs the turns of all its conversations. Whichever of them started it, it
/// belongs to none, and it ends by itself once nobody asks it.
pub const SHARED: &str = "HERMES_GATEWAY_DETACHED=1";

/// Every process there is, at one moment.
pub struct Table(Vec<Process>);

#[derive(Clone, Copy, Debug)]
pub struct Process {
    pub pid: Pid,
    pub parent: i32,
    pub group: i32,
    /// How long it kept a processor, with the children it buried.
    pub busy: Duration,
    /// When it started, as the system counts: another process may have its number later, never both.
    pub born: u64,
    /// It ended, and its parent has not looked yet.
    pub dead: bool,
}

impl Table {
    pub fn read() -> Self {
        Self(processes())
    }
}

/// Has a program begin a session, and with it a group. What it starts finds no terminal to ask for a password on, not
/// even the one Boite was started in. It hears every signal: a script has what it starts in its background ignore
/// Ctrl+C, and so would every shell of a Boite that was started like that.
pub fn lead(command: &mut process::Command) -> &mut process::Command {
    let begin = || {
        for signal in 1..32 {
            // SAFETY: it only makes a system call. Two of them cannot be ignored, and are refused.
            unsafe { libc::signal(signal, libc::SIG_DFL) };
        }
        Ok(setsid().map(drop)?)
    };
    // SAFETY: between fork and exec a child may only make system calls, and these are some.
    unsafe { command.pre_exec(begin) }
}

/// A child and all that comes from it: its group, and what is below it in a session of its own. What lost its parent
/// out there is nobody's any more: whoever started it like that wanted it to stay.
#[derive(Debug)]
pub struct Family {
    leader: Pid,
    born: u64,
    /// Those that are to end. One whose parent leaves first is still known by this.
    doomed: Mutex<Vec<Doomed>>,
    /// When they were first asked to, as the system counts.
    asked: OnceLock<u64>,
}

#[derive(Clone, Copy, Debug)]
struct Doomed {
    pid: Pid,
    born: u64,
    /// The last signal it was sent.
    told: Option<Signal>,
}

impl Doomed {
    fn is(&self, process: &Process) -> bool {
        (self.pid, self.born) == (process.pid, process.born)
    }
}

impl Family {
    pub fn spawn(command: &mut Command, is_agent: bool) -> io::Result<(Child, Self)> {
        let child = command.spawn()?;
        let leader = child.id().and_then(|pid| Pid::from_raw(pid as i32)).ok_or(io::ErrorKind::NotFound)?;
        if is_agent {
            prepare(leader);
        }
        let born = of(leader).map_or(0, |process| process.born);
        Ok((child, Self { leader, born, doomed: Mutex::default(), asked: OnceLock::new() }))
    }

    fn doomed(&self) -> MutexGuard<'_, Vec<Doomed>> {
        self.doomed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it comes from the leader by itself: it is the leader, in its group, or an app that the system opened for
    /// it. The number of one that is gone can be somebody else's by now, its `heir`: that group is of the heir then, and
    /// so are the apps that were opened since.
    fn is_own(&self, process: &Process, heir: Option<&Process>, is_app: impl FnOnce() -> bool) -> bool {
        heir.is_none() && (process.pid == self.leader || process.group == self.leader.as_raw_pid())
            || process.parent == 1
                && process.born >= self.born
                && heir.is_none_or(|heir| process.born < heir.born)
                && is_app()
    }

    /// `spares`: without what belongs to no conversation, as far as it left the group.
    fn members(&self, Table(all): &Table, doomed: &[Doomed], spares: bool) -> Vec<Process> {
        let leader = self.leader.as_raw_pid();
        let heir = all.iter().find(|process| process.pid == self.leader && process.born != self.born);
        let is_ours = |process: &Process| {
            doomed.iter().any(|one| one.is(process))
                || self.is_own(process, heir, || is_app_of(process.pid, self.leader))
        };
        let enters = |process: &Process| !spares || process.group == leader || !is_shared(process.pid);
        let mut rest = all.clone();
        let fresh = rest.extract_if(.., |process| is_ours(process) && enters(process)).collect();
        grown(fresh, rest, enters)
    }

    /// The same with an agent that the system runs apart for it. It counts, and nothing here can end it.
    fn whole(&self, table: &Table) -> Vec<Process> {
        let agent = handed(self.leader, self.born, &table.0);
        let apart = agent.map(|agent| grown(vec![agent], table.0.clone(), |_| true));
        self.members(table, &self.doomed(), false).into_iter().chain(apart.into_iter().flatten()).collect()
    }

    /// Sends it to each that it `is_for` and that has not had it, and writes down who they all are. Says whether there
    /// was one.
    fn tell(&self, table: &Table, signal: Option<Signal>, is_for: impl Fn(&Process) -> bool) -> bool {
        let mut doomed = self.doomed();
        let mut is_any = false;
        for process in self.members(table, &doomed, true) {
            let at = doomed.iter().position(|one| one.is(&process)).unwrap_or_else(|| {
                doomed.push(Doomed { pid: process.pid, born: process.born, told: None });
                doomed.len() - 1
            });
            if signal.is_some() && doomed[at].told != signal && is_for(&process) {
                // One that ended meanwhile needs nothing more.
                let _ = signal.map(|signal| kill_process(process.pid, signal));
                doomed[at].told = signal;
                is_any = true;
            }
        }
        is_any
    }

    /// Writes down who is to end with it, before it leaves.
    pub fn note(&self) {
        self.tell(&Table::read(), None, |_| true);
    }

    /// Says whether there is anybody to hear it. Whoever asks again reaches those that were missed, and not what started
    /// since: that puts something away for one that was asked, as the `rm` of a script does.
    pub fn ask(&self, polite: Signal) -> bool {
        self.ask_these(&Table::read(), polite)
    }

    fn ask_these(&self, table: &Table, polite: Signal) -> bool {
        // All that were seen before the first signal was sent had started by then. One that was missed in that very
        // moment cannot be told from an answer, as Linux counts in hundredths of a second: it has the time of one.
        let before = self.asked.get().copied();
        self.tell(table, Some(polite), |process| {
            self.asked.get_or_init(now);
            before.is_none_or(|asked| process.born < asked)
        });
        self.is_there()
    }

    /// Whether one of those that are to end is still there.
    pub fn is_there(&self) -> bool {
        self.doomed().iter().any(|one| of(one.pid).is_some_and(|now| one.is(&now) && !now.dead))
    }

    /// Whether anybody is left in the group.
    pub fn is_left(&self) -> bool {
        test_kill_process_group(self.leader).is_ok()
    }

    /// Ends what is left of it, at once. All of it stands still first: one that started another just then would leave
    /// it behind.
    pub fn end(&self) {
        let tell = |signal| self.tell(&Table::read(), Some(signal), |_| true);
        if (0..20).take_while(|_| tell(Signal::STOP)).count() > 0 {
            tell(Signal::KILL);
        }
        // The system takes a moment for each, and another may be ending them just now.
        let late = Instant::now() + Duration::from_millis(100);
        while self.is_there() && Instant::now() < late {
            sleep(Duration::from_millis(1));
        }
    }

    pub fn usage(&self, table: &Table) -> Usage {
        let members = self.whole(table);
        Usage {
            processes: members.len() as u32,
            busy: members.iter().map(|process| process.busy).sum(),
            memory: members.iter().filter_map(|process| memory(process.pid)).sum(),
            resident: None,
        }
    }

    pub fn pids(&self, table: &Table) -> Vec<Pid> {
        self.whole(table).into_iter().map(|process| process.pid).collect()
    }

    pub fn inside(&self, table: &Table) -> Vec<Shown> {
        self.members(table, &self.doomed(), false).into_iter().filter_map(shown).collect()
    }
}

/// Those that run of these, and all that comes from them in the `rest`, as far as it `enters`.
fn grown(mut fresh: Vec<Process>, mut rest: Vec<Process>, enters: impl Fn(&Process) -> bool) -> Vec<Process> {
    let mut found = vec![];
    while !fresh.is_empty() {
        let is_below = |process: &Process| fresh.iter().any(|parent| parent.pid.as_raw_pid() == process.parent);
        let next = rest.extract_if(.., |process| is_below(process) && enters(process)).collect();
        found.append(&mut fresh);
        fresh = next;
    }
    found.retain(|process| !process.dead);
    found
}

impl Group {
    /// Starts a command that is soon over. A child that begins a session is first a copy of this program, and all that
    /// a core does waits while its memory is copied, at each `git status`. Where there is no terminal to find, a group
    /// is enough, and that needs no copy.
    pub fn brief(command: &mut Command) -> io::Result<(Child, Self)> {
        if File::open("/dev/tty").is_ok() {
            return Self::spawn(command, None);
        }
        let started = Family::spawn(command.process_group(0), false).or_else(|error| {
            if error.raw_os_error() != Some(Errno::NOEXEC.raw_os_error()) {
                return Err(error);
            }
            // A script that names no shell. The system hands it to one from a copy only, which this asks for.
            // SAFETY: it does nothing between fork and exec.
            Family::spawn(unsafe { command.pre_exec(|| Ok(())) }, false)
        });
        started.map(|(child, family)| (child, Self { family, polite: Signal::TERM }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Stdio};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Whoever cuts a command asks it, then has another thread ask it again and wait.
    #[tokio::test]
    async fn what_a_script_starts_to_put_things_away_is_not_cut() {
        let held = env::temp_dir().join(format!("boite-family-{}", process::id()));
        let mut command = Command::new("sh");
        command.args(["-c", "trap 'sh -c \"$AWAY\"; exit' TERM; : > \"$HELD\"; echo; while :; do sleep 0.1; done"]);
        command.env("AWAY", "echo; sleep 0.3; rm \"$HELD\"").env("HELD", &held).stdout(Stdio::piped());
        let (mut child, group) = Group::brief(&mut command).unwrap();
        let mut said = child.stdout.take().unwrap();
        said.read_u8().await.unwrap();
        assert!(held.exists() && group.ask());
        // By now it puts it away.
        said.read_u8().await.unwrap();
        group.finish(Duration::from_secs(10), false);
        assert!(!held.exists(), "what puts it away was ended");
    }

    /// It started while the system was asked who there is.
    #[tokio::test]
    async fn one_that_was_missed_is_asked_the_next_time() {
        let mut command = Command::new("sh");
        command.args(["-c", "echo; read go; sleep 60 & sleep 0.1; echo; wait"]);
        let (mut child, group) = Group::brief(command.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
        let (mut input, mut said) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        said.read_u8().await.unwrap();
        let before = Table::read();
        input.write_all(b"\n").await.unwrap();
        said.read_u8().await.unwrap();
        group.family.ask_these(&before, Signal::TERM);
        let since = Instant::now();
        group.finish(Duration::from_secs(20), false);
        assert!(since.elapsed() < Duration::from_secs(10), "it was only waited for");
    }

    #[test]
    fn who_has_the_number_of_a_leader_that_is_gone_has_its_own_apps() {
        let process = |pid, parent, born| Process {
            pid: Pid::from_raw(pid).unwrap(),
            parent,
            group: pid,
            busy: Duration::ZERO,
            born,
            dead: false,
        };
        let leader = process(7, 1, 10);
        let family = Family { leader: leader.pid, born: leader.born, doomed: Mutex::default(), asked: OnceLock::new() };
        let heir = process(7, 1, 20);
        assert!(family.is_own(&leader, None, || false) && !family.is_own(&heir, Some(&heir), || false));
        for (heir, born, is_own) in
            [(None, 15, true), (None, 5, false), (Some(&heir), 15, true), (Some(&heir), 25, false)]
        {
            let app = process(8, 1, born);
            assert_eq!(family.is_own(&app, heir, || true), is_own, "opened at {born}, {heir:?}");
        }
    }
}
