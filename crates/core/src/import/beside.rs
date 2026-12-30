//! What the old journal keeps beside a conversation: what was being written in it, what it goes on with by itself, its
//! team, and the workflows and councils it ran.

use super::{
    Old,
    agents::Agents,
    marks::{is_due, mark},
};
use crate::{
    agent::start,
    asks, attachments, contacts, council, drafts,
    error::{Error, Result},
    goals, letters,
    mochis::{self, Former},
    moves, panel_apps, pulls,
    store::Tx,
    talk,
    team::{self, far::former},
    turns, wakes, workflows,
};
use api::{
    ThreadId, Time, TurnId,
    activity::Activity,
    composer::Record,
    council::{Council, Post},
    letters::{Letter, Mode},
    messages::Attachment,
    moves::Notice,
    pulls::LinkedPullRequest,
    questions::Question,
    team::Config,
    threads::Thread,
    workflows::Run,
};
use serde_json::{Value, json};
use std::fmt::Display;

/// Why something is over, or waits: the old Boite may still be at it.
const LEFT: &str = "This was under way in the Boite before this one, which may have gone on with it.";

/// What a child was asked, for which step, council or other owner, what its worktree had that was new, and until when it
/// stays though it is done, since a person brought it back. One that works for a contact is only among the jobs.
const GIVEN: &str = "
    SELECT json_object('task', task, 'profile_id', profile_id, 'job', json(job),
      'step', json((SELECT json_object('run', run_id, 'key', step_key) FROM workflow_steps
        WHERE workflow_steps.thread_id = asked.thread_id)),
      'left', json((SELECT json_object('commits', coalesce(value ->> 'commits', 0),
          'dirty', json(iif(value ->> 'dirty', 'true', 'false')), 'error', value ->> 'error')
        FROM settings WHERE key = 'delegation-worktree:' || thread_id)),
      'kept', (SELECT finished_at FROM settings JOIN turns ON turns.id = value ->> '$'
        WHERE key = 'delegation-kept:' || asked.thread_id),
      'apart', json(iif(EXISTS (SELECT 1 FROM settings WHERE key = 'delegation-worktree:' || thread_id), 'true', 'false')))
    FROM (SELECT thread_id, task, profile_id, 'false' AS job FROM delegated_agents WHERE thread_id = ?1
      UNION ALL SELECT worker_id, data ->> '$.input.task', data ->> '$.job.profileId', 'true'
        FROM shared_compute_jobs WHERE worker_id = ?1 AND role = 'host') AS asked
    UNION ALL SELECT json_object('task', '', 'profile_id', '', 'step', json_object('run', run_id, 'key', step_key))
    FROM workflow_steps WHERE thread_id = ?1 AND thread_id NOT IN (SELECT thread_id FROM delegated_agents)
    UNION ALL SELECT json_object('task', coalesce(data ->> 'request', data ->> 'topic'), 'profile_id', '',
      'council', debate_id)
    FROM debate_children JOIN debates ON id = debate_id WHERE thread_id = ?1";

const AWAY: &str = "
    SELECT each.value FROM settings, json_each(settings.value) AS each WHERE settings.key = 'remote-delegates:' || ?1";

/// The last turn of a conversation, when that Boite cut it itself as it left for the next one and paused its letters as
/// a stop does. One that says whose the stops are no longer does that. One so old that it forgot the stops of a person
/// once they were done says nothing.
const CUT_ONLY: &str = "
    SELECT 'true' FROM settings JOIN turns ON turns.rowid = (SELECT max(rowid) FROM turns WHERE thread_id = ?1)
    WHERE key = 'restart-handoff' AND value ->> 'stopsAreUsers' IS NULL AND status = 'stopped' AND NOT stop_requested
      AND EXISTS (SELECT 1 FROM pragma_table_info('turns', 'main') WHERE name = 'stop_requested')
      AND finished_at >= value ->> 'at' - 42000";

/// The jobs that ended and that an agent had yet to hear of.
const ENDED: &str = "
    SELECT one.value FROM settings, json_each(settings.value -> ?1 -> 'pending') AS one WHERE settings.key = 'job-wakes'";

/// The machine that a mochi goes to once nothing runs in its conversation.
const LEAVES: &str = "
    SELECT json_object('id', value ->> 'requestId', 'mochi', value ->> 'agentId', 'view', json_object(
      'status', 'waiting', 'target', json_object('coreId', value ->> 'machine', 'machine', '', 'projectId', '', 'project', '')))
    FROM settings JOIN agent_entities ON key = 'agents:move-queued:' || (data ->> 'agentId')
    WHERE kind = 'session' AND id = ?1";

/// The letters of a team, and those of a conversation to and from others. Nobody can say whether an uncertain one was
/// read, so it is not read again. One that was still on its way arrives here, unless `?2` says why not, or goes on to
/// its machine. This one has the name `?3` in those from others. One to a conversation in the trash is not to be had
/// from that. A mochi could write before it had a conversation: that one is nowhere.
macro_rules! letters {
    ($from:literal) => {
        concat!(
            "SELECT json_set(replace(replace(data, ?3, '\"local\"'), '\"threadId\":\"\"',
                 '\"threadId\":\"thr_00000000000000000000\"'),
               '$.error', iif(status IN ('queued', 'received') AND ?2 IS NOT NULL, ?2, data ->> 'error'),
               '$.status', CASE WHEN status NOT IN ('queued', 'received') THEN status
                 WHEN ?2 IS NOT NULL THEN 'expired'
                 WHEN data ->> '$.to.coreId' IN ('local', trim(?3, '\"')) THEN 'received' ELSE 'queued' END)
             FROM ",
            $from,
            " ORDER BY created_at, rowid"
        )
    };
}

const LETTERS: &str = letters!("delegation_messages WHERE root_id = ?1");
const MAILS: &str = letters!(
    "coordination_letters WHERE thread_id = ?1
       AND (direction = 'in' OR data ->> '$.to.coreId' <> trim(?3, '\"')
         OR data ->> '$.to.threadId' IN (SELECT thread_id FROM thread_deletions))"
);

const RUNS: &str = "SELECT data FROM workflow_runs WHERE root_id = ?1 ORDER BY rowid";

/// Before there were councils, a debate had a topic, and participants who gave no score.
const COUNCILS: &str = "
    SELECT iif(data ->> 'topic' IS NULL, data, json_set(data, '$.legacy', json('true'), '$.request', data ->> 'topic',
      '$.roundsDone', data ->> 'round',
      '$.status', iif(data ->> 'status' IN ('done', 'stopped', 'failed'), data ->> 'status', 'running'),
      '$.members', json((SELECT json_group_array(json_set(value, '$.pending', json('false'), '$.scores', json('[]')))
        FROM json_each(data, '$.participants')))))
    FROM debates WHERE parent_thread_id = ?1 ORDER BY created_at, rowid";

/// What was said in their salons.
const POSTS: &str = "
    SELECT json_object('id', debate_posts.id, 'councilId', debate_id, 'seq', seq, 'round', round, 'author', author,
      'text', text, 'to', to_id, 'inReplyTo', in_reply_to, 'createdAt', debate_posts.created_at)
    FROM debate_posts JOIN debates ON debates.id = debate_id WHERE parent_thread_id = ?1 ORDER BY debate_id, seq";

/// The questions that no agent waited for: those stay open after their turn, until their conversation is put away. What
/// a conversation runs on is asked anew.
const ASKED: &str = "
    SELECT payload FROM pending_questions WHERE thread_id = ?1 AND payload ->> 'modelSwitch' IS NULL
      AND (SELECT NOT archived FROM threads WHERE id = ?1) ORDER BY rowid";

/// What clients asked for, some of which may ask again: they lost the answer when that Boite ended.
const REQUESTS: &str = "
    SELECT json_array(request_id, turn_id) FROM turn_requests JOIN turns ON turns.id = turn_id
    WHERE turn_requests.thread_id = ?1 AND queued_at > ?2";

pub struct Beside {
    /// Why nothing of it goes on here, if nothing does.
    why: Option<&'static str>,
    /// The end of what nobody hears of any more.
    old: Time,
    talk: Option<(talk::Config, bool)>,
    watches: Vec<pulls::Former>,
    mochi: Option<Former>,
    moved: Option<moves::Former>,
    move_note: Option<Notice>,
    links: Vec<LinkedPullRequest>,
    settled: pulls::Asked,
    ended: Vec<wakes::Ended>,
    asked: Vec<Question>,
    /// Who started it, if that was an agent.
    started: Option<start::Former>,
    requests: Vec<(String, TurnId)>,
    activity: Option<Activity>,
    files: goals::Files,
    choices: goals::Choices,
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
    heard: contacts::Heard,
    agents: Agents,
}

impl Old {
    pub(super) fn what_is_beside(&self, thread: &Thread) -> Result<Beside> {
        let id = thread.id;
        let why = (!self.goes_on()).then_some(LEFT);
        // A letter wakes its reader, who may have gone on without it long ago.
        let unread = (!self.left.is_recent).then_some(LEFT);
        let own = json!(self.app.keys.id).to_string();
        let mut letters = self.beside(format!("a letter of {id}"), LETTERS, (id, unread, &own))?;
        let (mut talk, mut watches) = (None, vec![]);
        if self.goes_on() {
            letters.extend(self.beside::<Letter>(format!("a letter of {id}"), MAILS, (id, unread, &own))?);
            talk = self.talk(id)?;
            let sql = "SELECT one.value FROM settings, json_each(settings.value) AS one WHERE settings.key = ?1";
            watches = self.beside(format!("a watch of {id}"), sql, [format!("pr-watches:{id}")])?;
        }
        let mut moved = self.kept("thread-machine-out", id)?;
        if let Some(session) = thread.agent_session_id.filter(|_| self.goes_on()) {
            moved = self.beside(format!("the move of the mochi of {id}"), LEAVES, [session])?.pop().or(moved);
        }
        // A mochi is there before its conversation, if that is to come.
        let mochi = thread.agent_session_id.filter(|_| !self.goes_on());
        Ok(Beside {
            why,
            old: self.left.told,
            talk,
            watches,
            mochi: mochi.map(|session| self.mochi(session)).transpose()?.flatten(),
            moved,
            move_note: self.kept("move-note", id)?,
            links: self.kept("linked-pull-requests", id)?,
            settled: self.kept("merged-pr-archive", id)?,
            ended: match why {
                Some(_) => vec![],
                None => self.beside(format!("a job of {id} that ended"), ENDED, [id])?,
            },
            asked: self.beside(format!("a question of {id}"), ASKED, [id])?,
            started: self.kept("spawn-origin", id)?,
            requests: self.beside(format!("a request of {id}"), REQUESTS, (id, Time::now() - turns::REPEATED))?,
            activity: self.activity(id)?,
            files: self.activity_files(id)?,
            choices: self.kept("activity-choice", id)?,
            config: self.kept("delegation", id)?,
            given: self.given(id)?,
            away: self.beside(format!("a subagent of {id} on another machine"), AWAY, [id])?,
            parent: self.kept("remote-parent", id)?,
            letters,
            runs: self.beside(format!("a workflow of {id}"), RUNS, [id])?,
            councils: self.beside(format!("a council of {id}"), COUNCILS, [id])?,
            posts: self.beside(format!("a word of a council of {id}"), POSTS, [id])?,
            apps: self.panel_apps(id)?,
            heard: self.heard(id)?,
            agents: self.what_agents_left(id)?,
        })
    }

    /// What a conversation lets others write to it, and whether a person stopped its agent. That Boite noted a pause of
    /// its own too, after a restart or a letter that could not wake it, and one like a stop for a turn that it cut
    /// itself: none of them held anything back, or should have. What cannot be read may have said that nobody may.
    pub(super) fn talk(&self, id: ThreadId) -> Result<Option<(talk::Config, bool)>> {
        let unread = self.unread.get();
        let config = self.kept::<Option<talk::Config>>("coordination", id)?;
        if self.unread.get() > unread {
            return Ok(Some((talk::Config { mode: Mode::Off, ..talk::Config::default() }, false)));
        }
        let Some(mut config) = config else { return Ok(None) };
        let why = self.kept::<Value>("coordination-autopause", id)?;
        let is_stopped = why == "stop" && self.beside::<bool>(format!("a pause of {id}"), CUT_ONLY, [id])?.is_empty();
        config.paused &= why.is_null() || is_stopped;
        Ok(Some((config, is_stopped)))
    }

    /// Its goal, its loop and its tasks. A goal that other agents were to review is known by what it keeps of that.
    fn activity(&self, id: ThreadId) -> Result<Option<Activity>> {
        let mut kept = self.kept::<Value>("activity", id)?;
        if let Some(goal) = kept.get_mut("goal").and_then(Value::as_object_mut)
            && ["review", "checklist", "auto"].iter().any(|sign| goal.contains_key(*sign))
        {
            goal.insert("retired".into(), true.into());
        }
        Ok(api::from_value(&kept)?)
    }

    /// Those that wait for the first turn of a goal or a loop.
    fn activity_files(&self, id: ThreadId) -> Result<goals::Files> {
        let mut files = self.kept::<goals::Files>("activity-input", id)?;
        for files in [&mut files.goal, &mut files.r#loop] {
            for mut file in std::mem::take(files) {
                match self.settle(&mut file) {
                    Ok(()) => files.push(file),
                    Err(error) => {
                        self.stays(format!("a file for the goal or the loop of {id}"), error.into_anyhow())?
                    }
                }
            }
        }
        Ok(files)
    }

    /// What a child was asked.
    pub(super) fn given(&self, id: ThreadId) -> Result<Option<team::Given>> {
        Ok(self.beside(format!("the task of {id}"), GIVEN, [id])?.pop())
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
            // That Boite may still send it, or it was written for a moment that is long gone.
            drafts::take_over(tx, record, self.left.is_recent)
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
    pub fn take_over(mut self, tx: &mut Tx, id: ThreadId) -> Result<()> {
        let Self { why, old, .. } = self;
        self.heard.take_over(tx, id, &mut self.letters)?;
        self.mochi.map_or(Ok(()), |mochi| mochis::take_over(tx, mochi, false))?;
        moves::take_over(tx, id, self.moved, self.move_note, why)?;
        pulls::take_over(tx, id, self.links, self.watches, self.settled)?;
        self.asked.into_iter().try_for_each(|asked| asks::take_over(tx, asked))?;
        self.started.map_or(Ok(()), |started| start::take_over(tx, id, started, why.is_none()))?;
        self.requests.iter().try_for_each(|(request, turn)| turns::remember_in(tx, id, request, *turn))?;
        self.talk.map_or(Ok(()), |(config, is_paused)| talk::take_over(tx, id, config, is_paused))?;
        self.activity.map_or(Ok(()), |activity| goals::take_over(tx, id, activity, &self.files, &self.choices, why))?;
        team::take_over(tx, id, self.config, self.given)?;
        former::take_over(tx, id, self.away, self.parent, why)?;
        self.letters.iter().try_for_each(|letter| letters::take_over(tx, letter))?;
        wakes::take_over(tx, id, self.ended)?;
        self.runs.into_iter().try_for_each(|run| workflows::take_over(tx, run, why, old))?;
        self.councils.into_iter().try_for_each(|council| council::take_over(tx, council, &self.posts, why, old))?;
        self.apps.iter().try_for_each(|app| panel_apps::take_over(tx, app))?;
        self.agents.take_over(tx, id)
    }
}
