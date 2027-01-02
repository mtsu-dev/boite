//! `threads ask` and `threads contacts`: the people whose Boite is linked with this one, and what is asked of them.

use super::{answers, own, patience};
use crate::{
    args::Args,
    boite::{Boite, Said, word},
    usage,
};
use anyhow::Result;
use api::letters::{Address, End};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// What to know of a request. The answer is printed as it came with `--json`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    id: String,
    status: String,
    #[serde(default)]
    core_id: String,
    #[serde(default)]
    contact: String,
    stage: Option<String>,
    reason: Option<String>,
    git_remote: Option<String>,
    target: Option<Target>,
    follow_up: Option<FollowUp>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    thread_id: End,
}

/// The conversation was in touch with that one already: the text went there as a message.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FollowUp {
    letter_id: String,
    status: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Want {
    Thread,
    Share,
}

fn wanted(args: &Args) -> Result<Option<Want>> {
    Ok(match (args.has("--new"), args.has("--share")) {
        (true, true) => usage!("--new and --share exclude each other"),
        (true, _) => Some(Want::Thread),
        (_, true) => Some(Want::Share),
        _ => None,
    })
}

pub async fn ask(boite: Boite) -> Result<Said> {
    let args = &boite.args;
    let text = boite.text(0, "threads ask needs the request text: who or what you need, and why")?;
    let target = args.text("--to");
    if let Some(to) = target
        && to.rsplit_once('/').is_none_or(|(contact, thread)| contact.is_empty() || thread.is_empty())
    {
        usage!("--to: expected <contact>/<thread-id>, got {to}");
    }
    let want = wanted(args)?;
    // Refused before it asks: a second try would ask twice.
    let seconds = if args.has("--wait") { Some(patience(&boite)?) } else { None };
    let mut params = Map::from_iter([("threadId".into(), json!(boite.thread()?)), ("text".into(), json!(text))]);
    params.extend(args.text("--contact").map(|contact| ("contact".into(), json!(contact))));
    params.extend(target.map(|to| ("target".into(), json!(to))));
    params.extend(want.map(|want| ("want".into(), json!(want))));
    let answer: Value = boite.raw("collaboration.ask", params.into()).await?;
    let request: Request = api::from_value(&answer)?;
    let (mut lines, from) = match &request.follow_up {
        Some(sent) => followed(&request, sent),
        None => (asked(&request, want), None),
    };
    let is_followed = request.follow_up.is_some();
    if let Some(seconds) = seconds.filter(|_| from.is_some() || !is_followed) {
        lines.extend(answers(&boite, from, &own(&boite).await?.own, seconds).await?.0);
    } else if !is_followed {
        lines.push(
            "The answer comes back to this thread as a message: the thread to write to with boite send, or the reason \
             for a refusal."
                .into(),
        );
    }
    Said::new(lines, &answer)
}

fn followed(request: &Request, sent: &FollowUp) -> (Vec<String>, Option<Address>) {
    let thread = request.target.as_ref().map(|target| target.thread_id.clone());
    let contact = request.contact.split_whitespace().collect::<Vec<_>>().join("-");
    let to = format!("{contact}/{}", thread.as_ref().map(ToString::to_string).unwrap_or_default());
    if request.status != "accepted" {
        return (vec![format!("not sent to {to}: {}", request.reason.as_deref().unwrap_or("rejected"))], None);
    }
    let status = sent.status.as_deref().unwrap_or("status unknown");
    let line = format!(
        "already in touch: message {} for {to} ({status}); its replies come here. Next time write with boite send \
         {to} <text>.",
        sent.letter_id
    );
    (vec![line], thread.map(|thread_id| Address { core_id: request.core_id.clone(), thread_id }))
}

fn asked(request: &Request, want: Option<Want>) -> Vec<String> {
    let Request { id, status, contact, .. } = request;
    let whom = if contact.is_empty() { String::new() } else { format!(" for {contact}") };
    let remote = request.git_remote.as_ref().map(|url| format!(" (sent with your git remote {url})"));
    let next = match (request.stage.as_deref(), want) {
        (Some("host"), _) => {
            "The group's Mochis host, where the Contacts mochi lives, has not taken it yet: it waits here and is \
             offered again for 7 days."
                .into()
        }
        (Some("bot"), _) => "It names no contact: the Contacts mochi here picks one and sends it on.".into(),
        (_, Some(Want::Share)) => format!(
            "Sent to {contact}'s Operator, which asks its owner to open a project; opening a project always waits for \
             their Accept."
        ),
        _ => format!(
            "Sent to {contact}'s Operator, which finds the thread or starts one; when {contact} does not trust this \
             owner yet, it waits for their Accept."
        ),
    };
    vec![format!("request {id}{whom}: {status}{}", remote.unwrap_or_default()), next]
}

#[derive(Deserialize)]
struct Linked {
    name: String,
    link: Value,
    projects: Vec<String>,
    #[serde(default)]
    relations: Vec<InTouch>,
}

/// A conversation of a contact that this one writes to with no new request.
#[derive(Deserialize)]
struct InTouch {
    address: String,
    title: String,
}

pub async fn contacts(boite: Boite) -> Result<Said> {
    let answer: Value = boite.raw("collaboration.contacts", json!({ "threadId": boite.thread()? })).await?;
    let mut lines = vec![];
    for Linked { name, link, projects, relations } in api::from_value::<Vec<_>>(&answer)? {
        let opened =
            if projects.is_empty() { String::new() } else { format!(", opened to you: {}", projects.join(", ")) };
        lines.push(format!("{name}  ({}{opened})", word(&link)));
        lines.extend(relations.iter().map(|InTouch { address, title }| {
            format!("  in touch: {}, write with boite send {address} <text>", json!(title))
        }));
    }
    lines.push(if lines.is_empty() { NO_CONTACT } else { HOW }.into());
    Said::new(lines, &answer)
}

const NO_CONTACT: &str = "no contact available; in Nightly and Dev builds the owner can turn on Contacts in Settings > \
    Experiments";
const HOW: &str = "Ask with boite threads ask <what you need> [--contact <name>] [--to <contact>/<thread-id>] [--new]: \
    name the contact and it goes straight to its Contacts mochi, which finds the thread or starts one, after its \
    owner's Accept when they do not trust this owner; the answer names the thread to write to with boite send. Asking \
    --to a thread you are already in touch with sends your text there at once.";
