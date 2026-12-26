//! Somebody dictates: one recording in, its text out.

use super::{Kept, LIMIT, LONGEST_TEXT, cloud, language, sound, status};
use crate::{
    App,
    error::{Error, Result, refuse},
    hub::ClientId,
    router::Ctx,
};
use api::{
    DONE, Done,
    speech::{CancelParams, Engine, Heard, KeyState, Status, TranscribeParams},
};
use serde_json::json;
use std::sync::Arc;
use tokio::{sync::Notify, time::timeout};

pub struct Asked {
    client: ClientId,
    id: String,
    pub stop: Arc<Notify>,
}

pub async fn transcribe(Ctx { app, client, .. }: Ctx, asked: TranscribeParams) -> Result<Heard> {
    let is_word = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase());
    if asked.language.as_ref().is_some_and(|name| name.len() > 24 || !name.split(' ').all(is_word)) {
        return Err(Error::Invalid("speech.language must be what a preview answered, in small letters".into()));
    }
    if asked.app_language.as_ref().is_some_and(|code| !language::is_code(code)) {
        return Err(Error::Invalid("speech.appLanguage must be a two-letter language code such as fr".into()));
    }
    let status = check(app, &asked.request_id, &asked.revision)?;
    let sound = sound::read(&asked.audio, false)?;
    let turn = Turn::take(app, client, asked.request_id.clone(), status.engine)?;
    let kept = app.speech.kept.lock().clone();
    let work = async {
        match kept.file.config.engine {
            Engine::Local => app.speech.slot.hear(app, &kept.file.config, &asked, &sound).await,
            Engine::Api => services(app, &kept, &sound).await,
        }
    };
    let heard = turn.within(work).await?;
    if heard.text.len() > LONGEST_TEXT {
        refuse!({ "says": "speech-no-text" }, "What came back is no text of a dictation.");
    }
    // It comes a sentence a line, and reads as one.
    let text: Vec<_> = heard.text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    Ok(Heard { text: text.join(" "), ..heard })
}

/// Refuses who asks under no name, before there is anything to ask, or after the choice changed.
pub fn check(app: &App, id: &str, revision: &str) -> Result<Status> {
    if !(1..=64).contains(&id.len()) || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
        return Err(Error::Invalid("speech.requestId must be 1 to 64 letters, digits or hyphens".into()));
    }
    let status = status(app);
    if !status.ready {
        refuse!(
            { "says": "speech-unready" },
            "Dictation is not ready: configure the selected engine in the Voice settings first."
        );
    }
    if revision != status.revision {
        refuse!({ "says": "speech-settings" }, "The Voice settings changed during the recording. Record it again.");
    }
    Ok(status)
}

/// Asks the services one after the other. The last one says why there is no text.
async fn services(app: &App, kept: &Kept, sound: &[u8]) -> Result<Heard> {
    let mut why = Error::Because(
        "No service has a key that works. See the Voice settings.".into(),
        json!({ "says": "speech-key" }),
    );
    for service in kept.services() {
        let key = kept.file.key(service);
        match cloud::hear(service, key, &kept.file.config.language, sound).await {
            Ok(text) => {
                app.speech.judge(service, key, KeyState::Working);
                return Ok(Heard { text, language: None });
            }
            Err(trouble) => {
                if trouble.is_key {
                    app.speech.judge(service, key, KeyState::Rejected);
                }
                why = trouble.why;
            }
        }
    }
    Err(why)
}

pub async fn cancel(Ctx { app, client, .. }: Ctx, CancelParams { request_id }: CancelParams) -> Result<Done> {
    let asked = app.speech.asked.lock();
    asked.iter().filter(|one| one.client == client && one.id == request_id).for_each(|one| one.stop.notify_one());
    Ok(DONE)
}

/// The place of somebody who waits for a text. It is free again once dropped.
pub struct Turn {
    app: &'static App,
    pub client: ClientId,
    pub stop: Arc<Notify>,
}

impl Turn {
    /// One for each connection. This machine listens to one at a time, a service to two.
    pub fn take(app: &'static App, client: ClientId, id: String, engine: Engine) -> Result<Self> {
        let mut asked = app.speech.asked.lock();
        let room = if engine == Engine::Local { 1 } else { 2 };
        if asked.len() >= room || asked.iter().any(|one| one.client == client) {
            refuse!(
                { "says": "speech-writing" },
                "There is another transcription being written. Try again in a moment."
            );
        }
        let stop = Arc::new(Notify::new());
        asked.push(Asked { client, id, stop: stop.clone() });
        Ok(Self { app, client, stop })
    }

    /// Does something for them until it is done, unless they go, change their mind or wait too long.
    pub async fn within<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        let gone = self.app.hub.lock().departure(self.client);
        tokio::select! {
            done = timeout(LIMIT, work) => match done {
                Ok(done) => done,
                Err(_) => refuse!(
                    { "says": "speech-late", "minutes": LIMIT.as_secs() / 60 },
                    "The text took more than {} minutes and was given up.",
                    LIMIT.as_secs() / 60
                ),
            },
            () = self.stop.notified() => refuse!({ "says": "speech-cancelled" }, "The dictation was cancelled."),
            () = gone => refuse!({ "says": "speech-cancelled" }, "The dictation was cancelled."),
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.app.speech.asked.lock().retain(|one| !Arc::ptr_eq(&one.stop, &self.stop));
    }
}
