//! The processes of Linux, as `/proc` shows them.

mod changes;
pub mod desktop;
pub mod machine;
mod tree;
pub mod view;

pub use changes::Changes;
pub use tree::{Tree, identity};

use super::{Process as Shown, Usage};
use rustix::process::{Pid, Signal, WaitOptions, getpid, kill_process, set_child_subreaper, waitpid};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    signal::unix::{SignalKind, signal},
};

/// A variable a child hands on to all it starts. It tells whose a process is that left the group and lost its parent.
const MARK: &str = "BOITE_GROUP";

/// How the core hears of the processes of an agent, in the words of the contract and in ours.
pub const FOLLOWS: (&str, &str, &str) =
    ("poll", "port-failed", "every process of an agent, when the core looks: one between two looks is missed");

/// What holds the machine back from its sleep, the first that is allowed to. To hold back only what follows idleness
/// is allowed to anybody, but it also keeps the screen from locking.
pub const AWAKE: &[&[&str]] = &[
    &["systemd-inhibit", "--what=sleep", "--who=Boite", "--why=Agents are working", "--mode=block"],
    &["systemd-inhibit", "--what=idle", "--who=Boite", "--why=Agents are working", "--mode=block"],
];

/// Has the threads of this process share two pools of memory. The C library gives each thread one of its own, and
/// every pool keeps the most it ever held: a core that has answered for a while would hold twice what it needs.
pub fn share_memory() {
    #[cfg(target_env = "gnu")]
    {
        const M_ARENA_MAX: std::ffi::c_int = -8;
        unsafe extern "C" {
            fn mallopt(setting: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        // SAFETY: it takes two numbers and changes how later requests are served, never memory already given.
        unsafe { mallopt(M_ARENA_MAX, 2) };
    }
}

/// The folder of a person's documents, where the desktop says that it is elsewhere than in `~/Documents`.
pub fn documents() -> Option<PathBuf> {
    let home = env::home_dir()?;
    let told = env::var_os("XDG_CONFIG_HOME").filter(|told| !told.is_empty());
    let settings = told.map_or_else(|| home.join(".config"), PathBuf::from);
    documents_in(&fs::read_to_string(settings.join("user-dirs.dirs")).ok()?, &home)
}

fn documents_in(settings: &str, home: &Path) -> Option<PathBuf> {
    let value = settings.lines().find_map(|line| line.strip_prefix("XDG_DOCUMENTS_DIR=\"")?.split_once('"'))?.0;
    let folder = match value.strip_prefix("$HOME") {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => value.into(),
    };
    // The home folder itself: the desktop has no such folder.
    (folder.is_absolute() && folder != home).then_some(folder)
}

pub const BROWSERS: &[&str] =
    &["/opt/google/chrome/chrome", "/opt/google/chrome-beta/chrome", "/opt/google/chrome-unstable/chrome"];

/// What has a browser draw on the graphics card: nothing at all where this user can open none. Vulkan needs no display.
pub fn graphics() -> Option<&'static [&'static str]> {
    let opens = |node: fs::DirEntry| fs::File::options().read(true).write(true).open(node.path()).is_ok();
    let mut nodes = fs::read_dir("/dev/dri").ok()?.flatten();
    nodes.any(|node| node.file_name().to_string_lossy().starts_with("renderD") && opens(node)).then(|| {
        let mut drivers =
            ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d"].iter().filter_map(|folder| fs::read_dir(folder).ok());
        if drivers.any(|mut found| found.next().is_some()) { &["--use-angle=vulkan"][..] } else { &[] }
    })
}

/// Every process there is, at one moment.
pub struct Table(Vec<Process>);

#[derive(Clone, Copy, Debug)]
struct Process {
    pid: Pid,
    parent: i32,
    group: i32,
    /// Ticks a processor spent on it and on the children it buried.
    busy: u64,
    /// The tick it started at: another process may have its number later, never both.
    born: u64,
    /// It ended, and its parent has not looked yet.
    dead: bool,
}

impl Table {
    pub fn read() -> Self {
        let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
        Self(entries.filter_map(|entry| process(entry.file_name().to_str()?.parse().ok()?)).collect())
    }
}

fn process(pid: i32) -> Option<Process> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse(Pid::from_raw(pid)?, &stat)
}

/// How this run of a program is told from a later one that was given its number: no step of the clock moves it.
pub fn start_key() -> Option<String> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(format!("{}:{}", boot.trim(), process(process::id().cast_signed())?.born))
}

/// `42 (name) S 1 42 ...`, where the name may hold anything, spaces and parentheses included.
fn parse(pid: Pid, stat: &str) -> Option<Process> {
    let fields: Vec<_> = stat.rsplit_once(") ")?.1.split(' ').collect();
    let number = |place: usize| fields.get(place)?.parse::<u64>().ok();
    Some(Process {
        pid,
        dead: matches!(fields[0], "Z" | "X"),
        parent: fields.get(1)?.parse().ok()?,
        group: fields.get(2)?.parse().ok()?,
        busy: (11..=14).filter_map(number).sum(),
        born: number(19)?,
    })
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
        // When the machine runs out of memory, an agent goes before the rest of what the person has open.
        let _ = fs::write(format!("/proc/{leader}/oom_score_adj"), "500");
        let born = process(leader.as_raw_pid()).map_or(0, |process| process.born);
        Ok((child, Self { leader, born, mark }))
    }

    fn members(&self, Table(all): &Table) -> Vec<Process> {
        let (own, leader) = (getpid().as_raw_pid(), self.leader.as_raw_pid());
        // The number of a leader that is gone, and of its group, can be somebody else's by now.
        let reused = all.iter().any(|process| process.pid == self.leader && process.born != self.born);
        let mut rest = all.clone();
        let mut fresh: Vec<_> = rest
            .extract_if(.., |process| {
                !reused && (process.pid == self.leader || process.group == leader)
                    || process.parent == own && self.marked(process.pid)
            })
            .collect();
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

    fn marked(&self, pid: Pid) -> bool {
        let environment = fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
        let mark = format!("{MARK}={}", self.mark);
        environment.split(|byte| *byte == 0).any(|variable| variable == mark.as_bytes())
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

    pub fn usage(&self, table: &Table) -> Option<Usage> {
        let members = self.members(table);
        // The kernel counts for programs in hundredths of a second, whatever it uses itself.
        let busy = Duration::from_millis(10 * members.iter().map(|process| process.busy).sum::<u64>());
        let status = |process: &Process| fs::read_to_string(format!("/proc/{}/status", process.pid)).ok();
        let memory = members.iter().filter_map(|process| memory(&status(process)?)).sum();
        Some(Usage { processes: members.len() as u32, busy, memory })
    }

    pub fn inside(&self, table: &Table) -> Vec<Shown> {
        self.members(table).into_iter().filter_map(shown).collect()
    }
}

/// A process as a person sees it, or `None` once it is gone.
fn shown(process: Process) -> Option<Shown> {
    static BOOT: OnceLock<u64> = OnceLock::new();
    // Read once, or a clock that is set right would make every process another one.
    let boot = BOOT.get_or_init(|| {
        let text = fs::read_to_string("/proc/stat").unwrap_or_default();
        line(&text, "btime").and_then(|seconds| seconds.parse().ok()).unwrap_or(0)
    });
    let file = |name| fs::read_to_string(format!("/proc/{}/{name}", process.pid)).unwrap_or_default();
    let (words, status, moved) = (file("cmdline"), file("status"), file("io"));
    let program = fs::read_link(format!("/proc/{}/exe", process.pid)).ok()?.to_string_lossy().into_owned();
    let bytes = |name| line(&moved, name)?.parse::<u64>().ok();
    Some(Shown {
        pid: process.pid.as_raw_pid().cast_unsigned(),
        parent: u32::try_from(process.parent).ok(),
        program: program.trim_end_matches(" (deleted)").into(),
        line: Some(words.trim_end_matches('\0').replace('\0', " ")).filter(|line| !line.is_empty()),
        since: boot * 1000 + process.born * 10,
        busy: process.busy * 10,
        memory: memory(&status)?,
        peak: kilobytes(&status, "VmHWM:"),
        moved: bytes("rchar:").zip(bytes("wchar:")).map(|(read, wrote)| read + wrote),
        ended: None,
    })
}

/// What only this process keeps in memory, and what it shares on purpose. The files it has mapped are left out: they
/// belong to everybody, and go when the memory is needed.
fn memory(status: &str) -> Option<u64> {
    Some(kilobytes(status, "RssAnon:")? + kilobytes(status, "RssShmem:").unwrap_or(0))
}

/// The bytes of a line that counts them by the thousand.
fn kilobytes(status: &str, name: &str) -> Option<u64> {
    Some(line(status, name)?.trim_end_matches("kB").trim().parse::<u64>().ok()? << 10)
}

/// The rest of the line that starts with `name`.
fn line<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| line.strip_prefix(name)).map(str::trim)
}

/// A process whose parent ends becomes a child of the host, which has to bury it.
pub struct Orphans(tokio::signal::unix::Signal);

impl Orphans {
    pub fn adopt() -> io::Result<Self> {
        set_child_subreaper(Some(getpid()))?;
        Ok(Self(signal(SignalKind::child())?))
    }

    /// Waits until some child of the host ends.
    pub async fn ended(&mut self) {
        self.0.recv().await;
    }

    /// Buries the adopted that ended. How one of `ours` did is for whoever waits for it.
    pub fn bury(&self, ours: &[u32]) {
        let (Table(all), own) = (Table::read(), getpid().as_raw_pid());
        for process in all.iter().filter(|process| process.dead && process.parent == own) {
            if !ours.contains(&process.pid.as_raw_pid().cast_unsigned()) {
                let _ = waitpid(Some(process.pid), WaitOptions::NOHANG);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_can_hold_anything() {
        let stat = "42 (a) S (b) Z 7 40 40 0 -1 4194304 121 0 0 0 3 4 5 6 20 0 1 0 24279939 4153344 531";
        let found = parse(Pid::from_raw(42).unwrap(), stat).unwrap();
        assert_eq!((found.parent, found.group, found.busy, found.born, found.dead), (7, 40, 18, 24_279_939, true));
    }

    #[test]
    fn the_desktop_says_where_documents_are() {
        let home = Path::new("/home/one");
        for (value, folder) in [
            ("$HOME/Dokumente", Some("/home/one/Dokumente")),
            ("/data/papers", Some("/data/papers")),
            ("$HOME", None),
            ("$HOME/", None),
            ("$HOMELAND/a", None),
            ("papers", None),
        ] {
            let settings = format!("# written by the desktop\nXDG_MUSIC_DIR=\"/m\"\nXDG_DOCUMENTS_DIR=\"{value}\"\n");
            assert_eq!(documents_in(&settings, home).as_deref(), folder.map(Path::new), "{value}");
        }
        assert_eq!(documents_in("#XDG_DOCUMENTS_DIR=\"/a\"", home), None);
    }
}
