//! What keeps a conversation from running, beside the model it runs on: its account is signed out, or its agent is
//! turned off. Each is the way out of it.

use crate::{
    app::{Order, View},
    chip::{Chip, Sign},
    pages::Page,
    texts::{SIGN_IN_AGAIN, TURNED_OFF, Text},
    theme::{Theme, icon},
};
use api::{accounts::AccountStatus, composer::Choice, providers};
use egui::Response;

const SIGNED_OUT: Text = Text("{} is signed out", "{} n'est plus connecté");
const TURN_ON: Text = Text("Turn on", "Activer");
const IS_OFF: Text = Text(
    "{} is turned off. Turn it on, or pick another model, to continue this conversation.",
    "{} est désactivé. Activez-le, ou choisissez un autre modèle, pour continuer cette conversation.",
);
const IS_KEPT_OFF: Text = Text(
    "{} is turned off on this machine. Pick another model to continue this conversation.",
    "{} est désactivé sur cette machine. Choisissez un autre modèle pour continuer cette conversation.",
);

pub(super) struct Held {
    agent: String,
    way: Way,
    said: &'static str,
    about: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    SignIn,
    TurnOn,
    /// A rule of the machine has it so.
    None,
}

/// What holds back a conversation of this choice.
pub(super) fn of(view: &View, choice: &Choice) -> Option<Held> {
    let (store, words) = (view.store, view.set.words);
    let agent = store.provider(&choice.provider_id)?;
    let held = |way, said, about| {
        Some(Held { agent: agent.id.clone(), way, said: words.say(said), about: words.fill(about, &agent.name) })
    };
    if !agent.enabled {
        return if agent.policy.is_none() {
            held(Way::TurnOn, TURN_ON, IS_OFF)
        } else {
            held(Way::None, TURNED_OFF, IS_KEPT_OFF)
        };
    }
    let account = store.accounts.iter().find(|account| account.id == choice.account_id)?;
    if account.status == AccountStatus::Unauthenticated { held(Way::SignIn, SIGN_IN_AGAIN, SIGNED_OUT) } else { None }
}

impl Held {
    pub(super) fn chip(&self, theme: &Theme) -> Chip<'_> {
        let sign = match self.way {
            Way::SignIn => icon::KEY,
            Way::TurnOn => icon::PLUG,
            Way::None => icon::BAN,
        };
        Chip {
            sign: Sign::Icon(sign, None),
            of: None,
            value: self.said,
            alone: self.said,
            with: None,
            holds: true,
            ink: theme.live,
            name: format!("{}: {}", self.said, self.about),
            hint: self.about.clone(),
            card: false,
        }
    }

    pub(super) fn act(&self, pressed: &Response, orders: &mut Vec<Order>) {
        match self.way {
            Way::None => {
                pressed.ctx.accesskit_node_builder(pressed.id, |node| node.set_disabled());
            }
            Way::SignIn if pressed.clicked() => {
                crate::pages::accounts::open(&pressed.ctx, &self.agent);
                orders.push(Order::Setting(Page::Accounts, None));
            }
            Way::TurnOn if pressed.clicked() => {
                let params = providers::SetEnabledParams { provider_id: self.agent.clone(), enabled: true };
                orders.push(Order::tell::<providers::SetEnabled>(params));
            }
            _ => {}
        }
    }
}
