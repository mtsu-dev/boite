//! Holds agents to what a person allows them.
//!
//! The system sees to the processors and the memory by itself, through the job that all of them are in. It tells of a
//! window only the thread that asked, while that waits for messages. So there is one, for as long as there is an agent
//! to look after.

use super::{checked, group::Everyone, sound::Sound, tree::event};
use crate::{
    frame::{Bounds, News},
    os::quiet::{Front, Hush, Screen},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    io,
    mem::take,
    os::windows::io::{AsRawHandle, OwnedHandle, RawHandle},
    ptr::null_mut,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::Threading::{AttachThreadInput, GetCurrentThreadId, INFINITE, SetEvent},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::{
            CHILDID_SELF, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetWindowTextW,
            GetWindowThreadProcessId, HWND_BOTTOM, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, OBJID_WINDOW,
            PM_REMOVE, PeekMessageW, QS_ALLINPUT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow,
            SetWindowPos, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
        },
    },
};

/// How often one that asks for memory again and again is told of.
const AGAIN: Duration = Duration::from_secs(60);
/// How long the thread stays once it has nothing to look after: agents come one after the other.
const STAYS: Duration = Duration::from_secs(30);

/// Whose each process is, for the thread that looks after them. Cloning it is free.
#[derive(Clone)]
pub struct Keeper(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    all: Everyone,
    /// Wakes the thread.
    bell: OwnedHandle,
    tell: Box<dyn Fn(News) + Send + Sync>,
}

#[derive(Default)]
struct State {
    bounds: Bounds,
    agents: HashMap<u32, Arc<str>>,
    /// There is a thread.
    runs: bool,
    /// Something may play that did not before.
    stirred: bool,
    /// On another device.
    moved: bool,
    noted: HashSet<String>,
    refused: HashMap<(Arc<str>, bool), Instant>,
}

impl State {
    fn is_needed(&self) -> bool {
        !self.agents.is_empty() && (self.bounds.behind || self.bounds.silent)
    }
}

impl Keeper {
    pub fn new(tell: impl Fn(News) + Send + Sync + 'static) -> io::Result<Self> {
        let (all, bell) = (Everyone::new()?, event()?);
        let own = Self(Arc::new(Shared { state: Mutex::default(), all, bell, tell: Box::new(tell) }));
        let keeper = own.clone();
        own.0.all.listen(move |pid| keeper.refused(pid, true))?;
        Ok(own)
    }

    pub fn hold(&self, bounds: Bounds) {
        if let Err(error) = self.0.all.hold(bounds) {
            self.note(format!("agents may use all of this machine: {error}"));
        }
        self.change(|state| (state.bounds, state.stirred) = (bounds, true));
    }

    /// Takes in the agent that starts as this process.
    pub fn take(&self, process: RawHandle) {
        if let Err(error) = self.0.all.take(process) {
            self.note(format!("agents may use all of this machine: {error}"));
        }
    }

    pub fn bounds(&self) -> Bounds {
        self.lock().bounds
    }

    /// The system gave this process no more memory.
    pub fn refused(&self, pid: u32, all: bool) {
        let whose = {
            let mut state = self.lock();
            let Some(whose) = state.agents.get(&pid).cloned() else { return };
            let now = Instant::now();
            if state.refused.get(&(whose.clone(), all)).is_some_and(|last| now - *last < AGAIN) {
                return;
            }
            state.refused.insert((whose.clone(), all), now);
            whose.to_string()
        };
        self.tell(News::Refused { whose, all });
    }

    pub fn tell(&self, news: News) {
        (self.0.tell)(news);
    }

    /// A process of an agent started.
    pub fn enter(&self, pid: u32, whose: &Arc<str>) {
        self.change(|state| {
            state.agents.insert(pid, whose.clone());
            state.stirred = true;
        });
    }

    /// It ended, and its number may be somebody else's next.
    pub fn leave(&self, pid: u32) {
        self.change(|state| drop(state.agents.remove(&pid)));
    }

    /// Something may play that did not before.
    pub fn stirred(&self) {
        self.change(|state| state.stirred = true);
    }

    /// Another device plays.
    pub fn moved(&self) {
        self.change(|state| (state.stirred, state.moved) = (true, true));
    }

    /// Tells once what does not work here, for whoever reads the log.
    pub fn note(&self, text: String) {
        if self.lock().noted.insert(text.clone()) {
            self.tell(News::Note { text });
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        change(&mut state);
        if state.is_needed() && !state.runs {
            let own = self.clone();
            state.runs = thread::Builder::new().name("quiet".into()).spawn(move || own.watch()).is_ok();
        }
        drop(state);
        // SAFETY: the event is open for as long as this is.
        unsafe { SetEvent(self.0.bell.as_raw_handle()) };
    }

    fn whose(&self, pid: u32) -> Option<String> {
        self.lock().agents.get(&pid).map(|whose| whose.to_string())
    }

    fn watch(&self) {
        let hook = Hook::set();
        if hook.is_none() {
            self.note(format!("the windows of agents may come to the front: {}", io::Error::last_os_error()));
        }
        let mut sound =
            Sound::open(self).inspect_err(|error| self.note(format!("what agents play is heard: {error}"))).ok();
        let (mut front, mut hush) = (Front::default(), Hush::default());
        // SAFETY: it takes nothing.
        let mut came = vec![unsafe { GetForegroundWindow() } as isize];
        let mut needed = Instant::now();
        loop {
            let (is_needed, bounds, stirred, moved) = {
                let mut state = self.lock();
                let is_needed = state.is_needed();
                if !is_needed && needed.elapsed() >= STAYS {
                    state.runs = false;
                    break;
                }
                (is_needed, state.bounds, take(&mut state.stirred), take(&mut state.moved))
            };
            let now = Instant::now();
            for window in came {
                let news = front.came(window, &Windows, |pid| self.whose(pid), bounds.behind);
                news.into_iter().for_each(&self.0.tell);
            }
            let silent = |pid| self.whose(pid).filter(|_| bounds.silent);
            hush.keep(silent);
            let mut next = None;
            if let Some(sound) = sound.as_mut().filter(|_| is_needed && bounds.silent) {
                if moved {
                    sound.moved();
                }
                if stirred {
                    hush.stir(now);
                }
                if hush.next(now, sound.tells()) <= now {
                    let voices = sound.voices().unwrap_or_else(|error| {
                        self.note(format!("what agents play is heard: {error}"));
                        vec![]
                    });
                    hush.look(voices, silent, now).into_iter().for_each(&self.0.tell);
                }
                next = Some(hush.next(now, sound.tells()));
            }
            if is_needed {
                needed = now;
            } else {
                next = Some(needed + STAYS);
            }
            self.wait(next);
            came = CAME.take();
        }
        // The sound of the last ones, before the system is told that nobody asks for any.
        drop((hush, sound, hook));
    }

    /// Waits until then, or until something happens, and hears what the system says of windows.
    fn wait(&self, until: Option<Instant>) {
        let bell = self.0.bell.as_raw_handle();
        let left =
            until.map_or(INFINITE, |until| until.saturating_duration_since(Instant::now()).as_millis() as u32 + 1);
        // SAFETY: the event is open, and the message is ours to be written to. No window of ours is behind it.
        unsafe {
            MsgWaitForMultipleObjectsEx(1, &bell, left, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut message = MSG::default();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }
}

thread_local! {
    /// The windows that came to the front since this thread last looked.
    static CAME: RefCell<Vec<isize>> = const { RefCell::new(vec![]) };
}

/// While it is there, this thread is told of each window that comes to the front.
struct Hook(HWINEVENTHOOK);

impl Hook {
    fn set() -> Option<Self> {
        unsafe extern "system" fn heard(_: HWINEVENTHOOK, _: u32, at: HWND, what: i32, child: i32, _: u32, _: u32) {
            if what == OBJID_WINDOW && child == CHILDID_SELF as i32 {
                CAME.with_borrow_mut(|came| came.push(at as isize));
            }
        }
        let how = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let what = EVENT_SYSTEM_FOREGROUND;
        // SAFETY: the function is there for as long as the program, and is called on this thread only.
        let hook = unsafe { SetWinEventHook(what, what, null_mut(), Some(heard), 0, 0, how) };
        (!hook.is_null()).then_some(Self(hook))
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: it was set on this thread, and is taken away once.
        unsafe { UnhookWinEvent(self.0) };
    }
}

/// The windows of this session. A number that is no window any more does nothing.
struct Windows;

impl Screen for Windows {
    fn owner(&self, window: isize) -> Option<(u32, u32)> {
        let mut pid = 0;
        // SAFETY: the number is ours to be written to.
        let thread = unsafe { GetWindowThreadProcessId(window as HWND, &mut pid) };
        (thread != 0).then_some((pid, thread))
    }

    fn title(&self, window: isize) -> String {
        let mut title = [0; 256];
        // SAFETY: the system writes no more than that many letters.
        let length = unsafe { GetWindowTextW(window as HWND, title.as_mut_ptr(), title.len() as i32) };
        String::from_utf16_lossy(&title[..length.max(0) as usize])
    }

    fn send_back(&self, window: isize) {
        // SAFETY: only its place among the others changes.
        unsafe { SetWindowPos(window as HWND, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }

    /// Only who has the keyboard may give it away: for that moment this thread has it with the one it goes to.
    fn bring_back(&self, window: isize, thread: u32) -> bool {
        // SAFETY: what is joined here is parted again.
        unsafe {
            let own = GetCurrentThreadId();
            let joined = thread != own && checked(AttachThreadInput(own, thread, 1)).is_ok();
            let is_front = SetForegroundWindow(window as HWND) != 0;
            if joined {
                AttachThreadInput(own, thread, 0);
            }
            is_front
        }
    }
}
