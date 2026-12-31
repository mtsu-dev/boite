//! The conversations that were on screen last, as they were: they are read again while the machine is away.

use crate::{
    link::Link,
    store::{Conversation, Message, News, Store},
    vault,
};
use api::{
    Json, ThreadId,
    messages::{self, Head, Part},
    threads::{Shown, Snapshot},
};
use egui::Context;
use serde::Serialize;
use std::{
    io,
    path::{Path, PathBuf},
};

/// Where they are, in the folder of their machine.
pub const FOLDER: &str = "threads";
/// How long after its last change one is written down, and how long while its agent is at work, in seconds.
const SOON: f64 = 1.5;
const WORKS: f64 = 10.0;
/// How much of one is kept, in bytes: the last of it.
const MOST: usize = 400_000;

/// The one on screen as it was written down last, and when it is again.
#[derive(Default)]
pub struct Talked {
    of: Option<(ThreadId, u64)>,
    due: Option<f64>,
}

/// A message as the core says it.
#[derive(Serialize)]
struct Whole<'a> {
    #[serde(flatten)]
    head: &'a Head,
    parts: &'a [Part],
}

fn file(folder: &Path, thread: ThreadId) -> PathBuf {
    folder.join(FOLDER).join(format!("{thread}.json"))
}

/// Nothing when there is none, or none that this build can read.
pub async fn read(folder: &Path, thread: ThreadId) -> Option<Conversation> {
    let text = vault::read(&file(folder, thread)).await.ok()??;
    serde_json::from_slice::<Snapshot>(&text).ok().map(Conversation::from)
}

pub async fn write(folder: &Path, thread: ThreadId, text: Vec<u8>) -> io::Result<()> {
    vault::write(&file(folder, thread), text).await
}

/// Whether this one may be kept: not where a secret was asked for.
pub fn may_stay(snapshot: &Snapshot) -> bool {
    let is_told = |part: &Json<Part>| part.read().is_ok_and(|part| !matches!(part, Part::SecretRequest { .. }));
    let may = |message: messages::Message| message.parts.iter().all(is_told);
    snapshot.shown.messages.iter().all(|message| message.read().is_ok_and(may))
}

/// It is gone, or no more to be kept.
pub fn forget(folder: &Path, thread: ThreadId) {
    vault::forget(&file(folder, thread));
}

/// Its last messages, before which there is more when they are not all of it. Nothing of one that leaves no trace, or
/// where a secret was asked for.
fn snapshot(store: &Store, open: &Conversation) -> Option<Snapshot> {
    let thread =
        store.thread(open.thread).filter(|_| store.thread(store.root(open.thread)).is_some_and(|it| !it.incognito))?;
    let parts = || open.messages.iter().flat_map(|message| &message.parts);
    if parts().any(|part| matches!(part, Part::SecretRequest { .. })) {
        return None;
    }
    let mut room = MOST;
    let said = |message: &Message| serde_json::to_string(&Whole { head: &message.head, parts: &message.parts }).ok();
    let mut last: Vec<_> = open
        .messages
        .iter()
        .rev()
        .map_while(|message| {
            let text = said(message)?;
            // The last one is there, however long.
            let fits = room == MOST || text.len() <= room;
            room = room.saturating_sub(text.len());
            fits.then(|| (message.head.id, Json::trusted(text)))
        })
        .collect();
    last.reverse();
    let before = last.first().map(|(id, _)| *id).filter(|_| last.len() < open.messages.len()).or(open.before);
    let shown = Shown {
        messages_from: None,
        messages_sync: None,
        messages_unchanged: None,
        messages: last.into_iter().map(|(_, message)| message).collect(),
        messages_before: before,
        messages_after: None,
        message_offset: 0,
        turns: open.turns.clone(),
        commands: open.commands.clone(),
        background: Vec::new(),
        background_history: Vec::new(),
        activity: open.doing.activity.clone(),
        suggestion: None,
        memory_events: Vec::new(),
        opened: None,
    };
    Some(Snapshot { thread: thread.clone(), shown })
}

impl Store {
    /// Writes down what is on screen, a while after its last change.
    pub fn talks(&mut self, ctx: &Context, link: &Link, folder: impl FnOnce() -> Option<PathBuf>) {
        // What is only read here says nothing new.
        let Some(open) = self.open.as_ref().filter(|_| vault::TALKS && self.connected) else { return };
        let of = (
            open.thread,
            open.messages.iter().fold(open.turns.len() as u64, |all, message| all.wrapping_add(message.revision)),
        );
        if self.talked.of == Some(of) {
            return;
        }
        let now = ctx.input(|input| input.time);
        let wait = if open.running().is_some() { WORKS } else { SOON };
        let is_other = self.talked.of.is_none_or(|(thread, _)| thread != open.thread);
        let due = self.talked.due.get_or_insert(now + if is_other { SOON } else { wait });
        // Its end is not waited for as long as the rest.
        *due = due.min(now + wait);
        if now < *due {
            return ctx.request_repaint_after_secs((*due - now) as f32);
        }
        let snapshot = snapshot(self, open);
        self.talked = Talked { of: Some(of), due: None };
        let Some(folder) = folder() else { return };
        // What was kept before a secret was asked for goes too.
        let Some(snapshot) = snapshot else { return forget(&folder, of.0) };
        self.ahead.has(snapshot.thread.id, snapshot.thread.updated_at.0);
        link.later(move || async move {
            if let Ok(text) = serde_json::to_vec(&snapshot) {
                // Without it this one is empty while the machine is away, and nothing else.
                let _ = write(&folder, snapshot.thread.id, text).await;
            }
            News::Inside
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, MessageId};
    use serde_json::json;

    fn talk(incognito: bool, texts: &[&str]) -> Store {
        let id = ThreadId::new();
        let thread = json!({
            "id": id, "projectId": null, "title": "Said", "titleSource": "user", "providerId": "echo",
            "accountId": AccountId::new(), "permissionMode": "default", "cwd": "/", "status": "idle", "unread": false,
            "archived": false, "pinned": false, "createdAt": 0, "updatedAt": 0, "incognito": incognito,
        });
        let thread: api::threads::Thread = serde_json::from_value(thread).expect("a conversation");
        let message = |text: &&str| -> messages::Message {
            let turn = api::TurnId::new();
            let head = json!({
                "id": MessageId::new(), "threadId": id, "turnId": turn, "role": "assistant", "state": "complete",
                "createdAt": 0, "parts": [{ "type": "text", "text": text }],
            });
            serde_json::from_value(head).expect("a message")
        };
        let messages = texts.iter().map(message).map(Message::from).collect();
        let open = Conversation::holding(id, messages, Vec::new());
        Store { threads: vec![thread].into(), open: Some(open), ..Store::default() }
    }

    fn texts(open: &Conversation) -> Vec<usize> {
        let long = |part: &Part| if let Part::Text(text) = part { text.text.len() } else { 0 };
        open.messages.iter().flat_map(|message| message.parts.iter().map(long)).collect()
    }

    #[test]
    fn the_last_messages_of_a_conversation_are_read_again_with_where_they_begin() {
        let long = "a".repeat(MOST / 2);
        let store = talk(false, &["First", &long, &long, "Last"]);
        let open = store.open.as_ref().unwrap();
        let kept = snapshot(&store, open).unwrap();
        let text = serde_json::to_vec(&kept).unwrap();
        let read = Conversation::from(serde_json::from_slice::<Snapshot>(&text).unwrap());
        assert_eq!(texts(&read), [long.len(), 4], "the last of it, whole");
        assert_eq!((read.thread, read.before), (open.thread, Some(open.messages[2].head.id)));
    }

    #[test]
    fn one_that_leaves_no_trace_leaves_none_here() {
        let store = talk(true, &["Between us"]);
        assert!(snapshot(&store, store.open.as_ref().unwrap()).is_none());
    }
}
