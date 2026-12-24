//! How a run goes on. Whatever happens to one is a change of its row, followed by [`advance`], which says what there is
//! to do about it. Nothing here reads or writes anything else, so a core that crashed goes on from the row it finds.

use super::{
    graph::{body, links},
    notices,
    open::{attempt, open_next},
    values::{clip, holds, in_words, shaped},
};
use api::{
    ThreadId, Time,
    team::PauseOrigin,
    workflows::{Correction, Instance, Lent, Node, Run, RunStatus, Step, StepStatus},
};
use serde_json::{Map, Value};

/// The longest answer that a run keeps, in characters.
pub const RESULT: usize = 4000;
/// How often an execution is asked for the right shape, the first time included.
const ATTEMPTS: u32 = 2;
/// Why an execution ended when a person or an agent stopped it alone.
pub const STOPPED: &str = "Stopped";
pub const INTERRUPTED: &str = "Interrupted by a core restart";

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
    /// The same for the child that this request got on another machine.
    StopThere(String),
    /// The same for what the machine of somebody else does for it.
    GiveUp(Box<Lent>),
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

pub fn close(node: &mut Node, status: StepStatus, error: Option<String>, now: Time) {
    (node.status, node.error, node.finished_at) = (status, error, Some(now));
}

/// The last step of a loop is done: the loop is over, runs again, or had all its rounds.
pub fn turn_loop(run: &mut Run, n: usize, now: Time) {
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

pub fn are_passed(run: &Run, ids: &[String]) -> bool {
    let place = |id: &String| run.nodes.iter().position(|node| node.id == *id);
    ids.iter().all(|id| place(id).is_none_or(|n| is_passed(run, n)))
}

/// A step that nothing was done for yet.
pub fn is_untouched(node: &Node) -> bool {
    node.status == StepStatus::Waiting && node.instances.is_empty()
}

/// Whether what a step has at work takes nothing of this machine, and its plan names no limit for all.
fn is_beside(run: &Run, n: usize) -> bool {
    let named = run.plan.limits.as_ref().and_then(|limits| limits.get("maxConcurrent"));
    run.plan.steps[n].compute.is_some() && named.is_none()
}

fn free(run: &Run) -> usize {
    let here = run.nodes.iter().enumerate().filter(|(n, _)| !is_beside(run, *n));
    let running = here.flat_map(|(_, node)| &node.instances).filter(|one| one.status == StepStatus::Running).count();
    if run.status == RunStatus::Running { run.limits.max_concurrent.saturating_sub(running) } else { 0 }
}

/// The executions that may begin now, in the order of the plan.
pub fn due(run: &Run) -> Vec<(usize, usize)> {
    let place = |(n, node): (usize, &Node)| (0..node.instances.len()).map(|i| (n, i)).collect::<Vec<_>>();
    let waits = |(n, i): &(usize, usize)| run.nodes[*n].instances[*i].status == StepStatus::Waiting;
    let mut free = free(run);
    let mut may_begin = |(n, _): &(usize, usize)| {
        let is_free = free > 0 || run.status == RunStatus::Running && is_beside(run, *n);
        free = free.saturating_sub(usize::from(!is_beside(run, *n)));
        is_free
    };
    run.nodes.iter().enumerate().flat_map(place).filter(waits).filter(|place| may_begin(place)).collect()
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
                Some((shape, Err(wrong)))
                    if let Some(there) = instance.machine.as_mut().filter(|it| it.corrections + 1 < ATTEMPTS) =>
                {
                    there.corrections += 1;
                    let request_id = format!("{}:output-{}", there.request_id, there.corrections);
                    there.correction = Some(Correction { request_id, text: notices::correction(&wrong, shape, true) });
                }
                Some((shape, Err(wrong)))
                    if instance.machine.is_none() && instance.compute.is_none() && instance.attempts < ATTEMPTS =>
                {
                    instance.attempts += 1;
                    instance.status = StepStatus::Waiting;
                    instance.output_correction = Some(notices::correction(&wrong, shape, false));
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
    // What another machine does goes on there.
    for one in executions_mut(run).filter(|one| one.status == StepStatus::Running && one.compute.is_none()) {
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
                acts.extend(one.machine.as_ref().map(|there| Act::StopThere(there.request_id.clone())));
                acts.extend(one.compute.clone().map(Box::new).map(Act::GiveUp));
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
