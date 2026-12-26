//! The card of a mochi that waits for a go, that by which it may read mails, and what stays of a question once it is
//! over.

use super::plan;
use crate::{
    app::{Order, View},
    sheet::{Look, Setter, Sheet},
    store::News,
    texts::{CHANGES, NOT_NOW, Text},
    theme::{Face, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme},
    words::Words,
};
use api::{
    mails::{Connect, ConnectParams},
    messages::Part,
    panel::Surface,
    questions::{DecisionAsk, OpenPage, Question, QuestionAnswer, SkipParams},
};
use egui::{Color32, Rect, Vec2, pos2, vec2};

const GOES: Text = Text("Exactly what goes:", "Voilà exactement ce qui part\u{a0}:");
const UNDONE: Text = Text("Not done: {}", "Pas fait\u{a0}: {}");
const REVIEW: Text = Text("Review", "Voir");
const LATER: Text = Text("Not yet", "Pas encore");
const CLOSED: Text = Text("Closed without an answer", "Fermée sans réponse");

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

const UNANSWERED: Text = Text("Not answered: {}", "Sans réponse\u{a0}: {}");
const FILES: Text = Text("Files given: {}", "Fichiers fournis\u{a0}: {}");

/// Nothing for a question of another kind.
pub fn show(view: &View, asked: &Question, width: f32) -> Option<Sheet> {
    let words = view.set.words;
    let pick = |option: &str| Order::Pick(option.into());
    if let Some(decision) = &asked.decision {
        let (title, lines, undone) = said(words, &asked.text, decision);
        let review = SkipParams { thread_id: asked.thread_id, question_id: asked.id };
        let review = decision.review.as_ref().map(|_| (REVIEW, Look::Outline, Order::tell::<OpenPage>(review)));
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

struct Card<'a> {
    set: &'a Setter<'a>,
    sheet: Sheet,
    width: f32,
    top: f32,
}

impl<'a> Card<'a> {
    fn new(set: &'a Setter<'a>, title: &str, width: f32) -> Self {
        let theme = set.theme;
        let mut sheet = Sheet::default();
        let title = set.text(title, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), width - 80.0);
        sheet.fill(Rect::from_center_size(pos2(22.0, 26.0), Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
        let top = 14.0 + title.size().y + 8.0;
        sheet.text(pos2(38.0, 14.0), title);
        Self { set, sheet, width, top }
    }

    /// One of the things that go is in ink, and what is said of them is not.
    fn line(&mut self, text: &str, goes: bool) {
        let theme = self.set.theme;
        let (size, ink) = if goes { (TEXT_BODY, theme.foreground) } else { (TEXT_META, theme.muted) };
        let line = self.set.text(text, Theme::text(Face::Text, size, ink), self.width - 52.0);
        let below = self.top + line.size().y + 5.0;
        self.sheet.text(pos2(38.0, self.top), line);
        self.top = below;
    }

    /// Its buttons, from the right.
    fn foot<const N: usize>(mut self, ways: [Option<(Text, Look, Order)>; N]) -> Sheet {
        let (middle, mut right) = (self.top + 23.0, self.width - 14.0);
        for (name, look, order) in ways.into_iter().flatten() {
            right = self.sheet.button(self.set, right, middle, self.set.words.say(name), look, order) - 8.0;
        }
        let line = Rect::from_min_size(pos2(14.0, middle + 26.0), vec2(self.width - 28.0, 1.0));
        self.sheet.fill(line, 0, self.set.theme.border, Color32::TRANSPARENT);
        self.sheet
    }
}

/// What a question that is over leaves in the conversation, and what its card said. Nothing while it waits.
pub fn receipt(words: &Words, part: &Part) -> Option<(String, Option<String>)> {
    let Part::Question { text, options, answer: Some(answer), decision, mail_access, .. } = part else {
        return None;
    };
    let first = |answer: &QuestionAnswer| answer.option_ids.first().map_or(String::new(), Clone::clone);
    let outcome = answer.as_ref().map(first);
    let known = decision.as_ref().and_then(|decision| serde_json::from_value::<DecisionAsk>(decision.clone()).ok());
    if let Some(decision) = known {
        let verdict = match outcome.as_deref() {
            None => CLOSED,
            Some("go") => Text("Go given", "Feu vert donné"),
            Some("later") => LATER,
            Some(_) => Text("Dismissed", "Écartée"),
        };
        let (title, lines, undone) = said(words, text, &decision);
        let mut all = vec![words.say(GOES).to_string()];
        all.extend(lines);
        all.push(words.fill(UNDONE, undone));
        all.extend(decision.review.as_ref().map(|review| format!("{}: {}", words.say(REVIEW), place(words, review))));
        return Some((format!("{} {title}", words.say(verdict)), Some(all.join("\n"))));
    }
    if mail_access.is_some() {
        let verdict = match outcome.as_deref() {
            None => CLOSED,
            Some("connected") => Text("Connected", "Connectée"),
            Some(_) => NOT_NOW,
        };
        return Some((format!("{} {}", words.say(verdict), words.say(MAILBOX)), None));
    }
    let Some(answer) = answer else {
        return Some((words.fill(UNANSWERED, text), None));
    };
    let picked = options.iter().filter(|option| answer.option_ids.contains(&option.id));
    let given = picked.map(|option| option.label.clone()).chain(answer.text.clone()).collect::<Vec<_>>().join(", ");
    let files = answer.attachments.iter().flatten().filter_map(|file| file.name.clone()).collect::<Vec<_>>().join(", ");
    let files = (!files.is_empty()).then(|| words.fill(FILES, files));
    Some((format!("{text} {given}").trim_end().into(), files))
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
