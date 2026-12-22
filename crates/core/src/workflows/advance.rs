//! How a run goes on. Whatever happens to one is a change of its row, followed by [`advance`], which says what there is
//! to do about it. Nothing here reads or writes anything else, so a core that crashed goes on from the row it finds.

use super::{
    notices,
    plan::{TASK, body, links},
    values::{self, fill, holds, in_words, label, shaped},
};
use api::{
    ThreadId, Time,
    team::PauseOrigin,
    workflows::{Attempt, Instance, Node, Run, RunStatus, Step, StepStatus},
};
use serde_json::{Map, Value};

/// The longest answer that a run keeps, in characters.
pub const RESULT: usize = 4000;
/// How often an execution is asked for the right shape, the first time included.
const ATTEMPTS: u32 = 2;
/// How many executions a run may have at most, however it is limited.
const EXECUTIONS: usize = 64;
/// Why an execution ended when a person or an agent stopped it alone.
pub const STOPPED: &str = "Stopped";
const INTERRUPTED: &str = "Interrupted by a core restart";

/// What a run needs of the world.
pub enum Act {
    /// This execution needs a conversation.
    Start(String),
    /// It goes on in the one it has.
    Ask {
        thread: ThreadId,
        text: String,
        label: String,
    },
    Stop(ThreadId),
    /// There is something to tell the conversation it belongs to.
    Tell,
}

/// How an execution ended.
pub enum End {
    Answer(String),
    Stopped,
    Failed(String),
}

/// Does all that follows from what the row says by now.
pub fn advance(run: &mut Run, now: Time) -> Vec<Act> {
    settle(run, now);
    let mut acts = vec![];
    if run.status == RunStatus::Running {
        while open_next(run, now) {}
        acts = begin_next(run, now);
    }
    finish(run, now);
    if notices::news(run).is_some() {
        acts.push(Act::Tell);
    }
    acts
}

pub fn executions(run: &Run) -> impl Iterator<Item = &Instance> {
    run.nodes.iter().flat_map(|node| &node.instances)
}

fn executions_mut(run: &mut Run) -> impl Iterator<Item = &mut Instance> {
    run.nodes.iter_mut().flat_map(|node| &mut node.instances)
}

/// Which step, and which execution of it, a key names.
pub fn find(run: &Run, key: &str) -> Option<(usize, usize)> {
    run.nodes
        .iter()
        .enumerate()
        .find_map(|(n, node)| Some((n, node.instances.iter().position(|instance| instance.key == key)?)))
}

pub fn is_open(run: &Run) -> bool {
    matches!(run.status, RunStatus::Running | RunStatus::Paused)
}

fn is_broken(status: StepStatus) -> bool {
    matches!(status, StepStatus::Failed | StepStatus::Stopped)
}

/// What each step gave back: `null` when it was skipped, a list when it ran once per item.
pub fn values(run: &Run) -> Map<String, Value> {
    let all = run.nodes.iter().filter_map(|node| {
        let value = match node.status {
            StepStatus::Skipped => Value::Null,
            StepStatus::Done if node.for_each.is_some() => node.instances.iter().map(value).collect(),
            StepStatus::Done => node.instances.first().map_or(Value::Null, value),
            StepStatus::Waiting | StepStatus::Running | StepStatus::Failed | StepStatus::Stopped => return None,
        };
        Some((node.id.clone(), value))
    });
    all.collect()
}

/// What an execution gave back: its answer in the shape it has, else its words.
pub fn value(Instance { output, result, .. }: &Instance) -> Value {
    output.clone().unwrap_or_else(|| result.clone().into())
}

/// Closes the steps whose executions are all over.
fn settle(run: &mut Run, now: Time) {
    for n in 0..run.nodes.len() {
        let Node { status, instances, .. } = &run.nodes[n];
        let is_over = |one: &Instance| !matches!(one.status, StepStatus::Waiting | StepStatus::Running);
        if *status != StepStatus::Running || !instances.iter().all(is_over) {
            continue;
        }
        let one = |status| instances.iter().find(|one| one.status == status);
        let failed = one(StepStatus::Failed).or_else(|| one(StepStatus::Stopped));
        let (status, error) = failed.map_or((StepStatus::Done, None), |one| (one.status, one.error.clone()));
        close(&mut run.nodes[n], status, error, now);
        turn_loop(run, n, now);
    }
}

fn close(node: &mut Node, status: StepStatus, error: Option<String>, now: Time) {
    (node.status, node.error, node.finished_at) = (status, error, Some(now));
}

/// The last step of a loop is done: the loop is over, runs again, or had all its rounds.
fn turn_loop(run: &mut Run, n: usize, now: Time) {
    let Some(repeat) = run.plan.steps[n].repeat.clone().filter(|_| run.nodes[n].status == StepStatus::Done) else {
        return;
    };
    if holds(&repeat.until, &values(run).into()) {
        return;
    }
    let round = run.nodes[n].round.unwrap_or(1);
    if round < repeat.max {
        return rewind(run, n, false);
    }
    let error = format!(
        "{} still did not hold after {round} rounds of the loop from {}; a retry runs one more round",
        in_words(&repeat.until),
        repeat.from
    );
    close(&mut run.nodes[n], StepStatus::Failed, Some(error), now);
    run.nodes[n].exhausted = Some(true);
}

/// The loop that this step closes starts again. Its conversations go on, unless the round is to be a `fresh` one.
fn rewind(run: &mut Run, closing: usize, fresh: bool) {
    let step = &run.plan.steps[closing];
    let Some(repeat) = &step.repeat else { return };
    let body = body(&links(run), &repeat.from, &step.id);
    for node in run.nodes.iter_mut().filter(|node| body.contains(&node.id)) {
        node.spent = Some(node.spent.unwrap_or(0) + node.instances.len());
        node.previous = Some(std::mem::take(&mut node.instances));
        node.round = Some(node.round.unwrap_or(1) + 1);
        node.fresh_round = fresh.then_some(true);
        node.exhausted = None;
        wait_again(node);
    }
}

fn wait_again(node: &mut Node) {
    node.status = StepStatus::Waiting;
    (node.error, node.started_at, node.finished_at) = (None, None, None);
}

/// The step that closes the loop this one runs in.
pub fn loop_of<'a>(run: &'a Run, id: &str) -> Option<&'a Step> {
    let graph = links(run);
    let closes =
        |step: &&Step| step.repeat.as_ref().is_some_and(|repeat| body(&graph, &repeat.from, &step.id).contains(id));
    run.plan.steps.iter().find(closes)
}

/// A checkpoint that the conversation has not gone past.
pub fn holds_back(run: &Run, n: usize) -> bool {
    let node = &run.nodes[n];
    node.status == StepStatus::Done && node.continued != Some(true) && run.plan.steps[n].checkpoint
}

/// Whether what waits for this step may start. One that was skipped lets nothing past what it waited for itself.
fn is_passed(run: &Run, n: usize) -> bool {
    match run.nodes[n].status {
        StepStatus::Skipped => are_passed(run, &run.nodes[n].after),
        StepStatus::Done => !holds_back(run, n),
        StepStatus::Waiting | StepStatus::Running | StepStatus::Failed | StepStatus::Stopped => false,
    }
}

fn are_passed(run: &Run, ids: &[String]) -> bool {
    let place = |id: &String| run.nodes.iter().position(|node| node.id == *id);
    ids.iter().all(|id| place(id).is_none_or(|n| is_passed(run, n)))
}

/// A step that nothing was done for yet.
pub fn is_untouched(node: &Node) -> bool {
    node.status == StepStatus::Waiting && node.instances.is_empty()
}

/// Opens the steps whose turn has come. One that is skipped may be what another waited for.
fn open_next(run: &mut Run, now: Time) -> bool {
    let mut opened = false;
    for n in 0..run.nodes.len() {
        if is_untouched(&run.nodes[n]) && are_passed(run, &run.nodes[n].after) {
            if let Err((status, error)) = open(run, n, now) {
                run.nodes[n].started_at = Some(now);
                close(&mut run.nodes[n], status, error, now);
                turn_loop(run, n, now);
            }
            opened = true;
        }
    }
    opened
}

/// Makes the executions of a step, or says how it ended without any.
fn open(run: &mut Run, n: usize, now: Time) -> Result<(), (StepStatus, Option<String>)> {
    let mut values = Value::from(values(run));
    let failed = |error| Err((StepStatus::Failed, Some(error)));
    let step = &run.plan.steps[n];
    if step.when.as_ref().is_some_and(|when| !holds(when, &values)) {
        return Err((StepStatus::Skipped, None));
    }
    let items = match step.for_each.as_ref().map(|path| (path, values::at(&values, path))) {
        None => None,
        Some((_, Value::Array(items))) => Some(items),
        Some((path, other)) => return failed(format!("forEach: {path} is {}, not a list", described(&other))),
    };
    let count = items.as_ref().map_or(1, Vec::len);
    let used = run.nodes.iter().map(|node| node.instances.len() + node.spent.unwrap_or(0)).sum::<usize>();
    let most = run.limits.max_steps;
    if used + count > most {
        let what = if count == 1 { "execution" } else { "executions" };
        let narrow = if items.is_some() { " or narrow the list" } else { "" };
        return failed(format!(
            "{count} {what} would pass this run's limit of {most} ({used} used); raise limits.maxSteps up to \
             {EXECUTIONS}{narrow}"
        ));
    }
    if count == 0 {
        return Err((StepStatus::Done, None));
    }
    let mut instances = vec![];
    for (index, item) in items.as_ref().map_or(vec![(None, None)], |items| {
        items.iter().enumerate().map(|(index, item)| (Some(index), Some(item))).collect()
    }) {
        if let (Some(index), Some(item)) = (index, item) {
            (values["index"], values["item"]) = (index.into(), item.clone());
        }
        let task = fill(&step.task, &values);
        let size = task.chars().count();
        if size > TASK {
            return failed(format!(
                "the task is {size} characters once filled in; the limit is {TASK}. Pass a field rather than a whole \
                 output"
            ));
        }
        let mut instance = execution(run, n, index, items.as_deref().unwrap_or_default());
        instance.task = Some(task);
        instances.push(instance);
    }
    let node = &mut run.nodes[n];
    (node.instances, node.fresh_round) = (instances, None);
    (node.status, node.started_at, node.error) = (StepStatus::Running, Some(now), None);
    Ok(())
}

fn described(value: &Value) -> String {
    match value {
        Value::Null => "empty".into(),
        Value::String(text) => format!("the text {}", Value::from(clip(text, 40))),
        Value::Bool(value) => format!("the boolean {value}"),
        Value::Number(value) => format!("the number {value}"),
        Value::Array(_) | Value::Object(_) => "an object".into(),
    }
}

pub fn clip(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.into();
    }
    let start = text.chars().take(most.saturating_sub(40)).collect::<String>();
    start + "\n[Truncated; the step's conversation has the rest.]"
}

/// An execution that waits. In a loop it goes on in the conversation that had the same item the round before, if no
/// other item is like it.
fn execution(run: &Run, n: usize, index: Option<usize>, items: &[Value]) -> Instance {
    let (node, item) = (&run.nodes[n], index.map(|index| &items[index]));
    let identity = item.filter(|_| loop_of(run, &node.id).is_some()).map(Value::to_string);
    let before = node.previous.as_deref().unwrap_or_default();
    let same = match (&identity, index) {
        (_, None) => before.first(),
        (Some(_), Some(_)) if items.iter().filter(|other| Some(*other) == item).count() == 1 => {
            let mut same = before.iter().filter(|one| one.item_identity == identity);
            same.next().filter(|_| same.next().is_none())
        }
        _ => None,
    };
    let place = |index| format!("{}#{}", node.id, node.spent.unwrap_or(0) + index);
    let key = match (index, same) {
        (None, _) => node.id.clone(),
        (Some(_), Some(same)) => same.key.clone(),
        (Some(index), None) => place(index),
    };
    let mut new = Instance {
        key,
        index,
        label: item.map(label).unwrap_or_default(),
        item_identity: identity,
        previous_attempts: same.map(|same| same.previous_attempts.clone()).unwrap_or_default(),
        ..Instance::default()
    };
    match same {
        Some(same) if node.fresh_round == Some(true) => new.previous_attempts.extend(attempt(same)),
        Some(same) => {
            let Instance { thread_id, provider_id, account_id, model, effort, context_mode, .. } = same.clone();
            new = Instance { thread_id, provider_id, account_id, model, effort, context_mode, ..new };
        }
        None => {}
    }
    new
}

fn attempt(Instance { thread_id, started_at, finished_at, .. }: &Instance) -> Option<Attempt> {
    Some(Attempt { thread_id: (*thread_id)?, started_at: *started_at, finished_at: *finished_at })
}

fn free(run: &Run) -> usize {
    let running = executions(run).filter(|one| one.status == StepStatus::Running).count();
    if run.status == RunStatus::Running { run.limits.max_concurrent.saturating_sub(running) } else { 0 }
}

/// The executions that may begin now, in the order of the plan.
pub fn due(run: &Run) -> Vec<(usize, usize)> {
    let place = |(n, node): (usize, &Node)| (0..node.instances.len()).map(|i| (n, i)).collect::<Vec<_>>();
    let waits = |(n, i): &(usize, usize)| run.nodes[*n].instances[*i].status == StepStatus::Waiting;
    run.nodes.iter().enumerate().flat_map(place).filter(waits).take(free(run)).collect()
}

/// Whether one of those that may begin now has no conversation yet: that takes a moment.
pub fn is_starting(run: &Run) -> bool {
    due(run).iter().any(|(n, i)| run.nodes[*n].instances[*i].thread_id.is_none())
}

fn begin_next(run: &mut Run, now: Time) -> Vec<Act> {
    let due = due(run);
    let begin = |(n, i): (usize, usize)| match run.nodes[n].instances[i].thread_id {
        None => Act::Start(run.nodes[n].instances[i].key.clone()),
        Some(thread) => {
            let (text, label) = notices::prompt(run, n, i);
            begin(&mut run.nodes[n].instances[i], now);
            Act::Ask { thread, text, label }
        }
    };
    due.into_iter().map(begin).collect()
}

/// An execution is at work from here on.
pub fn begin(instance: &mut Instance, now: Time) {
    if instance.output_correction.take().is_none() {
        (instance.attempts, instance.started_at) = (1, Some(now));
    }
    instance.status = StepStatus::Running;
    (instance.error, instance.result, instance.output, instance.finished_at) = (None, None, None, None);
}

/// Ends a run whose steps are all over, unless a checkpoint holds the others back. A paused one fails when it goes on.
fn finish(run: &mut Run, now: Time) {
    if !is_open(run) || run.nodes.iter().any(|node| node.status == StepStatus::Running) {
        return;
    }
    let one = |status| run.nodes.iter().find(|node| node.status == status);
    let failed = one(StepStatus::Failed).or_else(|| one(StepStatus::Stopped));
    let is_held = (0..run.nodes.len()).any(|n| holds_back(run, n));
    let (status, error) = match failed {
        Some(node) if run.status == RunStatus::Running && !is_held => {
            let why = node.error.as_deref().unwrap_or(node.status.word());
            (RunStatus::Failed, Some(format!("{}: {why}", node.title)))
        }
        None if (0..run.nodes.len()).all(|n| is_passed(run, n)) => (RunStatus::Done, None),
        _ => return,
    };
    (run.status, run.error, run.finished_at) = (status, error, Some(now));
}

/// An execution at work ended. One whose answer has not the shape it was to have is asked for it once.
pub fn ended(run: &mut Run, (n, i): (usize, usize), end: End, now: Time) {
    let shape = &run.plan.steps[n].output;
    let instance = &mut run.nodes[n].instances[i];
    let mut over = |status, error| {
        (instance.status, instance.error, instance.finished_at) = (status, error, Some(now));
    };
    match end {
        End::Stopped => over(StepStatus::Stopped, Some(STOPPED.into())),
        End::Failed(why) => over(StepStatus::Failed, Some(why)),
        End::Answer(answer) => {
            instance.result = (!answer.trim().is_empty()).then(|| clip(&answer, RESULT));
            let missing = shape.as_ref().filter(|_| instance.output.is_none());
            match missing.map(|shape| (shape, shaped(&answer, shape))) {
                Some((shape, Err(wrong))) if instance.attempts < ATTEMPTS => {
                    instance.attempts += 1;
                    instance.status = StepStatus::Waiting;
                    instance.output_correction = Some(notices::correction(&wrong, shape));
                }
                Some((_, Err(wrong))) => {
                    (instance.status, instance.error) = (StepStatus::Failed, Some(format!("output: {wrong}")));
                    instance.finished_at = Some(now);
                }
                right => {
                    if let Some((_, Ok(value))) = right {
                        instance.output = Some(value);
                    }
                    (instance.status, instance.finished_at) = (StepStatus::Done, Some(now));
                }
            }
        }
    }
}

/// Runs again what failed or was stopped, of one step or of all of them. Says whether there was any.
pub fn retry(run: &mut Run, step: Option<&str>) -> bool {
    let is_target = |node: &Node| {
        step.is_none_or(|step| step == node.id)
            && (is_broken(node.status) || node.instances.iter().any(|one| is_broken(one.status)))
    };
    let targets = run.nodes.iter().map(is_target).collect::<Vec<_>>();
    if !targets.contains(&true) {
        return false;
    }
    for n in (0..run.nodes.len()).filter(|n| targets[*n]) {
        if run.nodes[n].exhausted == Some(true) && run.nodes[n].status == StepStatus::Failed {
            rewind(run, n, true);
        }
    }
    for (node, is_target) in run.nodes.iter_mut().zip(targets) {
        for one in node.instances.iter_mut().filter(|one| is_target && is_broken(one.status)) {
            one.previous_attempts.extend(attempt(one));
            one.status = StepStatus::Waiting;
            (one.thread_id, one.error, one.output_correction) = (None, None, None);
            (one.started_at, one.finished_at) = (None, None);
        }
        if node.instances.iter().any(|one| one.status == StepStatus::Waiting) {
            (node.status, node.error, node.finished_at) = (StepStatus::Running, None, None);
        } else if node.instances.is_empty()
            && (is_target && is_broken(node.status)
                || node.status == StepStatus::Stopped && run.status == RunStatus::Stopped)
        {
            wait_again(node);
        }
    }
    (run.finished_at, run.delivered) = (None, false);
    true
}

/// Somebody sent the conversation of a step that broke back to work: what it answers is the step's answer. Says
/// whether it is one of these.
pub fn take_back(run: &mut Run, (n, i): (usize, usize), now: Time) -> bool {
    let node = &mut run.nodes[n];
    let one = &mut node.instances[i];
    let was_cut = one.status == StepStatus::Waiting && one.error.as_deref() == Some(INTERRUPTED);
    if !(was_cut || is_broken(one.status)) || run.status == RunStatus::Stopped || run.status == RunStatus::Done {
        return false;
    }
    one.status = StepStatus::Running;
    one.started_at = one.started_at.or(Some(now));
    (one.error, one.result, one.output, one.finished_at) = (None, None, None, None);
    (node.status, node.error, node.finished_at) = (StepStatus::Running, None, None);
    if run.status == RunStatus::Failed {
        run.status = RunStatus::Running;
        (run.error, run.finished_at, run.delivered) = (None, None, false);
    }
    true
}

pub fn pause(run: &mut Run, by: PauseOrigin, at: Time, error: Option<String>) {
    run.status = RunStatus::Paused;
    (run.error, run.paused_by, run.paused_at) = (error, Some(by), Some(at));
}

pub fn go_on(run: &mut Run) {
    run.status = RunStatus::Running;
    (run.error, run.paused_by, run.paused_at) = (None, None, None);
}

/// The core went away under it: what was at work waits for somebody to have the run go on.
pub fn interrupt(run: &mut Run, now: Time) {
    pause(run, PauseOrigin::Restart, now, Some("The core restarted. Resume to continue.".into()));
    for one in executions_mut(run).filter(|one| one.status == StepStatus::Running) {
        (one.status, one.error) = (StepStatus::Waiting, Some(INTERRUPTED.into()));
    }
}

/// Ends it with all that it has at work. Nobody is told: whoever stops it knows.
pub fn stop(run: &mut Run, reason: &str, now: Time) -> Vec<Act> {
    let mut acts = vec![];
    for node in &mut run.nodes {
        for one in &mut node.instances {
            if matches!(one.status, StepStatus::Waiting | StepStatus::Running) {
                acts.extend(one.thread_id.map(Act::Stop));
                (one.status, one.error, one.finished_at) = (StepStatus::Stopped, Some(reason.into()), Some(now));
                one.output_correction = None;
            }
        }
        if node.status == StepStatus::Waiting {
            close(node, StepStatus::Stopped, Some(reason.into()), now);
        } else if node.status == StepStatus::Running {
            let has_failed = node.instances.iter().any(|one| one.status == StepStatus::Failed);
            close(node, if has_failed { StepStatus::Failed } else { StepStatus::Stopped }, None, now);
        }
    }
    (run.status, run.error, run.finished_at) = (RunStatus::Stopped, Some(reason.into()), Some(now));
    run.delivered = true;
    acts
}
