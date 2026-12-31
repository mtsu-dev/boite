//! What the updaters say of each agent on this machine, and what a person does about it: have it now, say no to one
//! version, take the no back. `HarnessUpdatesCard.svelte` shows the same.

use super::Hand;
use crate::{
    app::Order,
    form::{self, Form},
    logo,
    pages::{
        policy,
        versions::{AT, CURRENT},
    },
    sheet::Look,
    texts::{RETRY, Text, UPDATE},
    theme::{Face, TEXT_META, Theme, icon},
    updates::{BUSY, each::CHECKING, look},
    words::Words,
};
use api::{
    Time,
    installs::{
        AgentUpdate, Install, InstallState, ProviderParams, Route, Skip, SkipParams, Update, UpdateState, Updates,
    },
    policy::Rule,
    providers::Provider,
};
use egui::{Id, pos2, vec2};

const NONE: Text = Text(
    "No agent on this machine has an updater Boite can run.",
    "Aucun agent sur cette machine ne possède de programme de mise à jour que Boite peut lancer.",
);
const BY_ITSELF: Text = Text("Checks by itself", "Vérifie lui-même");
const RUN: Text = Text("Run its updater", "Lancer sa mise à jour");
const SKIP: Text = Text("Skip", "Ignorer");
const SKIPPED: Text = Text("{} skipped", "{} ignorée");
const AGAIN: Text = Text("Offer it again", "Proposer à nouveau");
const FAILED: Text = Text("{} did not update", "La mise à jour de {} a échoué");
const OF_BOITE: Text = Text("Installed by Boite", "Installé par Boite");
const OWN: Text = Text("Your own install", "Votre installation");

/// The agents and their versions, under what looks for newer ones.
pub fn show(form: &mut Form, name: &'static str) {
    let (words, store, id) = (form.view.set.words, form.view.store, Id::unique("agent updates"));
    let none = Vec::new();
    let known = store.facts.known::<Updates>().unwrap_or(&none);
    let is_off = policy::forbids(store, Rule::UpdatesAgents);
    let is_busy = known.iter().any(|update| update.state == UpdateState::Checking);
    // Once a person asked, each line says where it stands. This is when anybody had looked by then.
    let mut asked: Option<Time> = form::hand(form.ui.ctx(), store, id);
    let rect = form.room(48.0);
    let last = known.iter().filter_map(|update| update.checked_at).max();
    if let Some(last) = last {
        let ink = form.view.set.theme.muted;
        let said =
            form.view.set.line(words.fill(AT, words.clock(last)), Theme::text(Face::Text, TEXT_META, ink), 300.0);
        form.read(rect.left_center() - vec2(0.0, said.size().y / 2.0), said, ink);
    }
    form.part("look", !is_off && !is_busy, |form| {
        let does = (Some(icon::REFRESH), if is_busy { words.say(CHECKING) } else { name });
        // Its words end where the lines do.
        let mut right = rect.right() + 10.0;
        if form.end(&mut right, rect.center().y, does, Look::Bare).clicked() {
            asked = Some(last.unwrap_or_default());
            form.orders.push(look::at::<Updates>());
        }
    });
    let of = |agent: &Provider| known.iter().find(|update| update.provider_id == agent.id);
    let all: Vec<_> = store.providers.iter().filter(|agent| agent.enabled && has_updater(agent, of(agent))).collect();
    if all.is_empty() {
        form.note(words.say(NONE), form.view.set.theme.muted);
    }
    for agent in all {
        form.part(&agent.id, !is_off && !is_busy, |form| {
            row(form, agent, of(agent), (&mut asked, last.unwrap_or_default()))
        });
    }
    form::keep(form.ui.ctx(), store, id, asked);
}

const fn is_coming(install: Option<&InstallState>) -> bool {
    matches!(
        install,
        Some(InstallState::Downloading { .. } | InstallState::Verifying { .. } | InstallState::Extracting { .. })
    )
}

/// Whether there is a version to say, or something under way. An agent that is not here has nothing to update.
fn has_updater(agent: &Provider, update: Option<&AgentUpdate>) -> bool {
    let install = agent.install.as_ref();
    update.is_some_and(|update| agent.available && update.current.is_some() || update.state != UpdateState::Idle)
        || agent.available && matches!(install, Some(InstallState::Installed { .. }))
        || is_coming(install)
        || matches!(install, Some(InstallState::Failed { .. }))
}

/// What a person can do about the version of an agent.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Update,
    Retry,
    Skip,
    Unskip,
    /// The agent says no version of its own: only its updater knows.
    Blind,
    /// Brings the newer copy that Boite installs.
    Install,
}

impl Does {
    const fn name(self) -> Text {
        match self {
            Self::Update | Self::Install => UPDATE,
            Self::Retry => RETRY,
            Self::Skip => SKIP,
            Self::Unskip => AGAIN,
            Self::Blind => RUN,
        }
    }

    const fn look(self) -> Look {
        match self {
            Self::Update | Self::Install | Self::Retry => Look::Primary,
            Self::Skip | Self::Unskip | Self::Blind => Look::Bare,
        }
    }

    fn order(self, agent: &Provider, latest: Option<String>) -> Order {
        let provider_id = agent.id.clone();
        match self {
            Self::Install => Order::tell::<Install>(ProviderParams { provider_id }),
            Self::Skip => Order::tell::<Skip>(SkipParams { provider_id, version: latest }),
            Self::Unskip => Order::tell::<Skip>(SkipParams { provider_id, version: None }),
            Self::Update | Self::Retry | Self::Blind => Order::tell::<Update>(ProviderParams { provider_id }),
        }
    }
}

/// Where an agent stands: its version, a few words, and what can be done, from the end of the line.
#[derive(Debug, Default, PartialEq)]
struct Stand {
    version: String,
    says: String,
    does: Vec<Does>,
}

impl Stand {
    fn of(words: &Words, agent: &Provider, update: Option<&AgentUpdate>, asked: Option<Time>) -> Self {
        let update =
            update.filter(|update| agent.available && update.current.is_some() || update.state != UpdateState::Idle);
        let Some(update) = update else { return Self::of_copy(agent) };
        let current = update.current.clone().unwrap_or_default();
        let latest = update.latest.as_deref();
        let is_skipped = latest.is_some() && update.skipped.as_deref() == latest;
        let is_newer = latest.is_some() && update.latest != update.current && !is_skipped;
        let version = match latest {
            Some(latest) if is_newer => format!("{current} → {latest}"),
            _ => current,
        };
        let (says, does) = match update.state {
            UpdateState::Checking => (words.say(CHECKING).into(), Vec::new()),
            UpdateState::Updating => (waits(words, update.waiting_for.unwrap_or_default()), Vec::new()),
            _ if is_skipped => (words.fill(SKIPPED, latest.unwrap_or_default()), vec![Does::Unskip]),
            UpdateState::Failed if is_newer => (String::new(), vec![Does::Skip, Does::Retry]),
            _ if is_newer => (String::new(), vec![Does::Skip, Does::Update]),
            _ if latest.is_none() && update.route == Route::Own && update.current.is_some() => {
                (if asked.is_some() { words.say(BY_ITSELF).into() } else { String::new() }, vec![Does::Blind])
            }
            UpdateState::Idle if latest.is_some() && asked.is_some() && update.checked_at > asked => {
                (words.say(CURRENT).into(), Vec::new())
            }
            _ => Default::default(),
        };
        Self { version, says, does }
    }

    /// The same for the copy that Boite installed, when nobody looked for a newer one yet.
    fn of_copy(agent: &Provider) -> Self {
        match &agent.install {
            Some(InstallState::Installed { version, available, .. }) if version != available => {
                Self { version: format!("{version} → {available}"), does: vec![Does::Install], ..Self::default() }
            }
            Some(InstallState::Installed { version, .. }) => Self { version: version.clone(), ..Self::default() },
            _ => Self::default(),
        }
    }
}

fn waits(words: &Words, count: usize) -> String {
    match count {
        0 => words.say(BUSY).into(),
        1 => words.either("Waits for a conversation to pause".into(), "Attend la pause d'une conversation".into()),
        _ => words.either(
            format!("Waits for {count} conversations to pause"),
            format!("Attend la pause de {count} conversations"),
        ),
    }
}

fn row(form: &mut Form, agent: &Provider, update: Option<&AgentUpdate>, (asked, last): (&mut Option<Time>, Time)) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let install = agent.install.as_ref().filter(|_| update.is_none_or(|update| update.route != Route::Own));
    let mut stand = Stand::of(words, agent, update, *asked);
    let failed = match (update, install) {
        (Some(AgentUpdate { state: UpdateState::Failed, message, .. }), _) => Some(message.as_ref()),
        (_, Some(InstallState::Failed { message, .. })) => {
            stand.does = vec![Does::Install];
            Some(Some(message))
        }
        _ => None,
    };
    let rect = form.room(50.0);
    let middle = rect.center().y;
    logo::show(form.ui, set, &agent.id, &agent.name, pos2(rect.left() + 8.0, middle), 16.0);
    let name = set.line(&agent.name, Theme::text(Face::Medium, TEXT_META, theme.foreground), 220.0);
    form.read(pos2(rect.left() + 26.0, middle - name.size().y / 2.0), name, theme.foreground);
    let mut right = rect.right();
    for does in stand.does {
        if form.end(&mut right, middle, (None, words.say(does.name())), does.look()).clicked() {
            if does == Does::Blind {
                asked.get_or_insert(last);
            }
            form.orders.push(does.order(agent, update.and_then(|update| update.latest.clone())));
        }
    }
    right -= 8.0;
    let said = if is_coming(install) { words.say(BUSY) } else { &*stand.says };
    for (text, whose) in [(said, false), (&*stand.version, true)] {
        if text.is_empty() {
            continue;
        }
        let said = set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), 320.0);
        right -= said.size().x;
        let read = form.read(pos2(right, middle - said.size().y / 2.0), said, theme.muted);
        if whose {
            let is_own = update.is_some_and(|update| update.route == Route::Own);
            read.on_hover_text(words.say(if is_own { OWN } else { OF_BOITE }));
        }
        right -= 10.0;
    }
    if is_coming(install) {
        let id = Id::unique(super::HAND);
        let mut hand: Hand = form::hand(form.ui.ctx(), form.view.store, id);
        super::body::progress(form, &mut hand, agent);
        form::keep(form.ui.ctx(), form.view.store, id, hand);
    }
    if let Some(why) = failed {
        let why = why.map_or_else(|| words.fill(FAILED, &agent.name), |why| words.kept(why));
        form.remark(&why, theme.danger);
    }
}
