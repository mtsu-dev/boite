//! The accounts of an agent that has several: the one in use is beside its name, which unfolds them.

use super::Picker;
use crate::{
    app::{Order, View},
    menu,
    pages::Page,
    sheet::{Look, press},
    store::Store,
    texts::{SIGN_IN_AGAIN, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    AccountId,
    accounts::{Account, AccountStatus},
    composer::Choice,
    providers::Provider,
};
use egui::{Id, Pos2, Rect, Ui, pos2, vec2};

const ACCOUNT: Text = Text("Account", "Compte");
const SWITCH_ACCOUNT: Text = Text("Switch account", "Changer de compte");
/// The most that the name of an agent and that of an account take of the head, which keeps its field.
const MOST: [f32; 2] = [150.0, 110.0];

/// The account to name beside a model: one that is not the agent's own login, of an agent that has several.
pub fn named<'a>(store: &'a Store, provider: &str, account: AccountId) -> Option<&'a Account> {
    let mut own = store.accounts.iter().filter(|one| one.provider_id == provider);
    let several = own.clone().count() > 1;
    own.find(|one| several && one.id == account && one.isolation_dir.is_some())
}

impl Picker {
    /// The account its models are taken on.
    fn seat(&self, view: &View, agent: &Provider, choice: &Choice) -> Option<AccountId> {
        let used = (agent.id == choice.provider_id).then_some(choice.account_id);
        self.account.or(used).or_else(|| view.store.account(&agent.id).map(|account| account.id))
    }

    /// The name of the agent from a point on. With several accounts it says which, and unfolds them. Says where it ends.
    pub(super) fn named(&mut self, ui: &Ui, view: &View, from: Pos2, (agent, choice): (&Provider, &Choice)) -> f32 {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let name = set.line(&agent.name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), MOST[0]);
        let mut end = from.x + name.size().x;
        let several = view.store.accounts.iter().filter(|one| one.provider_id == agent.id).count() > 1;
        if several {
            let seat = self.seat(view, agent, choice).and_then(|seat| named(view.store, &agent.id, seat));
            let said = seat.map(|seat| words.account(&seat.label));
            let line = said.map(|said| {
                set.line(format!("\u{b7} {said}"), Theme::text(Face::Text, TEXT_META, theme.muted), MOST[1])
            });
            let beside = line.as_ref().map_or(0.0, |line| line.size().x + 5.0);
            let place = Rect::from_min_max(pos2(from.x - 6.0, from.y - 15.0), pos2(end + beside + 25.0, from.y + 15.0));
            let told = [Some(&*agent.name), said, Some(words.say(SWITCH_ACCOUNT))].into_iter().flatten();
            let told = told.collect::<Vec<_>>().join(", ");
            let pressed = press(ui, Id::unique("accounts of the agent"), place, &told, Look::Drawn, theme);
            ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(self.seats));
            if pressed.hovered() || self.seats {
                ui.painter().rect_filled(place, RADIUS_MD, theme.hover);
            }
            if let Some(line) = line {
                ui.painter().galley(pos2(end + 5.0, from.y - line.size().y / 2.0), line, theme.muted);
            }
            let mark = if self.seats { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
            let mark = set.icon(mark, 14.0, theme.muted);
            ui.painter().galley(pos2(place.right() - 20.0, from.y - mark.size().y / 2.0), mark, theme.muted);
            self.seats ^= pressed.on_hover_text(words.say(SWITCH_ACCOUNT)).clicked();
            end = place.right();
        }
        ui.painter().galley(from - vec2(0.0, name.size().y / 2.0), name, theme.foreground);
        end
    }

    /// The accounts, once unfolded. That of the agent in use is taken at once. One that is signed out leads to where it
    /// signs in.
    pub(super) fn accounts(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (agent, choice): (&Provider, &Choice),
        orders: &mut Vec<Order>,
    ) {
        if !self.seats {
            return;
        }
        let words = view.set.words;
        let now = self.seat(view, agent, choice);
        menu::head(ui, view.set, words.say(ACCOUNT));
        for account in view.store.accounts.iter().filter(|account| account.provider_id == agent.id) {
            let on = Some(account.id) == now;
            let out = account.status == AccountStatus::Unauthenticated;
            let about = out.then_some(words.say(SIGN_IN_AGAIN));
            if !menu::choice(ui, view.set, on, words.account(&account.label), about) {
                continue;
            }
            self.seats = false;
            if out {
                orders.push(Order::Setting(Page::Accounts, None));
            } else if !on {
                self.account = Some(account.id);
                if agent.id == choice.provider_id {
                    orders.push(Order::Choose(Choice { account_id: account.id, ..choice.clone() }));
                }
            }
        }
        menu::rule(ui, view.set);
    }
}
