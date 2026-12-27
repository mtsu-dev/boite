//! Puts parts that lead to one another on ranks, so that most lines go the same way, few cross, and long ones are
//! straight. Here `x` is beside and `y` is along, wherever the diagram goes.

mod order;

use egui::{Pos2, Vec2, pos2};
use order::{layers, uncross};
use std::cell::Cell;

/// What leads from a part to another one.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    pub from: usize,
    pub to: usize,
    /// How many ranks apart they are, at least.
    pub length: usize,
    /// The room its label takes.
    pub label: Option<Vec2>,
    /// Where it leaves and where it comes, from the middle of each part. Without one, the ways of a part share its side.
    pub at: (Option<f32>, Option<f32>),
}

#[derive(Debug, Default)]
pub struct Placed {
    /// The middle of each part.
    pub parts: Vec<Pos2>,
    /// By way, from its start to its end. One that leads to its own part has none.
    pub ways: Vec<Vec<Pos2>>,
    pub labels: Vec<Option<Pos2>>,
    pub size: Vec2,
}

/// A part, or the place of a way on a rank it goes through.
struct Stop {
    size: Vec2,
    rank: usize,
    x: f32,
    passes: bool,
}

/// From a stop to one of the next rank, with where it touches each.
struct Step {
    from: usize,
    to: usize,
    at: (f32, f32),
}

const SWEEPS: usize = 12;

/// `gaps` are what stays free beside a part and along the way to the next. The places that the ways take on the ranks
/// they go through are taken from `left`: nothing is laid out when that is not enough.
pub fn place(parts: &[Vec2], ways: &[Way], gaps: Vec2, left: &Cell<usize>) -> Option<Placed> {
    let turned = turned(parts.len(), ways);
    let ends = |at: usize| if turned[at] { (ways[at].to, ways[at].from) } else { (ways[at].from, ways[at].to) };
    let alike = |one: &Way, other: &Way| {
        (one.from, one.to) == (other.from, other.to) || (one.from, one.to) == (other.to, other.from)
    };
    // A label has a rank of its own, and so has a way beside another between the same two.
    let halved = ways
        .iter()
        .enumerate()
        .any(|(at, way)| way.label.is_some() || way.from != way.to && ways[..at].iter().any(|other| alike(way, other)));
    let (times, along) = if halved { (2, gaps.y / 2.0) } else { (1, gaps.y) };
    let ranks = ranks(parts.len(), ways, times, &ends);
    let passed = |at: usize| ranks[ends(at).1].saturating_sub(ranks[ends(at).0] + 1);
    let passed = (0..ways.len()).map(passed).sum();
    left.set(left.get().checked_sub(passed)?);
    let mut stops: Vec<_> =
        parts.iter().zip(&ranks).map(|(size, rank)| Stop { size: *size, rank: *rank, x: 0.0, passes: false }).collect();
    let (mut steps, mut chains) = (Vec::new(), Vec::new());
    for (at, way) in ways.iter().enumerate() {
        if way.from == way.to {
            chains.push(Vec::new());
            continue;
        }
        let (from, to) = ends(at);
        let (first, last) = (ranks[from], ranks[to]);
        let middle = first + (last - first) / 2;
        let mut chain = vec![from];
        for rank in first + 1..last {
            let size = way.label.filter(|_| rank == middle).unwrap_or_default();
            stops.push(Stop { size, rank, x: 0.0, passes: true });
            chain.push(stops.len() - 1);
        }
        chain.push(to);
        let (leaves, comes) = if turned[at] { (way.at.1, way.at.0) } else { way.at };
        for (nth, pair) in chain.windows(2).enumerate() {
            let begins = leaves.filter(|_| nth == 0).unwrap_or_default();
            let ends = comes.filter(|_| nth + 2 == chain.len()).unwrap_or_default();
            steps.push(Step { from: pair[0], to: pair[1], at: (begins, ends) });
        }
        chains.push(chain);
    }
    let mut layers = layers(&stops, &steps);
    uncross(&stops, &steps, &mut layers);
    settle(&mut stops, &steps, &layers, gaps.x);

    // Each rank is as high as its highest part.
    let mut tops = Vec::new();
    let mut y = 0.0;
    for layer in &layers {
        let height = layer.iter().map(|stop| stops[*stop].size.y).fold(0.0, f32::max);
        tops.push((y, height));
        y += height + along;
    }
    let left = stops.iter().map(|stop| stop.x - stop.size.x / 2.0).fold(f32::MAX, f32::min);
    let right = stops.iter().map(|stop| stop.x + stop.size.x / 2.0).fold(f32::MIN, f32::max);
    let middle = |stop: usize| {
        let (top, height) = tops[stops[stop].rank];
        pos2(stops[stop].x - left, top + height / 2.0)
    };
    let mut placed = Placed {
        parts: (0..parts.len()).map(middle).collect(),
        size: Vec2::new((right - left).max(0.0), (y - along).max(0.0)),
        ..Placed::default()
    };
    let ports = ports(&stops[..parts.len()], &chains, ways, &turned, &|stop| stops[stop].x);
    for (at, chain) in chains.iter().enumerate() {
        let Some((first, last)) = chain.first().zip(chain.last()) else {
            placed.ways.push(Vec::new());
            placed.labels.push(None);
            continue;
        };
        let (mut from, mut to) = (middle(*first), middle(*last));
        from += Vec2::new(ports[at].0, stops[*first].size.y / 2.0);
        to += Vec2::new(ports[at].1, -stops[*last].size.y / 2.0);
        let mut points = vec![from];
        let mut label = None;
        for stop in &chain[1..chain.len() - 1] {
            let (top, height) = tops[stops[*stop].rank];
            let x = stops[*stop].x - left;
            if stops[*stop].size.x > 0.0 {
                label = Some(middle(*stop));
            }
            points.extend([pos2(x, top), pos2(x, top + height)]);
        }
        points.push(to);
        points.dedup();
        if turned[at] {
            points.reverse();
        }
        placed.ways.push(points);
        placed.labels.push(label);
    }
    Some(placed)
}

/// The ways that go back to where the flow came from: they are laid out the other way round.
fn turned(count: usize, ways: &[Way]) -> Vec<bool> {
    let mut turned = vec![false; ways.len()];
    let mut out = vec![Vec::new(); count];
    let mut starts = vec![true; count];
    for (at, way) in ways.iter().enumerate().filter(|(_, way)| way.from != way.to) {
        out[way.from].push(at);
        starts[way.to] = false;
    }
    // Zero is unseen, one is above the part that is being read, two is done.
    let mut seen = vec![0_u8; count];
    let first = (0..count).filter(|part| starts[*part]);
    for start in first.chain(0..count).collect::<Vec<_>>() {
        if seen[start] != 0 {
            continue;
        }
        let mut path = vec![(start, 0)];
        seen[start] = 1;
        while let Some((part, next)) = path.last_mut() {
            let Some(at) = out[*part].get(*next).copied() else {
                seen[*part] = 2;
                path.pop();
                continue;
            };
            *next += 1;
            let to = ways[at].to;
            match seen[to] {
                0 => {
                    seen[to] = 1;
                    path.push((to, 0));
                }
                1 => turned[at] = true,
                _ => {}
            }
        }
    }
    turned
}

/// The rank of each part: as near to the first as its ways allow, and a part that nothing leads to near what follows.
fn ranks(count: usize, ways: &[Way], times: usize, ends: &dyn Fn(usize) -> (usize, usize)) -> Vec<usize> {
    let mut ranks = vec![0; count];
    let links: Vec<_> = (0..ways.len())
        .filter(|at| ways[*at].from != ways[*at].to)
        .map(|at| (ends(at).0, ends(at).1, ways[at].length * times))
        .collect();
    // No way goes back any more: it ends after as many rounds as there are parts.
    for _ in 0..count {
        let mut moved = false;
        for (from, to, length) in &links {
            if ranks[*to] < ranks[*from] + length {
                ranks[*to] = ranks[*from] + length;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    for part in 0..count {
        if links.iter().all(|(_, to, _)| *to != part) {
            let near = links.iter().filter(|(from, ..)| *from == part).map(|(_, to, length)| ranks[*to] - length);
            ranks[part] = near.min().unwrap_or(ranks[part]);
        }
    }
    let least = ranks.iter().copied().min().unwrap_or_default();
    ranks.iter().map(|rank| rank - least).collect()
}

/// Moves the stops of each rank under their neighbours, as near as the room between them allows.
fn settle(stops: &mut [Stop], steps: &[Step], layers: &[Vec<usize>], gap: f32) {
    let room = |one: &Stop, other: &Stop| {
        // Two lines may come nearer to each other than two parts.
        let gap = if one.passes && other.passes { gap * 0.5 } else { gap };
        (one.size.x + other.size.x) / 2.0 + gap
    };
    for layer in layers {
        let mut x = 0.0;
        for (nth, stop) in layer.iter().enumerate() {
            x += if nth == 0 { 0.0 } else { room(&stops[layer[nth - 1]], &stops[*stop]) };
            stops[*stop].x = x;
        }
        layer.iter().for_each(|stop| stops[*stop].x -= x / 2.0);
    }
    let mut of = vec![Vec::new(); stops.len()];
    for (at, step) in steps.iter().enumerate() {
        of[step.from].push(at);
        of[step.to].push(at);
    }
    for sweep in 0..SWEEPS {
        let last = sweep + 4 >= SWEEPS;
        let mut ranks: Vec<_> = (0..layers.len()).collect();
        if sweep % 2 == 1 {
            ranks.reverse();
        }
        for rank in ranks {
            let layer = &layers[rank];
            let wanted: Vec<_> = layer
                .iter()
                .map(|stop| {
                    let (mut sum, mut weight) = (0.0, 0.0);
                    for step in of[*stop].iter().map(|at| &steps[*at]) {
                        let (other, x) = if step.from == *stop && (last || sweep % 2 == 1) {
                            (step.to, stops[step.to].x + step.at.1 - step.at.0)
                        } else if step.to == *stop && (last || sweep % 2 == 0) {
                            (step.from, stops[step.from].x + step.at.0 - step.at.1)
                        } else {
                            continue;
                        };
                        // A line that goes on bends less than one that ends.
                        let heavy = if stops[other].passes && stops[*stop].passes { 4.0 } else { 1.0 };
                        sum += x * heavy;
                        weight += heavy;
                    }
                    if weight > 0.0 { (sum / weight, weight) } else { (stops[*stop].x, 0.1) }
                })
                .collect();
            let mut offsets = vec![0.0];
            for pair in layer.windows(2) {
                offsets.push(offsets[offsets.len() - 1] + room(&stops[pair[0]], &stops[pair[1]]));
            }
            for (stop, x) in layer.iter().zip(apart(&wanted, &offsets)) {
                stops[*stop].x = x;
            }
        }
    }
}

/// The places nearest to those that are wanted, by their weight, that leave this much between each and the next.
fn apart(wanted: &[(f32, f32)], offsets: &[f32]) -> Vec<f32> {
    // Those that push each other stand as one, at their mean.
    let mut blocks: Vec<(f32, f32, usize)> = Vec::new();
    for ((x, weight), offset) in wanted.iter().zip(offsets) {
        let mut block = (x - offset, *weight, 1);
        while let Some(before) = blocks.pop_if(|before| before.0 > block.0) {
            let weight = before.1 + block.1;
            block = ((before.0 * before.1 + block.0 * block.1) / weight, weight, before.2 + block.2);
        }
        blocks.push(block);
    }
    let places = blocks.iter().flat_map(|(x, _, count)| std::iter::repeat_n(*x, *count));
    places.zip(offsets).map(|(x, offset)| x + offset).collect()
}

/// Where each way touches its two parts, from their middle: side by side, in the order of what they lead to.
fn ports(
    parts: &[Stop],
    chains: &[Vec<usize>],
    ways: &[Way],
    turned: &[bool],
    x: &dyn Fn(usize) -> f32,
) -> Vec<(f32, f32)> {
    let mut ports = vec![(0.0, 0.0); chains.len()];
    let given = |at: usize| if turned[at] { (ways[at].at.1, ways[at].at.0) } else { ways[at].at };
    for (part, stop) in parts.iter().enumerate() {
        for leaves in [true, false] {
            let mut here: Vec<_> = (0..chains.len())
                .filter(|at| !chains[*at].is_empty())
                .filter(|at| if leaves { chains[*at][0] == part } else { chains[*at].last() == Some(&part) })
                .map(|at| {
                    let next = if leaves { chains[at][1] } else { chains[at][chains[at].len() - 2] };
                    (x(next), at)
                })
                .collect();
            here.sort_by(|one, other| one.0.total_cmp(&other.0));
            let between = (stop.size.x * 0.5 / here.len().max(1) as f32).min(18.0);
            let middle = (here.len().max(1) - 1) as f32 / 2.0;
            for (nth, (_, at)) in here.into_iter().enumerate() {
                let (begins, ends) = given(at);
                let shared = (nth as f32 - middle) * between;
                if leaves {
                    ports[at].0 = begins.unwrap_or(shared);
                } else {
                    ports[at].1 = ends.unwrap_or(shared);
                }
            }
        }
    }
    ports
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, vec2};

    fn way(from: usize, to: usize) -> Way {
        Way { from, to, length: 1, label: None, at: (None, None) }
    }

    fn at(parts: &[Vec2], placed: &Placed) -> Vec<Rect> {
        parts.iter().zip(&placed.parts).map(|(size, middle)| Rect::from_center_size(*middle, *size)).collect()
    }

    #[test]
    fn parts_follow_one_another_and_never_touch() {
        // A fork that joins, with a way back and one that jumps a rank.
        let parts = [vec2(80.0, 30.0), vec2(60.0, 30.0), vec2(120.0, 50.0), vec2(80.0, 30.0), vec2(40.0, 30.0)];
        let label = Some(vec2(30.0, 16.0));
        let ways = [way(0, 1), way(0, 2), way(1, 3), way(2, 3), Way { label, ..way(3, 0) }, way(0, 3), way(4, 4)];
        let placed = place(&parts, &ways, vec2(30.0, 40.0), &Cell::new(100)).unwrap();
        let rects = at(&parts, &placed);
        for (nth, one) in rects.iter().enumerate() {
            assert!(Rect::from_min_size(Pos2::ZERO, placed.size + vec2(0.1, 0.1)).contains_rect(*one), "{placed:?}");
            assert!(rects[..nth].iter().all(|other| !one.expand(5.0).intersects(*other)), "{placed:?}");
        }
        assert!(rects[0].bottom() < rects[1].top() && rects[1].bottom() < rects[3].top());
        let back = &placed.ways[4];
        assert!(back[0].y > back[back.len() - 1].y && placed.labels[4].is_some() && placed.ways[6].is_empty());
        for (at, part) in [(3, 2), (3, 1), (5, 1), (5, 2), (4, 1), (4, 2)] {
            assert!(placed.ways[at].iter().all(|point| ways[at].from == part || !rects[part].contains(*point)));
        }
    }

    #[test]
    fn a_line_of_parts_is_straight() {
        let parts = [vec2(80.0, 30.0), vec2(160.0, 30.0), vec2(40.0, 30.0)];
        let placed = place(&parts, &[way(0, 1), way(1, 2)], vec2(30.0, 40.0), &Cell::new(0)).unwrap();
        assert!(placed.parts.iter().all(|part| (part.x - 80.0).abs() < 0.5), "{placed:?}");
        assert_eq!(placed.size, vec2(160.0, 170.0));
    }
}
