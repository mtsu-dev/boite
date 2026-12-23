//! The machines of one person and their devices: the group they make, the link that lets one more in, and the way into
//! the group of another machine.

use super::{OURS, Page, mcp::typed};
use crate::{
    app::Order,
    form::{Field, Form, button, button_wide, sure_button, sure_wide},
    sheet::Look,
    texts::{CLOSE, CONNECT, Text},
    times::local,
    updates,
};
use api::{
    Empty, Time,
    group::{
        AddDevice, CancelDevice, CancelParams, Device, DeviceLink, DeviceParams, Get, Group, Join, JoinParams, Leave,
        Machine, MachineParams, NameParams, Remove, Rename, RevokeDevice,
    },
};
use egui::{Color32, Key, Rect, Role, Sense, WidgetInfo, vec2};
use qrcode::{EcLevel, QrCode};

const MACHINES: Text = Text("Machines", "Machines");
const GROUP: Text = Text("Group", "Groupe");
const INTRO: Text = Text(
    "Your machines and your phones, in one group. Each machine reaches the others on its own, and a phone added on any of them reaches all of them. Every machine of a group has full control of the others: group only what is yours.",
    "Vos machines et vos téléphones, dans un seul groupe. Chaque machine joint les autres toute seule, et un téléphone ajouté sur l'une d'elles les atteint toutes. Chaque machine d'un groupe a le contrôle total des autres\u{a0}: ne groupez que ce qui est à vous.",
);
const NAME: Text = Text("Group name", "Nom du groupe");
const LAST_SEEN: Text = Text("Last seen {}", "Dernière connexion {}");
const REMOVE: Text = Text("Remove from the group", "Retirer du groupe");
const DEVICES: Text = Text("Devices of the group", "Appareils du groupe");
const ADDED: Text = Text("Added {}", "Ajouté le {}");
const ONLINE: Text = Text("Online now", "En ligne");
const LAST_ONLINE: Text = Text("Last online {}", "Dernière connexion le {}");
const NEVER: Text = Text("No connection recorded", "Aucune connexion enregistrée");
const LEGACY: Text =
    Text("Moves to the group key the next time it connects", "Passe à la clé du groupe à sa prochaine connexion");
const TO_GROUP: Text = Text(
    "Add a phone, a computer or a server to this group.",
    "Ajoutez un téléphone, un ordinateur ou un serveur à ce groupe.",
);
const ALONE: Text = Text(
    "Add a phone, a computer or a server here, or join another group with its link.",
    "Ajoutez ici un téléphone, un ordinateur ou un serveur, ou rejoignez un autre groupe avec son lien.",
);
const ADD: Text = Text("Add a device", "Ajouter un appareil");
const SCAN: Text = Text("Scan with your phone", "Scannez avec votre téléphone");
const SCAN_HINT: Text = Text(
    "Open Boite on the phone and tap Scan the code. On a computer, copy the link and paste it under Join.",
    "Ouvrez Boite sur le téléphone et touchez Scanner le code. Sur un ordinateur, copiez le lien et collez-le sous Rejoindre.",
);
const QR: Text = Text("The link that adds a device, as a QR code", "Le lien qui ajoute un appareil, en QR code");
const LINK: Text = Text("Link for a computer", "Lien pour un ordinateur");
const COPY_LINK: Text = Text("Copy link", "Copier le lien");
const EXPIRES: Text = Text("Works once, until {}", "Valable une seule fois, jusqu'à {}");
const EXPIRED: Text = Text(
    "This link expired at {} and no longer adds a device. Make a new one.",
    "Ce lien a expiré à {} et n'ajoute plus d'appareil. Créez-en un nouveau.",
);
const RENEW: Text = Text("New link", "Nouveau lien");
const ONLY_HERE: Text = Text(
    "This link only works on this computer: Boite does not listen on the local network yet.",
    "Ce lien ne marche que sur cet ordinateur\u{a0}: Boite n'écoute pas encore sur le réseau local.",
);
const JOIN: Text = Text("Link from another machine", "Lien d'une autre machine");
const JOIN_HINT: Text = Text(
    "On a machine of the group, open Settings, Machines and updates, Add a device, copy the link and paste it here. This machine joins that group, and its phones come along.",
    "Sur une machine du groupe, ouvrez Réglages, Machines et mises à jour, Ajouter un appareil, copiez le lien et collez-le ici. Cette machine rejoint ce groupe avec ses téléphones.",
);
const ENTER: Text = Text("Join", "Rejoindre");
const LEAVE: Text = Text("Leave the group", "Quitter le groupe");
/// The side of a square of the code, and the white around it that a camera needs.
const SQUARE: f32 = 4.0;
const QUIET: usize = 4;

/// The two halves of the page.
#[derive(Clone, Copy, Default, PartialEq)]
enum Half {
    #[default]
    Machines,
    Updates,
}

/// What the page keeps between two frames.
#[derive(Default)]
pub struct Machines {
    half: Half,
    /// How many machines and devices the group had: a link is for one, and spent once there is one more.
    members: usize,
    /// The link to the group of another machine, as it is written.
    link: String,
}

impl Machines {
    /// The tabs of the page. Says whether the updates are what it shows: a person who looks for a setting comes for the
    /// machines, that have them all.
    pub fn is_on_updates(&mut self, form: &mut Form, seeks: bool) -> bool {
        let words = form.view.set.words;
        let newer = updates::count(form.view.store);
        let newer = if newer == 0 { String::new() } else { format!("  {newer}") };
        let updates = format!("{}{newer}", words.say(updates::TITLE));
        let all = [(Half::Machines, words.say(MACHINES).into()), (Half::Updates, updates)];
        let chosen = form.tabs(words.say(Page::Machines.name()), &all, self.half);
        self.half = if seeks { Half::Machines } else { chosen.unwrap_or(self.half) };
        self.half == Half::Updates
    }
}

pub fn show(form: &mut Form, kept: &mut Machines) {
    let (words, view) = (form.view.set.words, form.view);
    let danger = view.set.theme.danger;
    form.about(words.say(INTRO));
    let group = match view.store.facts.of::<Get>() {
        None => return form.card(words.say(GROUP), |form| form.wait()),
        Some(Err(reason)) => return form.card(words.say(GROUP), |form| form.note(reason, danger)),
        Some(Ok(group)) => group.as_ref(),
    };
    let now = group.map_or(0, |group| group.cores.len() + group.devices.len());
    if kept.members > 0 && now > kept.members {
        form.orders.push(Order::Unlearn(|facts| facts.forget::<AddDevice>()));
    }
    kept.members = now;
    form.card(words.say(GROUP), |form| together(form, group));
    if let Some(group) = group.filter(|group| !group.devices.is_empty()) {
        form.card(words.say(DEVICES), |form| group.devices.iter().for_each(|one| device(form, group, one)));
    }
    form.card(words.say(CONNECT), |form| {
        let is_alone = group.is_none_or(|group| group.cores.len() < 2);
        add(form, is_alone);
        if is_alone {
            join(form, &mut kept.link);
        } else {
            kept.link.clear();
        }
        if group.is_some_and(|group| group.cores.len() > 1) && form.sure("", words.say(LEAVE)) {
            form.orders.push(Order::change::<Leave>(Empty {}));
        }
    });
}

/// The machines, or this one alone.
fn together(form: &mut Form, group: Option<&Group>) {
    let words = form.view.set.words;
    let Some(group) = group else {
        return form.fact(&form.view.store.machine, words.say(OURS));
    };
    let look = Field { wide: 300.0, ..Field::default() };
    let name = form.field(words.say(NAME), "", &group.name, look);
    if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
        form.orders.push(Order::change::<Rename>(NameParams { name: name.trim().into() }));
    }
    group.cores.iter().for_each(|one| machine(form, group, one));
}

fn machine(form: &mut Form, group: &Group, one: &Machine) {
    let words = form.view.set.words;
    let is_own = one.core_id == group.own;
    let seen = one.last_seen_at.filter(|_| !is_own).map(|at| words.fill(LAST_SEEN, words.moment(at)));
    let own = is_own.then(|| words.say(OURS).to_string());
    let under = [own, one.addresses.first().cloned(), seen];
    let order = Order::change::<Remove>(MachineParams { core_id: one.core_id.clone() });
    row(form, (&one.core_id, &one.name), under, (!is_own).then_some(order));
}

fn device(form: &mut Form, group: &Group, one: &Device) {
    let words = form.view.set.words;
    let day = |at: Time| words.date(local(at));
    let seen = match (one.online, one.last_seen_at) {
        (Some(true), _) => words.say(ONLINE).into(),
        (_, Some(at)) => words.fill(LAST_ONLINE, day(at)),
        (_, None) => words.say(NEVER).into(),
    };
    let by = one.by.as_ref().and_then(|by| group.cores.iter().find(|core| core.core_id == *by));
    let by = by.filter(|core| core.core_id != group.own).map(|core| core.name.clone());
    let added = one.added_at.map(|at| words.fill(ADDED, day(at)));
    let added = [added, by].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let legacy = (one.legacy == Some(true)).then(|| words.say(LEGACY).to_string());
    let order = Order::change::<RevokeDevice>(DeviceParams { id: one.id.clone() });
    row(form, (&one.id, &one.name), [Some(added).filter(|added| !added.is_empty()), Some(seen), legacy], Some(order));
}

/// A machine or a device, with what sends it away: it asks once more before.
fn row(form: &mut Form, (id, name): (&str, &str), under: [Option<String>; 3], away: Option<Order>) {
    let set = form.view.set;
    let remove = set.words.say(REMOVE);
    let under = under.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    form.part(id, true, |form| {
        let wide = if away.is_some() { sure_wide(form.ui, set, (name, remove)) } else { 0.0 };
        let place = form.told(name, "", &under, wide);
        if let Some(order) = away
            && sure_button(form.ui, set, place, (name, remove))
        {
            form.orders.push(order);
        }
    });
}

/// The way in for one more device: a link, that a phone reads as a code.
fn add(form: &mut Form, is_alone: bool) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let about = words.say(if is_alone { ALONE } else { TO_GROUP });
    let new = || Order::learn::<AddDevice>(Empty {});
    let link = match form.view.store.facts.of::<AddDevice>() {
        Some(Ok(link)) => link,
        answer => {
            if form.button(about, "", words.say(ADD), Look::Primary) {
                form.orders.push(new());
            }
            answer.and_then(Result::err).into_iter().for_each(|problem| form.note(problem, theme.danger));
            return;
        }
    };
    let left = link.expires_at.0 - Time::now().0;
    let until = words.clock(link.expires_at);
    if left <= 0 {
        form.note(&words.fill(EXPIRED, until), theme.danger);
        if form.button("", "", words.say(RENEW), Look::Primary) {
            form.orders.push(new());
        }
    } else {
        form.ui.ctx().request_repaint_after_secs(left as f32 / 1000.0);
        invited(form, link, &until);
    }
    if form.button("", "", words.say(CLOSE), Look::Outline) {
        form.orders.push(Order::Unlearn(|facts| facts.forget::<AddDevice>()));
        form.orders.push(Order::tell::<CancelDevice>(CancelParams { url: link.url.clone() }));
    }
}

/// Into the group of another machine, that will have full control of this one: to leave the field does not do it.
fn join(form: &mut Form, link: &mut String) {
    let words = form.view.set.words;
    let look = Field { wide: 380.0, secret: true, ..Field::default() };
    let entered = form.held(words.say(JOIN)).is_some() && form.ui.input(|input| input.key_pressed(Key::Enter));
    form.about(words.say(JOIN_HINT));
    typed(form, words.say(JOIN), "", link, look);
    form.part("join", !link.trim().is_empty(), |form| {
        if form.button("", "", words.say(ENTER), Look::Outline) || (entered && form.ui.is_enabled()) {
            form.orders.push(Order::change::<Join>(JoinParams { invite: link.trim().into() }));
        }
    });
}

fn invited(form: &mut Form, link: &DeviceLink, until: &str) {
    let (set, words) = (form.view.set, form.view.set.words);
    // It lets a device in: it is copied, and shown only as the code.
    let is_near = ["//127.", "//localhost", "//[::1]"].iter().any(|host| link.url.contains(host));
    if is_near {
        form.note(words.say(ONLY_HERE), set.theme.muted);
    } else {
        form.note(&format!("{}\n{}", words.say(SCAN), words.say(SCAN_HINT)), set.theme.foreground);
        // What a computer joins with is in the copied link alone, which leaves the code easier to read.
        code(form, link.url.split('#').next().unwrap_or_default());
    }
    let place = form.told(words.say(LINK), "", &words.fill(EXPIRES, until), button_wide(set, words.say(COPY_LINK)));
    if button(form.ui, set, place, (words.say(LINK), words.say(COPY_LINK)), Look::Outline) {
        form.orders.push(Order::Copy(link.url.clone()));
    }
}

/// Black on white whatever the theme is, for the cameras that read nothing else.
fn code(form: &mut Form, url: &str) {
    let Ok(code) = QrCode::with_error_correction_level(url, EcLevel::M) else {
        return;
    };
    let wide = code.width();
    let side = (wide + 2 * QUIET) as f32 * SQUARE;
    let room = form.room(side + 24.0);
    let place = Rect::from_center_size(room.center(), vec2(side, side));
    let painter = form.ui.painter();
    painter.rect_filled(place, 0.0, Color32::WHITE);
    for (nth, color) in code.to_colors().into_iter().enumerate() {
        if color == qrcode::Color::Dark {
            let at = vec2((nth % wide + QUIET) as f32, (nth / wide + QUIET) as f32) * SQUARE;
            painter.rect_filled(Rect::from_min_size(place.min + at, vec2(SQUARE, SQUARE)), 0.0, Color32::BLACK);
        }
    }
    let name = form.view.set.words.say(QR);
    let seen = form.ui.interact(place, form.ui.scope_id().with("qr"), Sense::hover());
    seen.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
}
