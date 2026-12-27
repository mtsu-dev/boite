//! The shape of a workflow: which steps can go together, which waits for which, and what runs again. It is worked out
//! once for a plan, whatever becomes of its steps.

use api::workflows::Run;
use std::collections::HashMap;

/// The steps by their place in the run.
#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    /// What it was made from: each step with those it waits for.
    steps: Vec<(String, Vec<String>)>,
    /// And the ends of each loop.
    ends: Vec<(String, String)>,
    pub phases: Vec<Vec<usize>>,
    /// From a step to one that waits for it. What another one already tells is left out.
    pub edges: Vec<(usize, usize)>,
    pub loops: Vec<Loop>,
}

/// Steps that run again until something holds, from the first of them to the one that says so.
#[derive(Debug, PartialEq)]
pub struct Loop {
    pub from: usize,
    pub to: usize,
    /// By the place of a step, whether it runs again.
    pub body: Vec<bool>,
}

/// A set of steps.
#[derive(Clone)]
struct Set(Vec<u64>);

impl Set {
    fn new(count: usize) -> Self {
        Self(vec![0; count.div_ceil(64)])
    }

    fn has(&self, step: usize) -> bool {
        self.0[step / 64] >> (step % 64) & 1 == 1
    }

    fn add(&mut self, step: usize) {
        self.0[step / 64] |= 1 << (step % 64);
    }

    fn join(&mut self, other: &Self) {
        self.0.iter_mut().zip(&other.0).for_each(|(own, other)| *own |= other);
    }
}

impl Plan {
    /// Whether it is still that of the run, to which an agent can add steps.
    pub fn is_of(&self, run: &Run) -> bool {
        let steps = run.nodes.iter().map(|node| (&node.id, &node.after));
        steps.eq(self.steps.iter().map(|(id, after)| (id, after)))
            && repeats(run).eq(self.ends.iter().map(|(from, to)| (from, to)))
    }

    pub fn new(run: &Run) -> Self {
        let places: HashMap<&str, usize> = run.nodes.iter().enumerate().map(|(nth, node)| (&*node.id, nth)).collect();
        let waits: Vec<Vec<usize>> = run
            .nodes
            .iter()
            .map(|node| node.after.iter().filter_map(|id| places.get(&**id).copied()).collect())
            .collect();
        let (before, depths) = upstream(&waits);
        let mut phases = vec![Vec::new(); depths.iter().max().map_or(0, |last| last + 1)];
        depths.iter().enumerate().for_each(|(step, depth)| phases[*depth].push(step));
        phases.retain(|phase| !phase.is_empty());
        let edges = waits.iter().enumerate().flat_map(|(step, waits)| {
            let before = &before;
            let is_told = move |of: usize| waits.iter().any(|other| *other != of && before[*other].has(of));
            waits.iter().filter(move |of| !is_told(**of)).map(move |of| (*of, step))
        });
        let loops = repeats(run).filter_map(|(from, to)| {
            let (from, to) = (*places.get(&**from)?, *places.get(&**to)?);
            let is_in = |step| step == from || step == to || before[to].has(step) && before[step].has(from);
            Some(Loop { from, to, body: (0..waits.len()).map(is_in).collect() })
        });
        let steps = run.nodes.iter().map(|node| (node.id.clone(), node.after.clone())).collect();
        let ends = repeats(run).map(|(from, to)| (from.clone(), to.clone())).collect();
        Self { steps, ends, phases, edges: edges.collect(), loops: loops.collect() }
    }

    /// The loop that runs this step again.
    pub fn loop_of(&self, step: usize) -> Option<&Loop> {
        self.loops.iter().find(|around| around.body.get(step) == Some(&true))
    }
}

/// The first and the last step of each loop.
fn repeats(run: &Run) -> impl Iterator<Item = (&String, &String)> {
    run.plan.steps.iter().filter_map(|step| Some((&step.repeat.as_ref()?.from, &step.id)))
}

/// All that comes before each step, and in which phase it is. A step that waits for itself, which the core refuses,
/// waits for nothing here.
fn upstream(waits: &[Vec<usize>]) -> (Vec<Set>, Vec<usize>) {
    let count = waits.len();
    let (mut before, mut depths) = (vec![Set::new(count); count], vec![0; count]);
    let mut left: Vec<usize> = waits.iter().map(Vec::len).collect();
    let mut after = vec![Vec::new(); count];
    for (step, waits) in waits.iter().enumerate() {
        waits.iter().for_each(|of| after[*of].push(step));
    }
    let mut ready: Vec<usize> = (0..count).filter(|step| left[*step] == 0).collect();
    while let Some(step) = ready.pop() {
        let mut own = before[step].clone();
        own.add(step);
        for next in &after[step] {
            before[*next].join(&own);
            depths[*next] = depths[*next].max(depths[step] + 1);
            left[*next] -= 1;
            if left[*next] == 0 {
                ready.push(*next);
            }
        }
    }
    (before, depths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A run of these steps: what each waits for, and from where it runs again.
    fn run(steps: &[(&str, &[&str], Option<&str>)]) -> Run {
        let node = |(id, after, _): &(&str, &[&str], Option<&str>)| json!({ "id": id, "title": id, "after": after, "status": "waiting", "instances": [] });
        let step = |(id, _, from): &(&str, &[&str], Option<&str>)| {
            let repeat = from.map(|from| json!({ "from": from, "until": { "path": "a", "empty": true }, "max": 3 }));
            json!({ "id": id, "task": "", "repeat": repeat })
        };
        serde_json::from_value(json!({
            "id": api::RunId::new(), "rootThreadId": api::ThreadId::new(), "name": "", "status": "running",
            "plan": { "name": "", "steps": steps.iter().map(step).collect::<Vec<_>>() },
            "nodes": steps.iter().map(node).collect::<Vec<_>>(),
            "limits": { "maxConcurrent": 1, "maxSteps": 1 }, "launchedBy": "user", "delivered": false,
            "usage": serde_json::to_value(api::turns::Usage::default()).unwrap(), "createdAt": 0, "updatedAt": 0,
        }))
        .unwrap()
    }

    #[test]
    fn steps_stand_under_what_they_wait_for() {
        let run = run(&[
            ("report", &["fix", "review"], None),
            ("review", &[], None),
            ("fix", &["review"], None),
            ("check", &["fix"], Some("fix")),
            ("lost", &["nobody"], None),
        ]);
        let plan = Plan::new(&run);
        assert_eq!(plan.phases, [vec![1, 4], vec![2], vec![0, 3]]);
        // The report waits for the review through the fix already.
        assert_eq!(plan.edges, [(2, 0), (1, 2), (2, 3)]);
        assert_eq!(plan.loops[0].body, [false, false, true, true, false]);
        assert!(plan.is_of(&run) && plan.loop_of(2).is_some() && plan.loop_of(0).is_none());
        let mut longer = run.clone();
        longer.nodes[1].after.push("lost".into());
        assert!(!plan.is_of(&longer));
    }

    #[test]
    fn steps_that_wait_for_each_other_end() {
        let plan = Plan::new(&run(&[("a", &["b"], None), ("b", &["a"], None), ("c", &[], None)]));
        assert_eq!(plan.phases.iter().map(Vec::len).sum::<usize>(), 3);
    }
}
