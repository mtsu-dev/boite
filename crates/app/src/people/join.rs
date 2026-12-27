//! The link that somebody sent: this machine joins theirs, and both read the same words to each other.

use super::{
    Hand,
    invite::{JOIN_LABEL, read},
};
use crate::{
    app::Order,
    ask::Ask,
    facts::{Fact, Mark},
    form::{CONTROL, Field, Form, Sent, button_wide},
    sheet::Look,
    store::News,
    texts::{DONE, ENTER, STOP, Text},
    theme::{Face, TEXT_BODY, Theme, icon},
};
use api::{
    Problem, Time,
    contacts::{Contact, Join, JoinParams, State},
};
use egui::{Rect, vec2};
use std::time::Duration;

const TITLE: Text = Text("Join a contact", "Rejoindre un contact");
const JOIN_TIP: Text =
    Text("Paste the link another owner sent you.", "Collez le lien qu'un autre propriétaire vous a envoyé.");
const JOINING: Text = Text("Joining", "Connexion");
const WAITS: Text = Text(
    "The inviter's address is not on the internet yet. Boite joins again every 30 seconds until {}.",
    "L'adresse de la personne qui vous invite n'est pas encore publiée sur internet. Boite réessaie de se connecter toutes les 30 secondes jusqu'à {}.",
);
const COMPARE: Text = Text("Compare with {}", "À comparer avec {}");
const COMPARE_TIP: Text = Text(
    "Read these eight words to each other, on a call or in person. The same words on both screens mean nobody sat between you.",
    "Lisez-vous ces huit mots, au téléphone ou en personne. Les mêmes mots sur les deux écrans veulent dire que personne ne s'est placé entre vous.",
);
const TAKE_SHARE: Text = Text("Accept the Tailscale share", "Accepter le partage Tailscale");
const TAKE_SHARE_TIP: Text = Text(
    "This invitation shares the other machine through Tailscale. Without an API key here, accept the share in your browser first, then join.",
    "Cette invitation partage l'autre machine via Tailscale. Sans clé d'API ici, acceptez d'abord le partage dans votre navigateur, puis rejoignez.",
);
const INVALID: Text = Text(
    "This link is not a contact invitation, or it was cut. Ask the other owner to copy it again, whole, and paste it here.",
    "Ce lien n'est pas une invitation de contact, ou il a été coupé. Demandez à l'autre propriétaire de le recopier en entier, puis collez-le ici.",
);
const EXPIRED: Text = Text(
    "This invitation expired. Ask the other owner for a new one.",
    "Cette invitation a expiré. Demandez-en une nouvelle à l'autre propriétaire.",
);
/// What a link looks like, which is said in no language.
const HINT: &str = "boite://contact#";
/// How long a join is tried again while the other machine is not on the internet yet, and the longest between two.
const PATIENCE: i64 = 15 * 60 * 1000;
const LONGEST: u64 = 120_000;

/// A join that is under way, and until when it is tried.
#[derive(Clone)]
pub struct Try {
    link: String,
    mark: Mark,
    until: Time,
    /// When it goes again, on the clock of the window.
    again: Option<f64>,
}

impl Try {
    fn new(link: String, until: Time) -> (Self, Order) {
        let (mark, params) = (Mark::next(), JoinParams { link: link.clone() });
        let ask = Ask::of::<Join>(params, move |answer| News::Learned(Fact::of::<Join>(answer).to(mark)));
        (Self { link, mark, until, again: None }, Order::Ask(ask))
    }
}

/// Why a link does not let anybody in, in the words of the person when it is the link itself.
fn refusal(form: &Form, problem: &Problem) -> String {
    let words = form.view.set.words;
    let field = problem.data.as_ref().and_then(|data| data.get("field")?.as_str()).unwrap_or_default();
    let said = &*problem.message;
    if field != "link" && !field.starts_with("link.") {
        return said.into();
    }
    let is_odd = said.starts_with("link") && said.contains(": expected ") || said.contains("the invitation is damaged");
    match said.contains("invitation expired") {
        true => words.say(EXPIRED).into(),
        false if is_odd => words.say(INVALID).into(),
        false => said.into(),
    }
}

/// How long the core says to wait before the same link is tried again.
fn wait(problem: &Problem) -> Option<Duration> {
    let after = problem.data.as_ref()?.get("retryAfterMs")?.as_u64().filter(|after| *after > 0)?;
    Some(Duration::from_millis(after.min(LONGEST)))
}

pub fn show(form: &mut Form, state: &State, hand: &mut Hand) {
    let words = form.view.set.words;
    let answer = hand.guide.join.as_ref().map(|join| join.mark).and_then(|mark| {
        let facts = &form.view.store.facts;
        facts.to::<Join>(mark).map(|answer| answer.map_err(|_| facts.refusal::<Join>(mark)))
    });
    if let Some(Ok(contact)) = answer {
        form.line(words.say(TITLE), words.say(JOIN_TIP), 0.0);
        joined(form, contact, hand);
        return;
    }
    let problem = answer.and_then(|answer| answer.err().flatten());
    let is_away = hand.guide.join.is_some() && answer.is_none();
    field(form, hand, is_away);
    if let Some(problem) = problem {
        tries(form, hand, problem);
    }
    // The share of a machine is taken in a browser, where no key can take it.
    let pasted = form.held(words.say(JOIN_LABEL)).and_then(read);
    let share = pasted.as_ref().and_then(|link| link.get("s")?.as_str()).filter(|share| is_share(share));
    if let Some(share) = share.filter(|_| !state.tailscale.api_key).map(ToString::to_string) {
        form.about(words.say(TAKE_SHARE_TIP));
        if form.button(words.say(TAKE_SHARE), "", words.say(crate::texts::OPEN), Look::Outline) {
            form.ui.ctx().open_url(egui::OpenUrl::new_tab(share));
        }
    }
}

/// Whether an address of a link is one of Tailscale, and no other that a stranger wrote there.
fn is_share(address: &str) -> bool {
    address.strip_prefix("https://login.tailscale.com/").is_some_and(|rest| {
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "/_-.?=&".contains(letter);
        !rest.is_empty() && rest.len() <= 500 && rest.chars().all(is_plain)
    })
}

/// Where the link is pasted.
fn field(form: &mut Form, hand: &mut Hand, is_away: bool) {
    let words = form.view.set.words;
    form.line(words.say(TITLE), words.say(JOIN_TIP), 0.0);
    let name = words.say(JOIN_LABEL);
    let rect = form.more(CONTROL + 16.0);
    let does = words.say(if is_away { JOINING } else { ENTER });
    let wide = button_wide(form.view.set, does);
    let mut goes = false;
    let written = form.held(name).is_some_and(|link| !link.trim().is_empty());
    form.part("joins", written && !is_away, |form| {
        let place = Rect::from_min_size(rect.right_top() - vec2(wide, 0.0), vec2(wide, CONTROL));
        goes = crate::form::button(form.ui, form.view.set, place, (name, does), Look::Primary);
    });
    let place = Rect::from_min_size(rect.min, vec2(rect.width() - wide - 8.0, CONTROL));
    if let Sent::Goes(link) = form.sends_at(place, name, "", Field { hint: HINT, ..Field::default() }, goes)
        && !is_away
        && !link.is_empty()
    {
        let (join, order) = Try::new(link, Time(Time::now().0 + PATIENCE));
        hand.guide.join = Some(join);
        form.orders.push(order);
    }
}

/// The other machine may not be on the internet yet: the link is still good, and goes again by itself.
fn tries(form: &mut Form, hand: &mut Hand, problem: &Problem) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let Some(join) = hand.guide.join.as_mut() else { return };
    let now = form.ui.input(|input| input.time);
    let left = join.until.0 - Time::now().0;
    let Some(wait) = wait(problem).filter(|wait| left > wait.as_millis() as i64) else {
        return form.remark(&refusal(form, problem), theme.danger);
    };
    let again = *join.again.get_or_insert(now + wait.as_secs_f64());
    let until = words.clock(join.until);
    if now >= again {
        let (next, order) = Try::new(join.link.clone(), join.until);
        *join = next;
        form.orders.push(order);
    } else {
        form.ui.ctx().request_repaint_after(Duration::from_secs_f64(again - now));
    }
    form.remark(&words.fill(WAITS, until), theme.muted);
    let rect = form.more(CONTROL + 8.0);
    let mut start = rect.left();
    if form.start(&mut start, rect.top() + 16.0, (None, words.say(STOP)), Look::Outline).clicked() {
        hand.guide.join = None;
    }
}

/// The words that both read, once the two are linked.
fn joined(form: &mut Form, contact: &Contact, hand: &mut Hand) {
    let words = form.view.set.words;
    form.forget(words.say(JOIN_LABEL));
    form.about(words.say(COMPARE_TIP));
    form.sign(icon::CIRCLE_CHECK);
    let compares = words.fill(COMPARE, &contact.name);
    let done = form.button(&compares, "", words.say(DONE), Look::Outline);
    fingerprint(form, &contact.fingerprint);
    if done {
        hand.guide.join = None;
        hand.meet(Some(contact.core_id.clone()));
    }
}

/// The eight words of the two, each in its place.
pub fn fingerprint(form: &mut Form, words: &str) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let all: Vec<_> = words.split([' ', '-', '\n']).filter(|word| !word.is_empty()).collect();
    // Two people compare them: none is cut.
    let beside = if form.wide() < 480.0 { 2 } else { 4 };
    let rows = all.chunks(beside);
    let wide = (form.wide() / beside as f32).min(150.0);
    let rect = form.more(rows.len() as f32 * 26.0 + 10.0);
    for (nth, row) in rows.enumerate() {
        for (at, word) in row.iter().enumerate() {
            let number = nth * beside + at + 1;
            let word = set.line(format!("{number} {word}"), Theme::text(Face::Mono, TEXT_BODY, theme.foreground), wide);
            form.read(rect.min + vec2(at as f32 * wide, nth as f32 * 26.0), word, theme.foreground);
        }
    }
}

#[test]
fn only_an_address_of_tailscale_is_opened() {
    assert!(is_share("https://login.tailscale.com/admin/invite/abc_-1?x=y"));
    for other in ["https://login.tailscale.com/", "https://login.tailscale.com.evil.example/a", "file:///etc/passwd"] {
        assert!(!is_share(other), "{other}");
    }
}
