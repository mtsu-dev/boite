//! A Job Object holds a child and everything it starts, whatever they do.

use super::{
    super::{Moved, Usage},
    checked,
    keeper::Keeper,
    processes::{self, Port, Told},
};
use crate::frame::{Bounds, Process};
use std::{
    future::pending,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr::{from_mut, from_ref, null, null_mut},
    sync::{PoisonError, RwLock},
    thread::sleep,
    time::{Duration, Instant},
};
use tokio::process::{Child, Command};
use windows_sys::Win32::System::{
    JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_CPU_RATE_CONTROL_ENABLE,
        JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_PRIORITY_CLASS, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_CPU_RATE_CONTROL_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList, JobObjectCpuRateControlInformation,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    },
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
    SystemServices::JOB_OBJECT_MSG_JOB_MEMORY_LIMIT,
    Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED, GetCurrentProcess, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION,
    },
};

/// The processes one group is measured by, at most.
const MOST: usize = 1024;

/// How Hermes starts the one program that runs the turns of all its conversations. Whichever of them started it, it
/// belongs to none, and it ends by itself once nobody asks it.
const SHARED: &str = " gateway run --quiet --idle-exit";

/// Held while there is a handle that one child is to inherit: any other that starts then has it too, for as long as it
/// runs.
pub(super) static HANDED: RwLock<()> = RwLock::new(());

/// A child and everything it started, as one thing.
pub struct Group {
    job: OwnedHandle,
    told: Told,
}

impl Group {
    /// Starts it, as an agent that somebody keeps or as anything else.
    pub fn spawn(command: &mut Command, agent: Option<(&Keeper, &str)>) -> io::Result<(Child, Self)> {
        let _nothing_to_inherit = HANDED.read().unwrap_or_else(PoisonError::into_inner);
        Self::start(command, agent)
    }

    /// Starts a command that is soon over, which is nothing special here.
    pub fn brief(command: &mut Command) -> io::Result<(Child, Self)> {
        Self::spawn(command, None)
    }

    /// As `spawn`, for who holds [`HANDED`].
    pub(super) fn start(command: &mut Command, agent: Option<(&Keeper, &str)>) -> io::Result<(Child, Self)> {
        let group = Self::new()?;
        // It runs nothing before it is in its job, or what it starts first would be out of it. A core that ends in
        // between leaves it so for good.
        let child = command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED).spawn()?;
        let process = child.raw_handle().ok_or(io::ErrorKind::NotFound)?;
        if let Some((keeper, whose)) = agent {
            // A job goes into another by its first process, which has to be in that one before.
            keeper.take(process);
            group.told.keep(keeper, whose);
            group.hold(keeper.bounds());
        }
        if let Err(error) = group.take(process) {
            let mut child = child;
            let _ = child.start_kill();
            return Err(error);
        }
        Ok((child, group))
    }

    pub fn new() -> io::Result<Self> {
        let job = job()?;
        Ok(Self { told: Told::by(&job)?, job })
    }

    /// Takes in a process that was started suspended, and lets it go.
    pub fn take(&self, process: RawHandle) -> io::Result<()> {
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn NtResumeProcess(process: RawHandle) -> i32;
        }
        // SAFETY: both handles are open for as long as whoever calls this holds them.
        unsafe {
            checked(AssignProcessToJobObject(self.job.as_raw_handle(), process))?;
            if NtResumeProcess(process) < 0 { Err(io::Error::other("it could not be resumed")) } else { Ok(()) }
        }
    }

    /// Holds an agent to what one may use. A person who works on the same machine comes first, whatever it does.
    pub fn hold(&self, Bounds { each, .. }: Bounds) {
        let _ = rule(&self.job, each, BELOW_NORMAL_PRIORITY_CLASS);
    }

    /// Ends what it left running with nobody above it.
    pub fn tidy(&self) {
        self.told.tidy();
    }

    /// Its job knows them all, whoever leaves first.
    pub fn note(&self) {}

    /// Nobody hears it: Windows has no polite way to end a process without a window.
    pub fn ask(&self) -> bool {
        false
    }

    /// Whether anything still runs that ends with it.
    pub fn is_there(&self) -> bool {
        let shared = self.shared();
        if shared.is_empty() { self.is_left() } else { self.told.has_other(&shared) }
    }

    /// Whether anything is still there that ends with the host, what Hermes shares too.
    pub fn is_left(&self) -> bool {
        let mut times = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        ask(&self.job, JobObjectBasicAccountingInformation, &mut times).is_some() && times.ActiveProcesses > 0
    }

    /// The one that Hermes shares, which does not end with it.
    fn shared(&self) -> Vec<u32> {
        let is_shared = |one: &Process| one.line.as_deref().is_some_and(|line| line.contains(SHARED));
        self.told.running().into_iter().filter(is_shared).map(|one| one.pid).collect()
    }

    /// Ends what is left of it, at once.
    pub fn end(&self) {
        let late = Instant::now() + Duration::from_secs(1);
        loop {
            let shared = self.shared();
            if shared.is_empty() {
                return end(&self.job);
            }
            if !self.told.end_others(&shared) || Instant::now() > late {
                return;
            }
            // One of them can have started another just then, which is told of before its own end is.
            sleep(Duration::from_millis(5));
        }
    }

    /// What it uses, or `None` where the system does not say.
    pub fn usage(&self, _table: &Table) -> Option<Usage> {
        let mut times = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        ask(&self.job, JobObjectBasicAccountingInformation, &mut times)?;
        // How many are assigned and how many are listed, half a word each, then their numbers.
        let mut listed = [0_usize; MOST + 1];
        ask(&self.job, JobObjectBasicProcessIdList, &mut listed)?;
        let count = (listed[0] >> 32).min(MOST);
        let memory: Vec<_> = listed[1..=count].iter().filter_map(|pid| memory(*pid as u32)).collect();
        Some(Usage {
            processes: times.ActiveProcesses,
            // Tenths of a microsecond.
            busy: Duration::from_nanos((times.TotalUserTime + times.TotalKernelTime) as u64 * 100),
            memory: memory.iter().map(|[asked, _]| asked).sum(),
            resident: Some(memory.iter().map(|[_, resident]| resident).sum()),
        })
    }

    /// Its processes, with those that ended since this was last asked.
    pub fn inside(&self, _table: &Table) -> Vec<Process> {
        self.told.ended().into_iter().chain(self.told.running()).collect()
    }

    pub fn running(&self) -> Vec<Process> {
        self.told.running()
    }
}

fn ask<T>(job: &OwnedHandle, class: i32, answer: &mut T) -> Option<()> {
    let (size, answer) = (size_of::<T>() as u32, from_mut(answer).cast());
    // SAFETY: the system writes no more than the size it is given, in what this class of information is made of.
    checked(unsafe { QueryInformationJobObject(job.as_raw_handle(), class, answer, size, null_mut()) }).ok()
}

fn job() -> io::Result<OwnedHandle> {
    // SAFETY: no attributes and no name. A handle that is not null is new, and ours to close.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() { Err(io::Error::last_os_error()) } else { Ok(OwnedHandle::from_raw_handle(job)) }
    }
}

/// The most memory of all that is in it, and the priority of each. A job that has neither ends with who holds it.
fn rule(job: &OwnedHandle, memory: Option<u64>, priority: u32) -> io::Result<()> {
    let memory = memory.map(|memory| memory as usize);
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION { JobMemoryLimit: memory.unwrap_or(0), ..Default::default() };
    limits.BasicLimitInformation.PriorityClass = priority;
    limits.BasicLimitInformation.LimitFlags = memory.map_or(0, |_| JOB_OBJECT_LIMIT_JOB_MEMORY)
        | if priority == 0 { JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE } else { JOB_OBJECT_LIMIT_PRIORITY_CLASS };
    set(job, JobObjectExtendedLimitInformation, &limits)
}

pub(super) fn set<T>(job: &OwnedHandle, class: i32, value: &T) -> io::Result<()> {
    let size = size_of::<T>() as u32;
    // SAFETY: the job is open, and who calls this gives the structure that this class of information takes.
    checked(unsafe { SetInformationJobObject(job.as_raw_handle(), class, from_ref(value).cast(), size) })
}

/// The job that all agents are in, each in its own.
pub struct Everyone(OwnedHandle);

impl Everyone {
    pub fn new() -> io::Result<Self> {
        job().map(Self)
    }

    pub fn take(&self, process: RawHandle) -> io::Result<()> {
        // SAFETY: both handles are open for as long as whoever calls this holds them.
        checked(unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process) })
    }

    pub fn hold(&self, Bounds { all, busy, .. }: Bounds) -> io::Result<()> {
        rule(&self.0, all, 0)?;
        let mut rate = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION::default();
        ask(&self.0, JobObjectCpuRateControlInformation, &mut rate);
        // The system takes it for a mistake to lift what was never set.
        if busy.is_none() && rate.ControlFlags == 0 {
            return Ok(());
        }
        rate = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION::default();
        if let Some(busy) = busy {
            rate.ControlFlags = JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP;
            // In hundredths of a percent.
            rate.Anonymous.CpuRate = u32::from(busy) * 100;
        }
        set(&self.0, JobObjectCpuRateControlInformation, &rate)
    }

    /// Tells of each process that was refused memory for what they have together, for as long as the port is there.
    pub fn listen(&self, refused: impl Fn(u32) + Send + 'static) -> io::Result<Port> {
        processes::hear(&self.0, move |what, pid| {
            if what == JOB_OBJECT_MSG_JOB_MEMORY_LIMIT {
                refused(pid);
            }
        })
    }
}

fn end(job: &OwnedHandle) {
    // SAFETY: the job is open. Every process gets the code of one that was ended, not of one that failed.
    unsafe { TerminateJobObject(job.as_raw_handle(), 9) };
}

/// What this process asked the system for, and what it has in the memory of the machine.
fn memory(pid: u32) -> Option<[u64; 2]> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&counters) as u32;
    // SAFETY: the handle is ours until the end of this block. The longer structure starts as the one that is expected,
    // and its size says which it is.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let process = OwnedHandle::from_raw_handle(process);
        let counters = (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>();
        checked(K32GetProcessMemoryInfo(process.as_raw_handle(), counters, size)).ok()?;
    }
    Some([counters.PrivateUsage, counters.WorkingSetSize].map(|bytes| bytes as u64))
}

/// What counts the bytes of the disks and of the network for an agent, in the words of the contract.
pub const METERS: [&str; 2] = ["unavailable"; 2];

/// What a job counts are the files, the pipes and the connections of its processes in one sum, which says nothing.
pub fn traffic(groups: &[&Group], _table: &Table) -> Vec<Moved> {
    groups.iter().map(|_| Moved::default()).collect()
}

/// A job knows its own processes.
pub struct Table;

impl Table {
    pub fn read() -> Self {
        Self
    }
}

/// The job of the host itself, which every other is in. It closes with the host, however that ends, and ends them all.
pub struct Orphans(#[expect(dead_code, reason = "held, never read")] OwnedHandle);

impl Orphans {
    pub fn adopt() -> io::Result<Self> {
        let all = job()?;
        rule(&all, None, 0)?;
        // SAFETY: the handle of the current process is a constant, always open.
        checked(unsafe { AssignProcessToJobObject(all.as_raw_handle(), GetCurrentProcess()) })?;
        Ok(Self(all))
    }

    pub async fn ended(&mut self) {
        pending().await
    }

    pub fn bury(&self, _ours: &[u32]) {}
}
