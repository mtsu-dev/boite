//! What the mochi of the contacts put in touch, and what it still has to decide. It decides in its own conversation.

use crate::{
    app::{Order, Shown},
    desk::sure::Sure,
    form::{Form, button_wide},
    mochis,
    sheet::{Look, icon_button},
    texts::{OPEN, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::contacts::{CutRelation, Danger, IdParams, Relation, State, Verdict};
use egui::{pos2, vec2};

pub const OPERATOR: Text = Text("Operator", "Standardiste");
const TIP: Text = Text(
    "The built-in mochi finds the right conversation when a request has no clear destination. It also holds letters that look dangerous.",
    "Ce mochi trouve la bonne conversation quand la destination d'une demande est incertaine. Il retient aussi les lettres qui semblent dangereuses.",
);
const OPEN_TIP: Text = Text("Open {}'s conversation", "Ouvrir la conversation de {}");
const NONE: Text =
    Text("No conversation works with a contact yet.", "Aucune conversation ne travaille encore avec un contact.");
const RELATIONS: Text = Text("In touch", "En relation");
const RELATIONS_TIP: Text = Text(
    "A conversation here and a contact's conversation the Operator put in touch. They write to each other; no project is opened.",
    "Une conversation d'ici et une conversation d'un contact que la Standardiste a mises en relation. Elles s'écrivent\u{a0}; aucun projet n'est ouvert.",
);
const FLAGS: Text = Text("Flags", "Alertes");
const FLAGS_TIP: Text = Text(
    "A contact's letter or action that looked dangerous. The Operator decides; a flagged letter waits until it does.",
    "Une lettre ou une action d'un contact qui a semblé dangereuse. La Standardiste décide\u{a0}; une lettre signalée attend sa décision.",
);
const OPEN_FLAGS: Text = Text("{} open", "{} ouvertes");
const END: Text = Text("End", "Terminer");
const END_LABEL: Text =
    Text("End the relation between {thread} and {contact}", "Terminer la relation entre {thread} et {contact}");
const END_TITLE: Text = Text("End this relation?", "Terminer cette relation\u{a0}?");
const END_BODY: Text = Text(
    "{thread} and {contact}'s {remote} stop writing to each other. Both sides forget it.",
    "{thread} et {remote} de {contact} cessent de s'écrire. Les deux côtés l'oublient.",
);

/// Asks before two conversations stop writing to each other.
pub fn ends(words: &Words, relation: &Relation) -> Order {
    let names =
        [("thread", &*relation.local.title), ("contact", &*relation.contact), ("remote", &*relation.remote.title)];
    let ends = Order::tell::<CutRelation>(IdParams { id: relation.id.clone() });
    Order::Sure(Box::new(Sure::of(words.say(END_TITLE).into(), words.blanks(END_BODY, &names), END, ends)))
}

/// What it is called here, which the person can have changed.
fn name(form: &Form, state: &State) -> String {
    let own = state
        .bot
        .as_ref()
        .and_then(|bot| form.view.store.mochis.iter().find(|mochi| mochi.id.to_string() == bot.agent_id));
    own.map_or_else(|| form.view.set.words.say(OPERATOR).into(), |mochi| mochi.name.clone())
}

pub fn show(form: &mut Form, state: &State) {
    let words = form.view.set.words;
    let flags = state.flags.iter().filter(|flag| flag.status == Verdict::Open).count();
    if state.bot.is_none() && state.relations.is_empty() && flags == 0 {
        return;
    }
    let called = name(form, state);
    form.about(words.say(TIP));
    form.card(&called, |form| {
        if let Some(bot) = &state.bot {
            form.sign(icon::BOT);
            let about = words.fill(OPEN_TIP, &called);
            if form.button(&called, &about, words.say(OPEN), Look::Outline)
                && let Ok(id) = bot.agent_id.parse()
            {
                form.orders.push(mochis::meet(id));
            }
        }
        form.explain([("", words.say(RELATIONS_TIP))]);
        form.line(words.say(RELATIONS), if state.relations.is_empty() { words.say(NONE) } else { "" }, 0.0);
        for relation in &state.relations {
            form.part(("relation", &relation.id), true, |form| touch(form, relation));
        }
        if flags > 0 {
            form.explain([("", words.say(FLAGS_TIP))]);
            let ink = form.view.set.theme.muted;
            form.outcome(words.say(FLAGS), "", (&words.fill(OPEN_FLAGS, flags), ink));
            danger(form, state);
        }
    });
}

/// One of the conversations here, the one of a contact it writes to, and the end of that.
fn touch(form: &mut Form, relation: &Relation) {
    let (set, words) = (form.view.set, form.view.set.words);
    let under = format!("{} · {}", relation.contact, relation.remote.title);
    let wide = button_wide(set, words.say(OPEN)) + 40.0;
    form.sign(icon::HANDSHAKE);
    let rect = form.told(&relation.local.title, "", &under, wide);
    let mut left = rect.left();
    if let Some(thread) = relation.local.thread_id.thread()
        && form.start(&mut left, rect.center().y, (None, words.say(OPEN)), Look::Bare).clicked()
    {
        form.orders.push(Order::Show(Shown::Thread(thread)));
    }
    let ends_it = words.blanks(END_LABEL, &[("thread", &relation.local.title), ("contact", &relation.contact)]);
    if icon_button(form.ui, set, rect.right_center() - vec2(14.0, 0.0), icon::CLOSE, 14.0, &ends_it, true) {
        form.orders.push(ends(words, relation));
    }
}

fn danger(form: &mut Form, state: &State) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    for flag in state.flags.iter().filter(|flag| flag.status == Verdict::Open) {
        let kind = words.say(match flag.kind {
            Danger::Secret => Text("Secret", "Secret"),
            Danger::Destructive => Text("Destructive", "Destructif"),
            Danger::Injection => Text("Injection", "Injection"),
            Danger::Boundary => Text("Boundary", "Limite"),
            Danger::Review => Text("Review", "Revue"),
        });
        let thread = state.relations.iter().find(|relation| {
            Some(&relation.id) == flag.relation_id.as_ref()
                || Some(&relation.local.thread_id) == flag.thread_id.as_ref()
        });
        let title = thread
            .map(|relation| relation.local.title.clone())
            .or_else(|| Some(form.view.store.thread(flag.thread_id.as_ref()?.thread()?)?.title.clone()));
        let of = [Some(flag.contact.clone()), title, Some(words.ago(flag.at))];
        let under = of.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        form.part(("flag", &flag.id), true, |form| {
            let rect = form.told(&flag.reason, "", &under, 190.0);
            let mut right = rect.right();
            let bot = state.bot.as_ref().and_then(|bot| bot.thread_id.parse().ok());
            if let Some(bot) = bot
                && form.end(&mut right, rect.center().y, (None, words.say(OPEN)), Look::Bare).clicked()
            {
                form.orders.push(Order::Show(Shown::Thread(bot)));
            }
            let kind = set.line(kind, Theme::text(Face::Medium, TEXT_META, theme.foreground), 120.0);
            let at = pos2(right - kind.size().x - 6.0, rect.center().y - kind.size().y / 2.0);
            let sign = set.icon(icon::SHIELD_ALERT, 14.0, theme.foreground);
            form.ui.painter().galley(pos2(at.x - 20.0, rect.center().y - sign.size().y / 2.0), sign, theme.foreground);
            form.read(at, kind, theme.foreground);
        });
    }
}
