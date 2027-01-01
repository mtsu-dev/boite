//! A conversation of somebody else, as far as they let it be read, and the box to write to its agent as oneself. All of
//! it is text of somebody else: nothing in it is followed, fetched or run.

use super::{
    super::{
        Hand, Wish,
        chat::{Attempt, new_id},
        heard::Key,
        listed,
        shares::Reading,
        write::{edit, field, sends, settle},
    },
    alone, state,
};
use crate::{
    app::{Order, View},
    ask::Ask,
    facts::{Fact, Mark},
    lit,
    said::BY_SCRIPT,
    sheet::{Look, Setter, icon_button, press, spinner},
    store::News,
    texts::{REFRESH, Text},
    theme::{Face, RADIUS_BUBBLE, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    contacts::{SendHuman, SendHumanParams},
    letters::LetterStatus,
    shared::{Scope, SharedThread, State},
    talk::Entry,
};
use egui::{Label, Rect, ScrollArea, StrokeKind, Ui, UiBuilder, pos2, vec2};

const NO_READ: Text = Text(
    "This owner has not allowed reading conversations.",
    "Ce propriétaire n'a pas autorisé la lecture des conversations.",
);
const OLDER: Text = Text("Older messages", "Messages précédents");
const HUMAN: Text = Text("Human contact", "Contact humain");
const AGENT: Text = Text("Contact agent", "Agent du contact");
const EXTERNAL: Text = Text(
    "External message. It grants no owner approval.",
    "Message externe. Il ne donne aucune approbation du propriétaire.",
);
const MESSAGE: Text = Text("Your message", "Votre message");
const TALLEST: f32 = 130.0;

/// The last message that was sent, and to whom: how far it went shows under the box.
#[derive(Clone, Default)]
pub struct Held(Option<(Key, Mark)>);

/// How far a letter to an agent of somebody else is.
const fn stands(status: LetterStatus) -> Text {
    match status {
        LetterStatus::Queued => Text("Queued in the outbox", "En attente d'envoi"),
        LetterStatus::Received => Text("Received by the recipient core", "Reçu par le cœur destinataire"),
        LetterStatus::Delivered => Text("Submitted to the recipient agent", "Transmis à l'agent destinataire"),
        LetterStatus::Uncertain => Text(
            "Submission outcome uncertain. Boite will not replay it.",
            "Transmission incertaine. Boite ne la réessaiera pas.",
        ),
        LetterStatus::Expired => Text("Expired", "Expiré"),
        LetterStatus::Rejected => Text("Rejected", "Refusé"),
    }
}

pub fn show(
    ui: &mut Ui,
    view: &View,
    place: Rect,
    (hand, scope, target): (&mut Hand, &Scope, &SharedThread),
    orders: &mut Vec<Order>,
) {
    let (set, words, shares) = (view.set, view.set.words, &view.store.people.shares);
    let open = shares.open(&scope.shared_project_id);
    let now = open.and_then(|open| open.theirs().find(|thread| thread.place == target.place));
    let Some(now) = now else {
        let gone = open.and_then(|open| open.view.as_ref()).is_some_and(|one| one.shared.state != State::Active);
        let refused = open.and_then(|open| open.refused.as_deref()).map(|why| (why, true));
        let known = open.is_some_and(|open| open.threads.is_some());
        let said = match (gone, refused, known) {
            (true, ..) => Some((words.say(state(State::Revoked)), false)),
            (_, Some(refused), _) => Some(refused),
            (_, _, true) => Some((words.say(listed::OFFLINE), false)),
            _ => None,
        };
        return alone(ui, set, place, said);
    };
    let place = place.shrink2(vec2(20.0, 14.0));
    let place = writes(ui, view, place, (hand, scope, target), orders);
    let read = shares.read.as_ref().filter(|read| read.target == target.place);
    if !now.read_threads {
        if shares.read.is_some() {
            orders.push(Order::People(Wish::Reads(None, false)));
        }
        return alone(ui, set, place, Some((words.say(NO_READ), false)));
    }
    let Some(read) = read.filter(|_| shares.over.as_ref() == Some(scope)) else {
        if shares.over.as_ref() == Some(scope) {
            orders.push(Order::People(Wish::Reads(Some(target.place.clone()), false)));
        }
        return alone(ui, set, place, None);
    };
    entries(ui, set, place, read, orders);
}

fn entries(ui: &mut Ui, set: &Setter, place: Rect, read: &Reading, orders: &mut Vec<Order>) {
    let words = set.words;
    let (strip, rest) = place.split_top_bottom_at_y(place.top() + 30.0);
    let again = pos2(strip.right() - 12.0, strip.center().y);
    if icon_button(ui, set, again, icon::REFRESH, 15.0, words.say(REFRESH), true) {
        orders.push(Order::People(Wish::Reads(Some(read.target.clone()), false)));
    }
    if read.more {
        let said = set.line(words.say(OLDER), Theme::text(Face::Text, TEXT_META, set.theme.muted), 300.0);
        let spot = Rect::from_center_size(strip.center(), said.size() + vec2(24.0, 10.0));
        if press(ui, ui.scope_id().with("older"), spot, words.say(OLDER), Look::Bare, set.theme).clicked() {
            orders.push(Order::People(Wish::Reads(Some(read.target.clone()), true)));
        }
        ui.painter().galley(spot.center() - said.size() / 2.0, said, set.theme.muted);
    }
    if let Some(why) = &read.refused {
        return alone(ui, set, rest, Some((why, true)));
    }
    if !read.ready {
        return spinner(ui, rest.center(), 8.0, set.theme.muted);
    }
    ui.scope_builder(UiBuilder::new().max_rect(rest).id_salt("their conversation"), |ui| {
        let area = ScrollArea::vertical().id_salt(read.target.thread_id.as_str()).stick_to_bottom(true);
        // It is as low as what the box leaves, and not over it.
        area.auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for entry in &read.entries {
                ui.push_id(&entry.id, |ui| said(ui, set, entry));
                ui.add_space(12.0);
            }
        });
    });
}

/// One message, and who of the other side it is of.
fn said(ui: &mut Ui, set: &Setter, entry: &Entry) {
    let (words, theme) = (set.words, set.theme);
    let by = words.say(match &*entry.role {
        "user" => HUMAN,
        "assistant" => AGENT,
        "script" => BY_SCRIPT,
        _ => super::guard::GUARD,
    });
    let wide = ui.available_width() - 12.0;
    let by =
        set.line(format!("{by} · {}", words.moment(entry.at)), Theme::text(Face::Medium, TEXT_META, theme.muted), wide);
    ui.add(Label::new(by).selectable(false));
    let text = set.text(&*entry.text, Theme::text(Face::Text, TEXT_BODY, theme.foreground), wide);
    lit::label(ui, text);
}

/// The box, at the bottom of the place. Gives back what is over it.
fn writes(
    ui: &mut Ui,
    view: &View,
    place: Rect,
    (hand, scope, target): (&mut Hand, &Scope, &SharedThread),
    orders: &mut Vec<Order>,
) -> Rect {
    let (set, theme, words, facts) = (view.set, view.set.theme, view.set.words, &view.store.facts);
    let to = &target.place.address;
    let key = Key { core: to.core_id.clone(), topic: Some(to.thread_id.as_str().into()) };
    let draft = hand.drafts.entry(key.clone()).or_default();
    settle(view, draft);
    let busy = draft.sent.as_ref().is_some_and(|sent| facts.taken(sent.mark).is_none());
    // What became of the last one, or what a message of a person is here.
    let last = hand.over.thread.0.as_ref().filter(|(of, _)| *of == key).map(|(_, mark)| *mark);
    let (under, ink) = match last.and_then(|mark| facts.to::<SendHuman>(mark)) {
        Some(Ok(letter)) => (words.say(stands(letter.status)).to_string(), theme.muted),
        Some(Err(why)) => (why.to_string(), theme.danger),
        None => (format!("{} · {}", words.say(HUMAN), words.say(EXTERNAL)), theme.muted),
    };
    let under = set.text(under, Theme::text(Face::Text, TEXT_META, ink), place.width());
    let foot = Rect::from_min_size(pos2(place.left(), place.bottom() - under.size().y), under.size());
    ui.put(foot, Label::new(under).selectable(false));
    let place = place.with_max_y(foot.top() - 8.0);
    let wide = place.width() - 62.0;
    let tall = set.text(&*draft.text, Theme::text(Face::Text, TEXT_BODY, theme.foreground), wide).size().y;
    // A low dialog keeps a line of what was said over it.
    let tall = tall.clamp(20.0, TALLEST.min(place.height() - 92.0).max(20.0));
    let whole = place.with_min_y(place.bottom() - tall - 24.0);
    let id = field(&key);
    let edge = if ui.memory(|memory| memory.has_focus(id)) { theme.composer_focus } else { theme.border };
    ui.painter().rect(whole, RADIUS_BUBBLE, theme.surface_2, Theme::hairline(edge), StrokeKind::Inside);
    let text = Rect::from_min_size(whole.min + vec2(14.0, 12.0), vec2(wide, tall));
    let entered = edit(ui, set, (text, id, words.say(MESSAGE)), (&mut draft.text, !busy));
    let ready = !busy && !draft.text.trim().is_empty() && view.store.connected;
    if sends(ui, set, pos2(whole.right() - 23.0, whole.bottom() - 22.0), ready) || entered && ready {
        let before = draft.sent.take().filter(|sent| sent.text == draft.text);
        let request_id = before.map_or_else(new_id, |sent| sent.id);
        let mark = Mark::next();
        draft.sent = Some(Attempt { mark, text: draft.text.clone(), mention: false, id: request_id.clone() });
        hand.over.thread.0 = Some((key, mark));
        let text = draft.text.trim().to_string();
        let params = SendHumanParams { thread_id: scope.thread_id, to: to.clone(), text, request_id, reply_to: None };
        // Its refusal is said under the box, where the person looks.
        orders.push(Order::Ask(Ask::of::<SendHuman>(params, move |answer| {
            let is_taken = answer.is_ok();
            News::Handed(mark, is_taken, Box::new(News::Learned(Fact::of::<SendHuman>(answer).to(mark))))
        })));
    }
    place.with_max_y(whole.top() - 8.0)
}
