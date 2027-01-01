//! What is made of the output of an agent.

use super::{Agent, MOUTHFUL};
use crate::{
    artifacts::answers,
    drafts,
    error::Result,
    logs::{
        pace::{self, Step},
        story,
    },
    store::Tx,
    turns::{now::can_be_cut, pause, run::Run, session::look::look},
    words,
};
use agents::{Codec, Command, Event, Out, TOKEN};
use api::{logs::Level, turns::ToolCompleted};
use bytes::{Buf, Bytes};
use serde_json::Value;
use std::{mem::take, time::Duration};
use tokio::time::Instant;

/// How much of an answer may go with a machine that loses its power.
const AT_STAKE: Duration = Duration::from_secs(2);

impl Agent {
    /// Reads every whole line the agent wrote.
    pub async fn digest(&mut self) -> Result<()> {
        self.digested = Instant::now();
        let newline = |byte: &u8| *byte == b'\n';
        if self.run.skips {
            self.skip()?;
        }
        loop {
            let fresh = &self.line[self.scanned..];
            // As many lines as make a mouthful, or one that is longer by itself.
            let near = fresh[..fresh.len().min(MOUTHFUL)].iter().rposition(newline);
            let Some(end) = near.or_else(|| fresh.iter().position(newline)) else { break };
            let lines = self.line.split_to(self.scanned + end + 1).freeze();
            self.scanned = 0;
            self.read(&lines).await?;
        }
        self.scanned = self.line.len();
        // The host holds only so much before the agent has to wait, and it would wait for ever.
        if self.scanned > host::AHEAD / 2 {
            self.note("it wrote a line that is too long to be read");
            self.skip()?;
        }
        Ok(())
    }

    /// Lets go of what there is of a line that is too long.
    fn skip(&mut self) -> Result<()> {
        let end = self.line.iter().position(|byte| *byte == b'\n');
        let gone = end.map_or(self.line.len(), |end| end + 1);
        self.line.advance(gone);
        self.scanned = 0;
        self.commit(|run, _, _| {
            (run.read, run.skips) = (run.read + gone as u64, end.is_none());
            Ok(Out::default())
        })
    }

    /// A person looks there for what the agent wanted them to read, such as the link of a sign-in.
    fn note(&self, said: &str) {
        let who = format!("{:?}", self.run.protocol).to_lowercase();
        let what = (&*who, story::PRINTED);
        story::news(self.run.thread, Level::Warn, what, format!("{who} agent: {said}"), Value::Null);
    }

    /// Has the codec read some lines, and does what they say.
    pub(in super::super) async fn read(&mut self, lines: &Bytes) -> Result<()> {
        let (mut out, known) = (Out::default(), &self.app.secrets.known);
        let was_unsure = self.codec.is_fit().is_none();
        for line in lines.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            // Before anything reads it. What is cut between two lines is masked where the pieces come together.
            let line = String::from_utf8_lossy(line);
            let line = known.over(&line);
            if !line.trim_start().starts_with(['{', '"']) {
                self.note(&words::start(&line, 2000));
            }
            self.codec.line(&line, &mut out);
        }
        self.run.read += lines.len() as u64;
        let thread = self.run.thread;
        if out.events.iter().any(says) {
            pace::mark(thread, Step::Word);
            pace::mark(thread, Step::Last);
        }
        // What it is about to look up is how its prompt ended.
        if self.codec.looks().is_some() || out.events.iter().any(|event| matches!(event, Event::Done(_))) {
            pace::mark(thread, Step::Over);
        }
        let ends = out.events.iter().any(|event| matches!(event, Event::Done(_)));
        let mut pictures = answers::pictures(self.app, &self.run, &out.events, ends).await;
        // How a turn ends says whether they stay. The others come with the line that names them.
        let now = if ends { Vec::new() } else { take(&mut pictures) };
        self.run.pictures = pictures;
        self.run.leaves_by = ends.then(host::outbound);
        let done = self.commit(|run, codec, tx| {
            if let Some(turn) = run.turn.filter(|_| !ends) {
                answers::show(tx, thread, turn, now)?;
            }
            if codec.is_heard() {
                pace::mark(thread, Step::Heard);
                run.is_heard(tx)?;
            }
            Ok(out)
        });
        // They are of this end alone, even when it could not be saved.
        self.run.leaves_by = None;
        done?;
        // What waited for its word is for it now, or for another one. Or it waits for ours, or for what is added.
        let is_sure = was_unsure && self.codec.is_fit().is_some();
        if is_sure || self.codec.stands().is_some() || self.codec.is_between() { self.hand_over() } else { Ok(()) }
    }

    /// Makes what the codec answers true, and shows it the files it asks for meanwhile.
    pub(in super::super) fn commit(
        &mut self,
        ask: impl FnOnce(&mut Run, &mut dyn Codec, &mut Tx) -> Result<Out>,
    ) -> Result<()> {
        self.record(ask)?;
        while let Some(wanted) = self.codec.looks() {
            let seen = look(self.run.session.home.as_deref(), &wanted);
            self.record(|_, codec, _| {
                let mut out = Out::default();
                codec.seen(seen, &mut out);
                Ok(out)
            })?;
        }
        Ok(())
    }

    /// In the journal, for the clients, then for the agent.
    fn record(&mut self, ask: impl FnOnce(&mut Run, &mut dyn Codec, &mut Tx) -> Result<Out>) -> Result<()> {
        let (app, acked) = (self.app, self.acked);
        let Self { run, codec, .. } = self;
        let (saved, stdin) = run.change(app, |run, tx| {
            let Out { events, mut stdin } = ask(run, &mut **codec, tx)?;
            events.into_iter().try_for_each(|event| run.apply(tx, event))?;
            if take(&mut run.unwanted) {
                let mut out = Out::default();
                codec.command(Command::Interrupt, &mut out);
                stdin += &out.stdin;
            }
            let (thread_id, ended, between) = (run.thread, take(&mut run.ended), take(&mut run.between));
            if let Some(turn_id) = run.turn.filter(|_| !ended.is_empty()) {
                if between {
                    run.last_call = ended
                        .last()
                        .filter(|_| codec.steers() && !codec.says_taken())
                        .map(|call| (turn_id, call.clone()));
                }
                ended.into_iter().for_each(|boundary| tx.emit(&ToolCompleted { thread_id, turn_id, boundary }));
                let goes_on = !run.interrupted && between;
                if goes_on && !run.is_calling() && pause::begin(tx, turn_id)? {
                    let mut out = Out::default();
                    codec.command(Command::Interrupt, &mut out);
                    run.interrupted = true;
                    out.events.into_iter().try_for_each(|event| run.apply(tx, event))?;
                    stdin += &out.stdin;
                } else if goes_on && codec.steers() {
                    if !codec.lets_in() && !run.is_deaf {
                        drafts::join(tx, turn_id, codec.says_taken())?;
                    }
                } else if goes_on
                    && !run.is_calling()
                    && can_be_cut(tx, turn_id)?
                    && drafts::is_due(tx, turn_id, codec.sees())?
                {
                    let mut out = Out::default();
                    codec.yields(&mut out);
                    run.yields = run.yields || !out.stdin.is_empty();
                    stdin += &out.stdin;
                }
            }
            run.written += stdin.len() as u64;
            run.unsure += &stdin;
            // Text that only grows is not worth a write each time: the host still has it, and a core that restarts reads
            // it again.
            let is_due = run.is_all_told() && run.seen + AT_STAKE < tx.now;
            let far = is_due || run.read - acked > host::AHEAD as u64 / 4;
            let save = tx.wrote || far || !stdin.is_empty();
            if save {
                run.codec = codec.save();
                run.seen = tx.now;
                tx.put(run)?;
            }
            Ok((save, stdin))
        })?;
        if !stdin.is_empty() {
            self.child.write(stdin.replace(TOKEN, &self.token));
        }
        if saved {
            self.acked = self.run.read;
            self.child.ack(self.acked);
        }
        if take(&mut self.run.is_late) {
            // Nobody waits for that turn, and another process waits for this one to be gone.
            self.close();
            self.kill_at = Some(Instant::now());
        }
        self.settle()
    }
}

/// Whether a person sees something of the answer by it.
fn says(event: &Event) -> bool {
    matches!(event, Event::Text(_) | Event::Thinking(_) | Event::Tool(_) | Event::Part(_))
}
