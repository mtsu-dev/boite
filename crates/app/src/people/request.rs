//! What an agent of somebody else asks for, whole: who asks, from where, for what and what a yes does. The yes is of
//! this person alone, and never the second half of a double click.

mod picks;

use super::{accept, chat::beside, says_yes};
use crate::{
    app::{Order, Seat, Shown},
    facts::Mark,
    form::{CONTROL, Field, Form, Sent},
    sheet::Look,
    store::News,
    texts::{CANCEL, SEND, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    ThreadId,
    contacts::{
        CancelRequest, Decide, DecideParams, Decider, Direction, IdParams, Outcome, Plan, Request, Stage, Want,
    },
};
use egui::{Color32, Galley, Rect, pos2, vec2};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

const ASKS: Text = Text("{} asks for a project", "{} demande un projet");
const ASKED: Text = Text("You asked {}", "Vous avez demandé à {}");
const REMOTE: Text = Text("Git remote", "Remote git");
pub const ACCEPT: Text = Text("Accept", "Accepter");
const ACCEPT_INTO: Text = Text("Accept: share {}", "Accepter\u{a0}: partager {}");
const APPROVE_TIP: Text = Text(
    "The Operator picks which of your conversations to put it in touch with. No project is shared.",
    "La Standardiste choisit laquelle de vos conversations mettre en relation. Aucun projet n'est partagé.",
);
const PLAN_TIP: Text = Text(
    "Does what the Operator picked. No project is shared.",
    "Fait ce que la Standardiste a choisi. Aucun projet n'est partagé.",
);
pub const REFUSE: Text = Text("Refuse", "Refuser");
const REFUSED: Text = Text("Refused", "Refusée");
const DUPLICATE: Text = Text("Same request as one already accepted", "Même demande qu'une autre déjà acceptée");
const REASON: Text = Text("Reason", "Raison");
const REASON_HINT: Text = Text("Why, in a sentence the asking agent reads", "Pourquoi, en une phrase que l'agent lira");
const WITHDRAW: Text = Text("Cancel request", "Annuler la demande");
const SHARED: Text = Text("Shared {}", "{} partagé");
const IN_TOUCH: Text = Text("In touch with {}", "En relation avec {}");
const CANCELLED: Text = Text("Cancelled", "Annulée");
const CONNECT: Text = Text("The Operator picks {}", "La Standardiste choisit {}");
const CONNECT_IN: Text =
    Text("The Operator picks {thread}, in {project}", "La Standardiste choisit {thread}, dans {project}");
const START: Text =
    Text("The Operator starts a new conversation in {}", "La Standardiste démarre une conversation dans {}");
const PICK: Text = Text("Pick the conversation yourself", "Choisir la conversation vous-même");
/// How long a reason can be.
const REASON_LONGEST: usize = 500;
/// The button of the other projects, after a yes.
const MORE: f32 = 32.0;

/// What a person began to answer.
#[derive(Clone, Default)]
pub struct Asks {
    /// Those they are writing a refusal of, and those they pick a conversation for.
    refuses: HashSet<String>,
    picks: HashSet<String>,
    sent: HashMap<String, Mark>,
}

impl Asks {
    /// Whether an answer is on its way. One that was refused can be given again.
    pub fn is_sent(&self, form: &Form, id: &str) -> bool {
        self.sent.get(id).is_some_and(|mark| form.view.store.facts.taken(*mark) != Some(false))
    }

    /// Gives up the refusals that were begun. Says whether there was one.
    pub fn folds(&mut self) -> bool {
        let began = !self.refuses.is_empty();
        self.refuses.clear();
        began
    }

    pub fn sends(&mut self, id: &str) -> Mark {
        let mark = Mark::next();
        self.sent.insert(id.into(), mark);
        mark
    }
}

/// Whether it waits for the person here: their mochi of the contacts may be on it.
pub fn waits(asked: &Request) -> bool {
    asked.direction == Direction::In
        && asked.status == Outcome::Pending
        && matches!(asked.stage, None | Some(Stage::Owner))
}

/// Whether a yes puts two conversations in touch, and shares no project.
fn is_talk(asked: &Request) -> bool {
    matches!(asked.stage, Some(Stage::Bot | Stage::Owner)) && matches!(asked.want, Some(Want::Talk | Want::Thread))
}

/// A line of what is said, maybe behind a sign.
pub struct Said(pub Option<char>, pub Arc<Galley>, pub Color32);

/// Lines one under the other, and how long ago it was at the end of the first.
pub fn says(form: &mut Form, all: Vec<Said>, since: api::Time) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let tall: f32 = all.iter().map(|Said(_, text, _)| text.size().y + 6.0).sum();
    let rect = form.room(tall + 18.0);
    let ago = set.line(set.words.ago(since), Theme::text(Face::Text, TEXT_META, theme.muted), 200.0);
    form.read(pos2(rect.right() - ago.size().x, rect.top() + 14.0), ago, theme.muted);
    let mut at = rect.min + vec2(0.0, 14.0);
    for Said(sign, text, ink) in all {
        let (inset, below) = (if sign.is_some() { 22.0 } else { 0.0 }, text.size().y + 6.0);
        if let Some(sign) = sign {
            let sign = set.icon(sign, 14.0, theme.muted);
            form.ui.painter().galley(at + vec2(0.0, beside(&text, &sign)), sign, theme.muted);
        }
        form.read(at + vec2(inset, 0.0), text, ink);
        at.y += below;
    }
}

/// Words that wrap in the card, as wide as it.
pub fn words(form: &Form, text: &str, (face, size, ink): (Face, f32, Color32)) -> Arc<Galley> {
    form.view.set.text(text, Theme::text(face, size, ink), form.wide() - 22.0)
}

/// Which machine it came to, in Activity, where all of them say what they wait for.
pub fn place(form: &Form) -> Option<Said> {
    let (all, ink) = (form.view.machines, form.view.set.theme.muted);
    let is_told = all.shown() == Shown::Activity && all.tells(form.view.seat);
    let name = is_told.then(|| words(form, all.name(form.view.seat), (Face::Text, TEXT_META, ink)))?;
    Some(Said(Some(icon::MONITOR), name, ink))
}

/// Who it comes from, all of it: nobody says yes to a name that is cut. How long ago it was is at the end of the line.
pub fn titled(form: &Form, who: &str, ink: Color32) -> Arc<Galley> {
    form.view.set.text(who, Theme::text(Face::Medium, TEXT_META, ink), form.wide() - 100.0)
}

/// Who asks: the conversation, its project and its agent.
fn sender(asked: &Request) -> String {
    let from = &asked.from;
    let agent = from.agent.as_ref().map(|agent| agent.split_whitespace().skip(1).collect::<Vec<_>>().join(" "));
    let all = [Some(from.title.clone()), from.project.clone(), agent];
    all.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// What the mochi of the contacts does once the person says yes.
fn plan(form: &Form, plan: &Plan) -> String {
    let words = form.view.set.words;
    match plan {
        Plan::Start { project, .. } => words.fill(START, &project.name),
        Plan::Connect { thread, project: Some(project) } => {
            words.blanks(CONNECT_IN, &[("thread", &thread.title), ("project", project)])
        }
        Plan::Connect { thread, project: None } => words.fill(CONNECT, &thread.title),
    }
}

/// Who asks, or whom the person here asked.
pub fn who(words: &Words, asked: &Request) -> String {
    words.fill(if asked.direction == Direction::In { ASKS } else { ASKED }, &asked.contact)
}

/// Of all that ask the same, which this machine was asked or another.
pub type Same<'a> = &'a [(Seat, &'a Request)];

/// `same` are those before it that ask the same: a yes to it refuses them, and a no is for all of them.
pub fn show(form: &mut Form, asked: &Request, same: Same, hand: &mut Asks) {
    let (theme, tongue) = (form.view.set.theme, form.view.set.words);
    if asked.status != Outcome::Pending {
        return decided(form, asked);
    }
    let mine = asked.direction == Direction::In;
    let quiet = (Face::Text, TEXT_META, theme.muted);
    let who = who(tongue, asked);
    let ink = if waits(asked) { theme.live } else { theme.muted };
    let mut all = vec![
        Said(Some(icon::HANDSHAKE), titled(form, &who, ink), ink),
        Said(None, words(form, &asked.text, (Face::Text, TEXT_BODY, theme.foreground)), theme.foreground),
        Said(None, words(form, &sender(asked), quiet), theme.muted),
    ];
    if let Some(stage) = asked.stage.filter(|stage| !(mine && *stage == Stage::Owner)) {
        let stage = tongue.say(match stage {
            Stage::Bot => Text("With the Operator", "Chez la Standardiste"),
            Stage::Owner => Text("Waiting for you", "Vous attend"),
            Stage::Host => Text("On its way to the Mochis machine", "En route vers la machine Mochis"),
        });
        all.push(Said(Some(icon::CLOCK), words(form, stage, quiet), theme.muted));
    }
    if let Some(what) = asked.plan.as_ref().filter(|_| mine) {
        let said = words(form, &plan(form, what), (Face::Text, TEXT_META, theme.foreground));
        all.push(Said(Some(icon::BOT), said, theme.foreground));
        // A yes runs all of it: it is all there.
        if let Plan::Start { brief, .. } = what {
            all.push(Said(None, words(form, brief, (Face::Mono, TEXT_META, theme.foreground)), theme.foreground));
        }
    }
    if let Some(remote) = &asked.git_remote {
        let remote = format!("{}\u{a0}: {remote}", tongue.say(REMOTE));
        let remote = if tongue.french { remote } else { remote.replace("\u{a0}:", ":") };
        all.push(Said(Some(icon::BRANCH), words(form, &remote, quiet), theme.muted));
    }
    all.extend(place(form));
    says(form, all, asked.created_at);
    let may = !hand.is_sent(form, &asked.id);
    form.part(("request", &asked.id), may, |form| match mine {
        true if hand.refuses.contains(&asked.id) => refusal(form, (asked, same), hand),
        // Where the mochi is still on it, there is nothing to answer.
        true => answers(form, (asked, same), hand),
        false
            if form.view.store.people.state.as_ref().is_some_and(|state| state.own.core_id.0 == asked.from.core_id) =>
        {
            let rect = form.more(CONTROL + 12.0);
            let mut left = rect.left();
            if form.start(&mut left, rect.top() + 18.0, (None, tongue.say(WITHDRAW)), Look::Outline).clicked() {
                let mark = hand.sends(&asked.id);
                form.orders
                    .push(Order::hands::<CancelRequest>(mark, IdParams { id: asked.id.clone() }, |_| News::Done));
            }
        }
        false => drop(form.more(8.0)),
    });
}

fn decide(form: &mut Form, (asked, same): (&Request, Same), hand: &mut Asks, what: DecideParams) {
    let mark = hand.sends(&asked.id);
    // Those before it go only once it was taken.
    let same = ids(same);
    let why = what.reason.clone().unwrap_or_else(|| form.view.set.words.say(DUPLICATE).into());
    let what = DecideParams { id: asked.id.clone(), ..what };
    form.orders.push(Order::hands::<Decide>(mark, what, move |_| refuses(&same, &why)));
}

fn ids(same: Same) -> Vec<(Seat, String)> {
    same.iter().map(|(seat, one)| (*seat, one.id.clone())).collect()
}

/// Refuses those that ask the same, one after the other, each where it was asked.
fn refuses(same: &[(Seat, String)], why: &str) -> News {
    let Some(((seat, first), rest)) = same.split_first() else { return News::Done };
    let (rest, reason) = (rest.to_vec(), Some(why.to_string()));
    let params = DecideParams { id: first.clone(), accept: false, project_id: None, thread_id: None, reason };
    let why = why.to_string();
    News::Then(Box::new(Order::ask::<Decide>(params, move |_| refuses(&rest, &why)).on(*seat)))
}

const fn yes(project_id: Option<String>, thread_id: Option<ThreadId>) -> DecideParams {
    DecideParams { id: String::new(), accept: true, project_id, thread_id, reason: None }
}

/// How wide a button with this name is.
fn button(form: &Form, name: &str) -> f32 {
    form.view.set.line(name, Theme::text(Face::Text, TEXT_META, Color32::WHITE), f32::INFINITY).size().x + 26.0
}

/// Puts what comes next under the buttons before it when there is no room for it beside them.
fn wraps(form: &mut Form, (left, middle): (&mut f32, &mut f32), rect: Rect, wide: f32) {
    if *left + wide > rect.right() {
        let below = form.more(CONTROL + 2.0);
        (*left, *middle) = (below.left(), below.top() + 6.0);
    }
}

fn answers(form: &mut Form, (asked, same): (&Request, Same), hand: &mut Asks) {
    let (words, store) = (form.view.set.words, form.view.store);
    let rect = form.more(CONTROL + 14.0);
    let (mut left, mut middle) = (rect.left(), rect.top() + 18.0);
    let refuses = form.start(&mut left, middle, (None, words.say(REFUSE)), Look::Outline).clicked();
    if refuses {
        hand.refuses.insert(asked.id.clone());
        form.take(words.say(REASON));
    }
    if !is_talk(asked) {
        let chosen = accept::chosen(store, asked).and_then(|project| store.project(project));
        if let Some(project) = chosen {
            let mut name = words.fill(ACCEPT_INTO, &project.name);
            if button(form, &name) + MORE > rect.width() {
                form.remark(&name, form.view.set.theme.foreground);
                (name, left) = (words.say(ACCEPT).into(), f32::INFINITY);
            }
            wraps(form, (&mut left, &mut middle), rect, button(form, &name) + MORE);
            let pressed = form.start(&mut left, middle, (None, &name), Look::Primary);
            if says_yes(form, &asked.id, &pressed) {
                decide(form, (asked, same), hand, yes(Some(project.id.to_string()), None));
            }
        }
        if let Some(project) = picks::another(form, asked, (left, middle), chosen.map(|project| project.id)) {
            decide(form, (asked, same), hand, yes(Some(project.to_string()), None));
        }
    } else if asked.plan.is_some() || asked.approved == Some(false) {
        let pressed = form.start(&mut left, middle, (None, words.say(ACCEPT)), Look::Primary);
        let pressed = pressed.on_hover_text(words.say(if asked.plan.is_some() { PLAN_TIP } else { APPROVE_TIP }));
        if says_yes(form, &asked.id, &pressed) {
            decide(form, (asked, same), hand, yes(None, None));
        }
        let is_open = hand.picks.contains(&asked.id);
        let sign = if is_open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
        wraps(form, (&mut left, &mut middle), rect, button(form, words.say(PICK)) + 14.0);
        if form.start(&mut left, middle, (Some(sign), words.say(PICK)), Look::Bare).clicked()
            && !hand.picks.remove(&asked.id)
        {
            hand.picks.insert(asked.id.clone());
        }
        if let Some(thread) = is_open.then(|| picks::conversation(form)).flatten() {
            decide(form, (asked, same), hand, yes(None, Some(thread)));
        }
    }
}

/// Where the person says why not, in a sentence that the other agent reads.
fn refusal(form: &mut Form, (asked, same): (&Request, Same), hand: &mut Asks) {
    let words = form.view.set.words;
    let rect = form.more(CONTROL + 14.0);
    let mut right = rect.right();
    let middle = rect.top() + CONTROL / 2.0;
    let name = words.say(REASON);
    let written = form.held(name).unwrap_or_default().trim().to_string();
    let may = !written.is_empty() && written.chars().count() <= REASON_LONGEST;
    let mut goes = false;
    form.part("send", may, |form| {
        goes = form.end(&mut right, middle, (None, words.say(SEND)), Look::Outline).clicked();
    });
    let leaves = form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked();
    let place = Rect::from_min_max(pos2(rect.left(), rect.top()), pos2(right - 4.0, rect.top() + CONTROL));
    let look = Field { hint: words.say(REASON_HINT), ..Field::default() };
    match form.sends_at(place, name, "", look, goes) {
        Sent::Goes(reason) if may => {
            let mark = form.entrust(name);
            hand.sent.insert(asked.id.clone(), mark);
            let params = DecideParams {
                id: asked.id.clone(),
                accept: false,
                project_id: None,
                thread_id: None,
                reason: Some(reason.clone()),
            };
            let (same, why) = (ids(same), reason);
            form.orders.push(Order::hands::<Decide>(mark, params, move |_| refuses(&same, &why)));
        }
        Sent::Taken => drop(hand.refuses.remove(&asked.id)),
        _ => {}
    }
    if leaves {
        hand.refuses.remove(&asked.id);
    }
}

/// One that is over: what came of it, and who decided.
fn decided(form: &mut Form, asked: &Request) {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    let mine = asked.direction == Direction::In;
    let came = match (asked.status, &asked.relation, &asked.project) {
        (Outcome::Cancelled, ..) => words.say(CANCELLED).into(),
        (Outcome::Accepted, Some(relation), None) => {
            words.fill(IN_TOUCH, if mine { &relation.local.title } else { &relation.remote.title })
        }
        (Outcome::Accepted, _, project) => words.fill(SHARED, project.as_ref().map_or("", |project| &project.name)),
        (Outcome::Refused | Outcome::Pending, ..) => words.say(REFUSED).into(),
    };
    let why = asked.reason.as_ref().filter(|_| asked.status == Outcome::Refused).unwrap_or(&asked.text);
    let under = format!("{}: {why}", who(words, asked));
    let by = asked.decided_by.map(|by| match by {
        Decider::Owner => (Text("Owner", "Propriétaire"), Text("Decided by the owner.", "Décidé par le propriétaire.")),
        Decider::Match => (
            Text("Match", "Correspondance"),
            Text("Its git remote matched exactly one project.", "Son remote git correspondait à un seul projet."),
        ),
        Decider::Concierge => (
            Text("Concierge", "Concierge"),
            Text(
                "Decided by the concierge agent for a trusted contact.",
                "Décidé par l'agent concierge pour un contact de confiance.",
            ),
        ),
        Decider::Bot => (
            super::operator::OPERATOR,
            Text(
                "Decided by the Operator, Boite's built-in mochi.",
                "Décidé par la Standardiste, le mochi intégré de Boite.",
            ),
        ),
    });
    form.sign(if asked.status == Outcome::Accepted { icon::CIRCLE_CHECK } else { icon::CLOSE });
    if let Some((_, about)) = by {
        form.about(words.say(about));
    }
    form.outcome(&came, &under, (by.map_or("", |(by, _)| words.say(by)), theme.muted));
}
