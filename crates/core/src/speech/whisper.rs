//! whisper.cpp: `whisper-server`, which keeps its model, or `whisper-cli`, which reads it again for each recording.
//! Neither gets a file: the sound goes to them in memory.

use super::{
    engine::{LARGEST, threads},
    language::for_whisper,
    sound::{form, length},
};
use crate::{
    App,
    error::{Error, Result, refuse},
    token, web, words,
};
use anyhow::anyhow;
use api::speech::{Config, Heard, TranscribeParams};
use host::{Captured, Child, Output, Spec, capture};
use hyper::{Request, StatusCode, header::CONTENT_TYPE};
use serde::Deserialize;
use serde_json::json;
use std::{
    net::{Ipv4Addr, TcpListener},
    path::Path,
    time::Duration,
};
use tokio::{process::Command, time::sleep};

/// How much of its half minute the model looks at for a preview, in fiftieths of a second: twice as fast for a little
/// less care.
fn context(asked: &TranscribeParams, sound: &[u8]) -> Option<String> {
    asked.preview.then(|| (length(sound) + 64).min(1500).to_string())
}

/// How a server is started, and its address.
pub fn spec(app: &App, path: &Path, model: &Path) -> Result<(Spec, String)> {
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
    // It answers every page of a browser, and one of its words changes the model: no page knows this name.
    let page = format!("/{}", token::id::<24>(""));
    let (listens, model, threads) = (port.to_string(), model.to_string_lossy(), threads().to_string());
    let args = ["-m", &model, "-t", &threads, "-ng", "-nt", "--host", "127.0.0.1", "--port", &listens];
    let spec = Spec {
        program: path.to_string_lossy().into(),
        args: args.into_iter().chain(["--request-path", &page]).map(Into::into).collect(),
        cwd: app.dir.to_string_lossy().into(),
        ..Spec::default()
    };
    Ok((spec, format!("http://127.0.0.1:{port}{page}")))
}

/// Waits until a server has read its model, or says why it ended before.
pub async fn load(child: &mut Child, address: &str) -> Result<(), String> {
    let mut complaint = String::new();
    loop {
        tokio::select! {
            output = child.next() => match output {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => child.ack(at + bytes.len() as u64),
                Output::Errors(bytes) => {
                    let text = String::from_utf8_lossy(&bytes).to_lowercase();
                    let is_one = |line: &&str| ["error", "failed", "couldn't"].iter().any(|word| line.contains(word));
                    if let Some(line) = text.lines().rfind(is_one) {
                        complaint = words::start(line.trim().trim_end_matches('.'), 300);
                    }
                }
                Output::Exited(_) if complaint.is_empty() => return Err("it ended at once".into()),
                Output::Exited(_) => return Err(complaint),
                Output::Lost(error) => return Err(error),
            },
            // It opens its port once it is ready. It says so too, but its words stay in a buffer of its own. Another
            // program that took the port meanwhile does not know the page.
            () = sleep(Duration::from_millis(50)) => {
                let asks = Request::get(format!("{address}/health")).body(Vec::new()).map_err(|error| error.to_string())?;
                let answer = web::member(asks, Duration::from_secs(2), LARGEST).await;
                if answer.is_ok_and(|answer| answer.status() == StatusCode::OK) {
                    return Ok(());
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct Said {
    text: String,
    #[serde(default)]
    language: Option<String>,
}

/// Has a server listen. It gives up by itself once nobody waits any more.
pub async fn ask(address: &str, config: &Config, asked: &TranscribeParams, sound: &[u8]) -> Result<Heard> {
    let context = context(asked, sound);
    let mut fields = vec![
        ("response_format", "verbose_json"),
        ("no_timestamps", "true"),
        // Only how sure it is of the language: that takes as long as the rest.
        ("no_language_probabilities", "true"),
        ("language", for_whisper(&config.language, asked.language.as_deref())),
    ];
    fields.extend(context.as_deref().map(|context| ("audio_ctx", context)));
    let (kind, body) = form(&fields, sound);
    let request = Request::post(format!("{address}/inference")).header(CONTENT_TYPE, kind).body(body);
    let answer = web::member(request.map_err(anyhow::Error::from)?, super::LIMIT, LARGEST).await;
    let answer = answer.map_err(|_| {
        Error::Because("whisper-server ended before it was done. Try again.".into(), json!({ "says": "voice-ended" }))
    })?;
    match serde_json::from_slice::<Said>(answer.body()) {
        Ok(Said { text, language }) if answer.status() == StatusCode::OK => Ok(Heard { text, language }),
        _ => {
            refuse!(
                { "says": "voice-mute", "status": answer.status().to_string() },
                "whisper-server answered {} and no text. See its model in the Voice settings.",
                answer.status()
            )
        }
    }
}

/// Runs a program for one recording.
pub async fn once(
    app: &App,
    path: &Path,
    model: &Path,
    config: &Config,
    asked: &TranscribeParams,
    sound: &[u8],
) -> Result<Heard> {
    let mut command = Command::new(path);
    command.current_dir(&app.dir).arg("-m").arg(model);
    command.args([
        "-f",
        "-",
        "-t",
        &threads().to_string(),
        "-l",
        for_whisper(&config.language, asked.language.as_deref()),
        "-ng",
        "-nt",
    ]);
    if let Some(context) = context(asked, sound) {
        command.args(["-ac", &context]);
    }
    let Captured { status, stdout, stderr, .. } = capture(command, sound, super::LIMIT, LARGEST, || {}).await?;
    let status = status.ok_or_else(|| anyhow!("it was still running"))?;
    if !status.success() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        refuse!(
            { "says": "speech-status", "name": name, "status": status.to_string() },
            "{name} failed ({status}). See it and its model in the Voice settings."
        );
    }
    let said = String::from_utf8_lossy(&stderr);
    let language = said.split_once("auto-detected language: ").and_then(|(_, rest)| rest.split(' ').next());
    Ok(Heard { text: String::from_utf8_lossy(&stdout).into(), language: language.map(Into::into) })
}
