//! What the agent changed in the files, what is not committed yet, and the pull requests with their checks.

use super::{
    Asks, Pane, Wish,
    files::changed,
    page::{Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, View},
    diff,
    order::State,
    sheet::{Look, Sheet, Sign, meta},
    texts::{MADE_HERE, Text},
    theme::icon,
};
use api::{
    files::{ChangeDiff, FileParams, ListChanged},
    git::{Diff, DiffParams, GitChange, GitDiff, GitStatus, Status},
    pulls::{Check, LinkParams, LinkedPullRequest, PullState, ReadReview, Review},
    threads::ThreadParams,
};
use egui::{Align2, Rect, Ui, pos2, vec2};
use std::collections::HashMap;

const BINARY: Text = Text("Not a text", "Ce n'est pas du texte");
const CLEAN: Text = Text("Working copy clean", "Copie de travail propre");
const UNCOMMITTED: Text = Text("Not committed", "Non validé");
const NO_CHANGES: Text =
    Text("This conversation changed no file yet", "Cette conversation n'a encore modifié aucun fichier");

/// So many lines of a diff show until a person wants all of them.
const GLANCE: usize = 200;

#[derive(Default)]
pub struct Changes {
    page: Page,
    revision: u64,
    made: Option<Result<Vec<GitChange>, String>>,
    status: Option<GitStatus>,
    /// Those that were opened, by the side they are of and their path.
    diffs: HashMap<String, Result<GitDiff, String>>,
    reviews: HashMap<String, Review>,
}

const MADE: &str = "made ";
const NOW: &str = "now ";

impl Changes {
    fn read(&self, asks: &Asks, key: String) {
        let thread_id = asks.thread;
        let came = |pane: &mut Self, key, diff| {
            pane.diffs.insert(key, diff);
            pane.revision += 1;
        };
        if let Some(path) = key.strip_prefix(MADE) {
            let params = FileParams { thread_id, path: path.into() };
            asks.ask::<Self, ChangeDiff>(params, move |pane, diff, _| came(pane, key, diff.map(|diff| diff.diff)));
        } else if let Some(path) = key.strip_prefix(NOW) {
            let known = self.status.iter().flat_map(|status| &status.changes).find(|change| change.path == path);
            let old_path = Some(known.and_then(|change| change.old_path.clone()).into());
            let params = DiffParams { thread_id, path: path.into(), r#ref: None, old_path };
            asks.ask::<Self, Diff>(params, move |pane, diff, _| came(pane, key, diff));
        }
    }
}

impl Pane for Changes {
    fn ask(&mut self, asks: &Asks) {
        let thread_id = asks.thread;
        asks.ask::<Self, ListChanged>(ThreadParams { thread_id }, |pane, made, _| {
            pane.made = Some(made.map(|made| made.changes));
            pane.revision += 1;
        });
        asks.ask::<Self, Status>(ThreadParams { thread_id }, |pane, status, _| {
            // A folder without a repository has none.
            pane.status = status.ok();
            pane.revision += 1;
        });
        self.diffs.keys().for_each(|key| self.read(asks, key.clone()));
        let pulls = asks.store.open.iter().flat_map(|open| &open.pulls).filter(|pull| pull.state == PullState::Open);
        for pull in pulls {
            let url = pull.url.clone();
            asks.ask::<Self, ReadReview>(LinkParams { thread_id, url: url.clone() }, |pane, review, _| {
                pane.reviews.extend(review.ok().map(|review| (url, review)));
                pane.revision += 1;
            });
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        self.page.flip(key);
        if self.page.is_open(key) {
            self.read(asks, key.into());
        } else {
            self.diffs.remove(key);
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        self.page.show(ui, view, self.revision, orders, |rows| {
            let Some(made) = &self.made else {
                return rows.wait();
            };
            for pull in view.store.open.iter().flat_map(|open| &open.pulls) {
                review(rows, view, pull, self.reviews.get(&pull.url));
            }
            match made {
                Err(problem) => rows.none(problem),
                Ok(made) if made.is_empty() => rows.none(words.say(NO_CHANGES)),
                Ok(made) => {
                    if rows.section(words.say(MADE_HERE), made.len()) {
                        files(rows, view, MADE, made, &self.diffs);
                    }
                }
            }
            let Some(status) = &self.status else { return };
            if rows.fold(words.say(UNCOMMITTED), status.changes.len(), true) {
                let branch = status.branch.clone().unwrap_or_default();
                rows.row(Row {
                    mark: Some(Mark::Icon(icon::BRANCH, view.set.theme.muted)),
                    title: branch,
                    end: words.ahead(status.ahead, status.behind),
                    ..Row::default()
                });
                if status.changes.is_empty() {
                    rows.none(words.say(CLEAN));
                }
                files(rows, view, NOW, &status.changes, &self.diffs);
            }
        });
    }
}

/// Each file, with its lines under it once it was opened.
fn files(
    rows: &mut Rows,
    view: &View,
    side: &str,
    all: &[GitChange],
    diffs: &HashMap<String, Result<GitDiff, String>>,
) {
    for change in all {
        let key = format!("{side}{}", change.path);
        rows.row(changed(view, change, Order::Panel(Wish::Flip(key.clone()))));
        if rows.is_flipped(&key) {
            match diffs.get(&key) {
                Some(Ok(diff)) => lines(rows, view, &key, diff),
                other => rows.missing(other.and_then(|diff| diff.as_ref().err())),
            }
        }
    }
}

fn lines(rows: &mut Rows, view: &View, key: &str, diff: &GitDiff) {
    let (set, words, theme) = (view.set, view.set.words, view.set.theme);
    if diff.binary {
        return rows.none(words.say(BINARY));
    }
    let sides = [&diff.old_text, &diff.new_text].map(|text| text.as_deref().unwrap_or_default());
    let all = diff::lines(sides[0], sides[1]);
    let whole = format!("all {key}");
    let shown = if rows.is_flipped(&whole) { all.len() } else { all.len().min(GLANCE) };
    let mut sheet = Sheet::default();
    sheet.place(&diff::sheet(set, &all[..shown], rows.wide - 24.0, 6), vec2(12.0, 2.0));
    if shown < all.len() {
        let place = Rect::from_min_size(pos2(12.0, sheet.size.y), vec2(rows.wide - 24.0, 30.0));
        let name = words.more_lines(all.len() - shown);
        sheet.press(place, name.clone(), Look::Bare, Order::Panel(Wish::Flip(whole)));
        sheet.mark(Align2::CENTER_CENTER, place.center(), meta(set, name, theme.suggestion));
    }
    sheet.size.y += 6.0;
    rows.sheet(sheet);
}

/// A pull request, then its checks: those that fail, those that run, and how many passed.
fn review(rows: &mut Rows, view: &View, pull: &LinkedPullRequest, review: Option<&Review>) {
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
