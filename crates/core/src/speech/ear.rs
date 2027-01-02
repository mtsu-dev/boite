//! The core's side of `boite speech`, the process that holds a model.

use crate::{
    App,
    error::{Result, log, refuse},
};
use host::{
    Child, Exit, Output, Spec,
    speech::{Answer, Ask, Voice, What, frame},
};
use std::path::Path;
use tokio::sync::{
    mpsc::{self, UnboundedReceiver, UnboundedSender},
    oneshot,
};

/// How much of what it says before it is ready is worth a line of the log.
const MOST: usize = 2000;

struct Asked {
    what: What,
    sound: Vec<u8>,
    answer: Option<oneshot::Sender<Option<String>>>,
}

/// What the process is asked through. The model stays while somebody has one.
#[derive(Clone)]
pub struct Line(UnboundedSender<Asked>);

/// Where the questions arrive, and the answers.
pub struct Desk {
    asked: UnboundedReceiver<Asked>,
    /// The number of the last question.
    last: u64,
    waiting: Vec<(u64, oneshot::Sender<Option<String>>)>,
    /// What has no end of line yet.
    begun: Vec<u8>,
}

pub fn line() -> (Line, Desk) {
    let (asks, asked) = mpsc::unbounded_channel();
    (Line(asks), Desk { asked, last: 0, waiting: vec![], begun: vec![] })
}

/// How the process is started.
pub fn spec(app: &App, voice: Voice, library: &Path, model: &Path, threads: usize) -> Spec {
    let words = ["speech", &library.to_string_lossy(), &model.to_string_lossy(), voice.name(), &threads.to_string()];
    Spec {
        program: app.program.to_string_lossy().into(),
        args: words.map(Into::into).into(),
        cwd: app.dir.to_string_lossy().into(),
        ..Spec::default()
    }
}

/// Waits until the model is there, or says why it never will be.
pub async fn load(child: &mut Child) -> Result<(), String> {
    let mut said = vec![];
    loop {
        match child.next().await {
            // Its first line says that and nothing else.
            Output::Wrote { at, bytes, .. } => {
                child.ack(at + bytes.len() as u64);
                return Ok(());
            }
            Output::Exited(exit) => {
                // Nobody has spoken to it yet: only its files can be in what it says.
                log!("the engine of dictation ended: {}", String::from_utf8_lossy(&said).trim());
                return Err(why(exit).into());
            }
            Output::Lost(why) => return Err(why),
            Output::Errors(bytes) => said.extend(bytes.iter().take(MOST - said.len())),
            Output::Started { .. } => {}
        }
    }
}

/// The engine ends the process by itself over files that it cannot read. Any other end was forced on it, and bringing
/// gigabytes once more would not help.
fn why(Exit { code, signal }: Exit) -> &'static str {
    match (code, signal) {
        (Some(0..=255), None) => "its engine does not take the files; install it again",
        _ => "the machine ended it, often for want of memory; close other programs or take a smaller model",
    }
}

impl Desk {
    /// What is to be written to the process next. `None` when nobody has a line any more.
    pub async fn next(&mut self) -> Option<Vec<u8>> {
        let Asked { what, sound, answer } = self.asked.recv().await?;
        if what == What::Stop {
            self.waiting.clear();
        } else {
            self.last += 1;
        }
        self.waiting.extend(answer.map(|answer| (self.last, answer)));
        frame(&Ask { id: self.last, what }, &sound).await.ok()
    }

    /// Hands its answers out. Says no once it failed: it may have lost what it works with, and the next one gets another.
    pub fn heard(&mut self, bytes: &[u8]) -> bool {
        let mut is_well = true;
        self.begun.extend_from_slice(bytes);
        while let Some(end) = self.begun.iter().position(|byte| *byte == b'\n') {
            let line: Vec<_> = self.begun.drain(..=end).collect();
            let (id, text) = match serde_json::from_slice(&line) {
                Ok(Answer::Heard { id, text }) => (id, Some(text)),
                Ok(Answer::Failed { id }) => (id, None),
                Ok(Answer::Ready) | Err(_) => continue,
            };
            is_well &= text.is_some();
            // One that nobody waits for was given up as it was written.
            for (_, answer) in self.waiting.extract_if(.., |(asked, _)| *asked == id) {
                let _ = answer.send(text.clone());
            }
        }
        is_well
    }
}

impl Line {
    /// Has something listened to. The process gives it up when nobody waits for it any more.
    pub async fn ask(&self, what: What, sound: &[u8]) -> Result<String> {
        let (answer, said) = oneshot::channel();
        let _ = self.0.send(Asked { what, sound: sound.into(), answer: Some(answer) });
        let mut wanted = Wanted(Some(self));
        let said = said.await;
        wanted.0 = None;
        match said {
            Ok(Some(text)) => Ok(text),
            Ok(None) => refuse!(
                { "says": "speech-failed" },
                "The model failed on this recording. If it goes on, install it again in the Voice settings."
            ),
            Err(_) => refuse!(
                { "says": "speech-ended" },
                "The model ended before it was done. Try again, or take a smaller one if memory is short."
            ),
        }
    }

    /// Nothing that was asked is wanted any more.
    pub fn stop(&self) {
        let _ = self.0.send(Asked { what: What::Stop, sound: vec![], answer: None });
    }
}

struct Wanted<'a>(Option<&'a Line>);

impl Drop for Wanted<'_> {
    fn drop(&mut self) {
        if let Some(line) = self.0 {
            line.stop();
        }
    }
}
