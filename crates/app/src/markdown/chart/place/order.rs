//! Which part stands before which on its rank.

use super::{SWEEPS, Step, Stop};

/// The stops of each rank, those that follow one another under each other.
pub(super) fn layers(stops: &[Stop], steps: &[Step]) -> Vec<Vec<usize>> {
    let mut layers = vec![Vec::new(); stops.iter().map(|stop| stop.rank + 1).max().unwrap_or_default()];
    let mut next = vec![Vec::new(); stops.len()];
    let mut starts = vec![true; stops.len()];
    for step in steps {
        next[step.from].push(step.to);
        starts[step.to] = false;
    }
    let mut seen = vec![false; stops.len()];
    for start in (0..stops.len()).filter(|stop| starts[*stop]) {
        let mut path = vec![start];
        while let Some(stop) = path.pop() {
            if !std::mem::replace(&mut seen[stop], true) {
                layers[stops[stop].rank].push(stop);
                path.extend(next[stop].iter().rev());
            }
        }
    }
    layers
}

/// Where each stop of a rank is on it.
fn put(places: &mut [usize], layer: &[usize]) {
    layer.iter().enumerate().for_each(|(place, stop)| places[*stop] = place);
}

/// How many of the steps cross, `by_rank` with where each begins and ends on its two ranks.
fn crossings(stops: &[Stop], steps: &[Step], layers: &[Vec<usize>], places: &[usize]) -> usize {
    let mut by_rank = vec![Vec::new(); layers.len()];
    for step in steps {
        by_rank[stops[step.from].rank].push((places[step.from], places[step.to]));
    }
    by_rank.iter_mut().map(|steps| crossed(steps)).sum()
}

/// The pairs of steps of which one begins before the other and ends after it.
fn crossed(steps: &mut [(usize, usize)]) -> usize {
    steps.sort_unstable();
    // A tree of counts: how many that began before end up to each place.
    let mut ended = vec![0; steps.iter().map(|step| step.1 + 2).max().unwrap_or_default()];
    let mut count = 0;
    for (before, (_, end)) in steps.iter().enumerate() {
        let (mut at, mut nearer) = (end + 1, 0);
        while at > 0 {
            nearer += ended[at];
            at &= at - 1;
        }
        count += before - nearer;
        at = end + 1;
        while at < ended.len() {
            ended[at] += 1;
            at += at.isolate_lowest_one();
        }
    }
    count
}

/// Orders each rank by where its neighbours are, up and down in turn, and keeps the order that crosses least.
pub(super) fn uncross(stops: &[Stop], steps: &[Step], layers: &mut Vec<Vec<usize>>) {
    let mut places = vec![0; stops.len()];
    layers.iter().for_each(|layer| put(&mut places, layer));
    // What each stop follows, and what follows it.
    let mut beside = [vec![Vec::new(); stops.len()], vec![Vec::new(); stops.len()]];
    for step in steps {
        beside[0][step.to].push(step.from);
        beside[1][step.from].push(step.to);
    }
    let mut best = (crossings(stops, steps, layers, &places), layers.clone());
    for sweep in 0..SWEEPS {
        if best.0 == 0 {
            break;
        }
        let down = sweep % 2 == 0;
        let ranks: Vec<_> = if down { (1..layers.len()).collect() } else { (0..layers.len() - 1).rev().collect() };
        for rank in ranks {
            let mean = |stop: usize| {
                let beside = &beside[usize::from(!down)][stop];
                let sum: usize = beside.iter().map(|other| places[*other]).sum();
                if beside.is_empty() { places[stop] as f32 } else { sum as f32 / beside.len() as f32 }
            };
            let mut order: Vec<_> = layers[rank].iter().map(|stop| (mean(*stop), *stop)).collect();
            order.sort_by(|one, other| one.0.total_cmp(&other.0));
            layers[rank] = order.into_iter().map(|(_, stop)| stop).collect();
            put(&mut places, &layers[rank]);
        }
        let crossed = crossings(stops, steps, layers, &places);
        if crossed < best.0 {
            best = (crossed, layers.clone());
        }
    }
    *layers = best.1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_that_cross_are_counted_by_pairs() {
        let slow = |steps: &[(usize, usize)]| {
            let pairs =
                steps.iter().enumerate().flat_map(|(at, one)| steps[..at].iter().map(move |other| (one, other)));
            pairs
                .filter(|(one, other)| one.0 < other.0 && one.1 > other.1 || one.0 > other.0 && one.1 < other.1)
                .count()
        };
        let mut steps: Vec<_> = (0..120).map(|at| (at * 7 % 11, at * 5 % 13)).collect();
        for count in [0, 1, 2, 40, 120] {
            let expected = slow(&steps[..count]);
            assert_eq!(crossed(&mut steps[..count]), expected, "{count}");
        }
    }
}
