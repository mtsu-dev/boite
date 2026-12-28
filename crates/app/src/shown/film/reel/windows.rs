//! Media Foundation: Windows decodes with what it has, the graphics card or not, and gives the points as they are drawn.
//! Its libraries are found as a film is opened: the window starts on a Windows that was sold without them.

#![expect(unsafe_code, reason = "Media Foundation is only behind its C interface")]

use super::{Frame, Head, Reel};
use crate::shown::film::laid::lay;
use std::{ffi::c_void, mem, path::Path, ptr, slice};
use windows::{
    Win32::{
        Media::MediaFoundation::{
            IMF2DBuffer, IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader, MF_MT_DEFAULT_STRIDE,
            MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_PIXEL_ASPECT_RATIO,
            MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION, MF_PD_DURATION, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
            MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
            MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE,
            MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR,
            MF_VERSION, MFMediaType_Video, MFSTARTUP_LITE, MFVideoArea, MFVideoFormat_RGB32,
        },
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, StructuredStorage::PROPVARIANT},
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
    },
    core::{Error, GUID, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, Result as Told, s, w},
};

/// So many of its units make a second.
const SECOND: f64 = 1e7;
/// The first pictures of the stream that is read, as each call names it.
const PICTURES: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0.cast_unsigned();
/// So many answers without a picture are a film that gives none.
const EMPTY: usize = 600;

/// So long before its end, a film is at its last picture.
const LAST: f64 = 0.01;

type Starts = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Ends = unsafe extern "system" fn() -> HRESULT;
type Lists = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type Kinds = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type Opens = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut *mut c_void) -> HRESULT;

/// Media Foundation at work for one thread, until this goes.
struct Works {
    ends: Ends,
    lists: Lists,
    kinds: Kinds,
    opens: Opens,
}

impl Works {
    fn start() -> Result<Self, String> {
        let missing = || String::from("This Windows has no Media Foundation, which plays films.");
        let base = w!("mfplat.dll");
        // SAFETY: each function has the type that the headers of Windows give it.
        let (starts, ends, lists, kinds, opens) = unsafe {
            let found = || {
                Some((
                    found::<Starts>(base, s!("MFStartup"))?,
                    found::<Ends>(base, s!("MFShutdown"))?,
                    found::<Lists>(base, s!("MFCreateAttributes"))?,
                    found::<Kinds>(base, s!("MFCreateMediaType"))?,
                    found::<Opens>(w!("mfreadwrite.dll"), s!("MFCreateSourceReaderFromURL"))?,
                ))
            };
            found().ok_or_else(missing)?
        };
        // SAFETY: this thread is the film's own, and what is begun here ends as this goes.
        unsafe {
            let joined = CoInitializeEx(None, COINIT_MULTITHREADED);
            joined.ok().and_then(|()| starts(MF_VERSION, MFSTARTUP_LITE).ok().inspect_err(|_| CoUninitialize()))
        }
        .map_err(|error| error.message())?;
        Ok(Self { ends, lists, kinds, opens })
    }

    fn list(&self) -> Told<IMFAttributes> {
        // SAFETY: it gives an object of this kind, or says why not.
        unsafe { made(|to| (self.lists)(to, 2)) }
    }

    fn kind(&self) -> Told<IMFMediaType> {
        // SAFETY: the same.
        unsafe { made(|to| (self.kinds)(to)) }
    }

    fn open(&self, path: &Path, with: &IMFAttributes) -> Told<IMFSourceReader> {
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: the same, and the path outlives the call.
        unsafe { made(|to| (self.opens)(PCWSTR(path.as_ptr()), with.as_raw(), to)) }
    }
}

impl Drop for Works {
    fn drop(&mut self) {
        // SAFETY: both were begun on this thread, and what they made is gone.
        unsafe {
            let _ = (self.ends)();
            CoUninitialize();
        }
    }
}

/// A function of a library of the system, whose type the caller knows.
unsafe fn found<T: Copy>(library: PCWSTR, name: PCSTR) -> Option<T> {
    unsafe {
        let library = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let at = GetProcAddress(library, name)?;
        Some(mem::transmute_copy::<_, T>(&at))
    }
}

/// The object that a function puts where it is told.
unsafe fn made<T: Interface>(by: impl FnOnce(*mut *mut c_void) -> HRESULT) -> Told<T> {
    let mut at = ptr::null_mut();
    by(&raw mut at).ok()?;
    if at.is_null() {
        return Err(Error::empty());
    }
    Ok(unsafe { T::from_raw(at) })
}

/// Two numbers that are kept as one.
fn pair(of: &IMFAttributes, name: &GUID) -> Option<[u32; 2]> {
    // SAFETY: it reads a number, or says that there is none.
    let both = unsafe { of.GetUINT64(name) }.ok()?;
    Some([(both >> 32) as u32, both as u32]).filter(|[one, other]| *one > 0 && *other > 0)
}

fn number(of: &IMFAttributes, name: &GUID) -> Option<u32> {
    // SAFETY: the same.
    unsafe { of.GetUINT32(name) }.ok()
}

/// How the pictures come: the points of a whole one, and those of it that are to be seen.
#[derive(Clone, Copy, Debug, Default)]
struct Shape {
    whole: [usize; 2],
    from: [usize; 2],
    seen: [usize; 2],
    stride: i32,
}

impl Shape {
    fn of(kind: &IMFMediaType) -> Option<Self> {
        let whole = pair(kind, &MF_MT_FRAME_SIZE)?.map(|side| side as usize);
        let mut shape = Self { whole, from: [0, 0], seen: whole, stride: (whole[0] * 4) as i32 };
        if let Some(stride) = number(kind, &MF_MT_DEFAULT_STRIDE) {
            shape.stride = stride.cast_signed();
        }
        let mut area = MFVideoArea::default();
        // SAFETY: the area is plain numbers, and as long as it says.
        let read = unsafe {
            let bytes = slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
            kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None)
        };
        let from = [area.OffsetX.value, area.OffsetY.value].map(|by| usize::try_from(by).unwrap_or_default());
        let seen = [area.Area.cx, area.Area.cy].map(|side| usize::try_from(side).unwrap_or_default());
        let fits = |side: usize| seen[side] > 0 && from[side] + seen[side] <= whole[side];
        if read.is_ok() && fits(0) && fits(1) {
            (shape.from, shape.seen) = (from, seen);
        }
        Some(shape)
    }
}

/// Whether a film lies on its side in its file. The system gives its pictures upright, and as large as they are then.
fn is_aside(kind: &IMFMediaType) -> bool {
    number(kind, &MF_MT_VIDEO_ROTATION).is_some_and(|degrees| degrees % 180 == 90)
}

struct Film {
    // It goes before what made it.
    reader: IMFSourceReader,
    shape: Shape,
    most: usize,
    /// How long it is, or nothing when it does not say so.
    lasts: f64,
    /// A picture that was read on the way to a place, and is the one to see there.
    held: Option<(f64, IMFSample)>,
    _works: Works,
}

pub fn open(path: &Path, most: u32) -> Result<(Head, Box<dyn Reel>), String> {
    let works = Works::start()?;
    opened(works, path, most).map_err(|error| error.message())
}

fn opened(works: Works, path: &Path, most: u32) -> Told<(Head, Box<dyn Reel>)> {
    let with = works.list()?;
    // SAFETY: each call is given what its documentation asks for, and answers in values that are its own.
    unsafe {
        with.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        with.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        let reader = works.open(path, &with)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0.cast_unsigned(), false)?;
        reader.SetStreamSelection(PICTURES, true)?;
        let native = reader.GetNativeMediaType(PICTURES, 0)?;
        let kind = works.kind()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(PICTURES, None, &kind)?;
        let told = || Error::empty();
        let mut shape = Shape::of(&reader.GetCurrentMediaType(PICTURES)?).ok_or_else(told)?;
        let [wide, tall] = shape.seen;
        let [over, under] = pair(&native, &MF_MT_PIXEL_ASPECT_RATIO).unwrap_or([1, 1]);
        // Its points are wide or tall as they lie in the file.
        let long =
            |side: usize, by: u32, to: u32| (side as f64 * f64::from(by) / f64::from(to)).round().max(1.0) as u32;
        let size = if is_aside(&native) {
            [wide as u32, long(tall, over, under)]
        } else {
            [long(wide, over, under), tall as u32]
        };
        // A larger one is made smaller on its way, where that can be done.
        let share = f64::from(most) / wide.max(tall) as f64;
        if share < 1.0 {
            let small = [wide, tall].map(|side| ((side as f64 * share / 2.0).round() as u64 * 2).max(2));
            kind.SetUINT64(&MF_MT_FRAME_SIZE, small[0] << 32 | small[1])?;
            if reader.SetCurrentMediaType(PICTURES, None, &kind).is_ok() {
                shape = Shape::of(&reader.GetCurrentMediaType(PICTURES)?).ok_or_else(told)?;
            }
        }
        let lasts = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0.cast_unsigned(), &MF_PD_DURATION);
        let lasts = lasts.ok().and_then(|lasts| u64::try_from(&lasts).ok()).unwrap_or_default();
        let lasts = lasts as f64 / SECOND;
        let film = Film { reader, shape, most: most as usize, lasts, held: None, _works: works };
        Ok((Head { size, seconds: lasts }, Box::new(film)))
    }
}

impl Film {
    /// The next one as the system has it, with its second.
    fn sample(&mut self) -> Told<Option<(f64, IMFSample)>> {
        if let Some(held) = self.held.take() {
            return Ok(Some(held));
        }
        for _ in 0..EMPTY {
            let (mut flags, mut at, mut sample) = (0_u32, 0_i64, None);
            // SAFETY: the three outlive the call.
            unsafe {
                self.reader.ReadSample(
                    PICTURES,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut at),
                    Some(&raw mut sample),
                )?;
            }
            let says = |flag: i32| flags & flag.cast_unsigned() != 0;
            if says(MF_SOURCE_READERF_ERROR.0) {
                return Err(Error::empty());
            }
            if says(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0)
                // SAFETY: it gives an object, or says why not.
                && let Some(shape) = Shape::of(&unsafe { self.reader.GetCurrentMediaType(PICTURES) }?)
            {
                self.shape = shape;
            }
            if let Some(sample) = sample {
                return Ok(Some((at as f64 / SECOND, sample)));
            }
            if says(MF_SOURCE_READERF_ENDOFSTREAM.0) {
                return Ok(None);
            }
        }
        Err(Error::empty())
    }

    /// Its points, upright.
    fn points(&self, sample: &IMFSample) -> Told<([usize; 2], Vec<u8>)> {
        let Shape { whole, from, seen, stride } = self.shape;
        // SAFETY: a buffer is read between the two calls that hold it, and no further than the lines it has.
        unsafe {
            let laid = |first: *const u8, pitch: isize| {
                lay(
                    |line| {
                        let at = first.offset(pitch * (from[1] + line) as isize).add(from[0] * 4);
                        slice::from_raw_parts(at, seen[0] * 4)
                    },
                    seen,
                    self.most,
                )
            };
            if sample.GetBufferCount()? == 1
                && let Ok(flat) = sample.GetBufferByIndex(0)?.cast::<IMF2DBuffer>()
            {
                let (mut first, mut pitch) = (ptr::null_mut(), 0);
                flat.Lock2D(&raw mut first, &raw mut pitch)?;
                let is_wide = pitch.unsigned_abs() as usize >= whole[0] * 4;
                let laid = is_wide.then(|| laid(first, pitch as isize));
                flat.Unlock2D()?;
                return laid.ok_or_else(Error::empty);
            }
            let buffer: IMFMediaBuffer = sample.ConvertToContiguousBuffer()?;
            let (mut first, mut long) = (ptr::null_mut(), 0);
            buffer.Lock(&raw mut first, None, Some(&raw mut long))?;
            let pitch = stride.unsigned_abs() as usize;
            let is_whole = pitch >= whole[0] * 4 && long as usize >= pitch * whole[1];
            // The lines of one that is upside down go up from the last.
            let top = if stride < 0 { pitch * (whole[1] - 1) } else { 0 };
            let laid = is_whole.then(|| laid(first.add(top), stride as isize));
            buffer.Unlock()?;
            laid.ok_or_else(Error::empty)
        }
    }

    fn go(&mut self, second: f64) -> Told<()> {
        self.held = None;
        // No place is after its end: the last picture is the one there.
        let second = if self.lasts > 0.0 { second.min(self.lasts - LAST) } else { second };
        let to = PROPVARIANT::from((second.max(0.0) * SECOND) as i64);
        // SAFETY: a place is told in the units of the system, which no name stands for.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &raw const to)? };
        // It goes to a picture that needs no other: those before the place are read, and not shown.
        let mut last = None;
        while let Some((at, sample)) = self.sample()? {
            // SAFETY: it reads a number.
            let lasts = unsafe { sample.GetSampleDuration() }.unwrap_or_default().max(1) as f64 / SECOND;
            let is_there = at + lasts > second + 1e-4;
            last = Some((at, sample));
            if is_there {
                break;
            }
        }
        self.held = last;
        Ok(())
    }
}

impl Reel for Film {
    fn next(&mut self) -> Result<Option<Frame>, String> {
        let next = self.sample().and_then(|next| {
            next.map(|(at, sample)| self.points(&sample).map(|(size, rgba)| Frame { at, size, rgba })).transpose()
        });
        next.map_err(|error| error.message())
    }

    fn to(&mut self, second: f64) -> Result<(), String> {
        self.go(second).map_err(|error| error.message())
    }
}
