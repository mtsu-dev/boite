//! At the head of a conversation that began in another one: where that is, and the way to send it what came of this one.

use crate::{
    app::{Order, Shown, View},
    ask::Ask,
    form::{button, button_wide, named},
    sheet::{Look, meta, press},
    store::News,
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    RequestId, ThreadId,
    branches::{ForkOrigin, Memory},
    talk::{LONGEST, MergeBack, MergeBackParams},
    threads::Thread,
};
use egui::{
    Color32, FontId, Frame, Galley, Id, Margin, Rect, Role, Sense, StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo,
    accesskit::Live, pos2, vec2,
};
use std::{collections::HashMap, sync::Arc};

const FROM: Text = Text("Forked from", "Dérivé de");
const NOWHERE: Text = Text("Original conversation unavailable", "Conversation d'origine indisponible");
const NATIVE: Text = Text("Native context preserved", "Contexte natif conservé");
const COPIED: Text = Text("Visible history copied", "Historique visible copié");
const SEND: Text = Text("Send conclusions back", "Renvoyer les conclusions");
const CONCLUSIONS: Text =
    Text("Conclusions for the original conversation", "Conclusions pour la conversation d'origine");
const SENT: Text =
    Text("Conclusions sent to the original conversation", "Conclusions envoyées à la conversation d'origine");

const PAD: f32 = 20.0;
const ROW: f32 = 36.0;
const PROSE: f32 = 84.0;

/// What each conversation has for the one it began in.
#[derive(Default)]
pub struct Forked(HashMap<ThreadId, Letter>);

/// What is being written for the other conversation.
#[derive(Default)]
struct Letter {
    open: bool,
    written: String,
    /// What was sent and the name it left under: the same words sent again are the same letter.
    attempt: Option<(String, String)>,
    waits: bool,
    sent: bool,
}

impl Forked {
    /// The letter of a conversation left, or did not.
    pub fn hear(&mut self, of: ThreadId, left: bool) {
        let letter = self.0.entry(of).or_default();
        letter.waits = false;
        if left {
            *letter = Letter { sent: true, ..Letter::default() };
        }
    }

    /// Draws it at the top of a page. Says how much room it takes.
    pub fn show(&mut self, ui: &mut Ui, view: &View, page: Rect, orders: &mut Vec<Order>) -> f32 {
        // What is written in the others is there when the person comes back to them.
        self.0.retain(|of, letter| view.shown == Shown::Thread(*of) || letter.waits || !letter.written.is_empty());
        let Some((thread, origin)) = view.thread().and_then(|thread| Some((thread, thread.fork_origin.as_ref()?)))
        else {
            return 0.0;
        };
        self.0.entry(thread.id).or_default().show(ui, view, (thread, origin), page, orders)
    }
}

impl Letter {
    fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (thread, origin): (&Thread, &ForkOrigin),
        page: Rect,
        orders: &mut Vec<Order>,
    ) -> f32 {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let source = view.store.thread(origin.thread_id).filter(|source| !source.archived);
        let inside = page.shrink2(vec2(PAD, 0.0));
        let row = inside.with_max_y(page.top() + ROW);

        // The way back is at the end of the row, and the name of the other conversation takes what is left.
        let send = meta(set, words.say(SEND), theme.muted);
        let fold =
            Rect::from_min_max(pos2(row.right() - send.size().x - 34.0, row.top() + 4.0), row.max - vec2(0.0, 4.0));
        let door = press(ui, Id::unique("send conclusions"), fold, words.say(SEND), Look::Bare, theme);
        ui.ctx().accesskit_node_builder(door.id, |node| node.set_expanded(self.open));
        if door.clicked() {
            (self.open, self.sent) = (!self.open, false);
        }
        ui.painter().galley(pos2(fold.left() + 8.0, row.center().y - send.size().y / 2.0), send, theme.muted);
        let chevron = set.icon(if self.open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 14.0, theme.muted);
        ui.painter().galley(pos2(fold.right() - 20.0, row.center().y - chevron.size().y / 2.0), chevron, theme.muted);

        let from = meta(set, words.say(FROM), theme.muted);
        let left = row.left() + from.size().x + 8.0;
        let at = pos2(row.left(), row.center().y - from.size().y / 2.0);
        said(ui, "fork", Rect::from_min_size(at, from.size()), from, theme.muted);
        let name = source.map_or(words.say(NOWHERE), |source| &source.title);
        let ink = if source.is_some() { theme.foreground } else { theme.faint };
        let mode = meta(set, words.say(if origin.mode == Memory::Native { NATIVE } else { COPIED }), theme.muted);
        // It goes under the name when both have no room.
        let beside = fold.left() - left - mode.size().x - 48.0;
        let under = beside < 120.0;
        let room = if under { fold.left() - left - 32.0 } else { beside };
        let title = set.line(name, Theme::text(Face::Medium, TEXT_META, ink), room.max(40.0));
        let place = Rect::from_min_size(pos2(left, row.top() + 4.0), vec2(title.size().x + 16.0, ROW - 8.0));
        let id = Id::unique("forked from");
        if let Some(source) = source {
            if press(ui, id, place, name, Look::Bare, theme).on_hover_text(name).clicked() {
                orders.push(Order::Show(Shown::Thread(source.id)));
            }
        } else {
            let off = ui.interact(place, id, Sense::hover());
            off.widget_info(|| WidgetInfo::labeled(Role::Button, false, name));
        }
        ui.painter().galley(place.left_center() + vec2(8.0, -title.size().y / 2.0), title, ink);
        let mut bottom = row.bottom();
        let at = if under { pos2(row.left(), bottom - 4.0) } else { pos2(place.right() + 8.0, row.center().y - 8.0) };
        said(ui, "fork mode", Rect::from_min_size(at, mode.size()), mode, theme.muted);
        bottom += if under { 20.0 } else { 0.0 };
        if self.open {
            let may = view.store.connected && !thread.archived && source.is_some() && !self.waits;
            let place = Rect::from_min_max(pos2(inside.left(), bottom), pos2(inside.right(), page.bottom()));
            let rest = UiBuilder::new().max_rect(place).id_salt("conclusions");
            ui.scope_builder(if may { rest } else { rest.disabled() }, |ui| {
                self.write(ui, view, thread, place, orders)
            });
            // A field that is not drawn yet cannot keep the keyboard.
            if door.clicked() {
                ui.memory_mut(|memory| memory.request_focus(field()));
            }
            bottom += 22.0 + PROSE + 8.0 + 30.0 + 10.0;
        } else if self.sent {
            let sent = meta(set, words.say(SENT), theme.success);
            let place = Rect::from_min_size(pos2(row.left(), bottom - 2.0), sent.size());
            let told = said(ui, "conclusions sent", place, sent, theme.success);
            ui.ctx().accesskit_node_builder(told, |node| node.set_live(Live::Polite));
            bottom += 24.0;
        }
        ui.painter().hline(page.x_range().shrink(1.0), bottom, Theme::hairline(theme.border));
        bottom + 1.0 - page.top()
    }

    fn write(&mut self, ui: &mut Ui, view: &View, thread: &Thread, place: Rect, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let name = meta(set, words.say(CONCLUSIONS), theme.muted);
        ui.painter().galley(place.min, name, theme.muted);
        let around = Rect::from_min_size(place.min + vec2(0.0, 22.0), vec2(place.width(), PROSE));
        let held = ui.memory(|memory| memory.has_focus(field()));
        let edge = if held { theme.composer_focus } else { theme.edge };
        ui.painter().rect(around, RADIUS_MD, theme.surface_2, Theme::hairline(edge), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(around.shrink2(vec2(1.0, 2.0))), |ui| {
            egui::ScrollArea::vertical().id_salt("conclusions").auto_shrink(false).show(ui, |ui| {
                let edit = TextEdit::multiline(&mut self.written).id(field()).char_limit(LONGEST);
                let edit = edit.font(FontId::proportional(TEXT_BODY)).text_color(theme.foreground);
                let edit = edit.frame(Frame::NONE.inner_margin(Margin::symmetric(11, 6)));
                let size = vec2(ui.available_width(), PROSE - 4.0);
                let said = ui.add(edit.desired_width(size.x).min_size(size));
                let text = &self.written;
                let role = Role::MultilineTextInput;
                said.widget_info(|| WidgetInfo { role, ..named(words.say(CONCLUSIONS), text) });
            });
        });
        let middle = around.bottom() + 8.0 + 15.0;
        let count = meta(set, format!("{}/{LONGEST}", self.written.chars().count()), theme.muted);
        let at = Rect::from_min_size(pos2(place.left(), middle - count.size().y / 2.0), count.size());
        said(ui, "conclusions count", at, count, theme.muted);
        let send = words.say(SEND);
        let wide = button_wide(set, send);
        let at = Rect::from_min_size(pos2(place.right() - wide, middle - 15.0), vec2(wide, 30.0));
        let empty = self.written.trim().is_empty();
        let foot = UiBuilder::new().max_rect(at).id_salt("send");
        ui.scope_builder(if empty { foot.disabled() } else { foot }, |ui| {
            if button(ui, set, at, ("conclusions", send), Look::Primary) {
                orders.push(self.send(thread.id));
            }
        });
    }

    fn send(&mut self, thread_id: ThreadId) -> Order {
        let (summary, request_id) = match self.attempt.take() {
            Some(same) if same.0 == self.written => same,
            _ => (self.written.clone(), RequestId::new().to_string()),
        };
        self.attempt = Some((summary.clone(), request_id.clone()));
        self.waits = true;
        let params = MergeBackParams { thread_id, summary, request_id };
        Order::Ask(Ask::of::<MergeBack>(params, move |answer| News::Returned(thread_id, answer.err())))
    }
}

/// Words that are read where they are drawn.
fn said(ui: &Ui, id: &str, place: Rect, galley: Arc<Galley>, ink: Color32) -> Id {
    let told = ui.interact(place, Id::unique(id), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text()));
    ui.painter().galley(place.min, galley.clone(), ink);
    told.id
}

fn field() -> Id {
    Id::unique("conclusions")
}
