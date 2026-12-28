//! The pull requests that Boite reads for the agent: what it last saw of each, or why it could not look.

use crate::{
    app::{Order, View},
    panel::page::{Mark, Row, Rows},
    sheet::Act,
    texts::{RUNNING, Text, WATCHES},
    theme::icon,
    words::Words,
};
use api::{
    ThreadId,
    pulls::{PauseReason, PullRequestWatch, Unwatch, WatchParams},
};

const CONFLICT: Text = Text("Conflicts with {}", "En conflit avec {}");
const STOP_WATCH: Text = Text("Stop watching", "Arrêter la surveillance");
const NOT_READ: Text = Text("Not read yet", "Pas encore lue");
const NO_CHECKS: Text = Text("No checks", "Aucun check");
const ONE_CHECK: Text = Text("1 check", "1 check");
const CHECKS: Text = Text("{} checks", "{} checks");
const FAILED: Text = Text("{} failed", "{} en échec");
const QUEUED: Text = Text("Merge queue, position {}", "File de merge, position {}");
const LIMITED: Text = Text("GitHub rate limit · retry {}", "Limite GitHub · reprise {}");
const UNREACHABLE: Text = Text("GitHub unreachable · retry {}", "GitHub injoignable · reprise {}");
const HINT: Text = Text(
    "Boite reads the pull request on GitHub about once a minute and wakes the agent when a check fails, the checks pass, a review or comment lands, the branch conflicts or it leaves the merge queue unmerged",
    "Boite lit la PR sur GitHub environ une fois par minute et réveille l'agent quand un check échoue, que les checks passent, qu'une review ou un commentaire arrive, que la branche entre en conflit ou qu'elle sort de la file de merge sans être fusionnée",
);

pub(super) fn watches(rows: &mut Rows, view: &View, thread: ThreadId, watches: &[PullRequestWatch]) {
    if !watches.is_empty() && rows.part(view.set.words.say(WATCHES), &super::number(watches.len())) {
        watches.iter().for_each(|watch| one(rows, view, thread, watch));
    }
}

fn one(rows: &mut Rows, view: &View, thread_id: ThreadId, watch: &PullRequestWatch) {
    let (words, theme) = (view.set.words, view.set.theme);
    let failing = watch.seen.as_ref().is_some_and(|seen| seen.checks.failed > 0);
    let stop = Order::tell::<Unwatch>(WatchParams { thread_id, url: Some(watch.url.clone()) });
    let why = watch.paused.as_ref().map_or(words.say(HINT), |paused| &paused.message);
    rows.row(Row {
        mark: Some(Mark::Icon(if failing { icon::PULL_FAILING } else { icon::PULL_OPEN }, theme.pull_open)),
        title: format!("{} #{}", watch.repository, watch.number),
        under: said(words, watch),
        order: Some(Order::Visit(watch.url.clone())),
        tip: format!("{}\n{why}", watch.url),
        tools: vec![(icon::SQUARE, words.say(STOP_WATCH).into(), Act::Does(stop))],
        ..Row::default()
    });
}

/// How it stands. While GitHub does not answer, that and when Boite asks again: what was seen before may be over.
fn said(words: &Words, watch: &PullRequestWatch) -> String {
    if let Some(paused) = &watch.paused {
        let why = if paused.reason == PauseReason::RateLimit { LIMITED } else { UNREACHABLE };
        return words.fill(why, words.moment(paused.until));
    }
    let Some(seen) = &watch.seen else { return words.say(NOT_READ).into() };
    let checks = seen.checks;
    let mut said = vec![match checks.total {
        0 => words.say(NO_CHECKS).into(),
        1 => words.say(ONE_CHECK).into(),
        many => words.fill(CHECKS, many),
    }];
    if checks.running > 0 {
        said.push(format!("{} {}", checks.running, words.say(RUNNING)));
    }
    if checks.failed > 0 {
        said.push(words.fill(FAILED, checks.failed));
    }
    said.extend(seen.conflicting.then(|| words.fill(CONFLICT, &seen.base)));
    said.extend(seen.queue.map(|queue| words.fill(QUEUED, queue.position)));
    said.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, from_value, json};

    #[test]
    fn a_watch_says_what_was_seen_or_why_nothing_was() {
        let of = |seen: Value, paused: Value| {
            let watch = json!({
                "url": "https://example.org/pull/7", "repository": "site", "number": 7, "since": 0,
                "seen": seen, "paused": paused,
            });
            said(Words::of("en"), &from_value(watch).unwrap())
        };
        let seen = |total, running, failed, conflicting, queue: Value| {
            json!({
                "checkedAt": 0, "head": "abc", "base": "main", "conflicting": conflicting, "queue": queue,
                "checks": { "total": total, "running": running, "failed": failed },
            })
        };
        assert_eq!(of(Value::Null, Value::Null), "Not read yet");
        assert_eq!(of(seen(0, 0, 0, false, Value::Null), Value::Null), "No checks");
        assert_eq!(of(seen(1, 1, 0, false, Value::Null), Value::Null), "1 check · 1 running");
        assert_eq!(
            of(seen(9, 2, 1, true, json!({ "position": 3 })), Value::Null),
            "9 checks · 2 running · 1 failed · Conflicts with main · Merge queue, position 3"
        );
        let pause = |reason| json!({ "reason": reason, "until": 0, "message": "no" });
        assert!(of(seen(9, 0, 0, false, Value::Null), pause("rate-limit")).starts_with("GitHub rate limit · retry "));
        assert!(of(Value::Null, pause("unreachable")).starts_with("GitHub unreachable · retry "));
    }
}
