//! What the steps of a plan wait for, and the loops among them.

use super::{
    plan::{Checked, wrong},
    reading::head,
};
use api::workflows::{Repeat, Run, Step};
use std::collections::{HashMap, HashSet};

/// A step among the others: what it waits for, and where the loop that it closes begins.
#[derive(Clone, Copy)]
pub struct Link<'a> {
    pub id: &'a str,
    pub after: &'a [String],
    pub from: Option<&'a str>,
}

pub fn links(run: &Run) -> Vec<Link<'_>> {
    run.nodes.iter().zip(&run.plan.steps).map(|(node, step)| link(step, &node.after)).collect()
}

pub fn link<'a>(step: &'a Step, after: &'a [String]) -> Link<'a> {
    Link { id: &step.id, after, from: step.repeat.as_ref().map(|repeat| repeat.from.as_str()) }
}

pub fn after<'a>(graph: &[Link<'a>], id: &str) -> &'a [String] {
    graph.iter().find(|link| link.id == id).map_or(&[], |link| link.after)
}

/// The way from a step back to itself.
pub fn cycle<'a>(
    graph: &[Link<'a>],
    id: &'a str,
    trail: &mut Vec<&'a str>,
    over: &mut HashSet<&'a str>,
) -> Option<String> {
    if over.contains(id) {
        return None;
    }
    if let Some(start) = trail.iter().position(|step| *step == id) {
        return Some([&trail[start..], &[id]].concat().join(" -> "));
    }
    trail.push(id);
    let found = after(graph, id).iter().find_map(|before| cycle(graph, before, trail, over));
    trail.pop();
    over.insert(id);
    found
}

/// Every step that one waits for, directly or not.
fn upstream<'a>(graph: &[Link<'a>], id: &str) -> HashSet<&'a str> {
    let (mut found, mut next) = (HashSet::new(), after(graph, id).iter().collect::<Vec<_>>());
    while let Some(id) = next.pop() {
        if found.insert(id.as_str()) {
            next.extend(after(graph, id));
        }
    }
    found
}

/// The steps that a loop runs again: its first, its last and those between them.
pub fn body(graph: &[Link], from: &str, to: &str) -> HashSet<String> {
    let between = upstream(graph, to).into_iter().filter(|id| upstream(graph, id).contains(from));
    between.chain([from, to]).map(String::from).collect()
}

/// A loop goes back to a step that its last one waits for, looks at something that changes, and holds no other. The
/// steps outside read it through its last one, which ends once. One that runs again does so in the same conversation.
pub fn check_loops(steps: &[(Step, Vec<String>)], others: usize, graph: &[Link], field: &str) -> Checked<()> {
    let at = |id: &str| match steps.iter().position(|(step, _)| step.id == id) {
        Some(at) => format!("{field}[{at}]"),
        None => field.into(),
    };
    for (step, _) in steps {
        let Some(Repeat { from, until, .. }) = &step.repeat else { continue };
        let (to, here) = (&step.id, at(&step.id));
        if from != to && !upstream(graph, to).contains(from.as_str()) {
            wrong!(
                "{here}.repeat.from: \"{from}\" is not a step {to} depends on; a loop goes back to this step or one \
                 before it"
            );
        }
        if graph[..others].iter().any(|link| link.id == from) {
            wrong!(
                "{here}.repeat.from: \"{from}\" is already in the run; extend adds a loop with every step it runs again"
            );
        }
        let body = body(graph, from, to);
        let read = head(&until.path);
        if !body.contains(read) {
            wrong!(
                "{here}.repeat.until.path: {read} is outside the loop from {from}, so it would read the same each round"
            );
        }
        for (inner, _) in steps.iter().filter(|(inner, _)| body.contains(&inner.id)) {
            let (id, here) = (&inner.id, at(&inner.id));
            if id != to && inner.repeat.is_some() {
                wrong!("{here}.repeat: {id} runs again in the loop of {to}; loops do not nest");
            }
            if id != to && inner.checkpoint {
                wrong!(
                    "{here}.checkpoint: {id} runs again in the loop of {to}; put the checkpoint on {to}, which holds \
                     once the loop is over"
                );
            }
            if id != to && inner.milestone {
                wrong!(
                    "{here}.milestone: {id} runs again in the loop of {to}; put the milestone on {to}, which is told \
                     once the loop is over"
                );
            }
            let away = [(inner.worktree, "worktree"), (inner.machine.is_some(), "machine")];
            if let Some((_, away)) = away.iter().find(|(is_away, _)| *is_away) {
                wrong!(
                    "{here}.{away}: {id} runs again in the loop of {to} and reuses its conversation in this \
                     checkout; drop {away}"
                );
            }
            if inner.compute.is_some() {
                wrong!(
                    "{here}.compute: {id} runs again in the loop of {to} and reuses its conversation in this \
                     checkout; drop compute"
                );
            }
        }
    }
    let loops = graph.iter().filter_map(|link| Some((link.id, body(graph, link.from?, link.id)))).collect::<Vec<_>>();
    for (i, (to, body)) in loops.iter().enumerate() {
        if let Some((other, _)) = loops[i + 1..].iter().find(|(_, other)| !body.is_disjoint(other)) {
            wrong!("{field}: the loops of {to} and {other} share steps; loops do not nest or overlap");
        }
        for link in graph.iter().filter(|link| !body.contains(link.id)) {
            if let Some(inner) = link.after.iter().find(|before| before != to && body.contains(*before)) {
                let id = link.id;
                wrong!("{}: {id} reads {inner}, which the loop of {to} runs again; make it wait for {to}", at(id));
            }
        }
    }
    Ok(())
}

/// The steps by how many others they wait for in a row.
pub fn levels(graph: &[Link]) -> Vec<Vec<String>> {
    let mut depths = HashMap::<&str, usize>::new();
    while depths.len() < graph.len() {
        for link in graph {
            let before = link.after.iter().map(|id| depths.get(id.as_str()).copied()).collect::<Option<Vec<_>>>();
            if let Some(before) = before {
                depths.insert(link.id, before.into_iter().max().map_or(0, |deepest| deepest + 1));
            }
        }
    }
    let mut levels = vec![vec![]; depths.values().max().map_or(0, |deepest| deepest + 1)];
    graph.iter().for_each(|link| levels[depths[link.id]].push(link.id.to_string()));
    levels
}
