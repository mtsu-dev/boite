//! What a person does on this machine comes before what its agents do.
//!
//! Two programs of one control group share the processors by their niceness, and two of different ones by the weights
//! of those groups alone. A desktop gives each program a group of its own, so the agents go where systemd keeps what
//! may wait, `background.slice`. Without systemd they share a group with what the person runs, and niceness counts.

use super::service::unit;
use rustix::{
    fs::{Mode, OFlags, open},
    io::write,
    process::nice,
};
use std::{
    cell::{Cell, OnceCell},
    fs::{self, File},
    io::{Read, Write},
    os::{fd::AsFd, unix::process::CommandExt},
    process::{self, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    thread,
    time::Duration,
};

const NICE: i32 = 10;

/// What the first agent waits for systemd, at most. It takes tens of milliseconds, from when the host starts.
const LIMIT: Duration = Duration::from_secs(1);

/// The group of the agents, for as long as this is kept.
struct Place {
    /// A process that writes itself in here belongs to it.
    members: Arc<File>,
    /// Keeps it there while no agent runs: systemd removes a group that is empty.
    _holder: ChildStdin,
}

pub struct Behind {
    asked: Receiver<Option<Place>>,
    place: OnceCell<Option<Place>>,
    /// How long the next agent waits for it. Only the first one does.
    patience: Cell<Duration>,
}

impl Behind {
    pub fn new() -> Self {
        let (made, asked) = channel();
        // The host does not wait for it, and may be gone by then.
        thread::spawn(move || drop(made.send(make())));
        Self { asked, place: OnceCell::new(), patience: Cell::new(LIMIT) }
    }

    /// An agent that is started before systemd answered goes without, and does not decide for the next.
    fn place(&self) -> Option<&Place> {
        if self.place.get().is_none() {
            let place = self.asked.recv_timeout(self.patience.take()).ok()?;
            let _ = self.place.set(place);
        }
        self.place.get()?.as_ref()
    }

    /// Has this program, and with it all that it starts, come after the person.
    pub fn put(&self, command: &mut Command) {
        let members = self.place().map(|place| place.members.clone());
        // SAFETY: between fork and exec a child may only make system calls, and these are. What the system refuses
        // leaves an agent as quick as the person, which is no reason not to start it.
        unsafe {
            command.pre_exec(move || {
                let _ = nice(NICE);
                let _ = match &members {
                    Some(members) => write(members.as_fd(), b"0"),
                    // Without groups the kernel gives every session the same share, and this one says so of itself.
                    None => open(c"/proc/self/autogroup", OFlags::WRONLY, Mode::empty())
                        .and_then(|session| write(session, b"10")),
                };
                Ok(())
            });
        }
    }
}

/// Asks systemd for the group. Nothing where a person has none, or gave the service of Boite limits of its own: those
/// hold for its agents, which stay in it then.
fn make() -> Option<Place> {
    let groups = groups("self")?;
    let own = folder(&groups)?;
    let is_set = |name: &str, free: &str| fs::read_to_string(own.clone() + name).is_ok_and(|set| set.trim() != free);
    if is_set("memory.high", "max") || is_set("memory.max", "max") || is_set("cpu.weight", "100") {
        return None;
    }
    let mut asks = Command::new("systemd-run");
    asks.args(["--user", "--scope", "--quiet", "--collect", "--slice=background.slice", "--property=Delegate=yes"]);
    if let Some(unit) = unit(&groups) {
        // Whoever stops what this process is in means its agents too, but only once Boite has said that they stop.
        asks.args([format!("--property=BindsTo={unit}"), format!("--property=Before={unit}")]);
    }
    asks.args([&format!("--unit=boite-agents-{}", process::id()), "--", "cat"]);
    let mut holder = asks.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut to = holder.stdin.take()?;
    // It answers once it runs, and by then it is in there.
    to.write_all(b"\n").ok()?;
    holder.stdout.take()?.read_exact(&mut [0]).ok()?;
    let members = folder(&self::groups(&holder.id().to_string())?)? + "cgroup.procs";
    Some(Place { members: Arc::new(File::options().write(true).open(members).ok()?), _holder: to })
}

fn groups(pid: &str) -> Option<String> {
    fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()
}

/// Where the system shows the control group a process is in.
fn folder(groups: &str) -> Option<String> {
    let group = groups.lines().find_map(|line| line.strip_prefix("0::"))?;
    Some(format!("/sys/fs/cgroup{}/", group.trim_end_matches('/')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_too_early_does_not_decide_for_the_next() {
        let (made, asked) = channel();
        let behind = Behind { asked, place: OnceCell::new(), patience: Cell::default() };
        assert!(behind.place().is_none());
        let mut holder = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
        let members = Arc::new(File::open("/dev/null").unwrap());
        made.send(Some(Place { members, _holder: holder.stdin.take().unwrap() })).unwrap();
        assert!(behind.place().is_some());
        drop(behind);
        holder.wait().unwrap();
    }
}
