//! The shortest way from a list of lines to another, by the greedy search of Myers: what it costs follows the size of
//! the change and not that of the file.

use std::{collections::HashMap, hash::Hash};

/// The most lines two texts differ by and are still compared one by one. Past it all of the old goes and all of the new
/// comes: they share too little to be worth the search.
const EDITS: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Same,
    Gone,
    Come,
}

pub fn steps<T: Eq + Hash>(old: &[T], new: &[T]) -> Vec<Step> {
    let head = old.iter().zip(new).take_while(|(old, new)| old == new).count();
    let (a, b) = (&old[head..], &new[head..]);
    let tail = a.iter().rev().zip(b.iter().rev()).take_while(|(old, new)| old == new).count();
    let mut steps = vec![Step::Same; head];
    middle(&a[..a.len() - tail], &b[..b.len() - tail], &mut steps);
    steps.resize(steps.len() + tail, Step::Same);
    steps
}

fn middle<T: Eq + Hash>(a: &[T], b: &[T], steps: &mut Vec<Step>) {
    let found = if a.is_empty() || b.is_empty() || least(a, b) > EDITS { None } else { search(a, b) };
    match found {
        Some(rounds) => walk(&rounds, (a.len(), b.len()), steps),
        None => {
            steps.resize(steps.len() + a.len(), Step::Gone);
            steps.resize(steps.len() + b.len(), Step::Come);
        }
    }
}

/// How many lines differ at least: one can only stay as often as both sides have it.
fn least<T: Eq + Hash>(a: &[T], b: &[T]) -> usize {
    let mut counts = HashMap::<&T, usize>::new();
    a.iter().for_each(|line| *counts.entry(line).or_default() += 1);
    let mut stays = 0;
    for line in b {
        if let Some(left) = counts.get_mut(line).filter(|left| **left > 0) {
            (*left, stays) = (*left - 1, stays + 1);
        }
    }
    a.len() + b.len() - 2 * stays
}

/// The furthest place that each diagonal reaches, for each number of edits: the last round is the one that arrives.
fn search<T: Eq>(a: &[T], b: &[T]) -> Option<Vec<Vec<usize>>> {
    let mut rounds: Vec<Vec<usize>> = Vec::new();
    for edits in 0..=EDITS.min(a.len() + b.len()) {
        let mut round = Vec::with_capacity(edits + 1);
        for nth in 0..=edits {
            let (mut x, _) = rounds.last().map_or((0, false), |before| from(before, nth));
            // Its diagonal is `2 * nth - edits`.
            let mut y = x + edits - 2 * nth;
            while x < a.len() && y < b.len() && a[x] == b[y] {
                (x, y) = (x + 1, y + 1);
            }
            round.push(x);
            if x >= a.len() && y >= b.len() {
                rounds.push(round);
                return Some(rounds);
            }
        }
        rounds.push(round);
    }
    None
}

/// Where a diagonal starts from, by the round before, and whether a line comes there. As much by one way as by the
/// other, a line goes: a changed line reads as what it was, then what it is.
fn from(before: &[usize], nth: usize) -> (usize, bool) {
    let (left, above) = (nth.checked_sub(1).map(|left| before[left]), before.get(nth).copied());
    match (left, above) {
        (Some(left), Some(above)) if left < above => (above, true),
        (Some(left), _) => (left + 1, false),
        (None, above) => (above.unwrap_or_default(), true),
    }
}

fn walk(rounds: &[Vec<usize>], (mut x, mut y): (usize, usize), steps: &mut Vec<Step>) {
    let start = steps.len();
    for edits in (0..rounds.len()).rev() {
        let nth = (x + edits - y) / 2;
        let (run, comes) = if edits == 0 { (0, false) } else { from(&rounds[edits - 1], nth) };
        steps.resize(steps.len() + x - run, Step::Same);
        y -= x - run;
        x = run;
        if edits > 0 {
            steps.push(if comes { Step::Come } else { Step::Gone });
            (x, y) = if comes { (x, y - 1) } else { (x - 1, y) };
        }
    }
    steps[start..].reverse();
}
