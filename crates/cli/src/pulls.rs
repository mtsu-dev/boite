//! `boite pr`: the pull requests of a conversation. Nothing here writes to GitHub.

use crate::{
    boite::{Boite, Said},
    report,
};
use anyhow::Result;
use api::pulls::{
    Link, LinkParams, Linked, LinkedPullRequest, LookParams, PauseReason, PullRequestWatch, ReadReview, Unlink,
    Unwatch, Watch, WatchParams,
};

pub async fn list(boite: Boite) -> Result<Said> {
    look(&boite, false).await
}

pub async fn refresh(boite: Boite) -> Result<Said> {
    look(&boite, true).await
}

async fn look(boite: &Boite, refresh: bool) -> Result<Said> {
    boite.no_more_than(0)?;
    shown(&boite.call::<Linked>(LookParams { thread_id: boite.thread()?, refresh }).await?)
}

pub async fn link(boite: Boite) -> Result<Said> {
    let mut said = shown(&boite.call::<Link>(named(&boite)?).await?)?;
    said.output.extend(report::waiting(&boite, boite.thread()?).await.map(|line| line + "\n"));
    Ok(said)
}

pub async fn unlink(boite: Boite) -> Result<Said> {
    shown(&boite.call::<Unlink>(named(&boite)?).await?)
}

fn named(boite: &Boite) -> Result<LinkParams> {
    boite.no_more_than(1)?;
    Ok(LinkParams { thread_id: boite.thread()?, url: boite.word(0, "a pull request URL")?.into() })
}

fn shown(links: &[LinkedPullRequest]) -> Result<Said> {
    let lines = links.iter().map(|link| {
        let LinkedPullRequest { state, number, title, head, base, url, error, .. } = link;
        let state = format!("{state:?}").to_uppercase();
        let error = error.as_ref().map(|error| format!(" [{error}]")).unwrap_or_default();
        format!("{state} #{number} {title} ({head} -> {base}) {url}{error}")
    });
    Said::new(lines, &links)
}

pub async fn watch(boite: Boite) -> Result<Said> {
    let watch = boite.call::<Watch>(chosen(&boite)?).await?;
    let first = format!("watching #{} {}: {}", watch.number, watch.url, status(&watch));
    Said::new([first, "Boite wakes this thread when it changes: end your turn, do not poll.".into()], &watch)
}

pub async fn unwatch(boite: Boite) -> Result<Said> {
    let left = boite.call::<Unwatch>(chosen(&boite)?).await?;
    if left.is_empty() {
        return Said::new(["no pull request watched".into()], &left);
    }
    let line = |watch: &PullRequestWatch| format!("still watching #{} {}: {}", watch.number, watch.url, status(watch));
    Said::new(left.iter().map(line), &left)
}

/// A pull request that may be left out.
fn chosen(boite: &Boite) -> Result<WatchParams> {
    boite.no_more_than(1)?;
    Ok(WatchParams { thread_id: boite.thread()?, url: boite.args.words.first().cloned() })
}

fn status(watch: &PullRequestWatch) -> String {
    let mut said = vec![];
    if let Some(seen) = &watch.seen {
        let (checks, base) = (seen.checks, &seen.base);
        said.push(match checks.total {
            0 => format!("head {}; no checks", seen.head),
            total => {
                format!("head {}; {total} checks, {} running, {} failed", seen.head, checks.running, checks.failed)
            }
        });
        said.extend(seen.base_failure.as_ref().map(|failure| {
            let (sha, how) = (failure.sha.get(..7).unwrap_or(&failure.sha), failure.conclusion.to_lowercase());
            format!("base {base} ({sha}): {} failed ({how}) {}", failure.name, failure.url).trim_end().into()
        }));
        said.extend(seen.conflicting.then(|| format!("conflicts with {base}")));
        said.extend(seen.behind.then(|| format!("behind {base}")));
        said.extend(seen.queue.map(|queue| format!("merge queue position {}", queue.position)));
    }
    said.extend(watch.paused.as_ref().map(|paused| {
        let limited = paused.reason == PauseReason::RateLimit;
        format!("paused until {} ({})", paused.until.iso(), if limited { "GitHub rate limit" } else { &paused.message })
    }));
    if said.is_empty() { "not read yet".into() } else { said.join("; ") }
}

pub async fn review(boite: Boite) -> Result<Said> {
    let review = boite.call::<ReadReview>(named(&boite)?).await?;
    let state = format!("{:?}", review.state).to_uppercase();
    let first = format!("{state} {} ({} -> {}) {}", review.title, review.head, review.base, review.url);
    let checks = review.checks.iter().map(|check| format!("check {} {} {}", check.state, check.name, check.url));
    let remarks = review.comments.iter().chain(&review.reviews).map(|remark| {
        let place = match (&remark.path, remark.line) {
            (Some(path), Some(line)) => format!(" on {path}:{line}"),
            (Some(path), None) => format!(" on {path}"),
            _ => String::new(),
        };
        let state = remark.state.as_ref().map(|state| format!(" {state}")).unwrap_or_default();
        format!("\n{}{place}{state} {} {}\n{}", remark.author, remark.at, remark.url, remark.body).trim_end().into()
    });
    let more = review.truncated.then(|| "\nThere is more on GitHub.".to_string());
    Said::new([first, review.body.clone()].into_iter().chain(checks).chain(remarks).chain(more), &review)
}
