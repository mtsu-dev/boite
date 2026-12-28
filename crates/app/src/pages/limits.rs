//! The limits: what is left of each plan, the alerts that a person sets on it, which accounts are followed, and the
//! gateway that answers in their place.

mod alerts;
mod cards;
mod extras;
pub mod gateway;
mod moves;

pub use gateway::setup;

use super::policy;
use crate::{
    app::Order,
    facts::Mark,
    form::{self, Form},
    limits::{self, reads},
    logo,
    pages::accounts::{begin_rename, rename},
    sheet::{Look, turning},
    store::News,
    texts::{CONNECT_PROVIDER, RENAME, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    AccountId,
    accounts::{AccountStatus, ConfigureQuota, ConfigureQuotaParams, Period, Quota, QuotaStatus, Quotas},
    policy::Rule,
};
use egui::{Id, Sense, pos2, vec2};
use std::collections::{BTreeMap, HashMap};

pub const PIN: Text = Text("Pin model quotas", "Épingler les quotas du modèle");
pub const UNPIN: Text = Text("Unpin model quotas", "Désépingler les quotas du modèle");
const PIN_HINT: Text = Text(
    "A card under the conversations with the limits of the model in use",
    "Une carte sous les conversations avec les limites du modèle utilisé",
);
const TRACKED: Text = Text("Tracked accounts", "Comptes suivis");
const TRACKED_HINT: Text =
    Text("Boite only asks the accounts switched on here.", "Boite n'interroge que les comptes activés ici.");
const READS_OFF: Text = Text(
    "Your organization turned off quota reads on this machine, so no limit is read for your accounts.",
    "Votre organisation a désactivé la lecture des quotas sur cette machine\u{a0}: aucune limite n'est lue pour vos comptes.",
);
pub const FAILED: Text = Text("Couldn't read the limits: {}", "Lecture des limites impossible\u{a0}: {}");

/// What a person has open on the page.
#[derive(Clone, Default)]
pub struct Hand {
    /// The accounts whose alerts show.
    alerts: Vec<String>,
    /// The account and the period that another share is being written for.
    writes: Option<(String, Period)>,
    /// The account that a reset is about to be used on, and what was asked for those where one was.
    resets: Option<String>,
    asked: HashMap<String, Mark>,
    /// The shares that were sent for a period of an account, which the next change starts from until the core has them.
    sent: BTreeMap<(String, Period), (Mark, Vec<u8>)>,
    /// The account whose name is being written.
    renames: Option<AccountId>,
    /// The card that is being dragged.
    drags: Option<String>,
}

/// The answers that are the whole list.
fn told(quotas: Vec<Quota>) -> News {
    News::Learned(crate::facts::Fact::of::<Quotas>(Ok(quotas)))
}

pub fn show(form: &mut Form) {
    let (words, danger, store) = (form.view.set.words, form.view.set.theme.danger, form.view.store);
    let id = Id::unique("limits page");
    let mut hand: Hand = form::hand(form.ui.ctx(), form.view.store, id);
    let shown = limits::shown(store);
    tools(form, !shown.is_empty());
    gateway::switch(form);
    if policy::forbids(store, Rule::QuotaReads) {
        form.card("", |form| {
            form.lock(policy::lock(&form.view, &[Rule::QuotaReads]));
            form.told(words.say(READS_OFF), "", "", 0.0);
        });
    }
    reads::see(form.ui.ctx(), reads::PAGE);
    if let Some(reason) = &store.limits.failed {
        form.card("", |form| form.note(&words.fill(FAILED, reason), danger));
    }
    match store.facts.of::<Quotas>() {
        None => form.card("", |form| form.wait()),
        Some(Err(reason)) => form.card("", |form| form.note(&words.fill(FAILED, reason), danger)),
        Some(Ok(all)) => {
            let (pooled, own): (Vec<_>, Vec<_>) = shown.iter().copied().partition(|quota| quota.gateway.is_some());
            let tracked: Vec<_> = all.iter().filter(|quota| is_tracked(form, quota)).collect();
            gateway::pools(form, &mut hand, &pooled);
            if !own.is_empty() {
                cards::show(form, &mut hand, &own, true);
            } else if tracked.is_empty() && pooled.is_empty() {
                empty(form);
            }
            if !tracked.is_empty() {
                form.about(words.say(TRACKED_HINT));
                form.card(words.say(TRACKED), |form| {
                    for quota in &tracked {
                        form.part(&quota.account_id, true, |form| follow(form, &mut hand, quota));
                    }
                });
            }
        }
    }
    form::keep(form.ui.ctx(), form.view.store, id, hand);
}

/// The pin of the model in use, and the way to read all of them again.
fn tools(form: &mut Form, any: bool) {
    let words = form.view.set.words;
    let rect = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 32.0), Sense::hover()).0;
    let end = pos2(rect.right() - 16.0, rect.center().y);
    let is_busy = form.view.store.limits.is_busy();
    if turning(form.ui, form.view.set, end, (icon::REFRESH, 15.0), words.say(limits::AGAIN), is_busy) {
        form.orders.push(reads::refresh());
        form.orders.push(gateway::look());
    }
    let pinned = form.view.store.pinned;
    if pinned || any {
        let (sign, does) = if pinned { (icon::PIN_OFF, UNPIN) } else { (icon::PIN, PIN) };
        let pressed = form.end(&mut (rect.right() - 40.0), end.y, (Some(sign), words.say(does)), Look::Bare);
        if pressed.on_hover_text(words.say(PIN_HINT)).clicked() {
            form.orders.push(Order::Set("window.pinned", (!pinned).into()));
        }
    }
    form.ui.add_space(8.0);
}

/// Whether it is an account of ours that has something to say, asked or not.
fn is_tracked(form: &Form, quota: &Quota) -> bool {
    let store = form.view.store;
    let is_out = |account: &&api::accounts::Account| {
        account.id.to_string() == quota.account_id && account.status == AccountStatus::Unauthenticated
    };
    quota.gateway.is_none()
        && quota.status != QuotaStatus::Unsupported
        && store.provider(&quota.provider_id).is_none_or(|agent| agent.enabled)
        && !store.accounts.iter().any(|account| is_out(&account))
}

/// An account, whether it is read, and its name, which can be changed here too.
fn follow(form: &mut Form, hand: &mut Hand, quota: &Quota) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let account = form.view.store.accounts.iter().find(|account| account.id.to_string() == quota.account_id);
    let rect = form.room(48.0);
    let middle = rect.center().y;
    logo::show(form.ui, set, &quota.provider_id, &quota.provider_name, pos2(rect.left() + 8.0, middle), 16.0);
    let agent = set.line(&quota.provider_name, Theme::text(Face::Text, TEXT_META, theme.foreground), 240.0);
    let called = set.words.account(account.map_or(&quota.label, |account| &account.label));
    let label = set.line(called, Theme::text(Face::Text, TEXT_META, theme.muted), rect.width() - 400.0);
    let (at, wide) = (pos2(rect.left() + 26.0, middle - agent.size().y / 2.0), agent.size().x);
    form.read(at, agent, theme.foreground);
    form.read(at + vec2(wide + 8.0, 0.0), label, theme.muted);
    let name = format!("{} · {}", quota.provider_name, called);
    let mut right = rect.right();
    if let Some(account) = account
        && form.end(&mut right, middle, (None, set.words.say(RENAME)), Look::Bare).clicked()
    {
        hand.renames = Some(account.id);
        begin_rename(form);
    }
    if form::switch(form.ui, set, pos2(right - 24.0, middle), &name, quota.enabled)
        && let Ok(account_id) = quota.account_id.parse()
    {
        let params = ConfigureQuotaParams { account_id, enabled: !quota.enabled };
        form.orders.push(Order::ask::<ConfigureQuota>(params, told));
    }
    if let Some(account) = account.filter(|account| hand.renames == Some(account.id)) {
        rename(form, &mut hand.renames, account);
    }
}

fn empty(form: &mut Form) {
    let words = form.view.set.words;
    form.card("", |form| {
        if form.button("", words.say(limits::EMPTY), words.say(CONNECT_PROVIDER), Look::Outline) {
            form.orders.push(Order::Setting(super::Page::Accounts, None));
        }
    });
}
