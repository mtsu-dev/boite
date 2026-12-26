//! What the last request of an agent began with, over the window: its instructions, its tools by their size, and what it
//! was asked with.

use super::card::{SEES, fact, line, rule};
use crate::{
    app::{Order, View},
    cut,
    folders::end,
    sheet::{Look, Setter, press},
    texts::{CLOSE, EFFORT, MODEL, THINKING, Text},
    theme::{Face, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
    tip,
};
use api::{
    ThreadId,
    threads::{GetShape, Shape, ShapeStatus, ThreadParams},
};
use egui::{Frame, Id, Margin, Modal, Rect, ScrollArea, Sense, Ui, pos2, vec2};

const INTRO: Text = Text(
    "The system prompt and tools of the last request, as Claude Code recorded it.",
    "Le prompt système et les outils de la dernière requête, tels que Claude Code les a notés.",
);
const LOADING: Text = Text("Reading the transcript", "Lecture du transcript");
const FAILED: Text = Text("Could not read the transcript: {}", "Lecture du transcript impossible : {}");
const NO_SESSION: Text =
    Text("No request yet: send a first message.", "Aucune requête pour l'instant : envoyez un premier message.");
const NO_TRANSCRIPT: Text = Text(
    "The session transcript is not on this machine any more.",
    "Le transcript de la session n'est plus sur cette machine.",
);
const UNRECORDED: Text = Text(
    "This Claude Code version records no request details. Update it to 2.1.300 or later.",
    "Cette version de Claude Code ne note pas le détail des requêtes. Passez à la 2.1.300 ou plus récente.",
);
const SYSTEM: Text = Text("System prompt", "Prompt système");
const TOOLS: Text = Text("Tools", "Outils");
const BLOCK: Text = Text("Block {}", "Bloc {}");
const CUT: Text = Text("Cut here; the block holds {} characters.", "Coupé ici ; le bloc fait {} caractères.");
const DESCRIPTION: Text = Text("description {}", "description {}");
const OMITTED: Text = Text("{} more, counted in the total", "{} de plus, comptés dans le total");
const ESTIMATE: Text = Text("about {} tokens", "environ {} jetons");
const ESTIMATED: Text = Text("Estimate", "Estimation");
const BY_FOUR: Text = Text(
    "Characters divided by four: an estimate, not the provider's count.",
    "Caractères divisés par quatre : une estimation, pas le compte du fournisseur.",
);
const MOST: Text = Text("Max output", "Sortie max");
const BETAS: Text = Text("Betas", "Bêtas");
const SENT: Text = Text("Sent", "Envoyée");

const SIZE: egui::Vec2 = vec2(600.0, 620.0);
const LINE: f32 = 30.0;

/// The conversation whose agent is looked at, and the block that is unfolded.
pub struct Seen {
    thread: ThreadId,
    block: Option<usize>,
}

impl Seen {
    pub(super) fn of(thread: ThreadId, orders: &mut Vec<Order>) -> Self {
        orders.push(Order::Unlearn(|facts| facts.forget::<GetShape>()));
        orders.push(Order::learn::<GetShape>(ThreadParams { thread_id: thread }));
        Self { thread, block: None }
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, view: &View) -> bool {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.surface_2);
        let size = SIZE.min(ui.ctx().content_rect().size() - vec2(72.0, 72.0));
        let shown = Modal::new(Id::unique("agent shape")).frame(frame).show(ui.ctx(), |ui| {
            ui.set_width(size.x);
            ui.spacing_mut().item_spacing.y = 0.0;
            let title = set.line(words.say(SEES), Theme::text(Face::Title, TEXT_TITLE, theme.foreground), size.x);
            let place = ui.allocate_response(title.size(), Sense::hover());
            place.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.say(SEES)));
            ui.painter().galley(place.rect.min, title, theme.foreground);
            ui.add_space(4.0);
            line(ui, set, words.say(INTRO), theme.muted);
            ui.add_space(14.0);
            let answer = view.store.facts.of::<GetShape>();
            let known = match answer {
                None => Err(words.say(LOADING).to_string()),
                Some(Err(why)) => Err(words.fill(FAILED, why)),
                Some(Ok(seen)) if seen.thread_id != self.thread => Err(words.say(LOADING).into()),
                Some(Ok(seen)) => match seen.shape.status {
                    ShapeStatus::Ready => Ok(&seen.shape),
                    ShapeStatus::NoSession => Err(words.say(NO_SESSION).into()),
                    ShapeStatus::NoTranscript => Err(words.say(NO_TRANSCRIPT).into()),
                    ShapeStatus::Unrecorded => Err(words.say(UNRECORDED).into()),
                },
            };
            match known {
                Err(why) => line(ui, set, &why, theme.muted),
                Ok(shape) => {
                    ScrollArea::vertical().max_height(size.y - 120.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(size.x - 14.0);
                        self.told(ui, view, shape);
                    });
                }
            }
            let foot = ui.allocate_response(vec2(size.x, 48.0), Sense::hover()).rect;
            end(ui, set, foot.right_bottom(), words.say(CLOSE), Look::Bare).1
        });
        !(shown.inner || shown.should_close())
    }

    fn told(&mut self, ui: &mut Ui, view: &View, shape: &Shape) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let about = words.fill(ESTIMATE, words.grouped(shape.estimated_tokens as u64));
        let said = set.line(&*about, Theme::text(Face::Title, TEXT_BODY, theme.foreground), ui.available_width());
        let place = ui.allocate_response(vec2(ui.available_width(), said.size().y), Sense::hover());
        place.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &about));
        let after = pos2(place.rect.left() + said.size().x, place.rect.center().y);
        ui.painter().galley(place.rect.min, said, theme.foreground);
        tip::show(ui, set, after, words.say(ESTIMATED), &[("", words.say(BY_FOUR))]);
        ui.add_space(10.0);
        let bar = ui.allocate_response(vec2(ui.available_width(), 7.0), Sense::hover()).rect;
        let whole = (shape.chars.system + shape.chars.tools).max(1) as f32;
        let middle = bar.left() + bar.width() * shape.chars.system as f32 / whole;
        ui.painter().rect_filled(bar.with_max_x(middle), 0, theme.subtle);
        ui.painter().rect_filled(bar.with_min_x(middle), 0, theme.wave_edit);
        ui.add_space(10.0);
        for (name, count, ink) in
            [(SYSTEM, shape.chars.system, theme.subtle), (TOOLS, shape.chars.tools, theme.wave_edit)]
        {
            let place = fact(ui, set, &format!("    {}", words.say(name)), &words.grouped(count as u64));
            let dot = Rect::from_center_size(pos2(place.left() + 4.0, place.center().y), vec2(7.0, 7.0));
            ui.painter().rect_filled(dot, 2, ink);
        }
        rule(ui, set);
        fact(ui, set, words.say(SYSTEM), &(shape.system.len() + shape.omitted.system).to_string());
        self.blocks(ui, set, shape);
        omitted(ui, set, shape.omitted.system);
        rule(ui, set);
        fact(ui, set, words.say(TOOLS), &(shape.tools.len() + shape.omitted.tools).to_string());
        tools(ui, set, shape);
        omitted(ui, set, shape.omitted.tools);
        rule(ui, set);
        let most = shape.max_tokens.map(|most| words.grouped(most));
        let sent = shape.at.map(|at| words.clock(at));
        for (name, value) in [
            (words.say(MODEL), &shape.model),
            (words.say(EFFORT), &shape.effort),
            (words.say(THINKING), &shape.thinking),
            (words.say(MOST), &most),
            ("Claude Code", &shape.version),
            (words.say(SENT), &sent),
        ] {
            if let Some(value) = value {
                fact(ui, set, name, value);
            }
        }
        if !shape.betas.is_empty() {
            line(ui, set, &format!("{}: {}", words.say(BETAS), shape.betas.join(", ")), theme.muted);
        }
    }

    /// Each of its instructions, by its first line. A press unfolds one.
    fn blocks(&mut self, ui: &mut Ui, set: &Setter, shape: &Shape) {
        let (theme, words) = (set.theme, set.words);
        for (number, block) in shape.system.iter().enumerate() {
            let place = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
            let first = block.text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
            let (open, name) = (self.block == Some(number), words.fill(BLOCK, number + 1));
            let pressed = press(ui, Id::unique(("block", number)), place, &name, Look::Bare, theme);
            ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
            if pressed.clicked() {
                self.block = (!open).then_some(number);
            }
            let mark = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 14.0, theme.muted);
            ui.painter().galley(pos2(place.left() + 4.0, place.center().y - 7.0), mark, theme.muted);
            let name = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), 120.0);
            let size = set.line(
                words.grouped(block.chars as u64),
                Theme::text(Face::Text, TEXT_META, theme.muted),
                f32::INFINITY,
            );
            let from = place.left() + 24.0 + name.size().x + 10.0;
            let to = place.right() - 6.0 - size.size().x;
            let first = set.line(first, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
            let middle = place.center().y - name.size().y / 2.0;
            cut::line(
                ui,
                first,
                Rect::from_min_max(pos2(from, middle), pos2(to - 12.0, place.bottom())),
                theme.surface_2,
            );
            ui.painter().galley(pos2(place.left() + 24.0, middle), name, theme.foreground);
            ui.painter().galley(pos2(to, middle), size, theme.muted);
            if open {
                let text = Theme::text(Face::Mono, TEXT_META, theme.foreground);
                let text = set.text(block.text.trim_end(), text, ui.available_width() - 24.0);
                let place = ui.allocate_response(vec2(ui.available_width(), text.size().y + 12.0), Sense::hover());
                place.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &block.text));
                ui.painter().galley(place.rect.min + vec2(24.0, 4.0), text, theme.foreground);
                if block.truncated {
                    line(ui, set, &words.fill(CUT, words.grouped(block.chars as u64)), theme.muted);
                }
            }
        }
    }
}

/// The tools, the largest first, each with its share of the largest.
fn tools(ui: &mut Ui, set: &Setter, shape: &Shape) {
    let (theme, words) = (set.theme, set.words);
    let largest = shape.tools.first().map_or(1, |tool| tool.chars.max(1)) as f32;
    for tool in &shape.tools {
        let count = words.grouped(tool.chars as u64);
        let told = ui.allocate_response(vec2(ui.available_width(), 24.0), Sense::hover());
        let hint = words.fill(DESCRIPTION, words.grouped(tool.description_chars as u64));
        told.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{} {count}, {hint}", tool.name))
        });
        let place = told.rect;
        told.on_hover_text(hint);
        let name = set.line(&*tool.name, Theme::text(Face::Mono, TEXT_META, theme.foreground), f32::INFINITY);
        let middle = place.center().y - name.size().y / 2.0;
        let bar = Rect::from_min_max(
            pos2(place.right() - 190.0, place.center().y - 2.5),
            pos2(place.right() - 70.0, place.center().y + 2.5),
        );
        let text = Rect::from_min_max(pos2(place.left(), middle), pos2(bar.left() - 12.0, place.bottom()));
        cut::line(ui, name, text, theme.surface_2);
        ui.painter().rect_filled(bar, 2, theme.active);
        let share = (tool.chars as f32 / largest).max(0.02);
        ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * share), 2, theme.wave_edit);
        let count = set.line(count, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        ui.painter().galley(pos2(place.right() - 6.0 - count.size().x, middle), count, theme.muted);
    }
}

fn omitted(ui: &mut Ui, set: &Setter, count: usize) {
    if count > 0 {
        line(ui, set, &set.words.fill(OMITTED, count), set.theme.muted);
    }
}
