//! What an account has besides its windows: credits, and the resets that a plan keeps in reserve.

use super::Hand;
use crate::{
    app::Order,
    facts::Mark,
    form::Form,
    limits,
    popover::meter,
    sheet::Look,
    texts::{CANCEL, SOME_LEFT, Text},
    theme::{Face, TEXT_META, Theme, icon},
    times::local,
    words::Words,
};
use api::{
    accounts::{CreditKind, Credits, Quota, QuotaStatus, ResetOutcome, ResetQuota, ResetQuotaParams},
    gateway::PoolCredit,
};
use egui::{Rect, pos2, vec2};

const BUDGET: Text = Text("Monthly budget remaining", "Budget mensuel restant");
const REMAINING: Text = Text("Credits remaining", "Crédits restants");
const CREDITS: Text = Text("{} credits", "{} crédits");
const OF: Text = Text("{} of ", "{} sur ");
const USED: Text = Text("{} used", "{} utilisés");
const BANKED: Text = Text("{} banked reset", "{} reset en réserve");
const BANKED_ALL: Text = Text("{} banked resets", "{} resets en réserve");
const EXPIRES: Text = Text("Next reset expires {}", "Prochain reset expirant {}");
const USE: Text = Text("Use reset", "Utiliser un reset");
const SURE: Text = Text("Use one reset", "Consommer ce reset");
const SURE_BODY: Text = Text(
    "This consumes the available reset closest to expiring on this {} account and clears its current usage limits. It cannot be undone.",
    "Cette action consomme le reset disponible le plus proche de son expiration sur ce compte {} et réinitialise ses limites actuelles. Elle est irréversible.",
);
const USING: Text = Text("Using reset", "Reset en cours");
const APPLIED: Text = Text("Reset applied. Usage limits refreshed.", "Reset appliqué. Limites actualisées.");
const NOTHING: Text = Text(
    "Nothing to reset right now. No reset was consumed.",
    "Aucune limite à réinitialiser. Aucun reset n'a été consommé.",
);
const NO_CREDIT: Text =
    Text("No banked reset is available for this account.", "Aucun reset en réserve n'est disponible pour ce compte.");
const ALREADY: Text =
    Text("This reset was already used. Limits refreshed.", "Ce reset a déjà été utilisé. Limites actualisées.");
const UNREAD: Text = Text(
    "Reset applied, but the new limits could not be read. Refresh to check.",
    "Reset appliqué, mais les nouvelles limites n'ont pas pu être lues. Actualisez pour vérifier.",
);
const FAILED: Text = Text("Could not use the reset: {}", "Impossible d'utiliser le reset\u{a0}: {}");

impl Words {
    /// An amount to the hundredth, with no zero after it.
    pub fn amount(&self, amount: f64) -> String {
        let said = format!("{}", (amount * 100.0).round() / 100.0);
        if self.french { said.replace('.', ",") } else { said }
    }
}

/// What can still be spent, when there is any: a budget only counts once a window is empty.
fn left(quota: &Quota) -> Option<(&Credits, f64)> {
    let credits = quota.limits.credits.as_ref().filter(|_| quota.enabled && quota.status == QuotaStatus::Ready)?;
    let left = credits.remaining.filter(|left| left.is_finite() && *left > 0.0)?;
    let is_out = quota.limits.windows.iter().any(|window| window.used_percent >= 100.0);
    let counts = match credits.kind {
        CreditKind::Balance => credits.enabled != Some(false),
        CreditKind::Budget => is_out && credits.enabled == Some(true) && credits.limit.is_some_and(|limit| limit > 0.0),
    };
    counts.then_some((credits, left))
}

pub fn credits(form: &mut Form, quota: &Quota) {
    let words = form.view.set.words;
    if let Some((credits, left)) = left(quota) {
        let share = credits.limit.filter(|limit| *limit > 0.0).map(|limit| (left / limit).clamp(0.0, 1.0));
        let (name, said) = match credits.kind {
            CreditKind::Balance => (REMAINING, words.fill(CREDITS, words.amount(left))),
            CreditKind::Budget => {
                (BUDGET, words.fill(crate::texts::LEFT, words.share(share.unwrap_or_default() * 100.0)))
            }
        };
        line(form, words.say(name), &said, share.map(|share| share as f32));
    }
    for credit in quota.gateway.iter().flat_map(|gateway| &gateway.credits) {
        if !quota.limits.windows.iter().any(|window| window.id == credit.id) {
            form.part(("credit", &credit.id), true, |form| pooled(form, credit));
        }
    }
}

/// One of a gateway: a bar when the share of it that is used is known.
fn pooled(form: &mut Form, credit: &PoolCredit) {
    let words = form.view.set.words;
    let unit = credit.unit.as_ref().map(|unit| format!(" {unit}")).unwrap_or_default();
    let amount = match (credit.remaining, credit.limit, credit.used) {
        (Some(left), Some(limit), _) => {
            format!("{}{}{unit}", words.fill(OF, words.amount(left)), words.amount(limit))
        }
        (Some(left), None, _) => format!("{}{unit}", words.amount(left)),
        (None, _, Some(used)) => format!("{}{unit}", words.fill(USED, words.amount(used))),
        _ => "-".into(),
    };
    let limit = credit.limit.filter(|limit| *limit > 0.0);
    let used = match (credit.unit.as_deref(), credit.used, credit.remaining, limit) {
        (Some("%"), Some(used), ..) => Some(used),
        (Some("%"), None, Some(left), _) => Some(100.0 - left),
        (_, Some(used), _, Some(limit)) => Some(used / limit * 100.0),
        (_, None, Some(left), Some(limit)) => Some(100.0 - left / limit * 100.0),
        _ => None,
    };
    let Some(used) = used.filter(|used| used.is_finite()) else { return line(form, &credit.label, &amount, None) };
    let said = match (credit.unit.as_deref(), credit.remaining) {
        (Some("%"), _) => words.fill(crate::texts::LEFT, words.share(100.0 - used)),
        (_, Some(_)) => words.fill(SOME_LEFT, amount),
        _ => amount,
    };
    line(form, &credit.label, &said, Some((1.0 - used / 100.0) as f32));
    if let Some(at) = credit.resets_at {
        form.remark(&words.fill(limits::OPENS, words.opens(at)), form.view.set.theme.muted);
    }
}

fn line(form: &mut Form, name: &str, amount: &str, share: Option<f32>) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let rect = form.more(if share.is_some() { 38.0 } else { 26.0 });
    let mark = set.icon(icon::WALLET, 13.0, theme.success);
    form.ui.painter().galley(pos2(rect.left(), rect.top() + 9.0 - mark.size().y / 2.0), mark, theme.success);
    let said = set.line(amount, Theme::text(Face::Title, TEXT_META, theme.foreground), 200.0);
    let from = rect.right() - said.size().x;
    let label = set.line(name, Theme::text(Face::Text, TEXT_META, theme.muted), from - rect.left() - 28.0);
    form.read(pos2(from, rect.top()), said, theme.foreground);
    form.read(pos2(rect.left() + 20.0, rect.top()), label, theme.muted);
    if let Some(share) = share {
        let track = Rect::from_min_size(rect.min + vec2(0.0, 24.0), vec2(rect.width(), 7.0));
        meter(form.ui, theme, track, share, theme.success, &format!("{name}: {amount}"));
    }
}

/// The resets in reserve. Using one asks once more, for it cannot be taken back.
pub fn resets(form: &mut Form, hand: &mut Hand, quota: &Quota) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let account = &quota.account_id;
    let known = quota.limits.reset_credits.filter(|all| all.available_count > 0);
    let facts = &form.view.store.facts;
    let is_used = hand.asked.get(account).is_some_and(|mark| facts.to::<ResetQuota>(*mark).is_none());
    let is_read = quota.enabled && quota.status == QuotaStatus::Ready;
    if let Some(all) = known.filter(|_| is_read) {
        let rect = form.more(38.0);
        let mark = set.icon(icon::HISTORY, 13.0, theme.muted);
        form.ui.painter().galley(pos2(rect.left(), rect.center().y - mark.size().y / 2.0), mark, theme.muted);
        let count = words.fill(if all.available_count == 1 { BANKED } else { BANKED_ALL }, all.available_count);
        let said = set.line(count, Theme::text(Face::Text, TEXT_META, theme.foreground), rect.width() - 160.0);
        form.read(pos2(rect.left() + 20.0, rect.center().y - said.size().y / 2.0), said, theme.foreground);
        let can = matches!(&*quota.provider_id, "claude" | "codex") && quota.error.is_none() && quota.gateway.is_none();
        let asks = hand.resets.as_ref() == Some(account);
        if can
            && !asks
            && !is_used
            && form.end(&mut rect.right(), rect.center().y, (None, words.say(USE)), Look::Outline).clicked()
        {
            hand.resets = Some(account.clone());
        }
        if let Some(at) = all.next_expires_at {
            let then = local(at);
            let time = format!("{} {}", then.format("%d/%m/%Y"), words.time(&then));
            form.remark(&words.fill(EXPIRES, time), theme.muted);
        }
        if can && asks {
            sure(form, hand, quota);
        }
    }
    if let Some(mark) = hand.asked.get(account) {
        outcome(form, *mark);
    }
}

fn sure(form: &mut Form, hand: &mut Hand, quota: &Quota) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    form.remark(&words.fill(SURE_BODY, &quota.provider_name), theme.foreground);
    let rect = form.more(42.0);
    let (mut right, middle) = (rect.right(), rect.center().y);
    if form.end(&mut right, middle, (None, words.say(SURE)), Look::Primary).clicked()
        && let Ok(account_id) = quota.account_id.parse()
    {
        let mark = Mark::next();
        hand.resets = None;
        hand.asked.insert(quota.account_id.clone(), mark);
        form.orders.push(Order::learn_to::<ResetQuota>(mark, ResetQuotaParams { account_id, confirmed: true }));
    }
    if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
        hand.resets = None;
    }
}

fn outcome(form: &mut Form, mark: Mark) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    match form.view.store.facts.to::<ResetQuota>(mark) {
        None => form.remark(words.say(USING), theme.muted),
        Some(Err(reason)) => form.remark(&words.fill(FAILED, reason), theme.danger),
        Some(Ok(reset)) => {
            let said = match reset.outcome {
                ResetOutcome::Reset if reset.quota.status != QuotaStatus::Ready => UNREAD,
                ResetOutcome::Reset => APPLIED,
                ResetOutcome::NothingToReset => NOTHING,
                ResetOutcome::NoCredit => NO_CREDIT,
                ResetOutcome::AlreadyRedeemed => ALREADY,
            };
            form.remark(words.say(said), theme.muted);
        }
    }
}
