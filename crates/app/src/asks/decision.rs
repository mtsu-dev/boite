//! The card of a mochi that waits for a go, that by which it may read mails, and what stays of a question once it is
//! over.

use super::{card::Card, plan};
use crate::{
    app::{Order, View},
    sheet::{Look, Sheet},
    store::News,
    texts::{CHANGES, NOT_NOW, SEE, Text},
    words::Words,
};
use api::{
    mails::{Connect, ConnectParams},
    messages::Part,
    panel::Surface,
    questions::{DecisionAsk, OpenPage, Question, QuestionAnswer, SkipParams},
};

const GOES: Text = Text("Exactly what goes:", "Voilà exactement ce qui part\u{a0}:");
const UNDONE: Text = Text("Not done: {}", "Pas fait\u{a0}: {}");
const LATER: Text = Text("Not yet", "Pas encore");
const CLOSED: Text = Text("Closed without an answer", "Fermée sans réponse");
const WITHDRAWN: Text = Text("Withdrawn by the mochi", "Retirée par le mochi");

const MAILBOX: Text = Text("Connect your mailbox", "Connecter votre boîte mail");
const READS: Text = Text(
    "Boite reads this mailbox read-only and wakes the mochi on each new mail. Nothing is sent, deleted or changed.",
    "Boite lit cette boîte en lecture seule et réveille le mochi à chaque nouveau mail. Rien n'est envoyé, supprimé ni modifié.",
);
const SIGNS_IN: Text = Text(
    "You sign in on Google's page; the mochi never sees your password.",
    "Vous vous connectez sur la page de Google\u{a0}; le mochi ne voit jamais votre mot de passe.",
);
const FINISH: Text = Text(
    "Finish on Google's page, in your browser: this card closes once the mailbox is connected.",
    "Terminez sur la page de Google, dans votre navigateur\u{a0}: cette carte se ferme une fois la boîte connectée.",
);

/// Nothing for a question of another kind.
pub fn show(view: &View, asked: &Question, width: f32) -> Option<Sheet> {
    let words = view.set.words;
    let pick = |option: &str| Order::Pick(option.into());
    if let Some(decision) = &asked.decision {
        let (title, lines, undone) = said(words, &asked.text, decision);
        let review = SkipParams { thread_id: asked.thread_id, question_id: asked.id };
        let review = decision.review.as_ref().map(|_| (SEE, Look::Outline, Order::tell::<OpenPage>(review)));
        let mut card = Card::new(view.set, &title, width);
        card.line(words.say(GOES), false);
        lines.iter().for_each(|line| card.line(line, true));
        card.line(&words.fill(UNDONE, undone), false);
        let go = (Text("Go ahead", "Allez-y"), Look::Primary, pick("go"));
        return Some(card.foot([Some(go), review, Some((LATER, Look::Outline, pick("later")))]));
    }
    let access = asked.mail_access.as_ref()?;
    let id = access.mailbox_id;
    let params = ConnectParams { mailbox_id: Some(id), agent_id: None, client: None };
    let connect = Order::ask::<Connect>(params, move |connecting| News::Mailbox(id, connecting.url));
    let mut card = Card::new(view.set, words.say(MAILBOX), width);
    card.line(words.say(READS), false);
    card.line(words.say(if view.store.mailbox == Some(id) { FINISH } else { SIGNS_IN }), false);
    let connect = (Text("Connect", "Connecter"), Look::Primary, connect);
    Some(card.foot([Some(connect), Some((NOT_NOW, Look::Outline, pick("later"))), None]))
}

/// The title of a card, what goes and what does not, in the words of the person where the core wrote them.
fn said(words: &Words, title: &str, decision: &DecisionAsk) -> (String, Vec<String>, String) {
    match &decision.mail {
        Some(mail) => plan::told(words, mail),
        None => (title.into(), decision.lines.clone(), decision.not_done.clone()),
    }
}

/// What a question that is over leaves in the conversation, and what its card said. Nothing while it waits.
pub fn receipt(words: &Words, part: &Part) -> Option<(String, Option<String>)> {
    let Part::Question { text, answer: Some(answer), withdrawn, decision, mail_access, .. } = part else {
        return None;
    };
    let first = |answer: &QuestionAnswer| answer.option_ids.first().map_or(String::new(), Clone::clone);
    let outcome = answer.as_ref().map(first);
    let known = decision.as_ref().and_then(|decision| serde_json::from_value::<DecisionAsk>(decision.clone()).ok());
    if let Some(decision) = known {
        let verdict = match outcome.as_deref() {
            None if *withdrawn == Some(true) => WITHDRAWN,
            None => CLOSED,
            Some("go") => Text("Go given", "Feu vert donné"),
            Some("later") => LATER,
            Some(_) => Text("Dismissed", "Écartée"),
        };
        let (title, lines, undone) = said(words, text, &decision);
        let mut all = vec![words.say(GOES).to_string()];
        all.extend(lines);
        all.push(words.fill(UNDONE, undone));
        all.extend(decision.review.as_ref().map(|review| format!("{}: {}", words.say(SEE), place(words, review))));
        return Some((format!("{} {title}", words.say(verdict)), Some(all.join("\n"))));
    }
    mail_access.as_ref()?;
    let verdict = match outcome.as_deref() {
        None => CLOSED,
        Some("connected") => Text("Connected", "Connectée"),
        Some(_) => NOT_NOW,
    };
    Some((format!("{} {}", words.say(verdict), words.say(MAILBOX)), None))
}

/// Where a person was to look first.
fn place(words: &Words, review: &Surface) -> String {
    match review {
        Surface::Browser { url, .. } => url.clone(),
        Surface::File { path, line } => line.map_or(path.clone(), |line| format!("{path}:{line}")),
        Surface::Diff { path: Some(path) } => path.clone(),
        _ => words.say(CHANGES).into(),
    }
}
