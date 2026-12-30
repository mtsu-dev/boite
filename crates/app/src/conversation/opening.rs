//! A conversation on its way: the outline of one, for the page not to look empty, or why it does not come.

use super::{Timeline, goes, wide};
use crate::{
    app::{Order, Shown},
    form::{CONTROL, button, button_wide},
    motion::{Arrival, arrive},
    said,
    sheet::{Look, Setter, meta},
    store::Store,
    texts::{RETRY, Text},
    theme::{Face, RADIUS_BUBBLE, TEXT_BODY, Theme},
    words::Words,
};
use api::{Problem, ThreadId, code};
use egui::{Id, Rect, Role, Sense, Ui, WidgetInfo, accesskit::Live, pos2, vec2};

const OPENING: Text = Text("Loading the conversation", "Chargement de la conversation");
const NOT_OPENED: Text = Text("This conversation did not open", "Cette conversation ne s'est pas ouverte");
const NOT_THERE: Text = Text("It is no longer on this machine.", "Elle n'est plus sur cette machine.");
/// One that comes sooner shows no outline, in seconds.
const QUIET: f64 = 0.2;
/// How wide the words are that say why it does not come.
const WHY: f32 = 420.0;

/// Why a conversation could not be read, in the words of its machine. Nothing when it is not there.
pub struct NotOpened(Option<String>);

impl From<Problem> for NotOpened {
    fn from(problem: Problem) -> Self {
        Self((problem.code != code::NOT_FOUND).then_some(problem.message))
    }
}

impl From<String> for NotOpened {
    fn from(why: String) -> Self {
        Self(Some(why))
    }
}

impl NotOpened {
    pub const fn is_gone(&self) -> bool {
        self.0.is_none()
    }

    pub fn said(self, words: &Words) -> String {
        self.0.unwrap_or_else(|| words.say(NOT_THERE).into())
    }

    /// Says it where the conversation would be, with a way to ask once more.
    fn show(&self, ui: &Ui, set: &Setter, thread: ThreadId, orders: &mut Vec<Order>) {
        let (theme, view) = (set.theme, ui.max_rect());
        let why = self.0.as_deref().unwrap_or_else(|| set.words.say(NOT_THERE));
        let title = Theme::text(Face::Title, TEXT_BODY, theme.foreground);
        let title = set.line(set.words.say(NOT_OPENED), title, view.width() - 48.0);
        let said = set.text(why, Theme::text(Face::Text, TEXT_BODY, theme.muted), (view.width() - 48.0).min(WHY));
        let again = set.words.say(RETRY);
        let tall = title.size().y + 6.0 + said.size().y + 16.0 + CONTROL;
        let mut top = view.center().y - tall / 2.0;
        for (what, line, under) in [("title", title, 6.0), ("why", said, 16.0)] {
            let place = Rect::from_center_size(pos2(view.center().x, top + line.size().y / 2.0), line.size());
            let told = ui.interact(place, Id::unique(("not opened", what)), Sense::hover());
            told.widget_info(|| WidgetInfo::labeled(Role::Label, true, line.text()));
            ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Polite));
            top = place.bottom() + under;
            ui.painter().galley(place.min, line, theme.foreground);
        }
        let place = vec2(button_wide(set, again), CONTROL);
        let place = Rect::from_center_size(pos2(view.center().x, top + CONTROL / 2.0), place);
        if button(ui, set, place, (again, again), Look::Outline) {
            orders.push(Order::Reopen(thread));
        }
    }
}

impl Timeline {
    /// Draws it once it was waited for long enough. What the person just sent there is known already, and what begins with
    /// it has nothing else.
    pub fn wait(&mut self, ui: &Ui, set: &Setter, store: &Store, shown: Shown, orders: &mut Vec<Order>) {
        if let Some(since) = goes(ui.ctx(), store) {
            let view = ui.max_rect();
            let width = wide(ui, view);
            let sheet = said::going(set, &store.going, (width, self.wave), true);
            let at = pos2(view.center().x - width / 2.0, view.top() + said::TOP);
            let id = ui.scope_id().with("goes");
            return arrive((ui.ctx(), ui.layer_id()), Arrival::SAID, since, || sheet.draw(ui, id, at, orders));
        }
        let Some(thread) = shown.thread() else { return };
        if let Some((_, why)) = self.refused.as_ref().filter(|(of, _)| *of == thread) {
            return why.show(ui, set, thread, orders);
        }
        let now = ui.input(|input| input.time);
        let since = self.since(thread, now);
        if now - since < QUIET {
            return ui.ctx().request_repaint_after_secs((QUIET - now + since) as f32);
        }
        let (theme, view) = (set.theme, ui.max_rect());
        let width = (view.width() - 48.0).min(Theme::column(ui.ctx()));
        let (left, right) = (view.center().x - width / 2.0, view.center().x + width / 2.0);
        let end = view.bottom() - 44.0;
        // They fade out over the words.
        let shape = |rect: Rect, corners: u8| {
            let ink = theme.active.gamma_multiply(((end - rect.bottom()) / 96.0).clamp(0.0, 1.0));
            ui.painter().rect_filled(rect, corners, ink);
        };
        let mut top = view.top() + 20.0;
        while top < end {
            let wide = (width * 0.46).min(340.0);
            shape(Rect::from_min_max(pos2(right - wide, top), pos2(right, top + 44.0)), RADIUS_BUBBLE);
            top += 68.0;
            for lines in [&[0.92, 0.84, 0.58][..], &[0.92, 0.4]] {
                for part in lines {
                    shape(Rect::from_min_size(pos2(left, top), vec2(width * part, 12.0)), 6);
                    top += 24.0;
                }
                top += 12.0;
            }
        }
        let said = meta(set, set.words.say(OPENING), theme.muted);
        let place = Rect::from_center_size(pos2(view.center().x, view.bottom() - 22.0), said.size());
        let told = ui.interact(place, Id::unique("opening"), Sense::hover());
        told.widget_info(|| WidgetInfo::labeled(Role::Label, true, set.words.say(OPENING)));
        ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Polite));
        ui.painter().galley(place.min, said, theme.muted);
    }

    fn since(&mut self, thread: ThreadId, now: f64) -> f64 {
        match self.waits {
            Some((of, since)) if of == thread => since,
            _ => {
                self.waits = Some((thread, now));
                now
            }
        }
    }
}
