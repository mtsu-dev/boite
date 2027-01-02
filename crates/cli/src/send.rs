//! `boite send <to> <text>`: the one word an agent writes to another conversation with, so its guides name one command.
//! The address picks the way:
//! - the id of a message that came here: the answer to it, by the way it came;
//! - its parent or a child: a letter of the team, which also answers the question a child waits on;
//! - for a mochi, a conversation of its projects: a direction;
//! - any other: an ordinary letter.

use crate::{
    boite::{Boite, Said, refused},
    delegate::told::receipt,
    talk::{self, goes_by},
    thread::{self, Target},
    usage,
};
use anyhow::{Context, Result};
use api::{
    Problem, ThreadId, code,
    letters::{Letter, NEVER},
    residents::View,
    team::{Child, Get, Send, SendParams},
    threads::ThreadParams,
};

pub async fn send(boite: Boite) -> Result<Said> {
    let missing = "send needs an address: a thread id, <machine>/<thread-id>, a subagent, your parent or a message id";
    let is_one = |word: &&String| !word.trim().trim_start_matches('@').is_empty();
    let Some(typed) = boite.args.words.first().filter(is_one).cloned() else { usage!("{missing}") };
    let text = boite.text(1, "send needs message text after the address")?;
    if boite.is_owner() {
        return thread::send(boite).await;
    }
    let (bare, thread_id) = (typed.strip_prefix('@').unwrap_or(&typed), boite.thread()?);
    if !bare.contains('/') && !bare.starts_with("thr_") {
        return answer(&boite, bare, text).await;
    }
    let own = talk::own(&boite).await?.own.core_id;
    let (machine, id) = match bare.rsplit_once('/') {
        Some((machine, id)) if !is_here(machine, &own) => (Some(machine), id),
        Some((_, id)) => (None, id),
        None => (None, bare),
    };
    let Ok(target) = id.parse::<ThreadId>() else { return talk::write(&boite, &typed, text).await };
    // Only the core knows who is of its team: a letter to another is refused, and goes the ordinary way. One of another
    // machine is a child there by its name, so that a wrong machine never reaches a child here.
    let is_child = match machine {
        None => true,
        Some(machine) => {
            let team = boite.call::<Get>(ThreadParams { thread_id }).await?.agents;
            let is_there = |child: &Child| child.machine.as_ref().is_some_and(|there| goes_by(&there.name, machine));
            let mut there = team.iter().filter(|child| is_there(child));
            there.any(|child| child.thread.read().is_ok_and(|thread| thread.id == target))
        }
    };
    if is_child {
        let params = SendParams { thread_id, to_thread_id: target, text: text.clone(), request_id: boite.request_id() };
        match boite.ask::<Send>(&params).await {
            Err(problem) if is_no_relative(&problem, target) => {}
            sent => {
                let letter = sent.map_err(refused)?;
                return Said::new(receipt(&letter), &letter);
            }
        }
    }
    if is_ward(&boite, target, machine).await? {
        return thread::write(&boite, Target { id: target, machine: machine.map(Into::into) }, text).await;
    }
    talk::write(&boite, &typed, text).await
}

fn is_here(machine: &str, own: &str) -> bool {
    let is_start = machine.len() >= 6 && machine.bytes().all(|byte| byte.is_ascii_hexdigit());
    machine == "here" || (is_start && own.starts_with(machine))
}

fn is_no_relative(problem: &Problem, target: ThreadId) -> bool {
    let names = |field: &str, value: &str| {
        problem.data.as_ref().and_then(|data| data[field].as_str()).is_some_and(|told| told == value)
    };
    match problem.code {
        code::REFUSED => names("field", "toThreadId"),
        code::NOT_FOUND => names("threadId", target.as_str()),
        _ => false,
    }
}

async fn answer(boite: &Boite, id: &str, text: String) -> Result<Said> {
    let thread_id = boite.thread()?;
    // Those of its team are among the others too: only what the team wrote has no end there.
    let mail = boite.call::<Get>(ThreadParams { thread_id }).await?.messages;
    let is_it = |letter: &&Letter| letter.id == id && letter.to.thread_id.thread() == Some(thread_id);
    let Some(letter) = mail.iter().filter(is_it).find(|letter| letter.expires_at == NEVER) else {
        let talk = talk::own(boite).await?;
        if talk.messages.iter().any(|seen| seen.letter.id == id && seen.letter.to == talk.own) {
            return talk::answer(boite, id, text).await;
        }
        usage!("send {id}: no message with this id came to this thread; boite threads inbox lists them");
    };
    let to_thread_id = letter.from.thread_id.thread().context("nobody of this machine wrote it")?;
    let params = SendParams { thread_id, to_thread_id, text, request_id: boite.request_id() };
    let sent = boite.call::<Send>(params).await?;
    Said::new(receipt(&sent), &sent)
}

/// Whether a mochi steers this conversation as one of its projects: any of this machine, whose core knows its projects,
/// and on another machine one of a project it holds there. The conversation of another mochi, or of a contact, gets an
/// ordinary letter.
async fn is_ward(boite: &Boite, target: ThreadId, machine: Option<&str>) -> Result<bool> {
    let params = ThreadParams { thread_id: boite.thread()? };
    let view = boite.call::<View>(params).await?;
    let Some(machine) = machine.filter(|_| view.agent_id.is_some()) else { return Ok(view.agent_id.is_some()) };
    let there = |machine_of: &Option<String>| machine_of.as_ref().is_some_and(|name| goes_by(name, machine));
    let wards: Vec<_> = view.projects.iter().filter(|ward| there(&ward.machine)).collect();
    if wards.is_empty() {
        return Ok(false);
    }
    let found = talk::within_reach(boite, Some(format!("{machine}/{target}"))).await?.agents;
    let one = found.iter().find(|one| one.thread_id == target && goes_by(&one.machine, machine));
    // One that is not listed may still be of a project it holds there.
    let own = |name: &str| name.split_once('/').map_or(name, |(_, name)| name).to_string();
    Ok(one.is_none_or(|one| wards.iter().any(|ward| one.project.as_ref() == Some(&own(&ward.name)))))
}
