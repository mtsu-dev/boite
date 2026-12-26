//! A child and everything that comes from it.

use super::{
    super::{Process as Shown, Usage},
    Group,
    system::{handed, is_app_of, is_shared, memory, of, prepare, processes, shown},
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
    sync::{Mutex, MutexGuard, PoisonError},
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
        Ok((child, Self { leader, born, doomed: Mutex::default() }))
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

    /// Sends it to each that has not had it, or only writes down who they are. Says whether there was one.
    fn tell(&self, signal: Option<Signal>) -> bool {
        let mut doomed = self.doomed();
        let mut is_any = false;
        for process in self.members(&Table::read(), &doomed, true) {
            let at = doomed.iter().position(|one| one.is(&process)).unwrap_or_else(|| {
                doomed.push(Doomed { pid: process.pid, born: process.born, told: None });
                doomed.len() - 1
            });
            if signal.is_some() && doomed[at].told != signal {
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
        self.tell(None);
    }

    /// Says whether there is anybody to hear it.
    pub fn ask(&self, polite: Signal) -> bool {
        self.tell(Some(polite));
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
        if (0..20).take_while(|_| self.tell(Some(Signal::STOP))).count() > 0 {
            self.tell(Some(Signal::KILL));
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
        let family = Family { leader: leader.pid, born: leader.born, doomed: Mutex::default() };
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
