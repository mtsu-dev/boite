//! A key that a person pastes where they write.
//!
//! Their prompt only has its reference. It is lent when the turn of that prompt starts, as if its agent had asked for
//! it: before that no agent can use it, and one that nobody sends is soon forgotten.

use super::{
    MINUTE, SOON, check_link, held, keep, set_timer,
    uses::{LARGEST as BYTES, Value},
    wrong,
};
use crate::{
    error::{Result, refuse},
    store::{Db, Tx},
};
use api::{
    ProjectId, ThreadId, Time, TurnId,
    projects::Project,
    secrets::{CardId, Lifetime, ProtectParams, Protected, SecretRef},
    threads::Thread,
};

/// What one paste may have, and how many may wait to be sent.
const LARGEST: usize = 64;
const MOST: usize = 256;
/// Its person did not say what it opens.
const NAME: &str = "API_KEY";

pub struct Paste {
    value: Value,
    lifetime: Lifetime,
    pub place: Place,
}

/// Where the reference of a paste is.
pub enum Place {
    /// In what somebody writes, in a conversation or in one that is yet to be made.
    Draft { thread: Option<ThreadId>, project: Option<ProjectId>, since: Time },
    /// In what was sent, which waits for its turn for as long as it takes.
    Sent { thread: ThreadId, turn: TurnId },
}

impl Place {
    pub fn is_in(&self, own: ThreadId) -> bool {
        match self {
            Self::Draft { thread, .. } => *thread == Some(own),
            Self::Sent { thread, .. } => *thread == own,
        }
    }

    pub fn is_for_new_in(&self, own: ProjectId) -> bool {
        matches!(self, Self::Draft { thread: None, project: Some(project), .. } if *project == own)
    }

    pub fn is_sent_for(&self, own: TurnId) -> bool {
        matches!(self, Self::Sent { turn, .. } if *turn == own)
    }

    pub fn until(&self) -> Option<Time> {
        match self {
            Self::Draft { since, .. } => Some(*since + MINUTE * SOON),
            Self::Sent { .. } => None,
        }
    }

    /// Whether this conversation may have it now.
    fn is_for(&self, to: &Thread, now: Time) -> bool {
        let Self::Draft { thread, project, since } = self else { return false };
        // One that was there already is not the one that was yet to be made.
        let is_it = thread.map_or(to.created_at >= *since, |thread| thread == to.id);
        is_it && *project == to.project_id && self.until().is_some_and(|until| until > now)
    }
}

pub fn protect(tx: &mut Tx, asked: ProtectParams) -> Result<Protected> {
    check_link(tx.app, tx.client, "secrets.protect: a value does not travel in plain outside a private network")?;
    let project = match (asked.thread_id, asked.project_id) {
        (Some(thread), _) => {
            let thread = tx.get::<Thread>(thread)?;
            if thread.archived {
                let why = "cannot protect a key in an archived conversation";
                refuse!({ "field": "archived", "expected": false }, "{why}");
            }
            thread.project_id
        }
        (None, Some(project)) => Some(tx.get::<Project>(project)?.id),
        (None, None) => {
            return Err(wrong("projectId", "a thread id or a project id", "expected a thread id or a project id"));
        }
    };
    let mut pastes = tx.app.secrets.pastes.lock();
    if !(1..=LARGEST).contains(&asked.values.len()) || pastes.len() + asked.values.len() > MOST {
        let why = format!("expected 1 to {LARGEST} keys and at most {MOST} pending");
        return Err(wrong("values", "a bounded batch", why));
    }
    let values = asked.values.into_iter().map(Value::new).collect::<Option<Vec<_>>>();
    let Some(values) = values else {
        return Err(wrong("values", "nonempty keys", format!("expected keys of 1 to {BYTES} bytes")));
    };
    let mut refs = vec![];
    for value in values {
        let (r#ref, lifetime) = (SecretRef::new("paste_"), asked.lifetime);
        value.cover(&tx.app.secrets.known, NAME);
        let place = Place::Draft { thread: asked.thread_id, project, since: tx.now };
        pastes.insert(r#ref.clone(), Paste { value, lifetime, place });
        refs.push(r#ref);
    }
    drop(pastes);
    set_timer(tx)?;
    Ok(Protected { refs })
}

/// A prompt goes to this conversation. What was pasted in it goes with it, to be lent when its turn starts.
pub fn send(tx: &mut Tx, thread: &Thread, turn: TurnId, prompt: &str) -> Result<()> {
    let refs = pasted(prompt);
    let mut pastes = tx.app.secrets.pastes.lock();
    for r#ref in &refs {
        let is_ready = pastes.get(r#ref).is_some_and(|paste| paste.place.is_for(thread, tx.now));
        let is_lent = |lent: &super::Lent| lent.about.thread_id == thread.id && !lent.is_over(tx.now);
        if !is_ready && !tx.app.secrets.keys.lock().get(r#ref).is_some_and(is_lent) {
            refuse!(
                { "says": "key-expired", "field": "prompt", "expected": "a live key in this conversation" },
                "This protected key expired or belongs to another conversation. Paste it again here."
            );
        }
    }
    for r#ref in &refs {
        if let Some(paste) = pastes.get_mut(r#ref) {
            paste.place = Place::Sent { thread: thread.id, turn };
        }
    }
    Ok(())
}

/// The turn starts for which these were sent.
pub fn lend(tx: &mut Tx, thread: ThreadId, turn: TurnId) -> Result<()> {
    let sent: Vec<_> = {
        let mut pastes = tx.app.secrets.pastes.lock();
        pastes.extract_if(|_, paste| paste.place.is_sent_for(turn)).collect()
    };
    if sent.is_empty() {
        return Ok(());
    }
    for (r#ref, Paste { value, lifetime, .. }) in sent {
        keep(tx, turn, held(r#ref, CardId::new(), thread, NAME, lifetime, tx.now), value);
    }
    set_timer(tx)
}

/// Forgets those that nobody sent in time. What waits in a queue was sent: it is kept for as long as it does.
pub fn review(tx: &Tx) -> Result<()> {
    let (now, mut pastes) = (tx.now, tx.app.secrets.pastes.lock());
    for (r#ref, paste) in pastes.iter_mut() {
        if let Place::Draft { since, .. } = &mut paste.place
            && *since + MINUTE * SOON <= now
            && is_queued(tx, r#ref)?
        {
            *since = now;
        }
    }
    pastes.retain(|_, paste| paste.place.until().is_none_or(|until| until > now));
    Ok(())
}

/// Whether a prompt that waits to leave names it.
fn is_queued(db: &Db, r#ref: &SecretRef) -> Result<bool> {
    let queued = "SELECT count(*) FROM drafts, json_each(drafts.data, '$.value.input.queued') AS item
        WHERE instr(item.value ->> 'text', ?1)";
    Ok(db.one::<u32>(queued, [r#ref.to_string()])?.is_some_and(|count| count > 0))
}

pub fn forget(tx: &Tx, which: impl Fn(&Place) -> bool) {
    tx.app.secrets.pastes.lock().retain(|_, paste| !which(&paste.place));
}

/// The references of pastes in a text, each whole: the start of a longer word is none.
fn pasted(text: &str) -> Vec<SecretRef> {
    const START: &str = "secret:sec_paste_";
    let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || b"_-".contains(byte);
    let whole = |(at, _)| {
        let length = START.len() + text.as_bytes()[at + START.len()..].iter().take_while(|byte| is_word(byte)).count();
        (length == START.len() + 20).then(|| text[at..at + length].parse().ok()).flatten()
    };
    text.match_indices(START).filter_map(whole).collect()
}

#[cfg(test)]
mod tests {
    use super::{is_queued, pasted};
    use crate::store::Db;

    #[test]
    fn a_key_waits_with_the_prompt_that_waits() {
        let (db, own) = (Db::empty(), "secret:sec_paste_0123456789abcdefghjk");
        let record = |text: &str, queued: &str| {
            let input = serde_json::json!({ "text": text, "queued": [{ "text": "one" }, { "text": queued }] });
            serde_json::json!({ "value": { "input": input } }).to_string()
        };
        for (text, queued, waits) in [("", format!("Use {own}."), true), (own, "two".to_string(), false)] {
            let row = "INSERT OR REPLACE INTO drafts VALUES ('a', ?1) RETURNING rowid";
            db.one::<i64>(row, [record(text, &queued)]).unwrap();
            assert_eq!(is_queued(&db, &own.parse().unwrap()).unwrap(), waits, "{queued}");
        }
        db.one::<i64>("UPDATE drafts SET data = '{\"value\":null}' RETURNING rowid", []).unwrap();
        assert!(!is_queued(&db, &own.parse().unwrap()).unwrap());
    }

    #[test]
    fn a_reference_is_found_whole() {
        let one = "secret:sec_paste_0123456789abcdefghjk";
        for (text, found) in [
            (format!("Use {one}, and {one}."), 2),
            (format!("({one})\n"), 1),
            (format!("{one}é"), 1),
            (format!("{one}m"), 0),
            (format!("{one}-"), 0),
            ("secret:sec_paste_0123 secret:sec_0123456789abcdefghjk".into(), 0),
        ] {
            let refs = pasted(&text);
            assert!(refs.len() == found && refs.iter().all(|found| found.to_string() == one), "{text}: {refs:?}");
        }
    }
}
