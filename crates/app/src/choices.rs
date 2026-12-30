//! The row under the box: what the next prompt runs on, and the cards that change it.

mod held;

use crate::{
    app::{Order, View},
    chip::{self, Chip, Sign},
    effort::{self, Levels, speed},
    menu,
    models::{self, Picker},
    sheet::{Look, press},
    store::Store,
    texts::{EFFORT, MODEL, PERMISSION, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    accounts::{Account, AccountStatus},
    composer::Choice,
    providers::Model,
    threads::{PermissionMode, Thread},
};
use egui::{Color32, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

const PICKER: Text = Text("Provider and model", "Fournisseur et modèle");
const EFFORT_HINT: Text = Text(
    "How long the agent thinks before it answers: higher is slower and uses more quota.",
    "Le temps de réflexion de l'agent avant sa réponse : plus haut, c'est plus lent et plus de quota consommé.",
);
const STANDARD_SPEED: Text = Text("Standard speed", "Vitesse normale");

/// What a person can choose, the most open first. The others are only shown where they were chosen before.
const MODES: [PermissionMode; 4] =
    [PermissionMode::Yolo, PermissionMode::BypassPermissions, PermissionMode::AcceptEdits, PermissionMode::Default];

/// Its sign, its name, and what an agent does in it.
pub const fn told(mode: PermissionMode) -> (char, Text, Text) {
    match mode {
        PermissionMode::Yolo => (
            icon::LOCK_OPEN,
            Text("No limits", "Sans limite"),
            Text("Approves every request, even the risky ones", "Approuve tout, même ce qui est risqué"),
        ),
        PermissionMode::BypassPermissions => (
            icon::PLAY,
            Text("Auto", "Auto"),
            Text("Runs all but what the agent flags as risky", "Lance tout, sauf ce que l'agent juge risqué"),
        ),
        PermissionMode::AcceptEdits => (
            icon::FILE_PEN,
            Text("Edit freely", "Modifier librement"),
            Text("Edits files freely, asks before commands", "Modifie librement, demande avant les commandes"),
        ),
        PermissionMode::Default => (
            icon::HAND,
            Text("Ask first", "Demander"),
            Text("Reads freely, asks before edits and commands", "Lit librement, demande avant d'écrire ou d'exécuter"),
        ),
        PermissionMode::Plan => (
            icon::LIST_CHECKS,
            Text("Plan", "Plan"),
            Text("Plans only, changes nothing", "Planifie seulement, ne change rien"),
        ),
        PermissionMode::DontAsk => (
            icon::BAN,
            Text("Auto-deny", "Tout refuser"),
            Text("Refuses anything that needs asking", "Refuse tout ce qui demanderait une autorisation"),
        ),
    }
}

/// What a conversation runs on.
pub fn of(thread: &Thread) -> Choice {
    Choice {
        provider_id: thread.provider_id.clone(),
        account_id: thread.account_id,
        permission_mode: thread.permission_mode,
        model: thread.model.clone(),
        effort: thread.effort.clone(),
        speed: Some(thread.speed.clone()),
    }
}

/// The same agent, on something else.
pub fn put(thread: &mut Thread, choice: Choice) {
    (thread.model, thread.effort) = (choice.model, choice.effort);
    (thread.speed, thread.permission_mode) = (choice.speed.flatten(), choice.permission_mode);
}

/// What a new conversation runs on until the person chooses: what the last one did, or the first agent that can. One
/// that is off, or whose accounts are all signed out, never is. What a conversation may do since it began is its own: the
/// next one may only what the last one did when it began.
pub fn first(store: &Store) -> Option<Choice> {
    let signed = |account: &&Account| account.status != AccountStatus::Unauthenticated;
    let can = |id: &str| store.provider(id).is_some_and(|agent| agent.enabled && agent.available);
    if let Some(last) = store.last().filter(|last| can(&last.provider_id)) {
        let own = store.accounts.iter().filter(signed).find(|account| account.id == last.account_id);
        if let Some(account) = own.or_else(|| store.account(&last.provider_id).filter(signed)) {
            let choice = of(last);
            let permission_mode = store.mode.unwrap_or(choice.permission_mode);
            return Some(Choice { account_id: account.id, permission_mode, ..choice });
        }
    }
    // One that is signed in goes before one that may be, and the agent that only repeats comes last.
    let ready = store.providers.iter().filter(|agent| store.is_ready(agent) && agent.protocol != "echo");
    let others = store.providers.iter().filter(|agent| can(&agent.id));
    let account = ready.chain(others).find_map(|agent| store.account(&agent.id).filter(signed))?;
    Some(Choice {
        provider_id: account.provider_id.clone(),
        account_id: account.id,
        permission_mode: store.mode.unwrap_or_default(),
        model: None,
        effort: None,
        speed: None,
    })
}

/// The model of a choice: the one it names, or the one its agent takes by itself.
pub fn model<'a>(store: &'a Store, choice: &Choice) -> Option<&'a Model> {
    let models = &store.provider(&choice.provider_id)?.models;
    match choice.model.as_deref() {
        Some(id) => api::providers::resolve(models, id).map(|(model, _)| model),
        None => models.iter().find(|model| model.default),
    }
}

/// The effort of a choice: the one it names, or the one carried by a folded alias of `model`.
pub fn chosen_effort<'a>(model: &'a Model, choice: &'a Choice) -> Option<&'a str> {
    choice.effort.as_deref().or_else(|| {
        let id = choice.model.as_deref()?;
        model.aliases.iter().find(|alias| alias.id == id)?.effort.as_deref()
    })
}

/// The name of a level of effort, when an agent that is known has it.
pub fn effort(words: &Words, store: &Store, id: &str) -> String {
    let models = store.providers.iter().flat_map(|provider| &provider.models);
    let mut levels = models.filter_map(|model| model.effort.as_ref()).flat_map(|effort| &effort.levels);
    levels.find(|level| level.id == id).map_or(id, |level| words.level(level)).into()
}

/// The three of them from a point on, in that room of a box that wide.
pub fn show(
    ui: &Ui,
    view: &View,
    choice: &Choice,
    picker: &mut Picker,
    (at, room): (Pos2, (f32, f32)),
    orders: &mut Vec<Order>,
) {
    let (set, words, theme) = (view.set, view.set.words, view.set.theme);
    if !view.store.asked.contains(&choice.provider_id) && view.store.account(&choice.provider_id).is_some() {
        orders.push(Order::Models(choice.provider_id.clone(), false));
    }
    let known = model(view.store, choice);
    let agent = view.store.agent(&choice.provider_id);
    let name = known.map_or(agent, |model| &model.name);
    // Which login runs it, when it is not the agent's own.
    let seat = models::named(view.store, &choice.provider_id, choice.account_id);
    let seat = seat.map(|account| words.account(&account.label));
    let mut chips = vec![Chip {
        sign: Sign::Logo { provider: &choice.provider_id, name: agent },
        of: None,
        value: name,
        alone: name,
        with: seat,
        holds: true,
        ink: theme.muted,
        name: format!("{}: {name}{}", words.say(MODEL), seat.map(|seat| format!(", {seat}")).unwrap_or_default()),
        hint: words.say(PICKER).into(),
        card: true,
    }];
    let held = held::of(view, choice);
    chips.extend(held.iter().map(|held| held.chip(theme)));
    let levels = known.and_then(|model| Levels::of(model, choice));
    let tier = known.and_then(|model| speed(model, choice));
    let fast = tier.is_some_and(|(_, on)| on);
    let level = match (&levels, tier) {
        (Some(levels), _) => Some(levels.name(view, levels.at)),
        (None, Some((speed, true))) => Some(words.level(speed)),
        (None, Some((_, false))) => Some(words.say(STANDARD_SPEED)),
        (None, None) => None,
    };
    // French writes it small after the name of what it sets.
    let said = level.map(|level| if words.french { level.to_lowercase() } else { level.into() }).unwrap_or_default();
    if let Some(level) = level {
        let bolt = if fast { (icon::ZAP_FILLED, Some(theme.accent_text)) } else { (icon::ZAP, None) };
        chips.push(Chip {
            sign: Sign::Icon(bolt.0, bolt.1),
            of: levels.is_some().then_some(words.say(EFFORT)),
            value: if levels.is_some() { &said } else { level },
            alone: level,
            with: None,
            holds: false,
            ink: theme.muted,
            name: format!("{}: {level}", words.say(EFFORT)),
            hint: format!("{}: {level}. {}", words.say(EFFORT), words.say(EFFORT_HINT)),
            card: true,
        });
    }
    let mode = choice.permission_mode;
    let open = matches!(mode, PermissionMode::Yolo | PermissionMode::BypassPermissions);
    let ink = if open { theme.foreground } else { theme.muted };
    let (sign, name, line) = told(mode);
    let name = words.say(name);
    chips.push(Chip {
        sign: Sign::Icon(sign, None),
        of: None,
        value: name,
        alone: name,
        with: None,
        holds: false,
        ink,
        name: format!("{}: {}", words.say(PERMISSION), name),
        hint: format!("{}: {}", name, words.say(line)),
        card: true,
    });
    let mut pressed = chip::row(ui, set, &chips, at, room);
    if let Some(held) = &held {
        held.act(&pressed.remove(1), orders);
    }
    picker.under(ui, view, &pressed[0], choice, orders);
    if let (Some(model), Some(button)) = (known.filter(|_| level.is_some()), pressed.get(1)) {
        effort::card(ui, view, button, model, choice, orders);
    }
    if let Some(button) = pressed.last() {
        chip::card(ui, button, words.say(PERMISSION), 6, |ui| {
            for one in MODES {
                if permission(ui, view, one, one == mode) {
                    orders.push(Order::Choose(Choice { permission_mode: one, ..choice.clone() }));
                    ui.close();
                }
                ui.add_space(4.0);
            }
        });
    }
}

/// One way to answer what an agent asks, with what the agent then does.
fn permission(ui: &mut Ui, view: &View, mode: PermissionMode, on: bool) -> bool {
    let wide = menu::wide(ui, 388.0);
    let (set, theme) = (view.set, view.set.theme);
    let (sign, name, line) = told(mode);
    let name = set.words.say(name);
    let line = set.text(set.words.say(line), Theme::text(Face::Text, TEXT_META, theme.subtle), wide - 88.0);
    let place = ui.allocate_response(vec2(wide, 43.0 + line.size().y), Sense::hover()).rect;
    if on {
        ui.painter().rect_filled(place, RADIUS_SM, theme.hover);
    }
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    menu::walk(ui, &pressed);
    pressed.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    let icon = set.icon(sign, 16.0, theme.muted);
    ui.painter().galley(pos2(place.left() + 12.0, place.center().y - 8.0), icon, Color32::PLACEHOLDER);
    let title = set.line(name, Theme::text(Face::Title, TEXT_BODY, theme.foreground), wide);
    ui.painter().galley(pos2(place.left() + 41.0, place.top() + 9.5), title, theme.foreground);
    ui.painter().galley(pos2(place.left() + 41.0, place.top() + 33.0), line, theme.subtle);
    if on {
        let check = set.icon(icon::CHECK, 14.0, theme.accent_text);
        let end = Rect::from_center_size(pos2(place.right() - 20.0, place.center().y), check.size());
        ui.painter().galley(end.min, check, theme.accent_text);
    }
    pressed.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::AccountId;
    use serde_json::{from_value, json};

    /// The agent that a new conversation runs on, among these: whether each is on and there, and how its account is.
    fn first_of(agents: &[(&str, bool, bool, &str)]) -> Option<String> {
        let account = |(id, .., status): &(&str, bool, bool, &str)| {
            from_value(json!({
                "id": AccountId::new(), "providerId": id, "label": id, "isolationDir": null, "status": status,
                "identity": null, "createdAt": 0,
            }))
        };
        let agent = |(id, enabled, available, _): &(&str, bool, bool, &str)| {
            from_value(json!({
                "id": id, "name": id, "shortName": id, "protocol": id, "available": available, "enabled": enabled,
                "models": [],
            }))
        };
        let store = Store {
            accounts: agents.iter().map(account).collect::<Result<_, _>>().unwrap(),
            providers: agents.iter().map(agent).collect::<Result<_, _>>().unwrap(),
            ..Store::default()
        };
        first(&store).map(|choice| choice.provider_id)
    }

    #[test]
    fn a_new_conversation_runs_on_an_agent_that_is_on_and_signed_in() {
        let echo = ("echo", true, true, "ok");
        let of = |agents: &[_]| first_of(agents);
        assert_eq!(of(&[echo, ("one", false, true, "ok"), ("two", true, true, "ok")]).as_deref(), Some("two"));
        assert_eq!(of(&[("one", true, true, "unauthenticated"), ("two", true, true, "ok")]).as_deref(), Some("two"));
        assert_eq!(of(&[("one", true, true, "unknown"), ("two", true, true, "ok")]).as_deref(), Some("two"));
        assert_eq!(of(&[("one", true, true, "unknown")]).as_deref(), Some("one"), "its account may do");
        assert_eq!(of(&[("one", true, false, "ok"), ("two", true, true, "unauthenticated")]), None);
        assert_eq!(of(&[("one", true, false, "ok"), echo]).as_deref(), Some("echo"));
    }
}
