//! The films of Linux, read by GStreamer. The computer has it or not: the window opens without it, so it is looked for
//! when the first film is.

#![expect(unsafe_code, reason = "GStreamer is only there behind its C interface; each block says why it is sound")]

#[path = "seen.rs"]
mod seen;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;

use super::{Frame, Head, PATIENCE, Reel, SLOW};
use libloading::Library;
use seen::{Pair, Source, seen, whole, within};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_uint, c_void},
    fs::File,
    io::Read,
    mem,
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr::{NonNull, null_mut},
    sync::OnceLock,
    time::{Duration, Instant},
};

/// It brings all that it stands on, down to GLib.
const LIBRARY: &str = "libgstapp-1.0.so.0";
/// Names what a film lacks. Without it the film only says that it cannot be read.
const NAMES: &str = "libgstpbutils-1.0.so.0";
/// The sound is not asked for. `soft` is whether the graphics card is left alone, whose drivers may end the program.
const LINE: &str = "uridecodebin name=from expose-all-streams=false caps=\"video/x-raw(ANY)\" force-sw-decoders={soft} \
    ! videoflip video-direction=auto ! videoscale add-borders=false ! videoconvert \
    ! capsfilter name=shape caps=\"video/x-raw,format=RGBA\" \
    ! appsink name=to sync=false max-buffers=2 enable-last-sample=false";

/// One of its objects.
type Any = *mut c_void;

// What its headers call these.
const NULL: c_int = 1;
const PLAYING: c_int = 4;
const TIME: c_int = 3;
const FLUSH_ACCURATE: c_int = 1 | 2;
const ERROR: c_uint = 1 << 1;
const ELEMENT: c_uint = 1 << 15;

/// How long it waits for a picture before it looks whether something went wrong, in nanoseconds.
const GLANCE: u64 = 50_000_000;
/// How long the length of a film is looked for that does not tell it.
const SEARCH: Duration = Duration::from_secs(2);
/// How far from its end the length that is found may be, in seconds.
const NEAR: f64 = 1.0;
/// Twice as far each time: this is more than a year.
const DOUBLINGS: usize = 25;

/// What a Matroska or a WebM begins with, and what its length does, in four bytes or in eight.
const WEBM: [u8; 4] = [0x1a, 0x45, 0xdf, 0xa3];
const LENGTHS: [[u8; 3]; 2] = [[0x44, 0x89, 0x84], [0x44, 0x89, 0x88]];
/// What says of an MP4 that it comes in pieces, and what may say how long they are together.
const PIECES: &[u8] = b"mvex";
const PIECES_LENGTH: &[u8] = b"mehd";
/// How much of a film is looked at for these, in bytes.
const HEAD: u64 = 65_536;

/// How `GError` begins.
#[repr(C)]
struct Fault {
    domain: u32,
    code: c_int,
    message: *const c_char,
}

/// One that is ours, or none: it writes the first over the second.
type Given = Option<NonNull<Fault>>;

/// `GstMiniObject`, which a message and a buffer begin with.
#[repr(C)]
struct Mini {
    kind: usize,
    counts: [c_int; 2],
    flags: c_uint,
    calls: [Any; 3],
    count: c_uint,
    data: Any,
}

/// How `GstMessage` begins.
#[repr(C)]
struct Message {
    mini: Mini,
    kind: c_uint,
}

/// How `GstBuffer` begins.
#[repr(C)]
struct Buffer {
    mini: Mini,
    pool: Any,
    at: u64,
}

macro_rules! calls {
    ($name:ident: $($call:ident($($given:ty),*) $(-> $back:ty)?;)*) => {
        struct $name { $($call: unsafe extern "C" fn($($given),*) $(-> $back)?),* }

        impl $name {
            /// They stay for as long as the program runs.
            fn load(file: &str) -> Option<Self> {
                // SAFETY: these run nothing as they are loaded, and each call is declared as its header does.
                unsafe {
                    let library = Library::new(file).ok()?;
                    let calls = Self { $($call: *library.get(concat!(stringify!($call), "\0").as_bytes()).ok()?),* };
                    mem::forget(library);
                    Some(calls)
                }
            }
        }
    };
}

calls! { Calls:
    g_clear_error(*mut Given);
    g_free(Any);
    gst_app_sink_is_eos(Any) -> c_int;
    gst_app_sink_try_pull_sample(Any, u64) -> Any;
    gst_bin_get_by_name(Any, *const c_char) -> Any;
    gst_buffer_extract(Any, usize, Any, usize) -> usize;
    gst_bus_timed_pop_filtered(Any, u64, c_uint) -> *mut Message;
    gst_caps_get_structure(Any, c_uint) -> Any;
    gst_element_get_bus(Any) -> Any;
    gst_element_query_duration(Any, c_int, *mut i64) -> c_int;
    gst_element_seek_simple(Any, c_int, c_int, i64) -> c_int;
    gst_element_set_state(Any, c_int) -> c_int;
    gst_filename_to_uri(*const c_char, *mut Given) -> *mut c_char;
    gst_init_check(*mut c_int, Any, *mut Given) -> c_int;
    gst_message_parse_error(*mut Message, *mut Given, *mut *mut c_char);
    gst_mini_object_unref(Any);
    gst_object_unref(Any);
    gst_parse_launch(*const c_char, *mut Given) -> Any;
    gst_sample_get_buffer(Any) -> *mut Buffer;
    gst_sample_get_caps(Any) -> Any;
    gst_sample_get_segment(Any) -> Any;
    gst_segment_to_stream_time(Any, c_int, u64) -> u64;
    gst_structure_get_fraction(Any, *const c_char, *mut c_int, *mut c_int) -> c_int;
    gst_structure_get_int(Any, *const c_char, *mut c_int) -> c_int;
    gst_util_set_object_arg(Any, *const c_char, *const c_char);
}

calls! { Names:
    gst_is_missing_plugin_message(*mut Message) -> c_int;
    gst_missing_plugin_message_get_description(*mut Message) -> *mut c_char;
}

struct Gst {
    calls: Calls,
    names: Option<Names>,
}

impl Gst {
    fn get() -> Result<&'static Self, String> {
        static KEPT: OnceLock<Gst> = OnceLock::new();
        if let Some(gst) = KEPT.get() {
            return Ok(gst);
        }
        let missing = || format!("Films are played with GStreamer, and this computer lacks it ({LIBRARY}).");
        let calls = Calls::load(LIBRARY).ok_or_else(missing)?;
        let mut fault = None;
        // SAFETY: it may be begun without the words of a command, and as often as one likes.
        if unsafe { (calls.gst_init_check)(null_mut(), null_mut(), &raw mut fault) } == 0 {
            return Err(format!("GStreamer does not start. {}", calls.said(fault)));
        }
        Ok(KEPT.get_or_init(|| Self { calls, names: Names::load(NAMES) }))
    }
}

impl Calls {
    /// What an error says, which is let go of.
    fn said(&self, mut fault: Given) -> String {
        let Some(told) = fault else { return String::new() };
        // SAFETY: it is an error that was given to us, with a text that ends.
        unsafe {
            let said = CStr::from_ptr(told.as_ref().message).to_string_lossy().into_owned();
            (self.g_clear_error)(&raw mut fault);
            said
        }
    }

    /// The same of a text.
    fn text(&self, text: *mut c_char) -> Option<String> {
        if text.is_null() {
            return None;
        }
        // SAFETY: it is a text that was given to us, and that ends.
        unsafe {
            let said = CStr::from_ptr(text).to_string_lossy().into_owned();
            (self.g_free)(text.cast());
            Some(said)
        }
    }
}

/// One picture as it comes, not copied yet.
struct Shot(&'static Calls, Any);

impl Drop for Shot {
    fn drop(&mut self) {
        // SAFETY: it was given to us, once.
        unsafe { (self.0.gst_mini_object_unref)(self.1) };
    }
}

impl Shot {
    /// Its points, and how much wider than tall each of them is.
    fn size(&self) -> Option<([u32; 2], f64)> {
        let (mut wide, mut tall, mut over, mut under) = (0, 0, 1, 1);
        // SAFETY: what it says of itself lives as long as it does.
        unsafe {
            let caps = (self.0.gst_sample_get_caps)(self.1);
            if caps.is_null() {
                return None;
            }
            let said = (self.0.gst_caps_get_structure)(caps, 0);
            (self.0.gst_structure_get_int)(said, c"width".as_ptr(), &raw mut wide);
            (self.0.gst_structure_get_int)(said, c"height".as_ptr(), &raw mut tall);
            let shape = c"pixel-aspect-ratio".as_ptr();
            (self.0.gst_structure_get_fraction)(said, shape, &raw mut over, &raw mut under);
        }
        let size = [u32::try_from(wide).ok()?, u32::try_from(tall).ok()?];
        let shape = if over > 0 && under > 0 { f64::from(over) / f64::from(under) } else { 1.0 };
        (!size.contains(&0)).then_some((size, shape))
    }

    /// When it is seen, in the time of the film.
    fn at(&self) -> Option<f64> {
        // SAFETY: both live as long as it does.
        let time = unsafe {
            let (buffer, segment) = ((self.0.gst_sample_get_buffer)(self.1), (self.0.gst_sample_get_segment)(self.1));
            if buffer.is_null() || segment.is_null() {
                return None;
            }
            (self.0.gst_segment_to_stream_time)(segment, TIME, (*buffer).at)
        };
        // The greatest number is none.
        (time != u64::MAX).then(|| Duration::from_nanos(time).as_secs_f64())
    }

    fn frame(&self, at: f64) -> Result<Frame, String> {
        let broken = || "This film has a picture that cannot be read.".to_owned();
        let size = self.size().ok_or_else(broken)?.0.map(|side| side as usize);
        let mut rgba = vec![0; size[0] * size[1] * 4];
        // SAFETY: it copies no more than there is room for.
        let copied = unsafe {
            let buffer = (self.0.gst_sample_get_buffer)(self.1);
            (self.0.gst_buffer_extract)(buffer.cast(), 0, rgba.as_mut_ptr().cast(), rgba.len())
        };
        if copied != rgba.len() {
            return Err(broken());
        }
        rgba.iter_mut().skip(3).step_by(4).for_each(|opaque| *opaque = 255);
        Ok(Frame { at, size, rgba })
    }
}

/// Whether it was written as it was filmed. It does not know its length then, and GStreamer tells what it has met so far.
fn is_untold(path: &Path) -> bool {
    let mut head = Vec::new();
    let is_read = File::open(path).and_then(|film| film.take(HEAD).read_to_end(&mut head)).is_ok();
    let has = |mark: &[u8]| head.windows(mark.len()).any(|bytes| bytes == mark);
    let is_webm = head.starts_with(&WEBM);
    is_read && if is_webm { !LENGTHS.iter().any(|mark| has(mark)) } else { has(PIECES) && !has(PIECES_LENGTH) }
}

/// The parts that are held, and that go with it.
struct Film {
    gst: &'static Gst,
    line: Any,
    shape: Any,
    to: Any,
    bus: Any,
    /// What the computer has no decoder for.
    lacks: Option<String>,
    ahead: Pair<Shot>,
    /// Why it gives nothing more.
    lost: Option<String>,
    /// Whether it can go to a second. What cannot is read from its beginning.
    goes: bool,
}

pub fn open(path: &Path, most: u32) -> Result<(Head, Box<dyn Reel>), String> {
    let gst = Gst::get()?;
    let mut film = Film::new(gst, path, true)?;
    let first = match film.read() {
        // Only the graphics card may know this one.
        Err(why) if film.lacks.is_some() => {
            film = Film::new(gst, path, false)?;
            Some(film.read().ok().flatten().ok_or(why)?)
        }
        first => first?,
    };
    let (at, first) = first.ok_or("This film has no picture.")?;
    let ([wide, tall], shape) = first.size().ok_or("This film does not say how large it is.")?;
    // The side that has more points than are seen keeps them all.
    let stretched = |side: u32, by: f64| (f64::from(side) * by).round().max(1.0) as u32;
    let size = if shape < 1.0 { [wide, stretched(tall, 1.0 / shape)] } else { [stretched(wide, shape), tall] };
    let small = within(size, most.max(1));
    if small == [wide, tall] {
        film.ahead = [Some((at, first)), None];
    } else {
        drop(first);
        let [wide, tall] = small;
        let caps = format!("video/x-raw,format=RGBA,width={wide},height={tall},pixel-aspect-ratio=1/1");
        film.set(film.shape, c"caps", &caps)?;
        film.to(0.0)?;
    }
    let seconds = film.lasts(path)?;
    Ok((Head { size, seconds }, Box::new(film)))
}

impl Film {
    fn new(gst: &'static Gst, path: &Path, soft: bool) -> Result<Self, String> {
        let (calls, unnamed) = (&gst.calls, |_| "A name of a file has no zero in it.".to_owned());
        let path = whole(path)?;
        let path = CString::new(path.as_os_str().as_bytes()).map_err(unnamed)?;
        let line = CString::new(LINE.replace("{soft}", &soft.to_string())).map_err(unnamed)?;
        let mut fault = None;
        // SAFETY: both texts end, and what comes back is ours.
        let (line, uri) = unsafe {
            let line = (calls.gst_parse_launch)(line.as_ptr(), &raw mut fault);
            (line, calls.text((calls.gst_filename_to_uri)(path.as_ptr(), null_mut())))
        };
        if fault.is_some() || line.is_null() {
            if !line.is_null() {
                // SAFETY: it is ours, and nothing else has it.
                unsafe { (calls.gst_object_unref)(line) };
            }
            return Err(format!("GStreamer lacks a part on this computer: {}.", calls.said(fault)));
        }
        // SAFETY: the line was made with these names, and each comes back ours.
        let [from, shape, to] =
            [c"from", c"shape", c"to"].map(|name| unsafe { (calls.gst_bin_get_by_name)(line, name.as_ptr()) });
        // SAFETY: every line has one.
        let bus = unsafe { (calls.gst_element_get_bus)(line) };
        let film = Self { gst, line, shape, to, bus, lacks: None, ahead: [None, None], lost: None, goes: true };
        let set = film.set(from, c"uri", &uri.unwrap_or_default());
        // SAFETY: it was given to us, and the line keeps its own.
        unsafe { (calls.gst_object_unref)(from) };
        set?;
        film.go();
        Ok(film)
    }

    fn set(&self, part: Any, name: &CStr, value: &str) -> Result<(), String> {
        let value = CString::new(value).map_err(|why| why.to_string())?;
        // SAFETY: the part is there, and it reads two texts that end.
        unsafe { (self.gst.calls.gst_util_set_object_arg)(part, name.as_ptr(), value.as_ptr()) };
        Ok(())
    }

    /// Has it read. What is wrong comes with the messages.
    fn go(&self) {
        // SAFETY: the line is there.
        unsafe { (self.gst.calls.gst_element_set_state)(self.line, PLAYING) };
    }

    fn stop(&self) {
        // SAFETY: the line is there, and its threads end with this.
        unsafe { (self.gst.calls.gst_element_set_state)(self.line, NULL) };
    }

    /// What went wrong since it was asked last.
    fn trouble(&mut self) -> Option<String> {
        let calls = &self.gst.calls;
        loop {
            // SAFETY: a message is ours until it is given back, and is asked what its kind has.
            unsafe {
                let message = (calls.gst_bus_timed_pop_filtered)(self.bus, 0, ERROR | ELEMENT);
                if message.is_null() {
                    return None;
                }
                let mut said = None;
                if (*message).kind == ERROR {
                    let mut fault = None;
                    (calls.gst_message_parse_error)(message, &raw mut fault, null_mut());
                    said = Some(calls.said(fault));
                } else if let Some(names) = &self.gst.names
                    && (names.gst_is_missing_plugin_message)(message) != 0
                {
                    self.lacks = calls.text((names.gst_missing_plugin_message_get_description)(message));
                }
                (calls.gst_mini_object_unref)(message.cast());
                if let Some(said) = said {
                    return Some(match &self.lacks {
                        Some(what) => format!("This computer has no decoder for this film. GStreamer lacks: {what}."),
                        None => said,
                    });
                }
            }
        }
    }

    /// How long it is, or zero where nothing tells.
    fn lasts(&mut self, path: &Path) -> Result<f64, String> {
        let mut told = 0;
        // SAFETY: the line is there, and writes one number.
        let is_told = unsafe { (self.gst.calls.gst_element_query_duration)(self.line, TIME, &raw mut told) } != 0;
        let told = if is_told { u64::try_from(told).unwrap_or_default() } else { 0 };
        let told = Duration::from_nanos(told).as_secs_f64();
        if told > 0.0 && !is_untold(path) {
            return Ok(told);
        }
        let since = Instant::now();
        let mut between = [0.0, told.max(1.0)];
        for _ in 0..DOUBLINGS {
            if since.elapsed() > SEARCH || !self.has(between[1])? {
                break;
            }
            if !self.goes {
                self.to(0.0)?;
                return Ok(told);
            }
            between = [between[1], between[1] * 2.0];
        }
        while between[1] - between[0] > 0.02 && since.elapsed() < SEARCH {
            let half = f64::midpoint(between[0], between[1]);
            between[usize::from(!self.has(half)?)] = half;
        }
        self.to(0.0)?;
        // Without the time to come near it, nothing tells.
        Ok(if between[1] - between[0] > NEAR { 0.0 } else { between[1] })
    }

    /// Whether something is seen from this second on.
    fn has(&mut self, second: f64) -> Result<bool, String> {
        self.from(second)?;
        Ok(self.read()?.is_some())
    }
}

impl Source for Film {
    type Shot = Shot;

    fn from(&mut self, second: f64) -> Result<(), String> {
        self.ahead = [None, None];
        let to = Duration::try_from_secs_f64(second).unwrap_or_default().as_nanos();
        let to = i64::try_from(to).unwrap_or(i64::MAX);
        // SAFETY: the line is there.
        let went = unsafe { (self.gst.calls.gst_element_seek_simple)(self.line, TIME, FLUSH_ACCURATE, to) };
        self.goes = went != 0;
        if !self.goes {
            // Nothing says where its seconds are: it is read from its beginning.
            self.stop();
            self.go();
        }
        Ok(())
    }

    fn read(&mut self) -> Result<Option<(f64, Shot)>, String> {
        let (calls, until) = (&self.gst.calls, Instant::now() + PATIENCE);
        while self.lost.is_none() && Instant::now() < until {
            // SAFETY: the part is there, and what it gives is ours.
            let shot = unsafe { (calls.gst_app_sink_try_pull_sample)(self.to, GLANCE) };
            if !shot.is_null() {
                let shot = Shot(calls, shot);
                // A picture without a time has no place in the film.
                match shot.at() {
                    Some(at) => return Ok(Some((at, shot))),
                    None => continue,
                }
            }
            if let Some(why) = self.trouble() {
                self.lost = Some(why);
                break;
            }
            // SAFETY: the part is there.
            if unsafe { (calls.gst_app_sink_is_eos)(self.to) } != 0 {
                return Ok(None);
            }
        }
        Err(self.lost.get_or_insert_with(|| SLOW.into()).clone())
    }
}

impl Reel for Film {
    fn next(&mut self) -> Result<Option<Frame>, String> {
        let [first, second] = &mut self.ahead;
        let shot = match first.take().or_else(|| second.take()) {
            Some(shot) => Some(shot),
            None => self.read()?,
        };
        shot.map(|(at, shot)| shot.frame(at)).transpose()
    }

    fn to(&mut self, second: f64) -> Result<(), String> {
        self.ahead = seen(self, second)?;
        Ok(())
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        self.ahead = [None, None];
        self.stop();
        for part in [self.shape, self.to, self.bus, self.line] {
            // SAFETY: each is ours, and this is the last that is done with it.
            unsafe { (self.gst.calls.gst_object_unref)(part) };
        }
    }
}
