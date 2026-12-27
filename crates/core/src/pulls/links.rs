//! What a conversation linked: the pull requests that its agent, or a person, named as its own.

use super::{FRESH, Pulls, address::Address, github, github::Answer, page, settled, watch};
use crate::{
    App,
    error::{Result, refuse},
    incidents, mochis, policy,
    router::Ctx,
    store::{Db, Document, Tx},
};
use api::{
    ThreadId, Time,
    policy::Rule,
    pulls::{LinkParams, LinkedPullRequest, LinksChanged, PullState},
    threads::Thread,
};
use futures_util::future::join_all;

/// The oldest that is over makes room for one more.
const LINKS: usize = 20;

/// The links of a conversation, read again if they are old.
pub async fn look(app: &'static App, thread: ThreadId, refresh: bool) -> Result<Vec<LinkedPullRequest>> {
    let now = Time::now();
    let links = app.read(|view| {
        view.get::<Thread>(thread)?;
        Ok(Pulls::of(view, thread)?.links)
    })?;
    // One that is merged stays so.
    let moves = |link: &LinkedPullRequest| link.state != PullState::Merged || link.error.is_some();
    let old = links.iter().filter(|link| refresh || moves(link) && now >= link.checked_at + FRESH);
    let found = join_all(old.map(async |link| (&link.url, latest(app, &link.url, refresh).await))).await;
    if found.is_empty() {
        return Ok(ordered(links));
    }
    app.write(|tx| {
        for (url, found) in found {
            learn(tx, thread, url, now, found)?;
        }
        Ok(ordered(Pulls::of(tx, thread)?.links))
    })
}

async fn latest(app: &'static App, url: &str, refresh: bool) -> Answer<LinkedPullRequest> {
    let address = Address::of(url).expect("only an address is ever linked");
    if !refresh {
        let page = page(app, &address.repository).await?;
        if let Some(pull) = page.pulls.into_iter().find(|pull| pull.link.number == address.number) {
            return Ok(pull.link);
        }
    }
    github::one(&address).await.map(|pull| pull.link)
}

/// Takes what a reading that began at `at` says of a link, unless a later one spoke first. A merge is never taken back,
/// whenever it was read.
pub fn learn(tx: &mut Tx, thread: ThreadId, url: &str, at: Time, found: Answer<LinkedPullRequest>) -> Result<()> {
    let mut pulls = Pulls::of(tx, thread)?;
    // One that somebody else asked for a moment ago is older than this question.
    let at = found.as_ref().map_or(at, |found| found.checked_at);
    let is_merge = found.as_ref().is_ok_and(|found| found.state == PullState::Merged);
    let Some(link) = pulls.links.iter_mut().find(|link| link.url == url && (is_merge || link.checked_at <= at)) else {
        return Ok(());
    };
    let before = LinkedPullRequest { checked_at: at.max(link.checked_at), ..link.clone() };
    let known = before.clone();
    *link = match found {
        Err(silence) => LinkedPullRequest { error: Some(silence.message), ..known },
        Ok(found) => LinkedPullRequest {
            url: known.url,
            repository: known.repository,
            state: if known.state == PullState::Merged { known.state } else { found.state },
            checked_at: known.checked_at,
            ..found
        },
    };
    let changed = *link != before;
    pulls.put(tx, thread)?;
    if changed {
        tx.emit(&LinksChanged { thread_id: thread, pull_requests: ordered(pulls.links) });
        settled::consider(tx, thread)?;
        mochis::pull_moved(tx, thread)?;
        if is_merge {
            incidents::merged(tx, url)?;
        }
    }
    Ok(())
}

/// Links a pull request, once GitHub shows it. One that is known is not read again.
pub async fn link(ctx: Ctx, thread: ThreadId, address: &Address) -> Result<LinkedPullRequest> {
    policy::check(Rule::PullRequests)?;
    let known = |db: &Db, refusal: &str| {
        if db.get::<Thread>(thread)?.archived {
            refuse!("{refusal}");
        }
        let mut pulls = Pulls::of(db, thread)?;
        let link = pulls.find(address).cloned();
        if link.is_none() && pulls.links.len() >= LINKS {
            let Some(over) = pulls.links.iter().position(|link| link.state != PullState::Open) else {
                refuse!(
                    { "says": "pulls-full", "links": LINKS },
                    "a conversation can link at most {LINKS} open pull requests"
                );
            };
            pulls.links.remove(over);
        }
        Ok((pulls, link))
    };
    if let (_, Some(link)) = ctx.app.read(|view| known(view, "linkPullRequest needs an active conversation"))? {
        return Ok(link);
    }
    let found = github::one(address).await?.link;
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let (mut pulls, link) = known(tx, "the conversation was archived during the lookup")?;
        if let Some(link) = link {
            return Ok(link);
        }
        pulls.links.push(found.clone());
        pulls.put(tx, thread)?;
        tx.emit(&LinksChanged { thread_id: thread, pull_requests: ordered(pulls.links) });
        settled::consider(tx, thread)?;
        mochis::pull_moved(tx, thread)?;
        Ok(found)
    })
}

pub fn unlink(tx: &mut Tx, LinkParams { thread_id, url }: LinkParams) -> Result<Vec<LinkedPullRequest>> {
    let address = Address::given(&url)?;
    let known = Pulls::of(tx, thread_id)?;
    let Some(url) = known.find(&address).map(|link| link.url.clone()) else { return Ok(ordered(known.links)) };
    watch::leave(tx, thread_id, |watched| watched == url)?;
    let mut pulls = Pulls::of(tx, thread_id)?;
    pulls.links.retain(|link| link.url != url);
    pulls.put(tx, thread_id)?;
    let links = ordered(pulls.links);
    tx.emit(&LinksChanged { thread_id, pull_requests: links.clone() });
    settled::consider(tx, thread_id)?;
    Ok(links)
}

/// One that is made on the branch of another comes after it.
pub fn ordered(mut links: Vec<LinkedPullRequest>) -> Vec<LinkedPullRequest> {
    let mut done: Vec<LinkedPullRequest> = vec![];
    while !links.is_empty() {
        let waits = |link: &LinkedPullRequest| {
            let is_under = |other: &&LinkedPullRequest| {
                let host = |url: &str| url.split('/').nth(2).map(str::to_string);
                other.head == link.base
                    && other.head_repository.eq_ignore_ascii_case(&link.repository)
                    && host(&other.url) == host(&link.url)
                    && other.url != link.url
            };
            links.iter().filter(is_under).count() == 1 && !done.iter().any(|other| is_under(&other))
        };
        let next = links.iter().position(|link| !waits(link)).unwrap_or(0);
        done.push(links.remove(next));
    }
    done
}
