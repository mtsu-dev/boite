//! The file that a link leads to, looked at before the whole of it is fetched: nobody published a digest of it.

use super::models::Added;
use crate::{
    error::{Error, Result, refuse},
    web,
};
use serde_json::{Value, json};
use std::time::Duration;

/// How long its server may say nothing, and the largest model that whisper.cpp reads.
const SILENCE: Duration = Duration::from_secs(30);
const LARGEST: u64 = 4 << 30;

/// Asks the server how long it is, and refuses what does not begin as a model does.
pub async fn length(added: &Added) -> Result<u64> {
    let (whole, start) = web::begin(&added.url, 48, SILENCE).await.map_err(|error| match error {
        Error::Internal(why) => Error::Because(
            format!("{} gave no model: {why:#}.", added.host),
            json!({ "says": "speech-no-model", "link": added.host, "why": format!("{why:#}") }),
        ),
        why => why,
    })?;
    if let Some((why, said)) = trouble(&start) {
        let takes = "Boite takes a whisper.cpp model such as ggml-base-q5_1.bin.";
        return Err(Error::Because(format!("{} {why}. {takes}", added.name), said));
    }
    let Some(bytes) = whole else {
        refuse!({ "says": "speech-length", "link": added.host }, "{} does not say how long the file is.", added.host)
    };
    if bytes > LARGEST {
        refuse!(
            { "says": "speech-large", "link": added.name, "size": bytes / 1_000_000, "max": LARGEST / 1_000_000 },
            "{} has {} MB, and a Whisper model {} at most.",
            added.name, bytes / 1_000_000, LARGEST / 1_000_000
        );
    }
    Ok(bytes)
}

/// Why a file that begins like this is no model of whisper.cpp. Every one has room for half a minute of sound and 448
/// words, and hears 80 or 128 tones.
fn trouble(start: &[u8]) -> Option<(&'static str, Value)> {
    let numbers = start.as_chunks().0;
    if numbers.len() < 12 {
        return Some(("is too short to be a model", json!({ "says": "speech-short" })));
    }
    let number = |at: usize| u32::from_le_bytes(numbers[at]);
    match number(0) {
        0x6767_6d6c if number(2) == 1500 && number(6) == 448 && matches!(number(10), 80 | 128) => None,
        0x6767_6d6c => Some(("is a ggml file but not a Whisper model", json!({ "says": "speech-not-whisper" }))),
        0x4655_4747 => Some(("is a GGUF file, which whisper.cpp does not load", json!({ "says": "speech-gguf" }))),
        _ if start.trim_ascii_start().starts_with(b"<") => Some((
            "is a web page, not the file itself: on Hugging Face, the link that says \"resolve\" leads to it",
            json!({ "says": "speech-page" }),
        )),
        _ => Some(("does not begin as a model does", json!({ "says": "speech-not-model" }))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a model begins that whisper.cpp takes.
    fn start(numbers: [u32; 12]) -> Vec<u8> {
        numbers.into_iter().flat_map(u32::to_le_bytes).collect()
    }

    #[test]
    fn a_file_is_known_for_a_model_by_how_it_begins() {
        let model = [0x6767_6d6c, 51865, 1500, 384, 6, 4, 448, 384, 6, 4, 80, 1];
        assert_eq!(trouble(&start(model)), None);
        let mut other = model;
        other[2] = 0;
        assert!(trouble(&start(other)).is_some_and(|(why, _)| why.contains("not a Whisper model")));
        other[0] = 0x4655_4747;
        assert!(trouble(&start(other)).is_some_and(|(why, _)| why.contains("GGUF")));
        let page = b"<!doctype html><html><head><title>Not found</title></head>";
        assert!(trouble(page).is_some_and(|(why, _)| why.contains("web page")));
        assert!(trouble(&start(model)[..20]).is_some_and(|(why, _)| why.contains("too short")));
    }
}
