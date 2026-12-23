//! The pull requests a conversation is about: those its agent linked, and the one of its branch.
//!
//! [`github`] reads them, and one reading serves whoever asks at about the same time. What a reading taught is in the
//! document of the conversation, with what its [watches](watch) told its agent.

pub mod address;
mod former;
mod github;
mod news;
mod patches;
mod remarks;
mod settled;
mod watch;

pub use former::Former;
pub use settled::due as settled;
pub use watch::{back, due};

use crate::{
    App,
    error::{Result, refuse},
    git::Git,
    mochis,
    router::{Ctx, Routes},
    shared::Shared,
    store::{Db, Document, Tx},
    words,
};
use address::{Address, Repository};
use api::{
    ProjectId, ThreadId, Time,
    projects::Project,
    pulls::{
        Badge, Badged, Check, Comment, FilesParams, Link, LinkParams, Linked, LinkedPullRequest, LinksChanged,
        LookParams, PullFiles, PullState, ReadFiles, ReadReview, Review, Unlink, Unwatch, Watch,
    },
    threads::Thread,
};
use futures_util::future::join_all;
use github::{Answer, Page, Pull};
use news::Reading;
use remarks::{Remark, RemarkKind};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

const LINKS: usize = 20;
/// How long a reading stands: for a link, for a review, for a branch that nothing recent names, for a remote.
const FRESH: Duration = Duration::from_secs(15);
const REVIEWED: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(10 * 60);
const REMOTE: Duration = Duration::from_secs(5 * 60);
/// Characters of a description and of a comment, and how many comments a review has.
const BODY: usize = 40_000;
const SAID: usize = 12_000;
const COMMENTS: usize = 150;

/// What was read, for as long as it stands. A failure stands too, or everybody would wait for the next one.
#[derive(Default)]
pub struct Kept {
    pages: Shared<Repository, Answer<Page>>,
    branches: Shared<(Repository, String), Answer<Vec<Pull>>>,
    remotes: Shared<ProjectId, Option<Repository>>,
    reviews: Shared<String, Answer<Reading>>,
}

/// What a conversation knows of its pull requests.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Pulls {
    links: Vec<LinkedPullRequest>,
    /// What the agent was told of those it watches, by address.
    told: BTreeMap<String, watch::Told>,
    /// Those it was asked about once all were merged or closed.
    asked: Vec<String>,
}

impl Document for Pulls {
    const NAME: &'static str = "pulls";
    type Id = ThreadId;
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Badged, _>(badge);
    routes.call::<Linked, _>(|ctx, LookParams { thread_id, refresh }| look(ctx.app, thread_id, refresh));
    routes.call::<Link, _>(|ctx, LinkParams { thread_id, url }| async move {
        link(ctx, thread_id, &Address::given(&url)?).await?;
        ctx.app.read(|view| Ok(ordered(Pulls::of(view, thread_id)?.links)))
    });
    routes.write::<Unlink>(unlink);
    routes.call::<ReadReview, _>(review);
    routes.call::<ReadFiles, _>(files);
    routes.call::<Watch, _>(watch::watch);
    routes.write::<Unwatch>(watch::unwatch);
}

/// Takes over the links of a conversation that was held elsewhere, and those of them that its agent watches from here. If
/// they need that agent, it was asked there.
pub fn take_over(tx: &mut Tx, id: ThreadId, links: Vec<LinkedPullRequest>, watches: Vec<Former>) -> Result<()> {
    let (watches, told): (Vec<_>, _) = watches.into_iter().map(Former::split).unzip();
    let mut pulls = Pulls { links, told, asked: vec![] };
    pulls.asked = pulls.urls();
    pulls.put(tx, id)?;
    if !watches.is_empty() {
        tx.edit(id, |thread: &mut Thread| thread.pull_request_watches = watches)?;
    }
    Ok(())
}

pub fn links(db: &Db, thread: ThreadId) -> Result<Vec<LinkedPullRequest>> {
    Ok(Pulls::of(db, thread)?.links)
}

/// The one a conversation is known by: the last that is open, or the last.
pub fn shown(db: &Db, thread: ThreadId) -> Result<Option<LinkedPullRequest>> {
    let mut links = Pulls::of(db, thread)?.links;
    let open = links.iter().rposition(|link| link.state == PullState::Open);
    Ok(open.map(|at| links.swap_remove(at)).or_else(|| links.pop()))
}

impl Pulls {
    fn find(&self, address: &Address) -> Option<&LinkedPullRequest> {
        self.links.iter().find(|link| link.url.eq_ignore_ascii_case(&address.url()))
    }

    fn urls(&self) -> Vec<String> {
        self.links.iter().map(|link| link.url.clone()).collect()
    }
}

/// What the row of a conversation shows: the last link that is open, or else the pull request of its branch.
async fn badge(ctx: Ctx, LookParams { thread_id, refresh }: LookParams) -> Result<Option<Badge>> {
    let mut links = look(ctx.app, thread_id, refresh).await?;
    let mut shown = links.iter().rposition(|link| link.state == PullState::Open).map(|at| links.swap_remove(at));
    if shown.is_none() {
        shown = match of_branch(ctx.app, thread_id, refresh).await {
            // Nobody asked: a machine without `gh` has no pull requests to show.
            Err(_) if !refresh => None,
            found => found?,
        };
    }
    let shown = shown.or_else(|| links.pop());
    Ok(shown.map(|LinkedPullRequest { number, url, state, .. }| Badge { number, url, state }))
}

/// The links of a conversation, read again if they are old.
async fn look(app: &'static App, thread: ThreadId, refresh: bool) -> Result<Vec<LinkedPullRequest>> {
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
    github::one(&address).await
}

async fn page(app: &'static App, repository: &Repository) -> Answer<Page> {
    let read = async { Ok(github::page(repository).await) };
    app.pulls.pages.keep(repository.clone(), FRESH, read).await.expect("a failure is an answer too")
}

/// Takes what a reading that began at `at` says of a link, unless a later one spoke first.
fn learn(tx: &mut Tx, thread: ThreadId, url: &str, at: Time, found: Answer<LinkedPullRequest>) -> Result<()> {
    let mut pulls = Pulls::of(tx, thread)?;
    // One that somebody else asked for a moment ago is older than this question.
    let at = found.as_ref().map_or(at, |found| found.checked_at);
    let Some(link) = pulls.links.iter_mut().find(|link| link.url == url && link.checked_at <= at) else {
        return Ok(());
    };
    let before = LinkedPullRequest { checked_at: at, ..link.clone() };
    let known = before.clone();
    *link = match found {
        Err(silence) => LinkedPullRequest { error: Some(silence.message), ..known },
        Ok(found) => LinkedPullRequest {
            url: known.url,
            repository: known.repository,
            state: if known.state == PullState::Merged { known.state } else { found.state },
            checked_at: at,
            ..found
        },
    };
    let changed = *link != before;
    pulls.put(tx, thread)?;
    if changed {
        tx.emit(&LinksChanged { thread_id: thread, pull_requests: ordered(pulls.links) });
        settled::consider(tx, thread)?;
        mochis::pull_moved(tx, thread)?;
    }
    Ok(())
}

/// A conversation is at rest: whatever waited for that is said.
pub fn rested(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    watch::tell(tx, thread)?;
    settled::consider(tx, thread)
}

/// A person stopped a conversation, or put it away. Whether it watched anything.
pub fn stop(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    watch::leave(tx, thread, |_| true)
}

/// The conversation, if it can have a pull request.
fn active(db: &Db, thread: ThreadId) -> Result<Thread> {
    let thread = db.get::<Thread>(thread)?;
    if thread.archived {
        refuse!("a pull request needs an active conversation");
    }
    Ok(thread)
}

async fn link(ctx: Ctx, thread: ThreadId, address: &Address) -> Result<LinkedPullRequest> {
    let known = |db: &Db| {
        active(db, thread)?;
        let pulls = Pulls::of(db, thread)?;
        if pulls.links.len() >= LINKS && pulls.find(address).is_none() {
            refuse!("a conversation can link at most {LINKS} pull requests");
        }
        Ok(pulls)
    };
    ctx.app.read(|view| known(view).map(drop))?;
    let found = github::one(address).await?;
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let mut pulls = known(tx)?;
        if let Some(link) = pulls.find(address) {
            let (url, at) = (link.url.clone(), found.checked_at);
            return learn(tx, thread, &url, at, Ok(found.clone())).map(|()| LinkedPullRequest { url, ..found });
        }
        pulls.links.push(found.clone());
        pulls.put(tx, thread)?;
        tx.emit(&LinksChanged { thread_id: thread, pull_requests: ordered(pulls.links) });
        mochis::pull_moved(tx, thread)?;
        Ok(found)
    })
}

fn unlink(tx: &mut Tx, LinkParams { thread_id, url }: LinkParams) -> Result<Vec<LinkedPullRequest>> {
    let address = Address::given(&url)?;
    let mut pulls = Pulls::of(tx, thread_id)?;
    if let Some(url) = pulls.find(&address).map(|link| link.url.clone()) {
        watch::leave(tx, thread_id, |watched| watched == url)?;
        pulls.told.remove(&url);
        pulls.links.retain(|link| link.url != url);
        pulls.put(tx, thread_id)?;
        tx.emit(&LinksChanged { thread_id, pull_requests: ordered(pulls.links.clone()) });
    }
    Ok(ordered(pulls.links))
}

/// One that is made on the branch of another comes after it.
fn ordered(mut links: Vec<LinkedPullRequest>) -> Vec<LinkedPullRequest> {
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

/// The pull request of the branch a conversation has for itself.
async fn of_branch(app: &'static App, thread: ThreadId, refresh: bool) -> Result<Option<LinkedPullRequest>> {
    let Thread { branch: Some(branch), project_id: Some(project), cwd, .. } = app.read(|view| view.get(thread))? else {
        return Ok(None);
    };
    // Its agent may have changed branch, and its folder may be gone.
    let now = Git::at(cwd).ask(["symbolic-ref", "--quiet", "--short", "HEAD"]).await;
    let branch = now.ok().flatten().unwrap_or(branch);
    let Some(repository) = app.pulls.remotes.keep(project, REMOTE, remote(app, project)).await? else {
        return Ok(None);
    };
    if refresh {
        return Ok(best(github::of_branch(&repository, &branch).await?, &branch));
    }
    let Page { pulls, whole } = page(app, &repository).await?;
    let recent = best(pulls, &branch);
    if whole || recent.as_ref().is_some_and(|pull| pull.state == PullState::Open) {
        return Ok(recent);
    }
    let read = async { Ok(github::of_branch(&repository, &branch).await) };
    let older = app.pulls.branches.keep((repository.clone(), branch.clone()), QUIET, read).await??;
    // What moved since is on the page.
    Ok(recent.or_else(|| best(older, &branch)))
}

/// The open one, or the last.
fn best(pulls: Vec<Pull>, branch: &str) -> Option<LinkedPullRequest> {
    let own = pulls.into_iter().filter(|pull| !pull.foreign && pull.link.head == branch).map(|pull| pull.link);
    own.max_by_key(|link| (link.state == PullState::Open, link.number))
}

/// Where the project is on GitHub.
async fn remote(app: &'static App, project: ProjectId) -> Result<Option<Repository>> {
    let Project { path, .. } = app.read(|view| view.get(project))?;
    let said = Git::at(path).run(["remote", "-v"]).await?;
    let (said, host) = (String::from_utf8_lossy(&said), address::host());
    let found = said.lines().filter_map(|line| {
        let (name, url) = line.strip_suffix(" (fetch)")?.split_once('\t')?;
        Some((name != "origin", Repository::of_remote(url)?))
    });
    Ok(found.filter(|(_, found)| found.host == host).min_by_key(|(other, _)| *other).map(|(_, found)| found))
}

/// Only what the agent linked is read for a client: an address alone opens nothing.
fn linked(app: &'static App, thread: ThreadId, url: &str) -> Result<Address> {
    let address = Address::given(url)?;
    if app.read(|view| Pulls::of(view, thread))?.find(&address).is_none() {
        refuse!("link this pull request to the conversation before reading its review");
    }
    Ok(address)
}

async fn files(ctx: Ctx, FilesParams { thread_id, url, page, path }: FilesParams) -> Result<PullFiles> {
    patches::read(&linked(ctx.app, thread_id, &url)?, page, path.as_deref()).await
}

async fn review(ctx: Ctx, LinkParams { thread_id, url }: LinkParams) -> Result<Review> {
    let address = linked(ctx.app, thread_id, &url)?;
    let read = async { Ok(github::read(&address, true).await) };
    let Reading { link, body, runs, remarks, more, .. } =
        ctx.app.pulls.reviews.keep(address.url(), REVIEWED, read).await??;
    let mut truncated = more || body.chars().count() > BODY;
    let comment = |remark: Remark| Comment {
        body: words::start(&remark.body, SAID),
        author: remark.author,
        url: remark.url,
        at: remark.at,
        path: remark.path,
        line: remark.line,
        state: remark.state,
    };
    let remarks = remarks.unwrap_or_default();
    truncated |= remarks.iter().any(|remark| remark.body.chars().count() > SAID);
    let (reviews, mut comments): (Vec<_>, Vec<_>) =
        remarks.into_iter().partition(|remark| remark.kind == RemarkKind::Review);
    if let Some(extra) = comments.len().checked_sub(COMMENTS + 1) {
        comments.drain(..=extra);
        truncated = true;
    }
    let checks = runs.into_iter().map(|run| Check { name: run.name, state: run.conclusion, url: run.url });
    Ok(Review {
        url: link.url,
        title: link.title,
        body: words::start(&body, BODY),
        state: link.state,
        head: link.head,
        base: link.base,
        checked_at: link.checked_at,
        checks: checks.collect(),
        comments: comments.into_iter().map(comment).collect(),
        reviews: reviews.into_iter().map(comment).collect(),
        truncated,
    })
}
