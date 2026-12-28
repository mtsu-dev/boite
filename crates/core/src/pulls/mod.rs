//! The pull requests a conversation is about: those its agent linked, and the one of its branch.
//!
//! [`github`] reads them, and one reading serves whoever asks at about the same time. What a reading taught is in the
//! document of the conversation, with what its [watches](watch) told its agent.

pub mod address;
mod former;
mod github;
mod heads;
mod links;
mod news;
mod patches;
mod reading;
mod remarks;
mod settled;
mod silence;
mod told;
mod watch;

pub use former::{Asked, Former};
pub use github::{Merge, merge};
pub use heads::{Head, merged, open_heads, repository_of};
pub use settled::due as settled;
pub use watch::{back, due};

use crate::{
    App,
    error::{Result, refuse},
    git::Git,
    router::{Ctx, Routes},
    shared::Shared,
    store::{Db, Document, Tx},
    words,
};
use address::{Address, Repository};
use api::{
    ProjectId, ThreadId,
    projects::Project,
    pulls::{
        Badge, Badged, Check, Comment, FilesParams, Link, LinkParams, Linked, LinkedPullRequest, LookParams, PullFiles,
        PullState, ReadFiles, ReadReview, Review, Unlink, Unwatch, Watch,
    },
    threads::Thread,
};
use github::{Answer, Page, Pull};
use links::{look, ordered};
use reading::Reading;
use remarks::{Remark, RemarkKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};
use told::Told;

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
    files: Shared<(String, u32), Answer<Vec<Value>>>,
    limit: silence::Limit,
}

/// What a conversation knows of its pull requests.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Pulls {
    links: Vec<LinkedPullRequest>,
    /// What the agent was told of those it watches, by address.
    told: BTreeMap<String, Told>,
    /// Those it was asked about once all were merged or closed.
    asked: Vec<String>,
    /// The folder and the branch it had when a person brought it back: they want to go on with that.
    restored: Option<(String, Option<String>)>,
}

impl Document for Pulls {
    const NAME: &'static str = "pulls";
    type Id = ThreadId;
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Badged, _>(badge);
    routes.call::<Linked, _>(|ctx, LookParams { thread_id, refresh }| look(ctx.app, thread_id, refresh));
    routes.call::<Link, _>(|ctx, LinkParams { thread_id, url }| async move {
        links::link(ctx, thread_id, &Address::given(&url)?).await?;
        ctx.app.read(|view| Ok(ordered(Pulls::of(view, thread_id)?.links)))
    });
    routes.write::<Unlink>(links::unlink);
    routes.call::<ReadReview, _>(review);
    routes.call::<ReadFiles, _>(files);
    routes.call::<Watch, _>(watch::watch);
    routes.write::<Unwatch>(watch::unwatch);
}

/// Takes over the links of a conversation of the core before this one, those of them that its agent watches from here,
/// and what it was `asked` about.
pub fn take_over(
    tx: &mut Tx,
    id: ThreadId,
    links: Vec<LinkedPullRequest>,
    watches: Vec<Former>,
    asked: Asked,
) -> Result<()> {
    let (watches, told): (Vec<_>, _) = watches.into_iter().map(Former::split).unzip();
    let (asked, restored) = asked.split();
    Pulls { links, told, asked, restored }.put(tx, id)?;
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
    Ok(last(Pulls::of(db, thread)?.links))
}

fn last(mut links: Vec<LinkedPullRequest>) -> Option<LinkedPullRequest> {
    let open = links.iter().rposition(|link| link.state == PullState::Open);
    open.map(|at| links.swap_remove(at)).or_else(|| links.pop())
}

impl Pulls {
    fn find(&self, address: &Address) -> Option<&LinkedPullRequest> {
        self.links.iter().find(|link| link.url.eq_ignore_ascii_case(&address.url()))
    }
}

/// What the row of a conversation shows: the last link that is open, the open one of its branch, or what is over.
async fn badge(ctx: Ctx, LookParams { thread_id, refresh }: LookParams) -> Result<Option<Badge>> {
    let mut shown = last(look(ctx.app, thread_id, refresh).await?);
    if let Some(error) = shown.as_ref().and_then(|link| link.error.as_ref()).filter(|_| refresh) {
        refuse!("{error}");
    }
    let is_open = |link: &LinkedPullRequest| link.state == PullState::Open;
    if !shown.as_ref().is_some_and(is_open) {
        let found = match of_branch(ctx.app, thread_id, refresh).await {
            // Nobody asked: a machine without `gh` has no pull requests to show.
            Err(_) if !refresh => None,
            found => found?,
        };
        shown = if found.as_ref().is_some_and(is_open) { found } else { shown.or(found) };
    }
    Ok(shown.map(|LinkedPullRequest { number, url, state, .. }| Badge { number, url, state }))
}

async fn page(app: &'static App, repository: &Repository) -> Answer<Page> {
    let read = async { Ok(github::page(repository).await) };
    app.pulls.pages.keep(repository.clone(), FRESH, read).await.expect("a failure is an answer too")
}

/// A conversation is at rest: whatever waited for that is said.
pub fn rested(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    told::tell(tx, thread)?;
    settled::consider(tx, thread)
}

/// A person stopped a conversation, or put it away: nobody goes on for what it watched. Whether it watched anything.
pub fn stop(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    let children = "SELECT id FROM threads WHERE parent = ?1 AND watching > 0";
    for child in tx.all(children, [thread], |row| row.get::<_, ThreadId>(0))? {
        watch::end(tx, child, |_| true)?;
    }
    watch::end(tx, thread, |_| true)
}

/// A person brought a conversation back: they are not asked whether it is done with what it has.
pub fn restored(tx: &mut Tx, thread: &Thread) -> Result<()> {
    let mut pulls = Pulls::of(tx, thread.id)?;
    pulls.restored = Some((thread.cwd.clone(), thread.branch.clone()));
    pulls.put(tx, thread.id)
}

/// The pull request of the branch a conversation has for itself.
async fn of_branch(app: &'static App, thread: ThreadId, refresh: bool) -> Result<Option<LinkedPullRequest>> {
    let Thread { branch: Some(branch), project_id: Some(project), cwd, .. } = app.read(|view| view.get(thread))? else {
        return Ok(None);
    };
    // Its agent may have changed branch, and its folder may be gone.
    let now = Git::at(cwd).ask(["symbolic-ref", "--quiet", "--short", "HEAD"]).await;
    let branch = now.ok().flatten().unwrap_or(branch);
    let Some(repository) = repository(app, project).await? else {
        return Ok(None);
    };
    if refresh {
        return Ok(best(github::of_branch(&repository, &branch).await?, &branch));
    }
    let Page { pulls, whole } = page(app, &repository).await?;
    let recent = best(pulls.iter().cloned(), &branch);
    if whole || recent.as_ref().is_some_and(|pull| pull.state == PullState::Open) {
        return Ok(recent);
    }
    let read = async { Ok(github::of_branch(&repository, &branch).await) };
    let older = app.pulls.branches.keep((repository.clone(), branch.clone()), QUIET, read).await??;
    // What moved since is on the page, and one that is still open may be older than it.
    let older = older.into_iter().filter(|old| pulls.iter().all(|pull| pull.link.number != old.link.number));
    Ok(best(pulls.iter().cloned().chain(older), &branch))
}

/// The open one, or the last.
fn best(pulls: impl IntoIterator<Item = Pull>, branch: &str) -> Option<LinkedPullRequest> {
    let own = pulls.into_iter().filter(|pull| !pull.foreign && pull.link.head == branch).map(|pull| pull.link);
    own.max_by_key(|link| (link.state == PullState::Open, link.number))
}

/// The same as it was found a moment ago.
pub async fn repository(app: &'static App, project: ProjectId) -> Result<Option<Repository>> {
    app.pulls.remotes.keep(project, REMOTE, remote(app, project)).await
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
    patches::read(ctx.app, &linked(ctx.app, thread_id, &url)?, page, path.as_deref()).await
}

async fn review(ctx: Ctx, LinkParams { thread_id, url }: LinkParams) -> Result<Review> {
    let address = linked(ctx.app, thread_id, &url)?;
    let read = async { Ok(github::review(&address).await) };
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
