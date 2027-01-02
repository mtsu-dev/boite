//! The processes of Linux, as `/proc` shows them.

mod behind;
mod boxed;
mod changes;
pub mod computer;
pub mod desktop;
mod fence;
mod filter;
pub mod machine;
pub mod mouse;
mod network;
mod sandbox;
mod service;
mod traffic;
mod tree;
pub mod view;
mod work;

pub use behind::Behind;
pub use boxed::handed;
pub use changes::Changes;
pub use fence::fence;
pub use network::adapters;
pub use sandbox::Walls;
pub use service::{apart, is_stopped};
pub use traffic::traffic;
pub use tree::Tree;

use super::{
    Process as Shown,
    unix::family::{Process, SHARED},
};
use rustix::{
    process::{Pid, WaitOptions, getpid, set_child_subreaper, waitpid},
    time::{ClockId, clock_gettime},
};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use tokio::signal::unix::{SignalKind, signal};

/// How the core hears of the processes of an agent, in the words of the contract and in ours.
pub const FOLLOWS: (&str, &str, &str) =
    ("poll", "port-failed", "every process of an agent, at each look: to hear of the shortest too is Windows-only");

/// What counts the bytes of the disks and of the network for an agent, in the words of the contract.
pub const METERS: [&str; 2] = ["linux-proc-io", "linux-tcp-info"];

/// What holds the machine back from its sleep, the first that is allowed to. To hold back only what follows idleness
/// is allowed to anybody, but it also keeps the screen from locking.
pub const AWAKE: &[&[&str]] = &[
    &["systemd-inhibit", "--what=sleep", "--who=Boite", "--why=Agents are working", "--mode=block"],
    &["systemd-inhibit", "--what=idle", "--who=Boite", "--why=Agents are working", "--mode=block"],
];

/// The program to start for `git`.
pub fn git() -> PathBuf {
    "git".into()
}

/// The developer tools of a system that installs them apart, as only macOS does.
pub fn has_tools() -> bool {
    true
}

/// And only there does a program that needs them ask for them in a window.
pub fn hush_tools() {}

pub fn hushed() -> Option<(&'static str, Option<&'static str>)> {
    None
}

/// Whether what happens on the disk of a folder all goes through this system, which tells of nothing else.
pub fn is_heard(folder: &Path) -> bool {
    let Ok(disk) = rustix::fs::statfs(folder) else { return false };
    // NFS, the three of Windows shares, 9P as WSL has it, FUSE, Ceph and the folders VirtualBox shares.
    !matches!(
        disk.f_type as u32,
        0x6969 | 0x517b | 0xff53_4d42 | 0xfe53_4d42 | 0x0102_1997 | 0x6573_5546 | 0x00c3_6400 | 0x786f_4256
    )
}

/// What puts a program in the box of a conversation: this core runs beside the boxes of BoiteOS, not in one.
pub fn launcher() -> Option<&'static str> {
    let has_shims = |path| env::split_paths(&path).any(|folder| folder == Path::new("/usr/lib/boiteos/agents/bin"));
    let is_set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
    let is_beside = is_set("BOITEOS_AGENTS_SOCKET") || env::var_os("PATH").is_some_and(has_shims);
    (is_beside && !is_set("BOITEOS_THREAD")).then_some("/usr/bin/os")
}

/// Where this machine keeps the certificates it trusts, for a program that brings its own library for them and looks
/// where another system would have them. Nothing when a variable already says so.
pub fn certificates() -> Option<String> {
    if ["SSL_CERT_FILE", "SSL_CERT_DIR"].iter().any(|name| env::var_os(name).is_some()) {
        return None;
    }
    let places = [
        "/etc/ssl/certs/ca-bundle.crt",
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
        "/etc/ssl/cert.pem",
    ];
    let mut places = env::var("NIX_SSL_CERT_FILE").into_iter().chain(places.map(String::from));
    places.find(|path| Path::new(path).is_absolute() && Path::new(path).exists())
}

/// Gives back the memory in which the system keeps what was read of a file. It would drop what other programs use before
/// it finds out that nobody reads this one again.
pub fn read_once(file: &fs::File) {
    let _ = rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed);
}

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

/// Gives back what this process has no more use for. The C library keeps it for the next time, unless it lies at the very
/// end of a pool.
pub fn give_back_memory() {
    #[cfg(target_env = "gnu")]
    {
        unsafe extern "C" {
            fn malloc_trim(kept: usize) -> std::ffi::c_int;
        }
        // SAFETY: it lets go of whole pages that nothing uses, under the locks of the pools.
        unsafe { malloc_trim(0) };
    }
}

/// What a machine that names no language is taken for.
pub const LANGUAGE: &str = "C.UTF-8";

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

/// Only a Mac plays an iPhone.
pub const SIMULATORS: bool = false;

/// Where Android Studio puts its tools, from the home folder.
pub const ANDROID_SDK: &str = "Android/Sdk";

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

pub fn processes() -> Vec<Process> {
    let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
    entries.filter_map(|entry| of(Pid::from_raw(entry.file_name().to_str()?.parse().ok()?)?)).collect()
}

pub fn of(pid: Pid) -> Option<Process> {
    parse(pid, &fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// The folder that each git works in, as far as this user may know.
pub fn git_places() -> impl Iterator<Item = PathBuf> {
    let programs = fs::read_dir("/proc").into_iter().flatten().flatten().map(|program| program.path());
    let all = programs.filter(|program| fs::read(program.join("comm")).is_ok_and(|name| name == b"git\n"));
    all.filter_map(|program| fs::read_link(program.join("cwd")).ok())
}

/// How this run of a program is told from a later one that was given its number: no step of the clock moves it.
pub fn start_key() -> Option<String> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(format!("{}:{}", boot.trim(), of(getpid())?.born))
}

/// What a program that starts now would have as its `born`.
pub fn now() -> u64 {
    let now = clock_gettime(ClockId::Boottime);
    now.tv_sec.cast_unsigned() * 100 + now.tv_nsec.cast_unsigned() / 10_000_000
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
        // The kernel counts for programs in hundredths of a second, whatever it uses itself.
        busy: Duration::from_millis(10 * (11..=14).filter_map(number).sum::<u64>()),
        born: number(19)?,
    })
}

/// Whether it was started with this variable.
fn has(pid: Pid, wanted: &str) -> bool {
    let environment = fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
    environment.split(|byte| *byte == 0).any(|variable| variable == wanted.as_bytes())
}

/// Whether it works for every conversation of its agent.
pub fn is_shared(pid: Pid) -> bool {
    has(pid, SHARED)
}

/// Only a Mac opens an app for another program.
pub fn is_app_of(_pid: Pid, _leader: Pid) -> bool {
    false
}

/// When the machine runs out of memory, an agent goes before the rest of what the person has open.
pub fn prepare(leader: Pid) {
    let _ = fs::write(format!("/proc/{leader}/oom_score_adj"), "500");
}

pub fn memory(pid: Pid) -> Option<u64> {
    kept(&fs::read_to_string(format!("/proc/{pid}/status")).ok()?)
}

/// A process as a person sees it, or `None` once it is gone.
pub fn shown(process: Process) -> Option<Shown> {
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
        busy: process.busy.as_millis() as u64,
        memory: kept(&status)?,
        peak: kilobytes(&status, "VmHWM:"),
        moved: bytes("rchar:").zip(bytes("wchar:")).map(|(read, wrote)| read + wrote),
        ended: None,
    })
}

/// What only this process keeps in memory, and what it shares on purpose. The files it has mapped are left out: they
/// belong to everybody, and go when the memory is needed. The kernel of an old phone does not tell them apart.
fn kept(status: &str) -> Option<u64> {
    let own = kilobytes(status, "RssAnon:").map(|own| own + kilobytes(status, "RssShmem:").unwrap_or(0));
    own.or_else(|| kilobytes(status, "VmRSS:"))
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
        for pid in children().filter(|pid| !ours.contains(&pid.as_raw_pid().cast_unsigned())) {
            // Nothing happens to one that runs.
            let _ = waitpid(Some(pid), WaitOptions::NOHANG);
        }
    }
}

/// The children of this process: each of its threads has those it started or adopted.
fn children() -> impl Iterator<Item = Pid> {
    let threads = fs::read_dir("/proc/self/task").into_iter().flatten().flatten();
    let lists = threads.filter_map(|thread| fs::read_to_string(thread.path().join("children")).ok());
    lists.flat_map(|list| list.split(' ').filter_map(|pid| Pid::from_raw(pid.parse().ok()?)).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_can_hold_anything() {
        let stat = "42 (a) S (b) Z 7 40 40 0 -1 4194304 121 0 0 0 3 4 5 6 20 0 1 0 24279939 4153344 531";
        let found = parse(Pid::from_raw(42).unwrap(), stat).unwrap();
        assert_eq!(
            (found.parent, found.group, found.busy.as_millis(), found.born, found.dead),
            (7, 40, 180, 24_279_939, true)
        );
    }

    #[test]
    fn what_a_process_keeps_is_known_on_an_old_kernel_too() {
        let old = "VmHWM:\t     900 kB\nVmRSS:\t     800 kB\nVmData:\t     100 kB\n";
        assert_eq!(kept(old), Some(800 << 10));
        let parts = "RssAnon:\t     300 kB\nRssFile:\t     490 kB\nRssShmem:\t      10 kB\n";
        assert_eq!(kept(&format!("{old}{parts}")), Some(310 << 10));
        assert_eq!(kept("Name:\tkthreadd\n"), None, "one of the kernel has none");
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
