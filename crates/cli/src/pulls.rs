//! `boite pr`: the pull requests of a conversation. Nothing here writes to GitHub.

use crate::commands::{Boite, Said};
use anyhow::{Result, bail};
use api::{
    Time,
    pulls::{
        Link, LinkParams, Linked, LinkedPullRequest, LookParams, PauseReason, PullRequestWatch, ReadReview, Unlink,
        Unwatch, Watch, WatchParams,
    },
};

pub async fn list(boite: Boite) -> Result<Said> {
    let refresh = match boite.args.words.first().map(String::as_str) {
        None | Some("list") => false,
        Some("refresh") => true,
        Some(action) => bail!("pr: unknown action {action}"),
    };
    boite.no_more_than(1)?;
    let links = boite.call::<Linked>(LookParams { thread_id: boite.thread()?, refresh }).await?;
    shown(&links)
}

pub async fn link(boite: Boite) -> Result<Said> {
    shown(&boite.call::<Link>(named(&boite)?).await?)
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
        format!("paused until {} ({})", iso(paused.until), if limited { "GitHub rate limit" } else { &paused.message })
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

/// `2026-12-22T10:00:00Z`.
fn iso(at: Time) -> String {
    let (days, seconds) = (at.0.div_euclid(86_400_000), at.0.rem_euclid(86_400_000) / 1000);
    // Years begin in March here, which puts the odd day last.
    let days = days + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let march = (5 * day + 2) / 153;
    let (month, day) = (if march < 10 { march + 3 } else { march - 9 }, day - (153 * march + 2) / 5 + 1);
    let year = era * 400 + year + i64::from(month < 3);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    format!("{year}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_written_as_everywhere() {
        assert_eq!(iso(Time(0)), "1970-01-01T00:00:00Z");
        assert_eq!(iso(Time(951_782_400_000)), "2000-02-29T00:00:00Z");
        assert_eq!(iso(Time(1_798_761_599_999)), "2026-12-31T23:59:59Z");
    }
}
