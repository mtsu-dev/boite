//! What was stopped, or held back, for want of memory. It is news of the machine and no part of what was said, so it
//! comes once in the corner, whatever is on screen, and stays until it is put away.

use crate::{app::Shown, runs::file, texts::Text, words::Words};
use api::trace::{Limit, MemoryEvent, MemoryNews};

const STOPPED: Text =
    Text("A process was stopped to free memory", "Un processus a été arrêté pour libérer de la mémoire");
const SEVERAL: Text =
    Text("{} processes were stopped to free memory", "{} processus ont été arrêtés pour libérer de la mémoire");
const QUOTA: Text =
    Text("This conversation exceeded its {} memory limit.", "Cette conversation a dépassé sa limite mémoire de {}.");
const SHARED: Text = Text(
    "The agents exceeded their {} shared memory budget.",
    "Les agents ont dépassé leur budget mémoire commun de {}.",
);
const RESERVE: Text =
    Text("Available memory fell below the {} reserve.", "La mémoire disponible est passée sous la réserve de {}.");
const CAPPED: Text = Text(
    "This conversation reached its memory limit. Boite refused more memory.",
    "Cette conversation a atteint sa limite de mémoire. Boite a refusé de lui en accorder davantage.",
);
const SPENT: Text = Text(
    "The agents reached their shared memory budget. Boite refused more memory.",
    "Les agents ont atteint leur budget mémoire commun. Boite a refusé de leur en accorder davantage.",
);
const SLOWED: Text = Text(
    "This conversation's processes are slowed by their {} memory limit. They stall instead of failing.",
    "Les processus de cette conversation sont ralentis par leur limite mémoire de {}. Ils se figent au lieu d'échouer.",
);
const NO_NAME: Text = Text("Unknown process", "Processus inconnu");

/// Stops that read the same and are less than this apart are told once, in milliseconds.
const EPISODE: i64 = 60_000;
/// How many of them are named.
const NAMED: usize = 20;

/// What was not put away yet, each as the run of those that read the same.
#[derive(Debug, Default)]
pub struct Memory {
    /// Of any conversation: something was stopped.
    stopped: Vec<MemoryEvent>,
    /// Refused or slowed: only said beside the conversation it is about.
    held: Vec<MemoryEvent>,
    /// The last stop of a run that was put away: the same program stopped again soon after is no news.
    past: Option<MemoryEvent>,
}

/// What the card says.
#[derive(Debug, PartialEq, Eq)]
pub struct Told {
    pub title: Option<String>,
    pub said: String,
    /// Each process, when there are several.
    pub each: Option<String>,
}

fn follows(before: &MemoryEvent, event: &MemoryEvent) -> bool {
    before.thread_id == event.thread_id && event.at.0 - before.at.0 < EPISODE
}

/// The limit that something was stopped for.
pub fn reached(words: &Words, reason: Limit, limit: u64) -> String {
    let why = match reason {
        Limit::ThreadQuota => QUOTA,
        Limit::Budget => SHARED,
        Limit::Machine => RESERVE,
    };
    words.fill(why, words.weight(limit))
}

/// What was stopped, and how much memory it had, as far as it is known.
pub fn what(words: &Words, one: &MemoryEvent) -> String {
    let name = one.exe.as_deref().map(|exe| file(exe).to_string());
    [name, one.bytes.map(|bytes| words.weight(bytes))].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

impl Memory {
    pub fn hear(&mut self, event: MemoryEvent) {
        let run = match event.what {
            MemoryNews::Pressure => return,
            MemoryNews::Killed { .. } => &mut self.stopped,
            MemoryNews::ThreadCap | MemoryNews::Budget | MemoryNews::Throttled { .. } => &mut self.held,
        };
        let is_stop = matches!(event.what, MemoryNews::Killed { .. });
        if is_stop && self.past.as_ref().is_some_and(|past| past.exe == event.exe && follows(past, &event)) {
            self.past = Some(event);
            return;
        }
        if !run.last().is_some_and(|last| last.what == event.what && follows(last, &event)) {
            run.clear();
        }
        run.push(event);
        run.drain(..run.len().saturating_sub(NAMED));
    }

    /// What is said beside this: what holds the conversation on screen, or else what was stopped last.
    fn run(&self, shown: Shown) -> &[MemoryEvent] {
        let here = self.held.first().is_some_and(|held| held.thread_id == shown.thread());
        if here { &self.held } else { &self.stopped }
    }

    pub fn told(&self, words: &'static Words, shown: Shown) -> Option<Told> {
        let run = self.run(shown);
        let last = run.last()?;
        let why = match last.what {
            MemoryNews::Killed { reason, limit_bytes } => reached(words, reason, limit_bytes),
            MemoryNews::Throttled { limit_bytes } => words.fill(SLOWED, words.weight(limit_bytes)),
            MemoryNews::ThreadCap => words.say(CAPPED).to_string(),
            MemoryNews::Budget => words.say(SPENT).to_string(),
            MemoryNews::Pressure => return None,
        };
        if !matches!(last.what, MemoryNews::Killed { .. }) {
            return Some(Told { title: None, said: why, each: None });
        }
        let told = match run {
            [one] => {
                let what = what(words, one);
                let said = if what.is_empty() { why } else { format!("{what}. {why}") };
                Told { title: Some(words.say(STOPPED).to_string()), said, each: None }
            }
            several => {
                let each = several.iter().map(|one| {
                    let name = one
                        .exe
                        .as_deref()
                        .map(|exe| file(exe).to_string())
                        .unwrap_or_else(|| words.say(NO_NAME).to_string());
                    one.bytes.map_or_else(|| name.clone(), |bytes| format!("{name} ({})", words.weight(bytes)))
                });
                let title = words.fill(SEVERAL, several.len());
                Told { title: Some(title), said: why, each: Some(each.collect::<Vec<_>>().join(", ")) }
            }
        };
        Some(told)
    }

    /// The person read what is said beside this.
    pub fn put_away(&mut self, shown: Shown) {
        if self.run(shown).first().is_some_and(|one| !matches!(one.what, MemoryNews::Killed { .. })) {
            self.held.clear();
        } else {
            self.past = self.stopped.pop();
            self.stopped.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{ThreadId, Time};
    use serde_json::json;

    fn event(thread: ThreadId, at: i64, exe: &str, what: MemoryNews) -> MemoryEvent {
        let mut event: MemoryEvent = serde_json::from_value(json!({
            "threadId": thread, "exe": exe, "bytes": 3_u64 << 30, "state": "critical", "at": 0, "kind": "pressure"
        }))
        .unwrap();
        (event.at, event.what) = (Time(at), what);
        event
    }

    const KILLED: MemoryNews = MemoryNews::Killed { reason: Limit::ThreadQuota, limit_bytes: 2 << 30 };

    #[test]
    fn a_run_of_stops_is_one_card_that_stays_away() {
        let (words, thread) = (Words::of("fr"), ThreadId::new());
        let mut memory = Memory::default();
        memory.hear(event(thread, 0, "/usr/bin/cc1", KILLED));
        let said = memory.told(words, Shown::Activity).unwrap();
        assert_eq!(said.said, "cc1, 3,0 Go. Cette conversation a dépassé sa limite mémoire de 2,0 Go.");
        memory.hear(event(thread, 1000, r"C:\bin\rustc.exe", KILLED));
        let said = memory.told(words, Shown::Activity).unwrap();
        assert_eq!(said.title.unwrap(), "2 processus ont été arrêtés pour libérer de la mémoire");
        assert_eq!(said.each.unwrap(), "cc1 (3,0 Go), rustc.exe (3,0 Go)");

        memory.put_away(Shown::Activity);
        assert_eq!(memory.told(words, Shown::Activity), None);
        memory.hear(event(thread, 2000, r"C:\bin\rustc.exe", KILLED));
        assert_eq!(memory.told(words, Shown::Activity), None, "the same program, again and soon");
        memory.hear(event(thread, 90_000, r"C:\bin\rustc.exe", KILLED));
        assert!(memory.told(words, Shown::Activity).is_some());
    }

    #[test]
    fn what_is_held_back_is_said_beside_its_conversation() {
        let (words, thread) = (Words::of("en"), ThreadId::new());
        let mut memory = Memory::default();
        memory.hear(event(thread, 0, "cc1", MemoryNews::ThreadCap));
        assert_eq!(memory.told(words, Shown::Activity), None);
        assert!(memory.told(words, Shown::Thread(thread)).unwrap().said.contains("refused more memory"));
        memory.hear(event(thread, 1, "cc1", KILLED));
        memory.put_away(Shown::Thread(thread));
        assert!(memory.told(words, Shown::Thread(thread)).unwrap().said.starts_with("cc1, 3.0 GB."));
    }
}
