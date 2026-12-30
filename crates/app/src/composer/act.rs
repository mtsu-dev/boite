//! What Enter and the button at the end of the box do: to answer, to stop, to run a command, or to send.

use super::{
    Composer,
    buttons::{DECLINE_SEND, disc, round, worded},
    cold::{Cold, Wish},
};
use crate::{
    app::{Order, View},
    asks::answers,
    commands,
    drafts::{Instead, Written},
    sheet::{Look, spinner},
    store::{Conversation, Request},
    texts::{ANSWER, SEND, STOP, Text},
    theme::icon,
};
use api::{messages::Decision, permissions, threads::ThreadStatus};
use egui::{Pos2, Ui, vec2};

const WAITING_FIRST: Text = Text(
    "Send or remove the queued messages before replacing a sent message.",
    "Envoyez ou retirez les messages en attente avant de remplacer un message envoyé.",
);

const ONGOING: Text = Text(
    "Element references cannot be used with /goal or /loop. Send a regular message or remove the references.",
    "Les références ne sont pas disponibles avec /goal ou /loop. Envoyez un message ordinaire ou retirez les références.",
);

/// Whether what is said again and again names something of a page, which it cannot.
fn is_mixed(written: &Written) -> bool {
    let is_ongoing = ["/goal", "/loop"].iter().any(|own| written.text.trim_start().starts_with(own));
    is_ongoing && !written.points.all().is_empty()
}

/// Whether what waits to be sent goes at once, in the place of what runs. An agent that waits for the person is not
/// stopped for it.
pub(super) fn goes_now(view: &View, written: &Written) -> bool {
    let waits = view.thread().is_some_and(|thread| thread.status == ThreadStatus::Waiting);
    !written.queued.is_empty() && !waits && view.store.connected
}

impl Composer {
    /// Whether Enter sends what is in the box to the agent as a prompt: it answers nothing, changes nothing that was sent
    /// and is no command of this window.
    pub fn is_prompt(&self, view: &View) -> bool {
        let Some(written) = self.drafts.get(view.shown) else { return false };
        let asked = view.shown.thread().and_then(|thread| self.asked(view.store, thread));
        let own =
            || commands::read(view, &written.text, !written.queued.is_empty()).filter(|_| written.files.is_empty());
        asked.is_none() && written.instead.is_none() && !is_mixed(written) && own().is_none()
    }

    /// The button at the end of the box, and what it or Enter asks for: to answer, to stop or to send.
    pub(super) fn act(
        &mut self,
        ui: &Ui,
        view: &View,
        asked: Option<&Request>,
        (end, entered): (Pos2, bool),
        orders: &mut Vec<Order>,
    ) {
        let View { set, store, shown, .. } = *view;
        let entered = self.presses(view, asked, entered);
        let picks = shown.thread().filter(|_| entered && asked.and_then(Request::question).is_none());
        let picks = picks.and_then(|thread| self.picks(store, thread));
        let written = self.drafts.of(shown);
        if let Some(Request::Question(asked)) = asked {
            // A file that is on its way is waited for.
            let picked = self.asked.picked(asked.id);
            let ready = written.is_ready() && written.is_kept() || (written.is_empty() && !picked.is_empty());
            let ready = ready && !self.asked.is_going(asked.id);
            let pressed = worded(ui, set, end, set.words.say(ANSWER), ready.then_some(Look::Primary));
            if ready && (pressed || entered) {
                orders.push(answers::written(asked, picked.to_vec(), shown, written.answer()));
                self.asked.answered(asked.thread_id, asked.id);
                self.asked.goes(asked.id);
            }
            return;
        }
        // With nothing else to send, Enter sends what is picked on the card.
        if let Some(picks) = picks.filter(|_| written.is_empty() && written.instead.is_none()) {
            return orders.push(picks);
        }
        let own = commands::read(view, &written.text, !written.queued.is_empty()).filter(|_| written.files.is_empty());
        if let Some(own) = own {
            if round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), true) || entered {
                if own.is_ok() {
                    written.leave();
                }
                orders.push(own.unwrap_or_else(Order::Say));
            }
            return;
        }
        if store.open.as_ref().and_then(Conversation::running).is_some() && written.is_empty() {
            if round(ui, set, end, icon::SQUARE, set.words.say(STOP), false) {
                orders.push(Order::Stop);
            }
            return;
        }
        let ready = written.is_ready();
        if let Some(Instead::Sent(message, going)) = &mut written.instead {
            if (round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), ready) || entered) && ready && !*going {
                if written.queued.is_empty() {
                    *going = true;
                    orders.push(Order::Replace(*message));
                } else {
                    orders.push(Order::Say(WAITING_FIRST));
                }
            }
            return;
        }
        if let Some(Request::Permission(asked)) = asked.filter(|_| ready) {
            // Refused, with what to do in its place.
            if worded(ui, set, end, set.words.say(DECLINE_SEND), Some(Look::Outline)) || entered {
                let (request_id, decision) = (asked.id, Decision::Deny);
                orders.push(Order::tell::<permissions::Answer>(permissions::AnswerParams {
                    request_id,
                    decision,
                    always: false,
                    scope: None,
                }));
                orders.push(Order::Send(shown, written.leave().into(), true));
            }
            return;
        }
        if ready && is_mixed(written) {
            if round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), true) || entered {
                orders.push(Order::Say(ONGOING));
            }
            return;
        }
        // It waits with its files for a machine that is away. What leaves no trace is written down nowhere.
        let ready = ready || !view.store.connected && !shown.is_private() && written.can_wait();
        let ready = ready && self.cold.is_none();
        let sends = round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), ready) || entered;
        if sends && ready {
            if let Some(cold) = Cold::of(store, shown, written) {
                return orders.push(Order::Cold(Wish::Weigh(cold.into())));
            }
            orders.push(Order::Send(shown, written.leave().into(), false));
        } else if sends {
            self.presses(view, asked, true);
        }
        if self.is_pressed(shown) {
            let half = disc(ui.ctx()) / 2.0;
            spinner(ui, end - vec2(half, 0.0), half + 2.0, set.theme.accent);
        }
    }
}
