//! The question an agent is asked once all that its conversation linked is merged or closed: is it done?
//!
//! A merge is proved by the commit its folder is at, so that nothing which is only there is taken for done. Whoever
//! merges may do so elsewhere, and long after the last turn: a conversation is looked at every minute for as long as
//! its agent still has all of it at hand.

use super::{Pulls, heads, links::look};
use crate::{
    App, agent,
    error::{Result, log},
    git::Git,
    goals, letters, mochis,
    store::{Db, Document, Tx},
    tasks, team, threads,
    timers::{self, Timer},
    turns, workflows,
};
use api::{
    ThreadId, Time,
    projects::Project,
    pulls::{LinkedPullRequest, PullState},
    threads::Thread,
    turns::{Operation, Turn, TurnStatus},
    worktrees::MergedIn,
};
use std::time::Duration;

/// Long enough for whoever merged to write something first.
const WAIT: Duration = Duration::from_secs(60);
/// How long an agent that says nothing of its cache is taken to have one after its last turn.
const RECENT: Duration = Duration::from_secs(60 * 60);
const RULE: &str = "Run `boite thread done` now, unless the user still needs something new from this thread (a result \
                    they have not seen, a failure, a decision to make, a build or change to try, something asked or \
                    offered they have not answered) or its task has a part left beyond these pull requests (another \
                    step they asked for, a parallel PR). Nothing else keeps it open: not a recap of what they already \
                    read, main's CI, cleanup or an optional idea. The thread goes to Done once this turn ends and the \
                    user has read your answer; the user can restore it.";

/// What is over, and in which words an agent is asked about it.
struct Over {
    urls: Vec<String>,
    summary: String,
}

impl Over {
    /// `#1 merged, #2 closed`, unless one is still open.
    fn of(proof: Option<&MergedIn>, links: &[LinkedPullRequest]) -> Option<Self> {
        let others = links.iter().filter(|link| proof.is_none_or(|proof| !link.url.eq_ignore_ascii_case(&proof.url)));
        let mut over = Self { urls: vec![], summary: String::new() };
        let ends = proof.map(|proof| (&proof.url, proof.number, "merged")).into_iter().map(Some);
        for end in ends.chain(others.map(|link| match link.state {
            PullState::Open => None,
            PullState::Merged => Some((&link.url, link.number, "merged")),
            PullState::Closed => Some((&link.url, link.number, "closed")),
        })) {
            let (url, number, how) = end?;
            let comma = if over.urls.is_empty() { "" } else { ", " };
            over.summary += &format!("{comma}#{number} {how}");
            over.urls.push(url.clone());
        }
        (!over.urls.is_empty()).then_some(over)
    }

    /// Whether an agent was not asked about all of it, on what a person did not bring back.
    fn is_new(&self, thread: &Thread, pulls: &Pulls) -> bool {
        let is_restored =
            pulls.restored.as_ref().is_some_and(|(cwd, branch)| *cwd == thread.cwd && *branch == thread.branch);
        !is_restored && !self.urls.iter().all(|url| pulls.asked.iter().any(|asked| asked.eq_ignore_ascii_case(url)))
    }
}

/// Whether a conversation is one to put away when its branch is merged.
fn is_wanted(db: &Db, thread: &Thread) -> Result<bool> {
    let has_own = !thread.archived && thread.parent_thread_id.is_none() && thread.branch.is_some();
    let Some(project) = thread.project_id.filter(|_| has_own && thread.agent_session_id.is_none()) else {
        return Ok(false);
    };
    let wants = |project: Project| {
        let is_away = project.archived == Some(true) || project.path == thread.cwd;
        !is_away && project.auto_archive_merged_pr != Some(false)
    };
    Ok(db.find::<Project>(project)?.is_some_and(wants))
}

/// Whether its agent ended well and still has all of it at hand.
fn is_ready(tx: &Tx, thread: &Thread) -> Result<bool> {
    let last = tx.rows::<Turn>("WHERE thread = ?1 ORDER BY queued DESC, rowid DESC LIMIT 1", [thread.id])?.pop();
    let ended = last.filter(|turn| turn.status == TurnStatus::Done).and_then(|turn| turn.finished_at);
    Ok(ended.is_some_and(|at| is_warm(thread, at, tx.now)))
}

/// An agent whose provider forgot the conversation would read all of it again for one line.
fn is_warm(thread: &Thread, ended: Time, now: Time) -> bool {
    let Some(cache) = &thread.prompt_cache else { return ended + RECENT > now };
    let is_its_own = cache.model == thread.model && cache.account_id == thread.account_id;
    is_its_own && cache.at + Duration::from_secs(cache.ttl_seconds.into()) > now
}

/// The other open conversations of a branch.
const OTHERS: &str = "SELECT count(*) FROM threads INDEXED BY threads_branch WHERE parent IS NULL AND NOT archived
    AND id != ?1 AND data ->> 'branch' = ?2 AND project = ?3";

/// Whether something goes on in it, or waits for a person.
fn goes_on(tx: &Tx, thread: &Thread) -> Result<bool> {
    let id = thread.id;
    Ok(thread.pinned
        || thread.retry.is_some()
        || thread.wake.is_some()
        || thread.agent_done_at.is_some()
        || thread.pending_move.is_some()
        || thread.open_questions > 0
        || agent::held(tx, thread)?.is_some()
        || team::has_work(tx, id)?
        || letters::waits(tx, id)?
        || goals::controls(&tasks::activity(tx, id)?).is_some()
        || workflows::is_at_work(tx, id)?
        || workflows::tells(tx, id)?
        || tx.app.terminals.has_any(id)
        || tx.one::<u32>(OTHERS, (id, &thread.branch, thread.project_id))? > Some(0))
}

/// Looks at it in a moment, if there may be something to ask.
pub fn consider(tx: &mut Tx, id: ThreadId) -> Result<()> {
    if is_wanted(tx, &tx.get::<Thread>(id)?)? {
        let at = tx.now + WAIT;
        timers::set(tx, &Timer::Settled(id), at)?;
    }
    Ok(())
}

/// What a turn that says how a watch ended also asks.
pub fn hint(tx: &mut Tx, thread: &Thread, pulls: &mut Pulls) -> Result<Option<String>> {
    let Some(over) = Over::of(None, &pulls.links).filter(|over| over.is_new(thread, pulls)) else { return Ok(None) };
    if !is_wanted(tx, thread)? {
        return Ok(None);
    }
    pulls.asked.extend(over.urls);
    Ok(Some(format!("Every pull request of this thread is now merged or closed. {RULE}")))
}

pub fn due(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(id)? else { return Ok(()) };
    if !is_wanted(tx, &thread)? || threads::is_busy(tx, id)? || !is_ready(tx, &thread)? {
        // The end of a turn has it looked at again.
        return Ok(());
    }
    let next = tx.now + WAIT;
    timers::set(tx, &Timer::Settled(id), next)?;
    if !goes_on(tx, &thread)? {
        tx.then(move |app| {
            host::task::spawn(async move {
                if let Err(error) = ask(app, &thread).await {
                    log!(Info, "whether {} is done: {}", thread.id, error.problem().message);
                }
            });
        });
    }
    Ok(())
}

async fn ask(app: &'static App, thread: &Thread) -> Result<()> {
    let id = thread.id;
    let project = app.read(|view| thread.project_id.map(|project| view.get::<Project>(project)).transpose())?;
    let Some(project) = project else { return Ok(()) };
    let links = look(app, id, false).await?;
    if links.iter().any(|link| link.state == PullState::Open) {
        return Ok(());
    }
    let proof = match tip(thread).await? {
        Some((tip, branch)) => heads::merged(app, Some(id), &project, branch.as_deref(), &tip).await,
        None => None,
    };
    // A merge that its folder does not prove leaves something behind. One that is closed proves nothing, ever.
    if proof.is_none() && links.iter().any(|link| link.state != PullState::Closed) {
        return Ok(());
    }
    let Some(over) = Over::of(proof.as_ref(), &links) else { return Ok(()) };
    app.write(|tx| {
        let Some(thread) = tx.find::<Thread>(id)? else { return Ok(()) };
        let mut pulls = Pulls::of(tx, id)?;
        // The turn that tells how a watch ended asks as well.
        let is_told = pulls.told.values().any(|told| told.over);
        if is_told || !over.is_new(&thread, &pulls) || !is_wanted(tx, &thread)? || goes_on(tx, &thread)? {
            return Ok(());
        }
        if mochis::holds(tx, id, mochis::Source::Pulls)? {
            return Ok(());
        }
        pulls.asked.extend(over.urls.iter().cloned());
        pulls.put(tx, id)?;
        let summary = &over.summary;
        let text = format!(
            "Boite: every pull request of this thread is now merged or closed ({summary}).\n{RULE}\nAnswer in one \
             short line: what remains when you keep it open, a few words otherwise."
        );
        turns::go_on(tx, id, Operation::PullRequest, text, &format!("Is this thread done? {summary}"))
    })
}

/// The commit a conversation is at, when all it has is in there, and the branch it is on: its agent may have made
/// another than the one it began with.
async fn tip(thread: &Thread) -> Result<Option<(String, Option<String>)>> {
    let said = Git::at(&thread.cwd).run(["status", "--porcelain=v2", "--branch", "--untracked-files=normal"]).await?;
    let (said, mut tip, mut branch) = (String::from_utf8_lossy(&said), None, None);
    for line in said.lines() {
        match line.strip_prefix("# ").map(|line| line.split_once(' ').unwrap_or_default()) {
            Some(("branch.oid", commit)) => tip = Some(commit.to_string()),
            Some(("branch.head", name)) => branch = Some(name.to_string()).filter(|name| name != "(detached)"),
            Some(_) => {}
            None => return Ok(None),
        }
    }
    Ok(tip.map(|tip| (tip, branch)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threads::blank;
    use api::{
        AccountId,
        accounts::{Account, AccountStatus},
        threads::{CacheSource, PromptCache},
    };

    #[test]
    fn an_agent_is_asked_while_it_has_the_conversation_at_hand() {
        let (now, account) = (Time(10_000_000), AccountId::new());
        let mut thread = blank(
            now,
            &Account {
                id: account,
                provider_id: "echo".into(),
                label: "Echo".into(),
                isolation_dir: None,
                status: AccountStatus::Ok,
                identity: None,
                created_at: now,
                login_revision: None,
            },
            "/".into(),
        );
        let ago = |seconds: u64| now - Duration::from_secs(seconds);
        assert_eq!([3599, 3601].map(|seconds| is_warm(&thread, ago(seconds), now)), [true, false]);

        let mut with = |seconds: u64, model: Option<&str>| {
            thread.prompt_cache = Some(PromptCache {
                at: ago(seconds),
                ttl_seconds: 300,
                max_seconds: None,
                source: CacheSource::Reported,
                read_tokens: 0,
                model: model.map(Into::into),
                account_id: account,
            });
            is_warm(&thread, ago(1), now)
        };
        assert_eq!([with(299, None), with(301, None), with(10, Some("another"))], [true, false, false]);
    }

    #[test]
    fn the_others_of_a_branch_are_counted_without_opening_a_conversation() {
        let db = Db::empty();
        let [own, other, away, child, elsewhere] = [(); 5].map(|()| ThreadId::new());
        for (id, project, archived, parent, branch) in [
            (own, "here", false, None, "one"),
            (other, "here", false, None, "one"),
            (away, "here", true, None, "one"),
            (child, "here", false, Some(own), "one"),
            (elsewhere, "there", false, None, "one"),
        ] {
            let row = serde_json::json!({
                "projectId": project, "archived": archived, "parentThreadId": parent, "branch": branch,
            });
            db.all("INSERT INTO threads (id, data) VALUES (?1, ?2)", (id, row.to_string()), |_| Ok(())).unwrap();
        }
        let count = |branch, project| db.one::<u32>(OTHERS, (own, branch, project)).unwrap().unwrap();
        assert_eq!([count("one", "here"), count("two", "here"), count("one", "there")], [1, 0, 1]);
        assert!(!db.opens(OTHERS, "threads"), "{}", db.plan(OTHERS));
    }
}
