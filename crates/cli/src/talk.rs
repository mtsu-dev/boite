//! What an agent does from a terminal with its own conversation, and with those of others.

use crate::{
    boite::{Boite, Said, word},
    delegate::context,
    resident,
};
use anyhow::{Result, bail};
use api::{
    ThreadId, Time,
    agent::{Applies, Finish, FinishParams, Leaves, ModelSet, SetModel, SpawnThread},
    letters::{Address, Correspondent, End, HERE, Letter, LetterStatus},
    moves::{AgentMove, AgentMoveParams, Propose, ProposeParams, When},
    talk::{
        Archived, Contact, Get, ListArchived, ListContacts, Page, Read, ReadParams, Search, SearchParams, Seen, Send,
        SendParams, Unarchive, UnarchiveParams, Wait, WaitParams,
    },
    threads::{Archive, ThreadParams, ThreadStatus},
};
use serde_json::json;

/// How long a command waits for an answer, in seconds.
const PATIENCE: u64 = 90;

fn of(boite: &Boite) -> Result<ThreadParams> {
    Ok(ThreadParams { thread_id: boite.thread()? })
}

/// `@thr_x`, as a message names a conversation, or its bare id.
fn named(typed: &str) -> Result<ThreadId> {
    typed.trim_start_matches('@').parse().map_err(anyhow::Error::msg)
}

/// The same at another person's group, where the machine it is at may follow it after a `~`.
fn end(typed: &str) -> Result<End> {
    named(typed.split('~').next().unwrap_or(typed))?;
    typed.parse().map_err(anyhow::Error::msg)
}

/// A conversation as it is typed: its id, with its machine and a `/` before it where that is another one.
async fn address(boite: &Boite, typed: &str) -> Result<Address> {
    let typed = typed.trim_start_matches('@');
    let (machine, id) = typed.rsplit_once('/').map_or((None, typed), |(machine, id)| (Some(machine), id));
    let thread_id = end(id)?;
    let Some(machine) = machine else { return Ok(Address { core_id: HERE.into(), thread_id }) };
    if machine.len() == 64 {
        return Ok(Address { core_id: machine.into(), thread_id });
    }
    let found = boite.call::<ListContacts>(of(boite)?).await?.agents;
    match found.into_iter().find(|one| one.thread_id == thread_id && is_at(one, machine)) {
        Some(Contact { core_id, .. }) => Ok(Address { core_id, thread_id }),
        None => bail!("{typed}: no thread within reach has this address; boite threads lists them"),
    }
}

pub fn dashed(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Whether a conversation is at the machine that has this name, or whose id starts like this.
fn is_at(contact: &Contact, machine: &str) -> bool {
    let is_named = contact.core_id != HERE && dashed(&contact.machine).eq_ignore_ascii_case(&dashed(machine));
    is_named || (machine.len() >= 6 && contact.core_id.starts_with(machine))
}

fn shown(core: &str, machine: &str, id: &End) -> String {
    if core == HERE { id.to_string() } else { format!("{}/{id}", dashed(machine)) }
}

pub async fn done(boite: Boite) -> Result<Said> {
    let thread_id = boite.thread()?;
    if boite.args.words.first().map(|typed| named(typed)).transpose()?.is_some_and(|id| id != thread_id) {
        bail!("an agent speaks for its own thread only");
    }
    let now = boite.args.has("--now");
    let done = boite.call::<Finish>(FinishParams { thread_id, now: now.then_some(true) }).await?;
    let line = match done.when {
        Leaves::TurnEnd if now => "This thread goes to Done when this turn ends, read or not; the user can restore it.",
        Leaves::TurnEnd => {
            "This thread goes to Done when this turn ends, or once the user has read your answer if they have not yet; \
             the user can restore it."
        }
        Leaves::Read => "This thread goes to Done once the user has read your answer; the user can restore it.",
        Leaves::Done => "This thread is in Done; the user can restore it.",
    };
    Said::new([line.into()], &done)
}

pub async fn new(boite: Boite) -> Result<Said> {
    let params = json!({
        "threadId": boite.thread()?, "project": boite.word(0, "a project: boite projects lists them")?,
        "prompt": boite.rest(1, "a brief after the project")?, "requestId": boite.request_id(),
        "title": boite.args.text("--title"), "worktree": boite.args.has("--worktree"),
        "model": boite.args.text("--model"), "effort": boite.args.text("--effort"),
        "speed": boite.args.text("--speed"), "context": context(&boite.args)?,
        "machine": boite.args.text("--machine"),
    });
    let spawned = boite.call::<SpawnThread>(serde_json::from_value(params)?).await?;
    let thread = spawned.thread.read()?;
    let mut lines = vec![
        format!("thread: {}", thread.id),
        format!("title: {}", thread.title),
        format!("project: {}", spawned.project),
    ];
    lines.extend(spawned.machine.iter().map(|machine| format!("machine: {machine}")));
    lines.push(format!("cwd: {}", thread.cwd));
    lines.extend(thread.branch.as_ref().map(|branch| format!("branch: {branch}")));
    lines.push(format!("agent: {} {}", thread.provider_id, thread.model.as_deref().unwrap_or("default")));
    let there = spawned.machine.as_ref().map(|machine| format!("{machine}/")).unwrap_or_default();
    lines.push(format!(
        "Its first answer comes back to you as a message; do not poll. boite send {there}{} <text> steers it.",
        thread.id
    ));
    Said::new(lines, &spawned)
}

/// `--thread` names the conversation to change here, and not the one that speaks.
pub async fn model(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let Some(source) = boite.agent else { bail!("thread model is for an agent: the owner picks a model in the app") };
    let params = json!({
        "threadId": source, "target": boite.args.text("--thread"), "model": boite.args.words.first(),
        "account": boite.args.text("--account"), "effort": boite.args.text("--effort"),
        "now": boite.args.has("--now").then_some(true),
    });
    let set = boite.call::<SetModel>(serde_json::from_value(params)?).await?;
    let or = |value: &Option<String>, other: &str| value.clone().unwrap_or_else(|| other.into());
    let (pick, provider) = (&set.pick, &set.provider_id);
    let line = format!(
        "{} {provider}/{} effort={} speed={}",
        set.thread_id,
        or(&pick.model, "default"),
        or(&pick.effort, "default"),
        or(&pick.speed, "standard")
    );
    Said::new([line, applies(&set, source)], &set)
}

pub async fn go(boite: Boite) -> Result<Said> {
    let words = &boite.args.words;
    // The one it names last, for the owner and for a mochi that leads it.
    let other = words.last().filter(|_| words.len() > 1).and_then(|word| word.parse::<ThreadId>().ok());
    if let Some(other) = other.filter(|other| boite.agent != Some(*other)) {
        return resident::go(&boite, &words[..words.len() - 1].join(" "), other).await;
    }
    let Some(own) = boite.agent else { bail!("thread move takes a project, then a thread id") };
    let moved =
        boite.call::<AgentMove>(AgentMoveParams { thread_id: own, project: boite.rest(0, "a project")? }).await?;
    let place = format!("{} ({})", moved.project, moved.project_path);
    let folder = moved.cwd.clone().unwrap_or_else(|| format!("a new folder of {}", moved.project_path));
    let background = if moved.stops_background { " Background work stops then." } else { "" };
    let line = match moved.when {
        When::TurnEnd => format!("Moves to {place} when this turn ends; the next turn starts in {folder}.{background}"),
        When::Done => format!("Moved to {place}; the next turn starts in {folder}.{background}"),
    };
    Said::new([line], &moved)
}

pub async fn propose_move(boite: Boite) -> Result<Said> {
    let params = ProposeParams { thread_id: boite.thread()?, reason: boite.rest(0, "a reason")? };
    let done = boite.call::<Propose>(params).await?;
    Said::new(["Move proposed. The owner chooses the destination in the thread.".into()], &done)
}

fn applies(set: &ModelSet, source: ThreadId) -> String {
    // Of the agent it has now, which may not be the one it goes to.
    let old = set.running.as_ref().map(|pick| {
        let (model, effort) = (pick.model.as_deref().unwrap_or("default"), pick.effort.as_deref().unwrap_or("default"));
        format!("{model} ({effort} effort)")
    });
    match (set.when, &old) {
        (Applies::Current, _) => "current".into(),
        (Applies::Unchanged, _) => "unchanged".into(),
        (Applies::Now, None) if set.asked.is_none() => "Switched now: its next turn runs on the new model.".into(),
        (Applies::Now, _) => {
            let stop = match &old {
                Some(old) => format!(
                    "its running turn stops (it runs on {old} until then) and it continues on the new model with a note"
                ),
                None => "it switches".into(),
            };
            let asked = "Waiting for the owner's approval in this conversation; then ";
            let sentence = if set.asked.is_some() { format!("{asked}{stop}") } else { stop.replacen("its", "Its", 1) };
            format!("{sentence}. Do not wait or retry.")
        }
        (Applies::TurnEnd, old) if set.thread_id == source => format!(
            "Applies from your next turn, once this turn ends successfully and after any owner approval; this turn \
             keeps running on {}. Do not wait or retry.",
            old.as_deref().unwrap_or("the current model")
        ),
        (Applies::TurnEnd, old) => {
            let id = set.thread_id;
            let both = old
                .as_ref()
                .map_or(" ends".into(), |old| format!(" and {id}'s running turn (on {old} until then) end"));
            format!(
                "Applies once this turn{both} successfully, after any owner approval. If {id} is your subagent, --now \
                 stops its turn to switch at once. Do not wait or retry."
            )
        }
    }
}

pub async fn unarchive(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let target = named(boite.word(0, "a thread id: boite threads --archived lists them")?)?;
    let line = [format!("reopened: {target}")];
    if boite.agent.is_none() {
        let params = json!({ "threadId": target, "archived": false });
        return Said::new(line, &boite.call::<Archive>(serde_json::from_value(params)?).await?);
    }
    if let Some(said) = resident::unarchive(&boite).await? {
        return Ok(said);
    }
    let params = UnarchiveParams { thread_id: boite.thread()?, target };
    Said::new(line, &boite.call::<Unarchive>(params).await?)
}

pub async fn list(boite: Boite) -> Result<Said> {
    if boite.args.has("--archived") {
        let found = boite.call::<ListArchived>(of(&boite)?).await?;
        return Said::new(found.iter().map(archived), &found);
    }
    let mut found = boite.call::<ListContacts>(of(&boite)?).await?;
    found.agents.retain(|one| boite.args.text("--machine").is_none_or(|machine| is_at(one, machine)));
    let mut lines = found.agents.iter().map(contact).collect::<Vec<_>>();
    if lines.is_empty() {
        lines.push("no other thread is within reach".into());
    }
    lines.extend(away(&found.unavailable));
    Said::new(lines, &found)
}

fn away(machines: &[String]) -> impl Iterator<Item = String> {
    machines.iter().map(|name| format!("unavailable: {name}"))
}

fn archived(thread: &Archived) -> String {
    let away = if thread.done == Some(true) { "done" } else { "archived" };
    let project = thread.project.as_ref().map(|name| format!(" project={name:?}")).unwrap_or_default();
    format!("{} {away} {:?}{project}", thread.id, thread.title)
}

fn contact(contact: &Contact) -> String {
    let works = matches!(contact.status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting);
    let mut facts = vec![
        contact.project.clone().unwrap_or_default(),
        if contact.core_id == HERE { String::new() } else { format!("on {}", contact.machine) },
        format!("{} ({})", word(&contact.status), if works { "working" } else { "not working" }),
        contact.agent.clone(),
        contact.branch.clone().unwrap_or_default(),
        format!("active {}", ago(contact.active_at)),
        contact.last_completed_at.map_or("no completed turn".into(), |at| format!("last completed {}", ago(at))),
    ];
    facts.extend(contact.paused.then(|| "coordination paused".into()));
    facts.extend(contact.project_archived.then(|| "project archived; delivery will restore it".into()));
    facts.retain(|fact| !fact.is_empty());
    let id = shown(&contact.core_id, &contact.machine, &contact.thread_id);
    let mut line = format!("{id}  {:?}  ({})", contact.title, facts.join(", "));
    if !contact.resources.is_empty() {
        line += &format!("\n    resources: {}", contact.resources);
    }
    if contact.status == ThreadStatus::Error {
        line += "\n    note: its last turn failed; a message wakes it to resume.";
    }
    line
}

pub fn ago(at: Time) -> String {
    let seconds = (Time::now().0 - at.0).max(0) / 1000;
    match seconds {
        0..60 => format!("{seconds}s ago"),
        60..3600 => format!("{}m ago", seconds / 60),
        3600..86_400 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

pub async fn find(boite: Boite) -> Result<Said> {
    let query = boite.rest(0, "words to look for")?;
    let mut found = boite.call::<Search>(SearchParams { thread_id: boite.thread()?, query: query.clone() }).await?;
    found.matches.retain(|one| boite.args.text("--machine").is_none_or(|machine| is_at(&one.contact, machine)));
    let mut lines = vec![];
    for one in &found.matches {
        lines.push(format!("{}\n    matched: {}", contact(&one.contact), one.matched.join(", ")));
        lines.extend(one.excerpts.iter().map(|text| format!("    > {text}")));
    }
    if lines.is_empty() {
        lines.push(format!("no reachable thread matches {query:?}"));
    }
    lines.extend(away(&found.unavailable));
    Said::new(lines, &found)
}

pub async fn read(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let target = boite.word(0, "a thread from boite threads")?;
    let args = &boite.args;
    if args.text("--entry").is_none() && (args.has("--offset") || args.has("--tool")) {
        bail!("threads read: --offset and --tool go with --entry <id>");
    }
    let params = ReadParams {
        thread_id: boite.thread()?,
        target: address(&boite, target).await?,
        page: Page {
            limit: args.value("--last")?,
            before: args.value("--before")?.map(Time),
            entry: args.text("--entry").map(Into::into),
            offset: args.value("--offset")?,
            tool: args.text("--tool").map(Into::into),
        },
    };
    let page = boite.call::<Read>(params).await?;
    let mut lines = vec![contact(&page.contact)];
    if let (true, Some(first)) = (page.more, page.entries.first()) {
        lines.push(format!("(older entries: --before {})", first.at.0));
    }
    for entry in &page.entries {
        let tools =
            if entry.tools.is_empty() { String::new() } else { format!(" [tools: {}]", entry.tools.join(", ")) };
        lines.push(format!("{}:{tools} {}", entry.role, entry.text.replace('\n', "\n    ")));
        if let (Some(next), Some(length)) = (entry.next, entry.length) {
            let tool = args.text("--tool").map(|tool| format!(" --tool {tool}")).unwrap_or_default();
            lines.push(format!(
                "    (cut at {next} of {length} characters; the rest: boite threads read {target} --entry {}{tool} \
                 --offset {next})",
                entry.id
            ));
        }
    }
    Said::new(lines, &page)
}

pub async fn log(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let (own, other) = (of(&boite)?, address(&boite, boite.word(0, "a thread from boite threads")?).await?.thread_id);
    let letters = boite.call::<Get>(own).await?.messages;
    let is_theirs = |seen: &&Seen| [&seen.letter.from.thread_id, &seen.letter.to.thread_id].contains(&&other);
    let letters = letters.iter().filter(is_theirs).collect::<Vec<_>>();
    let mut lines = letters.iter().map(|seen| letter(&seen.letter)).collect::<Vec<_>>();
    if lines.is_empty() {
        lines.push(format!("no message exchanged with {other} yet"));
    }
    Said::new(lines, &letters)
}

fn letter(letter: &Letter) -> String {
    let reply = letter.reply_to.as_ref().map(|id| format!(" in reply to {id}")).unwrap_or_default();
    format!(
        "{} from {} {:?}{reply} ({}): {}",
        letter.id,
        shown(&letter.from.core_id, &letter.from.machine, &letter.from.thread_id),
        letter.from.title,
        word(&letter.status),
        letter.text
    )
}

pub async fn wait(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let from = match boite.args.words.first() {
        Some(typed) => Some(address(&boite, typed).await?),
        None => None,
    };
    let letters = answers(&boite, from).await?;
    Said::new(heard(&letters), &letters)
}

pub async fn answers(boite: &Boite, from: Option<Address>) -> Result<Vec<Seen>> {
    let timeout_ms = boite.args.value("--timeout")?.unwrap_or(PATIENCE) * 1000;
    let params = WaitParams { thread_id: boite.thread()?, from, timeout_ms };
    Ok(boite.call::<Wait>(params).await?.letters)
}

pub fn heard(letters: &[Seen]) -> Vec<String> {
    if letters.is_empty() {
        return vec!["no message yet; it reaches you by itself when it comes".into()];
    }
    letters.iter().map(|seen| letter(&seen.letter)).collect()
}

/// To a conversation by its id, or to whoever wrote a message by the id of that.
pub async fn send(boite: &Boite, to: &str, text: String) -> Result<Said> {
    let thread_id = boite.thread()?;
    let (to, reply_to) = match end(to.rsplit('/').next().unwrap_or(to)) {
        Ok(_) => (address(boite, to).await?, None),
        Err(_) => {
            let letters = boite.call::<Get>(ThreadParams { thread_id }).await?.messages;
            let found = letters.iter().find(|seen| seen.letter.id == to && seen.letter.to.thread_id == thread_id);
            let Some(found) = found else { bail!("{to} is no thread, and no message to this one") };
            let Correspondent { core_id, thread_id, .. } = found.letter.from.clone();
            (Address { core_id, thread_id }, Some(to.to_string()))
        }
    };
    let from = to.clone();
    let params = SendParams { thread_id, to, text, reply_to, request_id: boite.request_id() };
    let sent = boite.call::<Send>(params).await?;
    let mut lines = vec![format!("message: {}", sent.id), format!("status: {}", word(&sent.status))];
    lines.extend(sent.error.as_ref().map(|error| format!("error: {error}")));
    if boite.args.has("--wait") && sent.status != LetterStatus::Rejected {
        lines.extend(heard(&answers(boite, Some(from)).await?));
    } else {
        lines.push("Delivery is not consent. Wait for an explicit reply before a disruptive action.".into());
    }
    Said::new(lines, &sent)
}
