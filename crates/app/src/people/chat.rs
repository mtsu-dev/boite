//! What the two write to each other, and what the conversations of their agents did: the messages, and the box to write
//! the next one. What is written goes as this person, and stays in the box until the core took it.

use super::{
    Hand,
    bubble::{Around, Did, lay},
    heard::{Key, Row, Talk},
    operator,
};
use crate::{
    app::{Order, View},
    facts::Mark,
    sheet::{Look, Setter, icon_button, press, spinner},
    store::News,
    texts::{Text, YOU},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    RequestId,
    contacts::{CancelMessage, CancelParams, Chat, Contact, Link, MarkRead, ReadParams, Relation},
};
use egui::{Color32, Galley, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};

const DISCONNECTED: Text = Text(
    "Connect the machine that owns this conversation to send and receive messages.",
    "Connectez la machine qui héberge cette conversation pour envoyer et recevoir des messages.",
);
const EMPTY: Text = Text("Start a conversation with {}", "Écrire à {}");
const PERSONAL: Text = Text(
    "Only the two of you can read these messages. No agent is involved.",
    "Ces messages restent entre vous deux. Aucun agent n'intervient.",
);
const UNSUPPORTED: Text = Text(
    "Update both Boites to exchange direct messages.",
    "Mettez les deux Boite à jour pour échanger des messages privés.",
);
const OFFLINE: Text = Text(
    "Queued messages will go out when you are both online.",
    "Les messages en attente partiront dès que vous serez tous les deux en ligne.",
);
const EARLIER: Text = Text("Earlier messages", "Messages précédents");
const TOO_LATE: Text =
    Text("Too late to cancel: this message already left.", "Trop tard pour annuler\u{a0}: ce message est déjà parti.");
const ENDS: Text = Text("End conversation", "Fermer la conversation");
const SHARED: Text = Text(
    "Your Operator and {}'s can read this conversation at any time.",
    "Votre Standardiste et celle de {} peuvent lire cette conversation à tout moment.",
);
const SOME_PRIVATE: Text =
    Text("Only you two can read messages marked Private.", "Vous seuls pouvez lire les messages marqués Privé.");
const EMPTY_SHARED: Text = Text(
    "Type @Operator to bring {}'s Operator into the conversation.",
    "Écrivez @Standardiste pour faire intervenir la Standardiste de {}.",
);
pub const NO_OPERATOR: Text = Text(
    "{} has no Operator available. You can still chat with them.",
    "Aucune Standardiste disponible chez {}. Vous pouvez continuer à discuter.",
);
const WAS_SHARED: Text = Text(
    "New messages are private. Both Operators can still read earlier shared messages.",
    "Les nouveaux messages sont privés. Les deux Standardistes peuvent toujours lire les anciens messages partagés.",
);
const MY_OPERATOR: Text = Text("Your Operator", "Votre Standardiste");
const THEIR_OPERATOR: Text = Text("{}'s Operator", "Standardiste de {}");

/// What a person began to write to one of them.
#[derive(Clone, Default)]
pub struct Draft {
    pub text: String,
    /// It asks the mochi of the other side to answer.
    pub mention: bool,
    /// What went, until the core took it. The same text sent again is the same message.
    pub sent: Option<Attempt>,
}

#[derive(Clone)]
pub struct Attempt {
    pub mark: Mark,
    pub text: String,
    pub mention: bool,
    pub id: String,
}

/// What can be done in the conversation that is open.
pub struct Here<'a> {
    pub contact: &'a Contact,
    pub topic: Option<&'a Relation>,
    /// The Boite of the other side takes what is written here.
    pub supported: bool,
    /// The mochis of both sides read it.
    pub shared: bool,
}

fn can(contact: &Contact, what: &str) -> bool {
    contact.capabilities.as_ref().is_some_and(|all| all.get(what) == Some(&1))
}

/// Whether there is something to read or to write with one of them.
pub fn is_there(view: &View, contact: &Contact) -> bool {
    let relations = view.store.people.state.iter().flat_map(|state| &state.relations);
    let topics = relations.filter(|relation| relation.core_id == contact.core_id).count();
    contact.held_by.is_none() && (can(contact, "directMessages") || contact.latest.is_some() || topics > 0)
}

pub fn show(ui: &mut Ui, view: &View, place: Rect, hand: &mut Hand, contact: &Contact, orders: &mut Vec<Order>) {
    let (set, people) = (view.set, &view.store.people);
    let topic = hand.topic.as_ref().and_then(|topic| people.relation(topic));
    let supported = can(contact, if topic.is_some() { "humanLetters" } else { "directMessages" });
    let shared = topic.is_none() && can(contact, "operatorChat");
    let here = Here { contact, topic, supported, shared };
    let key = hand.key(contact);
    let talk = people.talk.as_ref().filter(|talk| talk.of == key);
    if talk.is_none() {
        orders.push(Order::People(super::Wish::Opens(Some(key.clone()))));
    }
    let mut place = place;
    if let Some(topic) = topic {
        head(ui, set, &mut place, topic, orders);
    }
    if !supported && topic.is_none() && contact.latest.is_none() {
        note(ui, set, &mut place, None, set.words.say(UNSUPPORTED), set.theme.muted);
        return;
    }
    let rows = talk.map_or(&[][..], |talk| &talk.rows);
    who_reads(ui, set, &mut place, &here, rows);
    let draft = hand.drafts.entry(key.clone()).or_default();
    let place = super::write::show(ui, view, place, (draft, &key), &here, orders);
    let place = notes(ui, view, place, &here, talk);
    let Some(talk) = talk else { return };
    if !talk.ready && talk.refused.is_none() {
        spinner(ui, place.center(), 8.0, set.theme.muted);
    } else if talk.rows.is_empty() && talk.refused.is_none() {
        empty(ui, set, place, &here);
    } else {
        log(ui, view, place, (talk, draft), &here, orders);
    }
    mark(ui, hand, (talk, key), &here, orders);
}

/// The two conversations that write to each other, and the end of that.
fn head(ui: &Ui, set: &Setter, place: &mut Rect, topic: &Relation, orders: &mut Vec<Order>) {
    let (line, rest) = place.split_top_bottom_at_y(place.top() + 34.0);
    *place = rest;
    let title = format!("{} ↔ {}", topic.local.title, topic.remote.title);
    let title = set.line(title, Theme::text(Face::Medium, TEXT_BODY, set.theme.foreground), line.width() - 44.0);
    ui.painter().galley(pos2(line.left(), line.center().y - title.size().y / 2.0), title, set.theme.foreground);
    if icon_button(ui, set, line.right_center() - vec2(14.0, 0.0), icon::CLOSE, 15.0, set.words.say(ENDS), true) {
        orders.push(operator::ends(set.words, topic));
    }
}

/// How far under the top of some words a sign is, to be in the middle of their first line.
pub fn beside(said: &Galley, sign: &Galley) -> f32 {
    (said.size().y / said.rows.len().max(1) as f32 - sign.size().y) / 2.0
}

/// A line of words over the rest, which begins under it.
fn note(ui: &mut Ui, set: &Setter, place: &mut Rect, sign: Option<char>, text: &str, ink: Color32) {
    let inset = if sign.is_some() { 24.0 } else { 0.0 };
    let said = set.text(text, Theme::text(Face::Text, TEXT_META, ink), place.width() - inset - 8.0);
    if let Some(sign) = sign {
        let sign = set.icon(sign, 15.0, set.theme.muted);
        ui.painter().galley(place.min + vec2(0.0, 4.0 + beside(&said, &sign)), sign, set.theme.muted);
    }
    let spot = Rect::from_min_size(place.min + vec2(inset, 4.0), said.size());
    place.min.y = spot.bottom() + 8.0;
    ui.put(spot, egui::Label::new(said).selectable(false));
}

/// Who else reads what is written here. It is never put away.
fn who_reads(ui: &mut Ui, set: &Setter, place: &mut Rect, here: &Here, rows: &[Row]) {
    let was_shared = here.topic.is_none() && rows.iter().any(|row| row.chat.is_some());
    if !here.shared && !was_shared {
        return;
    }
    let words = set.words;
    let mut said = if here.shared { words.fill(SHARED, &here.contact.name) } else { words.say(WAS_SHARED).into() };
    if rows.iter().any(|row| row.chat.is_none()) {
        said = format!("{said} {}", words.say(SOME_PRIVATE));
    }
    note(ui, set, place, Some(icon::BOT), &said, set.theme.foreground);
}

/// Why what is written does not go now. They stand over the box.
fn notes(ui: &mut Ui, view: &View, place: Rect, here: &Here, talk: Option<&Talk>) -> Rect {
    let (set, theme) = (view.set, view.set.theme);
    let refused = talk.and_then(|talk| talk.refused.as_deref()).map(|reason| (reason, theme.danger));
    let why = match () {
        () if !view.store.connected => Some(DISCONNECTED),
        () if !here.supported => Some(UNSUPPORTED),
        () if here.contact.link != Link::Connected => Some(OFFLINE),
        () => None,
    };
    let mut bottom = place.bottom();
    for (text, ink) in why.map(|why| (set.words.say(why), theme.muted)).into_iter().chain(refused) {
        let tall = set.text(text, Theme::text(Face::Text, TEXT_META, ink), place.width() - 8.0).size().y;
        bottom -= tall + 10.0;
        note(ui, set, &mut place.with_min_y(bottom), None, text, ink);
    }
    place.with_max_y(bottom)
}

fn empty(ui: &Ui, set: &Setter, place: Rect, here: &Here) {
    let (words, theme, name) = (set.words, set.theme, &here.contact.name);
    let (title, under) = match (here.topic, here.shared) {
        (Some(topic), _) => (topic.remote.title.clone(), String::new()),
        (None, true) if here.contact.bot.is_some() => (words.fill(EMPTY, name), words.fill(EMPTY_SHARED, name)),
        (None, true) => (words.fill(EMPTY, name), words.fill(NO_OPERATOR, name)),
        (None, false) => (words.fill(EMPTY, name), words.say(PERSONAL).into()),
    };
    let wide = place.width().min(420.0);
    let title = set.line(title, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), wide);
    let under = set.text(under, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let top = place.center().y - (title.size().y + under.size().y + 8.0) / 2.0;
    let below = top + title.size().y + 8.0;
    ui.painter().galley(pos2(place.center().x - title.size().x / 2.0, top), title, theme.foreground);
    ui.painter().galley(pos2(place.center().x - under.size().x / 2.0, below), under, theme.muted);
}

/// Who wrote one, where its side does not tell.
fn author(set: &Setter, row: &Row, here: &Here) -> Option<String> {
    let words = set.words;
    if row.chat == Some(Chat::Operator) {
        let theirs = || words.fill(THEIR_OPERATOR, &here.contact.name);
        return Some(if row.mine { words.say(MY_OPERATOR).into() } else { theirs() });
    }
    let topic = here.topic?;
    Some(match (row.mine, row.by_person) {
        (true, true) => words.say(YOU).into(),
        (false, true) => here.contact.name.clone(),
        (true, false) => topic.local.title.clone(),
        (false, false) => topic.remote.title.clone(),
    })
}

/// Where the reader was in the messages: what comes before them moves nothing.
#[derive(Clone, Default)]
struct Was {
    of: Key,
    first: i64,
    tall: f32,
    offset: f32,
}

fn log(
    ui: &mut Ui,
    view: &View,
    place: Rect,
    (talk, draft): (&Talk, &mut Draft),
    here: &Here,
    orders: &mut Vec<Order>,
) {
    let set = view.set;
    let answered =
        talk.rows.iter().rev().find(|row| !row.mine && row.chat == Some(Chat::Operator)).map_or(0, |row| row.seq);
    let shared = here.topic.is_none() && (here.shared || talk.rows.iter().any(|row| row.chat.is_some()));
    let around = |row: &Row| Around {
        contact: &here.contact.name,
        author: author(set, row, here),
        is_linked: here.contact.link == Link::Connected,
        shared,
        waits: here.shared && here.contact.bot.is_some() && row.chat == Some(Chat::Mention) && row.seq > answered,
        replies: here.shared && here.supported && here.contact.bot.is_some() && row.chat == Some(Chat::Operator),
    };
    let wide = place.width() - 16.0;
    let rows: Vec<_> = talk.rows.iter().map(|row| (row, around(row))).collect();
    let laid: Vec<_> = rows.iter().map(|(row, around)| lay(set, row, around, wide)).collect();
    let above = if talk.more { 40.0 } else { 0.0 };
    let tall = above + laid.iter().map(|bubble| bubble.tall).sum::<f32>();
    let first = talk.rows.first().map_or(0, |row| row.seq);
    let id = ui.scope_id().with("where the reader was");
    let was = ui.data(|data| data.get_temp::<Was>(id)).filter(|was| was.of == talk.of);
    let mut area = ScrollArea::vertical().id_salt(("letters", &talk.of)).stick_to_bottom(true).auto_shrink(false);
    if let Some(was) = was.filter(|was| was.first > first) {
        area = area.vertical_scroll_offset(was.offset + tall - was.tall);
    }
    let shown = ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("letters"), |ui| {
        area.show_viewport(ui, |ui, seen| {
            let space = ui.allocate_exact_size(vec2(wide, tall.max(place.height())), Sense::hover()).0;
            // Few messages stand at the box, as many do.
            let mut top = space.bottom() - tall;
            if talk.more {
                earlier(ui, set, Rect::from_min_size(pos2(space.left(), top), vec2(wide, 32.0)), orders);
                top += above;
            }
            for (bubble, (row, around)) in laid.into_iter().zip(&rows) {
                let spot = Rect::from_min_size(pos2(space.left(), top), vec2(wide, bubble.tall));
                top = spot.bottom();
                let from = spot.top() - space.top();
                if from > seen.max.y || from + spot.height() < seen.min.y {
                    continue;
                }
                match bubble.show(ui, set, spot, row, around) {
                    Some(Did::TakesBack) => orders.push(takes_back(set, here, row)),
                    Some(Did::Replies) => {
                        draft.mention = true;
                        ui.memory_mut(|memory| memory.request_focus(super::write::field(&talk.of)));
                    }
                    None => {}
                }
            }
        })
    });
    let offset = shown.inner.state.clamped_offset().y;
    ui.data_mut(|data| data.insert_temp(id, Was { of: talk.of.clone(), first, tall, offset }));
}

fn earlier(ui: &Ui, set: &Setter, line: Rect, orders: &mut Vec<Order>) {
    let said = set.line(set.words.say(EARLIER), Theme::text(Face::Text, TEXT_META, set.theme.muted), line.width());
    let place = Rect::from_center_size(line.center(), said.size() + vec2(24.0, 12.0));
    if press(ui, ui.scope_id().with("earlier"), place, set.words.say(EARLIER), Look::Bare, set.theme).clicked() {
        orders.push(Order::People(super::Wish::Before));
    }
    ui.painter().galley(place.center() - said.size() / 2.0, said, set.theme.muted);
}

/// Takes back one that did not leave. It may leave before the core hears of it, which is said.
fn takes_back(set: &Setter, here: &Here, row: &Row) -> Order {
    let too_late = set.words.say(TOO_LATE);
    let params = CancelParams { core_id: here.contact.core_id.clone(), request_id: row.id.clone() };
    Order::ask::<CancelMessage>(
        params,
        move |taken| {
            if taken.cancelled { News::Done } else { News::Refused(too_late.into()) }
        },
    )
}

/// Says that the last one is read, once for each time the conversation was read from the core.
fn mark(ui: &Ui, hand: &mut Hand, (talk, key): (&Talk, Key), here: &Here, orders: &mut Vec<Order>) {
    let unread = here.contact.latest.as_ref().is_some_and(|latest| latest.unread > 0);
    let last = talk.rows.iter().rev().find(|row| !row.mine).map(|row| row.seq);
    let Some(last) = last.filter(|_| unread && here.topic.is_none() && talk.ready) else { return };
    let read = Some((key, last, talk.read));
    if hand.read != read && ui.input(|input| input.focused) {
        hand.read = read;
        orders.push(Order::tell::<MarkRead>(ReadParams { core_id: here.contact.core_id.clone(), through: last }));
    }
}

/// A new name for a message, by which one that is sent twice stays one.
pub fn new_id() -> String {
    RequestId::new().to_string()
}
