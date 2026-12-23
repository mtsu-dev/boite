//! What an agent does from a terminal with the contacts of its owner: other people, each with a Boite.

use crate::{
    boite::{Boite, Said, word},
    talk::{answers, dashed, heard},
};
use anyhow::{Result, bail};
use api::{
    contacts::{AskParams, Listed, Outcome, Request, Stage, Want},
    letters::Address,
    talk::{Ask, People},
    threads::ThreadParams,
};

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let contacts = boite.call::<People>(ThreadParams { thread_id: boite.thread()? }).await?;
    let mut lines = contacts.iter().flat_map(shown).collect::<Vec<_>>();
    lines.push(if contacts.is_empty() {
        "no contact available; the owner turns Contacts on in Settings > Experiments".into()
    } else {
        "Ask with boite threads ask <what you need> [--contact <name>] [--to <contact>/<thread-id>] [--new]: name the \
         contact and it goes straight to it, which finds the thread or starts one, after its owner's Accept when they do \
         not trust this owner; the answer names the thread to write to with boite send. Asking --to a thread you are \
         already in touch with sends your text there at once."
            .into()
    });
    Said::new(lines, &contacts)
}

/// A conversation it is in touch with is written to as it is, with no new request.
fn shown(contact: &Listed) -> Vec<String> {
    let open = match contact.projects.join(", ") {
        projects if projects.is_empty() => String::new(),
        projects => format!(", opened to you: {projects}"),
    };
    let mut lines = vec![format!("{}  ({}{open})", contact.name, word(&contact.link))];
    lines.extend(contact.relations.iter().flatten().map(|one| {
        let title = &one.title;
        format!("  in touch: {title:?}, write with boite send {} <text>", one.address)
    }));
    lines
}

pub async fn ask(boite: Boite) -> Result<Said> {
    let text = boite.rest(0, "the request text: who or what you need, and why")?;
    let want = match (boite.args.has("--new"), boite.args.has("--share")) {
        (true, true) => bail!("--new and --share exclude each other"),
        (true, false) => Some(Want::Thread),
        (false, true) => Some(Want::Share),
        (false, false) => None,
    };
    let target = boite.args.text("--to").map(str::to_string);
    if let Some(to) = &target
        && to.rsplit_once('/').is_none_or(|(contact, thread)| contact.is_empty() || thread.is_empty())
    {
        bail!("--to: expected <contact>/<thread-id>, got {to}");
    }
    let contact = boite.args.text("--contact").map(str::to_string);
    let request = boite.call::<Ask>(AskParams { thread_id: boite.thread()?, contact, text, target, want }).await?;
    let (mut lines, from) = if request.follow_up.is_some() { went(&request) } else { (filed(&request), None) };
    let is_refused = request.follow_up.is_some() && request.status != Outcome::Accepted;
    if boite.args.has("--wait") && !is_refused {
        lines.extend(heard(&answers(&boite, from).await?));
    } else if request.follow_up.is_none() {
        lines.push(
            "The answer comes back to this thread as a message: the thread to write to with boite send, or the reason \
             for a refusal."
                .into(),
        );
    }
    Said::new(lines, &request)
}

/// The two were in touch: the text went as a letter, and whoever has it is who answers.
fn went(request: &Request) -> (Vec<String>, Option<Address>) {
    let thread = request.target.as_ref().map(|target| target.thread_id.clone());
    let to = format!("{}/{}", dashed(&request.contact), thread.as_ref().map_or("", |id| id.as_str()));
    if request.status != Outcome::Accepted {
        let why = request.reason.as_deref().unwrap_or("rejected");
        return (vec![format!("not sent to {to}: {why}")], None);
    }
    let sent = request.follow_up.as_ref();
    let status = sent.and_then(|sent| sent.status).map_or_else(|| "status unknown".into(), |status| word(&status));
    let id = sent.map_or("", |sent| &sent.letter_id);
    let line = format!(
        "already in touch: message {id} for {to} ({status}); its replies come here. Next time write with boite send {to} \
         <text>."
    );
    (vec![line], thread.map(|thread_id| Address { core_id: request.core_id.clone(), thread_id }))
}

fn filed(request: &Request) -> Vec<String> {
    let who = &request.contact;
    let to = if who.is_empty() { String::new() } else { format!(" for {who}") };
    let with = request.git_remote.as_ref().map(|remote| format!(" (sent with your git remote {remote})"));
    let next = match (request.stage, request.want) {
        (Some(Stage::Host), _) => {
            "The group's Mochis host, where the Contacts mochi lives, has not taken it yet: it waits here and is offered \
             again for 7 days."
                .into()
        }
        (Some(Stage::Bot), _) => "It names no contact: the Contacts mochi here picks one and sends it on.".into(),
        (Some(Stage::Owner) | None, Some(Want::Share)) => {
            format!("Sent to {who}, whose owner opens a project; opening a project always waits for their Accept.")
        }
        (Some(Stage::Owner) | None, Some(Want::Talk | Want::Thread) | None) => format!(
            "Sent to {who}, which finds the thread or starts one; when {who} does not trust this owner yet, it waits \
             for their Accept."
        ),
    };
    vec![format!("request {}{to}: {}{}", request.id, word(&request.status), with.unwrap_or_default()), next]
}
