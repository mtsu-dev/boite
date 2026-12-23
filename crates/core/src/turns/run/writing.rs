//! The message an agent writes: its text as it grows, its calls, and what comes between them.

use super::Run;
use crate::{
    designs,
    error::Result,
    hub::{Changed, Piece},
    messages::{self, Place},
    secrets::mask::{Known, Mask},
    steps,
    store::{Db, Tx},
    team::native,
    titles,
    turns::alone,
    words,
};
use api::{
    MessageId, Time,
    messages::{Channel, Delta, Head, MessageState, Part, Role, Text, Thinking, Tool, ToolStatus},
    threads::Phase,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    mem::take,
    ops::Range,
};

/// How much of the output of a call the clients are shown while it runs: the end of it.
const TAIL: usize = 16 << 10;

/// The message being written, from the first thing the agent says. A turn has another one after each file or prompt that
/// was added to it, so that they stay where they came.
#[derive(Serialize, Deserialize)]
pub struct Writing {
    id: MessageId,
    /// Its place in the journal.
    message: i64,
    /// How many parts it has.
    parts: usize,
    /// The text that still grows. The journal has it once it is complete: until then, only the clients see it.
    open: Option<Open>,
    /// Its calls, by their ids. They are in the journal already, so the row leaves them out.
    #[serde(skip)]
    calls: HashMap<String, Call>,
    /// Calls the clients have not seen the last of.
    #[serde(skip)]
    unseen: BTreeSet<String>,
}

#[derive(Serialize, Deserialize)]
struct Open {
    index: usize,
    thinking: bool,
    text: String,
    since: Time,
    #[serde(skip)]
    mask: Mask,
}

struct Call {
    place: Place,
    since: Option<Time>,
    /// All that is known of it, for as long as it runs.
    running: Option<Tool>,
    input: Mask,
    output: Mask,
}

impl Run {
    /// Where its answer stands: the message it writes, and how many parts that one has.
    pub fn stands_at(&self) -> Option<(MessageId, usize)> {
        self.writing.as_ref().map(|writing| (writing.id, writing.parts))
    }

    /// Where its next part would be.
    pub fn place(&self) -> Option<Place> {
        self.writing.as_ref().map(|writing| Place { message: writing.message, index: writing.parts })
    }

    /// The message of this turn, which starts here if the agent had not said anything yet.
    fn writing(&mut self, tx: &mut Tx) -> Result<&mut Writing> {
        if self.writing.is_none() {
            let turn_id = self.turn.expect("only a turn writes");
            let id = MessageId::new();
            let head = Head {
                id,
                thread_id: self.thread,
                turn_id,
                role: Role::Assistant,
                state: MessageState::Streaming,
                created_at: tx.now,
            };
            let message = messages::add(tx, head, &[])?;
            self.writing =
                Some(Writing { id, message, parts: 0, open: None, calls: HashMap::new(), unseen: BTreeSet::new() });
            titles::consider(tx, self.thread)?;
        }
        Ok(self.writing.as_mut().expect("just written"))
    }

    /// The place of a new part. The text before it is complete.
    pub(super) fn next(&mut self, tx: &mut Tx) -> Result<Place> {
        self.settle(tx, false)?;
        self.turn_the_page(tx)?;
        let writing = self.writing(tx)?;
        writing.parts += 1;
        let place = Place { message: writing.message, index: writing.parts - 1 };
        self.begins_at(place);
        Ok(place)
    }

    /// Goes on in a new message if something was added after this one. A page has its place in the answer, or after it.
    fn turn_the_page(&mut self, tx: &mut Tx) -> Result<()> {
        let Some((writing, turn)) = self.writing.as_ref().zip(self.turn) else { return Ok(()) };
        let later = "SELECT 1 FROM messages WHERE turn = ?1 AND seq > ?2 AND NOT EXISTS
                       (SELECT 1 FROM parts WHERE message = messages.seq AND head ->> 'view' IS NOT NULL) LIMIT 1";
        if tx.one::<i64>(later, (turn, writing.message))?.is_none() {
            return Ok(());
        }
        // The end of a call that runs is still to be written there.
        if writing.calls.values().all(|call| call.running.is_none()) {
            messages::close(tx, turn, MessageState::Complete)?;
        }
        let Some(Writing { calls, unseen, .. }) = self.writing.take() else { return Ok(()) };
        let new = self.writing(tx)?;
        (new.calls, new.unseen) = (calls, unseen);
        Ok(())
    }

    /// The name of the message a part is in.
    fn message_of(&mut self, tx: &mut Tx, place: Place) -> Result<MessageId> {
        let writing = self.writing(tx)?;
        if writing.message == place.message { Ok(writing.id) } else { Ok(messages::head(tx, place.message)?.id) }
    }

    /// Writes a part and shows it.
    pub(super) fn put(&mut self, tx: &mut Tx, place: Place, part: &Part) -> Result<()> {
        let copy = messages::put(tx, place, part)?;
        let (thread_id, message_id) = (self.thread, self.message_of(tx, place)?);
        messages::show(tx, (thread_id, message_id), place.index, part, &copy)?;
        self.step(tx, message_id, place.index, part);
        tx.live(move |live| drop(live.edit(thread_id).parts.remove(&(message_id, place.index))));
        Ok(())
    }

    /// Tells those who only follow what is done.
    fn step(&self, tx: &mut Tx, message: MessageId, index: usize, part: &Part) {
        if let Some(turn) = self.turn {
            steps::tell(tx, self.thread, turn, message, index, part);
            native::heard(tx, self.thread, turn, part);
        }
    }

    /// Shows a part that the journal does not have yet, or not as it is now.
    fn preview(&mut self, tx: &mut Tx, place: Place, part: Part) -> Result<()> {
        let (thread_id, message_id, part_index) = (self.thread, self.message_of(tx, place)?, place.index);
        tx.stream(Piece::Part(Changed { thread_id, message_id, part_index, part: part.clone() }.into()));
        tx.live(move |live| drop(live.edit(thread_id).parts.insert((message_id, part_index), part)));
        Ok(())
    }

    pub(super) fn write(&mut self, tx: &mut Tx, thinking: bool, text: String) -> Result<()> {
        let (thread_id, known) = (self.thread, &tx.app.secrets.known);
        if let Some(Writing { id, open: Some(open), .. }) = &mut self.writing
            && open.thinking == thinking
        {
            let (message_id, part_index) = (*id, open.index);
            let text = open.mask.over(known, text);
            if text.is_empty() {
                return Ok(());
            }
            open.text.push_str(&text);
            tx.stream(Piece::More(Channel::Text, Delta { thread_id, message_id, part_index, text: text.clone() }));
            tx.live(move |live| live.edit(thread_id).append(message_id, part_index, &text));
            return Ok(());
        }
        // The clients see it appear, then grow.
        let place = self.next(tx)?;
        let open = Open { index: place.index, thinking, text: String::new(), since: tx.now, mask: Mask::default() };
        let part = open.part(Shown::Grows);
        let writing = self.writing(tx)?;
        writing.open = Some(open);
        let message = writing.id;
        self.step(tx, message, place.index, &part);
        self.preview(tx, place, part)?;
        self.write(tx, thinking, text)
    }

    /// Nothing more comes to the text that grew: the journal gets it. `is_said` when the agent told so, before
    /// anything came after it.
    pub(super) fn settle(&mut self, tx: &mut Tx, is_said: bool) -> Result<()> {
        let Some(writing) = &mut self.writing else { return Ok(()) };
        let Some(mut open) = writing.open.take() else { return Ok(()) };
        open.text += &open.mask.rest(&tx.app.secrets.known);
        let place = Place { message: writing.message, index: open.index };
        let shown = Shown::Ended { at: tx.now, is_said };
        self.put(tx, place, &open.part(shown))
    }

    pub(super) fn call(&mut self, tx: &mut Tx, mut tool: Tool) -> Result<()> {
        let now = tx.now;
        let id = tool.tool_id.clone();
        let writing = self.writing(tx)?;
        let is_new_end = writing.calls.get(&id).is_none_or(|call| call.running.is_some());
        let place = match writing.calls.get(&id) {
            Some(call) => {
                tool.started_at = tool.started_at.or(call.since);
                if tool.input_text.is_none() && call.running.as_ref().is_some_and(|tool| tool.input_text.is_some()) {
                    tool.input_text = Some(None);
                }
                call.place
            }
            None => {
                tool.started_at = tool.started_at.or(Some(now));
                self.next(tx)?
            }
        };
        let (since, runs) = (tool.started_at, tool.status == ToolStatus::Running);
        if !runs {
            tool.finished_at = tool.finished_at.or(Some(now));
            let thread = self.thread;
            tx.then(move |app| designs::look(app, thread));
        }
        agents::describe(&mut tool);
        self.put(tx, place, &Part::Tool(tool.clone()))?;
        if tool.status == ToolStatus::Done
            && tool.name == alone::WAKE
            && let Some(turn) = self.turn
        {
            alone::ask(tx, self.thread, turn, &tool.input)?;
        }
        let writing = self.writing(tx)?;
        writing.unseen.remove(&id);
        writing.calls.insert(id, Call::new(place, since, runs.then_some(tool)));
        let (message, rests) = (writing.id, writing.calls.values().all(|call| call.running.is_none()));
        if !runs {
            self.between |= rests;
            // One that ended already can have more to say.
            if is_new_end {
                self.ended.push(format!("{message}:{}", place.index));
            }
        }
        Ok(())
    }

    /// What a few calls did together, said on each of them.
    pub(super) fn label(&mut self, tx: &mut Tx, ids: &[String], text: &str) -> Result<()> {
        let Some(writing) = &mut self.writing else { return Ok(()) };
        for id in ids {
            let Some(call) = writing.calls.get_mut(id) else { continue };
            let summary = Some(text.to_string());
            if let Some(tool) = &mut call.running {
                tool.summary = summary.clone();
            }
            messages::edit(tx, call.place, |part| {
                if let Part::Tool(tool) = part {
                    tool.summary = summary;
                }
            })?;
        }
        Ok(())
    }

    /// The thought that is being written is for the person.
    pub(super) fn aloud(&mut self, tx: &mut Tx) -> Result<()> {
        if let Some(open) = self.writing.as_mut().and_then(|writing| writing.open.as_mut()) {
            open.thinking = false;
        }
        self.settle(tx, false)
    }

    /// Forgets the calls between two places.
    pub(super) fn drop_calls(&mut self, places: &Range<Place>) {
        if let Some(Writing { calls, unseen, .. }) = &mut self.writing {
            calls.retain(|_, call| !places.contains(&call.place));
            unseen.retain(|id| calls.contains_key(id));
        }
    }

    pub fn is_calling(&self) -> bool {
        self.writing.as_ref().is_some_and(|writing| writing.calls.values().any(|call| call.running.is_some()))
    }

    /// More comes of a call that runs, which is what it is at then.
    pub(super) fn calls_on(&mut self, tx: &mut Tx, id: &str) {
        let call = self.writing.as_ref().and_then(|writing| writing.calls.get(id));
        if let Some(name) = call.and_then(|call| call.running.as_ref()).map(|tool| tool.name.clone()) {
            self.is_at(tx, Phase::Tool, Some(&name));
        }
    }

    /// The model writes more of the input of a call. The clients hear it as it comes, the journal once it is whole.
    pub(super) fn input(&mut self, tx: &mut Tx, id: &str, more: String) -> Result<()> {
        let thread_id = self.thread;
        let Some(writing) = &mut self.writing else { return Ok(()) };
        let Some(Call { place, running: Some(tool), input, .. }) = writing.calls.get_mut(id) else { return Ok(()) };
        let (place, more) = (*place, input.over(&tx.app.secrets.known, more));
        if let Some(Some(text)) = &mut tool.input_text {
            let is_first = text.is_empty();
            text.push_str(&more);
            // The journal has the call without its input: from now on they see more than that.
            let ahead = is_first.then(|| Part::Tool(tool.clone()));
            let (message_id, part_index) = (self.message_of(tx, place)?, place.index);
            tx.stream(Piece::More(Channel::Tools, Delta { thread_id, message_id, part_index, text: more.clone() }));
            tx.live(move |live| match ahead {
                Some(part) => drop(live.edit(thread_id).parts.insert((message_id, part_index), part)),
                None => live.edit(thread_id).append(message_id, part_index, &more),
            });
            return Ok(());
        }
        tool.input_text = Some(Some(more));
        let part = Part::Tool(tool.clone());
        self.preview(tx, place, part)
    }

    /// A call that runs says more. The clients are [shown](Self::show) it now and then, the journal only the end of it.
    pub(super) fn output(&mut self, known: &Known, id: String, more: String) {
        let Some(writing) = &mut self.writing else { return };
        if let Some(Call { running: Some(tool), output: mask, .. }) = writing.calls.get_mut(&id) {
            let output = tool.output.get_or_insert_default();
            output.push_str(&mask.over(known, more));
            if output.len() > 2 * TAIL {
                words::keep_end(output, TAIL);
                tool.output_deferred = Some(true);
            }
            writing.unseen.insert(id);
        }
    }

    /// How much there is to show of the calls that say more, if one does: each is shown whole.
    pub fn unseen(&self) -> Option<usize> {
        let Writing { calls, unseen, .. } = self.writing.as_ref().filter(|writing| !writing.unseen.is_empty())?;
        Some(unseen.iter().filter_map(|id| calls.get(id)?.running.as_ref()?.output.as_ref().map(String::len)).sum())
    }

    pub fn show(&mut self, tx: &mut Tx) -> Result<()> {
        let Some(writing) = &mut self.writing else { return Ok(()) };
        for id in take(&mut writing.unseen) {
            let writing = self.writing(tx)?;
            if let Some(Call { place, running: Some(tool), .. }) = writing.calls.get(&id) {
                let (place, part) = (*place, Part::Tool(tool.clone()));
                self.preview(tx, place, part)?;
            }
        }
        Ok(())
    }

    /// Finds again what the row leaves out, and shows the clients what only the last core knew.
    pub fn recall(&mut self, tx: &mut Tx) -> Result<()> {
        let Some(writing) = &mut self.writing else { return Ok(()) };
        let messages = "SELECT seq FROM messages WHERE turn = ?1 AND data ->> 'role' = 'assistant' ORDER BY seq";
        for message in tx.all(messages, [self.turn], |row| row.get(0))? {
            writing.calls.extend(calls(tx, message)?);
        }
        let message = writing.message;
        if let Some((index, part)) = writing.open.as_ref().map(|open| (open.index, open.part(Shown::Grows))) {
            self.preview(tx, Place { message, index }, part)?;
        }
        Ok(())
    }

    /// The end of its answer, for as long as the journal does not have it.
    pub fn grows(&self) -> Option<&str> {
        let open = self.writing.as_ref()?.open.as_ref()?;
        (!open.thinking).then_some(&open.text)
    }

    /// Whether its answer is being written, which its next thoughts come after.
    pub(super) fn is_answering(&self) -> bool {
        self.writing.as_ref().and_then(|writing| writing.open.as_ref()).is_some_and(|open| !open.thinking)
    }

    /// The agent ends its turn with these calls: either they were left running, or it never came back from them.
    pub(super) fn leave_calls(&mut self, tx: &mut Tx) -> Result<()> {
        let calls = self.writing.iter_mut().flat_map(|writing| writing.calls.values_mut()).filter_map(|call| {
            let mut tool = call.running.take()?;
            if call.output.holds() {
                *tool.output.get_or_insert_default() += &call.output.rest(&tx.app.secrets.known);
            }
            Some(tool)
        });
        for tool in calls.collect::<Vec<_>>() {
            let is_left = self.background.iter().any(|left| left.task.tool_id.as_ref() == Some(&tool.tool_id));
            let status = if is_left { ToolStatus::Done } else { ToolStatus::Error };
            self.call(tx, Tool { status, input_text: None, ..tool })?;
        }
        self.settle(tx, false)
    }
}

/// The calls of a message, as the journal has them.
fn calls(db: &Db, message: i64) -> Result<HashMap<String, Call>> {
    let known = |(index, tool): (usize, Tool)| {
        let (since, runs) = (tool.started_at, tool.status == ToolStatus::Running);
        (tool.tool_id.clone(), Call::new(Place { message, index }, since, runs.then_some(tool)))
    };
    Ok(messages::calls(db, message)?.into_iter().map(known).collect())
}

impl Call {
    fn new(place: Place, since: Option<Time>, running: Option<Tool>) -> Self {
        Self { place, since, running, input: Mask::default(), output: Mask::default() }
    }
}

/// How a text stands when it is shown.
enum Shown {
    Grows,
    Ended { at: Time, is_said: bool },
}

impl Open {
    fn part(&self, shown: Shown) -> Part {
        let text = self.text.clone();
        let (finished_at, complete) = match shown {
            Shown::Grows => (None, None),
            Shown::Ended { at, is_said } => (Some(at), is_said.then_some(true)),
        };
        if self.thinking {
            let (started_at, finished_at) = (Some(self.since), Some(finished_at));
            Part::Thinking(Thinking { text, started_at, finished_at, ..Thinking::default() })
        } else {
            Part::Text(Text { text, complete, ..Text::default() })
        }
    }
}
