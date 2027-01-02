//! A library that stands in for sherpa-onnx, built by the test itself: it reads the structures that Boite hands over
//! where `c-api.h` has them, and hears how long a recording is instead of what is said in it.
//!
//! Beside the words of a model, `loads` gets the number of the process, once for each time it reads them. A model of
//! the word `broken` ends the process, as the real one does. At one of the word `large` the machine ends it. One of the
//! word `slow` takes its time. One of the word `weary` hears one recording, and nothing after it.

#![allow(clippy::missing_safety_doc, clippy::not_unsafe_ptr_arg_deref)]

use std::{
    ffi::{CStr, CString, c_char},
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    process::{self, Command},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread::sleep,
    time::Duration,
};

type Word = *const c_char;

struct Stream {
    language: String,
    heard: usize,
    /// How much of it was looked at.
    seen: usize,
    is_slow: bool,
}

/// It hears nothing any more.
static IS_DONE: AtomicBool = AtomicBool::new(false);
static IS_WEARY: AtomicBool = AtomicBool::new(false);

fn read(word: Word) -> String {
    if word.is_null() { String::new() } else { unsafe { CStr::from_ptr(word) }.to_str().unwrap().into() }
}

/// A model, where a recognizer's settings name an encoder in one of these places and its words in another.
unsafe fn load(settings: *const Word, encoders: &[usize], words: usize, processor: usize) -> *const bool {
    let word = |at: usize| read(unsafe { *settings.add(at) });
    let named: Vec<_> = encoders.iter().map(|at| word(*at)).filter(|name| !name.is_empty()).collect();
    let [encoder] = &*named else { return null() };
    let is_encoder = ["encoder.onnx", "encoder.int8.onnx"].iter().any(|name| Path::new(encoder).ends_with(name));
    if !is_encoder || !Path::new(encoder).is_file() || word(processor) != "cpu" {
        return null();
    }
    let words = word(words);
    let mut loads =
        OpenOptions::new().append(true).create(true).open(Path::new(&words).with_file_name("loads")).unwrap();
    writeln!(loads, "{}", process::id()).unwrap();
    match &*fs::read_to_string(words).unwrap() {
        "broken" => process::exit(255),
        "large" if cfg!(windows) => process::exit(0xC000_0017_u32.cast_signed()),
        "large" => {
            Command::new("kill").args(["-KILL", &process::id().to_string()]).status().unwrap();
            null()
        }
        kind => {
            let is_slow = kind == "slow";
            IS_WEARY.store(kind == "weary", Relaxed);
            sleep(Duration::from_millis(if is_slow { 600 } else { 0 }));
            Box::into_raw(Box::new(is_slow))
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn SherpaOnnxCreateOfflineRecognizer(settings: *const Word) -> *const bool {
    // The encoder of Parakeet, and that of Cohere.
    unsafe { load(settings, &[1, 60], 13, 15) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn SherpaOnnxCreateOnlineRecognizer(settings: *const Word) -> *const bool {
    unsafe { load(settings, &[1], 7, 9) }
}

fn text_of(stream: *const Stream) -> *const Word {
    let Stream { language, seen, .. } = unsafe { &*stream };
    let language = if language.is_empty() { "any" } else { language };
    let text = CString::new(format!(" {language} {}\n", seen / 16)).unwrap();
    Box::into_raw(Box::new(text.into_raw().cast_const()))
}

macro_rules! streams {
    ($($create:ident $destroy:ident $option:ident $accept:ident $decode:ident $forget:ident;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $create(is_slow: *const bool) -> *mut Stream {
            if IS_DONE.swap(IS_WEARY.load(Relaxed), Relaxed) {
                return null_mut();
            }
            Box::into_raw(Box::new(Stream { language: String::new(), heard: 0, seen: 0, is_slow: unsafe { *is_slow } }))
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $destroy(stream: *mut Stream) {
            drop(unsafe { Box::from_raw(stream) });
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $option(stream: *mut Stream, name: Word, value: Word) {
            assert_eq!(read(name), "language");
            unsafe { (*stream).language = read(value) };
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $accept(stream: *mut Stream, rate: i32, _: *const f32, count: i32) {
            assert_eq!(rate, 16_000);
            unsafe { (*stream).heard += count as usize };
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $decode(_: *const bool, stream: *mut Stream) {
            let stream = unsafe { &mut *stream };
            if stream.is_slow {
                sleep(Duration::from_millis(600));
            }
            stream.seen = stream.heard;
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $forget(text: *mut Word) {
            drop(unsafe { CString::from_raw(Box::from_raw(text).cast_mut()) });
        }
    )*};
}

streams! {
    SherpaOnnxCreateOfflineStream SherpaOnnxDestroyOfflineStream SherpaOnnxOfflineStreamSetOption
        SherpaOnnxAcceptWaveformOffline SherpaOnnxDecodeOfflineStream SherpaOnnxDestroyOfflineRecognizerResult;
    SherpaOnnxCreateOnlineStream SherpaOnnxDestroyOnlineStream SherpaOnnxOnlineStreamSetOption
        SherpaOnnxOnlineStreamAcceptWaveform SherpaOnnxDecodeOnlineStream SherpaOnnxDestroyOnlineRecognizerResult;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn SherpaOnnxGetOfflineStreamResult(stream: *const Stream) -> *const Word {
    text_of(stream)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn SherpaOnnxGetOnlineStreamResult(_: *const bool, stream: *const Stream) -> *const Word {
    text_of(stream)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn SherpaOnnxIsOnlineStreamReady(_: *const bool, stream: *const Stream) -> i32 {
    let stream = unsafe { &*stream };
    (stream.seen < stream.heard).into()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn SherpaOnnxOnlineStreamInputFinished(_: *const Stream) {}
