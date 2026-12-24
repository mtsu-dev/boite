//! A child and everything that comes from it.

use super::{
    super::{Process as Shown, Usage},
    system::{carries, handed, heir, memory, of, prepare, processes, shown},
};
use rustix::process::{Pid, Signal, kill_process, setsid};
use std::{
    io,
    os::unix::process::CommandExt,
    process,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::Duration,
};
use tokio::process::{Child, Command};

/// A program has only the outputs it is given here.
pub fn own_output() {}

/// A variable a child hands on to all it starts. It tells whose a process is that left the group and lost its parent.
pub const MARK: &str = "BOITE_GROUP";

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
/// even the one Boite was started in.
pub fn lead(command: &mut process::Command) -> &mut process::Command {
    // SAFETY: between fork and exec a child may only make system calls, and this is one.
    unsafe { command.pre_exec(|| Ok(setsid().map(drop)?)) }
}

/// A child and all that comes from it: its group, and whatever left that group with a session of its own.
#[derive(Clone, Debug)]
pub struct Family {
    leader: Pid,
    born: u64,
    mark: String,
}

impl Family {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        static SPAWNED: AtomicU64 = AtomicU64::new(0);
        let mark = format!("{}-{}", process::id(), SPAWNED.fetch_add(1, Relaxed));
        let child = command.env(MARK, &mark).spawn()?;
        let leader = child.id().and_then(|pid| Pid::from_raw(pid as i32)).ok_or(io::ErrorKind::NotFound)?;
        prepare(leader);
        Ok((child, Self { leader, born: of(leader).map_or(0, |process| process.born), mark: format!("{MARK}={mark}") }))
    }

    fn members(&self, Table(all): &Table) -> Vec<Process> {
        let (heir, leader) = (heir(), self.leader.as_raw_pid());
        // The number of a leader that is gone, and of its group, can be somebody else's by now.
        let reused = all.iter().any(|process| process.pid == self.leader && process.born != self.born);
        let mut rest = all.clone();
        let fresh: Vec<_> = rest
            .extract_if(.., |process| {
                !reused && (process.pid == self.leader || process.group == leader)
                    || process.parent == heir && process.born >= self.born && carries(process.pid, leader, &self.mark)
            })
            .collect();
        grown(fresh, rest)
    }

    /// The same with an agent that the system runs apart for it. It counts, and nothing here can end it.
    fn whole(&self, table: &Table) -> Vec<Process> {
        let agent = handed(self.leader, self.born, &table.0);
        let apart = agent.map(|agent| grown(vec![agent], table.0.clone()));
        self.members(table).into_iter().chain(apart.into_iter().flatten()).collect()
    }

    /// Whether there was anybody to hear it.
    pub fn signal(&self, signal: Signal) -> bool {
        let members = self.members(&Table::read());
        for process in &members {
            // One that ended meanwhile needs nothing more.
            let _ = kill_process(process.pid, signal);
        }
        !members.is_empty()
    }

    pub fn end(&self) {
        // One that was starting another when it was found has left one more.
        let _ = (0..20).any(|_| !self.signal(Signal::KILL));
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
        self.members(table).into_iter().filter_map(shown).collect()
    }
}

/// Those that run of these, and all that comes from them in the `rest`.
fn grown(mut fresh: Vec<Process>, mut rest: Vec<Process>) -> Vec<Process> {
    let mut found = vec![];
    while !fresh.is_empty() {
        let next = rest
            .extract_if(.., |process| fresh.iter().any(|parent| parent.pid.as_raw_pid() == process.parent))
            .collect();
        found.append(&mut fresh);
        fresh = next;
    }
    found.retain(|process| !process.dead);
    found
}
