//! A machine on a card of its own: its system, how busy its processors and its graphics card are, its memory with the
//! share of the agents, and its disks. What the system does not say is said in words: it is never a zero.

use super::super::resources::{UNKNOWN, cpu};
use crate::{
    form::{Form, hand, keep},
    pages::roster::sign_of,
    popover::{full, read_meter},
    texts::{MEMORY, OF_ALL, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme},
    words::Words,
};
use api::{
    Time,
    resources::{MachineSnapshot, Volume},
};
use egui::{Color32, Id, Mesh, Rect, Shape, Stroke, pos2, vec2};
use std::{collections::VecDeque, sync::Arc};

pub const CPU: Text = Text("CPU", "CPU");
pub const GPU: Text = Text("GPU", "GPU");
const NO_GPU: Text = Text("No GPU found", "Aucun GPU détecté");
const UNMEASURED: Text = Text("Not measured on this system", "Non mesuré sur ce système");
const VRAM: Text = Text("VRAM {}", "VRAM {}");
const THEIRS: Text = Text("Agents {}", "Agents {}");
const STORAGE: Text = Text("Storage", "Stockage");
const NO_VOLUMES: Text = Text("No fixed disk found", "Aucun disque fixe détecté");
const FREE: Text = Text("{} free of {all}", "{} libres sur {all}");
const LOW: Text = Text("Less than 10% free", "Moins de 10\u{a0}% libres");
const READING: Text = Text("Reading the load", "Lecture de la charge");
/// How many of the last numbers are drawn, one every two seconds.
const POINTS: usize = 30;
/// Around what is on a card, and between two of its parts.
const AIR: f32 = 12.0;
const CHART: f32 = 24.0;
const WAITS: f32 = 218.0;
/// Between the name of a number and what is drawn under it.
const UNDER: f32 = 4.0;

/// The last numbers of the processors, then of the first graphics card.
#[derive(Clone, Default)]
struct Past {
    at: Option<Time>,
    lines: [Arc<VecDeque<f32>>; 2],
}

/// What is known of a machine: its numbers, or in words why there are none.
pub enum Now<'a> {
    Known(&'a MachineSnapshot),
    Waits,
    Not(&'static str),
}

/// Draws one from its top, and leaves the room it took.
pub fn show(form: &mut Form, now: &Now, agents: Option<&str>) {
    let top = form.ui.cursor().min;
    let wide = form.ui.available_width();
    let mut place = Rect::from_min_size(top, vec2(wide, f32::INFINITY)).shrink(AIR);
    place.max.x = top.x + wide - AIR;
    head(form, &mut place, now, agents);
    match now {
        Now::Known(now) => numbers(form, &mut place, now),
        // As tall as the numbers of most machines: what is under it stays where it is once they come.
        Now::Waits => place.min.y += WAITS,
        Now::Not(why) => {
            let theme = form.view.set.theme;
            place.min.y += 8.0;
            let why = form.view.set.text(*why, Theme::text(Face::Text, TEXT_META, theme.muted), place.width());
            let tall = why.size().y;
            form.read(place.min, why, theme.muted);
            place.min.y += tall + 8.0 + AIR;
        }
    }
    form.ui.allocate_space(vec2(wide, place.top() - top.y));
}

/// Its sign, its name over what it is made of, and how many agents are at work on it.
fn head(form: &Form, place: &mut Rect, now: &Now, agents: Option<&str>) {
    let (view, set, words, theme) = (form.view, form.view.set, form.view.set.words, form.view.set.theme);
    let count = agents.map(|agents| set.line(agents, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY));
    let beside = count.as_ref().map_or(0.0, |count| count.size().x + 8.0);
    let left = place.left() + 26.0;
    let room = place.right() - left - beside;
    let name = view.machines.name(view.seat);
    let name = set.line(name, Theme::text(Face::Title, TEXT_BODY, theme.foreground), room);
    let of = match now {
        Now::Known(now) => {
            let cards = now.gpus.iter().flatten().map(|card| &*card.name);
            let all = [Some(now.os_label.as_deref().unwrap_or(&now.os)), now.cpu.model.as_deref()];
            all.into_iter().flatten().chain(cards).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
        }
        Now::Waits => words.say(READING).into(),
        Now::Not(_) => String::new(),
    };
    let under = (!of.is_empty()).then(|| set.text(of, Theme::text(Face::Text, TEXT_META, theme.muted), room));
    let tall = name.size().y + under.as_ref().map_or(0.0, |under| under.size().y + 2.0);
    let middle = place.top() + tall.max(18.0) / 2.0;
    let sign = set.icon(sign_of(view.machines, view.seat), 18.0, theme.muted);
    form.ui.painter().galley(pos2(place.left(), middle - sign.size().y / 2.0), sign, theme.muted);
    let mut at = pos2(left, middle - tall / 2.0);
    let below = name.size().y + 2.0;
    form.read(at, name, theme.foreground);
    at.y += below;
    under.into_iter().for_each(|under| drop(form.read(at, under, theme.muted)));
    if let Some(count) = count {
        form.read(pos2(place.right() - count.size().x, middle - count.size().y / 2.0), count, theme.muted);
    }
    place.min.y += tall.max(18.0) + AIR;
}

fn numbers(form: &mut Form, place: &mut Rect, now: &MachineSnapshot) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let past = past(form, now);
    let or = |percent: Option<f64>| percent.map_or(words.say(UNKNOWN).into(), |one| cpu(words, one as f32));
    named(form, place, (words.say(CPU), ""), (&or(now.cpu.percent), theme.foreground));
    chart(form, place, &past.lines[0], theme.series(0));
    place.min.y += AIR;
    if let Some(card) = now.gpus.as_ref().and_then(|cards| cards.first()) {
        let of = card.memory_used_bytes.zip(card.memory_total_bytes);
        let of = of.map_or_else(String::new, |(used, all)| words.fill(VRAM, share_of(words, used, all)));
        named(form, place, (words.say(GPU), &of), (&or(card.percent), theme.foreground));
        if card.percent.is_some() {
            chart(form, place, &past.lines[1], theme.series(1));
        }
    } else {
        let none = if now.gpus.is_some() { NO_GPU } else { UNMEASURED };
        named(form, place, (words.say(GPU), ""), (words.say(none), theme.subtle));
    }
    place.min.y += AIR;
    memory(form, place, now);
    place.min.y += AIR;
    named(form, place, (words.say(STORAGE), ""), ("", theme.muted));
    if now.volumes.is_empty() {
        let none = set.line(words.say(NO_VOLUMES), Theme::text(Face::Text, TEXT_META, theme.subtle), place.width());
        let tall = none.size().y;
        form.read(place.min, none, theme.subtle);
        place.min.y += tall + UNDER;
    }
    for volume in &now.volumes {
        disk(form, place, volume);
    }
    place.min.y += AIR - UNDER;
}

fn share_of(words: &Words, used: u64, all: u64) -> String {
    words.fill(OF_ALL, words.weight(used)).replace("{all}", &words.weight(all))
}

/// The name of a number with a few words beside it, and the number at the end: under them where both have no room.
fn named(form: &Form, place: &mut Rect, (name, beside): (&str, &str), (value, ink): (&str, Color32)) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let small = |text: &str| set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), place.width());
    let (name, beside) = (small(name), small(beside));
    let value = set.line(value, Theme::text(Face::Medium, TEXT_META, ink), place.width());
    let tall = name.size().y;
    let left = place.left() + name.size().x + 6.0;
    let end = if beside.size().x > 0.0 { left + beside.size().x } else { left - 6.0 };
    form.read(place.min, name, theme.muted);
    if beside.size().x > 0.0 {
        form.read(pos2(left, place.top()), beside, theme.muted);
    }
    place.min.y += tall;
    if value.size().x > 0.0 {
        if end + 8.0 + value.size().x > place.right() {
            place.min.y += tall + 2.0;
        }
        form.read(pos2(place.right() - value.size().x, place.top() - tall), value, ink);
    }
    place.min.y += UNDER;
}

/// The last numbers with this one, which is counted once.
fn past(form: &Form, now: &MachineSnapshot) -> Past {
    let id = Id::unique(("machine load", form.view.seat));
    let mut past: Past = hand(form.ui.ctx(), form.view.store, id);
    if past.at != Some(now.sampled_at) {
        past.at = Some(now.sampled_at);
        let card = now.gpus.iter().flatten().next().and_then(|card| card.percent);
        for (line, percent) in past.lines.iter_mut().zip([now.cpu.percent, card]) {
            let line = Arc::make_mut(line);
            line.extend(percent.map(|percent| percent as f32));
            line.drain(..line.len().saturating_sub(POINTS));
        }
        keep(form.ui.ctx(), form.view.store, id, past.clone());
    }
    past
}

/// The last numbers on a ground of their own, so that a machine at rest shows a chart and not a rule.
fn chart(form: &Form, place: &mut Rect, past: &VecDeque<f32>, ink: Color32) {
    let ground = place.with_max_y(place.top() + CHART);
    form.ui.painter().rect_filled(ground, RADIUS_SM, ink.gamma_multiply(0.07));
    if past.len() > 1 {
        line(form.ui.painter(), ground, past, ink);
    }
    place.min.y += CHART;
}

fn line(painter: &egui::Painter, place: Rect, past: &VecDeque<f32>, ink: Color32) {
    let step = place.width() / (POINTS - 1) as f32;
    let first = place.right() - step * (past.len() - 1) as f32;
    let points = past.iter().enumerate().map(|(nth, percent)| {
        pos2(first + step * nth as f32, place.bottom() - 1.0 - (place.height() - 2.0) * (percent / 100.0).min(1.0))
    });
    let points: Vec<_> = points.collect();
    let mut under = Mesh::default();
    for point in &points {
        let nth = under.vertices.len() as u32;
        under.colored_vertex(*point, ink.gamma_multiply(0.14));
        under.colored_vertex(pos2(point.x, place.bottom()), ink.gamma_multiply(0.14));
        if nth > 0 {
            under.add_triangle(nth - 2, nth - 1, nth);
            under.add_triangle(nth - 1, nth, nth + 1);
        }
    }
    painter.add(under);
    // One that did nothing all along is a thin line.
    let is_idle = past.iter().all(|percent| *percent == 0.0);
    let line = if is_idle { Stroke::new(1.0, ink.gamma_multiply(0.45)) } else { Stroke::new(2.0, ink) };
    painter.add(Shape::line(points, line));
}

/// What is in use, and how much of it the agents have.
fn memory(form: &Form, place: &mut Rect, now: &MachineSnapshot) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let whole = now.memory.total_bytes;
    let used = now.memory.available_bytes.filter(|_| whole > 0).map(|free| whole.saturating_sub(free));
    // Some computers say how much they have, and not what is free of it.
    let said = match used {
        Some(used) => share_of(words, used, whole),
        None if whole > 0 => words.weight(whole),
        None => words.say(UNKNOWN).into(),
    };
    let theirs = words.fill(THEIRS, words.weight(now.memory.agent_bytes));
    named(form, place, (words.say(MEMORY), &theirs), (&said, theme.foreground));
    if whole == 0 {
        return;
    }
    let track = place.with_max_y(place.top() + 6.0);
    let share = |bytes: u64| (bytes as f32 / whole.max(1) as f32).min(1.0);
    let used = used.unwrap_or_default().max(now.memory.agent_bytes);
    read_meter(form.ui, theme, track, share(used), theme.muted.gamma_multiply(0.35), words.say(MEMORY));
    // Theirs is part of what is in use.
    full(form.ui, track, share(now.memory.agent_bytes), (Color32::TRANSPARENT, theme.series(2)));
    place.min.y += 6.0;
}

/// A disk on one line: its name, how full it is, and what is free of it.
fn disk(form: &Form, place: &mut Rect, volume: &Volume) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let is_low = volume.free_bytes.saturating_mul(10) < volume.total_bytes;
    let ink = if is_low { theme.danger } else { theme.foreground };
    let free = words.fill(FREE, words.weight(volume.free_bytes)).replace("{all}", &words.weight(volume.total_bytes));
    let free = set.line(free, Theme::text(Face::Text, TEXT_META, ink), place.width());
    let name = Theme::text(Face::Text, TEXT_META, theme.muted);
    let name = set.line(&*volume.name, name, (place.width() - free.size().x - 60.0).max(28.0));
    let tall = free.size().y;
    let (left, right) = (place.left() + name.size().x.max(28.0) + 8.0, place.right() - free.size().x - 8.0);
    form.read(place.min, name, theme.muted);
    let said = form.read(pos2(right + 8.0, place.top()), free, ink);
    if is_low {
        said.on_hover_text(words.say(LOW));
    }
    if left < right {
        let track =
            Rect::from_min_max(pos2(left, place.top() + tall / 2.0 - 3.0), pos2(right, place.top() + tall / 2.0 + 3.0));
        let used = volume.total_bytes.saturating_sub(volume.free_bytes) as f32 / volume.total_bytes.max(1) as f32;
        read_meter(form.ui, theme, track, used, if is_low { theme.danger } else { theme.series(3) }, &volume.name);
    }
    place.min.y += tall + UNDER;
}
