//! What a person says of a problem, which becomes an issue about Boite. They read the text of it before it leaves.

use crate::{
    app::Order,
    ask::Ask,
    facts::Mark,
    form::{CONTROL, Field, Form},
    lit, outside,
    pages::policy,
    sheet::Look,
    texts::{CANCEL, OPEN, PREVIEW, SHOW_IN_FOLDER, Text},
    theme::{Face, Theme, icon},
    words::Words,
};
use api::{
    logs::{Drafted, Issue, IssueParams, Login},
    policy::Rule,
};
use egui::{Id, Rect, pos2};
use std::path::PathBuf;

pub const TITLE: Text = Text("Report a problem", "Signaler un problème");
const HINT: Text = Text(
    "Drafts an issue on GitHub for Boite with your description and, if you agree, the anonymized logs.",
    "Prépare un ticket GitHub pour Boite avec votre description et, si vous l'acceptez, les journaux anonymisés.",
);
const SUBJECT: Text = Text("Title", "Titre");
const SUBJECT_HINT: Text = Text("What went wrong, in a few words", "Ce qui n'a pas marché, en quelques mots");
const SHORT: Text = Text("A title needs at least {} characters.", "Un titre compte au moins {} caractères.");
const LONG: Text = Text("A title has at most {} characters.", "Un titre compte au plus {} caractères.");
const STORY: Text = Text("What happened", "Ce qui s'est passé");
const STORY_HINT: Text = Text(
    "What you did, what you expected and what you saw",
    "Ce que vous avez fait, ce que vous attendiez et ce que vous avez vu",
);
const NEEDED: Text =
    Text("Say what happened to preview the issue.", "Décrivez ce qui s'est passé pour prévisualiser le ticket.");
const LOGS: Text = Text("Include anonymized logs", "Joindre les journaux anonymisés");
const PREVIEW_HINT: Text = Text("This is the text the issue will contain.", "Voici le texte que contiendra le ticket.");
const CREATE: Text = Text("Create the issue", "Créer le ticket");
const GITHUB: Text = Text("Open on GitHub", "Ouvrir sur GitHub");
const NO_LOGIN: Text = Text(
    "GitHub CLI is not set up on this machine, so the issue opens in your browser.",
    "GitHub CLI n'est pas configuré sur cette machine\u{a0}: le ticket s'ouvre dans votre navigateur.",
);
const DRAG: Text = Text("Drag {} into it to attach the full logs.", "Glissez-y {} pour joindre les journaux complets.");
const CREATED: Text = Text("Issue created", "Ticket créé");
const LEAST: usize = 4;
const MOST: usize = 200;

/// The text that was asked for, and whether it was to leave.
#[derive(Clone)]
struct Asked {
    mark: Mark,
    of: (String, String, bool),
    goes: bool,
    /// The visit of the page it was asked in, whose answers go with it.
    age: u64,
    /// Its answer was read by the person.
    seen: bool,
}

#[derive(Clone, Default)]
struct Hand {
    bare: bool,
    asked: Option<Asked>,
    created: Option<String>,
}

/// Whether the person is at it, until the window is shut.
fn is_open(form: &Form) -> bool {
    form.ui.data(|data| data.get_temp(Id::unique("problem report is open"))).unwrap_or_default()
}

/// The button that opens it, unless this machine sends none: the core refuses it too.
pub fn button(form: &mut Form, left: &mut f32, middle: f32) {
    if policy::lock(&form.view, &[Rule::IssueReports]).is_some() {
        return;
    }
    let (words, open) = (form.view.set.words, is_open(form));
    let pressed = form.start(left, middle, (Some(icon::BUG), words.say(TITLE)), Look::Primary);
    form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
    if pressed.on_hover_text(words.say(HINT)).clicked() {
        form.ui.data_mut(|data| data.insert_temp(Id::unique("problem report is open"), !open));
    }
    *left += 4.0;
}

pub fn show(form: &mut Form) {
    let id = Id::unique("problem report");
    if is_open(form) && policy::lock(&form.view, &[Rule::IssueReports]).is_none() {
        // It outlives the page: what was written and not sent is there when the person comes back.
        let mut hand: Hand = form.ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let answer = |asked: &Asked| form.view.store.facts.to::<Issue>(asked.mark).is_some();
        // What is written stays as it is while it leaves: its answer is of that text.
        let leaves = hand.asked.as_ref().is_some_and(|asked| asked.goes && !answer(asked));
        form.part("report", !leaves, |form| inside(form, &mut hand));
        form.ui.data_mut(|data| data.insert_temp(id, hand));
    }
}

fn inside(form: &mut Form, hand: &mut Hand) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let [subject, story] = [SUBJECT, STORY].map(|name| words.say(name));
    let look = Field { wide: 420.0, stays: true, ..Field::default() };
    form.field(subject, "", "", Field { hint: words.say(SUBJECT_HINT), ..look });
    let title = form.held(subject).unwrap_or_default().trim().to_string();
    let long = title.chars().count();
    if (1..LEAST).contains(&long) {
        form.remark(&words.fill(SHORT, LEAST), theme.muted);
    } else if long > MOST {
        form.remark(&words.fill(LONG, MOST), theme.danger);
    }
    form.line(story, "", 0.0);
    let place = form.more(136.0);
    let tall = Field { hint: words.say(STORY_HINT), tall: true, stays: true, ..Field::default() };
    form.write(place.with_max_y(place.bottom() - 16.0), story, "", tall);
    let told = form.held(story).unwrap_or_default().trim().to_string();
    let is_titled = (LEAST..=MOST).contains(&long);
    if is_titled && told.is_empty() {
        form.remark(words.say(NEEDED), theme.muted);
    }
    if form.switch(words.say(LOGS), "", !hand.bare) {
        hand.bare = !hand.bare;
    }
    let now = (title, told, !hand.bare);
    // What leaves is what was read: a word changed since asks for another one.
    let age = form.view.store.facts.age;
    // The answer to one that left still says what became of it, however many pages were seen since.
    hand.asked.take_if(|asked| asked.of != now || asked.age != age && (asked.seen || !asked.goes));
    let asked = &mut hand.asked;
    let answer = asked.as_ref().and_then(|asked| form.view.store.facts.to::<Issue>(asked.mark));
    let is_busy = asked.is_some() && answer.is_none();
    if let Some(asked) = asked {
        asked.seen |= answer.is_some();
    }
    let draft = answer.and_then(Result::ok);
    if let Some(Err(why)) = answer {
        form.note(why, theme.danger);
    }
    if let Some(url) = draft.and_then(|draft| draft.url.clone()) {
        hand.created = Some(url);
        hand.asked = None;
        form.forget(subject);
        form.forget(story);
    }
    if let Some(draft) = draft {
        preview(form, words, draft);
    }
    if let Some(url) = &hand.created
        && form.button(words.say(CREATED), "", words.say(OPEN), Look::Outline)
    {
        form.orders.push(Order::Visit(url.clone()));
    }
    let may = is_titled && !now.1.is_empty() && !is_busy;
    buttons(form, hand, (now, may), draft);
}

/// The text of the issue, and how it leaves.
fn preview(form: &mut Form, words: &'static Words, draft: &Drafted) {
    let theme = form.view.set.theme;
    form.about(words.say(PREVIEW_HINT));
    form.fact(words.say(PREVIEW), &draft.repository);
    let text = form.view.set.text(&draft.body, Theme::text(Face::Mono, 12.0, theme.foreground), form.wide());
    let place = form.more(text.size().y.min(240.0) + 12.0);
    let id = form.ui.scope_id().with("preview");
    form.ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
        let read = |ui: &mut egui::Ui| lit::label(ui, text);
        egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, read);
    });
    if let Some(why) = &draft.error {
        form.note(why, theme.danger);
    }
    if draft.gh != Login::Ready {
        form.remark(words.say(NO_LOGIN), theme.muted);
        // It is on the disk of the machine that made it.
        if let Some(path) = draft.export_path.as_ref().filter(|_| !form.view.store.afar) {
            let path = PathBuf::from(path);
            let name = path.file_name().unwrap_or_default().display().to_string();
            if form.button(&words.fill(DRAG, name), "", words.say(SHOW_IN_FOLDER), Look::Bare) {
                form.orders.push(Order::Ask(Ask::by("show", move |link| outside::show(link, words, path.clone()))));
            }
        }
    }
}

/// The next step at the end of the card, and the way to give up what is written.
fn buttons(form: &mut Form, hand: &mut Hand, (now, may): ((String, String, bool), bool), draft: Option<&Drafted>) {
    let words = form.view.set.words;
    let [subject, story] = [SUBJECT, STORY].map(|name| words.say(name));
    let place = form.more(CONTROL + 20.0);
    let (mut right, middle) = (place.right(), place.top() + CONTROL / 2.0 + 4.0);
    let does = match draft {
        None => PREVIEW,
        Some(draft) if draft.gh == Login::Ready => CREATE,
        Some(_) => GITHUB,
    };
    let wide = crate::form::button_wide(form.view.set, words.say(does));
    let next = Rect::from_min_max(pos2(right - wide, middle - CONTROL / 2.0), pos2(right, middle + CONTROL / 2.0));
    right -= wide + 8.0;
    let goes = form.ui.add_enabled_ui(may, |ui| {
        crate::form::button(ui, form.view.set, next, (words.say(TITLE), words.say(does)), Look::Primary)
    });
    match draft {
        _ if !goes.inner => {}
        Some(draft) if draft.gh != Login::Ready => form.orders.push(Order::Visit(draft.prefill_url.clone())),
        draft => {
            let age = form.view.store.facts.age;
            let asked = Asked { mark: Mark::next(), of: now.clone(), goes: draft.is_some(), age, seen: false };
            let params = IssueParams {
                thread_id: None,
                title: now.0.clone(),
                description: now.1.clone(),
                include_logs: Some(now.2),
                submit: Some(asked.goes),
            };
            form.orders.push(Order::learn_to::<Issue>(asked.mark, params));
            hand.asked = Some(asked);
            hand.created = None;
        }
    }
    let is_written = !now.0.is_empty() || !now.1.is_empty();
    if is_written && form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
        form.forget(subject);
        form.forget(story);
        hand.asked = None;
    }
}
