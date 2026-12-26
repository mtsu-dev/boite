//! A recording that is written down while it is made. Its pieces come in order, over the connection it began on, and
//! hold the one place there is for a dictation until the last of them.

use super::{
    engine::{Program, Use, Way},
    shelf, sound, turn,
    turn::Turn,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    router::Ctx,
};
use api::{
    DONE, Done,
    speech::{ChunkParams, Engine, StreamParams, Written},
};
use host::speech::What;
use tokio::{sync::oneshot, time::sleep};

/// How long a piece is at most, and all of them.
const PIECE: usize = 2 * sound::SECOND;
const WHOLE: usize = 120 * sound::SECOND;
const LONGEST_TEXT: usize = 32_000;

/// The one that is going on.
pub struct Live {
    id: String,
    turn: Turn,
    model: Use,
    /// The number of the next piece, and how much came before it.
    next: i64,
    far: usize,
    /// A piece is being listened to.
    is_busy: bool,
    /// Whoever watches over it learns of its end by this.
    _watched: oneshot::Sender<()>,
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Way::Line(line) = &self.model.way {
            line.stop();
        }
    }
}

/// Refuses what no stream can do now.
fn check(app: &App, id: &str, revision: &str) -> Result<()> {
    if !turn::check(app, id, revision)?.models.streaming {
        refuse!({ "says": "speech-nemotron" }, "Select and install Nemotron Streaming in the Voice settings first.");
    }
    Ok(())
}

pub async fn start(ctx: Ctx, StreamParams { request_id: id, revision }: StreamParams) -> Result<Done> {
    let Ctx { app, client, .. } = ctx;
    check(app, &id, &revision)?;
    let turn = Turn::take(app, client, id.clone(), Engine::Local)?;
    let config = app.speech.kept.lock().file.config.clone();
    let Some(program) = Program::of(&shelf(app), &config) else {
        refuse!({ "says": "speech-model-gone" }, "The model is gone. See the Voice settings.")
    };
    let begins = async {
        let model = host::task::spawn(app.speech.slot.take(app, program)).await??;
        if let Way::Line(line) = &model.way {
            line.ask(What::Begin { language: config.language }, &[]).await?;
        }
        Ok(model)
    };
    let model = turn.within(begins).await?;
    let (watched, watches) = oneshot::channel();
    let (stop, gone) = (turn.stop.clone(), app.hub.lock().departure(client));
    *app.speech.live.lock() =
        Some(Live { id: id.clone(), turn, model, next: 0, far: 0, is_busy: false, _watched: watched });
    host::task::spawn(async move {
        tokio::select! {
            _ = watches => return,
            () = stop.notified() => {}
            () = gone => {}
            () = sleep(super::LIMIT) => {}
        }
        app.speech.live.lock().take_if(|live| live.turn.client == client && live.id == id);
    });
    Ok(DONE)
}

/// Takes the next piece, or the last, and gives the text there is.
pub async fn more(ctx: Ctx, asked: ChunkParams, is_last: bool) -> Result<Written> {
    let Ctx { app, client, .. } = ctx;
    check(app, &asked.request_id, &asked.revision)?;
    let is_it = |live: &&mut Live| live.id == asked.request_id && live.turn.client == client;
    let (line, sound, far) = {
        let mut live = app.speech.live.lock();
        let Some(live) = live.as_mut().filter(is_it) else {
            refuse!("There is no active stream with this requestId on this connection.");
        };
        if asked.sequence != live.next {
            let why = format!("speech.sequence must be {} for the next audio chunk", live.next);
            return Err(Error::Invalid(why));
        }
        if live.is_busy {
            refuse!("Wait for the previous audio chunk to finish.");
        }
        let sound = piece(asked.audio.as_deref(), is_last)?;
        let far = live.far + sound.len();
        if far > WHOLE {
            return Err(Error::Invalid("speech.audio of a stream must be at most 120 seconds in total".into()));
        }
        let Way::Line(line) = &live.model.way else { refuse!("This model writes no recording while it is made.") };
        let line = line.clone();
        live.is_busy = true;
        (line, sound, far)
    };
    // What goes wrong from here on ends it: nobody knows how much of the piece was heard.
    let text = line.ask(if is_last { What::End } else { What::More }, &sound).await;
    let mut kept = app.speech.live.lock();
    let Some(live) = kept.as_mut().filter(is_it) else {
        refuse!({ "says": "speech-cancelled" }, "The dictation was cancelled.")
    };
    (live.next, live.far, live.is_busy) = (live.next + 1, far, false);
    if is_last || text.as_ref().map_or(true, |text| text.len() > LONGEST_TEXT) {
        kept.take();
    }
    Ok(Written { text: text?.trim().into() })
}

/// The sound of a piece. The last one may have none, or all that is left.
fn piece(audio: Option<&str>, is_last: bool) -> Result<Vec<u8>> {
    let sound = match audio {
        Some(audio) => sound::samples(&sound::read(audio, true)?).to_vec(),
        None if is_last => vec![],
        None => return Err(Error::Invalid("speech.audio is required for an audio chunk".into())),
    };
    if sound.len() > PIECE && !is_last {
        return Err(Error::Invalid("speech.audio of a chunk must be at most two seconds".into()));
    }
    Ok(sound)
}
