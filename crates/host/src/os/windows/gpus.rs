//! The graphics cards, as the task manager of the system counts them: a card is as busy as the busiest of its engines.

use super::wide;
use crate::machine::{Card, Gpus};
use crate::task::spawn_blocking;
use anyhow::{Result, ensure};
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
use std::{
    collections::HashMap,
    ffi::c_void,
    ptr::{null, null_mut},
    slice,
    thread::sleep,
    time::Duration,
};
use windows::Win32::Graphics::Dxgi::{DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows_core::{GUID, HRESULT, Interface, PCWSTR};
use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};

/// How long the engines are watched to say how busy they are.
const GLANCE: Duration = Duration::from_millis(250);

pub async fn gpus(processes: &[u32]) -> Option<Gpus> {
    let asked = processes.to_vec();
    spawn_blocking(move || {
        // A Windows without a screen has no part that knows of cards.
        let cards = cards().unwrap_or_default();
        let figures = if cards.is_empty() { Figures::default() } else { Figures::read().unwrap_or_default() };
        let shares = shares(&figures.engines, &asked);
        let with = |(card, mut gpu): (String, Card)| {
            gpu.percent = busiest(figures.engines.iter().filter(|engine| engine.card == card));
            gpu.used = figures.memory.get(&card).copied();
            gpu
        };
        Gpus { cards: cards.into_iter().map(with).collect(), shares }
    })
    .await
    .ok()
}

/// What one process has an engine do.
struct Engine {
    pid: u32,
    card: String,
    name: String,
    percent: f64,
}

/// No engine at all is no reading, never a card at rest.
fn busiest<'a>(engines: impl Iterator<Item = &'a Engine>) -> Option<f64> {
    let mut sums = HashMap::<_, f64>::new();
    for engine in engines {
        *sums.entry((&engine.card, &engine.name)).or_default() += engine.percent;
    }
    sums.into_values().reduce(f64::max).map(|most| most.min(100.0))
}

/// How busy each process keeps a card. A driver may count nothing: that is no reading either, never one at rest.
fn shares(engines: &[Engine], asked: &[u32]) -> Option<HashMap<u32, f64>> {
    let used = |pid: &u32| busiest(engines.iter().filter(|engine| engine.pid == *pid)).unwrap_or(0.0);
    (!engines.is_empty()).then(|| asked.iter().map(|pid| (*pid, used(pid))).collect())
}

/// The cards by the name the counters have for them. A driver that only computes is none.
fn cards() -> Result<Vec<(String, Card)>> {
    type Create = unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;
    let mut cards = vec![];
    // SAFETY: the library is the system's own, the function has this shape, and all it gave is let go before it.
    unsafe {
        let library = Library::load_with_flags("dxgi.dll", LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let mut factory: Option<IDXGIFactory1> = None;
        library.get::<Create>(b"CreateDXGIFactory1\0")?(&IDXGIFactory1::IID, (&raw mut factory).cast()).ok()?;
        for at in 0.. {
            let Some(Ok(card)) = factory.as_ref().map(|factory| factory.EnumAdapters1(at)) else { break };
            let about = card.GetDesc1()?;
            if about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned() == 0 {
                let luid = about.AdapterLuid;
                let total = (about.DedicatedVideoMemory > 0).then_some(about.DedicatedVideoMemory as u64);
                let name = String::from_utf16_lossy(&about.Description).trim_matches(['\0', ' ']).to_string();
                let card = format!("0x{:08x}_0x{:08x}", luid.HighPart, luid.LowPart);
                cards.push((card, Card { name, total, ..Card::default() }));
            }
        }
    }
    Ok(cards)
}

#[derive(Default)]
struct Figures {
    engines: Vec<Engine>,
    memory: HashMap<String, u64>,
}

impl Figures {
    fn read() -> Result<Self> {
        let counters = Counters::open()?;
        let engines = counters.add(r"\GPU Engine(*)\Utilization Percentage")?;
        let memory = counters.add(r"\GPU Adapter Memory(*)\Dedicated Usage")?;
        counters.collect()?;
        sleep(GLANCE);
        counters.collect()?;
        let mut used = HashMap::<_, u64>::new();
        for (name, bytes) in counters.all(memory) {
            if let Some((card, _)) = name.strip_prefix("luid_").and_then(|rest| rest.split_once("_phys_")) {
                *used.entry(card.to_string()).or_default() += bytes as u64;
            }
        }
        let engines = counters.all(engines).into_iter().filter_map(|(name, percent)| engine(&name, percent));
        Ok(Self { engines: engines.collect(), memory: used })
    }
}

/// `pid_4_luid_0x00000000_0x0000d2e1_phys_0_eng_3_engtype_videodecode`.
fn engine(name: &str, percent: f64) -> Option<Engine> {
    let (pid, rest) = name.strip_prefix("pid_")?.split_once("_luid_")?;
    let (card, engine) = rest.split_once("_phys_")?;
    Some(Engine { pid: pid.parse().ok()?, card: card.into(), name: engine.into(), percent })
}

/// What the system counts, read together.
struct Counters(PDH_HQUERY);

impl Counters {
    fn open() -> Result<Self> {
        let mut query = null_mut();
        // SAFETY: the system writes one handle, which is closed with this.
        let failed = unsafe { PdhOpenQueryW(null(), 0, &raw mut query) };
        ensure!(failed == 0, "no query of counters: {failed:#x}");
        Ok(Self(query))
    }

    fn add(&self, path: &str) -> Result<PDH_HCOUNTER> {
        let (name, mut counter) = (wide(path), null_mut());
        // SAFETY: the name ends with a zero, and the counter goes with the query.
        let failed = unsafe { PdhAddEnglishCounterW(self.0, name.as_ptr(), 0, &raw mut counter) };
        ensure!(failed == 0, "no counter {path}: {failed:#x}");
        Ok(counter)
    }

    fn collect(&self) -> Result<()> {
        // SAFETY: the query is open.
        let failed = unsafe { PdhCollectQueryData(self.0) };
        ensure!(failed == 0, "the counters say nothing: {failed:#x}");
        Ok(())
    }

    /// Every figure of a counter, with whose it is, in small letters: the system does not always write them alike.
    fn all(&self, counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        let (mut size, mut count) = (0, 0);
        // SAFETY: without a place the system only says how large one has to be; then it gets one of that size, whose
        // names point into it.
        unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &raw mut size, &raw mut count, null_mut());
            let mut room = vec![0_u64; (size as usize).div_ceil(size_of::<u64>())];
            let items = room.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &raw mut size, &raw mut count, items) != 0 {
                return vec![];
            }
            let known = |item: &&PDH_FMT_COUNTERVALUE_ITEM_W| item.FmtValue.CStatus <= PDH_CSTATUS_NEW_DATA;
            let said = |item: &PDH_FMT_COUNTERVALUE_ITEM_W| {
                Some((PCWSTR(item.szName).to_string().ok()?.to_lowercase(), item.FmtValue.Anonymous.doubleValue))
            };
            slice::from_raw_parts(items, count as usize).iter().filter(known).filter_map(said).collect()
        }
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: this is the only one who closes it.
        unsafe { PdhCloseQuery(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_as_busy_as_the_busiest_of_its_engines() {
        let engines: Vec<_> = [
            ("pid_4_luid_0x00000000_0x0000d2e1_phys_0_eng_0_engtype_3d", 30.0),
            ("pid_8_luid_0x00000000_0x0000d2e1_phys_0_eng_0_engtype_3d", 25.0),
            ("pid_8_luid_0x00000000_0x0000d2e1_phys_0_eng_3_engtype_videodecode", 40.0),
            ("_total", 95.0),
        ]
        .into_iter()
        .filter_map(|(name, percent)| engine(name, percent))
        .collect();
        assert_eq!(busiest(engines.iter()), Some(55.0));
        assert_eq!(busiest(engines.iter().filter(|engine| engine.pid == 8)), Some(40.0));
        assert_eq!(busiest(engines.iter().filter(|engine| engine.pid == 5)), None);
        assert_eq!(shares(&engines, &[8, 5]), Some([(8, 40.0), (5, 0.0)].into()));
        assert_eq!(shares(&[], &[8]), None, "a driver that counts nothing says nothing");
    }

    #[test]
    fn the_counters_of_the_system_answer() {
        let counters = Counters::open().unwrap();
        let processors = counters.add(r"\Processor(*)\% Idle Time").unwrap();
        counters.collect().unwrap();
        sleep(GLANCE);
        counters.collect().unwrap();
        assert!(counters.all(processors).iter().any(|(name, _)| name == "_total"));
    }
}
