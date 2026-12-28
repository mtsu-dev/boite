//! What the core said of the contacts, and of the conversation with one of them that is on screen.

use super::shares::{Said, Shares};
use crate::{facts::Mark, store::News};
use api::{
    ProjectId, Time,
    contacts::{
        Chat, Contact, Direction, History, HistoryParams, Message, Page, Relation, State, Status, TopicHistory,
        TopicPage, TopicParams,
    },
    letters::{LetterStatus, Origin},
    shared::{Scope, ThreadRef},
};
use std::collections::BTreeSet;

/// A person, and the conversation of agents that shows in the place of what the two write to each other.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Key {
    pub core: String,
    pub topic: Option<String>,
}

#[derive(Default)]
pub struct People {
    /// Nothing until the core said it, or with contacts off.
    pub state: Option<State>,
    /// Why there is none.
    pub refused: Option<String>,
    /// When what is known was asked for.
    heard: Option<Mark>,
    pub talk: Option<Talk>,
    /// The projects that belong together with one of a contact.
    pub shares: Shares,
    /// How many times the core came: what was asked of it before then has no answer.
    pub came: u64,
    /// They were asked for since then.
    pub asked: bool,
    /// They stand beside the conversations, as the window keeps it.
    pub beside: bool,
}

/// What was written with one of them, the last at the end.
#[derive(Clone, Debug, Default)]
pub struct Talk {
    pub of: Key,
    pub rows: Vec<Row>,
    /// There is more before the first one.
    pub more: bool,
    pub ready: bool,
    pub refused: Option<String>,
    /// How many times it was read: what is new of it is said to be read once.
    pub read: u64,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub seq: i64,
    /// What the core calls it, which takes back one that did not leave.
    pub id: String,
    pub mine: bool,
    /// The person of its side wrote it, and not the agent of a conversation.
    pub by_person: bool,
    pub chat: Option<Chat>,
    pub text: String,
    pub at: Time,
    pub stands: Stands,
    pub is_full: bool,
}

/// How far one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    Pending,
    Sending,
    Queued,
    Received,
    Delivered,
    Rejected,
    Cancelled,
    Expired,
    Uncertain,
}

pub enum Heard {
    /// All of them, and when they were asked for.
    State(Mark, Result<Box<State>, String>),
    /// A page of a conversation, and which one was asked for.
    Rows(Key, Which, Result<Rows, String>),
    /// Something of all that changed.
    Changed,
    Shares(Box<Said>),
}

impl Heard {
    pub fn shares(changed: api::shared::Changed) -> Self {
        Self::Shares(Box::new(Said::Changed(changed.scope, changed.kinds)))
    }
}

/// What the person wants of the page.
#[derive(Clone, Debug)]
pub enum Wish {
    /// To meet one of them, or to be where one is added.
    Go(Option<String>),
    /// To read a conversation with one, or none any more.
    Opens(Option<Key>),
    /// What was written before the first message that shows.
    Before,
    /// Everything, once more.
    Again,
    /// To have them beside the conversations, or there no more.
    Beside,
    /// To see what one of them asks, which a notice told of.
    Review(String, String),
    /// To be told no more of something that waits.
    Told(String),
    /// To see what is shared in a project of the list, or not any more.
    Lists(ProjectId, bool),
    /// The projects of which the page of a contact shows it.
    Page(BTreeSet<ProjectId>),
    /// To have one open over the window, or none any more.
    Looks(Option<Scope>),
    /// To read a conversation of the one that is open, and what came before what shows of it.
    Reads(Option<ThreadRef>, bool),
    /// To see what the other side did after this, or last.
    Turns(String, Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Last,
    /// Before the first one that shows.
    Before,
    /// Since the last one that shows, with how the others stand now.
    Since,
}

pub struct Rows {
    rows: Vec<Row>,
    more: bool,
    fates: Vec<(i64, Stands, bool)>,
}

impl From<Status> for Stands {
    fn from(status: Status) -> Self {
        match status {
            Status::Pending => Self::Pending,
            Status::Sending => Self::Sending,
            Status::Delivered => Self::Delivered,
            Status::Rejected => Self::Rejected,
            Status::Cancelled => Self::Cancelled,
        }
    }
}

impl From<LetterStatus> for Stands {
    fn from(status: LetterStatus) -> Self {
        match status {
            LetterStatus::Queued => Self::Queued,
            LetterStatus::Received => Self::Received,
            LetterStatus::Delivered => Self::Delivered,
            LetterStatus::Uncertain => Self::Uncertain,
            LetterStatus::Expired => Self::Expired,
            LetterStatus::Rejected => Self::Rejected,
        }
    }
}

impl From<Message> for Row {
    fn from(message: Message) -> Self {
        Self {
            seq: message.seq,
            id: message.id,
            mine: message.direction == Direction::Out,
            by_person: true,
            chat: message.chat,
            text: message.text,
            at: message.at,
            stands: message.status.into(),
            is_full: message.inbox_full,
        }
    }
}

impl From<Page> for Rows {
    fn from(page: Page) -> Self {
        let fates = page.updates.unwrap_or_default();
        let fates = fates.into_iter().map(|fate| (fate.seq, fate.status.into(), fate.inbox_full)).collect();
        Self { rows: page.messages.into_iter().map(Row::from).collect(), more: page.more, fates }
    }
}

impl Rows {
    /// The letters of two conversations, seen from this side.
    fn of(page: TopicPage, core: &str) -> Self {
        let row = |api::contacts::TopicLetter { seq, letter }| Row {
            seq,
            id: letter.id,
            mine: letter.from.core_id != core,
            by_person: letter.origin == Origin::ContactHuman,
            chat: None,
            text: letter.text,
            at: letter.created_at,
            stands: letter.status.into(),
            is_full: false,
        };
        Self { rows: page.messages.into_iter().map(row).collect(), more: page.more, fates: Vec::new() }
    }
}

impl Row {
    /// Whether the core can still say something else of it.
    fn is_open(&self) -> bool {
        use Stands::{Pending, Queued, Received, Sending, Uncertain};
        self.mine && matches!(self.stands, Pending | Sending | Queued | Received | Uncertain)
    }
}

impl People {
    pub fn contact(&self, core: &str) -> Option<&Contact> {
        self.state.as_ref()?.contacts.iter().find(|contact| contact.core_id == core)
    }

    pub fn relation(&self, id: &str) -> Option<&Relation> {
        self.state.as_ref()?.relations.iter().find(|relation| relation.id == id)
    }

    /// The core is another one, or was away: what it said is asked again.
    pub fn forget(&mut self) {
        *self = Self { came: self.came + 1, ..Self::default() };
    }

    pub fn hear(&mut self, heard: Heard) {
        match heard {
            // An older answer that lands after a newer one would put back what changed since.
            Heard::State(asked, _) if self.heard.is_some_and(|last| asked < last) => {}
            Heard::State(asked, Ok(state)) => {
                self.heard = Some(asked);
                (self.state, self.refused) = (Some(*state), None);
                let gone = self.talk.as_ref().is_some_and(|talk| self.contact(&talk.of.core).is_none());
                self.talk.take_if(|_| gone);
            }
            Heard::State(asked, Err(reason)) => (self.heard, self.refused) = (Some(asked), Some(reason)),
            Heard::Rows(of, which, rows) => {
                if let Some(talk) = self.talk.as_mut().filter(|talk| talk.of == of) {
                    talk.hear(which, rows);
                }
            }
            Heard::Changed | Heard::Shares(_) => {}
        }
    }

    /// Has another conversation be the one that is read, which is not there yet.
    pub fn opens(&mut self, of: Option<Key>) {
        self.talk = of.map(|of| Talk { of, ..Talk::default() });
    }

    /// Asks for a page of the conversation that is open.
    pub fn read(&self, which: Which, link: &crate::link::Link) -> Option<()> {
        let talk = self.talk.as_ref()?;
        let of = talk.of.clone();
        // Nothing was read yet: there is no last one.
        let which = if talk.ready || which == Which::Before { which } else { Which::Last };
        let first = talk.rows.first().map(|row| row.seq).filter(|_| which == Which::Before);
        let Some(topic) = &of.topic else {
            let since = (which == Which::Since).then(|| talk.rows.last().map_or(0, |row| row.seq));
            let open = talk.rows.iter().rev().filter(|row| row.is_open()).take(api::contacts::PENDING);
            let pending = since.map(|_| open.map(|row| row.seq).collect());
            let params = HistoryParams { core_id: of.core.clone(), before: first, after: since, pending };
            link.try_ask::<History>(params, move |page| {
                News::People(Heard::Rows(of, which, page.map(Rows::from).map_err(|problem| problem.message)))
            });
            return Some(());
        };
        let relation = self.relation(topic)?;
        let params = TopicParams {
            thread_id: relation.local.thread_id.clone(),
            core_id: of.core.clone(),
            remote_thread_id: relation.remote.thread_id.clone(),
            before: first,
        };
        link.try_ask::<TopicHistory>(params, move |page| {
            let page = page.map(|page| Rows::of(page, &of.core)).map_err(|problem| problem.message);
            News::People(Heard::Rows(of, which, page))
        });
        Some(())
    }

    /// Whether what came last has more after it: a page is as long as it can be.
    pub fn goes_on(heard: &Heard) -> bool {
        matches!(heard, Heard::Rows(Key { topic: None, .. }, Which::Since, Ok(rows)) if rows.more && !rows.rows.is_empty())
    }
}

impl Talk {
    fn hear(&mut self, which: Which, rows: Result<Rows, String>) {
        let rows = match rows {
            Ok(rows) => rows,
            Err(reason) => return self.refused = Some(reason),
        };
        (self.refused, self.ready) = (None, true);
        self.read += 1;
        if which == Which::Before {
            let first = self.rows.first().map_or(i64::MAX, |row| row.seq);
            self.more = rows.more;
            let before = rows.rows.into_iter().filter(|row| row.seq < first);
            self.rows = before.chain(std::mem::take(&mut self.rows)).collect();
            return;
        }
        for (seq, stands, is_full) in rows.fates {
            if let Some(row) = self.rows.iter_mut().find(|row| row.seq == seq) {
                (row.stands, row.is_full) = (stands, is_full);
            }
        }
        let begins = rows.rows.first().map(|row| row.seq);
        if which == Which::Last || self.of.topic.is_some() {
            // What is older stays when it reaches the page that came, and is asked for again otherwise.
            let kept = begins.and_then(|begins| self.rows.iter().position(|row| row.seq == begins)).unwrap_or_default();
            self.rows.truncate(kept);
            if kept == 0 {
                self.more = rows.more;
            }
        }
        let last = self.rows.last().map_or(i64::MIN, |row| row.seq);
        self.rows.extend(rows.rows.into_iter().filter(|row| row.seq > last));
    }
}

#[test]
fn an_answer_that_a_later_one_overtook_is_not_who_is_known() {
    let known = |name: &str| -> Box<State> {
        serde_json::from_value(serde_json::json!({
            "self": { "coreId": "0".repeat(64), "machine": "Here" },
            "contacts": [{ "coreId": "there", "name": name }],
            "requests": [], "settings": { "minTier": 1 },
            "tailscale": { "fqdn": null, "apiKey": false, "policy": "unknown" },
            "invitations": 0, "internet": false, "funnel": null, "lan": { "url": null, "blocked": null },
            "bot": null, "relations": [], "flags": [], "mail": [],
        }))
        .unwrap()
    };
    let (early, late) = (Mark::next(), Mark::next());
    let mut people = People::default();
    people.hear(Heard::State(late, Ok(known("Bob"))));
    people.hear(Heard::State(early, Ok(known("Nobody yet"))));
    assert_eq!(people.contact("there").unwrap().name, "Bob");
    people.hear(Heard::State(early, Err("away".into())));
    assert_eq!(people.refused, None);
    // What is asked for after it is news.
    people.hear(Heard::State(Mark::next(), Ok(known("Robert"))));
    assert_eq!(people.contact("there").unwrap().name, "Robert");
}
