//! Work that an agent does on the machine of the other side, or here in the name of this project: a new one, and those
//! that were asked for with what came of them.

use super::{
    super::{chat::new_id, shares::Open},
    sharing::{AT_ONCE, INHERITED, LENDS_TIP},
};
use crate::{
    app::Order,
    choices,
    export::BRANCH,
    facts::Mark,
    form::{Field, Form},
    sheet::Look,
    store::News,
    texts::{AGENTS, RESULT, TASK, Text, YOU},
};
use api::shared::{
    CancelJob, CancelParams, Job, JobStatus, Models, ModelsParams, Place, Scope, StartJob, StartParams, Task,
    View as Shared,
};

const NEW: Text = Text("New task", "Nouvelle tâche");
const HOST: Text = Text("Execution host", "Machine d'exécution");
const OFF: Text = Text("This host has not opted in.", "Cette machine n'a pas accepté de contribuer.");
const TASK_HINT: Text = Text("What should the agent do?", "Que doit faire l'agent\u{a0}?");
const BASE: Text = Text("Common commit", "Commit commun");
const BASE_TIP: Text = Text(
    "Paste the full hash of a commit present in both repositories.",
    "Collez le hash complet d'un commit présent dans les deux dépôts.",
);
const START: Text = Text("Start job", "Lancer la tâche");
const CANCEL: Text = Text("Cancel job", "Annuler la tâche");
const NONE: Text = Text("No shared jobs yet.", "Aucune tâche partagée.");
const NOT_HERE: Text = Text("Protected execution unavailable", "Exécution protégée indisponible");
const COMMIT: Text = Text("Commit", "Commit");
const DIRTY: Text = Text("Uncommitted changes", "Modifications non commitées");
const GIT: Text = Text("Git details", "Détails Git");
/// The longest that a task can be.
const LONGEST: usize = 12_000;

/// What a person chose for the next one, and what was asked of the core for it.
#[derive(Clone, Default)]
pub struct Held {
    /// It is done here, and not on the machine of the other side.
    here: bool,
    agent: Option<String>,
    /// The agents of a machine, by the number of its consent: it can offer others after.
    agents: Option<((String, bool, u64), Mark)>,
    /// What went last, with its name: the same one sent again starts nothing twice.
    sent: Option<(Mark, String, String)>,
}

impl Held {
    pub fn asks_again(&mut self) {
        self.agents = None;
    }
}

const fn stands(status: JobStatus) -> Text {
    match status {
        JobStatus::Queued => Text("Queued", "En attente"),
        JobStatus::Running => Text("Running", "En cours"),
        JobStatus::Waiting => Text("Waiting", "Attend une réponse"),
        JobStatus::Uncertain => Text("Cancellation pending", "Annulation en attente"),
        JobStatus::Done => Text("Done", "Terminée"),
        JobStatus::Failed => Text("Failed", "Échec"),
        JobStatus::Cancelled => Text("Cancelled", "Annulée"),
        JobStatus::Revoked => Text("Revoked", "Révoquée"),
    }
}

/// Whether it can be the full name of a commit.
fn is_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whose machine it is, by the name that it has.
fn machine(form: &Form, (open, one): (&Open, &Shared), at: &Place) -> String {
    let is_own = *at == one.local;
    let own = is_own.then(|| &*form.view.store.machine);
    let who = if is_own { form.view.set.words.say(YOU) } else { &one.contact.name };
    [Some(who), open.machine(at).or(own)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

pub fn show(form: &mut Form, held: &mut Held, (open, one): (&Open, &Shared)) {
    let words = form.view.set.words;
    let jobs = open.jobs.as_deref();
    let is_first = jobs.is_some_and(<[Job]>::is_empty);
    form.card("", |form| {
        if is_first {
            form.begin_open(words.say(NEW));
        }
        if form.unfold(words.say(NEW)) {
            starts(form, held, (open, one));
        }
    });
    form.card("", |form| match jobs {
        None => form.wait(),
        Some([]) => form.note(words.say(NONE), form.view.set.theme.muted),
        Some(jobs) => {
            for job in jobs {
                form.part(("job", &job.id), true, |form| told(form, (open, one), job));
            }
        }
    });
}

fn starts(form: &mut Form, held: &mut Held, (open, one): (&Open, &Shared)) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    if let Some((mark, ..)) = &held.sent
        && form.view.store.facts.taken(*mark) == Some(true)
    {
        held.sent = None;
        [TASK, BASE].into_iter().for_each(|name| form.forget(words.say(name)));
    }
    let hosts = [(false, &one.remote), (true, &one.local)].map(|(here, at)| (here, machine(form, (open, one), at)));
    form.about(words.say(LENDS_TIP));
    if let Some(here) = form.menu(words.say(HOST), "", &hosts, held.here) {
        (held.here, held.agent) = (here, None);
    }
    let host = if held.here { &one.local } else { &one.remote };
    let Some(access) = one.shared.access.iter().find(|access| access.project == *host) else { return };
    if !access.compute.enabled {
        return form.note(words.say(OFF), theme.muted);
    }
    let most = access.compute.max_concurrent.map_or_else(|| words.say(INHERITED).into(), |most| most.to_string());
    form.fact(words.say(AT_ONCE), &most);
    let Some(agent) = agent(form, held, &open.scope, (host, access.revision)) else { return };
    form.prose(words.say(TASK), "", "", words.say(TASK_HINT));
    form.about(words.say(BASE_TIP));
    form.field(words.say(BASE), "", "", Field { wide: 320.0, stays: true, ..Field::default() });
    let [task, base_commit] =
        [TASK, BASE].map(|name| form.held(words.say(name)).unwrap_or_default().trim().to_string());
    let busy = held.sent.as_ref().is_some_and(|(mark, ..)| form.view.store.facts.taken(*mark).is_none());
    let ready = !busy && !task.is_empty() && task.chars().count() <= LONGEST && is_commit(&base_commit);
    form.part("start", ready, |form| {
        if !form.button("", "", words.say(START), Look::Primary) {
            return;
        }
        let same = format!("{}\n{agent}\n{base_commit}\n{task}", host.core_id);
        let before = held.sent.take().filter(|(_, sent, _)| *sent == same);
        let request_id = before.map_or_else(new_id, |(_, _, id)| id);
        let mark = Mark::next();
        held.sent = Some((mark, same, request_id.clone()));
        let task = Task { request_id, host: host.clone(), profile_id: agent.clone(), task, title: None, base_commit };
        let params = StartParams { scope: open.scope.clone(), task };
        form.orders.push(Order::hands::<StartJob>(mark, params, |_| News::Done));
    });
}

/// The one that does it, among those that the machine offers and can hold in.
fn agent(form: &mut Form, held: &mut Held, scope: &Scope, (host, revision): (&Place, u64)) -> Option<String> {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let of = (scope.shared_project_id.clone(), held.here, revision);
    let mark = match held.agents.as_ref().filter(|(known, _)| *known == of) {
        Some((_, mark)) => *mark,
        None => {
            let mark = Mark::next();
            let params = ModelsParams { scope: scope.clone(), host: host.clone() };
            form.orders.push(Order::learn_to::<Models>(mark, params));
            held.agents = Some((of, mark));
            mark
        }
    };
    let routes = match form.view.store.facts.to::<Models>(mark) {
        None => {
            form.wait();
            return None;
        }
        Some(Err(why)) => {
            form.note(why, theme.danger);
            return None;
        }
        Some(Ok(routes)) => routes,
    };
    let name = |route: &api::shared::WorkRoute| route.model.clone().unwrap_or_else(|| route.provider_id.clone());
    let can: Vec<_> = routes.iter().filter(|route| route.protection.supported).collect();
    let is_there = |id: &&String| can.iter().any(|route| route.profile_id == **id);
    let at = held.agent.as_ref().filter(is_there).cloned().or_else(|| Some(can.first()?.profile_id.clone()));
    let names: Vec<_> = can
        .iter()
        .enumerate()
        .map(|(nth, route)| (nth, format!("{} · {}", name(route), words.say(choices::told(route.permission_mode).1))))
        .collect();
    let nth = can.iter().position(|route| Some(&route.profile_id) == at.as_ref());
    if let Some(nth) = nth
        && let Some(picked) = form.menu(words.say(AGENTS), "", &names, nth)
    {
        held.agent = Some(can[picked].profile_id.clone());
    }
    for route in routes.iter().filter(|route| !route.protection.supported) {
        let why = route.protection.reason.as_deref().unwrap_or(words.say(NOT_HERE));
        form.note(&format!("{}: {why}", name(route)), theme.muted);
    }
    at
}

/// One that was asked for, and once it is unfolded what came of it.
fn told(form: &mut Form, (open, one): (&Open, &Shared), job: &Job) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let model = job.model.as_ref().unwrap_or(&job.provider_id);
    let under = format!("{} · {}", machine(form, (open, one), &job.host), words.say(stands(job.status)));
    if !form.fold(&job.provider_id, model, &under) {
        return;
    }
    if let Some(why) = &job.error {
        form.note(why, theme.danger);
    }
    if let Some(result) = &job.result {
        form.remark(words.say(RESULT), theme.muted);
        form.remark(&result.text, theme.foreground);
        if result.dirty {
            form.note(words.say(DIRTY), theme.muted);
        }
        if form.unfold(words.say(GIT)) {
            form.fact(words.say(BRANCH), &result.branch);
            form.fact(words.say(COMMIT), &result.commit);
        }
    }
    if !job.status.is_over() && form.button("", "", words.say(CANCEL), Look::Outline) {
        let params = CancelParams { scope: open.scope.clone(), job_id: job.id.clone(), request_id: new_id() };
        form.orders.push(Order::ask::<CancelJob>(params, |_| News::Done));
    }
}

#[test]
fn a_commit_is_named_whole() {
    assert!(is_commit(&"a1".repeat(20)) && is_commit(&"0f".repeat(32)));
    assert!(!is_commit("main") && !is_commit(&"A1".repeat(20)) && !is_commit(&"a1".repeat(19)));
}
