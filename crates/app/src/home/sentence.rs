//! The sentence that says where a conversation will begin: the project, which another can replace, the machine, and the
//! folder under them. It goes on as many lines as it needs, each in the middle.

use crate::{
    app::{Order, View},
    card::tile,
    home::DRAFTS,
    phone::BUTTON,
    search::Sought,
    sheet::{Look, press},
    texts::{PROJECT, Text},
    theme::{Face, RADIUS_MD, TEXT_META, TEXT_READING, Theme, icon},
};
use api::projects::Project;
use egui::{
    Align, Color32, Galley, Id, Pos2, Rect, Role, Sense, StrokeKind, Ui, Vec2, WidgetInfo, pos2, text::LayoutJob, vec2,
};
use std::sync::Arc;

const START: Text = Text("Start a conversation", "Lancer une conversation");
const IN: Text = Text("in", "dans");
const ON_MACHINE: Text = Text("on", "sur");
const IN_WORKTREE: Text = Text("in a worktree of", "dans un worktree de");
const CHANGE_PROJECT: Text = Text("Change project", "Changer de projet");
const TITLE: f32 = 24.0;
/// How tall a line of these words is.
const LEADING: f32 = 38.4;
/// Between two parts of the sentence, along a line and from a line to the next.
const GAP: f32 = 8.0;
/// Around the name of the project: where it begins, what comes after it, and over it.
const NAME: f32 = 41.0;
const END: f32 = 36.0;
const PAD: f32 = 8.0;
/// Between the sentence and the folder, and how many characters of the folder a line has at most.
const UNDER: f32 = 12.0;
const LONG: f32 = 64.0;

pub struct Sentence<'a> {
    project: Option<&'a Project>,
    /// Each part, and its place from the middle of the top.
    parts: Vec<(Part, Arc<Galley>, Rect)>,
    /// What is read aloud, where the sentence is the title of the page.
    said: Option<String>,
    folder: Option<Arc<Galley>>,
    pub size: Vec2,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Words,
    /// The button that has another project chosen.
    Project,
}

impl<'a> Sentence<'a> {
    pub fn new(view: &View, (project, isolated): (Option<&'a Project>, bool), room: f32) -> Self {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let title = || {
            let mut title = Theme::text(Face::Title, TITLE, theme.foreground);
            title.line_height = Some(LEADING);
            title
        };
        let name = project.map_or(words.say(DRAFTS), |project| &project.name);
        let mut name = LayoutJob::single_section(name.into(), title());
        (name.wrap.max_width, name.wrap.max_rows) = (room - NAME - END, 2);
        let mut parts = vec![
            (Part::Words, set.line(words.say(START), title(), room)),
            (Part::Words, set.line(words.say(IN), title(), room)),
            (Part::Project, set.job(name)),
        ];
        // The machine and the word before it go to the next line as one.
        if !view.store.machine.is_empty() {
            let machine = format!("{} {}", words.say(ON_MACHINE), view.machines.name(view.seat));
            parts.push((Part::Words, set.line(machine, title(), room)));
        }
        let (parts, mut size) = wrapped(parts, room, (GAP, PAD));
        let folder = project.map(|project| {
            let mut folder = LayoutJob::default();
            let said = if isolated { IN_WORKTREE } else { IN };
            folder.append(words.say(said), 0.0, Theme::text(Face::Text, TEXT_META, theme.subtle));
            // The word stays with the start of the path, which breaks where it can.
            folder.append("\u{a0}", 0.0, Theme::text(Face::Text, TEXT_META, theme.subtle));
            folder.append(&project.path, 0.0, Theme::text(Face::Mono, TEXT_META, theme.muted));
            let figure = set.line("0", Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY).size().x;
            folder.wrap.max_width = room.min(LONG * figure);
            folder.halign = Align::Center;
            let folder = set.job(folder);
            size.y += UNDER + folder.size().y;
            folder
        });
        let said = Some(format!("{} {}", words.say(START), words.say(IN)));
        Self { project, parts, said, folder, size }
    }

    /// The project and its machine alone, as a phone has them under the title of the page.
    pub fn short(view: &View, project: Option<&'a Project>, room: f32) -> Self {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let strong = || Theme::text(Face::Title, TEXT_READING, theme.foreground);
        let name = project.map_or(words.say(DRAFTS), |project| &project.name);
        let mut name = LayoutJob::single_section(name.into(), strong());
        (name.wrap.max_width, name.wrap.max_rows) = (room - NAME - END, 2);
        let name = set.job(name);
        let pad = ((BUTTON - name.size().y) / 2.0).max(PAD);
        let mut parts = vec![(Part::Project, name)];
        if !view.store.machine.is_empty() {
            let machine = format!("{} {}", words.say(ON_MACHINE), view.machines.name(view.seat));
            parts.push((Part::Words, set.line(machine, strong(), room)));
        }
        let (parts, size) = wrapped(parts, room, (GAP, pad));
        Self { project, parts, said: None, folder: None, size }
    }

    /// Draws it under that point, and gives its place.
    pub fn show(self, ui: &Ui, view: &View, top: Pos2, orders: &mut Vec<Order>) -> Rect {
        let theme = view.set.theme;
        let place = Rect::from_min_size(top - vec2(self.size.x / 2.0, 0.0), self.size);
        if let Some(said) = &self.said {
            let read = ui.interact(place, Id::unique("sentence"), Sense::hover());
            read.widget_info(|| WidgetInfo::labeled(Role::Heading, true, said));
        }
        for (part, galley, at) in self.parts {
            let at = at.translate(top.to_vec2());
            if part == Part::Words {
                ui.painter().galley(at.min, galley, theme.foreground);
            } else {
                button(ui, view, self.project, (galley, at), orders);
            }
        }
        if let Some(folder) = self.folder {
            ui.painter().galley(pos2(top.x, place.bottom() - folder.size().y), folder, Color32::PLACEHOLDER);
        }
        place
    }
}

/// Puts the parts on lines, each line in the middle, and each part in the middle of its line.
fn wrapped(
    parts: Vec<(Part, Arc<Galley>)>,
    room: f32,
    (gap, pad): (f32, f32),
) -> (Vec<(Part, Arc<Galley>, Rect)>, Vec2) {
    let around = |(part, galley): (Part, Arc<Galley>)| {
        let more = if part == Part::Project { vec2(NAME + END, 2.0 * pad) } else { Vec2::ZERO };
        let size = galley.size() + more;
        (part, galley, size)
    };
    let mut lines: Vec<(Vec<_>, Vec2)> = Vec::new();
    for (part, galley, size) in parts.into_iter().map(around) {
        match lines.last_mut().filter(|(_, line)| line.x + gap + size.x <= room) {
            Some((line, wide)) => {
                line.push((part, galley, size));
                *wide = vec2(wide.x + gap + size.x, wide.y.max(size.y));
            }
            None => lines.push((vec![(part, galley, size)], size)),
        }
    }
    let (mut placed, mut whole) = (Vec::new(), Vec2::ZERO);
    for (line, size) in lines {
        whole.y += if whole.y > 0.0 { gap } else { 0.0 };
        let mut left = -size.x / 2.0;
        for (part, galley, own) in line {
            placed.push((part, galley, Rect::from_min_size(pos2(left, whole.y + (size.y - own.y) / 2.0), own)));
            left += own.x + gap;
        }
        whole = vec2(whole.x.max(size.x), whole.y + size.y);
    }
    (placed, whole)
}

/// The project, which opens the choice of another. The arrow down does too.
fn button(
    ui: &Ui,
    view: &View,
    project: Option<&Project>,
    (name, place): (Arc<Galley>, Rect),
    orders: &mut Vec<Order>,
) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let of = project.map_or(words.say(DRAFTS), |project| &project.name);
    let pressed = press(ui, Id::unique("project"), place, &format!("{}: {of}", words.say(PROJECT)), Look::Drawn, theme);
    let (fill, edge) = if pressed.hovered() || pressed.has_focus() {
        (theme.surface_3, theme.edge)
    } else {
        (theme.surface_2, theme.border)
    };
    ui.painter().rect(place, RADIUS_MD, fill, Theme::hairline(fill.blend(edge)), StrokeKind::Inside);
    let sign = pos2(place.left() + 22.0, place.center().y);
    if let Some(project) = project {
        tile(ui, set, project, sign);
    } else {
        let mark = set.icon(icon::FOLDER_OPEN, 15.0, theme.foreground);
        ui.painter().galley(sign - mark.size() / 2.0, mark, theme.foreground);
    }
    ui.painter().galley(pos2(place.left() + NAME, place.center().y - name.size().y / 2.0), name, theme.foreground);
    let chevron = set.icon(icon::CHEVRON_DOWN, 14.0, theme.foreground);
    let at = pos2(place.right() - 20.0, place.center().y);
    ui.painter().galley(at - chevron.size() / 2.0, chevron, theme.foreground);
    let down = pressed.has_focus() && ui.input(|input| input.key_pressed(egui::Key::ArrowDown));
    if pressed.on_hover_text(words.say(CHANGE_PROJECT)).clicked() || down {
        orders.push(Order::Seek(Sought::Project));
    }
}
