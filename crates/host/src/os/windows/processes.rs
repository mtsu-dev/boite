//! The processes of a job, which tells of each as it starts and as it ends.

use super::{group::set, keeper::Keeper, wide};
use crate::{
    frame::{Ended, News, Process},
    os::orphans::{Kin, orphans},
};
use std::{
    collections::{HashMap, VecDeque},
    env, io,
    mem::take,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process,
    ptr::{null, null_mut},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation},
    Win32::{
        Foundation::{FILETIME, INVALID_HANDLE_VALUE, STILL_ACTIVE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
            },
            IO::{CreateIoCompletionPort, GetQueuedCompletionStatus, PostQueuedCompletionStatus},
            JobObjects::{JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JobObjectAssociateCompletionPortInformation},
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            SystemServices::{
                JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS, JOB_OBJECT_MSG_EXIT_PROCESS, JOB_OBJECT_MSG_JOB_MEMORY_LIMIT,
                JOB_OBJECT_MSG_NEW_PROCESS,
            },
            Threading::{
                GetExitCodeProcess, GetProcessIoCounters, GetProcessTimes, INFINITE, IO_COUNTERS, OpenProcess,
                PROCESS_NAME_NATIVE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
                QueryFullProcessImageNameW, TerminateProcess,
            },
        },
    },
};

/// How the core hears of the processes of an agent, in the words of the contract and in ours.
pub const FOLLOWS: (&str, &str, &str) =
    ("events", "jobs", "every process of an agent is in its Job Object, which tells when one starts and ends");

/// How many that ended wait for somebody to ask. A build starts thousands, and the last ones are what one looks for.
const MOST: usize = 200;
/// What no job says, for the thread that listens to one: it is over.
const OVER: u32 = u32::MAX;

/// The port that a job tells of its processes. The thread that listens ends with this.
pub struct Port(Arc<OwnedHandle>);

impl Drop for Port {
    fn drop(&mut self) {
        // SAFETY: the port is open, and no address goes with this message.
        unsafe { PostQueuedCompletionStatus(self.0.as_raw_handle(), OVER, 0, null()) };
    }
}

/// Has a thread of its own hear what a job tells, which is to be asked for before the job has a process.
pub fn hear(job: &OwnedHandle, heard: impl Fn(u32, u32) + Send + 'static) -> io::Result<Port> {
    // SAFETY: a port with no file yet. A handle that is not null is new, and ours to close.
    let port = unsafe {
        let port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, null_mut(), 0, 1);
        if port.is_null() {
            return Err(io::Error::last_os_error());
        }
        Arc::new(OwnedHandle::from_raw_handle(port))
    };
    let link = JOBOBJECT_ASSOCIATE_COMPLETION_PORT { CompletionKey: null_mut(), CompletionPort: port.as_raw_handle() };
    set(job, JobObjectAssociateCompletionPortInformation, &link)?;
    let from = port.clone();
    thread::Builder::new().name("job".into()).spawn(move || {
        loop {
            let (mut what, mut key, mut about) = (0, 0, null_mut());
            // SAFETY: the port is open for as long as this thread has it, and the three are ours to be written to.
            let told = unsafe {
                GetQueuedCompletionStatus(from.as_raw_handle(), &raw mut what, &raw mut key, &raw mut about, INFINITE)
            };
            let is_over = told == 0 || what == OVER;
            // Where another message has an address, that of a job has the number of a process.
            heard(if is_over { OVER } else { what }, about.addr() as u32);
            if is_over {
                return;
            }
        }
    })?;
    Ok(Port(port))
}

/// The processes of a job, as it tells of them.
pub struct Told {
    heard: Arc<Mutex<Heard>>,
    _port: Port,
}

#[derive(Default)]
struct Heard {
    running: HashMap<u32, Known>,
    ended: VecDeque<Process>,
    /// The last process that had each number.
    kin: HashMap<u32, Arc<Kin>>,
    /// Who keeps the agent they are of, and whose it is.
    keeper: Option<(Keeper, Arc<str>)>,
}

impl Told {
    pub fn by(job: &OwnedHandle) -> io::Result<Self> {
        let heard = Arc::<Mutex<Heard>>::default();
        let to = heard.clone();
        let port = hear(job, move |what, pid| lock(&to).hear(what, pid))?;
        Ok(Self { heard, _port: port })
    }

    /// These are of an agent. To be said before there is one.
    pub fn keep(&self, keeper: &Keeper, whose: &str) {
        lock(&self.heard).keeper = Some((keeper.clone(), whose.into()));
    }

    pub fn running(&self) -> Vec<Process> {
        let running = &mut lock(&self.heard).running;
        running.values_mut().for_each(Known::read);
        running.retain(|_, known| !known.is_console());
        running.values().map(|known| known.process(false)).collect()
    }

    /// Whether any other still runs than these and what they started.
    pub fn has_other(&self, these: &[u32]) -> bool {
        lock(&self.heard).others(these).any(Known::runs)
    }

    /// Ends all but these and what they started, and says whether it knew of any. None of those can lend its number to
    /// another: it is held here.
    pub fn end_others(&self, these: &[u32]) -> bool {
        let heard = lock(&self.heard);
        let others: Vec<_> = heard.others(these).collect();
        others.iter().for_each(|known| end_process(known.first.pid));
        !others.is_empty()
    }

    /// Those that ended since this was last asked.
    pub fn ended(&self) -> Vec<Process> {
        let mut heard = lock(&self.heard);
        heard.look();
        take(&mut heard.ended).into()
    }

    /// Ends what is left with nobody above it. None of those can lend its number to another: it is held here.
    pub fn tidy(&self) {
        let mut heard = lock(&self.heard);
        heard.look();
        let running: Vec<_> = heard.running.keys().filter_map(|pid| heard.kin.get(pid)).cloned().collect();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let since = |pid| Known::open(pid).filter(Known::runs).map(|known| known.process(false).since);
        for kin in orphans(&running, process::id(), now, since) {
            end_process(kin.pid);
            if let Some((keeper, whose)) = &heard.keeper {
                let (pid, program) = (kin.pid, kin.program.clone());
                keeper.tell(News::Tidied { whose: whose.to_string(), pid, program });
            }
        }
    }
}

fn lock(heard: &Mutex<Heard>) -> MutexGuard<'_, Heard> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Heard {
    fn others(&self, these: &[u32]) -> impl Iterator<Item = &Known> {
        let is_of = |pid| self.kin.get(pid).is_some_and(|kin| kin.is_of(these));
        self.running.iter().filter(move |(pid, _)| !is_of(pid)).map(|(_, known)| known)
    }

    /// An agent may have put what it started in a job of its own: when that one is ended, no job tells of it.
    fn look(&mut self) {
        // One that is ending has its code before it has its time.
        let is_over = |known: &Known| !known.runs() && known.process(true).ended.is_some_and(|ended| ended.at > 0);
        let over: Vec<_> = self.running.iter().filter(|(_, known)| is_over(known)).map(|(pid, _)| *pid).collect();
        over.into_iter().for_each(|pid| self.hear(JOB_OBJECT_MSG_EXIT_PROCESS, pid));
    }

    fn hear(&mut self, what: u32, pid: u32) {
        match what {
            JOB_OBJECT_MSG_NEW_PROCESS => {
                self.keeper.iter().for_each(|(keeper, whose)| keeper.enter(pid, whose));
                // One that ended before it could be opened is one nobody can say anything about.
                let Some(known) = Known::open(pid).filter(|known| !known.is_console()) else { return };
                self.kin.insert(pid, Arc::new(known.kin(&self.kin)));
                self.running.insert(pid, known);
            }
            JOB_OBJECT_MSG_EXIT_PROCESS | JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS => {
                self.keeper.iter().for_each(|(keeper, _)| keeper.leave(pid));
                let Some(mut known) = self.running.remove(&pid) else { return };
                known.read();
                if known.is_console() {
                    return;
                }
                let process = known.process(true);
                if let (Some(kin), Some(Ended { at, code })) = (self.kin.get(&pid), process.ended) {
                    let _ = kin.ended.set((code, at));
                }
                if self.ended.len() == MOST {
                    self.ended.pop_front();
                }
                self.ended.push_back(process);
                // Long builds start more than anybody asks about. Those that others came from stay with them.
                if self.kin.len() > MOST + 2 * self.running.len() {
                    self.kin.retain(|pid, _| self.running.contains_key(pid));
                }
            }
            JOB_OBJECT_MSG_JOB_MEMORY_LIMIT => self.keeper.iter().for_each(|(keeper, _)| keeper.refused(pid, false)),
            OVER => {
                self.keeper.iter().for_each(|(keeper, _)| self.running.keys().for_each(|pid| keeper.leave(*pid)));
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
        known.read();
        Some(known)
    }

    /// Reads its file and its command line, unless they are known. A job tells of a process before all of that is
    /// written.
    fn read(&mut self) {
        if self.first.program.is_empty() {
            self.first.program = self.program();
        }
        if self.first.line.is_none() {
            self.first.line = self.line();
        }
    }

    /// Whether it is what Windows gives a program whose output is read: nobody started that one.
    fn is_console(&self) -> bool {
        is_console(&self.first.program, self.first.line.as_deref())
    }

    fn ask(&self, class: i32, answer: &mut [usize]) -> Option<()> {
        let size = size_of_val(answer) as u32;
        // SAFETY: the system writes no more than the size it is given, in words that may hold anything.
        let status = unsafe {
            NtQueryInformationProcess(self.handle.as_raw_handle(), class, answer.as_mut_ptr().cast(), size, null_mut())
        };
        (status >= 0).then_some(())
    }

    /// As the kernel writes it for one that only starts or that is over: its path has no letter then.
    fn program(&self) -> String {
        let named = |form| {
            let mut name = wide(&"\0".repeat(1023));
            let mut length = name.len() as u32;
            let handle = self.handle.as_raw_handle();
            // SAFETY: the system writes no more than the length it is given, and says how much that was.
            let is_named = unsafe { QueryFullProcessImageNameW(handle, form, name.as_mut_ptr(), &raw mut length) } != 0;
            is_named.then(|| String::from_utf16_lossy(&name[..length as usize]))
        };
        named(PROCESS_NAME_WIN32).or_else(|| named(PROCESS_NAME_NATIVE)).unwrap_or_default()
    }

    fn line(&self) -> Option<String> {
        // The length of a text in bytes, its address, then the text.
        let mut line = vec![0_usize; 8 << 10];
        self.ask(ProcessCommandLineInformation, &mut line)?;
        let halves =
            line[2..].iter().flat_map(|word| (0..size_of::<usize>() / 2).map(move |at| (word >> (16 * at)) as u16));
        let line = String::from_utf16_lossy(&halves.take((line[0] & 0xffff) / 2).collect::<Vec<_>>());
        // Its length is there before its text.
        (!line.trim_matches('\0').is_empty()).then_some(line)
    }

    /// What those it starts will know of it, among all that are `known`.
    fn kin(&self, known: &HashMap<u32, Arc<Kin>>) -> Kin {
        let Process { pid, since, parent: above, program, .. } = self.process(false);
        let parent = above.and_then(|above| Kin::parent_of(known, above, since));
        Kin { pid, since, program, above, parent, ..Kin::default() }
    }

    /// Whether it has not ended: one that somebody holds can be asked long after.
    fn runs(&self) -> bool {
        let mut code = 0;
        // SAFETY: the handle is open, and the number is ours to be written to.
        let asked = unsafe { GetExitCodeProcess(self.handle.as_raw_handle(), &raw mut code) };
        asked != 0 && code == STILL_ACTIVE.cast_unsigned()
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

/// Of one that just started, only its `line` may say so: that starts the file of the system, whole.
fn is_console(program: &str, line: Option<&str>) -> bool {
    let program = program.to_lowercase();
    if !program.is_empty() {
        return [r"\conhost.exe", r"\openconsole.exe"].iter().any(|name| program.ends_with(name));
    }
    let line = line.unwrap_or_default().trim_start();
    let file = match line.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => line.split_whitespace().next(),
    };
    let file = file.unwrap_or_default().to_lowercase();
    let file = file.strip_prefix(r"\??\").or(file.strip_prefix(r"\\?\")).unwrap_or(&file);
    let system = env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    file.strip_prefix(&*system) == Some(r"\system32\conhost.exe")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_console_is_told_by_its_file_or_by_all_it_was_started_with() {
        assert!(is_console(r"C:\Windows\System32\OpenConsole.exe", None));
        assert!(is_console("", Some(r"\??\C:\Windows\system32\conhost.exe 0x4")));
        assert!(is_console("", Some(r#""C:\Windows\System32\conhost.exe" 0x4"#)));
        // A program that has the name in it is one that somebody started.
        assert!(!is_console(r"C:\bun\bun.exe", Some("conhost.exe 0x4")));
        assert!(!is_console("", Some(r"C:\Tools\conhost.exe helpers\worker.exe --run")));
        assert!(!is_console("", Some(r"C:\Windows\System32\conhost.exe.bak\worker.exe")));
        assert!(!is_console("", Some(r#""C:\Windows\System32\conhost.exe tools\worker.exe" --run"#)));
        assert!(!is_console("", None));
    }
}
