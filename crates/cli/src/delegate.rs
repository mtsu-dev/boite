//! `boite delegate` and `boite send`: the subagents of a conversation. Every answer is a few lines that a model reads
//! back cheaply: one row for each child, then the one step that makes sense next.

use crate::{
    args::Args,
    commands::{Boite, Said},
    council, talk, workflow,
};
use anyhow::{Context, Result, bail};
use api::{
    ThreadId, Time,
    council::{List as Councils, ListParams as CouncilsParams, Status},
    letters::Letter,
    providers::Choice,
    team::{
        CONVERSATION, Child, Config, Get, GetParams, ListModels, MemberParams, ModelChoice, ModelsParams, Need,
        OWNER_DEFAULT, PauseOrigin, ReadResult, ResultParams, ResumeTeam, Send, SendParams, Settlement, Spawn,
        StopTeam, Team, Wait, WaitParams,
    },
    threads::{BackgroundWait, Interruption, Thread, ThreadStatus},
    turns::TurnStatus,
    workflows::{self, ListParams, Run, RunStatus},
};
use serde_json::{Map, Value, json};
use std::fs;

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

fn choice(it: &ModelChoice) -> String {
    let default = it.default_effort.as_ref().map(|effort| format!(" (default {effort})")).unwrap_or_default();
    let efforts = match &it.efforts[..] {
        [] => " (no reasoning levels)".into(),
        efforts => format!(" effort={}{default}", efforts.join("|")),
    };
    // The id is what `--speed` stores and a list shows; a label that says something else stands in front of it.
    let tier = |Choice { id, label, .. }: &Choice| match (id.trim(), label.trim()) {
        ("", label) => label.to_string(),
        (id, label) if label.is_empty() || label.eq_ignore_ascii_case(id) => id.into(),
        (id, label) => format!("{label} ({id})"),
    };
    let speeds = it.speeds.iter().map(tier).collect::<Vec<_>>().join("|");
    let speeds = if speeds.is_empty() { speeds } else { format!(" speed={speeds}") };
    let current = if it.current { " [this conversation]" } else { "" };
    format!("{}/{} {}{efforts}{speeds}{current}", it.provider_id, it.model, json!(it.name))
}

pub async fn profiles(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let team = boite.call::<Get>(GetParams { thread_id: boite.thread()? }).await?;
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
    let team = boite.call::<Get>(GetParams { thread_id }).await?;
    let runs = boite.call::<workflows::List>(ListParams { thread_id }).await?;
    let councils = boite.call::<Councils>(CouncilsParams { thread_id: Some(thread_id) }).await?.councils;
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

fn summary(team: &Team, children: &[Row], runs: &[Run], owner: bool) -> String {
    let states: Vec<_> = children.iter().map(Row::state).collect();
    let count = |wanted: &[&str]| states.iter().filter(|state| wanted.contains(state)).count();
    let interrupted = match count(&["interrupted"]) {
        0 => String::new(),
        some => format!(", {some} interrupted"),
    };
    let running = runs.iter().filter(|run| run.status == RunStatus::Running).count();
    let workflows = match runs.len() {
        0 => String::new(),
        1 => "; 1 workflow".into(),
        some => format!("; {some} workflows"),
    };
    format!(
        "subagents: {}; {} running, {} waiting, {} done, {} failed, {} stopped{interrupted}{workflows}",
        state_of_team(&team.config, owner),
        count(&["queued", "running", "approval", "question"]) + running,
        count(&["waiting"]),
        count(&["done"]),
        count(&["failed"]),
        count(&["stopped"]),
    )
}

fn state_of_team(config: &Config, owner: bool) -> String {
    if !config.enabled {
        return "off".into();
    }
    if !config.paused {
        return "on".into();
    }
    let by = config.paused_by.unwrap_or(PauseOrigin::Owner);
    let (who, how) = match by {
        PauseOrigin::Owner => ("by the owner", "the owner resumes it in Subagents > Settings"),
        PauseOrigin::Stop => {
            ("by the owner's Stop", "boite delegate resume after the owner writes to this conversation again")
        }
        PauseOrigin::Agent => ("by its agent", "boite delegate resume"),
        PauseOrigin::Restart => ("by a restart", "boite delegate resume"),
    };
    format!("paused {who} ({})", if owner { "boite delegate resume" } else { how })
}

/// A child, with its conversation read.
struct Row<'a> {
    child: &'a Child,
    thread: Thread,
}

fn rows(children: &[Child]) -> Result<Vec<Row<'_>>> {
    children.iter().map(|child| Ok(Row { child, thread: child.thread.read()? })).collect()
}

impl Row<'_> {
    /// `question`: it waits for an answer. `approval`: for a permission, which only the user gives. `waiting`: its turn
    /// ended on work that will wake it. `interrupted`: that work ended without doing so.
    fn state(&self) -> &'static str {
        let blocks = |need: &&Need| matches!(need, Need::Permission { .. } | Need::Question { blocking: true, .. });
        match self.thread.status {
            ThreadStatus::Waiting => {
                return match self.child.needs_input.iter().find(blocks) {
                    Some(Need::Question { .. }) => "question",
                    _ => "approval",
                };
            }
            ThreadStatus::Queued => return "queued",
            ThreadStatus::Running => return "running",
            ThreadStatus::Idle | ThreadStatus::Error => {}
        }
        match &self.thread.background_wait {
            Some(BackgroundWait::Waiting { .. }) => return "waiting",
            Some(BackgroundWait::Interrupted { .. }) => return "interrupted",
            None => {}
        }
        match self.child.last_turn.as_ref().map(|turn| turn.status) {
            Some(TurnStatus::Done) => "done",
            Some(TurnStatus::Error) => "failed",
            Some(TurnStatus::Stopped) => "stopped",
            Some(TurnStatus::Queued) => "queued",
            Some(TurnStatus::Running) => "running",
            None => "idle",
        }
    }

    fn is_active(&self) -> bool {
        matches!(self.thread.status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting)
    }

    fn is_busy(&self) -> bool {
        self.is_active() || matches!(self.thread.background_wait, Some(BackgroundWait::Waiting { .. }))
    }

    /// `codex/gpt-6.3-astra effort=high speed=priority`.
    fn route(&self) -> String {
        let Thread { provider_id, model, effort, speed, context_mode, .. } = &self.thread;
        let named = |name: &str, value: &Option<String>| {
            value.as_ref().map(|value| format!(" {name}={value}")).unwrap_or_default()
        };
        let context = context_mode.as_ref().map(|context| {
            format!(" context={}{}", context.label, if context.rules.is_some() { "+rules" } else { "" })
        });
        format!(
            "{provider_id}/{}{}{}{}",
            model.as_deref().unwrap_or("default"),
            named("effort", effort),
            named("speed", speed),
            context.unwrap_or_default()
        )
    }

    fn lines(&self, detailed: bool) -> Vec<String> {
        let (now, thread, id) = (Time::now(), &self.thread, self.thread.id);
        let wait = thread.background_wait.as_ref();
        let end = match (wait, &self.child.last_turn) {
            _ if self.is_busy() => now,
            (Some(BackgroundWait::Interrupted { at, .. }), _) => *at,
            (_, Some(turn)) => turn.finished_at.unwrap_or(now),
            _ => now,
        };
        let time = elapsed(thread.created_at, end);
        let there = self.child.machine.as_ref().map(|machine| format!(" on {}", machine.name)).unwrap_or_default();
        let mut lines = vec![format!("{id} {} {time} {}{there} {}", self.state(), self.route(), json!(thread.title))];
        match wait {
            Some(BackgroundWait::Waiting { r#for, since, .. }) => {
                lines.push(format!("  waiting for: {} ({})", one_line(r#for, 200), elapsed(*since, now)));
            }
            Some(BackgroundWait::Interrupted { r#for, reason, .. }) => {
                let why = match reason {
                    Interruption::Cancelled => "the task was cancelled",
                    Interruption::NoLongerReported => "its agent stopped reporting the task (its process ended)",
                    Interruption::SessionEnded => "its agent process was ended",
                    Interruption::CoreRestarted => "Boite or the PC restarted",
                };
                lines.push(format!(
                    "  interrupted: {} ended without waking it ({why}); boite send {id} \"<instruction>\" resumes it",
                    one_line(r#for, 200)
                ));
            }
            None => {}
        }
        lines.extend(self.child.needs_input.iter().map(|need| need.line(id)));
        lines.extend(self.child.worktree.iter().map(|worktree| format!("  {}", worktree.line())));
        lines.extend(self.result(wait.is_some(), detailed));
        lines
    }

    /// What its last turn answered, or how to read that. One that waits for its work only said how far it is.
    fn result(&self, checkpoint: bool, detailed: bool) -> Option<String> {
        let result = self.child.result.as_ref().filter(|_| !self.is_active())?;
        let read = self.child.result_ref.map(|at| format!("boite delegate result {} {}", at.agent_id, at.turn_id));
        let read = read.unwrap_or_else(|| "boite delegate list --details".into());
        let what = if checkpoint { "checkpoint" } else { "result" };
        if !detailed {
            return Some(format!("  {what}: {read}"));
        }
        let rest = if result.chars().count() > 300 { format!(" (full: {read})") } else { String::new() };
        Some(format!("  {what}: {}{rest}", one_line(result, 300)))
    }
}

/// `42s`, `3m05s`, `1h02m`.
pub fn elapsed(from: Time, to: Time) -> String {
    let seconds = (to.0 - from.0).max(0).saturating_add(500) / 1000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m{:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

pub fn one_line(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= most { flat } else { flat.chars().take(most - 3).collect::<String>() + "..." }
}

pub async fn spawn(boite: Boite) -> Result<Said> {
    let task = boite.rest(
        0,
        "a brief: boite delegate spawn \"<brief>\" [--model <provider/model>] [--effort <level>] [--speed <tier>]",
    )?;
    let own = |name: &str| boite.args.text(name).map(str::to_string);
    let params = json!({
        "threadId": boite.thread()?, "task": task, "requestId": request(&boite), "title": own("--title"),
        "profileId": own("--profile"), "model": own("--model"), "effort": own("--effort"), "speed": own("--speed"),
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
        format!("status: {}", json!(thread.status).as_str().unwrap_or_default()),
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

pub fn request(boite: &Boite) -> String {
    let given = boite.args.text("--request-id").map(str::to_string);
    given.unwrap_or_else(|| String::from_utf8_lossy(&api::random::<24>("req_")).into())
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
    let list = |option| {
        let names = args.text(option)?.split(',').map(str::trim).filter(|name| !name.is_empty());
        Some(json!(names.collect::<Vec<_>>()))
    };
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
        let config = boite.call::<Get>(GetParams { thread_id }).await?.config;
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
        format!("state: {}", json!(answer.state).as_str().unwrap_or_default()),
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
        let letters = boite.call::<Get>(GetParams { thread_id }).await?.messages;
        match letters.iter().find(|letter| letter.id == to && letter.to.thread_id == thread_id) {
            Some(letter) => letter.from.thread_id,
            None => return talk::send(&boite, &to, text).await,
        }
    };
    let params = SendParams { thread_id, to_thread_id, text: text.clone(), request_id: request(&boite) };
    let letter = match boite.call::<Send>(params).await {
        // Not of its team: an ordinary conversation, which has other rules.
        Err(error) if error.to_string().starts_with("toThreadId") => return talk::send(&boite, &to, text).await,
        sent => sent?,
    };
    Said::new(receipt(&letter), &letter)
}

/// What a letter became: the answer to a question its child waited on, or mail for its next turn.
fn receipt(letter: &Letter) -> [String; 3] {
    let (what, then) = match &letter.answered {
        Some(question) => (format!("answered: question {question}"), "It goes on with that answer."),
        None => (
            format!("status: {}", json!(letter.status).as_str().unwrap_or_default()),
            "Delivered at its next tool boundary or turn. A receipt is not an answer.",
        ),
    };
    [format!("message: {}", letter.id), what, then.into()]
}

#[cfg(test)]
mod tests {
    use super::{elapsed, one_line};
    use api::Time;

    #[test]
    fn times_and_texts_are_short() {
        for (ms, expected) in [(-5, "0s"), (42_400, "42s"), (185_000, "3m05s"), (3_720_000, "1h02m")] {
            assert_eq!(elapsed(Time(0), Time(ms)), expected);
        }
        assert_eq!(one_line("a  b\nc", 5), "a b c");
        assert_eq!(one_line("abcdefgh", 6), "abc...");
    }
}
