//! What the old journal keeps beside a conversation: what was being written in it, what it goes on with by itself, its
//! team, and the workflows and councils it ran.

use super::{Old, is_due, mark};
use crate::{
    attachments, council, drafts,
    error::{Error, Result},
    goals, letters,
    mochis::{self, Former},
    moves, panel_apps, pulls,
    store::Tx,
    team::{self, far::former},
    workflows,
};
use api::{
    ThreadId,
    activity::Activity,
    composer::Record,
    council::{Council, Post},
    letters::Letter,
    messages::Attachment,
    moves::Notice,
    pulls::LinkedPullRequest,
    team::Config,
    threads::Thread,
    workflows::Run,
};
use std::fmt::Display;

/// Why something is over, or waits: the old Boite may still be at it.
const LEFT: &str = "This was under way in the Boite before this one, which may have gone on with it.";

/// What a child was asked, for which step or council, and what its worktree had that was new.
const GIVEN: &str = "
    SELECT json_object('task', task, 'profile_id', profile_id,
      'step', json((SELECT json_object('run', run_id, 'key', step_key) FROM workflow_steps
        WHERE workflow_steps.thread_id = delegated_agents.thread_id)),
      'left', json((SELECT json_object('commits', coalesce(value ->> 'commits', 0),
          'dirty', json(iif(value ->> 'dirty', 'true', 'false')), 'error', value ->> 'error')
        FROM settings WHERE key = 'delegation-worktree:' || thread_id)))
    FROM delegated_agents WHERE thread_id = ?1
    UNION ALL SELECT json_object('task', '', 'profile_id', '', 'step', json_object('run', run_id, 'key', step_key))
    FROM workflow_steps WHERE thread_id = ?1 AND thread_id NOT IN (SELECT thread_id FROM delegated_agents)
    UNION ALL SELECT json_object('task', data ->> 'request', 'profile_id', '', 'council', debate_id)
    FROM debate_children JOIN debates ON id = debate_id WHERE thread_id = ?1";

const AWAY: &str = "
    SELECT each.value FROM settings, json_each(settings.value) AS each WHERE settings.key = 'remote-delegates:' || ?1";

/// Nobody can say whether an uncertain letter was read, so it is not read again. One that was still on its way may yet
/// arrive over there.
const LETTERS: &str = "
    SELECT json_set(data, '$.error', iif(status IN ('queued', 'received'), ?2, data ->> 'error'),
      '$.status', CASE status WHEN 'uncertain' THEN 'delivered' WHEN 'queued' THEN 'expired'
        WHEN 'received' THEN 'expired' ELSE status END)
    FROM delegation_messages WHERE root_id = ?1 ORDER BY created_at, rowid";

const RUNS: &str = "SELECT data FROM workflow_runs WHERE root_id = ?1 ORDER BY rowid";

const COUNCILS: &str = "SELECT data FROM debates WHERE parent_thread_id = ?1 ORDER BY created_at, rowid";

/// What was said in their salons.
const POSTS: &str = "
    SELECT json_object('id', debate_posts.id, 'councilId', debate_id, 'seq', seq, 'round', round, 'author', author,
      'text', text, 'to', to_id, 'inReplyTo', in_reply_to, 'createdAt', debate_posts.created_at)
    FROM debate_posts JOIN debates ON debates.id = debate_id WHERE parent_thread_id = ?1 ORDER BY debate_id, seq";

pub struct Beside {
    mochi: Option<Former>,
    moved: Option<moves::Former>,
    move_note: Option<Notice>,
    links: Vec<LinkedPullRequest>,
    activity: Option<Activity>,
    config: Option<Config>,
    given: Option<team::Given>,
    /// Its children on other machines, and its parent if that is on one.
    away: Vec<former::Child>,
    parent: Option<former::Parent>,
    letters: Vec<Letter>,
    runs: Vec<Run>,
    councils: Vec<Council>,
    posts: Vec<Post>,
    apps: Vec<panel_apps::Former>,
}

impl Old {
    pub(super) fn what_is_beside(&self, thread: &Thread) -> Result<Beside> {
        let id = thread.id;
        Ok(Beside {
            mochi: thread.agent_session_id.map(|session| self.mochi(session)).transpose()?.flatten(),
            moved: self.kept("thread-machine-out", id)?,
            move_note: self.kept("move-note", id)?,
            links: self.kept("linked-pull-requests", id)?,
            activity: self.kept("activity", id)?,
            config: self.kept("delegation", id)?,
            given: self.beside(format!("the task of {id}"), GIVEN, [id])?.pop(),
            away: self.beside(format!("a subagent of {id} on another machine"), AWAY, [id])?,
            parent: self.kept("remote-parent", id)?,
            letters: self.beside(format!("a letter of {id}"), LETTERS, (id, LEFT))?,
            runs: self.beside(format!("a workflow of {id}"), RUNS, [id])?,
            councils: self.beside(format!("a council of {id}"), COUNCILS, [id])?,
            posts: self.beside(format!("a word of a council of {id}"), POSTS, [id])?,
            apps: self.panel_apps(id)?,
        })
    }

    /// What is being written in a conversation, or for one that does not exist yet. It changes without the conversation.
    pub(super) fn draft(&self, section: &str, id: impl Display) -> Result<()> {
        let (id, name) = (id.to_string(), format!("{section}/{id}"));
        let sql = "SELECT json_object('section', section, 'id', id, 'revision', revision, 'updatedAt', updated_at,
                          'value', json(value)) FROM composer_records WHERE section = ?1 AND id = ?2";
        let Some(mut record) = self.beside::<Record>(&name, sql, [section, &id])?.pop() else { return Ok(()) };
        let here = "SELECT data ->> 'updatedAt' FROM drafts WHERE id = ?1";
        let is_due = self.app.read(|view| {
            let here = view.one(here, [&name])?;
            Ok((record.value.is_some() || here.is_some()) && is_due(view, &name, here, record.updated_at)?)
        })?;
        if !is_due {
            return Ok(());
        }
        for files in record.value.iter_mut().flat_map(drafts::files) {
            for mut file in std::mem::take(files) {
                match self.file(&file.asset_id) {
                    Ok(id) => file.asset_id = id,
                    Err(error) => {
                        self.stays(format!("a file of {name}"), error.into_anyhow())?;
                        continue;
                    }
                }
                files.push(file);
            }
        }
        self.app.write(|tx| {
            tx.put_document(&mark(&name), &record.updated_at)?;
            drafts::take_over(tx, record)
        })
    }

    /// Has our core keep a file of a draft, and gives the name it has here.
    fn file(&self, id: &str) -> Result<String> {
        let file = self.rows::<Attachment>("SELECT attachment FROM composer_assets WHERE id = ?1", [id])?.pop();
        attachments::receive(self.app, &file.ok_or_else(|| Error::missing("file", id))?)
    }
}

impl Beside {
    /// In the change that brings in the row of the conversation.
    pub fn take_over(self, tx: &mut Tx, id: ThreadId) -> Result<()> {
        self.mochi.map_or(Ok(()), |mochi| mochis::take_over(tx, mochi))?;
        moves::take_over(tx, id, self.moved, self.move_note, LEFT)?;
        pulls::take_over(tx, id, self.links)?;
        self.activity.map_or(Ok(()), |activity| goals::take_over(tx, id, activity, LEFT))?;
        team::take_over(tx, id, self.config, self.given)?;
        former::take_over(tx, id, self.away, self.parent, LEFT)?;
        self.letters.iter().try_for_each(|letter| letters::take_over(tx, letter))?;
        self.runs.into_iter().try_for_each(|run| workflows::take_over(tx, run, LEFT))?;
        self.councils.into_iter().try_for_each(|council| council::take_over(tx, council, &self.posts, LEFT))?;
        self.apps.iter().try_for_each(|app| panel_apps::take_over(tx, app))
    }
}
