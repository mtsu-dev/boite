//! What is new on a pull request: a pure function of what an agent was told and of what GitHub shows now.

mod wording;

pub use wording::{after, message, plain, short};

use super::{
    former::Known,
    reading::{BaseRun, Reading, Run, RunState},
    remarks::Remark,
};
use crate::order;
use api::{Time, pulls::PullState, triggers::Moment};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Remarks whose words are known: past it, only the moment of the last one tells what is new.
const BODIES: usize = 300;

/// What an agent knows of a pull request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    head: String,
    /// The runs that failed, and the checks that passed.
    failed: Vec<String>,
    passed: Vec<String>,
    base: Option<String>,
    conflicting: bool,
    behind: bool,
    queued: bool,
    /// The moment of the last remark, and those of that very second.
    through: String,
    remarks: Vec<String>,
    /// What the remarks said, as [`Remark::content`](super::remarks::Remark::content) has it, the last read last.
    bodies: Vec<String>,
    pub stamp: String,
    /// None in what an older Boite kept: it did not look.
    asked: Option<Vec<String>>,
    refused: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    kind: Kind,
    /// The commit, the branch or the person it is about.
    on: String,
    /// Each with what tells it from the others.
    items: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Base,
    Failed,
    Passed,
    Remarks,
    Conflict,
    Dequeued,
    Behind,
    Merged,
    Closed,
}

impl From<Known> for Memory {
    fn from(known: Known) -> Self {
        let (failed, base, since) = (known.failed(), known.base(), Self::since(known.through()));
        let Known { head, passed, conflicting, behind, queued, .. } = known;
        Self { head: head.unwrap_or_default(), failed, passed, base, conflicting, behind, queued, ..since }
    }
}

impl Memory {
    /// What an agent knows that has just been shown `reading`.
    pub fn of(reading: &Reading) -> Self {
        news(&Self::default(), reading).1
    }

    /// What an agent knows that was shown nothing: all that people write from now on is news.
    pub fn since(at: Time) -> Self {
        // GitHub counts in seconds.
        Self { through: format!("{}Z", &at.iso()[..19]), ..Self::default() }
    }

    fn is_new(&self, at: &str, id: &str) -> bool {
        at > &*self.through || at == self.through && !self.remarks.iter().any(|known| known == id)
    }
}

/// What to tell an agent that knows `memory`, and what it knows then.
pub fn news(memory: &Memory, reading: &Reading) -> (Vec<Change>, Memory) {
    let mut told = vec![];
    let mut next = memory.clone();
    let key = |BaseRun { sha, run }: &BaseRun| [sha, &run.name, &run.conclusion, run.moment()].join("\n");
    next.base = reading.base.as_ref().map(key);
    if let Some(BaseRun { sha, run }) = &reading.base
        && next.base != memory.base
    {
        let what =
            format!("({}): {} failed ({}){}", short(sha), run.name, run.conclusion.to_lowercase(), after(&run.url));
        told.push(Change::new(Kind::Base, &reading.link.base, vec![(next.base.clone().unwrap_or_default(), what)]));
    }
    checks(&mut next, reading, &mut told);
    let items = remarks(&mut next, reading);
    if !items.is_empty() {
        told.push(Change::new(Kind::Remarks, "", items));
    }
    next.conflicting = reading.conflicting.unwrap_or(memory.conflicting);
    next.behind = reading.behind.unwrap_or(memory.behind);
    next.queued = reading.queue.is_some();
    next.asked = Some(reading.asked.clone());
    next.refused = Some(reading.refused.clone());
    let new = [
        (Kind::Conflict, next.conflicting && !memory.conflicting),
        (Kind::Dequeued, memory.queued && !next.queued),
        // The queue brings a branch up to date by itself.
        (Kind::Behind, next.behind && !memory.behind && !next.queued),
    ];
    told.extend(new.iter().filter(|new| new.1).map(|new| Change::new(new.0, &reading.link.base, vec![])));
    (told, next)
}

/// What of it may wake a mochi, each with what tells it from the same thing at another time.
pub fn moments(new: &[Change], memory: &Memory, reading: &Reading) -> Vec<(Moment, String)> {
    let mut found = vec![];
    for change in new {
        let failed = change.items.iter().map(|item| &item.0);
        match change.kind {
            Kind::Failed => {
                let runs = failed.filter_map(|name| reading.runs.iter().find(|run| run.name == *name));
                found.extend(runs.map(|run| (Moment::CiFailed, format!("{}\n{}", reading.head, run.key()))));
            }
            Kind::Base => found.extend(failed.map(|key| (Moment::CiFailed, key.clone()))),
            Kind::Conflict => {
                let key = json!([reading.head, reading.base_head, reading.link.base]);
                found.push((Moment::Conflict, key.to_string()));
            }
            Kind::Passed | Kind::Remarks | Kind::Dequeued | Kind::Behind | Kind::Merged | Kind::Closed => {}
        }
    }
    let lists = [
        (Moment::ReviewRequested, &memory.asked, &reading.asked),
        (Moment::ChangesRequested, &memory.refused, &reading.refused),
    ];
    for (moment, known, now) in lists {
        let Some(known) = known else { continue };
        found.extend(now.iter().filter(|id| !known.contains(id)).map(|id| (moment, id.clone())));
    }
    found
}

/// The first check that fails on a commit is told at once. The others wait until nothing runs and go together, as does
/// the word that all passed.
fn checks(next: &mut Memory, reading: &Reading, told: &mut Vec<Change>) {
    if next.head != reading.head {
        next.head.clone_from(&reading.head);
        next.failed.clear();
        next.passed.clear();
    }
    if reading.runs.is_empty() {
        return;
    }
    let jobs = reading.jobs();
    let running = reading.waiting() > 0 || jobs.iter().any(|run| run.state == RunState::Running);
    let failing: Vec<_> = reading.runs.iter().filter(|run| run.state == RunState::Failed).collect();
    next.failed.retain(|key| failing.iter().any(|run| run.key() == *key));
    let new: Vec<_> = failing.iter().filter(|run| !next.failed.contains(&run.key())).collect();
    if !new.is_empty() && (next.failed.is_empty() || !running) {
        // A job that starts when all others ended, to sum them up, says nothing that they did not.
        let sums_up = |run: &Run| {
            let ended = |other: &&Run| !other.finished.is_empty() && other.finished <= run.started;
            let mut others = jobs.iter().filter(|other| other.name != run.name && other.workflow == run.workflow);
            run.required && run.workflow.is_some() && !run.started.is_empty() && others.all(ended)
        };
        if next.failed.is_empty() || !new.iter().all(|run| sums_up(run)) {
            let items = new.iter().map(|run| (run.name.clone(), wording::failure(run))).collect();
            told.push(Change::new(Kind::Failed, short(&reading.head), items));
        }
        next.failed = failing.iter().map(|run| run.key()).collect();
    }
    let required: Vec<_> = reading.runs.iter().filter(|run| run.required).collect();
    let (needed, kind) = if required.is_empty() { (jobs, "") } else { (required, "required ") };
    if needed.iter().any(|run| run.state == RunState::Failed) {
        next.passed.clear();
    } else if !running && needed.iter().all(|run| run.state == RunState::Passed) {
        let names: Vec<_> = needed.iter().map(|run| run.name.clone()).collect();
        let more = !kind.is_empty() && names.iter().any(|name| !next.passed.contains(name));
        if next.passed.is_empty() || more {
            let (count, s) = (names.len(), if names.len() == 1 { "" } else { "s" });
            let what = format!("All {count} {kind}check{s} passed");
            told.push(Change::new(Kind::Passed, short(&reading.head), vec![(String::new(), what)]));
        }
        next.passed = names;
    }
}

/// The remarks that want something, each with its line.
fn remarks(next: &mut Memory, reading: &Reading) -> Vec<(String, String)> {
    let Some(remarks) = &reading.remarks else { return vec![] };
    let is_new = |memory: &Memory, remark: &Remark| memory.is_new(remark.moved(), &remark.id);
    let mut new: Vec<_> =
        remarks.iter().filter(|remark| remark.is_said(&reading.viewer) && is_new(next, remark)).collect();
    order::by_key(&mut new, |remark| remark.moved());
    let mut items = vec![];
    for remark in &new {
        let is_it = |known: &String| known.strip_prefix(&*remark.id).is_some_and(|rest| rest.starts_with('#'));
        let known = next.bodies.iter().position(is_it).map(|at| next.bodies.remove(at));
        // It was there already, with other words.
        let again = remark.edited.is_some() && (known.is_some() || !next.is_new(&remark.at, &remark.id));
        let content = remark.content();
        if known.as_ref() != Some(&content) && remark.asks(again) {
            items.push((remark.id.clone(), remark.line()));
        }
        next.bodies.push(content);
    }
    next.bodies.drain(..next.bodies.len().saturating_sub(BODIES));
    if let Some(last) = new.last().map(|remark| remark.moved()) {
        if last != next.through {
            (next.through, next.remarks) = (last.into(), vec![]);
        }
        next.remarks.extend(new.iter().filter(|remark| remark.moved() == last).map(|remark| remark.id.clone()));
    }
    next.stamp.clone_from(&reading.stamp);
    items
}

impl Reading {
    /// That it is merged or closed. Nothing to say when the agent did it itself: under its login, while it worked.
    pub fn end(&self, at_work: bool) -> Option<Change> {
        let kind = match self.link.state {
            PullState::Open => return None,
            PullState::Merged => Kind::Merged,
            PullState::Closed => Kind::Closed,
        };
        let by = self.closed_by.as_ref()?;
        let own = at_work && by.eq_ignore_ascii_case(&self.viewer);
        (!own).then(|| Change::new(kind, by, vec![]))
    }
}

/// Adds what is new to what waits to be told, and drops what is no longer so.
pub fn gather(waiting: &mut Vec<Change>, new: Vec<Change>, memory: &Memory) {
    for change in new {
        match waiting.iter_mut().find(|known| known.kind == change.kind) {
            Some(known) if known.on == change.on && matches!(change.kind, Kind::Failed | Kind::Remarks) => {
                known.items.retain(|(key, _)| !change.items.iter().any(|item| item.0 == *key));
                known.items.extend(change.items);
            }
            Some(known) => *known = change,
            None => waiting.push(change),
        }
    }
    let passed = waiting.iter().find(|change| change.kind == Kind::Passed).map(|change| change.on.clone());
    let ended = waiting.iter().any(|change| matches!(change.kind, Kind::Merged | Kind::Closed));
    waiting.retain(|change| match change.kind {
        Kind::Failed => passed.as_ref().is_none_or(|head| *head == change.on),
        Kind::Behind => memory.behind && !memory.queued && !ended,
        Kind::Dequeued => !ended,
        Kind::Base => change.items.first().map(|item| &item.0) == memory.base.as_ref(),
        _ => true,
    });
}

#[cfg(test)]
mod tests;
