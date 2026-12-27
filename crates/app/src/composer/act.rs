//! What Enter and the button at the end of the box do: to answer, to stop, to run a command, or to send.

use super::{
    Composer,
    buttons::{DECLINE_SEND, round, worded},
    cold::{Cold, Wish},
};
use crate::{
    app::{Order, View},
    asks::answers,
    commands,
    drafts::Instead,
    sheet::Look,
    store::{Conversation, Request},
    texts::{ANSWER, SEND, STOP, Text},
    theme::icon,
};
use api::{messages::Decision, permissions};
use egui::{Pos2, Ui};

const WAITING_FIRST: Text = Text(
    "Send or remove the queued messages before replacing a sent message.",
    "Envoyez ou retirez les messages en attente avant de remplacer un message envoyé.",
);

const ONGOING: Text = Text(
    "Element references cannot be used with /goal or /loop. Send a regular message or remove the references.",
    "Les références ne sont pas disponibles avec /goal ou /loop. Envoyez un message ordinaire ou retirez les références.",
);

impl Composer {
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
        let written = self.drafts.of(shown);
        if let Some(Request::Question(asked)) = asked {
            // A file that is on its way is waited for.
            let ready = written.is_ready() && written.is_kept() || (written.is_empty() && !self.picked.1.is_empty());
            let pressed = worded(ui, set, end, set.words.say(ANSWER), ready.then_some(Look::Primary));
            if ready && (pressed || entered) {
                orders.push(answers::written(asked, self.picked.1.clone(), shown, written.answer()));
            }
            return;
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
        let is_ongoing = ["/goal", "/loop"].iter().any(|own| written.text.trim_start().starts_with(own));
        if ready && is_ongoing && !written.points.all().is_empty() {
            if round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), true) || entered {
                orders.push(Order::Say(ONGOING));
            }
            return;
        }
        let ready = ready && self.cold.is_none();
        if (round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), ready) || entered) && ready {
            if let Some(cold) = Cold::of(store, shown, written) {
                return orders.push(Order::Cold(Wish::Weigh(cold.into())));
            }
            orders.push(Order::Send(shown, written.leave().into(), false));
        }
    }
}
