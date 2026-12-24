//! What the system tells of the files of a folder: FSEvents, which watches it with all that is in it.

use crate::real;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    io,
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr::null,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

/// The system lost some, and only says where to look.
pub const LOST: u32 = 0x1;
/// The folder itself went, or one that it is in.
pub const MOVED: u32 = 0x20;
pub const CREATED: u32 = 0x100;
pub const REMOVED: u32 = 0x200;
pub const RENAMED: u32 = 0x800;
pub const WRITTEN: u32 = 0x1000;

/// Each file by itself, the first at once, and what happens to the folder too.
const HOW: u32 = 0x10 | 0x2 | 0x4;
const FROM_NOW: u64 = u64::MAX;
/// How long the system waits for more before it tells, in seconds.
const TOGETHER: f64 = 0.05;
const UTF_8: u32 = 0x0800_0100;

#[repr(C)]
struct Context {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    describe: *const c_void,
}

type Told = extern "C" fn(*const c_void, *mut c_void, usize, *const *const c_char, *const u32, *const u64);

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventStreamCreate(
        memory: *const c_void,
        told: Told,
        context: *const Context,
        paths: *const c_void,
        since: u64,
        latency: f64,
        how: u32,
    ) -> *mut c_void;
    fn FSEventStreamSetDispatchQueue(stream: *mut c_void, queue: *mut c_void);
    fn FSEventStreamStart(stream: *mut c_void) -> u8;
    fn FSEventStreamFlushSync(stream: *mut c_void);
    fn FSEventStreamStop(stream: *mut c_void);
    fn FSEventStreamInvalidate(stream: *mut c_void);
    fn FSEventStreamRelease(stream: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFStringCreateWithCString(memory: *const c_void, text: *const c_char, encoding: u32) -> *const c_void;
    fn CFArrayCreate(
        memory: *const c_void,
        values: *const *const c_void,
        count: isize,
        calls: *const c_void,
    ) -> *const c_void;
    fn CFRelease(thing: *const c_void);
}

unsafe extern "C" {
    fn dispatch_queue_create(name: *const c_char, kind: *const c_void) -> *mut c_void;
    fn dispatch_sync_f(queue: *mut c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(queue: *mut c_void);
}

/// Takes what happened: to which files, by their paths in the folder, and what.
type Hear = Box<dyn Fn(Vec<(String, u32)>) + Send + Sync>;

struct Listener {
    root: Vec<u8>,
    /// What was done just before is told as well: it is not for us.
    is_on: AtomicBool,
    hear: Hear,
}

/// Tells of a folder for as long as it is kept.
pub struct Stream {
    stream: *mut c_void,
    queue: *mut c_void,
    listener: *mut Listener,
}

// SAFETY: the system takes these from any thread, and one at a time has them.
unsafe impl Send for Stream {}

impl Stream {
    pub fn open(root: &Path, hear: Hear) -> io::Result<Self> {
        // The system never tells a path that goes through a link.
        let root = real(root)?.into_os_string();
        let path = CString::new(root.as_bytes())?;
        let listener = Listener { root: root.as_bytes().into(), is_on: AtomicBool::new(false), hear };
        let listener = Box::into_raw(Box::new(listener));
        let context = Context { version: 0, info: listener.cast(), retain: null(), release: null(), describe: null() };
        // SAFETY: the text ends with a zero, the system copies the context and keeps its own hold on the list, and the
        // listener is there until the system is done with it (see `drop`).
        unsafe {
            let text = CFStringCreateWithCString(null(), path.as_ptr(), UTF_8);
            if text.is_null() {
                drop(Box::from_raw(listener));
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let paths = CFArrayCreate(null(), &raw const text, 1, &raw const kCFTypeArrayCallBacks);
            let stream = FSEventStreamCreate(null(), told, &raw const context, paths, FROM_NOW, TOGETHER, HOW);
            CFRelease(paths);
            CFRelease(text);
            if stream.is_null() {
                drop(Box::from_raw(listener));
                return Err(io::Error::other("the system takes no more folders to tell of"));
            }
            let this = Self { stream, queue: dispatch_queue_create(c"boite.files".as_ptr(), null()), listener };
            FSEventStreamSetDispatchQueue(stream, this.queue);
            if FSEventStreamStart(stream) == 0 {
                return Err(io::Error::other("the system does not tell what changes there"));
            }
            FSEventStreamFlushSync(stream);
            (*listener).is_on.store(true, Relaxed);
            Ok(this)
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        extern "C" fn nothing(_: *mut c_void) {}
        // SAFETY: nothing new is told once it is invalid, and what was being told is over once the queue has done
        // something else. Then nobody has the listener any more.
        unsafe {
            FSEventStreamStop(self.stream);
            FSEventStreamInvalidate(self.stream);
            dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
            FSEventStreamRelease(self.stream);
            dispatch_release(self.queue);
            drop(Box::from_raw(self.listener));
        }
    }
}

extern "C" fn told(
    _stream: *const c_void,
    listener: *mut c_void,
    count: usize,
    paths: *const *const c_char,
    what: *const u32,
    _ids: *const u64,
) {
    // SAFETY: the listener lives as long as the stream, and the system gives as many paths and flags as it says.
    let (listener, told) = unsafe {
        let told = (0..count).map(|at| (CStr::from_ptr(*paths.add(at)).to_bytes(), *what.add(at)));
        (&*listener.cast::<Listener>(), told.collect::<Vec<_>>())
    };
    if !listener.is_on.load(Relaxed) {
        return;
    }
    let inside = |(path, what): (&[u8], u32)| {
        let path = path.strip_prefix(&listener.root[..]).unwrap_or_default();
        (String::from_utf8_lossy(path).trim_matches('/').to_owned(), what)
    };
    (listener.hear)(told.into_iter().map(inside).collect());
}
