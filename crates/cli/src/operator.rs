//! `boite contacts`: what the mochi of the contacts settles. The core refuses any other conversation, which asks it with
//! `boite threads ask`.

use crate::{
    args::Args,
    boite::{Boite, Said, word},
};
use anyhow::{Result, bail};
use api::contacts::{
    AskOwner, AskOwnerParams, Connect, ConnectParams, CutOffAccess, CutOffParams, Direction, Flag, Forward,
    ForwardParams, Judge, JudgeParams, Neighbour, NewWork, OfferProject, Outcome, ReadChat, ReadChatParams, Relation,
    Reply, ReplyParams, Request, See, ShareParams, Stage, StartWork, StartWorkParams, Switchboard, TurnDown,
    TurnDownParams, Verdict, Want, Work, WorkParams, Worked,
};
use api::threads::ThreadParams;

pub const HELP: &str = include_str!("operator/help.txt");

pub async fn contacts(boite: Boite) -> Result<Said> {
    match boite.args.words.first().map(String::as_str) {
        None | Some("view" | "list") => see(boite).await,
        Some("chat") => chat(boite).await,
        Some("reply") => reply(boite).await,
        Some("work") => work(boite).await,
        Some("forward") => forward(boite).await,
        Some("connect") => connect(boite).await,
        Some("start") => start(boite).await,
        Some("share") => share(boite).await,
        Some("ask-owner") => ask_owner(boite).await,
        Some("refuse") => refuse(boite).await,
        Some("cut") => cut(boite).await,
        Some("deliver") => judge(boite, true).await,
        Some("block") => judge(boite, false).await,
        Some(other) => bail!("contacts: unknown command {other}; boite contacts help lists them"),
    }
}

async fn see(boite: Boite) -> Result<Said> {
    let view = boite.call::<See>(ThreadParams { thread_id: boite.thread()? }).await?;
    Said::new(lines(&view), &view)
}

fn lines(Switchboard { requests, relations, flags, contacts, projects }: &Switchboard) -> Vec<String> {
    let waiting = requests.iter().filter(|one| one.status == Outcome::Pending).map(request).collect();
    let open = flags.iter().filter(|one| one.status == Verdict::Open).map(flag).collect();
    let place = |one: &api::contacts::Workplace| {
        let remote = one.git_remote.as_ref().map(|remote| format!(" {remote}")).unwrap_or_default();
        format!("  {} ({}){remote}", one.name, one.id)
    };
    [
        part("requests", waiting),
        part("relations", relations.iter().map(relation).collect()),
        part("open flags", open),
        part("contacts", contacts.iter().map(contact).collect()),
        part("projects here", projects.iter().map(place).collect()),
    ]
    .concat()
}

fn part(title: &str, lines: Vec<String>) -> Vec<String> {
    let none = lines.is_empty().then(|| "  none".to_string());
    std::iter::once(format!("{title} ({}):", lines.len())).chain(lines).chain(none).collect()
}

fn request(one: &Request) -> String {
    let from = format!("{:?} ({})", one.from.title, one.from.thread_id);
    let who = match one.direction {
        Direction::In => format!("from {}: {from}", one.contact),
        Direction::Out if one.contact.is_empty() => format!("from here: {from}"),
        Direction::Out => format!("from here: {from} to {}", one.contact),
    };
    let target = one.target.as_ref().map_or_else(String::new, |target| {
        let title = target.title.as_ref().map(|title| format!(" {title:?}")).unwrap_or_default();
        format!(" target {}{title}", target.thread_id)
    });
    let stage = match one.stage {
        Some(Stage::Owner) => "waiting on the owner",
        _ if one.approved == Some(true) => "owner said yes",
        _ => "waiting on you",
    };
    let remote = one.git_remote.as_ref().map(|remote| format!("\n    git remote: {remote}")).unwrap_or_default();
    let (way, want) = (word(&one.direction), word(&one.want.unwrap_or(Want::Share)));
    format!("{} {way} {who}, wants {want}{target} [{stage}]{remote}\n    {}", one.id, one.text.replace('\n', "\n    "))
}

fn relation(Relation { id, contact, local, remote, .. }: &Relation) -> String {
    format!("{id} {contact}: {} {:?} <-> {} {:?}", local.thread_id, local.title, remote.thread_id, remote.title)
}

fn flag(one: &Flag) -> String {
    let letter = one.letter_id.as_ref().map(|id| format!(", letter {id} held")).unwrap_or_default();
    let to = one.thread_id.as_ref().map(|id| format!(" to {id}")).unwrap_or_default();
    format!("{} {} from {}{letter}{to}: {}", one.id, word(&one.kind), one.contact, one.reason)
}

fn contact(one: &Neighbour) -> String {
    let names = |all: &[String]| if all.is_empty() { "nothing".to_string() } else { all.join(", ") };
    let through = one.held_by.as_ref().map_or_else(String::new, |machine| {
        let why = one.held_reason.as_ref().map(|why| format!(": {why}")).unwrap_or_default();
        format!(", linked through {machine}{why}")
    });
    format!(
        "  {} [{}] ({}{}{}{through}) opened to us: {}; we opened: {}",
        one.name,
        one.core_id,
        word(&one.link),
        if one.trusted { ", trusted" } else { "" },
        if one.bot { ", has a Contacts mochi" } else { "" },
        names(&one.offers),
        names(&one.granted)
    )
}

async fn chat(boite: Boite) -> Result<Said> {
    let core_id = boite.word(1, "a contact core id")?.to_string();
    let before = boite.args.words.get(2).map(|before| before.parse()).transpose()?;
    let page =
        boite.call::<ReadChat>(ReadChatParams { thread_id: boite.thread()?, core_id: core_id.clone(), before }).await?;
    let said = page.messages.iter().map(|one| {
        let who = if one.direction == Direction::In { "contact" } else { "here" };
        let chat = one.chat.as_ref().map(word).unwrap_or_default();
        format!("{} {who} {chat}: {:?}", one.seq, one.text)
    });
    let mut lines = said.collect::<Vec<_>>();
    if let Some(first) = page.messages.first().filter(|_| page.more) {
        lines.push(format!("Earlier messages: boite contacts chat {core_id} {}", first.seq));
    }
    if lines.is_empty() {
        lines.push("No shared messages.".into());
    }
    Said::new(lines, &page)
}

/// The message that asked for it, by its number.
fn mention(boite: &Boite) -> Result<i64> {
    Ok(boite.word(2, "an incoming mention number")?.parse()?)
}

async fn reply(boite: Boite) -> Result<Said> {
    let core_id = boite.word(1, "a contact core id")?.to_string();
    let (mention, text) = (mention(&boite)?, boite.rest(3, "a reply")?);
    let message = boite.call::<Reply>(ReplyParams { thread_id: boite.thread()?, core_id, mention, text }).await?;
    Said::new([format!("Chat reply {}: {}", message.seq, word(&message.status))], &message)
}

async fn work(boite: Boite) -> Result<Said> {
    let core_id = boite.word(1, "a contact core id")?.to_string();
    let (mention, project) = (mention(&boite)?, boite.word(3, "an open project")?.to_string());
    let brief = boite.rest(4, "a brief")?;
    let worked =
        boite.call::<Work>(WorkParams { thread_id: boite.thread()?, core_id, mention, project, brief }).await?;
    let line = match worked {
        Worked::Started { thread_id } => format!("Started thread {thread_id}"),
        Worked::Asked { question_id } => format!("Waiting for the owner on card {question_id}"),
    };
    Said::new([line], &worked)
}

fn id(boite: &Boite) -> Result<String> {
    boite.word(1, "a request id").map(str::to_string)
}

/// `<contact>` or `<contact>/<one of its>`.
fn split(named: &str) -> (String, Option<String>) {
    match named.split_once('/') {
        Some((contact, one)) => (contact.into(), Some(one.to_string()).filter(|one| !one.is_empty())),
        None => (named.into(), None),
    }
}

/// What may follow, and is left out when nothing does.
fn note(args: &Args, from: usize) -> Option<String> {
    args.words.get(from..).map(|words| words.join(" ")).filter(|note| !note.trim().is_empty())
}

async fn forward(boite: Boite) -> Result<Said> {
    let id = id(&boite)?;
    let (contact, target) = split(boite.word(2, "a contact, or <contact>/<thread-id>")?);
    let text = note(&boite.args, 3);
    let asked = ForwardParams { thread_id: boite.thread()?, id, contact, text, target, want: None };
    let sent = boite.call::<Forward>(asked).await?;
    let line = format!(
        "{}: sent to {}; its Contacts mochi answers, and the answer reaches the asking thread",
        sent.id, sent.contact
    );
    Said::new([line], &sent)
}

async fn connect(boite: Boite) -> Result<Said> {
    let target = boite.word(2, "a thread id here")?.parse().map_err(anyhow::Error::msg)?;
    let made = boite.call::<Connect>(ConnectParams { thread_id: boite.thread()?, id: id(&boite)?, target }).await?;
    let relation = made.relation.as_ref().map_or("", |relation| &relation.id);
    let line = format!("{}: relation {relation} made; both threads were told how to write to each other", made.id);
    Said::new([line], &made)
}

/// A conversation to start: its project is the word at `at`, and its brief all that follow.
fn new_work(boite: &Boite, at: usize) -> Result<NewWork> {
    let text = |name| boite.args.text(name).map(str::to_string);
    Ok(NewWork {
        project: boite.word(at, "a project")?.into(),
        brief: boite.rest(at + 1, "a brief for the new thread")?,
        model: text("--model"),
        effort: text("--effort"),
        worktree: boite.args.has("--worktree").then_some(true),
    })
}

async fn start(boite: Boite) -> Result<Said> {
    let (id, work) = (id(&boite)?, new_work(&boite, 2)?);
    let line = format!("{id}: thread ");
    let started = boite.call::<StartWork>(StartWorkParams { thread_id: boite.thread()?, id, work }).await?;
    Said::new([line + &format!("{} started, in relation with the asking thread", started.thread_id)], &started)
}

async fn share(boite: Boite) -> Result<Said> {
    let (id, project) = (id(&boite)?, boite.word(2, "a project")?.to_string());
    let reason = boite.rest(3, "the reason the owner reads")?;
    let card = boite.call::<OfferProject>(ShareParams { thread_id: boite.thread()?, id, project, reason }).await?;
    let line = format!(
        "card {} asks the owner; only the owner's Yes opens the project. The answer comes back to this thread.",
        card.question_id
    );
    Said::new([line], &card)
}

async fn ask_owner(boite: Boite) -> Result<Said> {
    let (thread_id, id) = (boite.thread()?, id(&boite)?);
    let bare = AskOwnerParams { thread_id, id, text: None, connect: None, start: None };
    let asked = match boite.args.words.get(2).map(String::as_str) {
        Some("connect") => {
            let thread = boite.word(3, "a thread id here")?.parse().map_err(anyhow::Error::msg)?;
            AskOwnerParams { connect: Some(thread), text: note(&boite.args, 4), ..bare }
        }
        Some("start") => AskOwnerParams { start: Some(new_work(&boite, 3)?), ..bare },
        _ => {
            let text = boite.rest(2, "connect <thread-id>, start <project> <brief>, or a question")?;
            AskOwnerParams { text: Some(text), ..bare }
        }
    };
    let is_plan = asked.connect.is_some() || asked.start.is_some();
    let card = boite.call::<AskOwner>(asked).await?;
    let does = if is_plan {
        "shows the owner your plan. Their Accept runs it as written; you do nothing more."
    } else {
        "asks the owner. The answer comes back to this thread."
    };
    Said::new([format!("card {} {does}", card.question_id)], &card)
}

async fn refuse(boite: Boite) -> Result<Said> {
    let (id, reason) = (id(&boite)?, boite.rest(2, "the reason the asking agent reads")?);
    let refused = boite.call::<TurnDown>(TurnDownParams { thread_id: boite.thread()?, id, reason }).await?;
    Said::new([format!("{}: refused", refused.id)], &refused)
}

async fn cut(boite: Boite) -> Result<Said> {
    let (contact, relation) = split(boite.word(1, "a contact, or <contact>/<relation-id>")?);
    let (reason, project) = (boite.rest(2, "a reason")?, boite.args.text("--project").map(str::to_string));
    let asked = CutOffParams { thread_id: boite.thread()?, contact, relation, project, reason };
    let done = boite.call::<CutOffAccess>(asked).await?;
    Said::new([format!("cut: {} relation(s) ended, {} project(s) closed", done.relations, done.projects)], &done)
}

async fn judge(boite: Boite, deliver: bool) -> Result<Said> {
    let id = boite.word(1, "a flag id")?.to_string();
    let reason = if deliver { note(&boite.args, 2) } else { Some(boite.rest(2, "a reason")?) };
    let flag = boite.call::<Judge>(JudgeParams { thread_id: boite.thread()?, id, deliver, reason }).await?;
    Said::new([format!("{}: {}", flag.id, word(&flag.status))], &flag)
}
