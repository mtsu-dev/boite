//! How a flow looks: every group is laid out by itself, then stands as one part among the others.

use super::{
    Scale, Why,
    nodes::{Along, Edge, End, Flow},
    place::{Way, place},
    shapes::{Words, inset, line, outline, room},
};
use crate::{
    sheet::{Setter, Sheet},
    theme::Face,
};
use egui::{Color32, Pos2, Rect, Vec2, pos2, vec2};
use std::cell::Cell;

/// The widest a label is.
const WORDS: f32 = 200.0;
/// Between two parts, and from one to the next.
const GAPS: Vec2 = vec2(28.0, 44.0);
const PAD: f32 = 14.0;
/// How far a way to its own part goes out.
const LOOP: f32 = 22.0;

/// What is laid out of a group, or of the whole: `x` is beside, `y` along.
#[derive(Default)]
struct Laid {
    size: Vec2,
    nodes: Vec<(usize, Pos2)>,
    groups: Vec<(usize, Rect)>,
    ways: Vec<(usize, Vec<Pos2>)>,
    labels: Vec<(usize, Pos2)>,
}

impl Laid {
    fn take(&mut self, other: Self, by: Vec2) {
        self.nodes.extend(other.nodes.into_iter().map(|(node, at)| (node, at + by)));
        self.groups.extend(other.groups.into_iter().map(|(group, rect)| (group, rect.translate(by))));
        self.labels.extend(other.labels.into_iter().map(|(edge, at)| (edge, at + by)));
        let ways = other.ways.into_iter();
        self.ways.extend(ways.map(|(edge, points)| (edge, points.into_iter().map(|point| point + by).collect())));
    }
}

struct Plan<'a> {
    flow: &'a Flow,
    along: Along,
    scale: Scale,
    names: Vec<Words>,
    titles: Vec<Words>,
    labels: Vec<Words>,
    /// What names a group is that group, and no step.
    named: Vec<bool>,
    /// How many places of lines may still be laid out.
    left: Cell<usize>,
}

/// The most places that the lines of a diagram go through on their way, one for each rank they pass.
const MOST: usize = 4_000;

/// How wide a flow is that nothing holds.
pub fn wide(set: &Setter, flow: &Flow) -> Result<f32, Why> {
    draw(set, flow, flow.along, Scale(1.0)).map(|sheet| sheet.size.x)
}

pub fn draw(set: &Setter, flow: &Flow, along: Along, scale: Scale) -> Result<Sheet, Why> {
    let theme = set.theme;
    let words = |text: &str, face, ink| Words::of(set, text, (face, ink), scale, WORDS);
    let plan = Plan {
        flow,
        along,
        scale,
        names: flow.nodes.iter().map(|node| words(&node.label, Face::Text, theme.foreground)).collect(),
        titles: flow.groups.iter().map(|group| words(&group.label, Face::Medium, theme.muted)).collect(),
        labels: flow.edges.iter().map(|edge| words(&edge.label, Face::Text, theme.muted)).collect(),
        named: flow.nodes.iter().map(|node| flow.groups.iter().any(|group| group.id == node.id)).collect(),
        left: Cell::new(MOST),
    };
    let laid = plan.lay(None).ok_or(Why::Large)?;
    let whole = if along.is_beside() { laid.size.yx() } else { laid.size };
    let at = |point: Pos2| match along {
        Along::Down => point,
        Along::Up => pos2(point.x, laid.size.y - point.y),
        Along::Right => pos2(point.y, point.x),
        Along::Left => pos2(laid.size.y - point.y, point.x),
    };
    let mut sheet = Sheet::default();
    for (group, rect) in &laid.groups {
        let rect = Rect::from_two_pos(at(rect.min), at(rect.max));
        sheet.fill(rect, 6, theme.hover, theme.border);
        let title = &plan.titles[*group];
        title.put(&mut sheet, pos2(rect.center().x, rect.top() + 5.0 * scale.0 + title.size.y / 2.0));
    }
    for (edge, points) in &laid.ways {
        let Edge { ink, heads, .. } = flow.edges[*edge];
        line(&mut sheet, theme, bent(points).into_iter().map(at).collect(), ink, heads, scale);
    }
    for (edge, middle) in &laid.labels {
        plan.labels[*edge].over(set, &mut sheet, at(*middle));
    }
    for (node, middle) in &laid.nodes {
        let form = flow.nodes[*node].form;
        let rect = Rect::from_center_size(at(*middle), room(form, plan.names[*node].size, scale));
        outline(&mut sheet, theme, form, rect);
        plan.names[*node].put(&mut sheet, rect.center());
    }
    sheet.size = whole;
    sheet.fill(Rect::from_min_size(Pos2::ZERO, whole), 0, Color32::TRANSPARENT, Color32::TRANSPARENT);
    Ok(sheet)
}

/// Points as a line without a corner: each part of it leaves and comes along the flow.
fn bent(points: &[Pos2]) -> Vec<Pos2> {
    let mut line: Vec<Pos2> = points.first().copied().into_iter().collect();
    for pair in points.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        if (from.x - to.x).abs() < 0.5 || (from.y - to.y).abs() < 0.5 {
            line.push(to);
            continue;
        }
        let middle = f32::midpoint(from.y, to.y);
        line.extend((1..=14).map(|step| {
            let t = step as f32 / 14.0;
            let (one, two) = (3.0 * t * (1.0 - t) * (1.0 - t), 3.0 * t * t * (1.0 - t));
            let (begin, end) = ((1.0 - t).powi(3), t.powi(3));
            pos2((begin + one) * from.x + (two + end) * to.x, begin * from.y + (one + two) * middle + end * to.y)
        }));
    }
    line
}

impl Plan<'_> {
    /// A size on the screen, as beside and along.
    fn turned(&self, size: Vec2) -> Vec2 {
        if self.along.is_beside() { size.yx() } else { size }
    }

    fn node(&self, node: usize) -> Vec2 {
        self.turned(room(self.flow.nodes[node].form, self.names[node].size, self.scale))
    }

    fn parent(&self, end: End) -> Option<usize> {
        match end {
            End::Node(node) => self.flow.nodes[node].group,
            End::Group(group) => self.flow.groups[group].group,
        }
    }

    /// What holds this end right in that group, if it is in there.
    fn child(&self, mut end: End, group: Option<usize>) -> Option<End> {
        // No group is deeper in others than there are groups.
        for _ in 0..=self.flow.groups.len() {
            let parent = self.parent(end);
            if parent == group {
                return Some(end);
            }
            end = End::Group(parent?);
        }
        None
    }

    /// Lays out what is in a group, or the whole. Nothing when it is too much.
    fn lay(&self, group: Option<usize>) -> Option<Laid> {
        let Self { flow, scale, .. } = *self;
        let nodes = (0..flow.nodes.len()).map(End::Node);
        let names = |end: &End| matches!(end, End::Node(node) if self.named[*node]);
        let children: Vec<_> = nodes
            .filter(|end| !names(end))
            .chain((0..flow.groups.len()).map(End::Group))
            .filter(|end| self.parent(*end) == group)
            .collect();
        let mut inside = Vec::new();
        for child in &children {
            inside.push(if let End::Group(group) = child { Some(self.framed(*group)?) } else { None });
        }
        let loops =
            |end: End| flow.edges.iter().enumerate().filter(move |(_, edge)| edge.from == end && edge.to == end);
        let out = |end: End| {
            let labels = loops(end).map(|(edge, _)| LOOP * scale.0 + self.turned(self.labels[edge].size).x + 6.0);
            labels.fold(0.0, f32::max)
        };
        let sizes: Vec<_> = children
            .iter()
            .zip(&inside)
            .map(|(child, inside)| match (child, inside) {
                (_, Some(inside)) => inside.size,
                (End::Node(node), _) => self.node(*node) + vec2(out(*child) * 2.0, 0.0),
                (End::Group(_), None) => Vec2::ZERO,
            })
            .collect();
        let (mut edges, mut ways) = (Vec::new(), Vec::new());
        for (at, edge) in flow.edges.iter().enumerate() {
            let place = |end| {
                let held = self.child(end, group)?;
                children.iter().position(|child| *child == held)
            };
            let Some((from, to)) = place(edge.from).zip(place(edge.to)).filter(|(from, to)| from != to) else {
                continue;
            };
            // In a group, the way goes to the very step.
            let offset = |child: usize, end: End| {
                let (End::Node(node), Some(inside)) = (end, &inside[child]) else { return None };
                let at = inside.nodes.iter().find(|(known, _)| *known == node)?.1;
                Some(at.x - inside.size.x / 2.0)
            };
            let size = self.turned(self.labels[at].size + vec2(8.0, 4.0) * scale.0);
            edges.push(at);
            ways.push(Way {
                from,
                to,
                length: edge.length,
                label: (!edge.label.is_empty()).then_some(size),
                at: (offset(from, edge.from), offset(to, edge.to)),
            });
        }
        // Beside each other words need less room than under each other.
        let gaps = if self.along.is_beside() { vec2(20.0, 48.0) } else { GAPS };
        let placed = place(&sizes, &ways, gaps * scale.0, &self.left)?;
        let mut laid = Laid { size: placed.size, ..Laid::default() };
        for (nth, child) in children.iter().enumerate() {
            let middle = placed.parts[nth];
            match child {
                End::Node(node) => laid.nodes.push((*node, middle)),
                End::Group(group) => {
                    laid.groups.push((*group, Rect::from_center_size(middle, sizes[nth])));
                    let by = (middle - sizes[nth] / 2.0).to_vec2();
                    laid.take(inside[nth].take().unwrap_or_default(), by);
                }
            }
            for (edge, _) in loops(*child) {
                self.turn(&mut laid, edge, middle, sizes[nth].x / 2.0 - out(*child), sizes[nth].y);
            }
        }
        for (((edge, mut points), label), way) in edges.into_iter().zip(placed.ways).zip(placed.labels).zip(&ways) {
            let ends = (flow.edges[edge].from, flow.edges[edge].to);
            self.touch(&laid, &mut points, ends.0, placed.parts[way.from]);
            points.reverse();
            self.touch(&laid, &mut points, ends.1, placed.parts[way.to]);
            points.reverse();
            laid.labels.extend(label.map(|at| (edge, at)));
            laid.ways.push((edge, points));
        }
        Some(laid)
    }

    /// Has a way begin at the edge of its very step, from that of the part it is in.
    fn touch(&self, laid: &Laid, points: &mut Vec<Pos2>, end: End, part: Pos2) {
        let End::Node(node) = end else { return };
        let Some((_, at)) = laid.nodes.iter().find(|(known, _)| *known == node) else { return };
        let Some(first) = points.first().copied() else { return };
        let (size, form) = (self.node(node), self.flow.nodes[node].form);
        let beside = self.along.is_beside();
        let into = size.y / 2.0 - inset(form, self.turned(size), beside, first.x - at.x);
        let edge = pos2(first.x, at.y + if first.y > part.y { into } else { -into });
        if (edge.y - first.y).abs() > 0.1 {
            points.insert(0, edge);
        }
    }

    /// A way from a step to itself, at its side.
    fn turn(&self, laid: &mut Laid, edge: usize, middle: Pos2, side: f32, high: f32) {
        let Scale(scale) = self.scale;
        let (left, out, high) = (middle.x + side, LOOP * scale, high * 0.25);
        let turn = (0..=16).map(|step| {
            let turn = (step as f32 / 16.0 - 0.5) * std::f32::consts::PI;
            pos2(left + turn.cos() * out, middle.y + turn.sin() * high)
        });
        laid.ways.push((edge, turn.collect()));
        let label = self.turned(self.labels[edge].size);
        if label != Vec2::ZERO {
            laid.labels.push((edge, pos2(left + out + 4.0 + label.x / 2.0, middle.y)));
        }
    }

    /// What is in a group, with the room of its frame and of its title.
    fn framed(&self, group: usize) -> Option<Laid> {
        let mut inside = self.lay(Some(group))?;
        let (pad, title) = (PAD * self.scale.0, self.titles[group].size);
        let over = title.y + 6.0 * self.scale.0;
        let mut least = Vec2::splat(pad * 2.0);
        let mut by = Vec2::splat(pad);
        // The title is at the top of the screen, wherever the flow goes.
        match self.along {
            Along::Down | Along::Up => {
                let short = (title.x + 12.0 - inside.size.x - pad).max(0.0);
                (least.x, by.x) = (least.x + short, by.x + short / 2.0);
                (least.y, by.y) = (least.y + over, by.y + if self.along == Along::Down { over } else { 0.0 });
            }
            Along::Right | Along::Left => {
                let short = (title.x + 12.0 - inside.size.y - pad).max(0.0);
                (least.y, by.y) = (least.y + short, by.y + short / 2.0);
                (least.x, by.x) = (least.x + over, by.x + over);
            }
        }
        let mut framed = Laid { size: inside.size + least, ..Laid::default() };
        inside.size = Vec2::ZERO;
        framed.take(inside, by);
        Some(framed)
    }
}
