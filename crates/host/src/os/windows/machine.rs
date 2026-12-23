//! The machine as a whole.

use super::{checked, conpty, wide};
use crate::machine::{Disk, Memory, Times};
use std::{
    env,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives},
    System::{
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
        WindowsProgramming::DRIVE_FIXED,
    },
};

/// What the system calls itself.
pub fn label() -> Option<String> {
    // The first build of Windows 11.
    conpty().map(|build| if build >= 22000 { "Windows 11" } else { "Windows 10" }.into())
}

/// Where an administrator writes what they decide for everyone.
pub fn policy() -> PathBuf {
    let usual = PathBuf::from(r"C:\ProgramData\Boite\policy.json");
    // The variable is the person's to change, so it cannot hide a file from us.
    match env::var_os("ProgramData") {
        Some(folder) if !usual.try_exists().unwrap_or(true) => Path::new(&folder).join(r"Boite\policy.json"),
        _ => usual,
    }
}

pub fn processor() -> Option<String> {
    env::var("PROCESSOR_IDENTIFIER").ok()
}

pub fn times() -> Option<Times> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: three places of the right kind.
    checked(unsafe { GetSystemTimes(&raw mut idle, &raw mut kernel, &raw mut user) }).ok()?;
    let ticks = |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    // Idle time is counted in the kernel's.
    Some(Times { idle: ticks(idle), total: ticks(kernel) + ticks(user) })
}

pub fn memory() -> Option<Memory> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the structure says its own size.
    checked(unsafe { GlobalMemoryStatusEx(&raw mut status) }).ok()?;
    Some(Memory { total: status.ullTotalPhys, available: Some(status.ullAvailPhys) })
}

/// What a container was given it already sees as all there is.
pub fn limit() -> Option<u64> {
    None
}

pub fn disks() -> Vec<Disk> {
    // SAFETY: it takes nothing.
    let letters = unsafe { GetLogicalDrives() };
    (0..26_u8).filter(|place| letters & 1 << place != 0).filter_map(|place| disk(char::from(b'A' + place))).collect()
}

/// How many bytes this user can still write where `path` is, and how many that disk has.
pub fn room(path: &Path) -> Option<(u64, u64)> {
    let (path, mut free, mut total) = (wide(&path.to_string_lossy()), 0, 0);
    // SAFETY: the text ends with a zero, both numbers are ours, and the last may be left out.
    unsafe { checked(GetDiskFreeSpaceExW(path.as_ptr(), &raw mut free, &raw mut total, null_mut())) }.ok()?;
    Some((free, total))
}

fn disk(letter: char) -> Option<Disk> {
    let root = wide(&format!("{letter}:\\"));
    let (mut free, mut total) = (0, 0);
    // SAFETY: the text ends with a zero, and both numbers are ours.
    unsafe {
        if GetDriveTypeW(root.as_ptr()) != DRIVE_FIXED {
            return None;
        }
        checked(GetDiskFreeSpaceExW(root.as_ptr(), &raw mut free, &raw mut total, null_mut())).ok()?;
    }
    Some(Disk { name: format!("{letter}:"), total, free })
}
