//! What the commands on other conversations print.

use crate::boite::word;
use api::{
    Time,
    letters::{Address, End, Letter, LetterStatus},
    talk::{Away, Contact, Relation, Seen},
    threads::ThreadStatus,
};
use serde_json::json;

pub const INACTIVE: &str = "warning: contacting an inactive thread is allowed but discouraged unless it completed work \
    in the last 15 minutes.";
/// How long a conversation has just worked, in milliseconds.
const RECENT: i64 = 15 * 60_000;

/// The name of a machine as one word.
pub fn dashed(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join("-")
}

/// What to type to reach a conversation: its id, with its machine before it where that is another one. No list has one
/// that was put away, by which the name of its machine would be known: that one gets the whole id.
pub fn short(one: &Contact, own: &str) -> String {
    match one.away {
        _ if one.core_id == own => one.thread_id.to_string(),
        Some(_) => format!("{}/{}", one.core_id, one.thread_id),
        None => format!("{}/{}", dashed(&one.machine), one.thread_id),
    }
}

pub fn is_active(status: ThreadStatus) -> bool {
    matches!(status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting)
}

pub fn is_inactive(one: &Contact) -> bool {
    let is_recent = one.last_completed_at.is_some_and(|at| (0..=RECENT).contains(&(Time::now().0 - at.0)));
    one.away.is_none() && one.status != ThreadStatus::Error && !is_active(one.status) && !is_recent
}

/// One conversation, for a core that has this id. A list warns once, under all of them.
pub fn contact(one: &Contact, own: &str) -> String {
    let fact = |text: &str| Some(text.to_string()).filter(|text| !text.is_empty());
    let never = if one.active_at.is_some() { "no completed turn" } else { "last completion unknown" };
    let facts = [
        one.project.clone(),
        fact(if one.core_id == own { "this machine" } else { &one.machine }),
        Some(format!("{} ({})", word(&one.status), if is_active(one.status) { "working" } else { "not working" })),
        fact(&one.agent),
        one.branch.clone(),
        one.active_at.map(|at| format!("active {}", ago(at))),
        Some(one.last_completed_at.map_or(never.into(), |at| format!("last completed {}", ago(at)))),
        one.away.map(|away| match away {
            Away::Done => "done: to read only".into(),
            Away::Archived => "archived: to read only".into(),
            Away::Deleted => "deleted: to read only".into(),
        }),
        one.paused.then(|| "coordination paused".into()),
        (one.project_archived && one.away.is_none()).then(|| "project archived; delivery will restore it".into()),
    ];
    let facts = facts.into_iter().flatten().filter(|fact| !fact.is_empty()).collect::<Vec<_>>().join(", ");
    let mut line = format!("{}  {}  ({facts})", short(one, own), json!(one.title));
    if !one.resources.is_empty() {
        line += &format!("\n    resources: {}", one.resources);
    }
    if one.status == ThreadStatus::Error && one.away.is_none() {
        // What it was at is unfinished, unlike one that is only done.
        line += "\n    note: its last turn failed; a message wakes it to resume.";
    }
    line
}

/// The same for whoever is about to write to it.
pub fn recipient(one: &Contact, own: &str) -> String {
    let warning = if is_inactive(one) { format!("\n    {INACTIVE}") } else { String::new() };
    contact(one, own) + &warning
}

pub fn ago(at: Time) -> String {
    let seconds = ((Time::now().0 - at.0).max(0) + 500) / 1000;
    let (count, unit) = match seconds {
        0..60 => (seconds, 's'),
        60..3600 => ((seconds + 30) / 60, 'm'),
        3600..86_400 => ((seconds + 1800) / 3600, 'h'),
        _ => ((seconds + 43_200) / 86_400, 'd'),
    };
    format!("{count}{unit} ago")
}

/// `2026-12-22 10:00`.
pub fn clock(at: Time) -> String {
    at.iso()[..16].replace('T', " ")
}

/// Under the line that it belongs to.
pub fn under(text: &str) -> String {
    format!("\n    {}", text.replace('\n', "\n    "))
}

fn relation(relation: Relation) -> &'static str {
    match relation {
        Relation::Starter => "started this thread",
        Relation::Started => "you started it",
        Relation::Parent => "your parent",
        Relation::Child => "your subagent",
        Relation::Resident => "a personal mochi",
        Relation::Project => "same project",
        Relation::OtherProject => "other project",
        Relation::Machine => "other machine",
    }
}

pub fn letter(Seen { letter, relation: is }: &Seen, own: &Address) -> String {
    let Letter { from, to, .. } = letter;
    let (way, other) = if to == own {
        let machine = (from.core_id != own.core_id).then(|| format!("on {}", from.machine));
        let contact = letter.contact.as_ref().map(|contact| format!("contact {}, not your user", contact.name));
        let facts = [from.project.clone(), machine, contact, is.map(relation).map(Into::into)];
        ("<-", ("from", &from.thread_id, &from.title, facts.into_iter().flatten().collect::<Vec<_>>()))
    } else {
        ("->", ("to", &to.thread_id, &letter.to_title, is.map(relation).map(Into::into).into_iter().collect()))
    };
    let (side, thread, title, facts): (&str, &End, &String, Vec<String>) = other;
    let facts = if facts.is_empty() { String::new() } else { format!(" ({})", facts.join(", ")) };
    let state = match (letter.status, &letter.error) {
        (LetterStatus::Delivered | LetterStatus::Received, _) => String::new(),
        (status, Some(error)) => format!(" [{}: {error}]", word(&status)),
        (status, None) => format!(" [{}]", word(&status)),
    };
    let head = format!("{} {way} {side} {thread} {}{facts}", clock(letter.created_at), json!(title));
    format!("{head} (id {}){state}{}", letter.id, under(&letter.text))
}

/// As one word of a shell: another machine chose an id, and what is printed here is run as it is.
pub fn shell(word: &str) -> String {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "_.:-".contains(letter);
    if !word.is_empty() && word.chars().all(is_plain) {
        word.into()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::{ago, clock, shell};
    use api::Time;

    #[test]
    fn a_time_is_told_as_a_person_does() {
        let before = |seconds: i64| ago(Time(Time::now().0 - seconds * 1000));
        for (seconds, told) in [(5, "5s ago"), (89, "1m ago"), (91, "2m ago"), (5500, "2h ago"), (200_000, "2d ago")] {
            assert_eq!(before(seconds), told);
        }
        assert_eq!(clock(Time(0)), "1970-01-01 00:00");
    }

    #[test]
    fn an_id_is_one_word_of_a_shell() {
        assert_eq!(shell("msg_1.a:b-c"), "msg_1.a:b-c");
        assert_eq!(shell("@thr_x"), "'@thr_x'");
        assert_eq!(shell("a'; rm"), r"'a'\''; rm'");
    }
}
