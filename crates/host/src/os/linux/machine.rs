//! The machine as a whole.

use super::{super::unix::disk, kilobytes, line};
use crate::{
    command::{command, locate},
    machine::{Disk, Gpu, Gpus, Memory, Times},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// What the system calls itself.
pub fn label() -> Option<String> {
    Some(line(&fs::read_to_string("/etc/os-release").ok()?, "PRETTY_NAME=")?.trim_matches('"').into())
}

/// Where an administrator writes what they decide for everyone.
pub fn policy() -> PathBuf {
    "/etc/boite/policy.json".into()
}

pub fn processor() -> Option<String> {
    let text = fs::read_to_string("/proc/cpuinfo").ok()?;
    Some(line(&text, "model name")?.trim_start_matches([':', ' ']).into())
}

pub fn times() -> Option<Times> {
    let text = fs::read_to_string("/proc/stat").ok()?;
    // User, nice, system, idle, waiting for a disk, and what is done for the devices. Guests are counted in user.
    let ticks: Vec<u64> = line(&text, "cpu ")?.split(' ').take(8).filter_map(|ticks| ticks.parse().ok()).collect();
    Some(Times { idle: ticks.get(3)? + ticks.get(4)?, total: ticks.iter().sum() })
}

pub fn memory() -> Option<Memory> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    Some(Memory { total: kilobytes(&text, "MemTotal:")?, available: kilobytes(&text, "MemAvailable:") })
}

/// The cards as their drivers show them. That of NVIDIA says nothing itself, and has a program for it. How much a
/// process takes of one is not known.
pub async fn gpus(_processes: &[u32]) -> Option<Gpus> {
    let mut cards = nvidia().await;
    let mut found: Vec<_> = fs::read_dir("/sys/class/drm").into_iter().flatten().flatten().collect();
    found.sort_by_key(fs::DirEntry::file_name);
    let is_card = |name: &str| name.strip_prefix("card").is_some_and(|rest| rest.parse::<u32>().is_ok());
    for card in found.iter().filter(|card| card.file_name().to_str().is_some_and(is_card)) {
        let says = |name| Some(fs::read_to_string(card.path().join("device").join(name)).ok()?.trim().to_string());
        let maker = match says("vendor").as_deref() {
            Some("0x1002") => "AMD",
            Some("0x8086") => "Intel",
            Some("0x10de") if cards.is_empty() => "NVIDIA",
            _ => continue,
        };
        let bytes = |name| says(name)?.parse().ok();
        cards.push(Gpu {
            name: says("product_name").filter(|name| !name.is_empty()).unwrap_or_else(|| format!("{maker} GPU")),
            percent: says("gpu_busy_percent").and_then(|percent| percent.parse().ok()),
            used: bytes("mem_info_vram_used"),
            total: bytes("mem_info_vram_total"),
        });
    }
    Some(Gpus { cards, shares: None })
}

async fn nvidia() -> Vec<Gpu> {
    let asked = ["--query-gpu=name,utilization.gpu,memory.used,memory.total", "--format=csv,noheader,nounits"];
    let Some(program) = locate("nvidia-smi") else { return vec![] };
    let said = command(Path::new("/"), &program.to_string_lossy(), &asked, Duration::from_secs(2)).await;
    said.ok().filter(|said| said.ok).map_or(vec![], |said| listed(&said.stdout))
}

/// `NVIDIA T4, 12, 2048, 15360`, with the memory in megabytes. What a card does not know is `[N/A]`.
fn listed(said: &str) -> Vec<Gpu> {
    let card = |line: &str| {
        let [name, percent, used, total] = line.split(',').map(str::trim).collect::<Vec<_>>()[..] else { return None };
        let bytes = |megabytes: &str| Some(megabytes.parse::<u64>().ok()? << 20);
        Some(Gpu { name: name.into(), percent: percent.parse().ok(), used: bytes(used), total: bytes(total) })
    };
    said.lines().filter_map(card).collect()
}

/// The least memory that the groups this process is in were given. A container only sees its own.
pub fn limit() -> Option<u64> {
    let groups = fs::read_to_string("/proc/self/cgroup").ok()?;
    let group = groups.lines().find_map(|line| line.strip_prefix("0::/")).unwrap_or_default();
    let root = Path::new("/sys/fs/cgroup");
    let newer = root.join(group);
    let newer = newer.ancestors().map(|folder| folder.join("memory.max"));
    let files = newer.chain([root.join("memory/memory.limit_in_bytes")]);
    files.filter_map(|file| fs::read_to_string(file).ok()?.trim().parse().ok()).min()
}

/// One a device, at the shortest of the places where it is mounted.
pub fn disks() -> Vec<Disk> {
    const KEPT: [&str; 13] = [
        "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "f2fs", "bcachefs", "vfat", "exfat", "ntfs", "ntfs3", "fuseblk",
    ];
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mut places = BTreeMap::<&str, String>::new();
    for mount in mounts.lines() {
        let mut fields = mount.split(' ');
        let (Some(device), Some(place), Some(kind)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let place = place.replace("\\040", " ");
        if KEPT.contains(&kind) && !place.starts_with("/boot") && !place.starts_with("/snap/") {
            let known = places.entry(device).or_insert_with(|| place.clone());
            if place.len() < known.len() {
                *known = place;
            }
        }
    }
    let mut disks: Vec<_> = places.into_values().filter_map(disk).collect();
    disks.sort_by(|a, b| a.name.cmp(&b.name));
    disks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_that_does_not_know_all_says_the_rest() {
        let cards = listed("NVIDIA GeForce RTX 4070, 12, 2048, 12282\nNVIDIA T4, [N/A], 10, 15360\n");
        let known = cards.iter().map(|card| (card.percent, card.used, card.total)).collect::<Vec<_>>();
        assert_eq!(known, [(Some(12.0), Some(2 << 30), Some(12282 << 20)), (None, Some(10 << 20), Some(15360 << 20))]);
        assert_eq!(cards[1].name, "NVIDIA T4");
    }
}
