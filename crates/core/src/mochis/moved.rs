//! What the agent of a mochi is told once it lives on another machine.

use crate::moves::parcel::Parcel;
use api::{
    Time,
    moves::{Contents, Left},
};

/// What came, what did not, and what to look at first.
pub fn note(parcel: &Parcel, from: &str, to: &str, at: Time, brain: Contents) -> String {
    let left = parcel.left.clone().unwrap_or_default();
    let machine = from.trim().to_lowercase().replace(' ', "-");
    let mut said = vec![
        format!("You moved from {from} to {to} on {}.", at.iso()),
        format!(
            "Your whole brain folder came with you, byte for byte: {} ({}, {}). Your routines and the end of your \
             conversation came with you too.",
            parts(brain).join(", "),
            counted(brain.files as u64, "file"),
            size(brain.bytes)
        ),
        format!("The projects of {from} are reached as {machine}/<project> through the group."),
    ];
    let stayed = stayed(&left, &machine);
    if !stayed.is_empty() {
        said.push(format!("Stayed on {from}: {}.", stayed.join("; ")));
    }
    if left.triggers + left.mailboxes > 0 {
        said.push(
            "Your triggers and mailboxes were removed there: set up again here those you still need, a mailbox on \
             the user's card."
                .into(),
        );
    }
    if let Some(folder) = &left.work_folder {
        let (more, files) = (if folder.more { "more than " } else { "" }, counted(folder.files, "file"));
        let (path, size) = (&folder.path, size(folder.bytes));
        said.push(format!(
            "Your work folder stayed on {from}, at {path} ({more}{files}, {size}): here you start from an empty one."
        ));
    }
    let checks: Vec<_> = left.checks.iter().flatten().map(|name| format!("\"{name}\"")).collect();
    if !checks.is_empty() {
        said.push(format!(
            "These routines run a command written for {from}: {}. Check that it works here before their next run.",
            checks.join(", ")
        ));
    }
    said.push(format!(
        "Your conversations from before this move stay archived on {from}: `boite mochi recall` does not find them \
         from here."
    ));
    said.join("\n") + "\n\n"
}

fn parts(brain: Contents) -> Vec<String> {
    let counts = [
        (brain.notebooks, "notebook"),
        (brain.skills, "skill"),
        (brain.runs, "checkpoint"),
        (brain.others, "other file"),
    ];
    let mut parts = vec!["your memory and rules".to_string()];
    parts.extend(counts.iter().filter(|(count, _)| *count > 0).map(|(count, what)| counted(*count as u64, what)));
    if brain.open_items > 0 {
        parts.push(format!("your open list ({})", counted(brain.open_items as u64, "item")));
    }
    parts
}

fn stayed(left: &Left, machine: &str) -> Vec<String> {
    let some = |count: u64, what: &str, more: &str| (count > 0).then(|| format!("{}{more}", counted(count, what)));
    let desk = format!(" on your desk (watch again those you still need: `boite mochi watch {machine}/<thread-id>`)");
    let removed = " (removed there with their tokens: the owner creates new ones here)";
    let connectors = " you were given or refused there (those set up here apply)";
    let all = [
        some(left.triggers, "trigger", ""),
        some(left.mailboxes, "mailbox", ""),
        some(left.connectors, "connector", connectors),
        some(left.decisions, "decision card", ""),
        some(left.remote.unwrap_or_default(), "remote access", removed),
        some(left.threads, "thread", &desk),
        some(left.grants, "account grant", ""),
        some(left.messages, "older message", " of your conversation"),
        left.picture.then(|| "your picture, too large to travel".to_string()),
    ];
    all.into_iter().flatten().collect()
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
