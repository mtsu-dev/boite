//! A machine of the group: the name and the sign it has in this window, how it is reached, and what it does for the
//! others.

use super::{reach, stands, system::NAME, table::value, versions::SERVER};
use crate::{
    app::{Machines, Order, Seat, View},
    form::{CONTROL, Field, Form},
    kept::Nickname,
    menu,
    mochis::MOCHIS,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::group::{Group, HomeParams, Machine, SetBotsHome, SetSettingsHome};
use egui::{Rect, pos2, vec2};
use serde_json::Value;

const ICON: Text = Text("Machine icon", "Icône de la machine");
const SETTINGS: Text = Text("Settings", "Paramètres");
const SETTINGS_HINT: Text = Text(
    "The other machines follow the settings of this one: conversations, resources, keyboard and brain switches. A setting changed on another machine stays there and gets a star.",
    "Les autres machines suivent les réglages de celle-ci\u{a0}: conversations, ressources, clavier et options du cerveau. Un réglage changé sur une autre machine y reste et prend une étoile.",
);
const MOCHIS_HINT: Text = Text(
    "Hosts new mochis and the Contacts mochi, the group's one entry for contacts. Mochis made before stay where they are; move one from its settings.",
    "Accueille les nouveaux mochis et le mochi Contacts, la seule entrée du groupe pour les contacts. Les mochis déjà créés restent où ils sont\u{a0}; déplacez-en un depuis ses réglages.",
);
const NOT_SHARED: Text = Text("Not shared", "Non partagés");
const YOU: Text = Text("(you)", "(vous)");
const MOST: usize = 80;

/// The machines of a group, this computer before the others.
pub fn own_first(group: &Group) -> impl Iterator<Item = &Machine> {
    let own = |one: &&Machine| one.core_id == group.own;
    group.cores.iter().filter(own).chain(group.cores.iter().filter(move |one| !own(one)))
}

/// What a machine can look like, by the name that `window.json` keeps.
const SIGNS: [(&str, char, Text); 17] = [
    ("desktop", icon::MONITOR, Text("Desktop", "Ordinateur fixe")),
    ("laptop", icon::LAPTOP, Text("Laptop", "Portable")),
    ("phone", icon::PHONE, Text("Phone", "Téléphone")),
    ("tablet", icon::TABLET, Text("Tablet", "Tablette")),
    ("apple", icon::APPLE, Text("Mac", "Mac")),
    ("server", icon::SERVER, SERVER),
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
fn nickname(view: &View, id: &str) -> Nickname {
    value(view, "window.machines").get(id).cloned().and_then(|one| serde_json::from_value(one).ok()).unwrap_or_default()
}

/// The name a machine goes by in this window.
pub fn called(view: &View, one: &Machine) -> String {
    Some(nickname(view, &one.core_id).name).filter(|name| !name.is_empty()).unwrap_or_else(|| one.name.clone())
}

/// What stands for a machine in this window.
pub fn sign_of(machines: Machines, seat: Seat) -> char {
    let os = machines.store(seat).map(|store| &*store.os);
    sign(machines.kept(seat, "icon").unwrap_or_default(), os)
}

fn sign(icon: &str, os: Option<&str>) -> char {
    let chosen = SIGNS.iter().find(|(name, ..)| *name == icon);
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

/// Says whether the person asks for its updates.
pub fn machine(form: &mut Form, group: &Group, one: &Machine) -> bool {
    let mut looks = false;
    form.part(&one.core_id, true, |form| {
        looks = row(form, one, one.core_id == group.own);
        if one.core_id == group.own {
            reach::own_wall(form, one);
        }
    });
    looks
}

/// This one, that no group has yet.
pub fn alone(form: &mut Form) -> bool {
    let store = form.view.store;
    let one = Machine {
        core_id: store.core.clone(),
        name: store.machine.clone(),
        os: Some(store.os.clone()),
        addresses: Vec::new(),
        epoch: 0,
        last_seen_at: None,
    };
    row(form, &one, true)
}

/// Its sign and its name, that a person changes where they are, over how it stands.
fn row(form: &mut Form, one: &Machine, is_own: bool) -> bool {
    let mut nickname = nickname(&form.view, &one.core_id);
    let name = called(&form.view, one);
    let place = form.room(84.0);
    let at = Rect::from_center_size(place.left_center() + vec2(CONTROL / 2.0, 0.0), vec2(CONTROL, CONTROL));
    if let Some(icon) = pick(form, at, &name, sign(&nickname.icon, one.os.as_deref())) {
        nickname.icon = icon.into();
        keep(form, &one.core_id, &nickname);
    }
    let left = at.right() + 12.0;
    let field = Rect::from_min_size(
        pos2(left, place.top() + 10.0),
        vec2(300.0_f32.min(place.right() - left - if is_own { 60.0 } else { 0.0 }), CONTROL),
    );
    let label = format!("{}: {}", form.view.set.words.say(NAME), one.name);
    let look = Field { hint: &one.name, ..Field::default() };
    if let Some(typed) = form.write(field, &label, &name, look) {
        let typed: String = typed.trim().chars().take(MOST).collect();
        // Its own name again, when nothing is left.
        nickname.name = if typed == one.name { String::new() } else { typed };
        keep(form, &one.core_id, &nickname);
    }
    if is_own {
        let (words, muted) = (form.view.set.words, form.view.set.theme.muted);
        let said = form.view.set.line(words.say(YOU), Theme::text(Face::Text, TEXT_META, muted), 60.0);
        form.read(field.right_center() + vec2(10.0, -said.size().y / 2.0), said, muted);
    }
    stands::under(form, one, is_own, Rect::from_min_max(pos2(left + 2.0, field.bottom()), place.max));
    stands::ends(
        form,
        one,
        (&name, is_own),
        Rect::from_x_y_ranges(field.right() + 12.0..=place.right(), field.y_range()),
    )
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
    for one in own_first(group) {
        let name = called(&form.view, one);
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
