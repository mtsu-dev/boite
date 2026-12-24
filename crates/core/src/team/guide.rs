//! What an agent is told of the subagents it can have. Whether they are paused is not in it: that changes too often for
//! words that an agent keeps from one turn to the next.

use super::{Given, far, is_child, spawn};
use crate::{
    council,
    error::Result,
    group,
    guide::Words,
    mochis,
    store::{Db, Document},
    workflows,
};
use api::{
    ThreadId,
    team::{Config, Profile},
    threads::Thread,
};

const SPAWN: &str = "- boite delegate spawn \"<brief>\" [--model <provider/model>] [--effort <level>] [--speed <tier>] \
    [--context light|neutral] [--worktree]";
const ELSEWHERE: &str = " [--machine <name> [--project <name>]]";
const JOB: &str = ": one bounded job each, on your model, standard speed without --speed (tiers: boite delegate models). \
    --context light: a bounded read, search or review needing only its brief and file/shell tools, not the user's \
    instructions or MCP. ";
const MACHINES: &str = " --machine runs it on another machine of your group (boite delegate models --machine <name> \
    lists its models), in the matching or named project. A mochi must name the remote project with --project.";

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

/// A subagent has none. It is told what it is, as it was with its task: it forgets that one once its conversation is
/// compacted.
pub fn guide(db: &Db, thread: &Thread, words: &Words) -> Result<Option<String>> {
    if is_child(db, thread)? {
        return role(db, thread);
    }
    let Config { enabled, any_model, profiles, .. } = Config::of(db, thread.id)?;
    if !enabled {
        let head = words.several(["delegation.head", "delegation.off"], " ");
        let rest = words.several(["delegation.workflow", "delegation.council"], "\n");
        return Ok(Some(format!("{}\n{rest}", head.trim_end())));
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
    let (elsewhere, machines) = if group::roster(db)?.is_some() { (ELSEWHERE, MACHINES) } else { ("", "") };
    let spawn = format!("{SPAWN}{elsewhere}{JOB}{models}{named}{machines}\n");
    let rest = ["brief", "results", "workflow", "council"].map(|name| words.get(&format!("delegation.{name}")));
    let rest = rest.into_iter().filter(|text| !text.is_empty()).map(|text| format!("- {text}\n"));
    Ok(Some(words.several(["delegation.head"], "\n") + &spawn + &rest.collect::<String>()))
}

fn role(db: &Db, child: &Thread) -> Result<Option<String>> {
    let given = Given::of(db, child.id)?;
    if given.council.is_some() || given.pass || given.job {
        let told = given.council.map(|_| council::MEMBER);
        return Ok(told.or(given.pass.then_some(mochis::PASS)).map(Into::into));
    }
    let step = given.step.map(|step| workflows::role(db, &step, child.id)).transpose()?.flatten();
    let role = step.map_or_else(|| spawn::role(db, child), |role| Ok(Some(role)))?;
    Ok(role.map(|role| role + "\n"))
}

/// How a person speaks of subagents and of councils, in the languages of the app.
const TEAM: [&str; 17] = [
    "delegat",
    "delegu",
    "délegu",
    "delégu",
    "delègu",
    "délégu",
    "délègu",
    "subagent",
    "sub-agent",
    "sous-agent",
    "parall",
    "team of agents",
    "quipe d'agents",
    "council",
    "conseil d",
    "debat",
    "débat",
];

/// The command that a request is about, for an agent that was told of all of them when its session began.
pub fn reminder(db: &Db, thread: &Thread, request: &str) -> Result<String> {
    let is_child = thread.parent_thread_id.is_some() || far::guest(db, thread.id)?.is_some();
    if is_child || thread.context_mode.as_ref().is_some_and(|context| !context.guides) {
        return Ok(String::new());
    }
    let request = request.to_lowercase();
    let block = match request.contains("workflow") {
        true => "delegation.reminderWorkflow",
        false if TEAM.iter().any(|word| request.contains(word)) => "delegation.reminderDelegate",
        false => return Ok(String::new()),
    };
    let text = Words::of(db)?.several([block], "\n");
    Ok(if text.is_empty() { text } else { format!("\n{text}") })
}
