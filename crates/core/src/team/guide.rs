//! What an agent is told of the subagents it can have. Whether they are paused is not in it: that changes too often for
//! words that an agent keeps from one turn to the next.

use super::{Given, far};
use crate::{
    council,
    error::Result,
    group, mochis,
    store::{Db, Document},
    workflows,
};
use api::{
    ThreadId,
    team::{Config, Profile},
    threads::Thread,
};

const HEAD: &str = "Boite subagents (native Agent/Task/spawn_agent tools do not exist here):";
const OFF: &str = "the owner turned them off for this conversation; work alone and point the user to Subagents > \
    Settings if they asked for some.";
const SPAWN: &str = "- boite delegate spawn \"<brief>\" [--model <provider/model>] [--effort <level>] [--speed <tier>] \
    [--context light|neutral] [--worktree]: one bounded job each, on your model, standard \
    speed without --speed (tiers: boite delegate models). --context light: a bounded read, search or review needing \
    only its brief and file/shell tools, not the user's instructions or MCP. ";
const MACHINE: &str = " --machine <name> [--project <name>] runs it on another machine of your group (boite delegate \
    models --machine <name> lists its models), in the matching or named project. A mochi must name the remote project \
    with --project.";
const REST: &str =
    "- The brief is all a child sees: goal, files it owns, limits, how to verify. Shared checkout: give \
    parallel children distinct files, or --worktree (a branch from your last commit; its result names it).
- Results return as messages: keep working or end your turn, never poll. Follow: boite delegate list; steer with boite \
    send <id> <text>; boite delegate stop|resume [id].";

/// The words of a request to have others work, in the languages the app speaks.
const ASKED: [&str; 17] = [
    "delegat",
    "delegu",
    "délégu",
    "délègu",
    "delègu",
    "subagent",
    "sub-agent",
    "sous-agent",
    "parall",
    "team of agents",
    "equipe d'agents",
    "équipe d'agents",
    "council",
    "conseil d",
    "debat",
    "débat",
    "workflow",
];

/// Whether a conversation ever was about having others work.
pub fn is_wanted(db: &Db, thread: ThreadId) -> Result<bool> {
    let said = db.all(
        "SELECT head ->> 'text' FROM messages JOIN parts ON message = messages.seq
         WHERE thread = ?1 AND data ->> 'role' = 'user' AND head ->> 'type' = 'text'",
        [thread],
        |row| row.get::<_, Option<String>>(0),
    )?;
    let is_about = |text: &String| {
        let text = text.to_lowercase();
        ASKED.iter().any(|word| text.contains(word))
    };
    Ok(said.iter().flatten().any(is_about))
}

/// Nothing for a subagent, which has none and is told so with its task, but for one that sits on a council or looks for
/// a mochi.
pub fn guide(db: &Db, thread: &Thread) -> Result<Option<String>> {
    if thread.parent_thread_id.is_some() {
        let given = Given::of(db, thread.id)?;
        let told = given.council.map(|_| council::MEMBER);
        return Ok(told.or(given.pass.then_some(mochis::PASS)).map(Into::into));
    }
    if far::guest(db, thread.id)?.is_some() {
        return Ok(None);
    }
    let Config { enabled, any_model, profiles, .. } = Config::of(db, thread.id)?;
    if !enabled {
        return Ok(Some(format!("{HEAD} {OFF}\n{}\n{}", council::GUIDE, workflows::GUIDE)));
    }
    let models = match (any_model, profiles.is_empty()) {
        (Some(true) | None, _) => {
            "Any model of boite delegate models works, any harness (Claude can run codex/<model>)."
        }
        (Some(false), true) => "The owner allows only this model.",
        (Some(false), false) => "The owner allows only this model and the profiles.",
    };
    let profile = |Profile { id, provider_id, model, effort, .. }: &Profile| {
        let effort = effort.as_ref().map(|effort| format!(":{effort}")).unwrap_or_default();
        format!("{id}={provider_id}/{model}{effort}")
    };
    let named = profiles.iter().map(profile).collect::<Vec<_>>().join(", ");
    let named = if named.is_empty() { named } else { format!(" --profile: {named}.") };
    let machine = if group::roster(db)?.is_some() { MACHINE } else { "" };
    Ok(Some(format!("{HEAD}\n{SPAWN}{models}{named}{machine}\n{REST}\n{}\n{}", council::GUIDE, workflows::GUIDE)))
}
