//! The agents: those that answer, those to add and those that are turned off. A line offers the next step of its agent,
//! and holds its accounts once it is open.

mod account;
mod art;
mod body;
mod local;
mod methods;
mod row;
mod setup;
mod signing;
mod updates;

pub(super) use body::UNINSTALL;
pub(super) use local::TITLE as LOCAL;
pub(super) use methods::REINSTALL;

pub use account::{REVEAL, begin_rename, masked, rename};
pub use row::USE;
pub use setup::{READY, is_free, own};
pub use updates::show as updates;

use crate::{
    app::Order,
    facts::Mark,
    form::{self, Form},
    store::{News, Store},
    texts::Text,
};
use api::{
    AccountId,
    accounts::Account,
    installs::{Install, InstallState, ProviderParams},
    providers::{self, Provider},
};
use egui::{Context, Event, Id};
use serde_json::Value;
use setup::Step;
use std::collections::{HashMap, HashSet};

const MORE: Text = Text("Add an agent", "Ajouter un agent");
const OFF_ONES: Text = Text("Turned off", "Désactivés");
const OFF_HINT: Text = Text(
    "Off, Boite starts nothing of this provider and no list offers it. Its accounts and conversations are kept.",
    "Désactivé, Boite ne lance rien de ce fournisseur et aucune liste ne le propose. Ses comptes et ses conversations sont conservés.",
);
const SIGN_IN: Text = Text("Sign in", "Se connecter");

const HAND: &str = "accounts";

/// What a person has open on the page, and what goes on by itself once something they asked for is done.
#[derive(Clone, Default)]
struct Hand {
    open: HashSet<String>,
    /// The agent that one more account is being added to.
    adds: Option<String>,
    renames: Option<AccountId>,
    /// The one that is about to go, and the question of who still uses it.
    removes: Option<(AccountId, Mark)>,
    reveals: HashSet<AccountId>,
    /// The accounts that sign in from a terminal.
    terminals: HashSet<AccountId>,
    /// The sign-ins that failed and were read.
    closed: HashSet<AccountId>,
    /// The agents that sign in as soon as they are installed, with the install that was asked for.
    chained: HashMap<String, Mark>,
    /// The one that is being added by its command.
    local: Option<local::Local>,
}

/// Signs in an account that was just added for that.
pub fn enter(ctx: &Context, store: &Store, account: &Account) -> Option<Order> {
    let agent = store.provider(&account.provider_id)?;
    let mut hand: Hand = form::hand(ctx, store, Id::unique(HAND));
    hand.open.insert(family(&agent.id).into());
    let order = signing::enter_new(&mut hand, agent, account);
    form::keep(ctx, store, Id::unique(HAND), hand);
    order
}

/// The files of an agent that is being repaired are gone: it is installed again, whatever the person looks at now.
pub fn cleared(ctx: &Context, store: &Store, agent: &str, state: &InstallState) -> Option<Order> {
    let agent = store.provider(agent).filter(|_| matches!(state, InstallState::Absent { .. }))?;
    let mut hand: Hand = form::hand(ctx, store, Id::unique(HAND));
    let order = install(store, &mut hand, agent);
    form::keep(ctx, store, Id::unique(HAND), hand);
    Some(order)
}

/// Installs an agent, and has it sign in after that when nothing else says who it works for.
fn install(store: &Store, hand: &mut Hand, agent: &Provider) -> Order {
    let mark = Mark::next();
    if agent.sign_in_optional != Some(true) && setup::through(store, agent).is_none() {
        hand.chained.insert(agent.id.clone(), mark);
    }
    Order::hands::<Install>(mark, ProviderParams { provider_id: agent.id.clone() }, |_| News::Done)
}

/// Unfolds the line of an agent, for when the page shows.
pub fn open(ctx: &Context, agent: &str) {
    ctx.data_mut(|data| {
        let hand = data.get_temp_mut_or_default::<Hand>(Id::unique(HAND));
        hand.open.insert(family(agent).into())
    });
}

/// The one of which an agent is another version: they share a line.
fn family(agent: &str) -> &str {
    if agent == "opencode-v2" { "opencode" } else { agent }
}

/// The agents by the line they are in, the one that names it first.
fn rows(store: &Store) -> Vec<Vec<&Provider>> {
    let mut rows: Vec<Vec<&Provider>> = Vec::new();
    for agent in &store.providers {
        match rows.iter_mut().find(|row| family(&row[0].id) == family(&agent.id)) {
            Some(row) if agent.id == family(&agent.id) => row.insert(0, agent),
            Some(row) => row.push(agent),
            None => rows.push(vec![agent]),
        }
    }
    rows
}

/// How many of those lines have an agent that can work now.
pub fn connected(store: &Store) -> usize {
    let is_ready = |agent: &&Provider| agent.enabled && agent.available && setup::answers(store, agent);
    rows(store).iter().filter(|row| row.iter().any(is_ready)).count()
}

pub fn show(form: &mut Form) {
    let (words, store, id) = (form.view.set.words, form.view.store, Id::unique(HAND));
    let mut hand: Hand = form::hand(form.ui.ctx(), form.view.store, id);
    follow(form, &mut hand);
    let rows = rows(store);
    let is_ready = |agent: &&Provider| agent.enabled && Step::of(store, &hand, agent) == Step::Ready;
    let (off, on): (Vec<_>, Vec<_>) = rows.into_iter().partition(|row| row.iter().all(|agent| !agent.enabled));
    let (here, rest): (Vec<_>, Vec<_>) = on.into_iter().partition(|row| row.iter().any(is_ready));
    let more = if here.is_empty() { "" } else { words.say(MORE) };
    for (title, rows) in [("", here), (more, rest), (words.say(OFF_ONES), off)] {
        if rows.is_empty() {
            continue;
        }
        if title == words.say(OFF_ONES) {
            form.about(words.say(OFF_HINT));
        }
        form.card(title, |form| {
            let last = rows.len() - 1;
            for (nth, row) in rows.iter().enumerate() {
                form.part(&row[0].id, true, |form| row::show(form, &mut hand, row, (nth == 0, nth == last)));
            }
        });
    }
    local::show(form, &mut hand);
    form::keep(form.ui.ctx(), form.view.store, id, hand);
}

/// Goes on with what waited for something, and looks again when a person comes back from an installer.
fn follow(form: &mut Form, hand: &mut Hand) {
    let store = form.view.store;
    for agent in &store.providers {
        // Its program answers a moment before its install says it is over: what waits stays until then.
        let step = Step::of(store, hand, agent);
        let has_landed = agent.available && step != Step::Installing;
        if has_landed && hand.chained.remove(&agent.id).is_some() && step == Step::SignIn {
            form.orders.extend(methods::sign_in(form, hand, agent, false));
        }
        let is_refused = hand.chained.get(&agent.id).is_some_and(|mark| store.facts.taken(*mark) == Some(false));
        if is_refused || matches!(agent.install, Some(InstallState::Failed { .. })) {
            hand.chained.remove(&agent.id);
        }
    }
    let comes_back = form.ui.input(|input| input.events.contains(&Event::WindowFocused(true)));
    let waits = |agent: &Provider| agent.enabled && Step::of(store, hand, agent) == Step::Manual;
    if comes_back && store.providers.iter().any(waits) {
        form.orders.push(Order::tell::<providers::Reload>(api::Empty {}));
    }
}

/// The one a line speaks for: one that answers, or else one whose next step Boite can take.
fn lead<'a>(store: &Store, hand: &Hand, row: &[&'a Provider]) -> &'a Provider {
    let mut on: Vec<_> = row.iter().filter(|agent| agent.enabled).collect();
    on.sort_by_key(|agent| {
        let step = Step::of(store, hand, agent);
        (step != Step::Ready, agent.deprecated.is_some(), step == Step::Manual)
    });
    on.first().copied().copied().unwrap_or(row[0])
}

/// The order of the accounts, once those that show have a new one. Those that do not show keep their place after them.
pub fn ordered(store: &Store, mut shown: Vec<String>) -> Value {
    let before = store.settings.get("quotaOrder").and_then(Value::as_array).into_iter().flatten();
    let hidden: Vec<_> = before.filter_map(Value::as_str).filter(|id| !shown.iter().any(|one| one == id)).collect();
    shown.extend(hidden.into_iter().map(Into::into));
    shown.into()
}

/// Every account, this one first.
fn order(store: &Store, first: &Account) -> Value {
    let mut all: Vec<_> = crate::limits::shown(store).iter().map(|quota| quota.account_id.clone()).collect();
    let first = first.id.to_string();
    all.retain(|id| *id != first);
    all.insert(0, first);
    ordered(store, all)
}
