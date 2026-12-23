//! What Boite adds to the instructions of every agent. It names only commands that `boite help` lists.

mod blocks;
mod boiteos;

pub use blocks::{Words, names};

use crate::{
    App, brain, contacts, context,
    error::{Error, Result},
    memory, mochis, panel_apps, plugins,
    settings::settings,
    skills::{self, Reader},
    store::{Db, Document, Tx},
    talk, team, token,
};
use agents::Protocol;
use api::{
    ThreadId, TurnId,
    letters::Mode,
    settings::Settings,
    talk::Config,
    threads::Thread,
    turns::{Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};

/// What an agent reads once the owner turned the incidents on.
pub const INCIDENTS: &str = "\
Incidents: this project keeps a private incident list. `boite report \"<title>\" [--body <text>] [--priority P0..P3] \
[--tag <t>]` files one; report a broken tool, a crash or a guard, even one you worked around, and keep working. `!123` \
in a message names incident 123 of this project; `boite incidents [show <n>|take <n>|resolve <n> --why <text>|reopen <n> \
--why <text>]` reads and closes them. Never put a secret in one.
";

/// All that the agent of a conversation is told beside its task: the rules of the conversation, then the rest unless it
/// starts without.
pub fn instructions(app: &'static App, db: &Db, thread: &Thread) -> Result<String> {
    let context = thread.context_mode.as_ref();
    let guide = if context.is_none_or(|context| context.guides) { guide(app, db, thread)? } else { String::new() };
    Ok(context::instructions(context, guide))
}

/// What Boite says, and the [brain](crate::brain) of the person. A child is told its place in a team whatever they left
/// out, and a mochi has a brain of its own, on its passes too.
fn guide(app: &'static App, db: &Db, thread: &Thread) -> Result<String> {
    let words = Words::of(db)?;
    let mut team = team::guide(db, thread, &words)?.unwrap_or_default();
    let machine = boiteos::guide(app.providers.get(&thread.provider_id)?.protocol);
    if thread.agent_session_id.is_some() {
        let is_operator = contacts::is_operator(db, thread.id)?;
        let own = ["coordination.contactsSelf", "coordination.contactsLimits"].into_iter().filter(|_| is_operator);
        let api::team::Config { enabled, paused, .. } = api::team::Config::of(db, thread.id)?;
        if !enabled && !paused && !team::is_wanted(db, thread.id)? {
            // What it may not have is of no use to it until somebody speaks of that.
            team.clear();
        }
        return Ok([mochis::guide(app, db, &words)?, machine, line(&words.several(own, " ")), team].concat());
    }
    let shared = if mochis::works_in(db, thread)? { String::new() } else { brain::instructions(app, db, thread)? };
    if !brain::guides(db)? {
        // Then only who works for another, or was asked to have others work, reads of that.
        let is_told = team::is_child(db, thread)? || team::is_wanted(db, thread.id)?;
        return Ok(if is_told { shared + &team } else { shared });
    }
    let config = talk::config(db, thread.id)?;
    let contacts = match config.remote && contacts::has_some(db)? {
        true if contacts::hides(db, thread.id)? => &["coordination.contactsAsk", "coordination.contactsLimits"][..],
        true => &["coordination.contactsList", "coordination.contactsLimits"],
        false => &[],
    };
    let talk = talk(&words, &config, contacts);
    let incidents = if settings(db)?.incidents { INCIDENTS } else { "" };
    let plugins = plugins::guide(app, db)? + &panel_apps::guide(db, thread)?;
    let reader = if team::council(db, thread.id)?.is_some() { Reader::Member } else { Reader::Thread };
    let skills = skills::told(app, db, &words, reader)? + "\n";
    Ok([&boite(db, thread, &words)?, &machine, &talk, incidents, &skills, &plugins, &shared, &team].concat())
}

/// What Boite is, and what each of its commands is for.
fn boite(db: &Db, thread: &Thread, words: &Words) -> Result<String> {
    let Settings { decisions_note, async_questions, .. } = settings(db)?;
    let blocks = [
        ("agent.intro", true),
        ("agent.where", true),
        ("agent.pr", true),
        ("agent.done", !team::is_child(db, thread)?),
        ("agent.panel", true),
        ("agent.web", true),
        ("agent.windows", true),
        ("agent.desktop", cfg!(target_os = "linux")),
        ("agent.visuals", true),
        ("agent.view", true),
        ("agent.decisions", decisions_note),
        ("agent.ask", async_questions),
        ("agent.secrets", true),
        ("agent.state", true),
        ("agent.tasks", true),
        ("agent.projects", true),
    ];
    let told = blocks.into_iter().filter(|(_, is_told)| *is_told);
    Ok(words.several(told.map(|(name, _)| name), "\n"))
}

/// How it reaches the other conversations, and those of the contacts of the person once it may.
fn talk(words: &Words, config: &Config, contacts: &[&str]) -> String {
    let paused = if config.paused { " (paused by the user)" } else { "" };
    let own = match words.get("coordination.guide") {
        _ if config.mode == Mode::Off => return String::new(),
        "" if !config.paused => String::new(),
        "" => format!("Boite coordination{paused}. "),
        guide => format!("Boite coordination{paused}: {guide} "),
    };
    let told = own + &words.several(contacts.iter().copied(), " ");
    line(&told)
}

fn line(told: &str) -> String {
    if told.is_empty() { String::new() } else { format!("{}\n", told.trim_end()) }
}

/// Whether Boite says something of its own to the agent of a conversation.
pub fn is_told(db: &Db, thread: &Thread) -> Result<bool> {
    Ok(thread.context_mode.as_ref().is_none_or(|context| context.guides) && brain::guides(db)?)
}

/// Whether an agent was told how to have a picture shown, in our own words.
pub fn tells_of_pictures(db: &Db, thread: &Thread) -> Result<bool> {
    let is_ours = settings(db)?.boite_instructions.is_none_or(|own| !own.contains_key("agent.panel"));
    let is_reached = thread.context_mode.as_ref().is_none_or(|context| context.hooks);
    Ok(is_ours && is_reached && !team::is_unattended(db, thread.id)? && is_told(db, thread)?)
}

/// How to answer, said at every prompt: a style that was said once fades after a few answers. What Boite asks in the
/// middle of a session goes without it.
fn style(db: &Db, thread: &Thread, turn: &Turn) -> Result<String> {
    let is_ours = turn.execution.operation.is_some() && thread.session_id.is_some();
    if is_ours || !settings(db)?.short_answers || !is_told(db, thread)? {
        return Ok(String::new());
    }
    Ok(Words::of(db)?.several(["every.shortAnswers"], "\n\n"))
}

/// The instructions that a session was given with a prompt.
#[derive(Default, Serialize, Deserialize)]
struct Told {
    hash: String,
    generation: u64,
    turn: Option<TurnId>,
}

impl Document for Told {
    const NAME: &str = "guide";
    type Id = ThreadId;
}

/// A prompt after all that Boite has to say ahead of it.
pub fn before(tx: &mut Tx, turn: &Turn, prompt: &str) -> Result<String> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let given = given(tx, &thread, turn)?;
    // What was said once is far away by the time it is of use.
    let after = if thread.session_id.is_some() && given.is_empty() && turn.execution.operation.is_none() {
        team::reminder(tx, &thread, prompt)?
    } else {
        String::new()
    };
    let noted = memory::before_prompt(tx, thread.id)?;
    let ahead = given + &noted + &mochis::before_prompt(tx, turn)? + &style(tx, &thread, turn)?;
    Ok(if ahead.is_empty() { format!("{prompt}{after}") } else { format!("{ahead}User request:\n{prompt}{after}") })
}

/// The instructions, for an agent that takes them nowhere else. Its session keeps them, so they come again only once
/// they changed, or when the turn that brought them did not come to its end.
fn given(tx: &mut Tx, thread: &Thread, turn: &Turn) -> Result<String> {
    let protocol = tx.app.providers.get(&thread.provider_id)?.protocol;
    if protocol.is_none_or(Protocol::takes_instructions) {
        return Ok(String::new());
    }
    let text = instructions(tx.app, tx, thread)?;
    let now = Told { hash: token::hash(&text), generation: thread.session_generation, turn: Some(turn.id) };
    let before = Told::of(tx, thread.id)?;
    let is_same = (&before.hash, before.generation) == (&now.hash, now.generation);
    let is_kept = |id| Ok::<_, Error>(tx.find::<Turn>(id)?.is_some_and(|turn| turn.status == TurnStatus::Done));
    if text.is_empty() || is_same && thread.session_id.is_some() && before.turn.map_or(Ok(false), is_kept)? {
        return Ok(String::new());
    }
    now.put(tx, thread.id)?;
    Ok(text + "\n")
}

/// Its session was made shorter, and may have lost them.
pub fn compacted(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    Told::forget(tx, thread)
}
