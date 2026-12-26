//! The machine as a whole.

pub use super::gpus::gpus;
use super::{checked, conpty, wide};
use crate::machine::{Disk, Held, Memory, Times};
use std::{
    env,
    path::{Component, Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives},
    System::{
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
        WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOTE},
    },
};

/// What the system calls itself.
pub fn label() -> Option<String> {
    let name = said(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "ProductName")?;
    // The registry has the old name for the new one, whose first build this is.
    let is_new = conpty().is_some_and(|build| build >= 22000);
    Some(if is_new { name.replace("Windows 10", "Windows 11") } else { name })
}

/// What the network calls this machine, in the letters its owner wrote: the environment has it in capitals, cut at 15.
pub fn hostname() -> String {
    let mut name = [0_u16; 256];
    let mut length = name.len() as u32;
    // SAFETY: the system writes no more than the length it is given, and says how much it wrote.
    let found = unsafe { GetComputerNameExW(ComputerNameDnsHostname, name.as_mut_ptr(), &raw mut length) };
    if found == 0 { String::new() } else { String::from_utf16_lossy(&name[..length as usize]) }
}

/// What the registry says of this machine.
fn said(key: &str, name: &str) -> Option<String> {
    let (key, name, mut text) = (wide(key), wide(name), [0_u16; 256]);
    let mut size = size_of_val(&text) as u32;
    // SAFETY: both names end with a zero, and the system writes no more than the size it is given.
    let failed = unsafe {
        let into = text.as_mut_ptr().cast();
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), into, &raw mut size)
    };
    let text = String::from_utf16_lossy(&text[..(size as usize / 2).min(text.len())]);
    (failed == 0).then(|| text.trim_matches(['\0', ' ']).to_string()).filter(|text| !text.is_empty())
}

/// Its edition and its build. The registry goes on calling Windows 11 by the name of the one before.
pub fn release() -> Option<String> {
    let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let mut name = [0_u16; 64];
    let mut size = size_of_val(&name) as u32;
    // SAFETY: both texts end with a zero, and the place is as large as `size` says.
    let failed = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            wide("ProductName").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            name.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    let name: Vec<_> = name.into_iter().take_while(|letter| *letter != 0).collect();
    let name = Some(String::from_utf16_lossy(&name)).filter(|name| failed == 0 && name.starts_with("Windows "));
    let (name, build) = (name.unwrap_or_else(|| "Windows".into()), conpty()?);
    let name = if build >= 22000 { name.replacen("Windows 10", "Windows 11", 1) } else { name };
    Some(format!("{name} {build}"))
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
    said(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString")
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

/// Nothing slows a group of processes down: more is refused to it.
pub fn held(_pid: u32) -> Option<Held> {
    None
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

/// Whether what happens on the disk of a folder all goes through this system, which tells of nothing else.
pub fn is_heard(folder: &Path) -> bool {
    let Some(Component::Prefix(disk)) = folder.components().next() else { return true };
    let root = wide(&format!("{}\\", disk.as_os_str().to_string_lossy()));
    // SAFETY: the text ends with a zero.
    unsafe { GetDriveTypeW(root.as_ptr()) != DRIVE_REMOTE }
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
