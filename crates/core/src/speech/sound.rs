//! A recording, as it comes from the interface and as it goes to who listens.

use crate::error::{Error, Result};
use base64::prelude::{BASE64_STANDARD, Engine};

/// What stands before the sound in a file.
const HEAD: usize = 44;
/// A second of it, in bytes.
const SECOND: usize = 16_000 * 2;

/// How many fiftieths of a second it lasts.
pub fn length(sound: &[u8]) -> usize {
    (sound.len() - HEAD).div_ceil(SECOND / 50)
}

/// The bytes of a recording, exactly as the interface makes them: nothing else reaches a program.
pub fn read(audio: &str) -> Result<Vec<u8>> {
    const WANTED: &str = "audio: a WAV file in base64, 16 kHz, 16 bits, one voice, from 0.1 to 120 seconds";
    let sizes = HEAD + SECOND / 10..=HEAD + SECOND * 120;
    let is_long = audio.len() > sizes.end().div_ceil(3) * 4;
    let bytes = if is_long { None } else { BASE64_STANDARD.decode(audio).ok() };
    bytes.filter(|bytes| sizes.contains(&bytes.len()) && is_wav(bytes)).ok_or_else(|| Error::Invalid(WANTED.into()))
}

fn is_wav(bytes: &[u8]) -> bool {
    let size = |of: usize| u32::try_from(of).unwrap_or(u32::MAX).to_le_bytes();
    let head: [&[u8]; 11] = [
        b"RIFF",
        &size(bytes.len() - 8),
        b"WAVE",
        b"fmt ",
        &size(16),
        // Plain samples, one voice.
        &[1, 0, 1, 0],
        &size(SECOND / 2),
        &size(SECOND),
        // Two bytes each, of 16 bits.
        &[2, 0, 16, 0],
        b"data",
        &size(bytes.len() - HEAD),
    ];
    bytes.starts_with(&head.concat()) && bytes.len().is_multiple_of(2)
}

/// A form with a recording in it, as whisper-server and the services read one. Also gives what kind of body it is.
pub fn form(fields: &[(&str, &str)], sound: &[u8]) -> (String, Vec<u8>) {
    let letters: [u8; 32] = api::random("");
    let edge = String::from_utf8_lossy(&letters);
    let mut body = String::new();
    for (name, value) in fields {
        body += &format!("--{edge}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n");
    }
    body += &format!(
        "--{edge}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"dictation.wav\"\r\n\
         Content-Type: audio/wav\r\n\r\n"
    );
    let body = [body.as_bytes(), sound, format!("\r\n--{edge}--\r\n").as_bytes()].concat();
    (format!("multipart/form-data; boundary={edge}"), body)
}
