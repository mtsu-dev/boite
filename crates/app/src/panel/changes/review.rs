//! The pull requests of a conversation, over its changes.

use crate::{
    app::{Order, View},
    order::State,
    panel::page::{Mark, Row, Rows},
    sheet::Sign,
    theme::icon,
};
use api::pulls::{Check, LinkedPullRequest, PullState, Review};

/// A pull request, then its checks: those that fail, those that run, and how many passed.
pub fn show(rows: &mut Rows, view: &View, pull: &LinkedPullRequest, review: Option<&Review>) {
    let (words, theme) = (view.set.words, view.set.theme);
    let checks = review.map_or(&[][..], |review| &review.checks);
    let (failed, others): (Vec<_>, Vec<_>) = checks.iter().partition(|check| state(check) == State::Failed);
    let (running, passed): (Vec<_>, Vec<_>) = others.into_iter().partition(|check| state(check) == State::Works);
    let (mark, ink) = match pull.state {
        PullState::Open if !failed.is_empty() => (icon::PULL_FAILING, theme.pull_open),
        PullState::Open => (icon::PULL_OPEN, theme.pull_open),
        PullState::Merged => (icon::PULL_MERGED, theme.accent_text),
        PullState::Closed => (icon::PULL_CLOSED, theme.pull_closed),
    };
    rows.row(Row {
        mark: Some(Mark::Icon(mark, ink)),
        title: format!("#{} {}", pull.number, pull.title),
        under: format!("{} \u{2190} {}", pull.base, pull.head),
        order: Some(Order::Visit(pull.url.clone())),
        tip: pull.title.clone(),
        ..Row::default()
    });
    for check in failed.iter().chain(&running) {
        rows.row(Row {
            mark: Some(Mark::Sign(Sign::State(state(check)))),
            title: check.name.clone(),
            order: Some(Order::Visit(check.url.clone())),
            depth: 1,
            ..Row::default()
        });
    }
    if !passed.is_empty() {
        rows.row(Row {
            mark: Some(Mark::Icon(icon::CHECK, theme.success)),
            title: words.checks_of(passed.len(), 0, 0),
            tip: passed.iter().map(|check| &*check.name).collect::<Vec<_>>().join("\n"),
            quiet: true,
            depth: 1,
            ..Row::default()
        });
    }
}

fn state(check: &Check) -> State {
    match &*check.state.to_uppercase() {
        "FAILURE" | "ERROR" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE" => State::Failed,
        "IN_PROGRESS" | "QUEUED" | "PENDING" | "WAITING" | "EXPECTED" | "REQUESTED" => State::Works,
        _ => State::Rests,
    }
}
