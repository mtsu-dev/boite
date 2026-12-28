//! What is left of the model in use, in a card at the foot of the list, for who pinned it there.

use crate::{
    app::{Order, Shown, View},
    choices,
    limits::{self, pace::Pace, reads::State},
    logo,
    pages::{Page, limits as page},
    sheet::{icon_button, turning},
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::{
    accounts::{Quota, Window},
    composer::Choice,
};
use egui::{Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};

const TITLE: Text = Text("Model quotas", "Quotas du modèle");
const EMPTY: Text =
    Text("No quota reading for this model provider.", "Aucun quota disponible pour le fournisseur de ce modèle.");
const HEAD: f32 = 38.0;
const ACCOUNT: f32 = 22.0;
const WINDOW: f32 = 20.0;
const AFTER: f32 = 8.0;
const MOST: f32 = 320.0;

/// Draws it at the bottom of this place. Gives what is left over it.
pub fn show(ui: &mut Ui, view: &View, area: Rect, orders: &mut Vec<Order>) -> Rect {
    limits::reads::see(ui.ctx(), limits::reads::PINNED);
    let rows = rows(view);
    let said = view.set.text(view.set.words.say(EMPTY), meta(view.set.theme, false), area.width() - 40.0);
    let rest: f32 = if rows.is_empty() { said.size().y + 10.0 } else { rows.iter().map(|row| tall(row)).sum() };
    let most = MOST.min(area.height() * 0.4);
    let place = Rect::from_min_max(pos2(area.left(), area.bottom() - (HEAD + rest + 8.0).min(most) - 4.0), area.max);
    let card = place.with_max_y(place.bottom() - 4.0).shrink2(vec2(8.0, 0.0));
    ui.painter().rect_filled(card, RADIUS_LG, view.set.theme.card);
    let inside = card.shrink(4.0);
    ui.scope_builder(UiBuilder::new().max_rect(inside).id_salt("pinned"), |ui| {
        ui.set_clip_rect(card.intersect(ui.clip_rect()));
        head(ui, view, inside.with_max_y(inside.top() + HEAD), rows.first().copied(), orders);
        let list = inside.with_min_y(inside.top() + HEAD);
        ui.scope_builder(UiBuilder::new().max_rect(list).id_salt("rows"), |ui| {
            ui.set_clip_rect(list);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if rows.is_empty() {
                    let room = ui.allocate_exact_size(vec2(ui.available_width(), rest), Sense::hover()).0;
                    ui.painter().galley(room.min + vec2(4.0, 0.0), said, view.set.theme.muted);
                }
                for row in &rows {
                    ui.push_id(&row.account_id, |ui| account(ui, view, row));
                }
            });
        });
    });
    area.with_max_y(place.top())
}

fn tall(row: &Quota) -> f32 {
    ACCOUNT + WINDOW * row.limits.windows.len() as f32 + AFTER
}

fn meta(theme: &Theme, strong: bool) -> egui::TextFormat {
    let (face, ink) = if strong { (Face::Medium, theme.foreground) } else { (Face::Text, theme.muted) };
    Theme::text(face, TEXT_META, ink)
}

fn head(ui: &Ui, view: &View, place: Rect, first: Option<&Quota>, orders: &mut Vec<Order>) {
    let (set, words, middle) = (view.set, view.set.words, place.center().y);
    let mark = pos2(place.left() + 13.0, middle);
    let name = match first {
        Some(row) => {
            logo::show(ui, set, &row.provider_id, &row.provider_name, mark, 18.0);
            &*row.provider_name
        }
        None => {
            let gauge = set.icon(icon::GAUGE, 16.0, set.theme.muted);
            ui.painter().galley(mark - gauge.size() / 2.0, gauge, set.theme.muted);
            words.say(TITLE)
        }
    };
    let title = Theme::text(Face::Title, TEXT_TITLE, set.theme.foreground);
    let title = set.line(name, title, place.width() - 90.0);
    let at = pos2(place.left() + 30.0, middle - title.size().y / 2.0);
    ui.painter().galley(at, title, set.theme.foreground);
    let open = crate::sheet::press(
        ui,
        ui.scope_id().with("page"),
        place.with_max_x(place.right() - 62.0),
        words.say(TITLE),
        crate::sheet::Look::Drawn,
        set.theme,
    );
    if open.clicked() {
        orders.push(Order::Setting(Page::Limits, None));
    }
    let end = pos2(place.right() - 16.0, middle);
    let is_busy = view.store.limits.is_busy();
    if turning(ui, set, end - vec2(30.0, 0.0), (icon::REFRESH, 13.0), words.say(limits::AGAIN), is_busy) {
        orders.push(limits::reads::refresh());
    }
    if icon_button(ui, set, end, icon::PIN_OFF, 14.0, words.say(page::UNPIN), true) {
        orders.push(Order::Set("window.pinned", false.into()));
    }
}

fn account(ui: &mut Ui, view: &View, row: &Quota) {
    let room = ui.allocate_exact_size(vec2(ui.available_width(), tall(row)), Sense::hover()).0;
    let room = room.with_min_x(room.left() + 4.0).with_max_x(room.right() - 8.0);
    let name = if row.label.trim().is_empty() { &row.provider_name } else { view.set.words.account(&row.label) };
    let said = view.set.line(name, meta(view.set.theme, true), room.width());
    let at = pos2(room.left(), room.top() + (ACCOUNT - said.size().y) / 2.0);
    let read = ui.interact(Rect::from_min_size(at, said.size()), ui.scope_id().with(&row.account_id), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
    ui.painter().galley(at, said, view.set.theme.foreground);
    let state = view.store.limits.state(row);
    for (nth, one) in row.limits.windows.iter().enumerate() {
        let top = room.top() + ACCOUNT + WINDOW * nth as f32;
        window(ui, view, Rect::from_min_size(pos2(room.left(), top), vec2(room.width(), WINDOW)), (name, one), state);
    }
}

/// The name of a window, a track, and how much is left. When it opens again and how fast it goes are in its tooltip.
fn window(ui: &Ui, view: &View, line: Rect, (account, window): (&str, &Window), state: State) {
    let (set, words) = (view.set, view.set.words);
    let (label, middle) = (words.window(&window.label), line.center().y);
    let amount = words.share(limits::left(window));
    let amount = words.either(format!("{amount}%"), format!("{amount} %"));
    let ink = limits::tone::Tone::shown(window, state).text(set.theme);
    let amount = set.line(amount, Theme::text(Face::Text, TEXT_META, ink), 60.0);
    let room = line.width() - 48.0 - 20.0;
    let name = set.line(&label, meta(set.theme, false), room * 0.47);
    ui.painter().galley(pos2(line.left(), middle - name.size().y / 2.0), name, set.theme.muted);
    let from = line.left() + room * 0.47 + 10.0;
    let track = Rect::from_min_max(pos2(from, middle - 2.0), pos2(line.right() - 58.0, middle + 2.0));
    limits::bar(ui, set, track, window, &format!("{account} {label}"), state);
    let at = pos2(line.right() - amount.size().x, middle - amount.size().y / 2.0);
    ui.painter().galley(at, amount, ink);
    let mut resets = limits::resets(words, window);
    if let Some(said) = Pace::shown(window, state).and_then(|pace| pace.said(words, false)) {
        resets = format!("{resets} · {said}");
    }
    ui.interact(line, ui.scope_id().with((account, &window.id)), Sense::hover()).on_hover_text(resets);
}

/// The accounts that the model in use draws from: those of its agent, or those of the gateway that answers for it.
fn rows<'a>(view: &View<'a>) -> Vec<&'a Quota> {
    let store = view.store;
    let choice = match view.shown {
        Shown::Thread(thread) => store.thread(thread).map(choices::of),
        _ => choices::first(store),
    };
    let Some(choice) = choice else { return Vec::new() };
    let source = page::setup(store).filter(|proxy| proxy.enabled).and_then(|proxy| {
        let protocol = store.provider(&choice.provider_id).map_or("", |agent| &agent.protocol);
        upstream(&choice, protocol, proxy.is_douane())
    });
    let is_of_it = |quota: &&Quota| match &source {
        Some(source) => quota.gateway.is_some() && Some(&quota.provider_id) == source.as_ref(),
        None => quota.gateway.is_none() && quota.provider_id == choice.provider_id,
    };
    limits::shown(store).into_iter().filter(is_of_it).collect()
}

/// What the gateway answers for this choice with: nothing when it does not, and no name when it is not known.
fn upstream(choice: &Choice, protocol: &str, is_douane: bool) -> Option<Option<String>> {
    let named = choice.model.as_deref().unwrap_or_default().trim().to_lowercase();
    let mut route = &*named;
    while let Some(rest) = route.strip_prefix("douane/").or(route.strip_prefix("cliproxyapi/")) {
        route = rest;
    }
    let agent = &*choice.provider_id;
    let own = match (protocol, agent) {
        ("claude-sdk", _) => Some("claude"),
        ("codex-appserver", _) => Some("codex"),
        (_, "grok" | "antigravity") if is_douane => Some(agent),
        (_, "opencode" | "opencode-v2") if route.len() < named.len() => None,
        _ => return None,
    };
    if let Some((source, _)) = route.split_once('/') {
        return Some(Some(source.into()));
    }
    let word = route.split(|letter: char| !letter.is_ascii_alphabetic()).next().unwrap_or_default();
    Some(match word {
        "claude" | "opus" | "sonnet" | "haiku" => Some("claude".into()),
        "gpt" | "codex" => Some("codex".into()),
        "gemini" => Some("antigravity".into()),
        "grok" => Some("grok".into()),
        "" => own.map(Into::into),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::upstream;
    use api::composer::Choice;
    use api::threads::PermissionMode;

    #[test]
    fn a_model_says_whose_limits_it_draws_from() {
        let of = |agent: &str, protocol: &str, model: Option<&str>| {
            let choice = Choice {
                provider_id: agent.into(),
                account_id: "acc_00000000000000000001".parse().expect("an id"),
                permission_mode: PermissionMode::Default,
                model: model.map(Into::into),
                effort: None,
                speed: None,
            };
            upstream(&choice, protocol, true)
        };
        let from = |name: &str| Some(Some(name.to_string()));
        assert_eq!(of("claude", "claude-sdk", None), from("claude"));
        assert_eq!(of("claude", "claude-sdk", Some("douane/gpt-6")), from("codex"));
        assert_eq!(of("claude", "claude-sdk", Some("openrouter/anthropic/claude")), from("openrouter"));
        assert_eq!(of("opencode", "opencode", Some("gpt-6")), None);
        assert_eq!(of("opencode", "opencode", Some("douane/gemini-4")), from("antigravity"));
        assert_eq!(of("pi", "pi", Some("gpt-6")), None);
    }
}
