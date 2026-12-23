//! `boite workflow`: plans go in as JSON, in a file or as they are, and runs come back as one line per step.

mod told;

use crate::boite::{Boite, Said, word};
use anyhow::{Context, Result, bail};
use api::{
    panel::{Open, OpenParams, Surface},
    threads::ThreadParams,
    workflows::{
        Action, Check, CheckParams, Control, ControlParams, Edit, EditParams, Extend, ExtendParams, Get, GetParams,
        List, ListTemplates, Node, Output, OutputParams, Run, SaveTemplate, SaveTemplateParams, Start, StartParams,
        StepStatus, Template,
    },
};
use serde_json::{Value, json};
use std::{env, fs};
pub use told::row;
use told::{brief, execution, head, lines, short, step};

/// The whole manual of plans: whoever writes one may never have seen Boite before.
pub const HELP: &str = r#"A workflow is a JSON plan the core runs for you: every step is a child
agent, a step starts as soon as the steps it depends on end, and the results
come back to you in one message. Delegation need not be enabled. If it is
enabled and paused, the pause blocks plan checks and new runs.

{
  "name": "Review the parser",
  "limits": { "maxConcurrent": 3, "maxSteps": 24 },
  "steps": [
    { "id": "scan",
      "task": "List the source files of src/parser that changed this week.",
      "output": { "files": ["string"] } },
    { "id": "review", "forEach": "scan.files", "model": "codex/gpt-6.3-astra", "effort": "high",
      "task": "Review {{item}} for malformed-input bugs. Do not edit files.",
      "output": { "bugs": [{ "line": "number", "text": "string" }] } },
    { "id": "fix", "when": { "path": "review.bugs", "notEmpty": true },
      "task": "Fix these bugs, one commit each: {{review.bugs}}" },
    { "id": "report", "after": ["fix"],
      "task": "Summarize what was reviewed and fixed: {{review}}" }
  ]
}

Fields of a step:
  id        letters, digits, _ or -, starting with a letter, 32 at most
  task      the brief; {{step}}, {{step.field}}, {{item}}, {{index}} are filled in.
            The step sees only this text: name its files and how to verify.
  model     optional: provider/model from boite delegate models, any harness;
            left out, the step runs on this conversation's model
  effort    optional: a reasoning level that model lists
  profile   optional: a profile id from boite delegate profiles
  after     step ids that must end first (steps named anywhere else are added)
  forEach   a path to a list: one execution per item, {{item}} is the item
  when      { "path": ..., "equals": value | "notEquals": value | "in": [values]
            | "notEmpty": true | "empty": true }; on a fanned-out step's path,
            equals and in hold when every item matches
  repeat    on the step that closes a loop: { "from": step, "until": condition,
            "max": rounds }. While until does not hold once this step ends,
            from, this step and every step between them run again (max 2 to 10,
            3 by default), each in its own conversation, told what this step
            said; out of rounds the step fails and a retry runs one round more
  output    the JSON shape the step must return: "string", "number",
            "boolean", "any", [shape], or { "key": shape }
  checkpoint optional: true holds the steps after it once it ends, and the
            run's end, until you continue; you are woken with its result
  worktree  optional: true runs the step in a git worktree of its own,
            branched from your HEAD; the summary names its branch to merge
A path reads a step's output (or its answer when it has none). On a fanned-out
step, "review.bugs" collects the bugs of every item into one list.

Run it: write the plan to a file, boite workflow check plan.json, then
boite workflow run plan.json. Report the run ID, then keep working or end your
turn: the results arrive as one message, do not poll. boite delegate list
shows its progress; boite workflow show <run-id> reports each step's state.
Add a step id or execution key (such as review#0) for its result, or
--details for the full run.

A step with output returns it with boite workflow output '<json>' or a final
```json block; the core checks the shape and asks once more on a mismatch.
Steps share this checkout unless they set worktree: give parallel steps distinct files. A failed step
stops new launches and is reported to you at once, while running steps finish;
boite workflow retry <run-id> <step> runs it again with what it held back, and
boite workflow retry <run-id> runs every failed step.

A fix and review loop: the reviewer closes it, the fixer reads its verdict.
  { "id": "fix", "task": "Fix what the review asks for, or implement X first." },
  { "id": "review", "after": ["fix"], "output": { "verdict": "string", "notes": "string" },
    "task": "Review the diff. verdict is APPROVE or CHANGES.",
    "repeat": { "from": "fix", "until": { "path": "review.verdict", "equals": "APPROVE" }, "max": 4 } }
Steps after a loop read it through its closing step; worktree steps do not run
in a loop.

Change the plan on the way. A step with "checkpoint": true wakes you with its
result once it ends; the steps after it wait. Then, on any step that has not
started yet (outside loops):
  boite workflow edit <run-id> '{"id": "fix", "task": "...", "model": null}'
            replaces the fields given, null removes one, checked as a new step
  boite workflow skip <run-id> <step>       skipped, as a false when
  boite workflow extend <run-id> <steps>    more steps, which may follow any step
  boite workflow continue <run-id> [step]   the steps after the checkpoint start;
            on a step still to end, it will not hold
A held checkpoint keeps the run open, so continue it even with nothing after it."#;

/// Whatever comes after `workflow` that is no command of it.
pub async fn help(boite: Boite) -> Result<Said> {
    bail!("workflow: unknown action {}; boite workflow help", boite.word(0, "an action: boite workflow help")?)
}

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
    begin(boite, json!(template.plan), Some(template.id.clone())).await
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
    let (thread_id, name) = (boite.thread()?, boite.word(0, "a name for the plan, then a plan or a run")?.to_string());
    let plan = match &boite.args.words[1..] {
        [run_id] if run_id.starts_with("wfr_") => {
            json!(boite.call::<Get>(GetParams { thread_id, run_id: run_id.clone() }).await?.plan)
        }
        _ => plan(&boite, 1, "workflow save")?,
    };
    // A person refreshes a plan by its name: it is said, so that none goes unnoticed.
    let earlier = kept(&boite).await?.into_iter().find(|one| one.name == name.trim());
    let asked = SaveTemplateParams { thread_id, name, plan, template_id: None };
    let template = boite.call::<SaveTemplate>(asked).await?;
    let mut lines = vec![format!("template: {}", template.id), format!("name: {}", template.name)];
    let replaced =
        |one: Template| format!("replaced: the plan of {} steps saved under this name", one.plan.steps.len());
    lines.extend(earlier.map(replaced));
    Said::new(lines, &template)
}

async fn begin(boite: Boite, plan: Value, template_id: Option<String>) -> Result<Said> {
    let asked = StartParams { thread_id: boite.thread()?, plan, request_id: boite.request_id(), template_id };
    let run = boite.call::<Start>(asked).await?;
    // It runs whether or not anybody looks at it.
    let surface = Surface::Workflow { run_id: Some(run.id.to_string()) };
    let shown = boite.call::<Open>(OpenParams { thread_id: boite.thread()?, surface }).await;
    let mut lines = lines(&run);
    let is_shown = shown.is_ok_and(|shown| shown.shown);
    lines.push(format!("shown to the user: {}", if is_shown { "yes" } else { "no" }));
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
    boite.word(1, "one run id and one step that has not started")?;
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
    let id = boite.args.words.first().cloned();
    id.with_context(|| format!("workflow {action} needs a run id from boite workflow list"))
}

/// The JSON that was typed from a word on, or that the file of this name holds.
fn plan(boite: &Boite, from: usize, what: &str) -> Result<Value> {
    let typed = boite.args.words.get(from..).unwrap_or_default().join(" ");
    let typed = typed.trim();
    if typed.is_empty() {
        bail!("{what}: pass a JSON file or inline JSON");
    }
    let text = if typed.starts_with(['{', '[']) {
        typed.to_string()
    } else {
        let path = env::current_dir()?.join(typed);
        fs::read_to_string(&path).with_context(|| format!("{what}: {} cannot be read", path.display()))?
    };
    serde_json::from_str(&text).map_err(|error| anyhow::anyhow!("{what}: not JSON ({error})"))
}
