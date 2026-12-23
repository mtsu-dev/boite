//! What processes and graphics cards do right now, as the kernel counts it.

use crate::machine::{Card, Held, Moved};
use std::{fs, path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, time::timeout};

/// The processes and the threads that one look at a tree of them reads, at most.
const PROCESSES: usize = 512;
const THREADS: usize = 2048;
/// How long the tool of NVIDIA has to answer.
const PATIENCE: Duration = Duration::from_secs(2);

/// What each thread of these processes read from the disks and wrote to them. A process takes over what a child it
/// waited for had counted, so the count of the whole process would hold it twice.
pub fn moved(processes: &[u32]) -> Vec<Moved> {
    let threads = processes.iter().take(PROCESSES).flat_map(|pid| {
        let threads = fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten();
        threads.map(|thread| thread.path())
    });
    threads.take(THREADS).filter_map(|thread| of_thread(&thread)).collect()
}

fn of_thread(thread: &Path) -> Option<Moved> {
    let since = born(thread)?;
    let counted = fs::read_to_string(thread.join("io")).ok()?;
    // Its number could have gone to another one in between.
    if born(thread)? != since {
        return None;
    }
    let count = |name: &str| counted.lines().find_map(|line| line.strip_prefix(name))?.trim().parse().ok();
    let id = thread.file_name()?.to_string_lossy().parse().ok()?;
    Some(Moved { id: (id, since), read: count("read_bytes:")?, written: count("write_bytes:")? })
}

/// When a thread started, in ticks since the machine did.
fn born(thread: &Path) -> Option<u64> {
    let stat = fs::read_to_string(thread.join("stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

/// How the group a process is in stands to its `memory.high`, or `None` where it has none, or the kernel does not say
/// how long its processes waited.
pub fn held(pid: u32) -> Option<Held> {
    held_in(&fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?, Path::new("/sys/fs/cgroup"))
}

fn held_in(groups: &str, root: &Path) -> Option<Held> {
    // A group outside of the ones this core sees begins with `/..`.
    let group = groups.lines().find_map(|line| line.strip_prefix("0::/")).filter(|group| !group.contains(".."))?;
    let read = |file: &str| fs::read_to_string(root.join(group).join(file)).ok();
    let number = |file: &str| read(file)?.trim().parse().ok();
    let most = number("memory.high")?;
    let events = read("memory.events")?;
    let times = events.lines().find_map(|line| line.strip_prefix("high "))?.trim().parse().ok()?;
    let pressure = read("memory.pressure")?;
    let some = pressure.lines().find(|line| line.starts_with("some "))?;
    let waited = Duration::from_micros(some.rsplit_once("total=")?.1.trim().parse().ok()?);
    Some(Held { group: group.into(), most, used: number("memory.current")?, times, waited })
}

/// The driver of NVIDIA tells of its own cards, the one of AMD writes it in files, and of the others it is only known
/// that they are there.
pub async fn cards() -> Option<Vec<Card>> {
    let mut cards = of_nvidia().await;
    let known = !cards.is_empty();
    cards.extend(in_files(Path::new("/sys/class/drm"), known));
    Some(cards)
}

async fn of_nvidia() -> Vec<Card> {
    let mut command = Command::new("nvidia-smi");
    command.args(["--query-gpu=name,utilization.gpu,memory.used,memory.total", "--format=csv,noheader,nounits"]);
    command.stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    match timeout(PATIENCE, command.output()).await {
        Ok(Ok(said)) if said.status.success() => told(&String::from_utf8_lossy(&said.stdout)),
        _ => vec![],
    }
}

fn told(said: &str) -> Vec<Card> {
    let card = |line: &str| {
        let fields: Vec<_> = line.split(',').map(str::trim).collect();
        let [name @ .., percent, used, total] = &fields[..] else { return None };
        let bytes = |text: &str| text.parse::<u64>().ok().map(|megabytes| megabytes << 20);
        let name = name.join(", ");
        (!name.is_empty()).then(|| Card { name, percent: percent.parse().ok(), used: bytes(used), total: bytes(total) })
    };
    said.lines().filter_map(card).collect()
}

fn in_files(folder: &Path, without_nvidia: bool) -> Vec<Card> {
    let is_card = |name: &str| name.strip_prefix("card").is_some_and(|rest| rest.parse::<u32>().is_ok());
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.retain(|name| is_card(name));
    names.sort();
    let card = |name: String| {
        let read = |file: &str| {
            Some(fs::read_to_string(folder.join(&name).join("device").join(file)).ok()?.trim().to_string())
        };
        let maker = match &*read("vendor")?.to_lowercase() {
            "0x1002" => "AMD",
            "0x8086" => "Intel",
            "0x10de" if !without_nvidia => "NVIDIA",
            _ => return None,
        };
        Some(Card {
            name: read("product_name").filter(|name| !name.is_empty()).unwrap_or_else(|| format!("{maker} GPU")),
            percent: read("gpu_busy_percent").and_then(|text| text.parse().ok()),
            used: read("mem_info_vram_used").and_then(|text| text.parse().ok()),
            total: read("mem_info_vram_total").and_then(|text| text.parse().ok()),
        })
    };
    names.into_iter().filter_map(card).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("boite-{name}-{}", std::process::id()));
        for (file, text) in files {
            let file = folder.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        folder
    }

    #[test]
    fn the_cards_of_each_maker_say_what_they_can() {
        let nvidia = told("NVIDIA GeForce RTX 4070, 12, 1024, 12282\nTesla, [N/A], [N/A], [N/A]\n\n");
        let card = |name: &str, percent, used, total| Card { name: name.into(), percent, used, total };
        assert_eq!(
            nvidia,
            [
                card("NVIDIA GeForce RTX 4070", Some(12.0), Some(1 << 30), Some(12_282 << 20)),
                card("Tesla", None, None, None)
            ]
        );
        let files = folder(
            "cards",
            &[
                ("card0/device/vendor", "0x1002\n"),
                ("card0/device/gpu_busy_percent", "37\n"),
                ("card0/device/mem_info_vram_used", "10\n"),
                ("card0/device/mem_info_vram_total", "20\n"),
                ("card1/device/vendor", "0x10de\n"),
                ("card1-HDMI-A-1/device/vendor", "0x1002\n"),
                ("card2/device/vendor", "0x8086\n"),
            ],
        );
        let (amd, intel) = (card("AMD GPU", Some(37.0), Some(10), Some(20)), card("Intel GPU", None, None, None));
        assert_eq!(in_files(&files, true), [amd.clone(), intel.clone()]);
        assert_eq!(in_files(&files, false), [amd, card("NVIDIA GPU", None, None, None), intel]);
        fs::remove_dir_all(files).unwrap();
    }

    #[test]
    fn a_group_tells_how_often_and_how_long_it_was_held() {
        let files = folder(
            "group",
            &[
                ("a/b/memory.high", "1000\n"),
                ("a/b/memory.current", "990\n"),
                ("a/b/memory.events", "low 0\nhigh 7\nmax 0\n"),
                ("a/b/memory.pressure", "some avg10=0.00 avg60=0.00 total=2500\nfull avg10=0.00 total=9\n"),
                ("free/memory.high", "max\n"),
            ],
        );
        let held = held_in("1:cpu:/x\n0::/a/b\n", &files).unwrap();
        assert_eq!((held.most, held.used, held.times), (1000, 990, 7));
        assert_eq!((held.waited, &*held.group), (Duration::from_micros(2500), "a/b"));
        assert_eq!(held_in("0::/free\n", &files), None, "nothing holds it");
        assert_eq!(held_in("0::/../a/b\n", &files), None);
        assert_eq!(held_in("4:memory:/a/b\n", &files), None);
        fs::remove_file(files.join("a/b/memory.pressure")).unwrap();
        assert_eq!(held_in("0::/a/b\n", &files), None, "how often says nothing without how long");
        fs::remove_dir_all(files).unwrap();
    }

    #[test]
    fn a_thread_tells_what_it_wrote() {
        let own = moved(&[std::process::id()]);
        assert!(own.iter().any(|thread| thread.id.0 == std::process::id()), "{own:?}");
        assert!(moved(&[u32::MAX]).is_empty());
    }
}
