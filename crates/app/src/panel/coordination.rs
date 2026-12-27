//! Who a conversation is linked with: whether the other agents may find it, read it and write to it, from how far, what
//! it owns, and those it can write to.

use crate::{
    app::View,
    form::{self, Form, Written},
    texts::{ADVANCED_SETTINGS, PAUSED, REFRESH, RUNNING, Text},
    theme::{Theme, icon},
    words::Words,
};
use api::{
    ThreadId,
    letters::Mode,
    talk::{Config, Contact, Directory, Talk},
    threads::ThreadStatus,
};
use egui::{Context, Id, Rect, Ui};

pub const LINKED: Text = Text("Linked conversations", "Conversations liées");
pub const UNLINKED: Text = Text("Off", "Désactivée");
const REACHED_BY_NONE: Text = Text(
    "Other agents cannot find, read or contact this conversation.",
    "Les autres agents ne peuvent ni trouver, ni lire, ni contacter cette conversation.",
);
const REACHED_BY_ALL: Text = Text(
    "Other agents here and on linked machines can find this conversation, read it and message it.",
    "Les agents de cette machine et des machines liées peuvent trouver cette conversation, la lire et lui écrire.",
);
const REACHED_BY_PROJECT: Text = Text(
    "Other agents of this project on this machine can find this conversation, read it and message it.",
    "Les agents de ce projet sur cette machine peuvent trouver cette conversation, la lire et lui écrire.",
);
const RESOURCES: Text = Text("Resources and responsibilities", "Ressources et responsabilités");
const RESOURCES_HINT: Text =
    Text("What this agent owns, can answer, or should avoid", "Ce que cet agent gère, peut expliquer ou doit éviter");
const REMOTE: Text = Text("Across projects and machines", "Entre projets et machines");
const REMOTE_HINT: Text = Text(
    "Let agents in other projects and on linked machines find this conversation, read it and message it. Both conversations must enable this. It only narrows Settings > General > Other conversations an agent reaches, never widens it.",
    "Permettre aux agents des autres projets et des machines liées de trouver cette conversation, de la lire et de lui écrire. Les deux conversations doivent activer ce choix. Il ne fait que restreindre Réglages > Général > Autres conversations qu'un agent atteint, sans jamais l'élargir.",
);
const SUSPEND: Text = Text("Pause coordination", "Suspendre la coordination");
const GO_ON: Text = Text("Resume coordination", "Reprendre la coordination");
const SUSPEND_HINT: Text = Text(
    "Suspends the automatic delivery of messages until you resume coordination.",
    "Suspend la remise automatique des messages jusqu'à ce que vous repreniez la coordination.",
);
const SENT: Text = Text("{} messages sent this hour", "{} messages envoyés cette heure");
const WOKEN: Text = Text(
    "Other agents woke this conversation {} times this hour",
    "D'autres agents ont réveillé cette conversation {} fois cette heure",
);
const CONTACTS: Text = Text("Authorized contacts", "Contacts autorisés");
const NO_CONTACTS: Text = Text(
    "No contact yet. Other conversations this conversation can reach show here once their Linked conversations is On.",
    "Aucun contact pour le moment. Les autres conversations que cette conversation peut atteindre apparaissent ici dès que leurs Conversations liées sont activées.",
);
const NO_ANSWER: Text = Text("Unavailable contacts", "Contacts indisponibles");
/// The most letters of what it owns that the core takes.
const LONGEST: usize = 500;

/// What a person has in hand here, kept while the window is open: what they wrote is there when they come back.
#[derive(Clone, Default)]
pub struct Linked {
    pub is_open: bool,
    written: Written,
    /// What was written last and given to the core.
    given: Option<String>,
    /// How tall all of it was when it was last drawn.
    tall: Option<f32>,
}

/// Whether its letters wait for the person. The core pauses by itself what nobody wrote in yet, and nothing waits there.
pub fn is_cut(talk: &Talk) -> bool {
    talk.config.mode != Mode::Off && talk.config.paused && (!talk.auto_paused || !talk.messages.is_empty())
}

/// What the core said of it.
pub struct Told<'a> {
    pub talk: &'a Talk,
    pub contacts: Option<&'a Result<Directory, String>>,
    /// Why the core did not take the last change.
    pub refused: Option<&'a str>,
    /// It has not answered the last one yet.
    pub is_asked: bool,
}

pub enum Asked {
    Keep(Config),
    Contacts,
}

impl Linked {
    fn id(thread: ThreadId) -> Id {
        Id::unique(("linked", thread))
    }

    pub fn of(ctx: &Context, thread: ThreadId) -> Self {
        ctx.data(|data| data.get_temp(Self::id(thread))).unwrap_or_default()
    }

    pub fn stay(self, ctx: &Context, thread: ThreadId) {
        ctx.data_mut(|data| data.insert_temp(Self::id(thread), self));
    }

    /// Over the letters, as tall as it needs and never most of the panel. Gives where it ends, and what was asked.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        place: Rect,
        told: &Told,
        orders: &mut Vec<crate::app::Order>,
    ) -> (f32, Option<Asked>) {
        let tall = self.tall.unwrap_or(150.0).min(place.height() * 0.6);
        let place = place.with_max_y(place.top() + tall);
        let mut asked = None;
        let Self { written, given, tall, .. } = self;
        form::page(ui, *view, (place, f32::INFINITY, "linked"), (written, orders), |form| {
            let top = form.ui.cursor().top();
            asked = all(form, given, told);
            *tall = Some(form.ui.cursor().top() - top + 64.0);
        });
        ui.painter().hline(place.x_range(), place.bottom(), Theme::hairline(view.set.theme.border));
        (place.bottom(), asked)
    }
}

fn all(form: &mut Form, given: &mut Option<String>, told: &Told) -> Option<Asked> {
    let (words, theme, config) = (form.view.set.words, form.view.set.theme, &told.talk.config);
    let is_on = config.mode != Mode::Off;
    let (mut asked, mut shows) = (None, false);
    form.card("", |form| {
        if let Some(refused) = told.refused {
            form.note(refused, theme.danger);
        }
        let reached = match config.mode {
            Mode::Off => REACHED_BY_NONE,
            Mode::Brief | Mode::Team if config.remote => REACHED_BY_ALL,
            Mode::Brief | Mode::Team => REACHED_BY_PROJECT,
        };
        if form.switch(words.say(LINKED), words.say(reached), is_on) {
            asked = Some(Asked::Keep(match is_on {
                true => Config { mode: Mode::Off, paused: false, ..config.clone() },
                false => Config { mode: Mode::Brief, ..config.clone() },
            }));
        }
        shows = is_on && form.unfold(words.say(ADVANCED_SETTINGS));
    });
    if !shows {
        return asked;
    }
    form.card("", |form| asked = finer(form, given, told).map(Asked::Keep).or(asked.take()));
    form.card(words.say(CONTACTS), |form| {
        if contacts(form, told.contacts) {
            asked = Some(Asked::Contacts);
        }
    });
    asked
}

/// What it owns, from how far it is reached, what it wrote in the last hour, and a pause.
fn finer(form: &mut Form, given: &mut Option<String>, told: &Told) -> Option<Config> {
    let (words, theme, config) = (form.view.set.words, form.view.set.theme, &told.talk.config);
    let name = words.say(RESOURCES);
    // What the core did not take is written again in the field.
    if !told.is_asked
        && let Some(text) = given.take().filter(|text| *text != config.resources)
        && form.held(name).is_none()
    {
        form.put_back(name, text);
    }
    let mut changed = None;
    let over = form.held(name).map(|text| text.encode_utf16().count()).filter(|count| *count > LONGEST);
    if let Some(resources) = form.prose(name, "", &config.resources, words.say(RESOURCES_HINT)) {
        if resources.encode_utf16().count() > LONGEST {
            form.put_back(name, resources);
        } else {
            *given = Some(resources.clone());
            changed = Some(Config { resources, ..config.clone() });
        }
    }
    if let Some(count) = over {
        form.remark(&format!("{count} / {LONGEST}"), theme.danger);
    }
    if form.switch(words.say(REMOTE), words.say(REMOTE_HINT), config.remote) {
        changed = Some(Config { remote: !config.remote, ..config.clone() });
    }
    let does = words.say(if config.paused { GO_ON } else { SUSPEND });
    if form.does(if config.paused { words.say(PAUSED) } else { does }, words.say(SUSPEND_HINT), does) {
        changed = Some(Config { paused: !config.paused, ..config.clone() });
    }
    form.note(&format!("{}\n{}", words.fill(SENT, told.talk.sent), words.fill(WOKEN, told.talk.wakes)), theme.muted);
    changed
}

/// Those its agent may write to. Says whether a person wants them read again.
fn contacts(form: &mut Form, known: Option<&Result<Directory, String>>) -> bool {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let Some(known) = known else {
        form.wait();
        return false;
    };
    match known {
        Err(problem) => form.note(problem, theme.danger),
        Ok(known) => {
            if known.agents.is_empty() {
                form.note(words.say(NO_CONTACTS), theme.muted);
            }
            for (nth, contact) in known.agents.iter().enumerate() {
                form.part(nth, true, |form| {
                    form.outcome(&contact.title, &facts(contact), (stands(words, contact.status), theme.muted));
                });
            }
            if !known.unavailable.is_empty() {
                form.sign(icon::ALERT);
                form.outcome(words.say(NO_ANSWER), &known.unavailable.join("\n"), ("", theme.muted));
            }
        }
    }
    form.does("", "", words.say(REFRESH))
}

/// Where it is and what it owns, on one line.
fn facts(contact: &Contact) -> String {
    let facts = [contact.project.as_deref().unwrap_or_default(), &contact.machine, &contact.agent, &contact.resources];
    facts.into_iter().filter(|fact| !fact.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn stands(words: &Words, status: ThreadStatus) -> &'static str {
    words.say(match status {
        ThreadStatus::Idle => Text("idle", "au repos"),
        ThreadStatus::Queued => Text("queued", "en attente"),
        ThreadStatus::Running => RUNNING,
        ThreadStatus::Waiting => Text("waiting for you", "vous attend"),
        ThreadStatus::Error => Text("error", "erreur"),
    })
}
