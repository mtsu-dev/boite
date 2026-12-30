//! The machines of one person and their devices: the group they make, the link that lets one more in, and the way into
//! the group of another machine.

use super::{
    Page, policy,
    reach::{self, Waits},
    roster, unlisted,
};
use crate::{
    app::Order,
    form::{CONTROL, Field, Form, TEXT_HEAD, button, button_wide, sure_sign, sure_sign_wide},
    sheet::{COPIED, IS_COPIED, Look, Setter, icon_button},
    texts::{BROWSER, CLOSE, CONNECT, COPY_LINK, ENTER, LINK_FROM, Text},
    theme::{Face, TEXT_META, Theme, icon},
    times::local,
    updates,
    words::Words,
};
use api::{
    ById, Empty, Time,
    devices::{List, Revoke, RevokeParams, Role as May, Session},
    group::{
        AddDevice, CancelDevice, CancelParams, Device, DeviceLink, Get, Group, Join, JoinParams, Leave, NameParams,
        Rename, RevokeDevice,
    },
    policy::Rule,
};
use egui::{Color32, Rect, Role, Sense, WidgetInfo, pos2, vec2};
use qrcode::{EcLevel, QrCode};

pub const MACHINES: Text = Text("Machines", "Machines");
pub const GROUP: Text = Text("Group", "Groupe");
const INTRO: Text = Text(
    "Your machines and your phones, in one group. Each machine reaches the others on its own, and a phone added on any of them reaches all of them. Every machine of a group has full control of the others: group only what is yours.",
    "Vos machines et vos téléphones, dans un seul groupe. Chaque machine joint les autres toute seule, et un téléphone ajouté sur l'une d'elles les atteint toutes. Chaque machine d'un groupe a le contrôle total des autres\u{a0}: ne groupez que ce qui est à vous.",
);
const PAIRED: Text = Text("Paired devices", "Appareils associés");
const FULL: Text = Text("Full access to this machine", "Accès complet à cette machine");
const GUEST: Text = Text("Conversations, without settings or terminals", "Conversations, sans réglages ni terminaux");
const NAME: Text = Text("Group name", "Nom du groupe");
pub const REMOVE: Text = Text("Remove from the group", "Retirer du groupe");
const DEVICES: Text = Text("Devices of the group", "Appareils du groupe");
const ADDED: Text = Text("Added {}", "Ajouté le {}");
const ONLINE: Text = Text("Online now", "En ligne");
const LAST_ONLINE: Text = Text("Last online {}", "Dernière connexion le {}");
const NEVER: Text = Text("No connection recorded", "Aucune connexion enregistrée");
const PHONE: Text = Text("Phone", "Téléphone");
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
pub const ADD: Text = Text("Add a device", "Ajouter un appareil");
const SCAN: Text = Text("Scan with your phone", "Scannez avec votre téléphone");
const SCAN_HINT: Text = Text(
    "Open Boite on the phone and tap Scan the code. On a computer, copy the link and paste it under Join.",
    "Ouvrez Boite sur le téléphone et touchez Scanner le code. Sur un ordinateur, copiez le lien et collez-le sous Rejoindre.",
);
const QR: Text = Text("The link that adds a device, as a QR code", "Le lien qui ajoute un appareil, en QR code");
const LINK: Text = Text("Link for a computer", "Lien pour un ordinateur");
const EXPIRES: Text = Text("Works once, until {}", "Valable une seule fois, jusqu'à {}");
const EXPIRED: Text = Text(
    "This link expired at {} and no longer adds a device. Make a new one.",
    "Ce lien a expiré à {} et n'ajoute plus d'appareil. Créez-en un nouveau.",
);
const RENEW: Text = Text("New link", "Nouveau lien");
const JOIN_HINT: Text = Text(
    "On a machine of the group, open Settings, Machines and updates, Add a device, copy the link and paste it here. This machine joins that group, and its phones come along.",
    "Sur une machine du groupe, ouvrez Réglages, Machines et mises à jour, Ajouter un appareil, copiez le lien et collez-le ici. Cette machine rejoint ce groupe avec ses téléphones.",
);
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
    /// What the link on screen is made again for.
    waits: Waits,
}

impl Machines {
    /// The tabs of the page. Says whether the updates are what it shows: a person who looks for a setting comes for the
    /// machines, that have all of them but one.
    pub fn is_on_updates(&mut self, form: &mut Form, goal: Option<&str>) -> bool {
        let words = form.view.set.words;
        let newer = updates::count(form.view.machines);
        let newer = if newer == 0 { String::new() } else { format!("  {newer}") };
        let updates = format!("{}{newer}", words.say(updates::TITLE));
        let all = [(Half::Machines, words.say(MACHINES).into()), (Half::Updates, updates)];
        let chosen = form.tabs(words.say(Page::Machines.name()), &all, self.half);
        self.half = match goal {
            Some(updates::card::ALONE_KEY) => Half::Updates,
            Some(_) => Half::Machines,
            None => chosen.unwrap_or(self.half),
        };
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
    let devices = group.map_or(&[][..], |group| &group.devices);
    let here = view.store.facts.known::<List>();
    let loose: Vec<_> = here.into_iter().flatten().filter(|one| !one.group && !is_among(devices, one)).collect();
    // Nothing is counted before both lists are there, and a link may be used while the person is elsewhere.
    if here.is_some() {
        let now = group.map_or(0, |group| group.cores.len()) + devices.len() + loose.len();
        if kept.members > 0 && now > kept.members {
            // If it is not the one that was used, nobody would see any longer that it still lets a device in.
            form.orders.extend(end(form));
        }
        kept.members = now;
    }
    let own = group.and_then(|group| group.cores.iter().find(|core| core.core_id == group.own));
    if kept.waits.came(form, own) {
        form.orders.extend(again(form));
    }
    form.card(words.say(GROUP), |form| {
        if together(form, group) {
            kept.half = Half::Updates;
        }
    });
    unlisted::show(form, group);
    if !devices.is_empty() || !loose.is_empty() {
        form.card(words.say(if group.is_some() { DEVICES } else { PAIRED }), |form| {
            group.into_iter().for_each(|group| devices.iter().for_each(|one| device(form, group, one)));
            loose.into_iter().for_each(|one| session(form, one));
        });
    }
    form.card(words.say(CONNECT), |form| {
        let is_alone = group.is_none_or(|group| group.cores.len() < 2);
        add(form, is_alone, &mut kept.waits);
        if is_alone {
            join(form);
        } else {
            form.part("link", true, |form| form.forget(words.say(LINK_FROM)));
        }
        if group.is_some_and(|group| group.cores.len() > 1) && form.sure("", words.say(LEAVE)) {
            form.orders.push(Order::change::<Leave>(Empty {}));
        }
    });
}

/// The machines, or this one alone. Says whether the person asks for the updates of one.
fn together(form: &mut Form, group: Option<&Group>) -> bool {
    let words = form.view.set.words;
    let Some(group) = group else {
        return roster::alone(form);
    };
    let look = Field { wide: 300.0, ..Field::default() };
    let name = form.field(words.say(NAME), "", &group.name, look);
    if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
        form.orders.push(Order::change::<Rename>(NameParams { name: name.trim().into() }));
    }
    let looks = roster::own_first(group).filter(|one| roster::machine(form, group, one)).count() > 0;
    if group.cores.len() > 1 {
        roster::roles(form, group);
    }
    looks
}

fn moment(words: &Words, at: Time) -> String {
    format!("{}, {}", words.date(local(at)), words.clock(at))
}

fn device(form: &mut Form, group: &Group, one: &Device) {
    let words = form.view.set.words;
    let day = |at| moment(words, at);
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
    let order = Order::change::<RevokeDevice>(ById { id: one.id.clone() });
    let may = Some(words.say(may(one.role)).to_string());
    row(form, (&one.id, &one.name), [may, Some(added).filter(|added| !added.is_empty()), Some(seen), legacy], order);
}

/// Whether the group lists it.
fn is_among(devices: &[Device], one: &Session) -> bool {
    devices.iter().any(|device| device.sessions.contains(&one.id))
}

/// One that this machine let in, and that the group does not know.
fn session(form: &mut Form, one: &Session) {
    let words = form.view.set.words;
    let added = words.fill(ADDED, moment(words, one.created_at));
    let seen = words.fill(LAST_ONLINE, moment(words, one.last_seen_at));
    let order = Order::change::<Revoke>(RevokeParams { session_id: one.id });
    let under = [words.say(may(one.role)).to_string(), added, seen].map(Some);
    row(form, (&one.id.to_string(), &one.client.name), under, order);
}

const fn may(role: May) -> Text {
    match role {
        May::Owner => FULL,
        May::Device => GUEST,
    }
}

/// A device, with what sends it away: it asks once more before.
fn row<const N: usize>(form: &mut Form, (id, name): (&str, &str), under: [Option<String>; N], away: Order) {
    let set = form.view.set;
    let remove = set.words.say(REMOVE);
    let under = under.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    form.part(id, true, |form| {
        // The names that a browser and a phone without one give themselves, and the system of the browser of a computer.
        let first = name.split(' ').next().unwrap_or_default().to_lowercase();
        let is_browser = ["browser", "windows", "macos", "linux", "chromeos"].contains(&&*first);
        form.sign(if is_browser { icon::GLOBE } else { icon::PHONE });
        let name = match &*name.to_lowercase() {
            "phone" | "pwa" => set.words.say(PHONE),
            "browser" => set.words.say(BROWSER),
            _ => name,
        };
        let place = form.told(name, "", &under, sure_sign_wide(form.ui, set, (name, remove)));
        if sure_sign(form.ui, set, place, (name, remove), icon::TRASH) {
            form.orders.push(away);
        }
    });
}

/// The link lets nobody in any longer.
fn cancel(form: &Form) -> Option<Order> {
    let link = form.view.store.facts.known::<AddDevice>()?;
    Some(Order::tell::<CancelDevice>(CancelParams { url: link.url.clone() }))
}

fn end(form: &Form) -> Vec<Order> {
    cancel(form).into_iter().chain([Order::Unlearn(|facts| facts.forget::<AddDevice>())]).collect()
}

/// Another link, and the end of the one before it.
fn again(form: &Form) -> Vec<Order> {
    cancel(form).into_iter().chain([Order::learn::<AddDevice>(Empty {})]).collect()
}

/// The way in for one more device: a link, that a phone reads as a code.
fn add(form: &mut Form, is_alone: bool, waits: &mut Waits) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let about = words.say(if is_alone { ALONE } else { TO_GROUP });
    let new = || Order::learn::<AddDevice>(Empty {});
    let link = match form.view.store.facts.of::<AddDevice>() {
        Some(Ok(link)) => link,
        answer => {
            let line = form.line(about, "", 160.0);
            let does = (Some(icon::PLUS), words.say(ADD));
            if form.end(&mut line.right(), line.center().y, does, Look::Primary).clicked() {
                form.orders.push(new());
            }
            answer.and_then(Result::err).into_iter().for_each(|problem| form.note(problem, theme.danger));
            return;
        }
    };
    let left = link.expires_at.0 - Time::now().0;
    let until = words.clock(link.expires_at);
    let closes = if left <= 0 {
        form.note(&words.fill(EXPIRED, until), theme.danger);
        if form.button("", "", words.say(RENEW), Look::Primary) {
            form.orders.push(new());
        }
        form.button("", "", words.say(CLOSE), Look::Outline)
    } else {
        form.ui.ctx().request_repaint_after_secs(left as f32 / 1000.0);
        // It lets a device in: it is copied, and shown only as the code.
        if reach::offers(form, &link.url, waits) {
            scan(form, link, &words.fill(EXPIRES, until))
        } else {
            let place = form.told(words.say(LINK), "", &words.fill(EXPIRES, until), ends_wide(form.view.set));
            ends(form, link, place)
        }
    };
    if closes {
        *waits = Waits::default();
        form.orders.extend(end(form));
    }
}

/// Into the group of another machine, that will have full control of this one: to leave the field does not do it.
fn join(form: &mut Form) {
    let (words, set) = (form.view.set.words, form.view.set);
    let held = policy::lock(&form.view, &[Rule::NetworkGroups]);
    let (name, does) = (words.say(LINK_FROM), words.say(ENTER));
    form.part("link", held.is_none(), |form| {
        form.about(words.say(JOIN_HINT));
        form.lock(held);
        // The field and its button are one line, as long as there is room for the name before them.
        let (wide, room) = (button_wide(set, does), form.wide() - 240.0);
        let rect = if room < 200.0 {
            form.line(name, "", 0.0);
            let under = form.more(16.0 + CONTROL);
            under.with_max_y(under.bottom() - 16.0)
        } else {
            form.line(name, "", room.min(480.0))
        };
        let place = Rect::from_center_size(rect.center(), vec2(rect.width(), CONTROL));
        let look = Field { secret: true, stays: true, ..Field::default() };
        let entered = form.write(place.with_max_x(place.right() - wide - 8.0), name, "", look).is_some();
        let link: String = form.held(name).unwrap_or_default().trim().into();
        form.part("join", !link.is_empty(), |form| {
            let end = place.with_min_x(place.right() - wide);
            if button(form.ui, set, end, (name, does), Look::Outline) || (entered && form.ui.is_enabled()) {
                form.orders.push(Order::change::<Join>(JoinParams { invite: link }));
            }
        });
    });
}

/// The code beside what to do with it.
fn scan(form: &mut Form, link: &DeviceLink, until: &str) -> bool {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    // What a computer joins with is in the copied link alone, which leaves the code easier to read.
    let url = link.url.split('#').next().unwrap_or_default();
    let Ok(squares) = QrCode::with_error_correction_level(url, EcLevel::M) else {
        let place = form.told(words.say(LINK), "", until, ends_wide(set));
        return ends(form, link, place);
    };
    let side = (squares.width() + 2 * QUIET) as f32 * SQUARE;
    let place = form.room(side + 40.0);
    code(form, &squares, Rect::from_min_size(pos2(place.left(), place.top() + 20.0), vec2(side, side)));
    let mut at = pos2(place.left() + side + 24.0, place.top() + 24.0);
    let head = (words.say(SCAN), Theme::text(Face::Medium, TEXT_HEAD, theme.foreground));
    let meta = |text| (text, Theme::text(Face::Text, TEXT_META, theme.subtle));
    for (text, format) in [head, meta(words.say(SCAN_HINT)), meta(until)] {
        let galley = set.text(text, format, place.right() - at.x);
        let said =
            form.ui.interact(Rect::from_min_size(at, galley.size()), form.ui.scope_id().with(text), Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
        let below = galley.size().y + 6.0;
        form.ui.painter().galley(at, galley, theme.foreground);
        at.y += below;
    }
    let foot = Rect::from_min_size(pos2(at.x, place.top() + 20.0 + side - CONTROL), vec2(ends_wide(set), CONTROL));
    ends(form, link, foot)
}

fn ends_wide(set: &Setter) -> f32 {
    [COPY_LINK, IS_COPIED].map(|text| button_wide(set, set.words.say(text))).into_iter().fold(0.0, f32::max)
        + 8.0
        + CONTROL
}

/// Copies the link, and says so for a moment. Says whether the person is done with it.
fn ends(form: &mut Form, link: &DeviceLink, place: Rect) -> bool {
    let (set, words) = (form.view.set, form.view.set.words);
    let id = form.ui.scope_id().with("copied");
    let now = form.ui.input(|input| input.time);
    let copied = form.ui.data(|data| data.get_temp::<f64>(id)).is_some_and(|since| now - since < COPIED);
    let does = words.say(if copied { IS_COPIED } else { COPY_LINK });
    let copy = place.with_max_x(place.left() + ends_wide(set) - 8.0 - CONTROL);
    if button(form.ui, set, copy, (words.say(LINK), does), Look::Outline) {
        form.ui.data_mut(|data| data.insert_temp(id, now));
        form.ui.ctx().request_repaint_after_secs(COPIED as f32);
        form.orders.push(Order::Copy(link.url.clone()));
    }
    let close = copy.right_center() + vec2(8.0 + CONTROL / 2.0, 0.0);
    icon_button(form.ui, set, close, icon::CLOSE, 15.0, words.say(CLOSE), true)
}

/// Black on white whatever the theme is, for the cameras that read nothing else.
fn code(form: &Form, code: &QrCode, place: Rect) {
    let wide = code.width();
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
