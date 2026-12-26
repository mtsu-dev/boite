//! How a talk looks: who takes part stands beside each other, and what they say goes from one line to another.

use super::{
    Scale,
    nodes::{Form, Head, Ink},
    shapes::{Words, line, mark, outline},
    turns::{Said, Side, Talk, Turn},
};
use crate::{
    sheet::{Setter, Sheet},
    theme::{Face, Theme},
};
use egui::{Align2, Pos2, Rect, Shape, pos2, vec2};

/// The widest a name, a note or what is said is.
const WORDS: f32 = 220.0;
const GAP: f32 = 24.0;
/// Between a turn and the next.
const STEP: f32 = 12.0;
/// How wide someone at work is.
const BAR: f32 = 8.0;
/// How far a word to oneself goes out.
const LOOP: f32 = 30.0;

struct Look<'a> {
    set: &'a Setter<'a>,
    talk: &'a Talk,
    scale: Scale,
    /// The words of each turn that has some.
    words: Vec<Words>,
    names: Vec<Words>,
    /// The line of each who takes part.
    lines: Vec<f32>,
}

/// A frame that is being drawn: where it began, and where each of its parts does, with what it says.
struct Frame<'a> {
    top: f32,
    kind: &'static str,
    parts: Vec<(f32, &'a str)>,
    /// Those between whom something happens in it.
    reach: Option<(f32, f32)>,
}

pub fn draw(set: &Setter, talk: &Talk, scale: Scale) -> Sheet {
    let theme = set.theme;
    let words = |text: &str, ink| Words::of(set, text, (Face::Text, ink), scale, WORDS);
    let names = talk.parts.iter().map(|(_, name)| Words::of(set, name, (Face::Medium, theme.foreground), scale, WORDS));
    let mut count = 0;
    let said = talk.turns.iter().map(|turn| match turn {
        Turn::Said(said) if talk.counts => {
            count += 1;
            words(&format!("{count}. {}", said.text), theme.foreground)
        }
        Turn::Said(said) => words(&said.text, theme.foreground),
        Turn::Note(.., text) => words(text, theme.foreground),
        _ => words("", theme.muted),
    });
    let mut look = Look { set, talk, scale, words: said.collect(), names: names.collect(), lines: Vec::new() };
    let width = look.spread();
    look.sheet(width)
}

impl Look<'_> {
    fn name(&self, part: usize) -> f32 {
        (self.names[part].size.x + 24.0 * self.scale.0).max(56.0 * self.scale.0)
    }

    /// Finds a line for each, as near to the next as what is said between them allows. Returns the width of all.
    fn spread(&mut self) -> f32 {
        let (scale, count) = (self.scale.0, self.talk.parts.len());
        let mut gaps: Vec<_> =
            (1..count).map(|part| (self.name(part - 1) + self.name(part)) / 2.0 + GAP * scale).collect();
        let (mut left, mut right) = (self.name(0) / 2.0, self.name(count - 1) / 2.0);
        // What is said between two that stand far apart may find its room between the others.
        let mut needs = Vec::new();
        for (turn, words) in self.talk.turns.iter().zip(&self.words) {
            let wide = words.size.x + 20.0 * scale;
            let (from, to, wide) = match turn {
                Turn::Said(said) if said.from == said.to => (said.from, said.to + 1, wide + LOOP * scale),
                Turn::Said(said) => (said.from.min(said.to), said.from.max(said.to), wide + BAR * scale),
                Turn::Note(Side::Over, from, to, _) if from == to => {
                    let half = wide / 2.0 + 4.0 * scale;
                    needs.extend((*from > 0).then(|| (*from - 1, *from, half + 8.0 * scale)));
                    left = if *from == 0 { left.max(half) } else { left };
                    (*from, *from + 1, half + 8.0 * scale)
                }
                Turn::Note(Side::Over, from, to, _) => (*from, *to, wide - 24.0 * scale),
                Turn::Note(Side::Right, from, ..) => (*from, *from + 1, wide + 16.0 * scale),
                Turn::Note(Side::Left, 0, ..) => {
                    left = left.max(wide + 12.0 * scale);
                    continue;
                }
                Turn::Note(Side::Left, from, ..) => (*from - 1, *from, wide + 16.0 * scale),
                _ => continue,
            };
            if to < count {
                needs.push((from, to, wide));
            } else {
                right = right.max(wide);
            }
        }
        needs.sort_by_key(|(from, to, _)| to - from);
        for (from, to, wide) in needs {
            let short = wide - gaps[from..to].iter().sum::<f32>();
            if short > 0.0 {
                let share = short / (to - from) as f32;
                gaps[from..to].iter_mut().for_each(|gap| *gap += share);
            }
        }
        // The frames stand a little further out than what is in them.
        let edge = 6.0 * self.depth() as f32 * scale;
        let mut x = left + edge;
        self.lines = vec![x];
        for gap in gaps {
            x += gap;
            self.lines.push(x);
        }
        x + right + edge
    }

    /// How many frames are in one another, at most.
    fn depth(&self) -> usize {
        let mut depth = (0, 0);
        for turn in &self.talk.turns {
            match turn {
                Turn::Opens(..) => depth = (depth.0 + 1, depth.1.max(depth.0 + 1)),
                Turn::Ends => depth.0 -= 1,
                _ => {}
            }
        }
        depth.1
    }

    fn sheet(&self, width: f32) -> Sheet {
        let (scale, theme) = (self.scale.0, self.set.theme);
        let high = self.names.iter().map(|name| name.size.y).fold(0.0, f32::max) + 14.0 * scale;
        let mut y = high + STEP * scale;
        // What is over the lines, and what is under what is said.
        let (mut over, mut under) = (Sheet::default(), Sheet::default());
        let mut open: Vec<Frame> = Vec::new();
        let mut works: Vec<Vec<f32>> = vec![Vec::new(); self.lines.len()];
        for (turn, words) in self.talk.turns.iter().zip(&self.words) {
            let mut reach = None;
            match turn {
                Turn::Said(said) => reach = Some(self.said(&mut over, said, words, &mut y, &works)),
                Turn::Note(side, from, to, _) => reach = Some(self.note(&mut over, (*side, *from, *to), words, &mut y)),
                Turn::Works(part, true) => works[*part].push(y - STEP * scale),
                Turn::Works(part, false) => {
                    if let Some(from) = works[*part].pop() {
                        self.bar(&mut under, *part, works[*part].len(), (from, y - STEP * scale));
                    }
                }
                Turn::Opens(kind, when) => {
                    open.push(Frame { top: y, kind, parts: vec![(y, when)], reach: None });
                    y += 24.0 * scale;
                }
                Turn::Or(when) => {
                    if let Some(frame) = open.last_mut() {
                        frame.parts.push((y, when));
                        y += 24.0 * scale;
                    }
                }
                Turn::Ends => {
                    if let Some(frame) = open.pop() {
                        reach = Some(self.frame(&mut over, &frame, y, open.len(), width));
                        y += STEP * scale;
                    }
                }
            }
            if let (Some((from, to)), Some(frame)) = (reach, open.last_mut()) {
                let (known, end) = frame.reach.unwrap_or((from, to));
                frame.reach = Some((known.min(from), end.max(to)));
            }
        }
        for (part, begun) in works.iter().enumerate() {
            for (depth, from) in begun.iter().enumerate() {
                self.bar(&mut under, part, depth, (*from, y - STEP * scale));
            }
        }
        let mut sheet = Sheet::default();
        // Who takes part is named again at the end of a long one.
        let ends = if y > 420.0 * scale { vec![0.0, y] } else { vec![0.0] };
        for x in &self.lines {
            let line = [pos2(*x, high), pos2(*x, y)];
            sheet.shape(Shape::line_segment(line, Theme::hairline(theme.edge)));
        }
        sheet.place(&under, vec2(0.0, 0.0));
        for top in &ends {
            for (part, name) in self.names.iter().enumerate() {
                let rect =
                    Rect::from_center_size(pos2(self.lines[part], top + high / 2.0), vec2(self.name(part), high));
                outline(&mut sheet, theme, Form::Box, rect);
                name.put(&mut sheet, rect.center());
            }
        }
        sheet.place(&over, vec2(0.0, 0.0));
        sheet.size = vec2(width, if ends.len() > 1 { y + high } else { y });
        sheet
    }

    /// Someone at work: one more inside another stands a little further.
    fn bar(&self, sheet: &mut Sheet, part: usize, depth: usize, (top, bottom): (f32, f32)) {
        let wide = BAR * self.scale.0;
        let left = self.lines[part] - wide / 2.0 + depth as f32 * wide / 2.0;
        let rect = Rect::from_min_max(pos2(left, top), pos2(left + wide, bottom.max(top + wide)));
        sheet.fill(rect, 2, self.set.theme.surface_3, self.set.theme.edge);
    }

    /// Something said, over its arrow. Returns how far it reaches.
    fn said(&self, sheet: &mut Sheet, said: &Said, words: &Words, y: &mut f32, works: &[Vec<f32>]) -> (f32, f32) {
        let (scale, theme) = (self.scale.0, self.set.theme);
        let ink = if said.dotted { Ink::Dotted } else { Ink::Line };
        // An arrow ends at the edge of who is at work.
        let edge = |part: usize| if works[part].is_empty() { 0.0 } else { BAR * scale / 2.0 };
        let (from, to) = (self.lines[said.from], self.lines[said.to]);
        *y += words.size.y;
        if said.from == said.to {
            let (left, out, high) = (from + edge(said.from), LOOP * scale, 16.0 * scale);
            words.put(sheet, pos2(from + 8.0 * scale + words.size.x / 2.0, *y - words.size.y / 2.0));
            let points = vec![
                pos2(left, *y + 3.0),
                pos2(from + out, *y + 3.0),
                pos2(from + out, *y + high),
                pos2(left + 1.0, *y + high),
            ];
            line(sheet, theme, points, ink, (Head::None, said.heads.1), self.scale);
            *y += high + STEP * scale;
            return (from - 8.0 * scale, from + (out).max(words.size.x + 12.0 * scale));
        }
        let way = (to - from).signum();
        let points = vec![pos2(from + way * edge(said.from), *y + 3.0), pos2(to - way * edge(said.to), *y + 3.0)];
        words.put(sheet, pos2(f32::midpoint(from, to), *y - words.size.y / 2.0));
        line(sheet, theme, points, ink, said.heads, self.scale);
        *y += 3.0 + STEP * scale;
        (from.min(to) - 8.0 * scale, from.max(to) + 8.0 * scale)
    }

    fn note(&self, sheet: &mut Sheet, place: (Side, usize, usize), words: &Words, y: &mut f32) -> (f32, f32) {
        let scale = self.scale.0;
        let size = words.size + vec2(16.0, 10.0) * scale;
        let (from, to) = (self.lines[place.1], self.lines[place.2]);
        let left = match place.0 {
            Side::Left => from - size.x - 10.0 * scale,
            Side::Right => from + 10.0 * scale,
            Side::Over => f32::midpoint(from, to) - (size.x.max(to - from + 24.0 * scale)) / 2.0,
        };
        let wide = if place.0 == Side::Over && from < to { size.x.max(to - from + 24.0 * scale) } else { size.x };
        let rect = Rect::from_min_size(pos2(left, *y), vec2(wide, size.y));
        sheet.fill(rect, 3, self.set.theme.surface_3, self.set.theme.border);
        words.put(sheet, rect.center());
        *y = rect.bottom() + STEP * scale;
        (rect.left() - 6.0 * scale, rect.right() + 6.0 * scale)
    }

    /// The frame around some turns, with its kind and when each of its parts holds.
    fn frame(&self, sheet: &mut Sheet, frame: &Frame, bottom: f32, depth: usize, width: f32) -> (f32, f32) {
        let (scale, theme) = (self.scale.0, self.set.theme);
        let edge = 6.0 * depth as f32 * scale;
        let (from, to) = frame.reach.unwrap_or((edge, width - edge));
        // What it says needs its room as well.
        let kind = Words::of(self.set, frame.kind, (Face::Medium, theme.muted), self.scale, f32::INFINITY);
        let says = |when: &str| Words::of(self.set, when, (Face::Text, theme.muted), self.scale, f32::INFINITY).size.x;
        let wide = frame.parts.iter().map(|(_, when)| says(when)).fold(0.0, f32::max) + kind.size.x + 24.0 * scale;
        let from = (from - 6.0 * scale).max(edge).min((width - edge - wide).max(edge));
        let to = (to + 6.0 * scale).max(from + wide).min(width - edge);
        let line = Theme::hairline(theme.edge);
        let corners = [pos2(from, frame.top), pos2(to, frame.top), pos2(to, bottom), pos2(from, bottom)];
        sheet.shape(Shape::closed_line(corners.to_vec(), line));
        let tab = Rect::from_min_size(corners[0], kind.size + vec2(10.0, 4.0) * scale);
        if !frame.kind.is_empty() {
            sheet.fill(tab, 0, theme.surface_3, theme.edge);
            kind.put(sheet, tab.center());
        }
        for (nth, (top, when)) in frame.parts.iter().enumerate() {
            if nth > 0 {
                let points: [Pos2; 2] = [pos2(from, *top), pos2(to, *top)];
                Shape::dashed_line(&points, line, 4.0, 4.0).into_iter().for_each(|dash| sheet.shape(dash));
            }
            let at = pos2(if nth == 0 { tab.right() } else { from } + 8.0 * scale, top + 11.0 * scale);
            if !when.is_empty() {
                mark(self.set, sheet, Align2::LEFT_CENTER, at, when, theme.muted, self.scale);
            }
        }
        (from, to)
    }
}
