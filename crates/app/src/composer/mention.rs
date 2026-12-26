//! A conversation named in the message, for its agent to read: from its menu, or dragged onto the box.

use super::{Composer, buttons::ADD_TO_MESSAGE, field, field::put_caret};
use crate::{
    app::{Order, Shown, View},
    menu,
    texts::Text,
    theme::icon,
};
use api::{ThreadId, threads::Thread};
use egui::{Context, DragAndDrop, Rect, Ui};

pub const DROP: Text = Text("Drop on the message box", "Déposez sur la zone de message");

/// Whether what is on screen has a box this conversation can be named in.
pub fn takes(view: &View, thread: ThreadId) -> bool {
    let has_box = !matches!(view.shown, Shown::Activity | Shown::Incidents | Shown::Settings(_));
    has_box && view.shown.thread() != Some(thread)
}

fn name(thread: &Thread) -> String {
    let title = thread.title.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{} ({title})", thread.id)
}

/// The line of its menu.
pub fn offer(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    if takes(view, thread.id) && menu::item(ui, view.set, icon::AT, view.set.words.say(ADD_TO_MESSAGE)) {
        orders.push(Order::Mention(name(thread)));
    }
}

/// Whether a conversation is over the box, or held elsewhere. It is named once it is let go of here.
pub(super) fn aimed(ui: &Ui, view: &View, place: Rect, orders: &mut Vec<Order>) -> Option<bool> {
    let held = DragAndDrop::payload::<ThreadId>(ui.ctx()).filter(|held| takes(view, **held))?;
    let over = ui.ctx().pointer_interact_pos().is_some_and(|pointer| place.contains(pointer));
    if over && ui.input(|input| input.pointer.any_released()) {
        orders.extend(view.store.thread(*held).map(|thread| Order::Mention(name(thread))));
    }
    Some(over)
}

impl Composer {
    /// Names a file or a conversation where the caret is, for the person to go on from there.
    pub fn mention(&mut self, ctx: &Context, shown: Shown, what: &str) {
        let written = self.drafts.of(shown);
        let at = field::caret(ctx);
        let byte = written.text.char_indices().nth(at).map_or(written.text.len(), |(byte, _)| byte);
        let before = &written.text[..byte];
        let space = if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
        let named = format!("{space}@{what} ");
        written.text.insert_str(byte, &named);
        written.typed(ctx.input(|input| input.time));
        // The box takes this caret for its own, whatever it had before.
        self.had = Some((shown, false));
        put_caret(ctx, at.min(written.text.chars().count()) + named.chars().count());
        ctx.memory_mut(|memory| memory.request_focus(field()));
    }
}
