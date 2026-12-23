//! Where a model is chosen: the agents on the left, the models of one on the right, and those a person marked with a star.

mod list;

use crate::{
    app::{Order, Shown, View},
    chip, logo, menu,
    pages::Page,
    sheet::{Look, press},
    texts::{CANCEL, CONNECT_PROVIDER, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    AccountId,
    composer::Choice,
    providers::{Model, Provider},
};
use egui::{
    CornerRadius, FontId, Frame, Id, Key, Margin, Modifiers, Rect, Response, ScrollArea, Sense, StrokeKind, TextEdit,
    Ui, UiBuilder, Vec2, pos2, vec2,
};

const SWITCH_TO: Text = Text("Switch this conversation to {}?", "Passer cette conversation à {} ?");
const SWITCH_KEEPS: Text = Text(
    "{} starts a new session that receives about 20K tokens of this conversation: its last compaction summary, or \
     excerpts of the opening, then the latest exchanges. The rest stays in the history, but {} does not read it. \
     Nothing is compacted.",
    "{} démarre une nouvelle session qui reçoit environ 20 000 jetons de cette conversation : son dernier résumé de \
     compaction, ou des extraits du début, puis les derniers échanges. Le reste reste dans l'historique, mais {} ne le \
     lit pas. Rien n'est compacté.",
);
const FAVORITES: Text = Text("Favorites", "Favoris");
const SEARCH_MODELS: Text = Text("Search models", "Rechercher un modèle");
const REFRESH_MODELS: Text = Text("Refresh models", "Actualiser les modèles");
const SWITCH: Text = Text("Switch", "Changer d'agent");
const SIZE: Vec2 = vec2(438.0, 358.0);
const RAIL: f32 = 56.0;
const TILE: f32 = 36.0;
const HEAD: f32 = 47.0;
#[derive(Default)]
pub struct Picker {
    /// The agent whose models are shown, when it is not the one in use.
    agent: Option<String>,
    /// The models with a star are shown, whatever their agent.
    starred: bool,
    query: String,
    /// The older models are shown too.
    old: bool,
    /// A choice that begins a new session of another agent, until the person says so.
    asks: Option<Choice>,
    /// The account that a model is taken on, when it is not the one in use.
    account: Option<AccountId>,
}

impl Picker {
    /// The card of the control, while it is open. It forgets what was looked for when it closes.
    pub fn under(
        &mut self,
        ui: &Ui,
        view: &View,
        button: &Response,
        (top, choice): (f32, &Choice),
        orders: &mut Vec<Order>,
    ) {
        if !chip::card(ui, button, top, 0, |ui| self.show(ui, view, choice, orders)) {
            *self = Self::default();
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, choice: &Choice, orders: &mut Vec<Order>) {
        let card = ui.allocate_response(SIZE, Sense::hover()).rect;
        let store = view.store;
        let agent = self.agent.as_deref().unwrap_or(&choice.provider_id);
        let Some(agent) = store.provider(agent).or_else(|| store.providers.first()) else {
            return;
        };
        let rail = card.with_max_x(card.left() + RAIL);
        self.rail(ui, view, rail, agent, orders);
        let column = card.with_min_x(rail.right() + 1.0);
        ui.painter().vline(rail.right(), card.y_range(), Theme::hairline(view.set.theme.border));
        if let Some(asked) = self.asks.clone() {
            return self.confirm(ui, view, column, &asked, orders);
        }
        let head = column.with_max_y(column.top() + HEAD);
        ui.painter().hline(column.x_range(), head.bottom(), Theme::hairline(view.set.theme.border));
        let chosen = self.head(ui, view, head, agent);
        let list = column.with_min_y(head.bottom() + 1.0);
        ui.scope_builder(UiBuilder::new().max_rect(list).id_salt("models"), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                Frame::NONE.inner_margin(6).show(ui, |ui| self.list(ui, view, (agent, choice), chosen, orders));
            });
        });
    }

    /// The agents, with the way to read their models again at the foot.
    fn rail(&mut self, ui: &mut Ui, view: &View, rail: Rect, agent: &Provider, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let corners = CornerRadius { nw: RADIUS_LG, sw: RADIUS_LG, ..CornerRadius::ZERO };
        ui.painter().rect_filled(rail, corners, theme.card);
        let tiles = rail.with_max_y(rail.bottom() - 2.0 * TILE - 12.0).shrink2(vec2(0.0, 4.0));
        ui.scope_builder(UiBuilder::new().max_rect(tiles).id_salt("agents"), |ui| {
            ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(
                ui,
                |ui| {
                    let tile = |ui: &mut Ui, name: &str, on: bool| {
                        let place = ui.allocate_response(vec2(RAIL, TILE + 2.0), Sense::hover()).rect;
                        let place = Rect::from_center_size(place.center(), Vec2::splat(TILE));
                        if on {
                            ui.painter().rect_filled(place, RADIUS_MD, theme.active);
                        }
                        let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
                        (place.center(), pressed.on_hover_text(name).clicked())
                    };
                    if self.starred || !view.store.favorites.is_empty() {
                        let (center, clicked) = tile(ui, words.say(FAVORITES), self.starred);
                        let mark = set.icon(icon::STAR, 18.0, theme.muted);
                        ui.painter().galley(center - mark.size() / 2.0, mark, theme.muted);
                        self.starred |= clicked;
                    }
                    for one in view.store.offered(&agent.id) {
                        let (center, clicked) = tile(ui, &one.name, !self.starred && one.id == agent.id);
                        ui.scope(|ui| {
                            ui.multiply_opacity(if one.available { 1.0 } else { 0.45 });
                            logo::show(ui, set, &one.id, &one.name, center, 28.0);
                        });
                        if clicked {
                            *self = Self { agent: Some(one.id.clone()), ..Self::default() };
                            orders.push(Order::Models(one.id.clone(), false));
                        }
                    }
                },
            );
        });
        for (nth, mark, name, order) in [
            (0.0, icon::REFRESH, words.say(REFRESH_MODELS), Order::Models(agent.id.clone(), true)),
            (1.0, icon::PLUS, words.say(CONNECT_PROVIDER), Order::Setting(Page::Accounts, None)),
        ] {
            let middle = rail.bottom() - 4.0 - TILE / 2.0 - nth * (TILE + 4.0);
            let foot = Rect::from_center_size(pos2(rail.center().x, middle), Vec2::splat(TILE));
            ui.painter().rect_stroke(foot, RADIUS_MD, Theme::hairline(theme.border), StrokeKind::Inside);
            if press(ui, Id::unique(("rail", mark)), foot, name, Look::Bare, theme).on_hover_text(name).clicked() {
                orders.push(order);
            }
            let mark = set.icon(mark, 14.0, theme.muted);
            ui.painter().galley(foot.center() - mark.size() / 2.0, mark, theme.muted);
        }
    }

    /// The name of the agent, and the field that looks for a model. Says whether the first one found is chosen.
    fn head(&mut self, ui: &mut Ui, view: &View, head: Rect, agent: &Provider) -> bool {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let name = if self.starred { words.say(FAVORITES) } else { &agent.name };
        let name = set.line(name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), 180.0);
        let left = head.left() + 12.0;
        ui.painter().galley(pos2(left, head.center().y - name.size().y / 2.0), name.clone(), theme.foreground);
        if self.starred {
            return false;
        }
        let field = Rect::from_min_max(
            pos2(left + name.size().x + 8.0, head.top() + 10.0),
            pos2(head.right() - 12.0, head.bottom() - 11.0),
        );
        ui.painter().rect(field, RADIUS_MD, theme.background, Theme::hairline(theme.border), StrokeKind::Inside);
        let mark = set.icon(icon::SEARCH, 13.0, theme.muted);
        ui.painter().galley(pos2(field.left() + 9.0, field.center().y - mark.size().y / 2.0), mark, theme.muted);
        let id = Id::unique("model search");
        let edit = TextEdit::singleline(&mut self.query)
            .id(id)
            .hint_text(words.say(SEARCH_MODELS))
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(FontId::proportional(TEXT_META))
            .text_color(theme.foreground);
        let inside = Rect::from_min_max(pos2(field.left() + 28.0, field.top() + 4.0), field.max - vec2(8.0, 4.0));
        let entered = ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        ui.place(inside, edit.desired_width(inside.width()));
        if ui.memory(|memory| memory.focused()).is_none_or(|focused| focused == crate::composer::field()) {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        entered
    }

    /// The accounts of an agent that has several. That of the agent in use is taken at once.
    fn accounts(&mut self, ui: &mut Ui, view: &View, (agent, choice): (&Provider, &Choice), orders: &mut Vec<Order>) {
        let own: Vec<_> = view.store.accounts.iter().filter(|account| account.provider_id == agent.id).collect();
        if own.len() < 2 {
            return;
        }
        let same = agent.id == choice.provider_id;
        let now = self.account.or(same.then_some(choice.account_id)).unwrap_or(own[0].id);
        for account in own {
            let name = view.set.words.account(&account.label);
            if menu::choice(ui, view.set, account.id == now, name, None) && account.id != now {
                self.account = Some(account.id);
                if same {
                    orders.push(Order::Choose(Choice { account_id: account.id, ..choice.clone() }));
                }
            }
        }
        menu::rule(ui, view.set);
    }

    /// Takes a model. Another agent begins a new session, which a conversation that has begun is asked about first.
    fn take(&mut self, view: &View, choice: &Choice, agent: &Provider, model: &Model, orders: &mut Vec<Order>) {
        let same = agent.id == choice.provider_id;
        let account = view.store.account(&agent.id).map(|account| account.id);
        let account = self.account.or(if same { Some(choice.account_id) } else { account });
        let Some(account_id) = account else { return };
        // The effort stays when the other model has it.
        let has =
            |level: &String| model.effort.as_ref().is_some_and(|known| known.levels.iter().any(|one| one.id == *level));
        let (provider_id, effort) = (agent.id.clone(), choice.effort.clone().filter(has));
        let taken = Choice {
            provider_id,
            account_id,
            model: Some(model.id.clone()),
            effort,
            speed: Some(None),
            ..choice.clone()
        };
        if same || !matches!(view.shown, Shown::Thread(_)) {
            orders.push(Order::Choose(taken));
        } else {
            self.asks = Some(taken);
        }
    }

    /// What another agent will know of the conversation, before it takes it.
    fn confirm(&mut self, ui: &mut Ui, view: &View, column: Rect, asked: &Choice, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let inside = column.shrink(16.0);
        let agent = view.store.agent(&asked.provider_id);
        let title = set.text(
            words.fill(SWITCH_TO, agent),
            Theme::text(Face::Title, TEXT_BODY, theme.foreground),
            inside.width(),
        );
        let body =
            set.text(words.fill(SWITCH_KEEPS, agent), Theme::text(Face::Text, TEXT_META, theme.subtle), inside.width());
        let below = inside.min + vec2(0.0, title.size().y + 8.0);
        let mut right = inside.right();
        for (name, look) in [(words.say(SWITCH), Look::Primary), (words.say(CANCEL), Look::Outline)] {
            let ink = if look == Look::Primary { theme.accent_ink } else { theme.foreground };
            let said = set.line(name, Theme::text(Face::Medium, TEXT_BODY, ink), f32::INFINITY);
            let size = said.size() + vec2(26.0, 11.0);
            let place = Rect::from_min_size(pos2(right - size.x, below.y + body.size().y + 16.0), size);
            if press(ui, ui.scope_id().with(name), place, name, look, theme).clicked() {
                self.asks = None;
                if look == Look::Primary {
                    orders.push(Order::Choose(asked.clone()));
                    ui.close();
                }
            }
            ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
            right = place.left() - 8.0;
        }
        ui.painter().galley(inside.min, title, theme.foreground);
        ui.painter().galley(below, body, theme.subtle);
    }
}
