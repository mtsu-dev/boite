//! Where a model is chosen: the agents on the left, the models of one on the right, and those a person marked with a star.

mod list;
mod seats;

pub use seats::named;

use crate::{
    app::{Order, Shown, View},
    chip, choices, logo,
    pages::Page,
    phone,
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

pub const SWITCH_TO: Text = Text("Switch this conversation to {}?", "Passer cette conversation à {} ?");
pub const SWITCH_KEEPS: Text = Text(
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
pub const SWITCH: Text = Text("Switch", "Changer d'agent");
const SIZE: Vec2 = vec2(438.0, 358.0);
/// How tall it is on a phone, and how much of the page at most.
const SHEET: (f32, f32) = (496.0, 0.64);
/// The place of the agents, and that of each. On a phone they are a strip over the models.
const RAIL: f32 = 56.0;
const STRIP: f32 = 50.0;
const TILE: f32 = 36.0;
const FINGER: f32 = 44.0;
const HEAD: f32 = 47.0;
#[derive(Clone, Default)]
pub struct Picker {
    /// The agent whose models are shown, when it is not the one in use.
    agent: Option<String>,
    /// The models with a star are shown, whatever their agent. A card opens on them when there are some.
    starred: Option<bool>,
    query: String,
    /// The older models are shown too.
    old: bool,
    /// A choice that begins a new session of another agent, until the person says so.
    asks: Option<Choice>,
    /// The account that a model is taken on, when it is not the one in use.
    account: Option<AccountId>,
    /// The accounts of the agent are unfolded.
    seats: bool,
}

impl Picker {
    /// The card of the control, while it is open. It forgets what was looked for when it closes.
    pub fn under(&mut self, ui: &Ui, view: &View, button: &Response, choice: &Choice, orders: &mut Vec<Order>) {
        if !chip::card(ui, button, "", 0, |ui| self.show(ui, view, choice, orders)) {
            *self = Self::default();
        }
    }

    fn stars(&self) -> bool {
        self.starred == Some(true)
    }

    fn show(&mut self, ui: &mut Ui, view: &View, choice: &Choice, orders: &mut Vec<Order>) {
        let is_phone = phone::is_on(ui.ctx());
        let size = if is_phone {
            vec2(ui.available_width(), SHEET.0.min(ui.ctx().content_rect().height() * SHEET.1))
        } else {
            SIZE
        };
        let card = ui.allocate_response(size, Sense::hover()).rect;
        let store = view.store;
        // The last star that goes leaves the person where they are.
        let has_stars =
            store.favorites.iter().any(|star| store.provider(&star.provider_id.0).is_some_and(|agent| agent.enabled));
        self.starred.get_or_insert(has_stars);
        let agent = self.agent.as_deref().unwrap_or(&choice.provider_id);
        let Some(agent) = store.provider(agent).or_else(|| store.providers.first()) else {
            return;
        };
        let line = Theme::hairline(view.set.theme.border);
        let column = if is_phone {
            let strip = card.with_max_y(card.top() + STRIP);
            self.rail(ui, view, strip, agent, orders);
            ui.painter().hline(card.x_range(), strip.bottom(), line);
            card.with_min_y(strip.bottom() + 1.0)
        } else {
            let rail = card.with_max_x(card.left() + RAIL);
            self.rail(ui, view, rail, agent, orders);
            ui.painter().vline(rail.right(), card.y_range(), line);
            card.with_min_x(rail.right() + 1.0)
        };
        if let Some(asked) = self.asks.clone() {
            return self.confirm(ui, view, column, &asked, orders);
        }
        let head = column.with_max_y(column.top() + if is_phone { HEAD + 13.0 } else { HEAD });
        ui.painter().hline(column.x_range(), head.bottom(), Theme::hairline(view.set.theme.border));
        let chosen = self.head(ui, view, head, (agent, choice));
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
        let is_phone = phone::is_on(ui.ctx());
        let (side, foot) = if is_phone { (FINGER, 2.0 * FINGER + 4.0) } else { (TILE, 2.0 * TILE + 12.0) };
        let tiles = if is_phone {
            rail.with_max_x(rail.right() - foot).shrink2(vec2(4.0, 0.0))
        } else {
            let corners = CornerRadius { nw: RADIUS_LG, sw: RADIUS_LG, ..CornerRadius::ZERO };
            ui.painter().rect_filled(rail, corners, theme.card);
            rail.with_max_y(rail.bottom() - foot).shrink2(vec2(0.0, 4.0))
        };
        ui.scope_builder(UiBuilder::new().max_rect(tiles).id_salt("agents"), |ui| {
            let area = if is_phone { ScrollArea::horizontal() } else { ScrollArea::vertical() };
            area.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                // One after the other: the area itself says which way.
                let way = if is_phone { egui::Direction::LeftToRight } else { egui::Direction::TopDown };
                ui.with_layout(egui::Layout::from_main_dir_and_cross_align(way, egui::Align::Min), |ui| {
                    if is_phone {
                        ui.spacing_mut().item_spacing.x = 0.0;
                    }
                    let tile = |ui: &mut Ui, name: &str, on: bool| {
                        let place = ui
                            .allocate_response(
                                if is_phone { vec2(side + 2.0, STRIP - 6.0) } else { vec2(RAIL, side + 2.0) },
                                Sense::hover(),
                            )
                            .rect;
                        let place = Rect::from_center_size(place.center(), Vec2::splat(side));
                        if on {
                            ui.painter().rect_filled(place, RADIUS_MD, theme.active);
                        }
                        let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
                        (place.center(), pressed.on_hover_text(name).clicked())
                    };
                    if self.stars() || !view.store.favorites.is_empty() {
                        let (center, clicked) = tile(ui, words.say(FAVORITES), self.stars());
                        let mark = set.icon(icon::STAR, 18.0, theme.muted);
                        ui.painter().galley(center - mark.size() / 2.0, mark, theme.muted);
                        if clicked {
                            self.starred = Some(true);
                        }
                    }
                    for one in view.store.offered(&agent.id) {
                        let (center, clicked) = tile(ui, &one.name, !self.stars() && one.id == agent.id);
                        ui.scope(|ui| {
                            ui.multiply_opacity(if one.available { 1.0 } else { 0.45 });
                            logo::show(ui, set, &one.id, &one.name, center, 28.0);
                        });
                        if clicked {
                            *self = Self { agent: Some(one.id.clone()), starred: Some(false), ..Self::default() };
                            orders.push(Order::Models(one.id.clone(), false));
                        }
                    }
                });
            });
        });
        let accounts = Order::Setting(Page::Accounts, None);
        // To take the list again is framed as a button, to add an agent is one more tile.
        for (nth, (mark, size, ink), name, order) in [
            (0.0, (icon::REFRESH, 14.0, theme.muted), words.say(REFRESH_MODELS), Order::Models(agent.id.clone(), true)),
            (1.0, (icon::PLUS, 20.0, theme.subtle), words.say(CONNECT_PROVIDER), accounts),
        ] {
            let center = if is_phone {
                pos2(rail.right() - 4.0 - side / 2.0 - nth * side, rail.top() + (STRIP - 6.0) / 2.0)
            } else {
                pos2(rail.center().x, rail.bottom() - 4.0 - side / 2.0 - nth * (side + 4.0))
            };
            let foot = Rect::from_center_size(center, Vec2::splat(side));
            if nth == 0.0 && !is_phone {
                ui.painter().rect_stroke(foot, RADIUS_MD, Theme::hairline(theme.border), StrokeKind::Inside);
            }
            if press(ui, Id::unique(("rail", mark)), foot, name, Look::Bare, theme).on_hover_text(name).clicked() {
                orders.push(order);
            }
            let mark = set.icon(mark, size, ink);
            ui.painter().galley(foot.center() - mark.size() / 2.0, mark, ink);
        }
    }

    /// The name of the agent, and the field that looks for a model. Says whether the first one found is chosen.
    fn head(&mut self, ui: &mut Ui, view: &View, head: Rect, (agent, choice): (&Provider, &Choice)) -> bool {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let from = pos2(head.left() + 12.0, head.center().y);
        if self.stars() {
            // The arrows go down the list from there, and no letter goes to the box behind.
            let ground = Id::unique("starred models");
            ui.interact(head, ground, Sense::focusable_noninteractive());
            takes_keys(ui, ground);
            let name = set.line(words.say(FAVORITES), Theme::text(Face::Medium, TEXT_BODY, theme.foreground), 180.0);
            ui.painter().galley(from - vec2(0.0, name.size().y / 2.0), name, theme.foreground);
            return false;
        }
        let end = self.named(ui, view, from, (agent, choice));
        let field =
            Rect::from_min_max(pos2(end + 8.0, head.top() + 10.0), pos2(head.right() - 12.0, head.bottom() - 11.0));
        ui.painter().rect(
            field,
            RADIUS_MD,
            theme.surface_2,
            Theme::hairline(theme.surface_2.blend(theme.edge)),
            StrokeKind::Inside,
        );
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
        let line = field.center().y;
        let inside = Rect::from_min_max(pos2(field.left() + 28.0, line - 9.0), pos2(field.right() - 8.0, line + 9.0));
        let entered = ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        ui.place(inside, edit.desired_width(inside.width()));
        takes_keys(ui, id);
        entered
    }

    /// Takes a model. Another agent begins a new session, which a conversation that has begun is asked about first.
    fn take(
        &mut self,
        view: &View,
        choice: &Choice,
        agent: &Provider,
        (id, model, preset): (&str, Option<&Model>, Option<&str>),
        orders: &mut Vec<Order>,
    ) {
        let same = agent.id == choice.provider_id;
        let account = view.store.account(&agent.id).map(|account| account.id);
        let account = self.account.or(if same { Some(choice.account_id) } else { account });
        let Some(account_id) = account else { return };
        // An alias effort wins when the model offers it; otherwise the current effort stays when it fits.
        let levels = model.and_then(|model| model.effort.as_ref()).map(|known| &known.levels);
        let has = |level: &String| levels.is_some_and(|levels| levels.iter().any(|one| one.id == *level));
        let current = choices::model(view.store, choice)
            .and_then(|known| choices::chosen_effort(known, choice))
            .or(choice.effort.as_deref())
            .map(str::to_string);
        let effort = preset.map(str::to_string).filter(has).or_else(|| current.filter(has));
        let provider_id = agent.id.clone();
        let taken =
            Choice { provider_id, account_id, model: Some(id.into()), effort, speed: Some(None), ..choice.clone() };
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
        // A reader hears what it is before the buttons.
        for (what, at, said) in [("switch", inside.min, &title), ("what a switch keeps", below, &body)] {
            phone::says(ui, what, Rect::from_min_size(at, said.size()), said.text());
        }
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

/// The keyboard goes there from the box behind the card, or from what is gone.
fn takes_keys(ui: &Ui, to: Id) {
    let is_free = ui.memory(|memory| memory.focused()).is_none_or(|focused| focused == crate::composer::field());
    // On a phone the keyboard would rise over the models.
    if is_free && !phone::is_on(ui.ctx()) {
        ui.memory_mut(|memory| memory.request_focus(to));
    }
}
