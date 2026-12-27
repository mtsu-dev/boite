//! Recordings of a tab. An agent stops its own within its turn; what one shows of Google's console is thrown away.

use super::{failed, guard, tabs::Held};
use crate::{
    App,
    error::{Result, refuse},
    server::machine_name,
};
use ::browser::Take;
use api::{
    ThreadId,
    browser::{Action, RECORDING_CHUNK, Reply},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::json;
use std::sync::Arc;

const PIECE: u64 = 512 << 10;

pub async fn run(app: &'static App, thread: ThreadId, held: &Held, action: &Action) -> Result<Reply> {
    let keep = |take: Option<Arc<Take>>| app.browsers.edit(thread, &held.name, |held| held.take = take);
    if let Action::RecordingStart { frame_rate, codec, .. } = action {
        guard::refuse_picture(&held.tab.page().url)?;
        if let Some(take) = &held.take {
            if take.is_withheld() {
                keep(None);
                return withheld();
            }
            if take.is_running() {
                refuse!({ "says": "take-running" }, "a browser recording is already running in this tab");
            }
            refuse!({ "says": "take-kept" }, "download or discard the previous recording first");
        }
        let chrome = app.browsers.chromes.0.lock().get(&held.profile).cloned();
        let Some(chrome) = chrome else { refuse!({ "says": "tab-closed" }, "that browser tab is closed") };
        let (codec, rate, machine) = (codec.unwrap_or_default(), frame_rate.unwrap_or(30), machine_name());
        let take = Take::start(&chrome, &held.tab, codec, rate, &machine, guard::is_console).await.map_err(failed)?;
        app.browsers.edit(thread, &held.name, |held| {
            (held.take, held.stays, held.discarded) = (Some(Arc::new(take)), false, false);
        });
        return Ok(Reply { value: Some(json!({ "ok": true })), ..Reply::default() });
    }
    if held.discarded && !matches!(action, Action::RecordingDiscard { .. }) {
        refuse!(
            "the recording was discarded because the agent's turn ended while it was running: stop it with \
             recording-stop in the turn that started it"
        );
    }
    let wanted = match action {
        Action::RecordingRead { recording_id, .. } | Action::RecordingDiscard { recording_id } => recording_id,
        _ => {
            let Some(take) = &held.take else {
                refuse!({ "says": "take-none" }, "no browser recording has started in this tab")
            };
            let is_secret = guard::is_console(&held.tab.page().url);
            let recording = if is_secret { None } else { take.stop().await.map_err(failed)? };
            if recording.is_none() {
                keep(None);
                return withheld();
            }
            return Ok(Reply { recording, ..Reply::default() });
        }
    };
    let take = held.take.as_ref().and_then(|take| Some((take, take.result().filter(|video| video.id == *wanted)?)));
    let Some((take, video)) = take else { refuse!({ "says": "take-gone" }, "recording not found in this browser tab") };
    let value = if let Action::RecordingRead { offset, max_bytes, .. } = action {
        if *offset > video.bytes {
            refuse!("recording offset is outside the file");
        }
        let base64 = take.read(*offset, max_bytes.unwrap_or(PIECE).min(RECORDING_CHUNK)).await.map_err(failed)?;
        let next = offset + BASE64_STANDARD.decode(&base64).map_or(0, |piece| piece.len() as u64);
        json!({ "base64": base64, "nextOffset": next, "done": next == video.bytes })
    } else {
        keep(None);
        json!({ "ok": true })
    };
    Ok(Reply { value: Some(value), ..Reply::default() })
}

fn withheld() -> Result<Reply> {
    refuse!(
        "the recording was thrown away: its tab showed a Google Cloud console page while it ran, and pictures of the \
         console are off, as they can show an OAuth client secret; record again away from the console, and read the \
         console with browser snapshot"
    )
}

/// Throws away what an agent left running when its turn ended, and lets its tabs sleep soon.
pub fn turn_ends(app: &'static App, thread: ThreadId) {
    for held in app.browsers.all_of(thread) {
        held.tab.is_left();
        if !held.stays && held.take.is_some_and(|take| take.is_running()) {
            app.browsers.edit(thread, &held.name, |held| (held.take, held.discarded) = (None, true));
        }
    }
}
