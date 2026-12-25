//! What an agent left running with nobody above it.
//!
//! A process whose parent ended is one, unless a shell only borrowed that parent. Git for Windows starts a copy of its
//! shell for each command, and the copy ends as soon as the command runs: what it leaves belongs to that shell.

use std::{
    collections::HashMap,
    hash::BuildHasher,
    sync::{Arc, OnceLock},
};

/// How long, in milliseconds, one is left alone: what it waits for may be on its way.
const YOUNG: u64 = 10_000;

/// A process as those it started know it, even once it ended.
#[derive(Debug, Default)]
pub struct Kin {
    pub pid: u32,
    /// Milliseconds since 1970, as all times here.
    pub since: u64,
    /// Empty for one that ended before anybody could ask.
    pub program: String,
    /// The number of its parent, which may be another's by now.
    pub above: Option<u32>,
    pub parent: Option<Arc<Self>>,
    /// Its exit code, and when that was.
    pub ended: OnceLock<(i32, u64)>,
}

impl Kin {
    /// The parent of one that starts, among all that ever had these numbers.
    pub fn parent_of<S: BuildHasher>(known: &HashMap<u32, Arc<Self>, S>, above: u32, since: u64) -> Option<Arc<Self>> {
        let parent = known.get(&above)?;
        let was_there = parent.since <= since && parent.ended.get().is_none_or(|(_, at)| *at >= since);
        was_there.then(|| parent.clone())
    }

    /// Whether it is one of `these`, which run, or came from one, whatever ended in between.
    pub fn is_of(&self, these: &[u32]) -> bool {
        let runs = self.ended.get().is_none();
        runs && these.contains(&self.pid) || self.parent.as_ref().is_some_and(|parent| parent.is_of(these))
    }

    /// The shell that runs what its copy started for it.
    fn shell(&self) -> Option<&Self> {
        let copy = self.parent.as_deref().filter(|copy| copy.ended.get().is_some_and(|(code, _)| *code == 0))?;
        let shell = copy.parent.as_deref().filter(|shell| shell.ended.get().is_none())?;
        let name = shell.program.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
        let is_shell = ["sh.exe", "bash.exe", "dash.exe", "zsh.exe"].contains(&&*name);
        let is_copy = copy.program.is_empty() || copy.program.eq_ignore_ascii_case(&shell.program);
        (is_shell && is_copy).then_some(shell)
    }
}

/// Those of `running` that nobody is above, with all they started. What `host` started is never one. `since` says when
/// a process that is none of these started, if it runs.
pub fn orphans(running: &[Arc<Kin>], host: u32, now: u64, since: impl Fn(u32) -> Option<u64>) -> Vec<Arc<Kin>> {
    let is_left = |kin: &&Arc<Kin>| {
        let Some(above) = kin.above.filter(|above| *above != host) else { return false };
        if kin.shell().is_some() || now.saturating_sub(kin.since) < YOUNG {
            return false;
        }
        match running.iter().find(|parent| parent.pid == above) {
            // Another has its number.
            Some(parent) => parent.since > kin.since,
            None => since(above).is_none_or(|since| since > kin.since),
        }
    };
    let mut found: Vec<_> = running.iter().filter(is_left).cloned().collect();
    let mut seen = 0;
    while let Some(parent) = found.get(seen).cloned() {
        let is_child = |kin: &&Arc<Kin>| {
            let above = kin.shell().map(|shell| shell.pid).or(kin.above);
            above == Some(parent.pid) && kin.since >= parent.since && !found.iter().any(|one| one.pid == kin.pid)
        };
        let children: Vec<_> = running.iter().filter(is_child).cloned().collect();
        found.extend(children);
        seen += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: u32 = 1;
    const NOW: u64 = 100_000;
    const NOBODY: [u32; 0] = [];

    /// A machine in which processes start and end, each a second after the last.
    #[derive(Default)]
    struct Machine {
        known: HashMap<u32, Arc<Kin>>,
        clock: u64,
    }

    impl Machine {
        fn start(&mut self, pid: u32, above: u32, program: &str) {
            self.clock += 1000;
            let since = self.clock;
            let parent = Kin::parent_of(&self.known, above, since);
            let program = program.into();
            self.known.insert(pid, Kin { pid, since, program, above: Some(above), parent, ..Kin::default() }.into());
        }

        fn end(&mut self, pid: u32, code: i32) {
            self.clock += 1000;
            self.known[&pid].ended.set((code, self.clock)).unwrap();
        }

        fn left(&self, now: u64) -> Vec<u32> {
            let running: Vec<_> = self.known.values().filter(|kin| kin.ended.get().is_none()).cloned().collect();
            // 900 is a process of somebody else, as old as the machine.
            let mut left: Vec<_> =
                orphans(&running, HOST, now, |pid| (pid == 900).then_some(0)).iter().map(|kin| kin.pid).collect();
            left.sort_unstable();
            left
        }
    }

    #[test]
    fn what_lost_its_parent_goes_with_all_it_started() {
        let mut machine = Machine::default();
        machine.start(10, HOST, "agent.exe");
        machine.start(20, 10, "cmd.exe");
        machine.start(30, 20, "server.exe");
        machine.start(40, 30, "worker.exe");
        machine.start(50, 900, "of somebody else.exe");
        assert_eq!(machine.left(NOW), NOBODY, "everybody has a parent");
        machine.end(20, 0);
        assert_eq!(machine.left(3000 + YOUNG - 1), NOBODY, "it may still be told what to do");
        assert_eq!(machine.left(NOW), [30, 40]);
        machine.start(20, 10, "another.exe");
        assert_eq!(machine.left(NOW), [30, 40], "a number is not a parent");
    }

    #[test]
    fn what_a_copy_that_ended_started_is_still_of_who_started_the_copy() {
        let mut machine = Machine::default();
        machine.start(10, HOST, "agent.exe");
        machine.start(20, 10, "gateway.exe");
        machine.start(30, 20, "bash.exe");
        machine.start(40, 30, "build.exe");
        machine.start(50, 10, "server.exe");
        machine.end(30, 0);
        let of = |machine: &Machine| [10, 20, 40, 50].map(|pid| machine.known[&pid].is_of(&[20]));
        assert_eq!(of(&machine), [false, true, true, false]);
        machine.end(20, 0);
        machine.start(20, 10, "another.exe");
        assert_eq!(of(&machine), [false, true, false, false], "a number is not a parent");
    }

    #[test]
    fn what_a_copy_of_a_shell_started_belongs_to_that_shell() {
        let (bash, mut machine) = (r"C:\Git\usr\bin\bash.exe", Machine::default());
        machine.start(10, HOST, "agent.exe");
        machine.start(20, 10, bash);
        machine.start(21, 20, r"c:\git\usr\bin\BASH.exe");
        machine.start(30, 21, "sleep.exe");
        machine.end(21, 0);
        assert_eq!(machine.left(NOW), NOBODY);
        // One that was gone before anybody could ask for its name.
        machine.start(22, 20, "");
        machine.start(31, 22, "sleep.exe");
        machine.end(22, 0);
        assert_eq!(machine.left(NOW), NOBODY);
        machine.end(20, 0);
        assert_eq!(machine.left(NOW), [30, 31], "the shell itself is gone");

        let mut machine = Machine::default();
        machine.start(10, HOST, "node.exe");
        machine.start(20, 10, "node.exe");
        machine.start(30, 20, "server.exe");
        machine.end(20, 0);
        assert_eq!(machine.left(NOW), [30], "no other program starts copies of itself for that");
    }
}
