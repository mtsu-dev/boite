//! What stopped a conversation, or holds a prompt of it, above the box, with the ways to go on.

use crate::{
    app::{Order, View},
    choices,
    docked::{self, Notice, Way},
    menu,
    sheet::Look,
    texts::{RESUME, Text},
    theme::{icon, pad},
    words::Words,
};
use api::{
    Time, TurnId,
    messages::Part,
    threads::{Thread, ThreadParams},
    turns::{
        CancelRetry, Held, Recover, RecoverParams, Recovery, RecoveryKind, Resume, ResumeParams, Retry, RetryKind,
        Turn, TurnStatus,
    },
};
use egui::{Rect, Ui};

const LIMIT: Text = Text("Usage limit reached", "Limite d'usage atteinte");
const CAPACITY: Text = Text("Model at capacity", "Modèle saturé");
const CUT: Text = Text("Stopped before its answer", "Arrêté avant sa réponse");
const NO_RETRY: Text = Text("Do not resume", "Ne pas reprendre");
const NO_TRIES: Text = Text("Stop retrying", "Arrêter les essais");
const OTHER_MODEL: Text = Text("Resume with another model", "Reprendre avec un autre modèle");
const GOES_ON: Text = Text("Continue the interrupted request.", "Continuer la demande interrompue.");
const UNKNOWN: Text = Text("The quota reset time is unknown.", "L'heure de réinitialisation du quota est inconnue.");
const CHECKS: Text = Text(
    "Checking quota on the new selection before resuming.",
    "Vérification du quota de la nouvelle sélection avant la reprise.",
);
const TRIES: Text = Text("Trying again in {}, try {n} of {all}.", "Nouvel essai dans {}, essai {n} sur {all}.");
const RESUMES: Text =
    Text("Resumes by itself in {}, resume {n} of {all}.", "Reprise automatique dans {}, reprise {n} sur {all}.");
/// What the core says when it looked for another way to go on and found none.
const NO_QUOTA: &str = "The selected account or model has no confirmed quota left.";

const KEPT: Text = Text("Prompt saved before restart", "Message conservé avant le redémarrage");
const NOT_SENT: Text = Text(
    "This prompt has not been sent to the agent. Resume it with its saved model and account, or remove it from the queue.",
    "Ce message n'a pas été envoyé à l'agent. Reprenez-le avec son modèle et son compte enregistrés, ou retirez-le de la file.",
);
const SAVED: Text = Text("Saved selection: {}", "Sélection enregistrée\u{a0}: {}");
const SEND: Text = Text("Resume prompt", "Reprendre le message");
const REMOVE: Text = Text("Remove from queue", "Retirer de la file");

/// Draws it on what is below. Says how much room it takes.
pub fn show(ui: &Ui, view: &View, thread: &Thread, below: Rect, orders: &mut Vec<Order>) -> f32 {
    let open = view.store.open.as_ref().filter(|open| open.thread == thread.id);
    let column = below.with_max_y(below.top() - pad::APART).with_min_y(f32::NEG_INFINITY);
    let kept = open.and_then(|open| open.turns.iter().find(|turn| turn.queue_hold.is_some() && waits(turn)));
    if let Some(turn) = kept {
        return pad::APART + held(ui, view, turn, column, orders);
    }
    let retry = thread.retry.as_ref();
    let cut = thread.recovery.as_ref().filter(|cut| retry.is_some() || !is_on_card(view, cut));
    if retry.is_none() && cut.is_none() {
        return 0.0;
    }
    pad::APART + stopped(ui, view, thread, (retry, cut), column, orders)
}

fn waits(turn: &Turn) -> bool {
    turn.status == TurnStatus::Queued
}

/// The error in the conversation has the button that goes on.
fn is_on_card(view: &View, cut: &Recovery) -> bool {
    let Some(open) = view.store.open.as_ref().filter(|_| cut.kind == RecoveryKind::Interrupted) else {
        return false;
    };
    let failed = open.turns.iter().rfind(|turn| turn.started_at.is_some());
    failed.is_some_and(|turn| turn.id == cut.turn_id && turn.status == TurnStatus::Error)
        && open.messages.iter().any(|message| {
            message.head.turn_id == cut.turn_id && message.parts.iter().any(|part| matches!(part, Part::Error { .. }))
        })
}

/// A prompt that waited while the core was away, which a person sends or removes.
fn held(ui: &Ui, view: &View, turn: &Turn, column: Rect, orders: &mut Vec<Order>) -> f32 {
    let (set, words, run) = (view.set, view.set.words, &turn.execution);
    let model = run.model.as_deref().unwrap_or(&run.provider_id);
    let model = view
        .store
        .provider(&run.provider_id)
        .and_then(|agent| {
            agent.models.iter().find(|known| Some(&known.id) == run.model.as_ref()).map(|known| known.name.as_str())
        })
        .unwrap_or(model);
    let account = view.store.accounts.iter().find(|account| account.id == run.account_id);
    let on = account.map_or_else(|| model.to_string(), |account| format!("{model} · {}", account.label));
    let notice = Notice {
        sign: (icon::CLOCK, set.theme.subtle),
        title: words.say(KEPT),
        info: None,
        lines: &[words.say(NOT_SENT).into(), words.fill(SAVED, on)],
        ways: &[Way::new(words.say(SEND), Look::Primary), Way::new(words.say(REMOVE), Look::Outline)],
    };
    let (tall, pressed) = docked::show(ui, view, &notice, column);
    for (pressed, action) in pressed.iter().zip([Held::Resume, Held::Discard]) {
        if pressed.clicked() {
            let turn = RecoverParams { thread_id: turn.thread_id, turn_id: turn.id, action };
            orders.push(Order::tell::<Recover>(turn));
        }
    }
    tall
}

/// What the core tries again by itself, and what a person can go on with.
fn stopped(
    ui: &Ui,
    view: &View,
    thread: &Thread,
    (retry, cut): (Option<&Retry>, Option<&Recovery>),
    column: Rect,
    orders: &mut Vec<Order>,
) -> f32 {
    let (set, words) = (view.set, view.set.words);
    let is_limit = retry.map(|retry| retry.kind == RetryKind::UsageLimit);
    let is_limit = is_limit.or(cut.map(|cut| cut.kind == RecoveryKind::UsageLimit)) == Some(true);
    let is_full = retry.is_some_and(|retry| retry.kind == RetryKind::Capacity);
    let title = if is_limit {
        LIMIT
    } else if is_full {
        CAPACITY
    } else {
        CUT
    };
    // A person can go on now with what the core would only try later.
    let now = cut.filter(|cut| retry.is_none_or(|retry| is_limit && retry.turn_id == cut.turn_id));
    let models = now.filter(|_| is_limit && thread.agent_session_id.is_none()).map_or(Vec::new(), |_| {
        let current = choices::model(view.store, &choices::of(thread)).map(|model| &model.id);
        let models = view.store.provider(&thread.provider_id).map_or(&[][..], |provider| &provider.models);
        models.iter().filter(|model| !model.legacy && Some(&model.id) != current).collect()
    });

    let mut ways = Vec::new();
    ways.extend(now.map(|_| Way::new(words.say(RESUME), Look::Primary)));
    ways.extend((!models.is_empty()).then(|| Way::new(words.say(OTHER_MODEL), Look::Outline)));
    let give_up = if is_full { NO_TRIES } else { NO_RETRY };
    ways.extend(retry.map(|_| Way::new(words.say(give_up), Look::Outline)));
    let (lines, turns_at) = about(words, retry, cut);
    ui.ctx().request_repaint_after_secs(turns_at);
    let sign = (icon::CLOCK, set.theme.subtle);
    let notice = Notice { sign, title: words.say(title), info: None, lines: &lines, ways: &ways };
    let (tall, pressed) = docked::show(ui, view, &notice, column);

    let resume = |turn_id: TurnId, model: Option<Option<String>>| {
        let expected_selection_version = Some(thread.selection_version);
        let how = ResumeParams { thread_id: thread.id, turn_id, model, effort: None, expected_selection_version };
        Order::tell::<Resume>(how)
    };
    let mut pressed = pressed.iter();
    if let Some(cut) = now {
        orders.extend(pressed.next().filter(|on| on.clicked()).map(|_| resume(cut.turn_id, None)));
        if let Some(on) = pressed.next().filter(|_| !models.is_empty()) {
            menu::under(on, |ui| {
                for model in models {
                    if menu::item(ui, set, icon::ARROW_RIGHT, &model.name) {
                        orders.push(resume(cut.turn_id, Some(Some(model.id.clone()))));
                    }
                }
            });
        }
    }
    if retry.is_some() && pressed.next_back().is_some_and(|on| on.clicked()) {
        orders.push(Order::tell::<CancelRetry>(ThreadParams { thread_id: thread.id }));
    }
    tall
}

/// What is said of it, and for how many seconds that stays true.
fn about(words: &Words, retry: Option<&Retry>, cut: Option<&Recovery>) -> (Vec<String>, f32) {
    let left = |at: Time| (at.0 - Time::now().0).max(0);
    // It says in how many minutes.
    let minute = |at: Time| ((at.0 - Time::now().0).rem_euclid(60_000) + 1) as f32 / 1000.0;
    if let Some(retry) = retry {
        let tries = |text: Text| {
            let time = words.lasted((left(retry.at) as f32 / 1000.0).ceil());
            let said = words.fill(text, time).replace("{n}", &retry.attempt.to_string());
            (vec![said.replace("{all}", &retry.attempts.to_string())], (left(retry.at) % 1000 + 1) as f32 / 1000.0)
        };
        return match (retry.kind, retry.resets_at) {
            (RetryKind::Capacity, _) => tries(TRIES),
            (RetryKind::AutoContinue, _) => tries(RESUMES),
            (RetryKind::UsageLimit, None) => (vec![words.say(CHECKS).into()], f32::INFINITY),
            (RetryKind::UsageLimit, Some(_)) if retry.attempt > 1 => tries(TRIES),
            (RetryKind::UsageLimit, Some(resets)) => {
                let is_same = (resets.0 - retry.at.0).abs() < 60_000;
                let resets = (!is_same).then(|| words.is_back(resets));
                (std::iter::once(words.goes_on(retry.at)).chain(resets).collect(), minute(retry.at))
            }
        };
    }
    let Some(cut) = cut else { return (Vec::new(), f32::INFINITY) };
    let detail = cut.detail.as_deref();
    let why = detail.map(|detail| words.kept(detail));
    let (said, turns) = match (cut.kind, cut.resets_at.flatten()) {
        (RecoveryKind::UsageLimit, Some(at)) => (Some(words.is_back(at)), minute(at)),
        // The time that nobody knows would read as the reason.
        (RecoveryKind::UsageLimit, None) => {
            ((detail != Some(NO_QUOTA)).then(|| words.say(UNKNOWN).into()), f32::INFINITY)
        }
        (RecoveryKind::Interrupted, _) => (why.is_none().then(|| words.say(GOES_ON).into()), f32::INFINITY),
    };
    (said.into_iter().chain(why).collect(), turns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::TurnId;

    #[test]
    fn a_stop_says_when_it_goes_on() {
        let words = Words::of("en");
        let at = Time(Time::now().0 + 41_500);
        let retry = |kind, resets_at| Retry { kind, turn_id: TurnId::new(), at, attempt: 2, attempts: 5, resets_at };
        let (lines, turns) = about(words, Some(&retry(RetryKind::Capacity, None)), None);
        assert_eq!(lines, ["Trying again in 42s, try 2 of 5."]);
        assert!(turns <= 1.001, "it counts the seconds: {turns}");
        let (lines, turns) = about(words, Some(&retry(RetryKind::UsageLimit, None)), None);
        assert_eq!((&*lines[0], turns), (CHECKS.0, f32::INFINITY));
        let late = retry(RetryKind::UsageLimit, Some(Time(1)));
        let (lines, turns) = about(words, Some(&late), None);
        assert_eq!(lines, ["Trying again in 42s, try 2 of 5."]);
        assert!(turns <= 1.001, "it counts the seconds on a post-reset try: {turns}");
        let first = Retry { attempt: 1, attempts: 4, resets_at: Some(Time(at.0 - 60_000)), ..late };
        assert!(about(words, Some(&first), None).0[0].contains("once the limit is reset"));

        let cut = |kind, detail: Option<&str>| {
            let detail = detail.map(Into::into);
            Recovery { turn_id: TurnId::new(), kind, resets_at: Some(None), detail }
        };
        let said = |cut| about(Words::of("fr"), None, Some(&cut)).0;
        assert_eq!(said(cut(RecoveryKind::UsageLimit, None)), [UNKNOWN.1]);
        let spent = said(cut(RecoveryKind::UsageLimit, Some(NO_QUOTA)));
        assert_eq!(spent, [Words::of("fr").kept(NO_QUOTA)], "and no word of its reset");
        assert_eq!(said(cut(RecoveryKind::Interrupted, None)), [GOES_ON.1]);
        assert_eq!(said(cut(RecoveryKind::Interrupted, Some("the agent left"))), ["the agent left"]);
    }
}
