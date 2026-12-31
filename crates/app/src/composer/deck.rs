//! The card of a question at the head of the box. Folded it is one line, and what is written is a message as any other.

use super::{Composer, field};
use crate::{
    app::{Shown, View},
    asks,
    mochis::approval,
    sheet::{Look, Setter, Sheet, press},
    texts::{FOLD_QUESTION, Text, UNFOLD_QUESTION},
    theme::{Face, TEXT_TITLE, Theme, icon, pad},
};
use api::{
    ThreadId,
    questions::{Question, told},
};
use egui::{Align2, Color32, Context, Id, Pos2, Rect, Ui, Vec2, pos2, vec2};

const SET_ASIDE: Text = Text("Fold the question and write a message", "Replier la question et écrire un message");
/// How high it is once folded.
const FOLDED: f32 = 52.0;

/// How the question over the box stands.
pub(super) struct State<'a> {
    /// The options chosen so far.
    pub picked: &'a [String],
    pub folded: bool,
    /// The box answers it.
    pub answers: bool,
    /// It is where a message is replaced, and answers nothing until then.
    pub replaces: bool,
}

/// The card, whole or folded, and what explains the question on it.
pub(super) fn card(view: &View, asked: &Question, state: &State, width: f32) -> (Sheet, Option<asks::Body>) {
    if state.folded {
        return (line(view.set, &told::head(&asked.text), width), None);
    }
    let card = approval::show(view, asked, width)
        .or_else(|| asks::decision::show(view, asked, width))
        .map(|card| (card, None))
        .or_else(|| asks::setting::show(view, asked, width));
    let chosen = (state.picked, state.answers, state.replaces);
    let whole = || asks::question(view.set, asked, by(view, asked), chosen, width);
    // A question says by itself who asks it.
    let under = |(card, body): (Sheet, Option<asks::Body>)| {
        let Some(of) = by(view, asked) else { return (card, body) };
        let (mut sheet, down) = (asks::by(view.set, of, width), vec2(0.0, asks::BY));
        sheet.place(&card, down);
        (sheet, body.map(|asks::Body { sheet, room }| asks::Body { sheet, room: room.translate(down) }))
    };
    let (mut card, body) = card.map_or_else(whole, under);
    card.about(Id::unique(asked.id));
    (card, body)
}

/// Whether it is no card of another kind.
pub fn is_plain(asked: &Question) -> bool {
    asked.setting.is_none() && asked.agent_setting.is_none() && asked.decision.is_none() && asked.mail_access.is_none()
}

/// One of a subagent says whose it is.
fn by<'a>(view: &View<'a>, asked: &Question) -> Option<&'a api::threads::Thread> {
    view.store.thread(asked.thread_id).filter(|_| Shown::Thread(asked.thread_id) != view.shown)
}

fn line(set: &Setter, asked: &str, width: f32) -> Sheet {
    let (theme, mut sheet) = (set.theme, Sheet::default());
    let middle = FOLDED / 2.0;
    sheet.fill(Rect::from_center_size(pos2(pad::SIGN, middle), Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
    let asked = set.line(asked, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), width - pad::WORDS - 48.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(pad::WORDS, middle), asked);
    let rule = Rect::from_min_size(pos2(pad::IN, FOLDED - 1.0), vec2(width - 2.0 * pad::IN, 1.0));
    sheet.fill(rule, 0, theme.border, Color32::TRANSPARENT);
    sheet.size = vec2(width, FOLDED);
    sheet
}

impl Composer {
    /// Whether the question over the box of a conversation is folded.
    pub fn is_folded(&self, thread: ThreadId) -> bool {
        self.asked.is_folded(thread)
    }

    /// Goes to the box, to write there.
    pub fn reply(&self, ctx: &Context) {
        ctx.memory_mut(|memory| memory.request_focus(field()));
    }

    /// The button at the end of its first line, on a card that begins at `from`.
    pub(super) fn fold(
        &mut self,
        ui: &Ui,
        view: &View,
        (thread, asked, answers): (ThreadId, &Question, bool),
        (from, width): (Pos2, f32),
    ) {
        let (set, folded) = (view.set, self.is_folded(thread));
        let top = match folded {
            true => FOLDED / 2.0,
            false if by(view, asked).is_some() => asks::BY + asks::FIRST,
            false => asks::FIRST,
        };
        let (mark, name) = match folded {
            true => (icon::CHEVRON_DOWN, UNFOLD_QUESTION),
            false if answers => (icon::CHEVRON_UP, SET_ASIDE),
            false => (icon::CHEVRON_UP, FOLD_QUESTION),
        };
        let place = Rect::from_center_size(from + vec2(width - pad::SIGN, top), Vec2::splat(32.0));
        let name = set.words.say(name);
        let pressed = press(ui, field().with("fold"), place, name, Look::Bare, set.theme).on_hover_text(name);
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(!folded));
        let mark = set.icon(mark, 16.0, set.theme.muted);
        ui.painter().galley(place.center() - mark.size() / 2.0, mark, set.theme.muted);
        if pressed.clicked() {
            self.asked.fold((thread, asked.id), !folded);
        }
    }
}
