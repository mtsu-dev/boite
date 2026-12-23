//! Where a model is chosen: the agents on the left, the models of one on the right, and those a person marked with a star.

use crate::{
    app::{Order, Shown, View},
    chip, choices,
    effort::Levels,
    logo, menu,
    pages::Page,
    sheet::{Look, icon_button, press},
    texts::{CANCEL, CONNECT_PROVIDER, EFFORT, Text},
    theme::{CONTROL_HEAD, Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    AccountId,
    composer::Choice,
    providers::{Model, Provider},
};
use egui::{
    Color32, CornerRadius, FontId, Frame, Id, Key, Margin, Modifiers, Rect, Response, ScrollArea, Sense, StrokeKind,
    TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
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
const FAVORITE: Text = Text("Add to favorites", "Ajouter aux favoris");
const UNFAVORITE: Text = Text("Remove from favorites", "Retirer des favoris");
const NO_FAVORITES: Text =
    Text("Star a model to find it here.", "Mettez une étoile à un modèle pour le retrouver ici.");
const SEARCH_MODELS: Text = Text("Search models", "Rechercher un modèle");
const NO_MODELS: Text = Text("No model matches", "Aucun modèle ne correspond");
const NO_MODELS_AT_ALL: Text = Text(
    "The agent has not listed any models. Refresh to retry.",
    "L'agent n'a renvoyé aucun modèle. Actualisez pour réessayer.",
);
const OLD_MODELS: Text = Text("Older models", "Anciens modèles");
const REFRESH_MODELS: Text = Text("Refresh models", "Actualiser les modèles");
const NO_LEVELS: Text = Text("This model has no effort levels", "Ce modèle n'a pas de niveaux d'effort");
const SWITCH: Text = Text("Switch", "Changer d'agent");
const SIZE: Vec2 = vec2(438.0, 358.0);
const RAIL: f32 = 56.0;
const TILE: f32 = 36.0;
const HEAD: f32 = 47.0;
const LINE: f32 = 34.0;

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

/// A model in a list, and what is said of it there.
struct Entry<'a> {
    agent: &'a Provider,
    id: &'a str,
    name: &'a str,
    /// The model itself, when its agent still has it.
    model: Option<&'a Model>,
    on: bool,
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

    /// The models: those with a star, or those of an agent that answer what is looked for.
    fn list(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (agent, choice): (&Provider, &Choice),
        entered: bool,
        orders: &mut Vec<Order>,
    ) {
        let words = view.set.words;
        let used = choices::model(view.store, choice).map(|model| &model.id);
        if self.starred {
            for star in &view.store.favorites {
                let Some(agent) = view.store.provider(&star.provider_id.0) else {
                    continue;
                };
                let model = agent.models.iter().find(|model| model.id == star.model.id.0);
                let on = agent.id == choice.provider_id && Some(&star.model.id.0) == used;
                self.entry(
                    ui,
                    view,
                    choice,
                    &Entry { agent, id: &star.model.id.0, name: &star.model.name.0, model, on },
                    orders,
                );
            }
            if view.store.favorites.is_empty() {
                note(ui, view, words.say(NO_FAVORITES));
            }
            return;
        }
        let query = self.query.trim().to_lowercase();
        let current = |model: &Model| agent.id == choice.provider_id && Some(&model.id) == used;
        let found =
            |model: &&Model| model.name.to_lowercase().contains(&query) || model.id.to_lowercase().contains(&query);
        let (old, new): (Vec<_>, Vec<_>) =
            agent.models.iter().filter(found).partition(|model| model.legacy && !current(model));
        if entered && let Some(first) = new.first().or(old.first()) {
            self.take(view, choice, agent, first, orders);
            ui.close();
        }
        self.accounts(ui, view, (agent, choice), orders);
        if new.is_empty() && old.is_empty() {
            note(ui, view, if agent.models.is_empty() { words.say(NO_MODELS_AT_ALL) } else { words.say(NO_MODELS) });
        }
        let shown = if self.old || !query.is_empty() { old.len() } else { 0 };
        for model in &new {
            self.entry(
                ui,
                view,
                choice,
                &Entry { agent, id: &model.id, name: &model.name, model: Some(model), on: current(model) },
                orders,
            );
        }
        if !old.is_empty() && query.is_empty() {
            self.old ^= older(ui, view, self.old);
        }
        for model in old.iter().take(shown) {
            self.entry(
                ui,
                view,
                choice,
                &Entry { agent, id: &model.id, name: &model.name, model: Some(model), on: false },
                orders,
            );
        }
    }

    /// A model with its star and, under the one in use, its levels of effort.
    fn entry(&mut self, ui: &mut Ui, view: &View, choice: &Choice, entry: &Entry, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let place = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
        if ui.is_rect_visible(place) {
            let star = pos2(place.right() - 15.0, place.center().y);
            let line = place.with_max_x(place.right() - CONTROL_HEAD);
            let id = ui.scope_id().with((&entry.agent.id, entry.id));
            let pressed = press(ui, id, line, entry.name, Look::Drawn, theme);
            if entry.on || pressed.hovered() || ui.rect_contains_pointer(place) {
                ui.painter().rect_filled(place, RADIUS_SM, if entry.on { theme.accent_soft } else { theme.hover });
            }
            let sign = pos2(place.left() + 15.0, place.center().y);
            if self.starred {
                logo::show(ui, set, &entry.agent.id, &entry.agent.name, sign, 16.0);
            } else if entry.on {
                let check = set.icon(icon::CHECK, 14.0, theme.accent_text);
                ui.painter().galley(sign - check.size() / 2.0, check, theme.accent_text);
            }
            let name = set.line(entry.name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), line.width() - 56.0);
            ui.painter().galley(pos2(place.left() + 30.0, sign.y - name.size().y / 2.0), name, theme.foreground);
            if !entry.on && entry.model.is_some_and(|model| model.effort.is_some()) {
                let zap = set.icon(icon::ZAP, 12.0, theme.muted);
                ui.painter().galley(pos2(line.right() - 14.0, sign.y - zap.size().y / 2.0), zap, theme.muted);
            }
            let marked = view.store.favorite(&entry.agent.id, entry.id);
            let (mark, does) =
                if marked { (icon::STAR_FILLED, words.say(UNFAVORITE)) } else { (icon::STAR, words.say(FAVORITE)) };
            ui.push_id(id, |ui| {
                if icon_button(ui, set, star, mark, 14.0, does, true) {
                    orders.push(Order::Star(entry.agent.id.clone(), entry.id.into(), entry.name.into()));
                }
            });
            if pressed.on_hover_text(entry.id).clicked()
                && let Some(model) = entry.model
            {
                self.take(view, choice, entry.agent, model, orders);
                if self.asks.is_none() {
                    ui.close();
                }
            }
        }
        if let Some(model) = entry.model.filter(|_| entry.on) {
            levels(ui, view, model, choice, orders);
        }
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

/// The levels of effort of the model in use, each a small button.
fn levels(ui: &mut Ui, view: &View, model: &Model, choice: &Choice, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let Some(levels) = Levels::of(model, choice) else {
        return note(ui, view, words.say(NO_LEVELS));
    };
    let line = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
    let middle = line.top() + 15.0;
    let zap = set.icon(icon::ZAP, 12.0, theme.muted);
    ui.painter().galley(pos2(line.left() + 30.0, middle - zap.size().y / 2.0), zap, theme.muted);
    let of = set.line(words.say(EFFORT), Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
    let mut left = line.left() + 46.0 + of.size().x + 8.0;
    ui.painter().galley(pos2(line.left() + 46.0, middle - of.size().y / 2.0), of, theme.muted);
    for (at, level) in levels.all.iter().enumerate() {
        let on = levels.at == Some(at);
        let name = words.level(level);
        let said = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), f32::INFINITY);
        let place = Rect::from_min_size(pos2(left, middle - 13.0), vec2(said.size().x + 20.0, 26.0));
        left = place.right() + 2.0;
        if on {
            ui.painter().rect_filled(place, RADIUS_MD, theme.accent_soft);
        }
        if press(ui, ui.scope_id().with(("level", at)), place, name, Look::Bare, theme).clicked() {
            orders.push(Order::Choose(Choice { effort: Some(level.id.clone()), ..choice.clone() }));
        }
        ui.painter().galley(place.center() - said.size() / 2.0, said, theme.foreground);
    }
}

/// The line that opens and closes the older models.
fn older(ui: &mut Ui, view: &View, open: bool) -> bool {
    let (set, theme, name) = (view.set, view.set.theme, view.set.words.say(OLD_MODELS));
    let place = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    let said = set.line(name, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
    ui.painter().galley(pos2(place.left() + 30.0, place.center().y - said.size().y / 2.0), said, theme.muted);
    let mark = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 14.0, theme.muted);
    ui.painter().galley(pos2(place.right() - 24.0, place.center().y - mark.size().y / 2.0), mark, theme.muted);
    pressed.clicked()
}

fn note(ui: &mut Ui, view: &View, said: &str) {
    let ink = view.set.theme.subtle;
    let said = view.set.text(said, Theme::text(Face::Text, TEXT_META, ink), ui.available_width() - 38.0);
    let place = ui.allocate_response(vec2(ui.available_width(), said.size().y + 12.0), Sense::hover()).rect;
    ui.painter().galley(place.min + vec2(30.0, 4.0), said, Color32::PLACEHOLDER);
}
