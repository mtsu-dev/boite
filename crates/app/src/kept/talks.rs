//! The conversations that were on screen last, as they were: they are read again while the machine is away.

use super::ahead::{self, Came};
use crate::{
    link::Link,
    store::{Change, Conversation, Message, News, Store},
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
    folder.join(format!("{thread}.json"))
}

async fn one(folder: &Path, thread: ThreadId) -> Option<Snapshot> {
    serde_json::from_slice(&vault::read(&file(folder, thread)).await.ok()??).ok()
}

/// Nothing when there is none, or none that this build can read.
pub async fn read(folder: &Path, thread: ThreadId) -> Option<Conversation> {
    let opened = one(&folder.join(FOLDER), thread).await;
    let came = if vault::AHEAD { one(&folder.join(ahead::FOLDER), thread).await } else { None };
    match (opened, came) {
        (Some(opened), Some(came)) => Some(joined(opened, came)),
        (opened, came) => opened.or(came),
    }
    .map(Conversation::from)
}

/// What a person read there, with what came since.
fn joined(opened: Snapshot, mut came: Snapshot) -> Snapshot {
    if opened.thread.updated_at >= came.thread.updated_at {
        return opened;
    }
    let id = |message: &Json<messages::Message>| message.read().ok().map(|message| message.head.id);
    let first = came.shown.messages.first().and_then(id);
    // Without the first of these there, something is missing between the two.
    if let Some(at) = first.and_then(|first| opened.shown.messages.iter().position(|one| id(one) == Some(first))) {
        let older: Vec<_> = opened.shown.messages.into_iter().take(at).collect();
        let of: Vec<_> = older.iter().filter_map(|one| Some(one.read().ok()?.head.turn_id)).collect();
        came.shown.messages.splice(..0, older);
        came.shown.messages_before = opened.shown.messages_before;
        let turns = &mut came.shown.turns;
        // One that is of none of these was taken back since.
        let is_before = |one: &api::turns::Turn| of.contains(&one.id) && turns.iter().all(|turn| turn.id != one.id);
        let before: Vec<_> = opened.shown.turns.into_iter().filter(is_before).collect();
        turns.splice(..0, before);
    }
    came
}

/// Writes one down in this folder of its machine.
pub async fn write(folder: &Path, snapshot: &Snapshot) -> io::Result<()> {
    vault::write(&file(folder, snapshot.thread.id), serde_json::to_vec(snapshot)?).await
}

/// Whether this one may be kept: not where a secret was asked for. Nothing where that cannot be told.
pub fn may_stay(snapshot: &Snapshot) -> Option<bool> {
    let mut is_told = true;
    for message in &snapshot.shown.messages {
        let Ok(message) = message.read() else {
            is_told = false;
            continue;
        };
        for part in &message.parts {
            match part.read() {
                Ok(Part::SecretRequest { .. }) => return Some(false),
                Ok(_) => {}
                Err(_) => is_told = false,
            }
        }
    }
    is_told.then_some(true)
}

/// It is gone, or no more to be kept.
pub fn forget(folder: &Path, thread: ThreadId) {
    vault::forget(&file(&folder.join(FOLDER), thread));
    if vault::AHEAD {
        vault::forget(&file(&folder.join(ahead::FOLDER), thread));
    }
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
        let Some(open) = self.open.as_ref().filter(|open| vault::TALKS && self.connected && !open.stood) else {
            return;
        };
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
        let Some(snapshot) = snapshot else {
            self.ahead.lost(of.0);
            return forget(&folder, of.0);
        };
        link.later(move || async move {
            let (thread, at) = (snapshot.thread.id, snapshot.thread.updated_at.0);
            // Without it this one is empty while the machine is away, and nothing else.
            match write(&folder.join(FOLDER), &snapshot).await {
                Ok(()) => Change::Ahead(Came::Opened(thread, at)).into(),
                Err(_) => News::Inside,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, MessageId, Time};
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
    fn what_was_read_stays_before_what_came_since() {
        let store = talk(false, &["1", "22", "333"]);
        let opened = || snapshot(&store, store.open.as_ref().unwrap()).unwrap();
        let (had, mut came) = (opened(), opened());
        came.shown.messages.drain(..2);
        came.shown.messages_before = Some(MessageId::new());
        let lengths = |came: &Snapshot| texts(&Conversation::from(joined(had.clone(), came.clone())));
        assert_eq!(lengths(&came), [1, 2, 3], "nothing came since");
        came.thread.updated_at = Time(1);
        let more = talk(false, &["4444"]);
        came.shown.messages.extend(snapshot(&more, more.open.as_ref().unwrap()).unwrap().shown.messages);
        assert_eq!(lengths(&came), [1, 2, 3, 4]);
        assert_eq!(joined(had.clone(), came.clone()).shown.messages_before, None, "it is there from its beginning");
        came.shown.messages.remove(0);
        assert_eq!(lengths(&came), [4], "what is between the two is not known");
    }

    #[test]
    fn one_that_leaves_no_trace_leaves_none_here() {
        let store = talk(true, &["Between us"]);
        assert!(snapshot(&store, store.open.as_ref().unwrap()).is_none());
    }
}
