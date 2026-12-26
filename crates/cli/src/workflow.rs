//! `boite workflow`: plans go in as JSON, in a file or as they are, and runs come back as one line per step.

mod told;

use crate::{
    boite::{Boite, Said, word},
    show, usage,
};
use anyhow::{Context, Result, bail};
use api::{
    panel::Surface,
    threads::ThreadParams,
    workflows::{
        Action, Check, CheckParams, Control, ControlParams, Edit, EditParams, Extend, ExtendParams, Get, GetParams,
        List, ListTemplates, Node, Output, OutputParams, Run, SaveTemplate, SaveTemplateParams, Start, StartParams,
        StepStatus, Template,
    },
};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read},
};
pub use told::row;
use told::{brief, execution, head, lines, short, step};

pub async fn check(boite: Boite) -> Result<Said> {
    let plan = plan(&boite, 0, "workflow check")?;
    let checked = boite.call::<Check>(CheckParams { thread_id: boite.thread()?, plan }).await?;
    let mut lines = vec!["plan: valid".to_string()];
    lines.extend(checked.levels.iter().enumerate().map(|(i, ids)| format!("column {}: {}", i + 1, ids.join(", "))));
    Said::new(lines, &checked)
}

pub async fn run(boite: Boite) -> Result<Said> {
    let plan = plan(&boite, 0, "workflow run")?;
    begin(boite, plan, None).await
}

/// Runs a plan that was kept.
pub async fn start(boite: Boite) -> Result<Said> {
    let name = boite.rest(0, "the name of a template: boite workflow templates lists them")?;
    let all = kept(&boite).await?;
    let is = |one: &&Template| one.id == name || one.name.to_lowercase() == name.to_lowercase();
    let template = all.iter().find(is);
    let template = template.with_context(|| format!("no template {name:?}; boite workflow templates lists them"))?;
    begin(boite, api::to_value(&template.plan)?, Some(template.id.clone())).await
}

async fn kept(boite: &Boite) -> Result<Vec<Template>> {
    boite.call::<ListTemplates>(ThreadParams { thread_id: boite.thread()? }).await
}

pub async fn templates(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let all = kept(&boite).await?;
    if all.is_empty() {
        return Said::new(["templates: none".into()], &all);
    }
    let line = |Template { id, name, plan, .. }: &Template| format!("{id} {name:?} {} steps", plan.steps.len());
    Said::new(all.iter().map(line), &all)
}

pub async fn save(boite: Boite) -> Result<Said> {
    let (thread_id, name) = (boite.thread()?, boite.word(0, "a name, then a plan or a run id")?.to_string());
    let plan = match boite.args.words.get(1) {
        Some(run_id) if run_id.starts_with("wfr_") => {
            boite.no_more_than(2)?;
            json!(boite.call::<Get>(GetParams { thread_id, run_id: run_id.clone() }).await?.plan)
        }
        _ => plan(&boite, 1, "workflow save")?,
    };
    let before = kept(&boite).await?.into_iter().find(|one| one.name == name.trim());
    let asked = SaveTemplateParams { thread_id, name, plan, template_id: None };
    let template = boite.call::<SaveTemplate>(asked).await?;
    let mut lines = vec![format!("template: {}", template.id), format!("name: {}", template.name)];
    let replaced =
        |one: Template| format!("replaced: the plan of {} steps saved under this name", one.plan.steps.len());
    lines.extend(before.map(replaced));
    Said::new(lines, &template)
}

async fn begin(boite: Boite, plan: Value, template_id: Option<String>) -> Result<Said> {
    let asked = StartParams { thread_id: boite.thread()?, plan, request_id: boite.request_id(), template_id };
    let run = boite.call::<Start>(asked).await?;
    // A panel that nobody can open takes nothing from the run.
    let shown = show::reveal(&boite, Surface::Workflow { run_id: Some(run.id.to_string()) }).await;
    let mut lines = lines(&run);
    lines.push(format!("shown to the user: {}", if shown.is_ok_and(|panel| panel.shown) { "yes" } else { "no" }));
    lines.push(
        "The results arrive as one message when the run ends. Do other work or end your turn; do not poll.".into(),
    );
    Said::new(lines, &run)
}

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let runs = boite.call::<List>(ThreadParams { thread_id: boite.thread()? }).await?;
    let rows = runs.iter().map(|run| {
        let is_over = |node: &&Node| matches!(node.status, StepStatus::Done | StepStatus::Skipped);
        json!({
            "id": run.id, "name": run.name, "status": run.status, "updatedAt": run.updated_at,
            "completedSteps": run.nodes.iter().filter(is_over).count(), "totalSteps": run.nodes.len(),
            "error": run.error.as_deref().map(short),
        })
    });
    let rows = rows.collect::<Vec<_>>();
    let line = |(run, row): (&Run, &Value)| {
        let (id, status) = (run.id, run.status.word());
        format!("{id} {status} {} {}/{} steps", row["name"], row["completedSteps"], row["totalSteps"])
    };
    let mut lines = runs.iter().zip(&rows).map(line).collect::<Vec<_>>();
    if lines.is_empty() {
        lines.push("workflows: none".into());
    }
    Said::new(lines, &rows)
}

pub async fn show(boite: Boite) -> Result<Said> {
    boite.no_more_than(2)?;
    let run = boite.call::<Get>(GetParams { thread_id: boite.thread()?, run_id: run_id(&boite, "show")? }).await?;
    let (one, all) = (boite.args.words.get(1), boite.args.has("--details"));
    let nodes = match one {
        Some(one) if !all => {
            let nodes = run.nodes.iter().filter_map(|node| part(node, one)).collect::<Vec<_>>();
            if nodes.is_empty() {
                bail!("workflow show: no step or execution {} in {}", json!(one), run.id);
            }
            nodes
        }
        _ => run.nodes.clone(),
    };
    let is_detailed = all || one.is_some();
    let mut lines = head(&run, is_detailed);
    for node in &nodes {
        lines.push(step(&run, node, is_detailed));
        lines.extend(node.instances.iter().flat_map(|one| execution(one, is_detailed)));
    }
    if all {
        return Said::new(lines, &run);
    }
    if one.is_some() {
        return Said::new(lines, &json!({ "id": run.id, "status": run.status, "nodes": nodes }));
    }
    lines.push(format!("Results: boite workflow show {} <step-or-execution>", run.id));
    Said::new(lines, &brief(&run))
}

/// A step, or only that execution of it.
fn part(node: &Node, name: &str) -> Option<Node> {
    if node.id == name {
        return Some(node.clone());
    }
    let one = node.instances.iter().find(|one| one.key == name)?;
    Some(Node { instances: vec![one.clone()], previous: None, ..node.clone() })
}

pub async fn extend(boite: Boite) -> Result<Said> {
    let steps = match plan(&boite, 1, "workflow extend")? {
        Value::Object(mut whole) => whole.remove("steps").unwrap_or_default(),
        steps => steps,
    };
    let (thread_id, run_id) = (boite.thread()?, run_id(&boite, "extend")?);
    let run = boite.call::<Extend>(ExtendParams { thread_id, run_id, steps, request_id: boite.request_id() }).await?;
    Said::new(lines(&run), &run)
}

pub async fn edit(boite: Boite) -> Result<Said> {
    let step = plan(&boite, 1, "workflow edit")?;
    let (thread_id, run_id) = (boite.thread()?, run_id(&boite, "edit")?);
    let run = boite.call::<Edit>(EditParams { thread_id, run_id, step, request_id: boite.request_id() }).await?;
    Said::new(lines(&run), &run)
}

pub async fn pause(boite: Boite) -> Result<Said> {
    control(boite, Action::Pause, 1).await
}

pub async fn resume(boite: Boite) -> Result<Said> {
    control(boite, Action::Resume, 1).await
}

pub async fn stop(boite: Boite) -> Result<Said> {
    control(boite, Action::Stop, 1).await
}

pub async fn retry(boite: Boite) -> Result<Said> {
    control(boite, Action::Retry, 2).await
}

pub async fn go_on(boite: Boite) -> Result<Said> {
    control(boite, Action::Continue, 2).await
}

pub async fn skip(boite: Boite) -> Result<Said> {
    if boite.args.words.len() != 2 {
        usage!("workflow skip takes one run id and one step that has not started");
    }
    control(boite, Action::Skip, 2).await
}

async fn control(boite: Boite, action: Action, most: usize) -> Result<Said> {
    boite.no_more_than(most)?;
    let (run_id, step_id) = (run_id(&boite, &word(&action))?, boite.args.words.get(1).cloned());
    let run = boite.call::<Control>(ControlParams { thread_id: boite.thread()?, run_id, action, step_id }).await?;
    Said::new(lines(&run), &run)
}

pub async fn output(boite: Boite) -> Result<Said> {
    let typed = boite.args.words.join(" ");
    let value = serde_json::from_str(&typed).or_else(|_| plan(&boite, 0, "workflow output"))?;
    let accepted = boite.call::<Output>(OutputParams { thread_id: boite.thread()?, value }).await?;
    let lines = [
        format!("accepted: {}", accepted.step),
        "End your turn with a short summary; the output is already recorded.".into(),
    ];
    Said::new(lines, &accepted)
}

fn run_id(boite: &Boite, action: &str) -> Result<String> {
    match boite.args.words.first() {
        Some(id) => Ok(id.clone()),
        None => usage!("workflow {action} needs a run id from boite workflow list"),
    }
}

/// The JSON that was typed from a word on, or that the file of this name holds.
fn plan(boite: &Boite, from: usize, what: &str) -> Result<Value> {
    let typed = boite.args.words.get(from..).unwrap_or_default().join(" ");
    let typed = typed.trim();
    if typed.is_empty() {
        usage!("{what}: pass a JSON file or inline JSON");
    }
    let text = if typed.starts_with(['{', '[']) {
        typed.as_bytes().to_vec()
    } else if typed == "-" {
        let mut piped = vec![];
        io::stdin().read_to_end(&mut piped)?;
        piped
    } else {
        let path = env::current_dir()?.join(typed);
        if !path.exists() {
            bail!("{what}: {} does not exist", path.display());
        }
        fs::read(&path)?
    };
    api::json::read(&text).map_err(|error| anyhow::anyhow!("{what}: not JSON ({error})"))
}
