//! `boite delegate`: the subagents of a conversation. Every answer is a few lines that a model reads
//! back cheaply: one row for each child, then the one step that makes sense next.

pub mod told;

use crate::{
    args::{Args, listed},
    boite::{Boite, Said, word},
    council, usage, workflow,
};
use anyhow::{Context, Result, bail};
use api::{
    ThreadId, Time,
    council::{List as Councils, Status},
    team::{
        CONVERSATION, Get, ListModels, MemberParams, ModelsParams, OWNER_DEFAULT, PauseOrigin, ReadResult,
        ResultParams, ResumeTeam, Send, SendParams, Settlement, Spawn, StopTeam, Wait, WaitParams,
    },
    threads::{AboutParams, ThreadParams},
    workflows::{self, RunStatus},
};
use serde_json::{Map, Value, json};
use std::fs;
use told::{Row, choice, receipt, rows, state_of_team, summary};
pub use told::{elapsed, one_line};

pub const NEEDS: &str = "delegate needs models, spawn, council, list, send, stop, resume, wait, result or profiles";
pub const EXPECTS: &str = "delegate expects models, spawn, council, list, send, stop, resume, wait, result or profiles";
const BRIEF: &str = "delegate spawn needs a brief: boite delegate spawn \"<brief>\" [--model <provider/model>] \
    [--effort <level>] [--speed <tier>]";
/// The longest that the core waits for subagents, in seconds.
const HOUR: f64 = 3600.0;
const CONTEXT: [&str; 6] = ["--context", "--keep", "--drop", "--tools", "--rules", "--rules-file"];

pub async fn models(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let machine = boite.args.own("--machine");
    let route = "--model <provider/model>";
    let more = "[--effort <level>] [--speed <tier>]";
    let first = match &machine {
        None => format!("models a child can run on: boite delegate spawn \"<brief>\" {route} {more}"),
        Some(there) => format!(
            "models a thread on {there} can run on: boite thread new <project> \"<brief>\" --machine {there} {route} \
             {more}, or boite delegate spawn \"<brief>\" --machine {there} {route} for a subagent there"
        ),
    };
    let asked = ModelsParams { thread_id: boite.thread()?, machine, refresh: boite.args.has("--refresh") };
    let models = boite.call::<ListModels>(asked).await?;
    let mut lines = vec![first];
    lines.extend(models.choices.iter().map(choice));
    lines.extend(models.unavailable.iter().map(|it| format!("unavailable: {} ({})", it.provider_id, it.reason)));
    if !models.any_model {
        lines.push(
            "The owner allows only this conversation's model and the profiles (boite delegate profiles); --model must \
             name one of them."
                .into(),
        );
    }
    Said::new(lines, &models)
}

pub async fn profiles(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let team = boite.call::<Get>(ThreadParams { thread_id: boite.thread()? }).await?;
    let config = &team.config;
    let any =
        if config.any_model == Some(false) { "no, only these profiles" } else { "yes, see boite delegate models" };
    let effort = |effort: &Option<String>| effort.clone().unwrap_or_else(|| "default".into());
    let mut lines = vec![
        format!("subagents: {}", state_of_team(config, boite.is_owner())),
        format!("any model: {any}"),
        "without --model or --profile: this conversation's model".into(),
    ];
    if config.profiles.iter().all(|profile| profile.id != CONVERSATION) {
        lines.push(format!("{CONVERSATION} \"This conversation's model\""));
    }
    lines.extend(config.profiles.iter().map(|it| {
        format!("{} {} {}/{} effort={}", it.id, json!(it.name), it.provider_id, it.model, effort(&it.effort))
    }));
    Said::new(lines, &team)
}

pub async fn list(boite: Boite) -> Result<Said> {
    if !boite.args.words.is_empty() {
        usage!("delegate list takes only --details");
    }
    let detailed = boite.args.has("--details");
    let thread_id = boite.thread()?;
    let team = boite.call::<Get>(ThreadParams { thread_id }).await?;
    // The team is what was asked for: a core that cannot tell the rest still answers.
    let runs = boite.call::<workflows::List>(ThreadParams { thread_id }).await.unwrap_or_default();
    let councils = boite.call::<Councils>(AboutParams { thread_id: Some(thread_id) }).await;
    let councils = councils.map(|all| all.councils).unwrap_or_default();
    let children = rows(&team.agents)?;
    let mut lines = vec![summary(&team, &children, &runs, boite.is_owner())];
    lines.extend(children.iter().flat_map(|child| child.lines(detailed)));
    lines.extend(runs.iter().map(|run| workflow::row(run, Time::now())));
    lines.extend(councils.iter().map(|it| council::row(it, Time::now())));
    if children.is_empty() && runs.is_empty() && councils.is_empty() {
        lines.push("No subagent yet: boite delegate spawn \"<brief>\" starts one.".into());
    } else if children.iter().any(Row::is_busy)
        || runs.iter().any(|run| run.status == RunStatus::Running)
        || councils.iter().any(|council| council.status == Status::Running)
    {
        lines.push("Results arrive as messages: keep working or end your turn, do not poll.".into());
    }
    let mut value = api::to_value(&team)?;
    value["workflows"] = api::to_value(&runs)?;
    value["councils"] = api::to_value(&councils)?;
    if !detailed {
        let runs = runs
            .iter()
            .map(|run| json!({ "id": run.id, "name": run.name, "status": run.status, "pausedBy": run.paused_by }));
        let runs = runs.collect::<Vec<_>>();
        let councils = councils.iter().map(|council| json!({ "id": council.id, "status": council.status }));
        let councils = councils.collect::<Vec<_>>();
        value = json!({
            "config": value["config"], "agents": value["agents"], "workflows": runs, "councils": councils,
        });
        for agent in value["agents"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
            agent.remove("task");
            agent.remove("result");
        }
    }
    Said::new(lines, &value)
}

pub async fn spawn(boite: Boite) -> Result<Said> {
    let own = |name: &str| boite.args.own(name);
    let speed = own("--speed").map(|speed| speed.trim().to_string());
    if speed.as_ref().is_some_and(|speed| speed.is_empty() || speed.chars().count() > 64) {
        usage!("--speed needs a tier of 1 to 64 characters; boite delegate models lists them");
    }
    let named = older_form(&boite).await?;
    let task = boite.text(named.iter().len(), BRIEF)?;
    let params = json!({
        "threadId": boite.thread()?, "task": task, "requestId": boite.request_id(), "title": own("--title"),
        "profileId": own("--profile").or(named), "model": own("--model"), "effort": own("--effort"), "speed": speed,
        "worktree": boite.args.has("--worktree"), "context": context(&boite.args)?,
        "machine": own("--machine"), "project": own("--project"),
    });
    let child = boite.call::<Spawn>(api::from_value(&params)?).await?;
    let all = rows(std::slice::from_ref(&child))?;
    let (row, thread) = (&all[0], &all[0].thread);
    let by = match &*child.profile_id {
        OWNER_DEFAULT => "owner default".into(),
        CONVERSATION => "this conversation".into(),
        route if route.contains('/') => "--model".into(),
        profile => format!("profile {profile}"),
    };
    let mut lines = vec![format!("agent: {}", thread.id)];
    lines.extend(child.machine.iter().map(|machine| format!("machine: {}", machine.name)));
    lines.push(format!("model: {} ({by})", row.route()));
    lines.push(format!("status: {}", word(&thread.status)));
    if let Some(project) = thread.project_id {
        lines.extend([format!("project: {project}"), format!("cwd: {}", thread.cwd)]);
    }
    if let Some(worktree) = &child.worktree {
        lines.push(format!(
            "worktree: {} on branch {}, made from the source checkout's HEAD when it starts; uncommitted edits are not \
             in it",
            worktree.path, worktree.branch
        ));
    }
    lines.push("Its result comes back to you as a message. Keep working or end your turn; do not poll.".into());
    Said::new(lines, &child)
}

/// The profile of `delegate spawn <profile> <brief>`, which older guides taught: only when the first word is one.
async fn older_form(boite: &Boite) -> Result<Option<String>> {
    let [first, _, ..] = &boite.args.words[..] else { return Ok(None) };
    let is_id = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
    if boite.args.has("--profile") || boite.args.has("--model") || first.len() > 64 || !first.bytes().all(is_id) {
        return Ok(None);
    }
    let config = boite.call::<Get>(ThreadParams { thread_id: boite.thread()? }).await?.config;
    let is_profile = first == CONVERSATION || config.profiles.iter().any(|profile| profile.id == *first);
    Ok(is_profile.then(|| first.clone()))
}

/// What the options on the context of a new conversation ask for. The core checks it.
pub fn context(args: &Args) -> Result<Option<Value>> {
    if !CONTEXT.iter().any(|option| args.has(option)) {
        return Ok(None);
    }
    let rules = match (args.text("--rules"), args.text("--rules-file")) {
        (Some(_), Some(_)) => usage!("--rules and --rules-file exclude each other"),
        (rules, None) => rules.map(str::to_string),
        (None, Some(file)) => Some(fs::read_to_string(file).with_context(|| format!("{file} cannot be read"))?),
    };
    let list = |option| Some(json!(listed(args.text(option)?).collect::<Vec<_>>()));
    let asked = [
        ("preset", args.text("--context").map(|preset| json!(preset))),
        ("keep", list("--keep")),
        ("drop", list("--drop")),
        ("tools", list("--tools")),
        ("rules", rules.map(|rules| json!(rules))),
    ];
    let asked = asked.into_iter().filter_map(|(name, value)| Some((name.to_string(), value?)));
    Ok(Some(Value::Object(asked.collect::<Map<_, _>>())))
}

fn member(boite: &Boite) -> Result<Option<ThreadId>> {
    boite.args.words.first().map(|id| id.parse().map_err(anyhow::Error::msg)).transpose()
}

pub async fn stop(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    if let Some(id) = boite.args.words.first().filter(|id| id.starts_with("cnl_") || id.starts_with("dbt_")) {
        return council::stop(&boite, id.clone()).await;
    }
    let (thread_id, agent_id) = (boite.thread()?, member(&boite)?);
    let answer = boite.call::<StopTeam>(MemberParams { thread_id, agent_id }).await?;
    let mut lines = vec![format!("stopped: {}", answer.stopped)];
    let pending = answer.pending.filter(|pending| *pending > 0);
    lines.extend(pending.map(|pending| format!("stops awaiting another machine: {pending}")));
    let mut value = api::to_value(&answer)?;
    if agent_id.is_none() {
        let config = boite.call::<Get>(ThreadParams { thread_id }).await?.config;
        if config.paused {
            lines.push(format!("subagents: {}", state_of_team(&config, boite.is_owner())));
        }
        value["paused"] = config.paused.into();
        value["pausedBy"] = json!(config.paused.then(|| config.paused_by.unwrap_or(PauseOrigin::Owner)));
    }
    Said::new(lines, &value)
}

pub async fn resume(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let asked = MemberParams { thread_id: boite.thread()?, agent_id: member(&boite)? };
    let answer = boite.call::<ResumeTeam>(asked).await?;
    let agents: Vec<_> = answer.agents.iter().map(ToString::to_string).collect();
    let unpaused = answer.unpaused.then(|| "The team is no longer paused.".to_string());
    let continued = if agents.is_empty() {
        "No stopped subagent to continue.".into()
    } else {
        format!("continued: {}", agents.join(", "))
    };
    let runs: Vec<_> = answer.runs.iter().map(ToString::to_string).collect();
    let resumed = (!runs.is_empty()).then(|| format!("workflows resumed: {}", runs.join(", ")));
    Said::new(unpaused.into_iter().chain([continued]).chain(resumed), &answer)
}

pub async fn wait(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let seconds = boite.args.value::<f64>("--timeout")?;
    if seconds.is_some_and(|seconds| seconds > HOUR) {
        usage!("--timeout: expected 0 to {HOUR} seconds");
    }
    let timeout_ms = seconds.map(|seconds| (seconds * 1000.0).round() as u64);
    let asked = WaitParams { thread_id: boite.thread()?, agent_id: member(&boite)?, timeout_ms };
    let answer = boite.call::<Wait>(asked).await?;
    let mut lines = vec![
        format!("state: {}", word(&answer.state)),
        format!("timed out: {}", if answer.timed_out { "yes" } else { "no" }),
    ];
    lines.extend(rows(&answer.agents)?.iter().flat_map(|child| child.lines(true)));
    if answer.state == Settlement::NeedsInput {
        lines.push(
            "A subagent waits on someone: answer its question with boite send <thread-id> \"<answer>\", or ask the \
             user; only the user approves a tool."
                .into(),
        );
    }
    Said::new(lines, &answer)
}

pub async fn result(boite: Boite) -> Result<Said> {
    boite.no_more_than(3)?;
    let agent_id = boite.word(0, "a child thread id")?.parse().map_err(anyhow::Error::msg)?;
    let turn_id = boite.word(1, "the result turn id")?.parse().map_err(anyhow::Error::msg)?;
    let Ok(offset) = boite.args.words.get(2).map(|offset| offset.parse()).transpose() else {
        bail!("offset: expected a nonnegative integer");
    };
    let limit = boite.args.value("--limit")?;
    let asked = ResultParams { thread_id: boite.thread()?, agent_id, turn_id, offset, limit };
    let page = boite.call::<ReadResult>(asked).await?;
    let next = page.next_offset.map_or_else(|| "complete".into(), |next| next.to_string());
    Said::new([page.text.clone(), format!("next offset: {next}"), format!("total: {}", page.total)], &page)
}

/// To a child or to the parent. `boite send` writes to anyone.
pub async fn send(boite: Boite) -> Result<Said> {
    let to_thread_id = boite.word(0, "a parent or child thread id")?.parse().map_err(anyhow::Error::msg)?;
    let text = boite.text(1, "delegate send needs message text")?;
    let params = SendParams { thread_id: boite.thread()?, to_thread_id, text, request_id: boite.request_id() };
    let letter = boite.call::<Send>(params).await?;
    Said::new(receipt(&letter), &letter)
}

pub async fn debate(_: Boite) -> Result<Said> {
    usage!("boite delegate debate was replaced by boite delegate council: {}", council::USAGE);
}
