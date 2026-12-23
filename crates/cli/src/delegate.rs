//! `boite delegate` and `boite send`: the subagents of a conversation. Every answer is a few lines that a model reads
//! back cheaply: one row for each child, then the one step that makes sense next.

mod told;

use crate::{
    args::{Args, listed},
    boite::{Boite, Said, word},
    council, talk, workflow,
};
use anyhow::{Context, Result, bail};
use api::{
    ThreadId, Time,
    council::{List as Councils, Status},
    team::{
        CONVERSATION, Get, ListModels, MemberParams, ModelsParams, OWNER_DEFAULT, ReadResult, ResultParams, ResumeTeam,
        Send, SendParams, Settlement, Spawn, StopTeam, Wait, WaitParams,
    },
    threads::{AboutParams, ThreadParams},
    workflows::{self, RunStatus},
};
use serde_json::{Map, Value, json};
use std::fs;
use told::{Row, choice, receipt, rows, state_of_team, summary};
pub use told::{elapsed, one_line};

pub const CONTEXT: [&str; 6] = ["--context", "--keep", "--drop", "--tools", "--rules", "--rules-file"];

pub async fn models(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let machine = boite.args.text("--machine").map(str::to_string);
    let there = machine.as_ref().map(|name| format!(" --machine {name}")).unwrap_or_default();
    let asked = ModelsParams { thread_id: boite.thread()?, machine, refresh: boite.args.has("--refresh") };
    let models = boite.call::<ListModels>(asked).await?;
    let mut lines = vec![format!(
        "models a child can run on: boite delegate spawn \"<brief>\"{there} --model <provider/model> \
             [--effort <level>] [--speed <tier>]"
    )];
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
        format!("subagents: {}", state_of_team(config, boite.agent.is_none())),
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
    boite.no_more_than(0)?;
    let detailed = boite.args.has("--details");
    let thread_id = boite.thread()?;
    let team = boite.call::<Get>(ThreadParams { thread_id }).await?;
    let runs = boite.call::<workflows::List>(ThreadParams { thread_id }).await?;
    let councils = boite.call::<Councils>(AboutParams { thread_id: Some(thread_id) }).await?.councils;
    let children = rows(&team.agents)?;
    let mut lines = vec![summary(&team, &children, &runs, boite.agent.is_none())];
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
    let mut value = json!(team);
    value["workflows"] = json!(runs);
    value["councils"] = json!(councils);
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

/// The profile that the first word names, as in `boite delegate spawn reviewer "Read the diff"`.
async fn profile(boite: &Boite) -> Result<Option<String>> {
    let [first, _, ..] = &boite.args.words[..] else { return Ok(None) };
    let is_name = first.len() <= 64 && first.chars().all(|sign| sign.is_ascii_alphanumeric() || "_-".contains(sign));
    if !is_name || boite.args.has("--profile") || boite.args.has("--model") {
        return Ok(None);
    }
    let team = boite.call::<Get>(ThreadParams { thread_id: boite.thread()? }).await?;
    let is_known = first == CONVERSATION || team.config.profiles.iter().any(|profile| profile.id == *first);
    Ok(is_known.then(|| first.clone()))
}

pub async fn spawn(boite: Boite) -> Result<Said> {
    let named = profile(&boite).await?;
    let task = boite.rest(
        usize::from(named.is_some()),
        "a brief: boite delegate spawn \"<brief>\" [--model <provider/model>] [--effort <level>] [--speed <tier>]",
    )?;
    let own = |name: &str| boite.args.text(name).map(str::to_string);
    let params = json!({
        "threadId": boite.thread()?, "task": task, "requestId": boite.request_id(), "title": own("--title"),
        "profileId": own("--profile").or(named), "model": own("--model"), "effort": own("--effort"), "speed": own("--speed"),
        "worktree": boite.args.has("--worktree"), "context": context(&boite.args)?,
        "machine": own("--machine"), "project": own("--project"),
    });
    let child = boite.call::<Spawn>(serde_json::from_value(params)?).await?;
    let all = rows(std::slice::from_ref(&child))?;
    let (row, thread) = (&all[0], &all[0].thread);
    let by = match &*child.profile_id {
        OWNER_DEFAULT => "owner default".into(),
        CONVERSATION => "this conversation".into(),
        route if route.contains('/') => "--model".into(),
        profile => format!("profile {profile}"),
    };
    let mut lines = vec![
        format!("agent: {}", thread.id),
        format!("model: {} ({by})", row.route()),
        format!("status: {}", word(&thread.status)),
    ];
    lines.extend(child.machine.iter().map(|machine| format!("machine: {}", machine.name)));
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

/// What the options on the context of a new conversation ask for. The core checks it.
pub fn context(args: &Args) -> Result<Option<Value>> {
    if !CONTEXT.iter().any(|option| args.has(option)) {
        return Ok(None);
    }
    let rules = match (args.text("--rules"), args.text("--rules-file")) {
        (Some(_), Some(_)) => bail!("--rules and --rules-file exclude each other"),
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
    if let Some(id) = boite.args.words.first().filter(|id| id.starts_with("cnl_")) {
        return council::stop(&boite, id.clone()).await;
    }
    let (thread_id, agent_id) = (boite.thread()?, member(&boite)?);
    let answer = boite.call::<StopTeam>(MemberParams { thread_id, agent_id }).await?;
    let mut lines = vec![format!("stopped: {}", answer.stopped)];
    if agent_id.is_none() {
        let config = boite.call::<Get>(ThreadParams { thread_id }).await?.config;
        if config.paused {
            lines.push(format!("subagents: {}", state_of_team(&config, boite.agent.is_none())));
        }
    }
    Said::new(lines, &answer)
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
    let offset = boite.args.words.get(2).map(|offset| offset.parse()).transpose().context("the offset is a number")?;
    let limit = boite.args.value("--limit")?;
    let asked = ResultParams { thread_id: boite.thread()?, agent_id, turn_id, offset, limit };
    let page = boite.call::<ReadResult>(asked).await?;
    let next = page.next_offset.map_or_else(|| "complete".into(), |next| next.to_string());
    Said::new([page.text.clone(), format!("next offset: {next}"), format!("total: {}", page.total)], &page)
}

/// To a child, to the parent, to a conversation within reach, or to whoever wrote the letter of that id.
pub async fn send(boite: Boite) -> Result<Said> {
    let to = boite.word(0, "an address: a thread id, a subagent, your parent or a message id")?;
    let (to, thread_id) = (to.trim_start_matches('@').to_string(), boite.thread()?);
    let text = boite.rest(1, "message text after the address")?;
    let to_thread_id = if to.starts_with("thr_") {
        to.parse().map_err(anyhow::Error::msg)?
    } else {
        let letters = boite.call::<Get>(ThreadParams { thread_id }).await?.messages;
        let found = letters.iter().find(|letter| letter.id == to && letter.to.thread_id == thread_id);
        match found.and_then(|letter| letter.from.thread_id.thread()) {
            Some(writer) => writer,
            None => return talk::send(&boite, &to, text).await,
        }
    };
    let params = SendParams { thread_id, to_thread_id, text: text.clone(), request_id: boite.request_id() };
    let letter = match boite.call::<Send>(params).await {
        // Not of its team: an ordinary conversation, which has other rules.
        Err(error) if error.to_string().starts_with("toThreadId") => return talk::send(&boite, &to, text).await,
        sent => sent?,
    };
    Said::new(receipt(&letter), &letter)
}
