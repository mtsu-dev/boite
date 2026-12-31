//! A trigger as a person writes it: where the event comes from, what the mochi is to do, and how often at most. What is
//! typed stays until the core took it or the person lets it go.

mod mailbox;

use super::{DISCARD, kind::Kind, mail::Going, reaches, saved};
use crate::{
    app::Order,
    facts::Mark,
    form::{Field, Form, button, button_wide, sure_button, sure_wide},
    mochis::{Here, sheet::beside},
    pages::mcp::typed,
    sheet::Look,
    texts::{CANCEL, NAME, PROJECT, SAVE, Text},
};
use api::{
    MailboxId, MochiId, ProjectId, TriggerId,
    core::Overheard,
    triggers::{Draft, Moment, Save, SaveParams, Source, Trigger},
};
use egui::UiBuilder;

const SOURCE: Text = Text("Event source", "Source de l'événement");
const TASK: Text = Text("What should the mochi do?", "Que doit faire le mochi\u{a0}?");
const CRITICAL: Text = Text("Only active P0 and P1 incidents", "Seulement les incidents P0 et P1 actifs");
const NO_PROJECTS: Text =
    Text("No active project on this machine for this mochi.", "Aucun projet actif sur cette machine pour ce mochi.");
const PATTERNS: Text = Text("Paths or globs, separated by commas", "Chemins ou motifs séparés par des virgules");
const PATTERNS_HINT: Text = Text("All paths if empty", "Tous les chemins si vide");
const DEBOUNCE: Text = Text("Group changes for (ms)", "Regrouper les changements pendant (ms)");
const COOLDOWN: Text = Text("Wakes at most every (seconds)", "Délai minimal entre deux réveils (secondes)");
const COOLDOWN_HINT: Text = Text(
    "However many events come, this trigger wakes the mochi no more often than this.",
    "Quel que soit le nombre d'événements, ce déclencheur ne réveille pas le mochi plus souvent.",
);
const DROPS_SECRET: Text = Text(
    "Changing this trigger away from Webhook deletes its endpoint secret immediately.",
    "Changer la source de ce déclencheur supprime immédiatement le secret de son webhook.",
);
const CHANGED: Text = Text(
    "This trigger changed elsewhere. Reopen it to see the latest settings.",
    "Ce déclencheur a été modifié ailleurs. Rouvrez-le pour voir les derniers réglages.",
);
const MOMENTS: [(Moment, Text); 5] = [
    (Moment::CiFailed, Text("CI failed", "Échec de la CI")),
    (Moment::ReviewRequested, Text("Review requested", "Revue demandée")),
    (Moment::ChangesRequested, Text("Changes requested", "Modifications demandées")),
    (Moment::Conflict, Text("Merge conflict", "Conflit de fusion")),
    (Moment::Merged, Text("Merged", "Fusionnée")),
];

/// All that a person fills in, but for the mailbox.
#[derive(Clone, PartialEq)]
struct Fields {
    kind: Kind,
    name: String,
    prompt: String,
    cooldown: String,
    project: Option<ProjectId>,
    patterns: String,
    debounce: String,
    critical_only: bool,
    events: Vec<Moment>,
}

pub struct Plan {
    /// Tells its fields from those of the same trigger, opened another time.
    key: Mark,
    mochi: MochiId,
    before: Option<Trigger>,
    began: Fields,
    now: Fields,
    mail: mailbox::Mail,
    /// On its way to the core.
    sent: Option<Mark>,
}

impl Plan {
    pub fn new(here: &Here) -> Self {
        let fields = Fields {
            kind: Kind::Webhook,
            name: String::new(),
            prompt: String::new(),
            cooldown: "60".into(),
            project: None,
            patterns: String::new(),
            debounce: "500".into(),
            critical_only: true,
            events: MOMENTS.map(|(moment, _)| moment).into(),
        };
        let mail = mailbox::Mail::new();
        Self {
            key: Mark::next(),
            mochi: here.profile.id,
            before: None,
            began: fields.clone(),
            now: fields,
            mail,
            sent: None,
        }
    }

    pub fn from(trigger: &Trigger, here: &Here) -> Self {
        let mut plan = Self::new(here);
        let (now, own) = (&mut plan.now, &trigger.own);
        (now.kind, now.project) = (Kind::of(&own.source), own.source.project());
        (now.name, now.prompt) = (own.name.clone(), own.prompt.clone());
        now.cooldown = own.cooldown_seconds.to_string();
        match &own.source {
            Source::Webhook => {}
            Source::File { patterns, debounce_ms, .. } => {
                (now.patterns, now.debounce) = (patterns.join(", "), debounce_ms.to_string());
            }
            Source::Pr { events, .. } => now.events.clone_from(events),
            Source::Incidents { critical_only, .. } => now.critical_only = *critical_only,
            Source::Mail { mailbox_id, filter, triage } => {
                plan.mail = mailbox::Mail::of(*mailbox_id, *filter, triage.clone());
            }
        }
        (plan.began, plan.before) = (plan.now.clone(), Some(trigger.clone()));
        plan
    }

    /// With the client of Google asked for.
    pub fn asking(mut self) -> Self {
        self.mail.asks_client = true;
        self
    }

    pub fn of(&self) -> Option<TriggerId> {
        self.before.as_ref().map(|before| before.id)
    }

    pub fn is_written(&self) -> bool {
        self.now != self.began || self.mail.is_written()
    }

    pub fn linked(&mut self, mailbox: MailboxId) {
        self.mail.linked(mailbox);
    }

    pub fn refused(&mut self, why: String) {
        self.mail.refused(why);
    }

    /// What it listens to, once that is whole.
    fn source(&self, form: &Form, here: &Here) -> Option<Source> {
        let now = &self.now;
        let project = self.project(form, here);
        Some(match now.kind {
            Kind::Webhook => Source::Webhook,
            Kind::File => Source::File {
                project_id: project?,
                patterns: patterns(&now.patterns),
                debounce_ms: whole(&now.debounce, 50, 60_000)?.into(),
            },
            Kind::Pr if now.events.is_empty() => return None,
            Kind::Pr => Source::Pr { project_id: project?, events: now.events.clone() },
            Kind::Incidents => Source::Incidents { project_id: project?, critical_only: now.critical_only },
            Kind::Mail => self.mail.source(here)?,
        })
    }

    /// The one that was chosen, or the first. One that is off keeps the project that the mochi lost.
    fn project(&self, form: &Form, here: &Here) -> Option<ProjectId> {
        let mut all = form.view.store.projects.iter().filter(|project| reaches(here, project));
        let Some(chosen) = self.now.project else { return all.next().map(|project| project.id) };
        let keeps = self.before.as_ref().is_some_and(|before| {
            !before.own.enabled
                && Kind::of(&before.own.source) == self.now.kind
                && before.own.source.project() == Some(chosen)
        });
        (keeps || all.any(|project| project.id == chosen)).then_some(chosen)
    }

    /// The core counts what happens to it too, and only a change of what it says is one.
    fn is_old(&self, here: &Here) -> bool {
        let Some(before) = &self.before else { return false };
        let now = here.known.triggers.iter().find(|trigger| trigger.id == before.id);
        now.is_some_and(|now| now.config_revision.unwrap_or(now.revision) > before.revision)
    }

    /// The form. Says whether it is over.
    pub fn show(&mut self, form: &mut Form, here: &Here, going: &mut Option<Going>) -> bool {
        let taken = self.sent.and_then(|sent| form.view.store.facts.taken(sent));
        if taken.is_some() {
            self.sent = None;
        }
        let mut leaves = taken == Some(true);
        form.part(("trigger", self.key), true, |form| {
            self.head(form);
            match self.now.kind {
                Kind::Webhook => {}
                Kind::Mail => self.mail.show(form, here, (self.before.as_ref().map(|before| before.id), going)),
                Kind::File | Kind::Pr | Kind::Incidents => self.place(form, here),
            }
            let words = form.view.set.words;
            let [_, example] = self.now.kind.says();
            let task = words.say(TASK);
            let written = form.prose(task, "", &self.now.prompt, words.say(example));
            if let Some(now) = written.or_else(|| form.held(task).map(Into::into)) {
                self.now.prompt = now;
            }
            let small = Field { wide: 120.0, ..Field::default() };
            typed(form, words.say(COOLDOWN), words.say(COOLDOWN_HINT), &mut self.now.cooldown, small);
            leaves |= self.foot(form, here);
        });
        if leaves {
            // The client of a person stays nowhere.
            self.mail.forget(form);
        }
        leaves
    }

    fn head(&mut self, form: &mut Form) {
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        let registers = form.view.store.settings.get("incidents") == Some(&true.into());
        let kinds = [Kind::Webhook, Kind::File, Kind::Pr, Kind::Mail, Kind::Incidents];
        let kinds: Vec<_> = kinds
            .into_iter()
            .filter(|kind| *kind != Kind::Incidents || registers || self.now.kind == Kind::Incidents)
            .map(|kind| (kind, words.say(kind.name()).to_string()))
            .collect();
        self.now.kind = form.ways(words.say(SOURCE), &kinds, self.now.kind).unwrap_or(self.now.kind);
        form.remark(words.say(self.now.kind.says()[0]), theme.muted);
        typed(form, words.say(NAME), "", &mut self.now.name, Field::default());
    }

    /// What happens in a project.
    fn place(&mut self, form: &mut Form, here: &Here) {
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        let store = form.view.store;
        let chosen = self.project(form, here);
        let all = store.projects.iter().filter(|project| reaches(here, project) || Some(project.id) == chosen);
        let all: Vec<_> = all.map(|project| (Some(project.id), project.name.clone())).collect();
        if all.is_empty() {
            form.note(words.say(NO_PROJECTS), theme.muted);
        } else if let Some(project) = form.menu(words.say(PROJECT), "", &all, chosen) {
            self.now.project = project;
        }
        match self.now.kind {
            Kind::File => {
                let look = Field { hint: words.say(PATTERNS_HINT), wide: 340.0, ..Field::default() };
                typed(form, words.say(PATTERNS), "", &mut self.now.patterns, look);
                let small = Field { wide: 120.0, ..Field::default() };
                typed(form, words.say(DEBOUNCE), "", &mut self.now.debounce, small);
            }
            Kind::Incidents => {
                if form.switch(words.say(CRITICAL), "", self.now.critical_only) {
                    self.now.critical_only = !self.now.critical_only;
                }
            }
            _ => {
                let events = &mut self.now.events;
                form.more(4.0);
                form.inset(|form| {
                    for (moment, name) in MOMENTS {
                        let on = events.contains(&moment);
                        if form.pill(words.say(name), on).clicked() {
                            if on { events.retain(|one| *one != moment) } else { events.push(moment) }
                        }
                    }
                });
                form.more(12.0);
            }
        }
    }

    /// Its buttons, and what a person has to know before they press one. Says whether they let it go.
    fn foot(&mut self, form: &mut Form, here: &Here) -> bool {
        let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
        let drops = self.now.kind != Kind::Webhook && self.before.as_ref().is_some_and(|before| before.has_secret);
        let written = self.is_written();
        for (says, is_so) in [(CHANGED, self.is_old(here)), (DROPS_SECRET, drops)] {
            if is_so {
                form.remark(words.say(says), theme.danger);
            }
        }
        if self.now.kind == Kind::Mail && self.mail.chosen(here).is_none() {
            form.remark(words.say(mailbox::SAVE_WAITS), theme.muted);
        }
        // The core answers with its secret, and gives that to nobody whom anyone could overhear.
        let hides = self.now.kind == Kind::Webhook && self.before.as_ref().is_none_or(|before| !before.has_secret);
        let is_open = hides && form.view.store.link == Some(Overheard::Anywhere);
        if hides {
            form.overheard(form.view.store.link, false);
        }
        let cancel = ("trigger", words.say(if written { DISCARD } else { CANCEL }));
        let save = ("trigger", words.say(SAVE));
        let wide = |form: &Form, what: (&str, &str), sure| {
            if sure { sure_wide(form.ui, set, what) } else { button_wide(set, what.1) }
        };
        let wide = [wide(form, cancel, written), wide(form, save, drops)];
        let places = beside(form.line("", "", wide.iter().sum::<f32>() + 8.0), &wide);
        let leaves = match written {
            true => sure_button(form.ui, set, places[0], cancel),
            false => button(form.ui, set, places[0], cancel, Look::Bare),
        };
        let source = self.source(form, here).filter(|_| self.sent.is_none() && !is_open);
        let value = source.and_then(|source| self.value(source));
        let mut ui = form.ui.new_child(UiBuilder::new().max_rect(places[1]).id_salt("save"));
        if value.is_none() {
            ui.disable();
        }
        let saves = match drops {
            true => sure_button(&ui, set, places[1], save),
            false => button(&ui, set, places[1], save, Look::Primary),
        };
        if let Some(value) = value.filter(|_| saves) {
            let (mark, before) = (Mark::next(), self.before.as_ref());
            let (id, expected_revision) = (before.map(|before| before.id), before.map(|before| before.revision));
            let params = SaveParams { id, expected_revision, value, thread_id: None };
            form.orders.push(Order::hands::<Save>(mark, params, saved));
            self.sent = Some(mark);
        }
        leaves
    }

    /// What goes to the core, once the core can take it.
    fn value(&self, source: Source) -> Option<Draft> {
        let (name, prompt) = (self.now.name.trim(), self.now.prompt.trim());
        let cooldown_seconds = whole(&self.now.cooldown, 1, 86_400)?;
        (!name.is_empty() && !prompt.is_empty()).then(|| Draft {
            agent_id: self.mochi,
            name: name.into(),
            prompt: prompt.into(),
            enabled: self.before.as_ref().is_none_or(|before| before.own.enabled),
            cooldown_seconds,
            source,
        })
    }
}

/// A whole number that the core takes.
fn whole(text: &str, least: u32, most: u32) -> Option<u32> {
    text.trim().parse().ok().filter(|number| (least..=most).contains(number))
}

/// What the commas and the lines part, but for the commas of a glob.
fn patterns(text: &str) -> Vec<String> {
    let (mut all, mut deep) = (vec![String::new()], 0_u32);
    for sign in text.chars() {
        match sign {
            '{' | '[' => deep += 1,
            '}' | ']' => deep = deep.saturating_sub(1),
            _ => {}
        }
        if sign == '\n' || sign == ',' && deep == 0 {
            all.push(String::new());
        } else if let Some(last) = all.last_mut() {
            last.push(sign);
        }
    }
    let mut kept: Vec<String> = Vec::new();
    for one in all.iter().map(|one| one.trim()).filter(|one| !one.is_empty()) {
        if !kept.iter().any(|before| before == one) {
            kept.push(one.into());
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_comma_in_braces_is_of_the_glob() {
        assert_eq!(
            super::patterns("src/**/*.{ts,rs}, docs ,\nREADME.md, docs"),
            ["src/**/*.{ts,rs}", "docs", "README.md"]
        );
    }
}
