//! What the agent of a mochi is told once it lives on another machine.

use super::away;
use crate::{
    moves::{PLAIN, parcel::Parcel},
    words,
};
use api::{
    Time,
    moves::{Contents, Left},
};
use host::OS;

/// What came, what did not, and what to look at first. `os` is the system of the machine it left, if that one says it.
pub fn note(parcel: &Parcel, (from, os): (&str, Option<&str>), to: &str, at: Time, brain: Contents) -> String {
    let machine = from.trim().to_lowercase().replace(' ', "-");
    let mut said = vec![format!("You moved from {from} to {to} on {}.", at.iso())];
    said.push(match &parcel.left {
        Some(_) => format!(
            "Your whole brain folder came with you, byte for byte: {} ({}, {}). Your routines and the end of your \
             conversation came with you too.",
            and(&parts(brain)),
            counted(brain.files as u64, "file"),
            size(brain.bytes)
        ),
        None => format!(
            "Your memory and rules ({}), your routines and the end of your conversation came with you. {from} runs an \
             older Boite, so any other file of your brain (notebooks, skills, open list) stayed there, in your old \
             brain folder.",
            PLAIN.join(", ")
        ),
    });
    said.push(format!("The projects of {from} are reached as {machine}/<project> through the group."));
    match &parcel.left {
        Some(left) => said.extend(stayed(left, from, &machine, os)),
        None => said.push(format!("Your triggers and mailboxes did not come: they {GONE}")),
    }
    said.push(format!(
        "Your conversations from before this move stay archived on {from}: `boite mochi recall` does not find them \
         from here."
    ));
    if let Some(left) = parcel.left.as_ref().filter(|left| !left.merged.is_empty()) {
        said.push(format!(
            "Your MEMORY.md says the conversations of {} are archived and that `boite mochi recall` finds what they \
             said: that holds on {from} only, not here. Your merge can no longer be undone; they stay archived there.",
            and(&left.merged)
        ));
    }
    said.join("\n") + "\n\n"
}

const GONE: &str = "were removed there and the mailboxes' access revoked. Set up again here those you still need, a \
    mailbox on the user's card.";

fn and(words: &[String]) -> String {
    words::and(&words.iter().map(|word| &**word).collect::<Vec<_>>())
}

fn parts(brain: Contents) -> Vec<String> {
    let mut parts = vec!["your memory and rules".to_string()];
    for (count, what) in [
        (brain.notebooks, "notebook"),
        (brain.skills, "skill"),
        (brain.runs, "checkpoint"),
        (brain.others, "other file"),
    ] {
        parts.extend((count > 0).then(|| counted(count as u64, what)));
    }
    if brain.open_items > 0 {
        parts.push(format!("your open list ({})", counted(brain.open_items as u64, "item")));
    }
    parts
}

/// What did not come, and what of that needs a look here.
fn stayed(left: &Left, from: &str, machine: &str, os: Option<&str>) -> Vec<String> {
    let some = |count: u64, what: &str, more: &str| (count > 0).then(|| format!("{}{more}", counted(count, what)));
    let desk = format!(" on your desk (watch again those you still need: `boite mochi watch {machine}/<thread-id>`)");
    let removed = " (removed there with their tokens: the owner creates new ones here)";
    let own = some(left.connectors, "connector", " (the connectors set up here apply)");
    let all = [
        some(left.triggers, "trigger", ""),
        some(left.mailboxes, "mailbox", ""),
        some(left.remote.unwrap_or_default(), "remote access", removed),
        own.map(|own| format!("your own choice of {own}")),
        some(left.decisions, "decision card", ""),
        some(left.threads, "thread", &desk),
        some(left.grants, "account grant", ""),
        some(left.apps.unwrap_or_default(), "panel app", " (make again here what you still need)"),
        some(left.messages, "older message", " of your conversation"),
        left.picture.then(|| "your picture, too large to travel".to_string()),
    ];
    let (all, mut said): (Vec<_>, _) = (all.into_iter().flatten().collect(), vec![]);
    if !all.is_empty() {
        said.push(format!("Stayed on {from}: {}.", and(&all)));
    }
    if left.triggers + left.mailboxes > 0 {
        said.push(format!("Your triggers and mailboxes {GONE}"));
    }
    if let Some(folder) = &left.work_folder {
        let (path, size) = (&folder.path, size(folder.bytes));
        let what = match folder.more {
            true => format!("more than {} files and folders, at least {size}", away::COUNTED),
            false => format!("{}, {size}", counted(folder.files, "file")),
        };
        said.push(format!("Your work folder stayed on {from}, at {path} ({what}): here you start from an empty one."));
    }
    let checks: Vec<_> = left.checks.iter().flatten().map(|name| format!("\"{name}\"")).collect();
    if !checks.is_empty() {
        let differ =
            os.filter(|os| *os != OS).map(|os| format!(" {from} runs {}, this machine {}.", named(os), named(OS)));
        said.push(format!(
            "These routines run a command written for {from}: {}. Check that it works here before their next run.{}",
            and(&checks),
            differ.unwrap_or_default()
        ));
    }
    said
}

fn named(os: &str) -> &str {
    match os {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        os => os,
    }
}

fn counted(count: u64, what: &str) -> String {
    let many = if what.ends_with(['s', 'x']) { "es" } else { "s" };
    format!("{count} {what}{}", if count == 1 { "" } else { many })
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::moves::WorkFolder;
    use serde_json::json;

    fn told(left: Option<Left>, os: &str) -> String {
        let agent =
            json!({ "providerId": "echo", "model": null, "effort": null, "speed": null, "permissionMode": "default" });
        let profile = json!({ "id": api::MochiId::new(), "name": "Ada", "domain": "", "instructions": "", "avatar": "",
            "status": "active", "selection": agent });
        let parcel = serde_json::from_value(json!({ "v": 2, "requestId": "mov_1", "profile": profile,
            "from": { "coreId": "core_1", "name": "The Attic" }, "settings": null, "brain": {}, "routines": [],
            "facts": [], "history": { "messages": [], "omitted": 0 }, "left": left }));
        note(&parcel.unwrap(), ("The Attic", Some(os)), "desk", Time(0), Contents { files: 2, ..Contents::default() })
    }

    #[test]
    fn it_hears_what_stayed_and_what_is_no_longer_so() {
        let path = "/work".to_string();
        let left = Left {
            triggers: 1,
            mailboxes: 2,
            connectors: 1,
            decisions: 1,
            threads: 3,
            merged: vec!["Bea".into(), "Cy".into()],
            work_folder: Some(WorkFolder { path, files: 19_000, bytes: 3 << 20, more: true }),
            checks: Some(vec!["Sunday".into()]),
            ..Left::default()
        };
        let all = told(Some(left), "plan9");
        for line in [
            "1 trigger, 2 mailboxes, your own choice of 1 connector",
            "1 decision card and 3 threads on your desk",
            "`boite mochi watch the-attic/<thread-id>`",
            "were removed there",
            "at /work (more than 20000 files and folders, at least 3.0 MB)",
            "\"Sunday\"",
            "The Attic runs plan9",
            "the conversations of Bea and Cy are archived",
            "Your merge can no longer be undone",
        ] {
            assert!(all.contains(line), "{line}: {all}");
        }
        let nothing = told(Some(Left::default()), OS);
        for word in ["Stayed", "removed there", "work folder", "command", " runs ", "merge", "older Boite"] {
            assert!(!nothing.contains(word), "{word}: {nothing}");
        }
        let older = told(None, OS);
        assert!(older.contains("The Attic runs an older Boite") && !older.contains("byte for byte"), "{older}");
        assert!(older.contains("Your triggers and mailboxes did not come"), "{older}");
    }
}
