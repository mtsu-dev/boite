//! A Job Object holds a child and everything it starts, whatever they do.

use super::{super::Usage, checked, processes::Told};
use crate::frame::Process;
use std::{
    future::pending,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr::{from_mut, from_ref, null},
    time::Duration,
};
use tokio::process::{Child, Command};
use windows_sys::Win32::System::{
    JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    },
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
    Threading::{
        CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, GetCurrentProcess, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION,
    },
};

/// The processes one group is measured by, at most.
const MOST: usize = 1024;

/// A child and everything it started, as one thing.
pub struct Group {
    job: OwnedHandle,
    told: Told,
}

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        // It runs nothing before it is in its job, or what it starts first would be out of it.
        let child = command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_SUSPENDED).spawn()?;
        let group = Self::new()?;
        let process = child.raw_handle().ok_or(io::ErrorKind::NotFound)?;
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

    /// The most memory it may use. An allocation beyond it fails.
    pub fn limit(&self, memory: Option<u64>) {
        if let Some(memory) = memory {
            let _ = rule(&self.job, JOB_OBJECT_LIMIT_JOB_MEMORY, memory as usize);
        }
    }

    /// Windows has no polite way to end a process without a window, so `grace` is only for its own cleaning up.
    pub fn kill(&self, grace: Duration) {
        let Ok(job) = self.job.try_clone() else { return self.end() };
        tokio::spawn(async move {
            tokio::time::sleep(grace).await;
            end(&job);
        });
    }

    /// Ends what is left of it, at once.
    pub fn end(&self) {
        end(&self.job);
    }

    /// What it uses, or `None` where the system does not say.
    pub fn usage(&self, _table: &Table) -> Option<Usage> {
        let mut times = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        self.ask(JobObjectBasicAccountingInformation, &mut times)?;
        // How many are assigned and how many are listed, half a word each, then their numbers.
        let mut listed = [0_usize; MOST + 1];
        self.ask(JobObjectBasicProcessIdList, &mut listed)?;
        let count = (listed[0] >> 32).min(MOST);
        Some(Usage {
            processes: times.ActiveProcesses,
            // Tenths of a microsecond.
            busy: Duration::from_nanos((times.TotalUserTime + times.TotalKernelTime) as u64 * 100),
            memory: listed[1..=count].iter().filter_map(|pid| memory(*pid as u32)).sum(),
        })
    }

    pub fn inside(&self, _table: &Table) -> Vec<Process> {
        self.told.processes()
    }

    fn ask<T>(&self, class: i32, answer: &mut T) -> Option<()> {
        // SAFETY: the system writes no more than the size it is given, in what this class of information is made of.
        let asked = unsafe {
            let size = size_of::<T>() as u32;
            let answer = from_mut(answer).cast();
            QueryInformationJobObject(self.job.as_raw_handle(), class, answer, size, null::<u32>().cast_mut())
        };
        checked(asked).ok()
    }
}

fn job() -> io::Result<OwnedHandle> {
    // SAFETY: no attributes and no name. A handle that is not null is new, and ours to close.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() { Err(io::Error::last_os_error()) } else { Ok(OwnedHandle::from_raw_handle(job)) }
    }
}

fn rule(job: &OwnedHandle, rule: u32, memory: usize) -> io::Result<()> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION { JobMemoryLimit: memory, ..Default::default() };
    limits.BasicLimitInformation.LimitFlags = rule;
    let size = size_of_val(&limits) as u32;
    // SAFETY: the structure is the one this class of information takes, with its size.
    checked(unsafe {
        let limits = from_ref(&limits).cast();
        SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, limits, size)
    })
}

fn end(job: &OwnedHandle) {
    // SAFETY: the job is open. Every process gets the code of one that was ended, not of one that failed.
    unsafe { TerminateJobObject(job.as_raw_handle(), 9) };
}

/// What only this process keeps in memory.
fn memory(pid: u32) -> Option<u64> {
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
    Some(counters.PrivateUsage as u64)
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
        rule(&all, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0)?;
        // SAFETY: the handle of the current process is a constant, always open.
        checked(unsafe { AssignProcessToJobObject(all.as_raw_handle(), GetCurrentProcess()) })?;
        Ok(Self(all))
    }

    pub async fn ended(&mut self) {
        pending().await
    }

    pub fn bury(&self, _ours: &[u32]) {}
}
