//! `boite threads`: what an agent does with the conversations of others. It finds them, reads them and writes to them.

mod asks;
pub mod told;

use crate::{
    boite::{Boite, Said, refused, word},
    usage,
};
use anyhow::{Result, bail};
use api::{
    Time,
    letters::{Address, End, LetterStatus, Mode},
    talk::{
        Contact, Directory, DirectoryParams, ENTRIES, Get, ListContacts, NOT_HERE, Page, Read, ReadParams, Search,
        SearchParams, Seen, Send, SendParams, Talk, Wait, WaitParams,
    },
    threads::ThreadParams,
};
pub use asks::{ask, contacts};
use told::{INACTIVE, clock, contact, dashed, is_inactive, letter, recipient, shell, short, under};

/// How long a command waits for an answer, in seconds: less than the two minutes an agent gives a tool. Then the most.
const PATIENCE: (f64, f64) = (90.0, 300.0);
/// What a page of a conversation holds at most, in characters.
const PAGE: usize = 16_384;
/// The longest address that the core looks for, in characters.
const ADDRESS: usize = 300;
/// Past this, whoever writes is told that a short letter is read best.
const COMPACT: usize = 600;
pub const NOBODY: &str = "no other thread is reachable; the user can turn communication on in the thread's \
    Communication settings and link machines in Machines";
const UNKNOWN: &str = "warning: recipient activity is unknown; sending or replying may wake an inactive thread and \
    restore its archived project. Check boite threads or threads read before contacting it.";

/// What a conversation says of itself, and the others it may reach.
pub struct Around {
    pub own: Address,
    pub others: Vec<Contact>,
    /// The machines that did not say which ones they have.
    silent: Vec<String>,
}

impl Around {
    fn find(&self, address: &Address) -> Option<&Contact> {
        self.others.iter().find(|one| one.core_id == address.core_id && one.thread_id == address.thread_id)
    }
}

pub fn of(boite: &Boite) -> Result<ThreadParams> {
    Ok(ThreadParams { thread_id: boite.thread()? })
}

pub async fn own(boite: &Boite) -> Result<Talk> {
    boite.call::<Get>(of(boite)?).await
}

/// The conversation that was typed. `@thr_x` is how a message names one of this machine, whatever another machine has
/// under that id, and one the list leaves out too: the core says whether it may be read. Any other address but a whole
/// one names exactly one of those within reach.
pub fn resolve(typed: &str, around: &Around) -> Result<Address> {
    let (own, target) = (&around.own.core_id, bare(typed));
    let (machine, id) = parts(typed)?;
    let nobody = || {
        // It may well be at one of those.
        let silent = match around.silent.join(", ") {
            names if names.is_empty() => names,
            names => format!(" (unavailable, so not searched: {names})"),
        };
        anyhow::anyhow!(
            "thread {target}: no reachable thread has this address{silent}; boite threads lists them, boite threads \
             find <words> searches them"
        )
    };
    let thread_id: End = id.parse().map_err(|_| nobody())?;
    let is_whole = |machine: &&str| machine.len() == 64 && machine.bytes().all(|byte| byte.is_ascii_hexdigit());
    match machine {
        None if target != typed => return Ok(Address { core_id: own.clone(), thread_id }),
        Some(core) if is_whole(&core) => return Ok(Address { core_id: core.into(), thread_id }),
        _ => {}
    }
    let is_it = |one: &&Contact| one.thread_id == thread_id && machine.is_none_or(|machine| is_at(one, machine, own));
    match around.others.iter().filter(is_it).collect::<Vec<_>>()[..] {
        [one] => Ok(Address { core_id: one.core_id.clone(), thread_id: one.thread_id.clone() }),
        [] => Err(nobody()),
        ref several => {
            let names: Vec<_> = several.iter().map(|one| short(one, "")).collect();
            bail!("thread {target}: {} threads share this id; name the machine: {}", several.len(), names.join(", "))
        }
    }
}

/// The machine that an address names, if it does, and the conversation. The core is asked only for what is one.
fn parts(typed: &str) -> Result<(Option<&str>, &str)> {
    let is_some = |part: &str| !part.trim().is_empty();
    match bare(typed).split('/').collect::<Vec<_>>()[..] {
        _ if typed.chars().count() > ADDRESS => {}
        [id] if is_some(id) => return Ok((None, id)),
        [machine, id] if is_some(machine) && is_some(id) => return Ok((Some(machine), id)),
        _ => {}
    }
    usage!("thread: expected <thread-id>, <machine>/<thread-id> or <core-id>/<thread-id>, got {typed:?}")
}

/// Whether a conversation is at the machine that has this name, or whose id starts like this.
pub fn is_at(one: &Contact, machine: &str, own: &str) -> bool {
    let is_id = machine.len() >= 6 && machine.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    goes_by(&one.machine, machine)
        || is_id && one.core_id.starts_with(machine)
        || (machine == "here" && one.core_id == own)
}

/// Whether a machine has this name: a space is a dash there, and capitals do not matter.
pub fn goes_by(name: &str, typed: &str) -> bool {
    dashed(name).to_lowercase() == dashed(typed).to_lowercase()
}

/// Those that the conversation reaches: all of them, or what the core finds when it looks for one address.
pub async fn within_reach(boite: &Boite, address: Option<String>) -> Result<Directory> {
    boite.call::<ListContacts>(DirectoryParams { thread_id: boite.thread()?, address }).await
}

/// What is around the conversation, as far as an address needs it: a whole one, or `@thr_x`, is asked of nobody.
pub async fn around(boite: &Boite, typed: &str) -> Result<Around> {
    parts(typed)?;
    let target = bare(typed);
    let is_alone = target.split_once('/').map_or(typed != target, |(core, _)| core.len() == 64);
    let own = own(boite).await?.own;
    if is_alone {
        return Ok(Around { own, others: vec![], silent: vec![] });
    }
    let Directory { agents: others, unavailable: silent } = within_reach(boite, Some(target.into())).await?;
    Ok(Around { own, others, silent })
}

fn bare(typed: &str) -> &str {
    typed.strip_prefix('@').unwrap_or(typed)
}

pub fn away(machines: &[String]) -> impl Iterator<Item = String> {
    machines.iter().map(|name| format!("unavailable: {name}"))
}

pub async fn list(boite: &Boite) -> Result<Said> {
    let project = boite.args.text("--project");
    let own = own(boite).await?.own.core_id;
    let mut found = within_reach(boite, None).await?;
    found.agents.retain(|one| project.is_none_or(|name| is_named(one.project.as_ref(), name)));
    let mut lines: Vec<_> = found.agents.iter().map(|one| contact(one, &own)).collect();
    if lines.is_empty() {
        let nobody = |project| format!("no thread you may reach is in a project named {project}");
        lines.push(project.map_or(NOBODY.into(), nobody));
    } else if found.agents.iter().any(is_inactive) {
        lines.push(INACTIVE.into());
    }
    lines.extend(away(&found.unavailable));
    Said::new(lines, &found)
}

pub fn is_named(project: Option<&String>, name: &str) -> bool {
    project.is_some_and(|project| project.to_lowercase() == name.to_lowercase())
}

pub async fn find(boite: Boite) -> Result<Said> {
    let query = boite.text(0, "threads find needs words to look for")?;
    let own = own(&boite).await?.own.core_id;
    let found = boite.call::<Search>(SearchParams { thread_id: boite.thread()?, query: query.clone() }).await?;
    let mut lines = vec![];
    for one in &found.matches {
        lines.push(format!("{}\n    matched: {}", contact(&one.contact, &own), one.matched.join(", ")));
        lines.extend(one.excerpts.iter().map(|text| format!("    > {text}")));
    }
    if lines.is_empty() {
        lines.push(format!("no reachable thread matches {}", serde_json::json!(query)));
    } else if found.matches.iter().any(|one| is_inactive(&one.contact)) {
        lines.push(INACTIVE.into());
    }
    lines.extend(away(&found.unavailable));
    Said::new(lines, &found)
}

pub async fn read(boite: &Boite) -> Result<Said> {
    let what = "a thread from boite threads; quote an @ address ('@thr_x'), a bare @word is dropped by PowerShell";
    let (typed, args) = (boite.word(0, what)?, &boite.args);
    for option in ["--offset", "--tool"] {
        if args.has(option) && !args.has("--entry") {
            let made = if option == "--tool" { ", the message that made the call" } else { "" };
            usage!("threads read {option} goes with --entry <id>{made}");
        }
    }
    let (thread_id, own) = (boite.thread()?, own(boite).await?.own);
    let limit = args.within("--last", 1, 100)?;
    let page = Page {
        limit,
        before: args.value("--before")?.map(Time),
        entry: args.own("--entry"),
        offset: args.value("--offset")?,
        tool: args.own("--tool"),
    };
    let ask = |target| boite.call::<Read>(ReadParams { thread_id, target, page: page.clone() });
    let elsewhere = async || ask(resolve(typed, &around(boite, typed).await?)?).await;
    // What a new session is given of its own past leads to its own calls.
    let is_own = typed.trim_start_matches('@') == thread_id.to_string();
    let page = match typed.parse::<End>().ok().filter(|_| typed.starts_with("thr_")) {
        _ if is_own => ask(own.clone()).await?,
        // No list has one of this machine that was put away, and the others are asked only for what is not here.
        Some(thread_id) => match ask(Address { core_id: own.core_id.clone(), thread_id }).await {
            Err(error) if error.to_string() == NOT_HERE => elsewhere().await?,
            answer => answer?,
        },
        None => elsewhere().await?,
    };
    let mut lines = vec![recipient(&page.contact, &own.core_id)];
    if let (true, Some(first)) = (page.more, page.entries.first()) {
        let is_short = page.entries.len() < limit.unwrap_or(ENTRIES) as usize;
        let stopped = if is_short { format!("stopped at {PAGE} characters; ") } else { String::new() };
        lines.push(format!("({stopped}older entries: --before {})", first.at.0));
    }
    for entry in &page.entries {
        let tools =
            if entry.tools.is_empty() { String::new() } else { format!(" [tools: {}]", entry.tools.join(", ")) };
        let length = entry.length.unwrap_or_default();
        let part = entry.offset.map(|from| {
            let to = from + entry.text.encode_utf16().count();
            format!(" [characters {from} to {to} of {length}]")
        });
        let text = if entry.text.is_empty() { String::new() } else { under(&entry.text) };
        lines.push(format!("{} {}:{tools}{}{text}", clock(entry.at), entry.role, part.unwrap_or_default()));
        if let Some(next) = entry.next {
            let tool = args.text("--tool").map(|tool| format!(" --tool {}", shell(tool))).unwrap_or_default();
            let (typed, id) = (shell(typed), shell(&entry.id));
            lines.push(format!(
                "    (cut at {next} of {length} characters; the rest: boite threads read {typed} --entry {id}{tool} \
                 --offset {next})"
            ));
        }
    }
    Said::new(lines, &page)
}

pub async fn log(boite: Boite) -> Result<Said> {
    let typed = boite.word(0, "a thread from boite threads")?;
    let around = around(&boite, typed).await?;
    let to = resolve(typed, &around)?;
    let Talk { own, messages, .. } = own(&boite).await?;
    let letters = messages.iter().filter(|seen| is_with(seen, &to)).collect::<Vec<_>>();
    if letters.is_empty() {
        exists(&boite, &around, &to).await?;
        return Said::new([format!("no message exchanged with {typed} yet")], &letters);
    }
    Said::new(letters.iter().map(|seen| letter(seen, &own)), &letters)
}

fn is_with(Seen { letter, .. }: &Seen, other: &Address) -> bool {
    letter.to == *other || (&letter.from.core_id, &letter.from.thread_id) == (&other.core_id, &other.thread_id)
}

/// Refuses an address that no conversation has: [`around`] asks nobody for a whole one, and silence would pass for an
/// answer that is still to come. One that may not be read is there all the same, and so may be one whose machine sleeps.
async fn exists(boite: &Boite, around: &Around, other: &Address) -> Result<()> {
    if around.find(other).is_some() {
        return Ok(());
    }
    let page = Page { limit: Some(1), ..Page::default() };
    let params = ReadParams { thread_id: boite.thread()?, target: other.clone(), page };
    let Err(problem) = boite.ask::<Read>(&params).await else { return Ok(()) };
    let is_there = if other.core_id == around.own.core_id {
        problem.message != NOT_HERE
    } else {
        let address = format!("{}/{}", other.core_id, other.thread_id);
        let Directory { agents: found, unavailable: silent } = within_reach(boite, Some(address)).await?;
        !silent.is_empty() || found.iter().any(|one| one.core_id == other.core_id && one.thread_id == other.thread_id)
    };
    if is_there { Ok(()) } else { Err(refused(problem)) }
}

pub async fn inbox(boite: Boite) -> Result<Said> {
    let talk = own(&boite).await?;
    let state = match &talk.config {
        config if config.mode == Mode::Off => "off",
        config if config.paused => "paused",
        _ => "on",
    };
    let reach = if talk.config.remote { "other projects and machines" } else { "this project only" };
    let limit = talk.send_limit.map(|limit| format!(" of {limit}")).unwrap_or_default();
    let head = [format!("communication: {state}, {reach}"), format!("sent this hour: {}{limit}", talk.sent)];
    Said::new(head.into_iter().chain(talk.messages.iter().map(|seen| letter(seen, &talk.own))), &talk)
}

pub async fn wait(boite: Boite) -> Result<Said> {
    let Talk { own, messages, .. } = own(&boite).await?;
    let mut from = None;
    if let Some(typed) = boite.args.words.first() {
        let around = around(&boite, typed).await?;
        let to = resolve(typed, &around)?;
        if !messages.iter().any(|seen| is_with(seen, &to)) {
            exists(&boite, &around, &to).await?;
        }
        from = Some(to);
    }
    let (lines, letters) = answers(&boite, from, &own, patience(&boite)?).await?;
    Said::new(lines, &letters)
}

/// The letters that come before the command has waited enough, and how they are told.
async fn answers(
    boite: &Boite,
    from: Option<Address>,
    own: &Address,
    seconds: f64,
) -> Result<(Vec<String>, Vec<Seen>)> {
    let params = WaitParams { thread_id: boite.thread()?, from, timeout_ms: (seconds * 1000.0).round() as u64 };
    let letters = boite.call::<Wait>(params).await?.letters;
    if letters.is_empty() {
        return Ok((vec![format!("no answer within {seconds:.0}s; it will arrive later as a message")], letters));
    }
    Ok((letters.iter().map(|seen| letter(seen, own)).collect(), letters))
}

/// How long `--wait` waits, in seconds.
pub fn patience(boite: &Boite) -> Result<f64> {
    let seconds = boite.args.value("--timeout")?.unwrap_or(PATIENCE.0);
    if seconds > PATIENCE.1 {
        usage!("--timeout: expected 0 to {} seconds", PATIENCE.1);
    }
    Ok(seconds)
}

pub async fn send(boite: Boite) -> Result<Said> {
    let typed = boite.word(0, "a thread from boite threads")?.to_string();
    write(&boite, &typed, boite.text(1, "threads send needs message text")?).await
}

/// To a conversation by its address.
pub async fn write(boite: &Boite, typed: &str, text: String) -> Result<Said> {
    parts(typed)?;
    // The core is asked for `@thr_x` too: what it says of it comes before the letter.
    let around = around(boite, bare(typed)).await?;
    let to = resolve(typed, &around)?;
    deliver(boite, &around, to, text, None).await
}

pub async fn reply(boite: Boite) -> Result<Said> {
    let id = boite.word(0, "an incoming message id from threads inbox")?.to_string();
    answer(&boite, &id, boite.text(1, "threads reply needs message text")?).await
}

/// To whoever wrote the message of that id.
pub async fn answer(boite: &Boite, id: &str, text: String) -> Result<Said> {
    let Talk { own, messages, .. } = own(boite).await?;
    let Some(Seen { letter, .. }) = messages.iter().find(|seen| seen.letter.id == id && seen.letter.to == own) else {
        usage!("threads reply needs an incoming message id from threads inbox");
    };
    let to = Address { core_id: letter.from.core_id.clone(), thread_id: letter.from.thread_id.clone() };
    let address = format!("{}/{}", to.core_id, to.thread_id);
    let Directory { agents: others, unavailable: silent } = within_reach(boite, Some(address)).await?;
    deliver(boite, &Around { own, others, silent }, to, text, Some(id.into())).await
}

async fn deliver(boite: &Boite, around: &Around, to: Address, text: String, reply_to: Option<String>) -> Result<Said> {
    let known = around.find(&to).map(|one| recipient(one, &around.own.core_id));
    let (length, from) = (text.encode_utf16().count(), to.clone());
    // A delay that cannot be is refused before the letter leaves.
    let seconds = if boite.args.has("--wait") { Some(patience(boite)?) } else { None };
    let params = SendParams { thread_id: boite.thread()?, to, text, reply_to, request_id: boite.request_id() };
    let sent = boite.call::<Send>(params).await?;
    let mut lines = vec![known.unwrap_or_else(|| UNKNOWN.into())];
    lines.extend([format!("id: {}", sent.id), format!("status: {}", word(&sent.status))]);
    lines.extend(sent.error.as_ref().map(|error| format!("error: {error}")));
    if length > COMPACT {
        lines.push(format!(
            "note: {length} characters. Keep messages to other threads to one to three short lines; the recipient \
             already sees your thread, project and task."
        ));
    }
    if let Some(seconds) = seconds.filter(|_| sent.status != LetterStatus::Rejected) {
        lines.extend(answers(boite, Some(from), &around.own, seconds).await?.0);
    } else {
        lines.push("Delivery is not consent. Wait for an explicit reply before a disruptive action.".into());
    }
    Said::new(lines, &sent)
}
