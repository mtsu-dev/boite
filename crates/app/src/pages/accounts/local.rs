//! An agent that a person adds by the command that starts it: it speaks ACP, and Boite keeps it in a file of its own.

use super::Hand;
use crate::{
    app::Order,
    facts::Mark,
    form::{CONTROL, Field, Form},
    pages::mcp::typed,
    sheet::{Look, icon_button, spinner},
    texts::{ADD, ADD_VARIABLE, ARGS, ARGS_HINT, CANCEL, COMMAND, FILL_IN, NAME, REMOVE_IT, Text, VALUE},
    theme::icon,
    words::Words,
};
use api::providers::{AddLocal, LocalAgent};
use egui::{Rect, pos2, vec2};
use std::mem;

pub const TITLE: Text = Text("Local ACP command", "Commande ACP locale");
const ABOUT: Text = Text(
    "Any agent that speaks ACP, started from its own command. It keeps its own sign-in and settings, and lists its models itself. Each argument is passed exactly as written, with no shell.",
    "N'importe quel agent qui parle ACP, lancé par sa propre commande. Il garde sa connexion et ses réglages, et liste lui-même ses modèles. Chaque argument est passé tel quel, sans shell.",
);
const NAME_HINT: Text = Text("My agent", "Mon agent");
const COMMAND_HINT: Text = Text("my-agent", "mon-agent");
const COMMAND_ABOUT: Text = Text(
    "A program on PATH, or its full path. On Windows, the program itself rather than a .cmd launcher.",
    "Un programme du PATH, ou son chemin complet. Sous Windows, le programme lui-même plutôt qu'un lanceur .cmd.",
);
const ENV: Text = Text("Environment", "Environnement");
const ENV_ABOUT: Text = Text(
    "Saved in plain text in the provider file. Keep API keys in the agent's own sign-in.",
    "Enregistré en clair dans le fichier du fournisseur. Gardez les clés d'API dans la connexion de l'agent.",
);
const VARIABLE: Text = Text("Variable", "Variable");
const SAVE_IT: Text = Text("Add provider", "Ajouter le fournisseur");

/// What is written of one.
#[derive(Clone, Default)]
pub struct Local {
    name: String,
    command: String,
    args: String,
    env: Vec<(String, String)>,
    /// The field that is still empty.
    lacks: Option<Text>,
    /// What was asked of the core with it.
    sent: Option<Mark>,
    /// The person is in its first field.
    begun: bool,
}

pub fn show(form: &mut Form, hand: &mut Hand) {
    let (words, facts) = (form.view.set.words, &form.view.store.facts);
    let sent = hand.local.as_ref().and_then(|local| local.sent);
    if sent.and_then(|sent| facts.to::<AddLocal>(sent)).is_some_and(|answer| answer.is_ok()) {
        hand.local = None;
    }
    // Its title is a line of the card, which a search leads to all the same.
    let is_sought = form.goal.take_if(|goal| *goal == words.say(TITLE)).is_some();
    let mut done = false;
    form.card("", |form| {
        form.about(words.say(ABOUT));
        let line = form.line(words.say(TITLE), "", 120.0);
        if is_sought {
            form.ui.scroll_to_rect(line.expand(12.0), Some(egui::Align::TOP));
        }
        match &mut hand.local {
            Some(local) => form.part("local", true, |form| done = local.fields(form)),
            local
                if form
                    .end(&mut line.right(), line.center().y, (Some(icon::PLUS), words.say(ADD)), Look::Bare)
                    .clicked() =>
            {
                *local = Some(Local::default());
                // What was left there when the page was, is not of this one.
                form.written.clear();
            }
            None => {}
        }
    });
    if done {
        hand.local = None;
        form.written.clear();
    }
}

impl Local {
    /// Says whether the person gave up.
    fn fields(&mut self, form: &mut Form) -> bool {
        let words = form.view.set.words;
        let wide = Field { wide: 380.0, ..Field::default() };
        if !mem::replace(&mut self.begun, true) {
            form.take(words.say(NAME));
        }
        typed(form, words.say(NAME), "", &mut self.name, Field { hint: words.say(NAME_HINT), ..wide });
        form.about(words.say(COMMAND_ABOUT));
        typed(form, words.say(COMMAND), "", &mut self.command, Field { hint: words.say(COMMAND_HINT), ..wide });
        let args = form.prose(words.say(ARGS), "", &self.args, words.say(ARGS_HINT));
        if let Some(args) = args.or_else(|| form.held(words.say(ARGS)).map(Into::into)) {
            self.args = args;
        }
        form.about(words.say(ENV_ABOUT));
        if form.button(words.say(ENV), "", words.say(ADD_VARIABLE), Look::Outline) {
            self.env.push(Default::default());
        }
        let gone = (0..self.env.len()).filter(|nth| variable(form, &mut self.env[*nth], *nth)).last();
        if let Some(nth) = gone {
            self.env.remove(nth);
            // The fields are named by their place.
            form.written.clear();
        }
        self.end(form)
    }

    /// Why it was not added, and the two buttons.
    fn end(&mut self, form: &mut Form) -> bool {
        let (words, danger) = (form.view.set.words, form.view.set.theme.danger);
        let answer = self.sent.and_then(|sent| form.view.store.facts.to::<AddLocal>(sent));
        if let Some(name) = self.lacks {
            form.note(&words.fill(FILL_IN, words.say(name)), danger);
        } else if let Some(Err(problem)) = answer {
            form.note(problem, danger);
        }
        let rect = form.room(CONTROL + 20.0);
        let (mut right, middle) = (rect.right(), rect.center().y);
        let waits = self.sent.is_some() && answer.is_none();
        if form.end(&mut right, middle, (None, words.say(SAVE_IT)), Look::Primary).clicked() && !waits {
            self.lacks = self.empty();
            self.sent = self.lacks.is_none().then(Mark::next);
            if let Some(sent) = self.sent {
                form.orders.push(Order::learn_to::<AddLocal>(sent, self.agent()));
            }
        }
        if waits {
            spinner(form.ui, pos2(right - 16.0, middle), 6.0, form.view.set.theme.accent_text);
            right -= 36.0;
        }
        form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked()
    }

    fn empty(&self) -> Option<Text> {
        let all = [(NAME, &self.name), (COMMAND, &self.command)];
        all.into_iter().find(|(_, text)| text.trim().is_empty()).map(|(name, _)| name)
    }

    /// A value without a name is sent, for the core to refuse it: it is not lost in silence.
    fn agent(&self) -> LocalAgent {
        let env = self.env.iter().filter(|(key, value)| !key.trim().is_empty() || !value.is_empty());
        LocalAgent {
            name: self.name.clone(),
            command: self.command.clone(),
            args: self.args.lines().filter(|line| !line.is_empty()).map(Into::into).collect(),
            env: env.map(|(key, value)| (key.trim().into(), value.clone())).collect(),
        }
    }
}

/// The name of a variable and its value on one line. Says whether it is to go.
fn variable(form: &mut Form, (key, value): &mut (String, String), nth: usize) -> bool {
    let words: &Words = form.view.set.words;
    let rect = form.room(CONTROL + 20.0);
    let (top, middle) = (rect.center().y - CONTROL / 2.0, rect.center().y);
    let half = (rect.width() - 48.0) / 2.0;
    for (left, name, text) in [(rect.left(), VARIABLE, &mut *key), (rect.left() + half + 8.0, VALUE, value)] {
        let place = Rect::from_min_size(pos2(left, top), vec2(half, CONTROL));
        let called = format!("{} {}", words.say(name), nth + 1);
        let written = form.write(place, &called, text, Field { hint: words.say(name), ..Field::default() });
        if let Some(now) = written.or_else(|| form.held(&called).map(Into::into)) {
            *text = now;
        }
    }
    let name = words.fill(REMOVE_IT, if key.is_empty() { words.say(VARIABLE) } else { key });
    icon_button(form.ui, form.view.set, pos2(rect.right() - 14.0, middle), icon::CLOSE, 14.0, &name, true)
}
