//! What keeps the files of this machine from the other side: what it did here, who looks at that, and the files that are
//! lent all the same.

use super::{
    super::{Wish, chat::new_id, shares::Open},
    changed,
};
use crate::{
    app::Order,
    choices,
    facts::Mark,
    form::{Field, Form},
    mochis::runs,
    models::Picker,
    sheet::Look,
    store::News,
    texts::Text,
};
use api::{
    Time,
    composer::Choice,
    shared::{
        Configure, ConfigureParams, Consequence, Finding, GetReviewer, Lend, Lent, OverrideParams, Overrides,
        OverridesParams, ReviewConfig, Reviewer, Ruling, State, TakeBack, TakeBackParams, Use, View as Shared,
    },
};

pub const GUARD: Text = Text("Protection", "Protection");
const DENIED: Text = Text("Secret files blocked by default", "Fichiers secrets bloqués par défaut");
const LENT: Text = Text("{} active exceptions", "{} exceptions actives");
const REVIEWER: Text = Text("Activity reviewer", "Examen de l'activité");
const REVIEW_TIP: Text = Text(
    "Reviews shared activity without tools. Local file protection applies immediately, even while a review is pending.",
    "Examine l'activité partagée sans outils. La protection locale des fichiers s'applique immédiatement, même pendant un examen.",
);
const REVOKES: Text = Text("Revoke on a confirmed violation", "Révoquer lors d'une violation confirmée");
const EXCEPTIONS: Text = Text("File exceptions", "Exceptions de fichiers");
const TAKES_BACK: Text = Text("Revoke exception", "Révoquer l'exception");
const PATH: Text = Text("Exact relative file path", "Chemin relatif exact du fichier");
const REASON: Text = Text("Reason", "Motif");
const EXPIRES: Text = Text("Expires", "Expiration");
const JOB: Text = Text("Job ID (optional)", "ID de tâche (facultatif)");
const READS: Text = Text("Allow reading", "Autoriser la lecture");
const PUBLISHES: Text = Text("Allow publishing", "Autoriser la publication");
const ADDS: Text = Text("Add exception", "Ajouter une exception");
const AUDIT: Text = Text("Access activity", "Activité des accès");
const NOTHING: Text = Text("No activity recorded.", "Aucune activité enregistrée.");
const FIRST: Text = Text("Latest activity", "Activité récente");
const NEXT: Text = Text("Next page", "Page suivante");
const HOUR: i64 = 3_600_000;
/// For how many hours a file can be lent.
const SPANS: [(i64, Text); 5] = [
    (1, Text("1 hour", "1 heure")),
    (8, Text("8 hours", "8 heures")),
    (24, Text("1 day", "1 jour")),
    (7 * 24, Text("7 days", "7 jours")),
    (30 * 24, Text("30 days", "30 jours")),
];

/// What a person writes for the next exception, and what was asked of the core.
#[derive(Clone)]
pub struct Held {
    of: String,
    reviewer: Option<Mark>,
    lent: Option<Mark>,
    picker: Picker,
    choice: Option<Choice>,
    reads: bool,
    publishes: bool,
    hours: i64,
    sent: Option<(Mark, String)>,
}

impl Default for Held {
    fn default() -> Self {
        Self {
            of: String::new(),
            reviewer: None,
            lent: None,
            picker: Picker::default(),
            choice: None,
            reads: true,
            publishes: false,
            hours: 24,
            sent: None,
        }
    }
}

impl Held {
    pub fn asks_again(&mut self) {
        (self.reviewer, self.lent) = (None, None);
    }
}

const fn reviewer(at: Reviewer) -> Text {
    match at {
        Reviewer::Off => Text("Off", "Désactivé"),
        Reviewer::Idle => Text("Ready", "Prêt"),
        Reviewer::Reviewing => Text("Reviewing", "Examen en cours"),
        Reviewer::Unavailable => Text("Unavailable", "Indisponible"),
    }
}

const fn finding(verdict: Finding) -> Text {
    match verdict {
        Finding::Legitimate => Text("Legitimate", "Légitime"),
        Finding::Suspicious => Text("Suspicious", "Suspect"),
        Finding::Violation => Text("Policy violation", "Violation des règles"),
        Finding::Unavailable => Text("Review unavailable", "Examen indisponible"),
    }
}

pub fn show(form: &mut Form, held: &mut Held, (open, one): (&Open, &Shared)) {
    let (words, muted) = (form.view.set.words, form.view.set.theme.muted);
    if held.of != one.shared.id {
        *held = Held { of: one.shared.id.clone(), ..Held::default() };
    }
    let of = || OverridesParams { shared_project_id: one.shared.id.clone() };
    form.card("", |form| {
        let lent = words.fill(LENT, one.protection.active_overrides);
        form.outcome(words.say(DENIED), "", (&lent, muted));
        let asked = *held.reviewer.get_or_insert_with(|| {
            let mark = Mark::next();
            form.orders.push(Order::learn_to::<GetReviewer>(mark, of()));
            mark
        });
        match form.view.store.facts.to::<GetReviewer>(asked) {
            None => form.wait(),
            Some(Err(why)) => form.note(why, form.view.set.theme.danger),
            Some(Ok(config)) => reviews(form, held, one, config),
        }
        if form.unfold(words.say(EXCEPTIONS)) {
            let mark = *held.lent.get_or_insert_with(|| {
                let mark = Mark::next();
                form.orders.push(Order::learn_to::<Overrides>(mark, of()));
                mark
            });
            exceptions(form, one, mark);
            adds(form, held, one, mark);
        }
    });
    happened(form, open);
}

/// Who looks at what the other side did here, and what it may do about it.
fn reviews(form: &mut Form, held: &mut Held, one: &Shared, config: &ReviewConfig) {
    let words = form.view.set.words;
    let known = config.provider_id.as_ref().zip(config.account_id.as_ref().and_then(|id| id.parse().ok()));
    let known = known.zip(choices::first(form.view.store)).map(|((provider, account_id), first)| Choice {
        provider_id: provider.clone(),
        account_id,
        model: config.model.clone().flatten(),
        effort: config.effort.clone().flatten(),
        speed: None,
        ..first
    });
    let choice = known.or_else(|| held.choice.clone()).or_else(|| choices::first(form.view.store));
    let again = held.reviewer;
    let puts = |next: ReviewConfig| {
        let id = one.shared.id.clone();
        let params = ConfigureParams {
            shared_project_id: id.clone(),
            compute: None,
            compute_thread_id: None,
            reviewer: Some(next),
        };
        // The view of the project says nothing of the model.
        Order::ask::<Configure>(params, move |view| match again {
            Some(mark) => {
                let of = OverridesParams { shared_project_id: view.shared.id };
                News::Then(Box::new(Order::learn_to::<GetReviewer>(mark, of)))
            }
            None => changed(&id, view),
        })
    };
    let on = |choice: &Choice, revokes| ReviewConfig {
        enabled: true,
        provider_id: Some(choice.provider_id.clone()),
        account_id: Some(choice.account_id.to_string()),
        model: Some(choice.model.clone()),
        effort: Some(choice.effort.clone()),
        revoke_on_violation: Some(revokes),
    };
    let revokes = config.revoke_on_violation == Some(true);
    let stands = words.say(reviewer(one.protection.reviewer));
    form.part("reviewer", choice.is_some(), |form| {
        form.about(words.say(REVIEW_TIP));
        if form.switch(words.say(REVIEWER), stands, config.enabled) {
            let next = choice.as_ref().filter(|_| !config.enabled).map(|choice| on(choice, false));
            form.orders.push(puts(next.unwrap_or_default()));
        }
    });
    let Some(choice) = choice else { return };
    if let Some(picked) = runs::pick(form, &mut held.picker, "", &choice) {
        if config.enabled {
            form.orders.push(puts(on(&picked, revokes)));
        }
        held.choice = Some(picked);
    }
    if config.enabled && form.switch(words.say(REVOKES), "", revokes) {
        form.orders.push(puts(on(&choice, !revokes)));
    }
}

/// The files that are lent, each with why and until when.
fn exceptions(form: &mut Form, one: &Shared, mark: Mark) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let all = match form.view.store.facts.to::<Overrides>(mark) {
        None => return form.wait(),
        Some(Err(why)) => return form.note(why, theme.danger),
        Some(Ok(all)) => all,
    };
    for lent in all.iter().filter(|lent| lent.revoked_at.is_none()) {
        form.part(("lent", &lent.id), true, |form| {
            let uses = lent.actions.iter().filter_map(|one| match one {
                Use::Read => Some(words.say(READS)),
                Use::Publish => Some(words.say(PUBLISHES)),
                Use::Execute => None,
            });
            let under: Vec<_> = [&*lent.reason].into_iter().chain(uses).map(String::from).collect();
            let under = format!("{} · {}", under.join(" · "), words.due(lent.expires_at));
            if form.does(&lent.path, &under, words.say(TAKES_BACK)) {
                let id = one.shared.id.clone();
                let params = TakeBackParams { shared_project_id: id.clone(), override_id: lent.id.clone() };
                form.orders.push(Order::ask::<TakeBack>(params, move |_| again(&id, mark)));
            }
        });
    }
}

/// Reads the exceptions again, after one more or one less.
fn again(id: &str, mark: Mark) -> News {
    let of = OverridesParams { shared_project_id: id.into() };
    News::Then(Box::new(Order::learn_to::<Overrides>(mark, of)))
}

/// Lends one more file, for a time.
fn adds(form: &mut Form, held: &mut Held, one: &Shared, mark: Mark) {
    let words = form.view.set.words;
    if let Some((sent, _)) = &held.sent
        && form.view.store.facts.taken(*sent) == Some(true)
    {
        held.sent = None;
        [PATH, REASON, JOB].into_iter().for_each(|name| form.forget(words.say(name)));
    }
    let look = || Field { stays: true, ..Field::default() };
    for name in [PATH, REASON] {
        form.field(words.say(name), "", "", look());
    }
    let spans = SPANS.map(|(hours, said)| (hours, words.say(said).to_string()));
    if let Some(hours) = form.menu(words.say(EXPIRES), "", &spans, held.hours) {
        held.hours = hours;
    }
    form.field(words.say(JOB), "", "", look());
    if form.switch(words.say(READS), "", held.reads) {
        held.reads = !held.reads;
    }
    if form.switch(words.say(PUBLISHES), "", held.publishes) {
        held.publishes = !held.publishes;
    }
    let [path, reason, job] =
        [PATH, REASON, JOB].map(|name| form.held(words.say(name)).unwrap_or_default().trim().to_string());
    let busy = held.sent.as_ref().is_some_and(|(sent, _)| form.view.store.facts.taken(*sent).is_none());
    let ready = !busy && !path.is_empty() && !reason.is_empty() && (held.reads || held.publishes);
    form.part("adds", ready, |form| {
        if !form.button("", "", words.say(ADDS), Look::Outline) {
            return;
        }
        let uses = [held.reads.then_some(Use::Read), held.publishes.then_some(Use::Publish)];
        let lent = Lent {
            path,
            actions: uses.into_iter().flatten().collect(),
            job_id: Some(job).filter(|job| !job.is_empty()),
            reason,
            expires_at: Time(Time::now().0 + held.hours * HOUR),
        };
        let (sent, request_id, id) = (Mark::next(), new_id(), one.shared.id.clone());
        held.sent = Some((sent, request_id.clone()));
        let params = OverrideParams { shared_project_id: id.clone(), lent, request_id };
        form.orders.push(Order::hands::<Lend>(sent, params, move |_| again(&id, mark)));
    });
}

/// What the other side did here, the last first, and what was found of it.
fn happened(form: &mut Form, open: &Open) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    form.card(words.say(AUDIT), |form| {
        let Some(page) = &open.access else { return form.wait() };
        if page.events.is_empty() {
            form.note(words.say(NOTHING), theme.muted);
        }
        for deed in &page.events {
            let ruling = match deed.decision {
                Ruling::Allowed => Text("Allowed", "Autorisé"),
                Ruling::Denied => Text("Blocked", "Bloqué"),
            };
            form.outcome(&deed.reason, &words.moment(deed.at), (words.say(ruling), theme.muted));
        }
        for verdict in &page.verdicts {
            let revoked = (verdict.action == Consequence::Revoked).then(|| words.say(super::state(State::Revoked)));
            let found = [Some(words.say(finding(verdict.verdict))), revoked];
            let found = found.into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let is_bad = verdict.verdict == Finding::Violation;
            let ink = if is_bad { theme.danger } else { theme.muted };
            form.outcome(&verdict.reason, &words.moment(verdict.at), (&found, ink));
        }
        let id = &open.scope.shared_project_id;
        if open.after.is_some() && form.button("", "", words.say(FIRST), Look::Bare) {
            form.orders.push(Order::People(Wish::Turns(id.clone(), None)));
        }
        if let Some(next) = &page.next
            && form.button("", "", words.say(NEXT), Look::Bare)
        {
            form.orders.push(Order::People(Wish::Turns(id.clone(), Some(next.clone()))));
        }
    });
}
