//! The processes of a job, which tells of each as it starts and as it ends.

use super::{checked, wide};
use crate::frame::{Ended, Process};
use std::{
    collections::{HashMap, VecDeque},
    io,
    mem::take,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{from_ref, null, null_mut},
    sync::{Arc, Mutex, PoisonError},
    thread,
};
use windows_sys::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation},
    Win32::{
        Foundation::{FILETIME, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
            },
            IO::{CreateIoCompletionPort, GetQueuedCompletionStatus, PostQueuedCompletionStatus},
            JobObjects::{
                JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JobObjectAssociateCompletionPortInformation,
                SetInformationJobObject,
            },
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            SystemServices::{
                JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS, JOB_OBJECT_MSG_EXIT_PROCESS, JOB_OBJECT_MSG_NEW_PROCESS,
            },
            Threading::{
                GetExitCodeProcess, GetProcessIoCounters, GetProcessTimes, INFINITE, IO_COUNTERS, OpenProcess,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
            },
        },
    },
};

/// How the core hears of the processes of an agent, in the words of the contract and in ours.
pub const FOLLOWS: (&str, &str, &str) =
    ("events", "jobs", "every process of an agent is in its job, which tells when one starts and ends");

/// How many that ended wait for somebody to ask. A build starts thousands, and the last ones are what one looks for.
const MOST: usize = 200;
/// What no job says, for the thread that listens to one: it is over.
const OVER: u32 = u32::MAX;

/// What a job tells, heard by a thread of its own until this is dropped.
pub struct Told {
    port: Arc<OwnedHandle>,
    heard: Arc<Mutex<Heard>>,
}

#[derive(Default)]
struct Heard {
    running: HashMap<u32, Known>,
    ended: VecDeque<Process>,
}

impl Told {
    /// To be asked for before the job has a process.
    pub fn by(job: &OwnedHandle) -> io::Result<Self> {
        // SAFETY: a port with no file yet. A handle that is not null is new, and ours to close.
        let port = unsafe {
            let port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, null_mut(), 0, 1);
            if port.is_null() {
                return Err(io::Error::last_os_error());
            }
            Arc::new(OwnedHandle::from_raw_handle(port))
        };
        let link =
            JOBOBJECT_ASSOCIATE_COMPLETION_PORT { CompletionKey: null_mut(), CompletionPort: port.as_raw_handle() };
        let size = size_of_val(&link) as u32;
        // SAFETY: the structure is the one this class of information takes, with its size.
        checked(unsafe {
            let link = from_ref(&link).cast();
            SetInformationJobObject(job.as_raw_handle(), JobObjectAssociateCompletionPortInformation, link, size)
        })?;
        let heard = Arc::<Mutex<Heard>>::default();
        let (from, to) = (port.clone(), heard.clone());
        thread::Builder::new().name("job".into()).spawn(move || listen(&from, &to))?;
        Ok(Self { port, heard })
    }

    /// Those that run, and those that ended since this was last asked.
    pub fn processes(&self) -> Vec<Process> {
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        let ended = take(&mut heard.ended);
        ended.into_iter().chain(heard.running.values().map(|known| known.process(false))).collect()
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        // SAFETY: the port is open, and no address goes with this message.
        unsafe { PostQueuedCompletionStatus(self.port.as_raw_handle(), OVER, 0, null()) };
    }
}

fn listen(port: &OwnedHandle, heard: &Mutex<Heard>) {
    loop {
        let (mut what, mut key, mut about) = (0, 0, null_mut());
        // SAFETY: the port is open for as long as this thread has it, and the three are ours to be written to.
        let told = unsafe {
            GetQueuedCompletionStatus(port.as_raw_handle(), &raw mut what, &raw mut key, &raw mut about, INFINITE)
        };
        if told == 0 || what == OVER {
            return;
        }
        // Where another message has an address, that of a job has the number of a process.
        let pid = about.addr() as u32;
        let mut heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
        match what {
            // One that ended before it could be opened is one nobody can say anything about.
            JOB_OBJECT_MSG_NEW_PROCESS => heard.running.extend(Known::open(pid).map(|known| (pid, known))),
            JOB_OBJECT_MSG_EXIT_PROCESS | JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS => {
                if let Some(known) = heard.running.remove(&pid) {
                    if heard.ended.len() == MOST {
                        heard.ended.pop_front();
                    }
                    heard.ended.push_back(known.process(true));
                }
            }
            _ => {}
        }
    }
}

/// A process that is held, so that how it did can still be asked once it has ended.
struct Known {
    handle: OwnedHandle,
    /// What does not change, read while it runs: nobody can be asked for the name of one that ended.
    first: Process,
}

impl Known {
    fn open(pid: u32) -> Option<Self> {
        // SAFETY: a handle that is not null is new, and ours to close.
        let handle = unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            OwnedHandle::from_raw_handle(handle)
        };
        let mut known = Self { handle, first: Process { pid, ..Process::default() } };
        // Six words, of which the last is the number of the parent.
        let mut basic = [0_usize; 6];
        known.first.parent = known.ask(ProcessBasicInformation, &mut basic).map(|()| basic[5] as u32);
        known.first.program = known.program();
        // The length of a text in bytes, its address, then the text.
        let mut line = vec![0_usize; 8 << 10];
        known.first.line = known.ask(ProcessCommandLineInformation, &mut line).map(|()| {
            let halves =
                line[2..].iter().flat_map(|word| (0..size_of::<usize>() / 2).map(move |at| (word >> (16 * at)) as u16));
            String::from_utf16_lossy(&halves.take((line[0] & 0xffff) / 2).collect::<Vec<_>>())
        });
        Some(known)
    }

    fn ask(&self, class: i32, answer: &mut [usize]) -> Option<()> {
        let size = size_of_val(answer) as u32;
        // SAFETY: the system writes no more than the size it is given, in words that may hold anything.
        let status = unsafe {
            NtQueryInformationProcess(self.handle.as_raw_handle(), class, answer.as_mut_ptr().cast(), size, null_mut())
        };
        (status >= 0).then_some(())
    }

    fn program(&self) -> String {
        let mut name = wide(&"\0".repeat(1023));
        let mut length = name.len() as u32;
        // SAFETY: the system writes no more than the length it is given, and says how much that was.
        let named =
            unsafe { QueryFullProcessImageNameW(self.handle.as_raw_handle(), 0, name.as_mut_ptr(), &raw mut length) };
        String::from_utf16_lossy(&name[..if named == 0 { 0 } else { length as usize }])
    }

    /// What it used until now, or until it was `over`.
    fn process(&self, over: bool) -> Process {
        let handle = self.handle.as_raw_handle();
        let (mut code, mut moved, mut memory) = (0, IO_COUNTERS::default(), PROCESS_MEMORY_COUNTERS_EX::default());
        let [mut born, mut died, mut kernel, mut user] = [FILETIME::default(); 4];
        let size = size_of_val(&memory) as u32;
        // SAFETY: the handle is open, and each structure is the one its function writes. The longer structure of the
        // memory starts as the one that is expected, and its size says which it is. What fails leaves zeros.
        unsafe {
            GetProcessTimes(handle, &raw mut born, &raw mut died, &raw mut kernel, &raw mut user);
            GetProcessIoCounters(handle, &raw mut moved);
            K32GetProcessMemoryInfo(handle, (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(), size);
            GetExitCodeProcess(handle, &raw mut code);
        }
        Process {
            since: since_1970(born),
            busy: (tenths(kernel) + tenths(user)) / 10_000,
            memory: memory.PrivateUsage as u64,
            peak: Some(memory.PeakWorkingSetSize as u64),
            moved: Some(moved.ReadTransferCount + moved.WriteTransferCount),
            ended: over.then(|| Ended { at: since_1970(died), code: code.cast_signed() }),
            ..self.first.clone()
        }
    }
}

/// Tenths of a microsecond.
fn tenths(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

/// In milliseconds. Windows counts from 1601.
fn since_1970(time: FILETIME) -> u64 {
    (tenths(time) / 10_000).saturating_sub(11_644_473_600_000)
}

/// Every program that runs on this machine: its number, that of its parent, and its file.
pub fn programs() -> Vec<(u32, u32, String)> {
    let mut all = vec![];
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: the list is new and ours to close, and the entry says its own size.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return all;
        }
        let list = OwnedHandle::from_raw_handle(list);
        let mut more = Process32FirstW(list.as_raw_handle(), &raw mut entry);
        while more != 0 {
            let name = entry.szExeFile.iter().copied().take_while(|letter| *letter != 0).collect::<Vec<_>>();
            all.push((entry.th32ProcessID, entry.th32ParentProcessID, String::from_utf16_lossy(&name)));
            more = Process32NextW(list.as_raw_handle(), &raw mut entry);
        }
    }
    all
}

pub fn end_process(pid: u32) {
    // SAFETY: a handle that is not null is new, and ours to use and to close.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !process.is_null() {
            TerminateProcess(OwnedHandle::from_raw_handle(process).as_raw_handle(), 9);
        }
    }
}
