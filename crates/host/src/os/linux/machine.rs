//! The machine as a whole.

use super::{kilobytes, line};
use crate::machine::{Disk, Memory, Times};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// What the system calls itself.
pub fn label() -> Option<String> {
    Some(line(&fs::read_to_string("/etc/os-release").ok()?, "PRETTY_NAME=")?.trim_matches('"').into())
}

/// Its name and its version, in the words that a distribution cannot choose freely. One that has no versions says none.
pub fn release() -> Option<String> {
    let text = ["/etc/os-release", "/usr/lib/os-release"].iter().find_map(|file| fs::read_to_string(file).ok())?;
    let is_plain = |word: &&str| {
        let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte);
        (1..=24).contains(&word.len()) && word.bytes().all(is_plain)
    };
    let word = |name| line(&text, name).map(|word| word.trim_matches(['"', '\''])).filter(is_plain);
    let Some(name) = word("ID=") else { return Some("linux".into()) };
    Some(word("VERSION_ID=").map_or_else(|| name.into(), |version| format!("{name} {version}")))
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

fn disk(name: String) -> Option<Disk> {
    let found = rustix::fs::statvfs(&name).ok()?;
    let disk = Disk { total: found.f_blocks * found.f_frsize, free: found.f_bavail * found.f_frsize, name };
    (disk.total > 0).then_some(disk)
}
