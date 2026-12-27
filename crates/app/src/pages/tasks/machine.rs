//! How busy the machine is: its processors, its graphics cards, its memory and its disks. What the system does not say
//! of one is left out, or said in words: it is never a zero.

use super::super::resources::{UNKNOWN, cpu};
use crate::{
    form::{Form, PAD, hand, keep},
    popover::read_meter,
    texts::{MEMORY, OF_ALL, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, Theme},
    words::Words,
};
use api::{
    Time,
    resources::{MachineGpu, MachineSnapshot},
};
use egui::{Color32, Id, Mesh, Rect, Shape, Stroke, pos2, vec2};
use std::{collections::VecDeque, sync::Arc};

pub const CPU: Text = Text("CPU", "CPU");
pub const GPU: Text = Text("GPU", "GPU");
const NO_GPU: Text = Text("No GPU found", "Aucun GPU détecté");
const UNMEASURED: Text = Text("Not measured on this system", "Non mesuré sur ce système");
const VRAM: Text = Text("VRAM {}", "VRAM {}");
const THEIRS: Text = Text("Agents {}", "Agents {}");
const FREE: Text = Text("{} free of {all}", "{} libres sur {all}");
const LOW: Text = Text("Less than 10% free", "Moins de 10\u{a0}% libres");
/// How many of the last numbers are drawn, one every two seconds.
const POINTS: usize = 30;
const CHART: f32 = 28.0;

/// The last numbers of the processors, then of each card.
#[derive(Clone, Default)]
struct Past {
    at: Option<Time>,
    lines: Vec<Arc<VecDeque<f32>>>,
}

pub fn show(form: &mut Form, now: &MachineSnapshot) {
    let (set, words) = (form.view.set, form.view.set.words);
    let past = past(form, now);
    let name = now.cpu.model.as_deref().map_or(words.say(CPU).into(), |model| format!("{} · {model}", words.say(CPU)));
    let percent = now.cpu.percent.map(|percent| percent as f32);
    let system = now.os_label.as_ref().unwrap_or(&now.os);
    chart(form, &name, &format!("{} · {system}", cores(words, now.cpu.cores)), (percent, past.lines.first()));
    let cards = now.gpus.as_deref();
    for (nth, card) in cards.unwrap_or_default().iter().enumerate() {
        let name = format!("{} · {}", words.say(GPU), card.name);
        let line = past.lines.get(nth + 1);
        form.part(("card", nth), true, |form| {
            chart(form, &name, &vram(words, card), (card.percent.map(|percent| percent as f32), line));
        });
    }
    if cards.is_none_or(<[_]>::is_empty) {
        form.fact(words.say(GPU), words.say(if cards.is_some() { NO_GPU } else { UNMEASURED }));
    }
    memory(form, now);
    for volume in &now.volumes {
        let is_low = volume.free_bytes.saturating_mul(10) < volume.total_bytes;
        let free = words.fill(FREE, words.weight(volume.free_bytes));
        let free = free.replace("{all}", &words.weight(volume.total_bytes));
        let ink = if is_low { set.theme.foreground } else { set.theme.muted };
        form.outcome(&volume.name, if is_low { words.say(LOW) } else { "" }, (&free, ink));
    }
}

fn cores(words: &Words, cores: usize) -> String {
    if words.french {
        format!("{cores} cœur{}", if cores > 1 { "s" } else { "" })
    } else {
        format!("{cores} core{}", if cores == 1 { "" } else { "s" })
    }
}

fn vram(words: &Words, card: &MachineGpu) -> String {
    let Some(used) = card.memory_used_bytes else { return String::new() };
    let used = words.weight(used);
    let used = match card.memory_total_bytes {
        Some(all) => words.fill(OF_ALL, used).replace("{all}", &words.weight(all)),
        None => used,
    };
    words.fill(VRAM, used)
}

/// The last numbers with this one, which is counted once.
fn past(form: &Form, now: &MachineSnapshot) -> Past {
    let id = Id::unique(("machine load", form.view.seat));
    let mut past: Past = hand(form.ui.ctx(), form.view.store, id);
    if past.at != Some(now.sampled_at) {
        past.at = Some(now.sampled_at);
        let cards = now.gpus.iter().flatten().map(|card| card.percent);
        let all: Vec<_> = [now.cpu.percent].into_iter().chain(cards).collect();
        past.lines.resize_with(all.len(), Default::default);
        for (line, percent) in past.lines.iter_mut().zip(all) {
            let line = Arc::make_mut(line);
            line.extend(percent.map(|percent| percent as f32));
            line.drain(..line.len().saturating_sub(POINTS));
        }
        keep(form.ui.ctx(), form.view.store, id, past.clone());
    }
    past
}

/// A number with those before it.
fn chart(form: &mut Form, name: &str, under: &str, (percent, past): (Option<f32>, Option<&Arc<VecDeque<f32>>>)) {
    let (set, words) = (form.view.set, form.view.set.words);
    let said = percent.map_or_else(|| words.say(UNKNOWN).into(), |percent| cpu(words, percent));
    let said = set.line(said, Theme::text(Face::Medium, TEXT_BODY, set.theme.foreground), f32::INFINITY);
    let rect = form.told(name, "", under, said.size().x);
    let at = pos2(rect.right() - said.size().x, rect.center().y - said.size().y / 2.0);
    form.read(at, said, set.theme.foreground);
    if percent.is_none() {
        return;
    }
    let place = form.more(CHART + 14.0);
    let place = Rect::from_min_size(place.min, vec2(place.width(), CHART));
    form.ui.painter().rect_filled(place, RADIUS_SM, set.theme.active);
    if let Some(past) = past.filter(|past| past.len() > 1) {
        line(form.ui.painter(), place.shrink2(vec2(0.0, 2.0)), past, set.theme.accent_text);
    }
}

fn line(painter: &egui::Painter, place: Rect, past: &VecDeque<f32>, ink: Color32) {
    let step = place.width() / (POINTS - 1) as f32;
    let first = place.right() - step * (past.len() - 1) as f32;
    let points = past.iter().enumerate().map(|(nth, percent)| {
        pos2(first + step * nth as f32, place.bottom() - place.height() * (percent / 100.0).clamp(0.0, 1.0))
    });
    let points: Vec<_> = points.collect();
    let mut under = Mesh::default();
    for point in &points {
        let nth = under.vertices.len() as u32;
        under.colored_vertex(*point, ink.gamma_multiply(0.18));
        under.colored_vertex(pos2(point.x, place.bottom()), ink.gamma_multiply(0.18));
        if nth > 0 {
            under.add_triangle(nth - 2, nth - 1, nth);
            under.add_triangle(nth - 1, nth, nth + 1);
        }
    }
    painter.add(under);
    painter.add(Shape::line(points, Stroke::new(1.5, ink)));
}

/// What is in use, and how much of it the agents have.
fn memory(form: &mut Form, now: &MachineSnapshot) {
    let (set, words) = (form.view.set, form.view.set.words);
    let whole = now.memory.total_bytes;
    let agents = words.fill(THEIRS, words.weight(now.memory.agent_bytes));
    let Some(free) = now.memory.available_bytes.filter(|_| whole > 0) else {
        form.outcome(words.say(MEMORY), &agents, (words.say(UNKNOWN), set.theme.muted));
        return;
    };
    let used = whole.saturating_sub(free);
    let said = words.fill(OF_ALL, words.weight(used)).replace("{all}", &words.weight(whole));
    form.outcome(words.say(MEMORY), &agents, (&said, set.theme.foreground));
    let place = form.more(18.0);
    let place = Rect::from_min_size(pos2(place.left(), place.top()), vec2(form.ui.available_width() - 2.0 * PAD, 6.0));
    let share = |bytes: u64| bytes as f32 / whole as f32;
    read_meter(form.ui, set.theme, place, share(used), set.theme.subtle, words.say(MEMORY));
    // Theirs is part of what is in use.
    let theirs = place.with_max_x(place.left() + place.width() * share(now.memory.agent_bytes.min(used)));
    form.ui.painter().rect_filled(theirs, RADIUS_SM, set.theme.accent);
}
