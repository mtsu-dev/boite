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

/// Where each stop is on its rank.
fn places(layers: &[Vec<usize>], count: usize) -> Vec<usize> {
    let mut places = vec![0; count];
    for layer in layers {
        for (place, stop) in layer.iter().enumerate() {
            places[*stop] = place;
        }
    }
    places
}

fn crossings(stops: &[Stop], steps: &[Step], layers: &[Vec<usize>]) -> usize {
    let places = places(layers, stops.len());
    let mut by_rank = vec![Vec::new(); layers.len()];
    for step in steps {
        by_rank[stops[step.from].rank].push((places[step.from], places[step.to]));
    }
    let crossed = |steps: &Vec<(usize, usize)>| {
        let pairs = steps.iter().enumerate().flat_map(|(at, one)| steps[..at].iter().map(move |other| (one, other)));
        pairs
            .filter(|(one, other)| (one.0 < other.0 && one.1 > other.1) || (one.0 > other.0 && one.1 < other.1))
            .count()
    };
    by_rank.iter().map(crossed).sum()
}

/// Orders each rank by where its neighbours are, up and down in turn, and keeps the order that crosses least.
pub(super) fn uncross(stops: &[Stop], steps: &[Step], layers: &mut Vec<Vec<usize>>) {
    let mut best = (crossings(stops, steps, layers), layers.clone());
    for sweep in 0..SWEEPS {
        if best.0 == 0 {
            break;
        }
        let down = sweep % 2 == 0;
        let ranks: Vec<_> = if down { (1..layers.len()).collect() } else { (0..layers.len() - 1).rev().collect() };
        for rank in ranks {
            let places = places(layers, stops.len());
            let mean = |stop: usize| {
                let beside = steps.iter().filter_map(|step| match (step.from == stop, step.to == stop) {
                    (true, _) if !down => Some(places[step.to]),
                    (_, true) if down => Some(places[step.from]),
                    _ => None,
                });
                let (sum, count) = beside.fold((0, 0), |(sum, count), place| (sum + place, count + 1));
                if count == 0 { places[stop] as f32 } else { sum as f32 / count as f32 }
            };
            let mut order: Vec<_> = layers[rank].iter().map(|stop| (mean(*stop), *stop)).collect();
            order.sort_by(|one, other| one.0.total_cmp(&other.0));
            layers[rank] = order.into_iter().map(|(_, stop)| stop).collect();
        }
        let crossed = crossings(stops, steps, layers);
        if crossed < best.0 {
            best = (crossed, layers.clone());
        }
    }
    *layers = best.1;
}
