//! The machine as a whole.

use crate::machine::{Disk, Gpus, Held, Memory, Times};
use libc::{CPU_STATE_IDLE, HOST_CPU_LOAD_INFO, HOST_VM_INFO64, host_cpu_load_info, host_t, vm_statistics64};
use std::{
    collections::HashSet,
    ffi::CStr,
    fs,
    mem::zeroed,
    os::unix::fs::MetadataExt,
    path::PathBuf,
    ptr::{from_mut, null_mut},
    sync::OnceLock,
};

pub fn label() -> Option<String> {
    Some(said(c"kern.osproductversion").map_or_else(|| "macOS".into(), |version| format!("macOS {version}")))
}

pub fn release() -> Option<String> {
    label()
}

pub fn policy() -> PathBuf {
    "/Library/Application Support/Boite/policy.json".into()
}

pub fn processor() -> Option<String> {
    said(c"machdep.cpu.brand_string")
}

pub fn times() -> Option<Times> {
    // SAFETY: it is made of numbers, and the system writes no more of them than it is told there are.
    let ticks = unsafe {
        let mut load: host_cpu_load_info = zeroed();
        let mut count = (size_of::<host_cpu_load_info>() / 4) as u32;
        let asked = libc::host_statistics(host(), HOST_CPU_LOAD_INFO, from_mut(&mut load).cast(), &raw mut count);
        (asked == 0).then_some(load.cpu_ticks)?
    };
    Some(Times { idle: ticks[CPU_STATE_IDLE as usize].into(), total: ticks.iter().copied().map(u64::from).sum() })
}

pub fn memory() -> Option<Memory> {
    let total = u64::from_ne_bytes(ask(c"hw.memsize")?.try_into().ok()?);
    // SAFETY: it is made of numbers, and the system writes no more of them than it is told there are.
    let pages = unsafe {
        let mut pages: vm_statistics64 = zeroed();
        let mut count = (size_of::<vm_statistics64>() / 4) as u32;
        let asked = libc::host_statistics64(host(), HOST_VM_INFO64, from_mut(&mut pages).cast(), &raw mut count);
        (asked == 0).then_some(pages)
    };
    // What programs wrote and did not call disposable, what cannot leave the memory, and what is kept there compressed.
    // Files take the rest, and give it back when it is needed.
    let taken = pages.map(|pages| {
        let own = u64::from(pages.internal_page_count).saturating_sub(pages.purgeable_count.into());
        (own + u64::from(pages.wire_count) + u64::from(pages.compressor_page_count)) * rustix::param::page_size() as u64
    });
    Some(Memory { total, available: taken.map(|taken| total.saturating_sub(taken)) })
}

/// What a Mac says of its card is for the makers of its own programs.
pub async fn gpus(_processes: &[u32]) -> Option<Gpus> {
    None
}

/// No Mac slows a group of processes down.
pub fn held(_pid: u32) -> Option<Held> {
    None
}

/// No Mac gives a group of processes less than the whole.
pub fn limit() -> Option<u64> {
    None
}

/// The one it starts from, and what is mounted beside it. The first is there too, as a link.
pub fn disks() -> Vec<Disk> {
    let mounted = fs::read_dir("/Volumes").into_iter().flatten().flatten().map(|entry| entry.path());
    let mut seen = HashSet::new();
    let places = [PathBuf::from("/")].into_iter().chain(mounted);
    let places = places.filter(|place| fs::metadata(place).is_ok_and(|found| seen.insert(found.dev())));
    places.filter_map(|place| crate::os::unix::disk(place.to_string_lossy().into())).collect()
}

fn host() -> host_t {
    static HOST: OnceLock<host_t> = OnceLock::new();
    unsafe extern "C" {
        fn mach_host_self() -> host_t;
    }
    // SAFETY: it takes nothing, and gives this process its name for the machine. Each call would hold that once more.
    *HOST.get_or_init(|| unsafe { mach_host_self() })
}

fn said(name: &CStr) -> Option<String> {
    let text = ask(name)?;
    Some(CStr::from_bytes_until_nul(&text).ok()?.to_string_lossy().into())
}

/// What the system says under a name.
fn ask(name: &CStr) -> Option<Vec<u8>> {
    let (mut said, mut length) = (vec![0_u8; 256], 256);
    let into = said.as_mut_ptr().cast();
    // SAFETY: the name ends with a zero, and the system writes no more than the size it is given.
    let failed = unsafe { libc::sysctlbyname(name.as_ptr(), into, &raw mut length, null_mut(), 0) };
    said.truncate(length);
    (failed == 0).then_some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_it_is() {
        assert!(label().is_some_and(|label| label.len() > "macOS ".len()));
        assert!(processor().is_some_and(|name| !name.is_empty()));
        let times = times().unwrap();
        assert!(0 < times.idle && times.idle < times.total, "{times:?}");
        let memory = memory().unwrap();
        assert!(memory.available.is_some_and(|free| 1 << 26 < free && free < memory.total), "{memory:?}");
        assert!(disks().iter().any(|disk| disk.name == "/" && 0 < disk.free && disk.free < disk.total));
    }
}
