//! TinyASR, which is part of this program. Each of its models writes in a few languages, and a small one tells which
//! language it hears: with both, nobody has to say what they speak.

use anyhow::{Context, Error, Result};
use flate2::read::GzDecoder;
use std::{
    cell::OnceCell,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use tinyasr::{DEFAULT_BEAM, Files, Models, Transcription, lid};

/// What a model is called after the languages it writes in: `fr-de.tzf.gz`.
const MODEL: &str = ".tzf.gz";

pub struct Tiny {
    /// Tells the language, and where nobody speaks.
    finder: lid::Model,
    /// The same ear for silence, for the models.
    vad: Vec<u8>,
    models: Vec<Model>,
    threads: usize,
}

struct Model {
    languages: Vec<String>,
    file: PathBuf,
    read: OnceCell<Models>,
}

fn unpacked(file: &Path) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    let packed = File::open(file).with_context(|| format!("{}", file.display()))?;
    GzDecoder::new(packed).read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Tiny {
    /// Reads a folder. A model waits until somebody speaks one of its languages.
    pub fn load(folder: &Path, threads: usize) -> Result<Self> {
        let vad = unpacked(&folder.join("silero_vad.onnx.gz"))?;
        let mut finder = lid::Model::from_bytes(&unpacked(&folder.join("tinylid.bin.gz"))?).map_err(Error::msg)?;
        finder.set_vad(&vad).map_err(Error::msg)?;
        finder.set_threads(threads);
        let mut models = vec![];
        for entry in fs::read_dir(folder)? {
            let file = entry?.path();
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            if let Some(languages) = name.strip_suffix(MODEL) {
                let languages = languages.split('-').map(String::from).collect();
                models.push(Model { languages, file, read: OnceCell::new() });
            }
        }
        Ok(Self { finder, vad, models, threads })
    }

    /// The text of a recording, in the language it is told or else in the one it hears, or `None` once nobody wants
    /// it any more.
    pub fn hear(&self, samples: &[f32], language: &str, is_unwanted: impl Fn() -> bool) -> Result<Option<String>> {
        let all: Vec<_> = self.models.iter().flat_map(|model| &model.languages).map(String::as_str).collect();
        let found = if language.is_empty() { self.finder.detect(samples, &all) } else { Some((language.into(), 1.)) };
        // Nobody spoke.
        let Some((language, _)) = found else { return Ok(Some(String::new())) };
        let model = self.models.iter().find(|model| model.languages.contains(&language));
        let models = model.with_context(|| format!("no model writes in {language}"))?.read(&self.vad, self.threads)?;
        let mut heard = Transcription::new(models, &language, DEFAULT_BEAM).map_err(Error::msg)?;
        heard.push(samples);
        heard.finish();
        let mut text = String::new();
        // It cuts a long recording by itself, where a sentence ends.
        for words in heard {
            if is_unwanted() {
                return Ok(None);
            }
            for word in words {
                if !text.is_empty() && !word.join {
                    text.push(' ');
                }
                text.push_str(&word.text);
            }
        }
        Ok(Some(text))
    }
}

impl Model {
    fn read(&self, vad: &[u8], threads: usize) -> Result<&Models> {
        if let Some(models) = self.read.get() {
            return Ok(models);
        }
        let mut models = Models::load(Files { asr: &unpacked(&self.file)?, vad }).map_err(Error::msg)?;
        models.set_threads(threads);
        Ok(self.read.get_or_init(|| models))
    }
}
