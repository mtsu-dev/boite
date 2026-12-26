//! Whistle, a model so small that its program reads it again for each recording. It takes half a minute at most, and
//! only from a file, which is there for as long as it listens.

use super::{
    engine::{LARGEST, threads},
    language, models, sound,
};
use crate::{
    App,
    error::{Result, log, refuse},
    token,
};
use anyhow::anyhow;
use api::speech::Heard;
use host::{Captured, capture, private_folder};
use serde::Deserialize;
use std::{
    fs, mem,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{process::Command, time::sleep};

/// How long a piece is, and how much of it the next one hears again.
const PIECE: usize = 25 * sound::SECOND;
const AGAIN: usize = sound::SECOND;
/// The most words that a second holds.
const SHARED: usize = 20;
/// How the folder of a recording begins. What a core that was killed left of them goes when the next one starts.
pub const FOLDER: &str = "speech-";

#[derive(Deserialize)]
struct Said {
    text: String,
    language: String,
}

/// A folder that is gone once nobody has it.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let folder = mem::take(&mut self.0);
        // On Windows a program that was just ended may hold its file a little longer.
        if models::gone(&folder).is_err() {
            host::task::spawn(async move {
                for wait in [50, 200, 1000, 5000] {
                    sleep(Duration::from_millis(wait)).await;
                    if models::gone(&folder).is_ok() {
                        return;
                    }
                }
                log!("the recording in {} stays until the next start", folder.display());
            });
        }
    }
}

pub async fn hear(
    app: &App,
    program: &Path,
    model: &Path,
    chosen: &str,
    heard: Option<&str>,
    samples: &[u8],
) -> Result<Heard> {
    let mut language = language::for_whistle(chosen, heard)?.map(String::from);
    let folder = Folder(super::shelf(app).0.join(format!("{FOLDER}{}", token::id::<20>(""))));
    private_folder(&folder.0)?;
    let file = folder.0.join("input.wav");
    let (mut text, mut from) = (String::new(), 0);
    loop {
        let to = samples.len().min(from + PIECE);
        fs::write(&file, sound::wav(&samples[from..to]))?;
        let mut command = Command::new(program);
        // Not from the folder of the recording, which could not go before the program did.
        command.current_dir(&app.dir).arg("--model").arg(model).arg("--audio").arg(&file);
        command.args(["--threads", &threads().min(4).to_string()]);
        if let Some(language) = &language {
            command.args(["--audio-language", language]);
        }
        let Captured { status, stdout, .. } = capture(command, &[], super::LIMIT, LARGEST, || {}).await?;
        let status = status.ok_or_else(|| anyhow!("it was still running"))?;
        if !status.success() {
            refuse!(
                { "says": "whistle-status", "status": status.to_string() },
                "Whistle failed ({status}). Install it again in the Voice settings."
            );
        }
        let Ok(said) = serde_json::from_slice::<Said>(&stdout) else {
            refuse!({ "says": "whistle-no-text" }, "Whistle answered something that is no text.");
        };
        text = joined(&text, &said.text);
        language = language.or(language::for_whistle("", Some(&said.language))?.map(String::from));
        if to == samples.len() {
            return Ok(Heard { text, language });
        }
        from = to - AGAIN;
    }
}

/// Two texts of which the second begins with the last words of the first: those are written once. One word alone may
/// have been said twice.
fn joined(before: &str, after: &str) -> String {
    let [left, right] = [before, after].map(|text| text.split_whitespace().collect::<Vec<_>>());
    let plain = |word: &&str| word.chars().filter(|letter| letter.is_alphanumeric()).collect::<String>().to_lowercase();
    let most = SHARED.min(left.len()).min(right.len());
    let same = |count: &usize| left[left.len() - count..].iter().map(plain).eq(right[..*count].iter().map(plain));
    let shared = (2..=most).rev().find(same).unwrap_or(0);
    [&left[..left.len() - shared], &right].concat().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_heard_twice_are_written_once() {
        assert_eq!(joined("", "Bonjour à tous."), "Bonjour à tous.");
        assert_eq!(joined("Je vais au marché ce", "Marché, ce matin"), "Je vais au Marché, ce matin");
        assert_eq!(joined("very", "very good"), "very very good");
    }
}
