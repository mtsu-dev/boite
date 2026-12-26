//! A machine of the group: the name and the sign it has in this window, how it is reached, and what it does for the
//! others.

use super::{OURS, machines::REMOVE, others::NAME, reach, table::value};
use crate::{
    app::Order,
    form::{CONTROL, Field, Form, sure_sign, sure_sign_wide},
    kept::Nickname,
    menu,
    mochis::MOCHIS,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::group::{Group, HomeParams, Machine, MachineParams, Remove, SetBotsHome, SetSettingsHome};
use egui::{Rect, Role, Sense, WidgetInfo, pos2, vec2};
use serde_json::Value;

const ICON: Text = Text("Machine icon", "Icône de la machine");
pub const LAST_SEEN: Text = Text("Last seen {}", "Dernière connexion {}");
const SETTINGS: Text = Text("Settings", "Paramètres");
const SETTINGS_HINT: Text = Text(
    "The other machines follow the settings of this one: conversations, resources, keyboard and brain switches. A setting changed on another machine stays there and gets a star.",
    "Les autres machines suivent les réglages de celle-ci\u{a0}: conversations, ressources, clavier et options du brain. Un réglage changé sur une autre machine y reste et prend une étoile.",
);
const MOCHIS_HINT: Text = Text(
    "Hosts new mochis and the Contacts mochi, the group's one entry for contacts. Mochis made before stay where they are; move one from its settings.",
    "Accueille les nouveaux mochis et le mochi Contacts, la seule entrée du groupe pour les contacts. Les mochis déjà créés restent où ils sont\u{a0}; déplacez-en un depuis ses réglages.",
);
const NOT_SHARED: Text = Text("Not shared", "Non partagés");
const MOST: usize = 80;

/// What a machine can look like, by the name that `window.json` keeps.
const SIGNS: [(&str, char, Text); 17] = [
    ("desktop", icon::MONITOR, Text("Desktop", "Ordinateur fixe")),
    ("laptop", icon::LAPTOP, Text("Laptop", "Portable")),
    ("phone", icon::PHONE, Text("Phone", "Téléphone")),
    ("tablet", icon::TABLET, Text("Tablet", "Tablette")),
    ("apple", icon::APPLE, Text("Mac", "Mac")),
    ("server", icon::SERVER, Text("Server", "Serveur")),
    ("rack", icon::RACK, Text("Server rack", "Baie")),
    ("nas", icon::DRIVE, Text("NAS", "NAS")),
    ("database", icon::DATABASE, Text("Database", "Base de données")),
    ("cloud", icon::CLOUD, Text("Cloud", "Cloud")),
    ("cpu", icon::CPU, Text("Processor", "Processeur")),
    ("router", icon::ROUTER, Text("Router", "Routeur")),
    ("terminal", icon::TERMINAL, Text("Terminal", "Terminal")),
    ("bot", icon::BOT, Text("Bot", "Bot")),
    ("gamepad", icon::GAMEPAD, Text("Game console", "Console")),
    ("tv", icon::TV, Text("TV", "Télé")),
    ("house", icon::HOUSE, Text("Home", "Maison")),
];

/// What a person made of a machine in this window.
fn nickname(form: &Form, id: &str) -> Nickname {
    value(&form.view, "window.machines")
        .get(id)
        .cloned()
        .and_then(|one| serde_json::from_value(one).ok())
        .unwrap_or_default()
}

/// The name a machine goes by in this window.
fn called(form: &Form, one: &Machine) -> String {
    Some(nickname(form, &one.core_id).name).filter(|name| !name.is_empty()).unwrap_or_else(|| one.name.clone())
}

fn sign(nickname: &Nickname, os: Option<&str>) -> char {
    let chosen = SIGNS.iter().find(|(name, ..)| *name == nickname.icon);
    let own = match os {
        Some("macos") => icon::APPLE,
        Some("linux") => icon::SERVER,
        _ => icon::MONITOR,
    };
    chosen.map_or(own, |(_, sign, _)| *sign)
}

/// Keeps it under the key of the machine. One that says nothing is not kept.
fn keep(form: &mut Form, id: &str, nickname: &Nickname) {
    let mut all = value(&form.view, "window.machines").as_object().cloned().unwrap_or_default();
    if *nickname == Nickname::default() {
        all.remove(id);
    } else {
        all.insert(id.into(), serde_json::to_value(nickname).unwrap_or_default());
    }
    form.orders.push(Order::Set("window.machines", Value::Object(all)));
}

pub fn machine(form: &mut Form, group: &Group, one: &Machine) {
    let words = form.view.set.words;
    let is_own = one.core_id == group.own;
    let under = if is_own {
        [Some(words.say(OURS).to_string()), reach::own(form, one)]
    } else {
        [one.addresses.first().cloned(), one.last_seen_at.map(|at| words.fill(LAST_SEEN, words.moment(at)))]
    };
    let under = under.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    form.part(&one.core_id, true, |form| {
        row(form, one, &under, is_own);
        if is_own {
            reach::own_wall(form, one);
        }
    });
}

/// Its sign and its name, that a person changes where they are, over how it stands.
fn row(form: &mut Form, one: &Machine, under: &str, is_own: bool) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let mut nickname = nickname(form, &one.core_id);
    let name = called(form, one);
    let place = form.room(84.0);
    let at = Rect::from_center_size(place.left_center() + vec2(CONTROL / 2.0, 0.0), vec2(CONTROL, CONTROL));
    if let Some(icon) = pick(form, at, &name, sign(&nickname, one.os.as_deref())) {
        nickname.icon = icon.into();
        keep(form, &one.core_id, &nickname);
    }
    let left = at.right() + 12.0;
    let field = Rect::from_min_size(pos2(left, place.top() + 10.0), vec2(300.0, CONTROL));
    let label = format!("{}: {}", words.say(NAME), one.name);
    let look = Field { hint: &one.name, ..Field::default() };
    if let Some(name) = form.write(field, &label, &name, look) {
        let name: String = name.trim().chars().take(MOST).collect();
        // Its own name again, when nothing is left.
        nickname.name = if name == one.name { String::new() } else { name };
        keep(form, &one.core_id, &nickname);
    }
    let remove = (&*one.name, words.say(REMOVE));
    let wide = if is_own { 0.0 } else { sure_sign_wide(form.ui, set, remove) };
    let galley = set.line(under, Theme::text(Face::Text, TEXT_META, theme.subtle), place.right() - left - wide - 12.0);
    let said = Rect::from_min_size(pos2(left + 2.0, field.bottom() + 6.0), galley.size());
    let heard = form.ui.interact(said, form.ui.scope_id().with("under"), Sense::hover());
    heard.widget_info(|| WidgetInfo::labeled(Role::Label, true, under));
    form.ui.painter().galley(said.min, galley, theme.subtle);
    let end = place.with_min_x(place.right() - wide);
    if !is_own && sure_sign(form.ui, set, end, remove, icon::TRASH) {
        form.orders.push(Order::change::<Remove>(MachineParams { core_id: one.core_id.clone() }));
    }
}

/// The sign of a machine, and those it can have instead.
fn pick(form: &mut Form, at: Rect, of: &str, now: char) -> Option<&'static str> {
    let (set, words) = (form.view.set, form.view.set.words);
    let label = format!("{}: {of}", words.say(ICON));
    let id = form.ui.scope_id().with("sign");
    let pressed = press(form.ui, id, at, &label, Look::Outline, set.theme).on_hover_text(words.say(ICON));
    let galley = set.icon(now, 18.0, set.theme.foreground);
    form.ui.painter().galley(at.center() - galley.size() / 2.0, galley, set.theme.foreground);
    let mut chosen = None;
    menu::under(&pressed, |ui| {
        for (name, sign, text) in SIGNS {
            if menu::item(ui, set, sign, words.say(text)) {
                chosen = Some(name);
            }
        }
    });
    chosen
}

/// Whose settings the others follow, and where new mochis live.
pub fn roles(form: &mut Form, group: &Group) {
    let words = form.view.set.words;
    let mut all = vec![(None, words.say(NOT_SHARED).to_string())];
    for one in &group.cores {
        let name = called(form, one);
        // Two that have the same name are told apart by their place.
        let same = all.iter().filter(|(_, other)| other.starts_with(&name)).count();
        let name = if same == 0 { name } else { format!("{name} ({})", same + 1) };
        all.push((Some(&*one.core_id), name));
    }
    let home = |chosen: Option<&str>| HomeParams { core_id: chosen.map(Into::into) };
    if let Some(chosen) = form.pick(words.say(SETTINGS), words.say(SETTINGS_HINT), &all, group.settings_home.as_deref())
    {
        form.orders.push(Order::change::<SetSettingsHome>(home(chosen)));
    }
    if let Some(chosen) = form.pick(words.say(MOCHIS), words.say(MOCHIS_HINT), &all, group.bots_home.as_deref()) {
        form.orders.push(Order::change::<SetBotsHome>(home(chosen)));
    }
}
