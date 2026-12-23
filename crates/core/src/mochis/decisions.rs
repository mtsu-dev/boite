//! The card on which a mochi shows exactly what it is about to do, and waits for the Go of its person.
//!
//! A Go is good once, for the lines of its card, and lets the mochi [propose](super::alone) to do the like alone. After
//! a Not yet, the same card is refused for a day.

use super::{alone, mail, of_thread, words::text};
use crate::{
    asks::{self, Draw},
    error::{Error, Result, refuse},
    panel,
    store::{Document, Tx},
};
use api::{
    QuestionId, ThreadId, Time,
    panel::Surface,
    questions::{AskParams, DecisionAsk, QuestionAnswer, QuestionOption},
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{path::Path, time::Duration};

const LINES: usize = 6;
const LONGEST: usize = 200;
/// How long a Not yet holds the same card back.
const HOLD: Duration = Duration::from_secs(24 * 60 * 60);

/// What a person answered Not yet to, in a conversation.
#[derive(Default, Serialize, Deserialize)]
struct Later(Vec<(QuestionId, Time, DecisionAsk)>);

impl Document for Later {
    const NAME: &'static str = "later";
    type Id = ThreadId;
}

/// A mochi has the answers that another one had.
pub fn gather(tx: &mut Tx, thread: ThreadId, from: ThreadId) -> Result<()> {
    let (Later(mut held), Later(more)) = (Later::of(tx, thread)?, Later::of(tx, from)?);
    held.extend(more);
    Later(held).put(tx, thread)
}

/// What a person answered in the Boite before this one.
#[derive(Deserialize)]
pub struct Answers {
    later: Later,
    go: bool,
    refused: Vec<String>,
}

impl Answers {
    pub fn take_over(self, tx: &mut Tx, thread: ThreadId) -> Result<()> {
        self.later.put(tx, thread)?;
        alone::take_over(tx, thread, self.go, &self.refused)
    }
}

/// Whether two cards ask the same, whatever their titles and what they have a person look at.
fn is_same(one: &DecisionAsk, other: &DecisionAsk) -> bool {
    one.lines == other.lines && one.not_done == other.not_done
}

pub fn ask(tx: &mut Tx, asked: AskParams, decision: DecisionAsk) -> Result<QuestionId> {
    let AskParams { thread_id, text, options, multiple, .. } = asked;
    if of_thread(tx, thread_id)?.is_none() {
        refuse!(
            "decision: a decision card is a mochi's, asked from its own conversation; ask a plain question with boite ask"
        );
    }
    if !options.is_empty() || multiple == true {
        refuse!("decision: a decision card offers Go and Not yet only; leave options and --multiple out");
    }
    let decision = checked(Path::new(&tx.get::<Thread>(thread_id)?.cwd), decision)?;
    draw(tx, thread_id, &text, decision)
}

/// Shows a card, unless its person has the same one before them or put it off.
pub fn draw(tx: &mut Tx, thread_id: ThreadId, title: &str, decision: DecisionAsk) -> Result<QuestionId> {
    let title = said("text", title, LONGEST)?;
    let open = asks::questions(tx, Some(thread_id))?;
    let open = open.iter().find(|open| open.decision.as_ref().is_some_and(|open| is_same(open, &decision)));
    if let Some(open) = open {
        refuse!("decision: this same card is still open ({}); wait for the user's answer", open.id);
    }
    let Later(held) = Later::of(tx, thread_id)?;
    if let Some((id, at, _)) = held.iter().find(|(_, at, held)| *at + HOLD > tx.now && is_same(held, &decision)) {
        refuse!(
            "decision: the user answered Not yet to this same card ({id}) at {}; the same lines may come back after {}, or a card for what changed",
            at.iso(),
            (*at + HOLD).iso()
        );
    }
    let option = |id: &str, label: &str| QuestionOption { id: id.into(), label: label.into(), description: None };
    let options = vec![option("go", "Go"), option("later", "Not yet")];
    asks::draw(tx, thread_id, Draw { text: title, options, decision: Some(decision), ..Draw::default() })
}

/// What a mochi says on a card. One it may not say is refused as the rest of what it asks is, not as a call that is wrong.
pub fn said(field: &str, given: &str, longest: usize) -> Result<String> {
    text(field, given, longest, true)
        .map_err(|error| Error::Because(error.problem().message, json!({ "field": field })))
}

/// A card as it may be shown.
fn checked(folder: &Path, DecisionAsk { lines, not_done, review, .. }: DecisionAsk) -> Result<DecisionAsk> {
    if !(1..=LINES).contains(&lines.len()) {
        refuse!({ "field": "decision.lines" }, "decision.lines: expected 1 to {LINES} lines, exactly what goes");
    }
    let lines = lines.iter().map(|line| said("decision.lines", line, LONGEST)).collect::<Result<_>>()?;
    let review = match review {
        Some(Surface::Browser { url, .. }) if url.split('/').nth(2).is_some_and(|host| host.contains('@')) => {
            refuse!("decision.review: an address with a user name or password in it is refused")
        }
        Some(review @ (Surface::File { .. } | Surface::Diff { .. } | Surface::Browser { .. })) => {
            Some(panel::checked(folder, review)?)
        }
        Some(_) => {
            refuse!({ "field": "decision.review" }, "decision.review: expected a file, a diff or a browser page")
        }
        None => None,
    };
    Ok(DecisionAsk { lines, not_done: said("decision.notDone", &not_done, LONGEST)?, review, mail: None })
}

/// What its person made of a card, for the mochi.
pub fn decided(
    tx: &mut Tx,
    thread: ThreadId,
    id: QuestionId,
    decision: &DecisionAsk,
    answer: &QuestionAnswer,
) -> Result<String> {
    if answer.option_ids == ["go"] {
        alone::said_go(tx, thread)?;
        if let Some(plan) = &decision.mail {
            mail::said_go(tx, id, plan)?;
        }
        return Ok(format!(
            "Go ({id}), once, for exactly the lines of this card. Anything else, or the same again, needs another card."
        ));
    }
    let Later(mut held) = Later::of(tx, thread)?;
    held.retain(|(_, at, _)| *at + HOLD > tx.now);
    held.push((id, tx.now, decision.clone()));
    Later(held).put(tx, thread)?;
    Ok(format!("Not yet ({id}): nothing goes. The same card asked again within 24 h is refused."))
}
