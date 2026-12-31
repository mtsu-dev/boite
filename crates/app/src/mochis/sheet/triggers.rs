//! What wakes a mochi from outside: a line for each webhook, folder, pull request, mailbox and register of incidents it
//! listens to, and the form of the one that is being written.

mod draft;
mod kind;
mod mail;

use super::Here;
use crate::{
    app::{Order, View},
    facts::{Fact, Facts},
    form::{Form, switch},
    sheet::Look,
    store::Store,
    texts::{COPY, EDIT, REMOVE, TEST, TOGGLE, Text},
    theme::icon,
    words::Words,
};
use api::{
    MochiId, TriggerId,
    mochis::Standing,
    projects::ProjectKind,
    triggers::{Draft, Outcome, Remove, Rotate, Save, SaveParams, Test, TestParams, Trigger, TriggerParams, Unwatched},
};
use draft::Plan;
use kind::Kind;
use mail::Going;

const MOST: usize = 50;
pub const TITLE: Text = Text("Triggers", "Déclencheurs");
pub const ADD: Text = Text("Add trigger", "Ajouter un déclencheur");
pub const NONE: Text = Text("No event triggers yet.", "Aucun déclencheur pour le moment.");
const ENDPOINT: Text = Text("Webhook URL", "URL du webhook");
const PATH: Text = Text("Webhook path on this mochi's machine", "Chemin du webhook sur la machine de ce mochi");
const LOCAL: Text = Text(
    "Local address only. Set a public URL or Tailscale Funnel to receive webhooks from external services.",
    "Adresse locale uniquement. Configurez une URL publique ou Tailscale Funnel pour recevoir des webhooks externes.",
);
const AUTH: Text = Text(
    "Send a POST with the secret as a Bearer token or X-Boite-Secret, or sign the body for X-Hub-Signature-256 with HMAC-SHA256.",
    "Envoyez une requête POST avec le secret dans un jeton Bearer ou X-Boite-Secret, ou signez le contenu avec HMAC-SHA256 pour X-Hub-Signature-256.",
);
const SECRET: Text = Text("Webhook secret", "Secret du webhook");
const SECRET_HINT: Text = Text(
    "Copy this secret now. Boite only shows it once.",
    "Copiez le secret maintenant. Boite ne l'affiche qu'une fois.",
);
const HIDE: Text = Text("Hide secret", "Masquer le secret");
const ROTATE: Text = Text("Rotate secret", "Renouveler le secret");
const ROTATES: Text =
    Text("The old secret stops working immediately.", "L'ancien secret cesse de fonctionner immédiatement.");
const REMOVES: Text = Text("This event will stop waking the mochi.", "Cet événement ne réveillera plus le mochi.");
const UNWATCHED: Text = Text(
    "Could not watch project files. Retrying.",
    "Surveillance des fichiers impossible. Nouvelle tentative en cours.",
);
const TOO_MANY: Text = Text(
    "Too many folders to watch (over 512). Narrow the file patterns or ignore large folders.",
    "Trop de dossiers à surveiller (plus de 512). Affinez les motifs ou ignorez les dossiers volumineux.",
);
const NO_PROJECT: Text = Text(
    "Project is archived, removed or out of this mochi's reach.",
    "Ce projet est archivé, supprimé ou hors de portée de ce mochi.",
);

pub const TEST_IT: Text = Text("Test {}", "Tester {}");
pub const DISCARD: Text = Text("Discard", "Abandonner");
pub const DISCARDS: Text = Text(
    "Discard this trigger? What you typed in this form is lost.",
    "Abandonner ce déclencheur\u{a0}? Ce que vous avez saisi dans ce formulaire sera perdu.",
);

/// What a person is doing with them.
#[derive(Default)]
pub struct Wakes {
    /// Those that are being written, each in its place.
    drafts: Vec<Plan>,
    /// The sign-in of a mailbox that began here and that the core did not answer yet.
    going: Option<Going>,
    /// Why the last one did not begin, and for which of them.
    refused: Option<(Option<TriggerId>, String)>,
}

impl Wakes {
    /// Has the form of this one there, or of a new one.
    pub fn begin(&mut self, here: &Here, of: Option<TriggerId>) {
        let trigger = here.known.triggers.iter().find(|trigger| Some(trigger.id) == of);
        self.drafts.push(trigger.map_or_else(|| Plan::new(here), |trigger| Plan::from(trigger, here)));
    }

    /// Whether something would be lost with the page.
    pub fn is_written(&self) -> bool {
        self.drafts.iter().any(Plan::is_written)
    }

    /// The form of this one in its place, when it is being written.
    fn writes(&mut self, form: &mut Form, here: &Here, of: Option<TriggerId>) -> bool {
        let Some(at) = self.drafts.iter().position(|draft| draft.of() == of) else { return false };
        if self.drafts[at].show(form, here, &mut self.going) {
            self.drafts.remove(at);
        }
        true
    }

    /// The answer about the mailbox, once it is there.
    fn hear(&mut self, form: &mut Form, here: &Here) {
        let Some((of, answer)) = mail::heard(form, &mut self.going, here.profile.id) else { return };
        self.refused = None;
        match (answer, self.drafts.iter_mut().find(|draft| draft.of() == of)) {
            (Ok(mailbox), Some(draft)) => draft.linked(mailbox),
            (Ok(_), None) => {}
            (Err(why), Some(draft)) => draft.refused(why),
            // The client is entered in the form.
            (Err(why), None) if why.starts_with("client") => {
                let trigger = here.known.triggers.iter().find(|trigger| Some(trigger.id) == of);
                self.drafts.extend(trigger.map(|trigger| Plan::from(trigger, here).asking()));
            }
            (Err(why), None) => self.refused = Some((of, why)),
        }
    }
}

pub fn show(form: &mut Form, here: &Here, wakes: &mut Wakes) {
    let words = form.view.set.words;
    wakes.hear(form, here);
    let may = here.profile.own.status != Standing::Archived;
    form.card(words.say(TITLE), |form| {
        let mut count = 0;
        for trigger in here.known.triggers.iter().filter(|trigger| trigger.own.agent_id == here.profile.id) {
            count += 1;
            if !wakes.writes(form, here, Some(trigger.id)) {
                form.part(trigger.id, may, |form| one(form, here, trigger, wakes));
            }
        }
        if let Some(Err(problem)) = form.view.store.facts.of::<Rotate>() {
            form.note(&words.kept(problem), form.view.set.theme.danger);
        }
        if wakes.writes(form, here, None) {
            return;
        }
        let none = if count == 0 { words.say(NONE) } else { "" };
        let adds = may && count < MOST;
        if !adds && count == 0 {
            form.note(none, form.view.set.theme.muted);
        }
        if adds && form.button(none, "", words.say(ADD), Look::Outline) {
            wakes.drafts.push(Plan::new(here));
        }
    });
}

/// Its projects are those of the machine, but for one that Boite made: it has none.
fn reaches(here: &Here, project: &api::projects::Project) -> bool {
    here.profile.builtin.is_none() && project.kind != Some(ProjectKind::Drafts) && project.archived != Some(true)
}

pub fn sign(trigger: &Trigger) -> char {
    Kind::of(&trigger.own.source).sign()
}

/// What it listens to.
pub fn about(view: &View, here: &Here, trigger: &Trigger) -> String {
    let (words, own) = (view.set.words, &trigger.own);
    let kind = Kind::of(&own.source);
    let project = own.source.project().and_then(|id| view.store.project(id));
    let mailbox = mail::of(here, &own.source);
    let about = [
        Some(words.say(kind.name()).to_string()),
        project.map(|project| project.name.clone()),
        (kind == Kind::Mail).then(|| mail::label(words, mailbox)),
        mail::sorter(&own.source).map(|sorter| words.fill(mail::SORTED_BY, &sorter.model)),
    ];
    about.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Whether its mails are not read, though it listens to them.
fn is_down(here: &Here, trigger: &Trigger) -> bool {
    let source = &trigger.own.source;
    trigger.own.enabled && Kind::of(source) == Kind::Mail && mail::is_down(mail::of(here, source))
}

/// Why nothing of what it listens to comes.
pub fn faults(view: &View, here: &Here, trigger: &Trigger) -> Vec<Text> {
    let own = &trigger.own;
    let project = own.source.project().and_then(|id| view.store.project(id));
    let is_limit = trigger.watch_unavailable_reason == Some(Unwatched::Limit);
    let lost =
        own.enabled && Kind::of(&own.source).is_placed() && !project.is_some_and(|project| reaches(here, project));
    let all = [
        trigger.watch_unavailable.then_some(if is_limit { TOO_MANY } else { UNWATCHED }),
        lost.then_some(NO_PROJECT),
        is_down(here, trigger).then(|| mail::why(mail::of(here, &own.source))),
    ];
    all.into_iter().flatten().collect()
}

/// It listens again, or no more.
pub fn flips(trigger: &Trigger) -> Order {
    Order::tell::<Save>(SaveParams {
        id: Some(trigger.id),
        expected_revision: Some(trigger.revision),
        value: Draft { enabled: !trigger.own.enabled, ..trigger.own.clone() },
        thread_id: None,
    })
}

pub fn tests(trigger: &Trigger) -> Order {
    let request_id = MochiId::new().to_string();
    Order::tell::<Test>(TestParams { trigger_id: trigger.id, request_id, thread_id: None })
}

pub fn removes(trigger: &Trigger) -> Order {
    Order::tell::<Remove>(TriggerParams { trigger_id: trigger.id, thread_id: None })
}

fn one(form: &mut Form, here: &Here, trigger: &Trigger, wakes: &mut Wakes) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let own = &trigger.own;
    form.sign(sign(trigger));
    let rect = form.told(&own.name, "", &about(&form.view, here, trigger), 48.0);
    if switch(form.ui, set, rect.center(), &words.fill(TOGGLE, &own.name), own.enabled) {
        form.orders.push(flips(trigger));
    }
    for why in faults(&form.view, here, trigger) {
        form.remark(words.say(why), theme.danger);
    }
    let mailbox = mail::of(here, &own.source);
    if let Some((_, why)) = wakes.refused.as_ref().filter(|(of, _)| *of == Some(trigger.id)) {
        form.remark(&words.kept(why), theme.danger);
    }
    if let Some((said, failed)) = last(words, trigger) {
        form.remark(&said, if failed { theme.danger } else { theme.muted });
    }
    if let Some(path) = &trigger.webhook_path {
        webhook(form, path);
    }
    if let Some(secret) = secret(&form.view.store.facts, trigger) {
        once(form, secret);
    }
    if let Some(mailbox) = mailbox {
        mail::kept(form, trigger, mailbox);
    }
    acts(form, (here, trigger), is_down(here, trigger).then_some(mailbox), wakes);
    form.more(4.0);
}

/// What came of the last event, and whether it is a failure.
pub fn last(words: &Words, trigger: &Trigger) -> Option<(String, bool)> {
    let (outcome, at) = (trigger.last_outcome?, trigger.last_outcome_at.or(trigger.last_fired_at)?);
    let said = words.say(match outcome {
        Outcome::Fired => Text("Mochi woken", "Mochi réveillé"),
        Outcome::Queued => Text("Queued", "En attente"),
        Outcome::Skipped => Text("Skipped", "Ignoré"),
        Outcome::Error => Text("Could not wake the mochi", "Impossible de réveiller le mochi"),
    });
    Some((format!("{said} · {}", words.due(at)), outcome == Outcome::Error))
}

/// The address that the person gave this machine, or else its own.
fn base(store: &Store) -> Option<String> {
    let public = store.settings.get("publicUrl").and_then(|url| url.as_str()).filter(|url| !url.is_empty());
    let own = store.endpoint.as_ref().map(|end| format!("http://{}:{}", end.host, end.port));
    public.map(|url| url.trim_end_matches('/').to_string()).or(own)
}

/// Where the outside calls.
pub fn address(store: &Store, path: &str) -> String {
    format!("{}{path}", base(store).as_deref().unwrap_or_default())
}

fn webhook(form: &mut Form, path: &str) {
    let (words, store) = (form.view.set.words, form.view.store);
    let base = base(store);
    let is_local = |base: &String| {
        let host = base.split("//").nth(1).unwrap_or_default();
        ["127.0.0.1", "localhost", "[::1]"].iter().any(|local| host.starts_with(local))
    };
    let address = address(store, path);
    form.about(words.say(AUTH));
    if form.does(words.say(if base.is_some() { ENDPOINT } else { PATH }), &address, words.say(COPY)) {
        form.orders.push(Order::Copy(address));
    }
    if base.as_ref().is_some_and(is_local) {
        form.remark(words.say(LOCAL), form.view.set.theme.muted);
    }
}

/// What opens one that was just made, or whose secret was just changed. It is nowhere else.
fn secret<'a>(facts: &'a Facts, trigger: &Trigger) -> Option<&'a str> {
    let made = facts.known::<Save>().filter(|saved| saved.trigger.id == trigger.id);
    let again = facts.known::<Rotate>().filter(|rotated| rotated.trigger.id == trigger.id);
    again.map(|rotated| &*rotated.secret).or_else(|| made?.secret.as_deref()).filter(|_| trigger.has_secret)
}

/// Its secret, until the person hides it.
fn once(form: &mut Form, secret: &str) {
    let words = form.view.set.words;
    if form.does(words.say(SECRET), secret, words.say(COPY)) {
        form.orders.push(Order::Copy(secret.into()));
    }
    form.overheard(form.view.store.link, true);
    if form.button("", words.say(SECRET_HINT), words.say(HIDE), Look::Outline) {
        form.orders.push(Order::Unlearn(|facts| {
            facts.forget::<Save>();
            facts.forget::<Rotate>();
        }));
    }
}

/// What can be done with it, under what is said of it. A mailbox that is not read can be signed in from here.
fn acts(
    form: &mut Form,
    (here, trigger): (&Here, &Trigger),
    down: Option<Option<&api::mails::Mailbox>>,
    wakes: &mut Wakes,
) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let name = &*trigger.own.name;
    let asks = [(ROTATE, ROTATES), (REMOVE, REMOVES)];
    for (does, what) in asks {
        if form.is_asked((name, words.say(does))) {
            form.remark(words.say(what), theme.foreground);
        }
    }
    let params = TriggerParams { trigger_id: trigger.id, thread_id: None };
    let rect = form.more(44.0);
    let (mut left, middle) = (rect.left() - 10.0, rect.center().y);
    if let Some(mailbox) = down {
        mail::button(form, (&mut left, middle), mailbox, trigger, &mut wakes.going);
    }
    if trigger.own.enabled && form.start(&mut left, middle, (Some(icon::PLAY), words.say(TEST)), Look::Bare).clicked() {
        form.orders.push(tests(trigger));
    }
    if form.start(&mut left, middle, (Some(icon::PENCIL), words.say(EDIT)), Look::Bare).clicked() {
        wakes.drafts.push(Plan::from(trigger, here));
    }
    if trigger.has_secret && form.start_secret(&mut left, middle, icon::AGAIN, (name, words.say(ROTATE))) {
        form.orders.push(Order::learn::<Rotate>(params));
    }
    if form.start_sure(&mut left, middle, icon::TRASH, (name, words.say(REMOVE))) {
        form.orders.push(removes(trigger));
    }
}

/// The answer that has a secret is kept until it is hidden; any other says nothing that the events do not.
fn saved(saved: api::triggers::Saved) -> crate::store::News {
    if saved.secret.is_some() {
        crate::store::News::Learned(Fact::of::<Save>(Ok(saved)))
    } else {
        crate::store::News::Done
    }
}
