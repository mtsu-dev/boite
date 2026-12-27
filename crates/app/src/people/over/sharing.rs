//! What this machine lends to the agents of the other side: on which agents, in whose conversation, how free, and how
//! many at once.

use super::changed;
use crate::{
    app::Order,
    choices,
    facts::Mark,
    form::{Field, Form},
    texts::{AGENTS, Text},
};
use api::{
    ThreadId,
    shared::{Compute, Configure, ConfigureParams, HostOf, HostParams, Scope, View as Shared},
    team::Get as Team,
    threads::{PermissionMode, ThreadParams},
};

const LENDS: Text = Text("Lend this machine", "Prêter cette machine");
pub const LENDS_TIP: Text = Text(
    "This host uses its own accounts and permissions. Choose its delegation profiles and contribution. Revoking access cancels only this project's remote jobs.",
    "Cette machine utilise ses comptes et permissions. Choisissez ses profils de délégation et sa contribution. Révoquer l'accès n'annule que les tâches distantes de ce projet.",
);
const CHOOSE: Text =
    Text("Choose an agent below to enable hosting.", "Choisissez un agent ci-dessous pour activer le prêt.");
const LIMITS: Text = Text("Agent and limits", "Agent et limites");
const HOST: Text = Text("Host conversation", "Conversation hôte");
const MODE: Text = Text("Host permissions", "Permissions de l'hôte");
pub const AT_ONCE: Text = Text("Concurrent jobs", "Tâches simultanées");
pub const INHERITED: Text = Text("Use host settings", "Utiliser les réglages de l'hôte");
const MODES: [PermissionMode; 6] = [
    PermissionMode::Default,
    PermissionMode::Plan,
    PermissionMode::AcceptEdits,
    PermissionMode::BypassPermissions,
    PermissionMode::DontAsk,
    PermissionMode::Yolo,
];

/// What was asked of the core for this page, and the conversation that a person picked before they lend.
#[derive(Clone, Default)]
pub struct Held {
    of: String,
    host: Option<Mark>,
    team: Option<(ThreadId, Mark)>,
    picked: Option<ThreadId>,
}

pub fn show(form: &mut Form, held: &mut Held, (scope, one): (&Scope, &Shared)) {
    let (words, danger, store) = (form.view.set.words, form.view.set.theme.danger, form.view.store);
    if held.of != scope.shared_project_id {
        *held = Held { of: scope.shared_project_id.clone(), ..Held::default() };
    }
    let host = *held.host.get_or_insert_with(|| {
        let mark = Mark::next();
        let params = HostParams { shared_project_id: scope.shared_project_id.clone() };
        form.orders.push(Order::learn_to::<HostOf>(mark, params));
        mark
    });
    let bound = match store.facts.to::<HostOf>(host) {
        None => return form.card("", |form| form.wait()),
        Some(Err(why)) => return form.card("", |form| form.note(why, danger)),
        Some(Ok(host)) => host.thread_id,
    };
    let Some(access) = one.shared.access.iter().find(|access| access.project == one.local) else { return };
    let compute = &access.compute;
    let parent = held.picked.or(bound).unwrap_or(scope.thread_id);
    let configure = |compute: Compute| {
        let id = scope.shared_project_id.clone();
        let moves = compute.enabled && Some(parent) != bound;
        let params = ConfigureParams {
            shared_project_id: id.clone(),
            compute: Some(compute),
            compute_thread_id: moves.then_some(parent),
            reviewer: None,
        };
        Order::ask::<Configure>(params, move |view| changed(&id, view))
    };
    form.card("", |form| {
        form.about(words.say(LENDS_TIP));
        let may = compute.enabled || !compute.profiles.is_empty();
        form.lock((!may).then(|| words.say(CHOOSE).into()));
        form.part("lends", may, |form| {
            form.about(words.say(LENDS_TIP));
            if form.switch(words.say(LENDS), if may { "" } else { words.say(CHOOSE) }, compute.enabled) {
                form.orders.push(configure(Compute { enabled: !compute.enabled, ..compute.clone() }));
            }
        });
        if !may {
            form.begin_open(words.say(LIMITS));
        }
        if form.unfold(words.say(LIMITS)) {
            limits(form, held, (one, compute, parent), &configure);
        }
    });
}

fn limits(
    form: &mut Form,
    held: &mut Held,
    (one, compute, parent): (&Shared, &Compute, ThreadId),
    configure: &impl Fn(Compute) -> Order,
) {
    let (words, store) = (form.view.set.words, form.view.store);
    let project = one.local.project_id.parse().ok();
    let own = |thread: &&api::threads::Thread| {
        thread.project_id == project && !thread.archived && thread.parent_thread_id.is_none()
    };
    let parents: Vec<_> = store.threads.iter().filter(own).map(|thread| (thread.id, thread.title.clone())).collect();
    // It is bound as long as the machine is lent.
    form.part("host", !compute.enabled, |form| {
        if let Some(picked) = form.menu(words.say(HOST), "", &parents, parent) {
            held.picked = Some(picked);
        }
    });
    let team = match held.team.filter(|(of, _)| *of == parent) {
        Some((_, mark)) => mark,
        None => {
            let mark = Mark::next();
            form.orders.push(Order::learn_to::<Team>(mark, ThreadParams { thread_id: parent }));
            held.team = Some((parent, mark));
            mark
        }
    };
    let own = store.thread(parent).and_then(|thread| thread.model.clone());
    let mut agents = vec![("conversation".to_string(), own.unwrap_or_else(|| words.say(HOST).into()))];
    match store.facts.to::<Team>(team) {
        Some(Ok(team)) => {
            agents.extend(team.config.profiles.iter().map(|profile| (profile.id.clone(), profile.name.clone())));
        }
        Some(Err(why)) => form.note(why, form.view.set.theme.danger),
        None => {}
    }
    form.note(words.say(AGENTS), form.view.set.theme.muted);
    for (id, name) in agents {
        let on = compute.profiles.contains(&id);
        // The last one goes once the machine is lent no more.
        let may = !(compute.enabled && on && compute.profiles.len() == 1);
        form.part(("agent", &id), may, |form| {
            if form.switch(&name, "", on) {
                let mut profiles = compute.profiles.clone();
                if on {
                    profiles.retain(|one| *one != id)
                } else {
                    profiles.push(id.clone())
                }
                form.orders.push(configure(Compute { profiles, ..compute.clone() }));
            }
        });
    }
    let modes = MODES.map(|mode| (mode, words.say(choices::told(mode).1).to_string()));
    let about = words.say(choices::told(compute.permission_mode).2);
    if let Some(permission_mode) = form.menu(words.say(MODE), about, &modes, compute.permission_mode) {
        form.orders.push(configure(Compute { permission_mode, ..compute.clone() }));
    }
    let now = compute.max_concurrent.map(|most| most.to_string()).unwrap_or_default();
    let look = Field { wide: 200.0, hint: words.say(INHERITED), ..Field::default() };
    if let Some(most) = form.field(words.say(AT_ONCE), "", &now, look) {
        let most = most.trim();
        let max_concurrent = most.parse().ok().filter(|most| *most > 0);
        if most.is_empty() || max_concurrent.is_some() {
            form.orders.push(configure(Compute { max_concurrent, ..compute.clone() }));
        }
    }
}
