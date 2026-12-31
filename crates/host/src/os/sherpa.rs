//! The engine of dictation, sherpa-onnx, through its C interface: `c-api.h` of version 1.13.8, the only one Boite
//! ever put on a machine. The library comes with its models and is on no machine that has none.
//!
//! What Boite sets has a name below; the rest stays zero, which the library reads as its own choice.

use anyhow::{Context, Result, ensure};
use std::{
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    ffi::{CStr, CString, c_char, c_void},
    mem::offset_of,
    path::Path,
    ptr::null,
};

/// How many samples a second it hears.
pub const RATE: usize = 16_000;
const FEATURES: [i32; 2] = [RATE as i32, 128];
/// The library, by the name its makers give it on each system.
pub const LIBRARY: &str = "sherpa-onnx-c-api";

type Handle = *const c_void;
type Word = *const c_char;

/// How a model listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    /// Parakeet: a whole recording at once, in the language it finds.
    Parakeet,
    /// Cohere: a whole recording at once, in the language it is told.
    Cohere,
    /// Nemotron: as the sound arrives.
    Nemotron,
}

#[repr(C)]
struct Transducer {
    encoder: Word,
    decoder: Word,
    joiner: Word,
}

/// `SherpaOnnxOnlineRecognizerConfig`.
#[repr(C)]
struct Live {
    features: [i32; 2],
    transducer: Transducer,
    others: [usize; 3],
    tokens: Word,
    threads: i32,
    provider: Word,
    rest: [usize; 24],
}

/// `SherpaOnnxOfflineRecognizerConfig`.
#[repr(C)]
struct Whole {
    features: [i32; 2],
    transducer: Transducer,
    others: [usize; 9],
    tokens: Word,
    threads: i32,
    debug: i32,
    provider: Word,
    kind: Word,
    more: [usize; 43],
    cohere: [Word; 3],
    punctuates: i32,
    writes_numbers: i32,
    rest: [usize; 12],
}

// As a C compiler lays out the header of that version.
const _: () = {
    assert!(size_of::<Live>() == 272 && size_of::<Whole>() == 608);
    assert!(offset_of!(Live, tokens) == 56 && offset_of!(Live, provider) == 72);
    assert!(offset_of!(Whole, tokens) == 104 && offset_of!(Whole, provider) == 120);
    assert!(offset_of!(Whole, kind) == 128 && offset_of!(Whole, cohere) == 480);
    assert!(offset_of!(Whole, punctuates) == 504 && offset_of!(Whole, rest) == 512);
};

/// What either kind of recognizer does with a stream.
struct Calls {
    stream: unsafe extern "C" fn(Handle) -> Handle,
    end_stream: unsafe extern "C" fn(Handle),
    option: unsafe extern "C" fn(Handle, Word, Word),
    hear: unsafe extern "C" fn(Handle, i32, *const f32, i32),
    decode: unsafe extern "C" fn(Handle, Handle),
    text: Text,
    end_text: unsafe extern "C" fn(*const Word),
}

/// The text is the first thing in what either answers.
enum Text {
    Live {
        is_ready: unsafe extern "C" fn(Handle, Handle) -> i32,
        finished: unsafe extern "C" fn(Handle),
        read: unsafe extern "C" fn(Handle, Handle) -> *const Word,
    },
    Whole(unsafe extern "C" fn(Handle) -> *const Word),
}

/// A model in memory, for as long as its process lives.
pub struct Recognizer {
    calls: Calls,
    handle: Handle,
}

/// What it hears of one recording.
pub struct Stream<'a> {
    recognizer: &'a Recognizer,
    handle: Handle,
}

fn words(path: &Path) -> Result<CString> {
    let path = path.to_str().with_context(|| format!("the engine cannot read {}", path.display()))?;
    Ok(CString::new(path)?)
}

impl Recognizer {
    /// Reads the model of a folder, with the library of another. The library ends this process when the files are none
    /// of a model.
    pub fn load(library: &Path, model: &Path, voice: Voice, threads: i32) -> Result<Self> {
        let library = library.join(format!("{DLL_PREFIX}{LIBRARY}{DLL_SUFFIX}"));
        // SAFETY: what runs as it loads is the library's own start, of files whose digests were checked.
        let library = unsafe { super::library(&library) }.with_context(|| format!("{}", library.display()))?;
        // Never let go of: threads of its own run its code until this process ends.
        let library = Box::leak(Box::new(library));
        let file = |name: &str| words(&model.join(name));
        // Under the name its maker gave it, which leads to the weights beside it.
        let part = |name: &str| {
            let short = format!("{name}.onnx");
            if model.join(&short).is_file() { file(&short) } else { file(&format!("{name}.int8.onnx")) }
        };
        let (encoder, decoder) = (part("encoder")?, part("decoder")?);
        let (joiner, tokens) = (file("joiner.int8.onnx")?, file("tokens.txt")?);
        let transducer = Transducer { encoder: encoder.as_ptr(), decoder: decoder.as_ptr(), joiner: joiner.as_ptr() };
        let none = Transducer { encoder: null(), decoder: null(), joiner: null() };
        // SAFETY: each name is a function of `c-api.h` with the types written here, each structure is laid out as in
        // that file, and the words in them live until the call returns, by when the library has copied them.
        let (calls, handle) = unsafe {
            if voice == Voice::Nemotron {
                let config = Live {
                    features: FEATURES,
                    transducer,
                    others: [0; 3],
                    tokens: tokens.as_ptr(),
                    threads,
                    provider: c"cpu".as_ptr(),
                    rest: [0; 24],
                };
                let create = *library
                    .get::<unsafe extern "C" fn(*const Live) -> Handle>(b"SherpaOnnxCreateOnlineRecognizer\0")?;
                (Calls::live(library)?, create(&raw const config))
            } else {
                let is_cohere = voice == Voice::Cohere;
                let cohere = if is_cohere { [encoder.as_ptr(), decoder.as_ptr(), null()] } else { [null(); 3] };
                let config = Whole {
                    features: FEATURES,
                    transducer: if is_cohere { none } else { transducer },
                    others: [0; 9],
                    tokens: tokens.as_ptr(),
                    threads,
                    debug: 0,
                    provider: c"cpu".as_ptr(),
                    kind: if is_cohere { null() } else { c"nemo_transducer".as_ptr() },
                    more: [0; 43],
                    cohere,
                    punctuates: is_cohere.into(),
                    writes_numbers: is_cohere.into(),
                    rest: [0; 12],
                };
                let create = *library
                    .get::<unsafe extern "C" fn(*const Whole) -> Handle>(b"SherpaOnnxCreateOfflineRecognizer\0")?;
                (Calls::whole(library)?, create(&raw const config))
            }
        };
        ensure!(!handle.is_null(), "the engine takes no model from {}", model.display());
        Ok(Self { calls, handle })
    }

    /// Listens to another recording, in a language where the model asks for one.
    pub fn stream(&self, language: &str) -> Result<Stream<'_>> {
        let language = CString::new(language)?;
        // SAFETY: the recognizer lives, and the words outlive the call, which copies them.
        let handle = unsafe {
            let handle = (self.calls.stream)(self.handle);
            if !handle.is_null() && !language.is_empty() {
                (self.calls.option)(handle, c"language".as_ptr(), language.as_ptr());
            }
            handle
        };
        ensure!(!handle.is_null(), "the engine opened no stream");
        Ok(Stream { recognizer: self, handle })
    }
}

impl Calls {
    /// # Safety
    /// The library is sherpa-onnx 1.13.8.
    unsafe fn live(library: &libloading::Library) -> Result<Self> {
        // SAFETY: the caller says what library it is, and the fields have the types of `c-api.h`.
        unsafe {
            Ok(Self {
                stream: *library.get(b"SherpaOnnxCreateOnlineStream\0")?,
                end_stream: *library.get(b"SherpaOnnxDestroyOnlineStream\0")?,
                option: *library.get(b"SherpaOnnxOnlineStreamSetOption\0")?,
                hear: *library.get(b"SherpaOnnxOnlineStreamAcceptWaveform\0")?,
                decode: *library.get(b"SherpaOnnxDecodeOnlineStream\0")?,
                text: Text::Live {
                    is_ready: *library.get(b"SherpaOnnxIsOnlineStreamReady\0")?,
                    finished: *library.get(b"SherpaOnnxOnlineStreamInputFinished\0")?,
                    read: *library.get(b"SherpaOnnxGetOnlineStreamResult\0")?,
                },
                end_text: *library.get(b"SherpaOnnxDestroyOnlineRecognizerResult\0")?,
            })
        }
    }

    /// # Safety
    /// The library is sherpa-onnx 1.13.8.
    unsafe fn whole(library: &libloading::Library) -> Result<Self> {
        // SAFETY: the caller says what library it is, and the fields have the types of `c-api.h`.
        unsafe {
            Ok(Self {
                stream: *library.get(b"SherpaOnnxCreateOfflineStream\0")?,
                end_stream: *library.get(b"SherpaOnnxDestroyOfflineStream\0")?,
                option: *library.get(b"SherpaOnnxOfflineStreamSetOption\0")?,
                hear: *library.get(b"SherpaOnnxAcceptWaveformOffline\0")?,
                decode: *library.get(b"SherpaOnnxDecodeOfflineStream\0")?,
                text: Text::Whole(*library.get(b"SherpaOnnxGetOfflineStreamResult\0")?),
                end_text: *library.get(b"SherpaOnnxDestroyOfflineRecognizerResult\0")?,
            })
        }
    }
}

impl Stream<'_> {
    pub fn hear(&self, samples: &[f32]) {
        let Ok(count) = i32::try_from(samples.len()) else { return };
        // SAFETY: the stream lives, and the library copies the samples.
        unsafe { (self.recognizer.calls.hear)(self.handle, RATE as i32, samples.as_ptr(), count) }
    }

    /// Nothing more comes.
    pub fn finish(&self) {
        if let Text::Live { finished, .. } = self.recognizer.calls.text {
            // SAFETY: the stream lives.
            unsafe { finished(self.handle) }
        }
    }

    /// Goes one step further in what it heard, or says that it would need more. A whole recording takes one step.
    pub fn step(&self) -> bool {
        let Recognizer { calls, handle } = self.recognizer;
        // SAFETY: both live, and a stream that is not ready is not decoded, which the library asks for.
        unsafe {
            if let Text::Live { is_ready, .. } = calls.text
                && is_ready(*handle, self.handle) == 0
            {
                return false;
            }
            (calls.decode)(*handle, self.handle);
        }
        true
    }

    pub fn text(&self) -> String {
        let Recognizer { calls, handle } = self.recognizer;
        // SAFETY: both live. The answer, where there is one, begins with a text that ends in zero, and is given back
        // once it is copied.
        unsafe {
            let answer = match calls.text {
                Text::Live { read, .. } => read(*handle, self.handle),
                Text::Whole(read) => read(self.handle),
            };
            if answer.is_null() {
                return String::new();
            }
            let text = *answer;
            let text = if text.is_null() { "".into() } else { CStr::from_ptr(text).to_string_lossy() }.into_owned();
            (calls.end_text)(answer);
            text
        }
    }
}

impl Drop for Stream<'_> {
    fn drop(&mut self) {
        // SAFETY: nothing else has this handle.
        unsafe { (self.recognizer.calls.end_stream)(self.handle) }
    }
}
