//! Conversations: the rows of the sidebar, and one of them opened.
//!
//! A row leaves the journal as the text it is stored as, with what is known only while it runs [added](shown) on the
//! way out.

mod away;
mod branch;
mod capabilities;
mod from_prompt;
mod listed;

pub use away::{archive, erase_incognito, forget, tidy};
pub use branch::{forget as forget_rewound, fork_aside};
pub use from_prompt::project;

use crate::{
    App, agent, asks, background, context,
    error::{Error, Result, refuse},
    hub::{ClientId, Live, Running},
    incognito,
    messages::pages::{self, At, Size},
    mochis, moves, projects,
    router::{Ctx, Routes},
    snooze,
    store::{Db, Document, Row, Tx, View},
    stub, tasks, team, titles, turns, windows,
    worktrees::{self, Made, New},
};
use api::{
    Audience::Watchers,
    DONE, Json, ThreadId, Time,
    accounts::Account,
    branches::{Fork, Rewind, Unrewind},
    capabilities::Get as Capabilities,
    merge,
    projects::Project,
    threads::{
        AfterSwitch, Archive, Changes, ChangesKind, ChangesParams, Command, Create, CreateFromPrompt, CreateParams,
        Created, Cursor, Get, GetParams, List, ListChanges, ListPage, ListParams, MarkRead, MarkReadParams, Opened,
        PermissionMode, Pin, PinParams, PreviewAccountSwitch, Remove, Retitle, Shown, Snapshot, Snooze, Stats,
        StatsAnswer, Subscribe, Switch, SwitchParams, Thread, ThreadParams, ThreadStatus, TitleSource, Unsubscribe,
        Update, UpdateParams, Updated,
    },
    trash::{Deleted, Restore},
};
use rusqlite::Params;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Until somebody or something names it.
pub const UNTITLED: &str = "New thread";
/// What the sidebar shows, the last to move first.
const LISTED: &str = "WHERE NOT archived ORDER BY updated DESC";

impl Row for Thread {
    const TABLE: &'static str = "threads";
    const NAME: &'static str = "conversation";
    type Id = ThreadId;

    fn id(&self) -> ThreadId {
        self.id
    }

    fn written(&self, json: String, tx: &mut Tx) {
        tx.thread_changed(self.id, json);
        mochis::thread_changed(self, tx);
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(list);
    routes.read::<ListChanges>(changes);
    routes.open::<Get>(open, get);
    routes.open::<Subscribe>(watch, |_, _| Ok(DONE));
    routes.open::<Unsubscribe>(unwatch, |_, _| Ok(DONE));
    routes.call::<Create, _>(|ctx, asked| create(ctx, asked, |_, _| Ok(())));
    routes.write::<Update>(|tx, asked| {
        mochis::check_pick(tx, &asked)?;
        update(tx, asked)
    });
    routes.read::<PreviewAccountSwitch>(|view, asked| preview(view, asked));
    routes.write::<Archive>(archive);
    routes.write::<Snooze>(|tx, asked| {
        moves::refuse_leaving(&tx.get(asked.thread_id)?)?;
        snooze::snooze(tx, asked)?;
        edit(tx, asked.thread_id, |_| {})
    });
    routes.write::<Pin>(|tx, PinParams { thread_id, pinned }| {
        moves::refuse_leaving(&tx.get(thread_id)?)?;
        edit(tx, thread_id, |thread| thread.pinned = pinned.unwrap_or(true))
    });
    routes.write::<MarkRead>(|tx, MarkReadParams { thread_id, interruption_at }| match interruption_at {
        Some(_) => Ok(DONE),
        None => mark_read(tx, thread_id).map(|()| DONE),
    });
    routes.call::<Retitle, _>(titles::retitle);
    routes.read::<Stats>(stats);
    routes.write::<CreateFromPrompt>(from_prompt::create);
    routes.write::<Remove>(away::remove);
    routes.read::<Deleted>(away::deleted);
    routes.write::<Restore>(away::restore);
    routes.call::<Rewind, _>(branch::rewind);
    routes.call::<Unrewind, _>(branch::unrewind);
    routes.call::<Fork, _>(branch::fork);
    routes.read::<Capabilities>(capabilities::of);
}

/// A row as the clients receive it.
fn shown(row: &str, running: Option<&Running>) -> String {
    let known = running.map(|running| json!({ "load": running.load, "progress": running.progress }));
    merge(&merge(stub::THREAD, row), &known.unwrap_or_else(|| json!({ "load": null, "progress": null })).to_string())
}

pub fn updated(row: &str, running: Option<&Running>) -> Updated {
    Updated(Json::trusted(shown(row, running)))
}

fn rows(view: &View, filter: &str, params: impl Params) -> Result<Json<Vec<Thread>>> {
    let found = view.all(&format!("SELECT id, data FROM threads {filter}"), params, |row| {
        Ok(shown(row.get_ref(1)?.as_str()?, view.live.get(row.get(0)?)))
    })?;
    Ok(Json::list(found))
}

fn list(view: &View, ListParams { project_id, include_archived }: ListParams) -> Result<Json<Vec<Thread>>> {
    let filter = "WHERE (?1 IS NULL OR project = ?1) AND (?2 OR NOT archived) ORDER BY updated DESC";
    rows(view, filter, (project_id, include_archived))
}

fn changes(view: &View, asked: ChangesParams) -> Result<Changes> {
    if let Some(ListPage::Next(next)) = &asked.page {
        return listed::after(view, next);
    }
    let last = view.one::<i64>("SELECT coalesce(max(seq), 0) FROM changes", [])?.unwrap_or_default();
    let cursor = Cursor { run: view.document("journal")?, seq: last as u64 };
    let Some(since) = asked.since.filter(|since| since.run == cursor.run && since.seq <= cursor.seq) else {
        if asked.page.is_some() {
            return listed::first(view, last);
        }
        let threads = rows(view, LISTED, [])?;
        return Ok(Changes { kind: ChangesKind::Full, cursor, threads, removed: None, next: None });
    };
    let sql =
        "SELECT changes.thread FROM changes LEFT JOIN threads ON id = thread WHERE seq > ?1 AND coalesce(archived, 1)";
    let removed = view.all(sql, [since.seq as i64], |row| row.get(0))?;
    // One at work moves without its row changing.
    let at_work = json!(view.live.threads().collect::<Vec<_>>()).to_string();
    let filter = "WHERE NOT archived AND (id IN (SELECT thread FROM changes WHERE seq > ?1) OR id IN (SELECT value FROM json_each(?2)))";
    let threads = rows(view, filter, (since.seq as i64, at_work))?;
    if asked.page.is_some() && threads.text().len() > listed::LONGEST {
        return listed::first(view, last);
    }
    Ok(Changes { kind: ChangesKind::Changes, cursor, threads, removed: Some(removed), next: None })
}

fn watch(app: &'static App, client: ClientId, asked: &ThreadParams) -> Result<()> {
    app.hub.lock().watch(client, Watchers(asked.thread_id));
    Ok(())
}

fn unwatch(app: &'static App, client: ClientId, asked: &ThreadParams) -> Result<()> {
    app.hub.lock().unwatch(client, Watchers(asked.thread_id));
    Ok(())
}

/// A person opens a conversation: it is read, and this client hears it from here on.
fn open(app: &'static App, client: ClientId, asked: &GetParams) -> Result<()> {
    let Some(open) = asked.open else { return Ok(()) };
    if open.mark_read {
        app.write(|tx| mark_read(tx, asked.thread_id))?;
    }
    let mut hub = app.hub.lock();
    if let Some(previous) = open.previous {
        hub.unwatch(client, Watchers(previous));
    }
    hub.watch(client, Watchers(asked.thread_id));
    Ok(())
}

fn get(view: &View, asked: GetParams) -> Result<Json<Snapshot>> {
    snapshot(view, &view.live, asked)
}

/// A conversation nothing works in, as it is in the middle of a change.
fn whole(tx: &Tx, thread_id: ThreadId) -> Result<Json<Snapshot>> {
    let asked = GetParams { thread_id, around: None, limit: None, max_bytes: None, open: None };
    snapshot(tx, &Live::default(), asked)
}

fn snapshot(db: &Db, live: &Live, asked: GetParams) -> Result<Json<Snapshot>> {
    let thread = asked.thread_id;
    let row = db.one::<String>("SELECT data FROM threads WHERE id = ?1", [thread])?;
    let row = row.ok_or_else(|| Error::missing(Thread::NAME, thread))?;
    let is_there = "SELECT id FROM messages WHERE id = ?1 AND thread = ?2";
    let around = asked.around.map_or(Ok(None), |id| db.one(is_there, (id, thread)))?;
    let size = Size { messages: asked.limit, bytes: asked.max_bytes };
    let page = pages::page(db, live, thread, around.map_or(At::End, At::Around), size)?;
    let running = background::running(db, thread)?;
    let opened = Shown {
        messages: page.messages,
        messages_before: page.before,
        messages_after: page.after,
        message_offset: page.offset,
        turns: page.turns,
        commands: commands(db, thread)?,
        background: running.iter().map(|record| record.task.clone()).collect(),
        background_history: [background::ended(db, thread)?, running].concat(),
        activity: tasks::activity(db, thread)?,
        suggestion: tasks::suggestion(db, thread)?,
        opened: asked.open.map(|_| waiting(db, thread)).transpose()?,
    };
    let row = shown(&row, live.get(thread));
    Ok(Json::trusted(merge(&merge(stub::SNAPSHOT, &row), &serde_json::to_string(&opened)?)))
}

/// What its agent asks and nobody answered.
fn waiting(db: &Db, thread: ThreadId) -> Result<Opened> {
    Ok(Opened { permissions: asks::permissions(db, Some(thread))?, questions: asks::questions(db, Some(thread))? })
}

/// The slash commands an agent said it has.
#[derive(Default, Serialize, Deserialize)]
pub struct Slash(pub Vec<Command>);

impl Document for Slash {
    const NAME: &'static str = "commands";
    type Id = ThreadId;
}

pub fn commands(db: &Db, thread: ThreadId) -> Result<Vec<Command>> {
    Ok(Slash::of(db, thread)?.0)
}

/// Makes a conversation, and does `then` with it in the same change.
pub async fn create(
    ctx: Ctx,
    asked: CreateParams,
    then: impl FnOnce(&mut Tx, ThreadId) -> Result<()>,
) -> Result<Json<Thread>> {
    let add = |tx: &mut Tx, asked, cwd, own: Option<&Made>| {
        let thread = add(tx, asked, cwd, own)?;
        then(tx, thread.read()?.id)?;
        Ok(thread)
    };
    let project = ctx.app.read(|view| view.get::<Project>(asked.project_id))?;
    if asked.incognito {
        let cwd = incognito::folder(ctx.app, &project, &asked)?;
        return ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| add(tx, asked, cwd, None));
    }
    let Some(worktree) = &asked.worktree else {
        let cwd = asked.cwd.clone().map_or_else(|| projects::folder_of(&project), Ok)?;
        return ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| add(tx, asked, cwd, None));
    };
    if asked.cwd.is_some() {
        refuse!("A conversation with a worktree works in that, and nowhere else.");
    }
    let new = New { branch: worktree.branch.clone(), title: asked.title.clone(), start: None };
    worktrees::add(ctx, &project, new, |tx, made| add(tx, asked, made.path.clone(), Some(made))).await
}

fn add(tx: &mut Tx, asked: CreateParams, cwd: String, own: Option<&Made>) -> Result<Json<Thread>> {
    let account = tx.get::<Account>(asked.account_id)?;
    if account.provider_id != asked.provider_id {
        refuse!("The account {} is not one of {}.", account.label, tx.app.providers.get(&asked.provider_id)?.name);
    }
    let title = asked.title.filter(|title| !title.trim().is_empty());
    let made_up = asked.worktree.is_some_and(|worktree| worktree.branch.is_none());
    let thread = Thread {
        project_id: Some(asked.project_id),
        incognito: asked.incognito,
        // Whoever creates one names it after its first prompt, as this core does: that is nobody's choice of a title.
        title: title.unwrap_or_else(|| UNTITLED.into()),
        model: asked.model,
        effort: asked.effort,
        speed: asked.speed,
        permission_mode: asked.permission_mode.unwrap_or_default(),
        context_mode: context::resolve(&*tx.app.providers.get(&account.provider_id)?, asked.context)?,
        branch: own.map(|made| made.branch.clone()),
        branch_naming_pending: made_up,
        worktree_start: own.map(|made| made.start.clone()),
        ..blank(tx.now, &account, cwd)
    };
    let row = open_new(tx, &thread)?;
    if let Some(client) = tx.client.filter(|_| asked.subscribe) {
        tx.then(move |app| app.hub.lock().watch(client, Watchers(thread.id)));
    }
    Ok(row)
}

/// A conversation as it begins, before anybody chose more than where it is and who answers.
pub fn blank(now: Time, account: &Account, cwd: String) -> Thread {
    Thread {
        id: ThreadId::new(),
        project_id: None,
        parent_thread_id: None,
        agent_session_id: None,
        council_id: None,
        fork_origin: None,
        title_source: TitleSource::Prompt,
        title_state: None,
        title: UNTITLED.into(),
        provider_id: account.provider_id.clone(),
        account_id: account.id,
        model: None,
        effort: None,
        speed: None,
        permission_mode: PermissionMode::default(),
        context_mode: None,
        cwd,
        branch: None,
        branch_naming_pending: false,
        worktree_start: None,
        worktree_removed: None,
        folder_gone: None,
        selection_version: 0,
        session_id: None,
        session_generation: 0,
        session_resume_at: None,
        status: ThreadStatus::Idle,
        running_since: None,
        context: None,
        open_questions: 0,
        unread: false,
        archived: false,
        pinned: false,
        done_at: None,
        agent_done_at: None,
        archived_at: None,
        snoozed_until: None,
        wake: None,
        retry: None,
        recovery: None,
        background_work: None,
        pull_request_watches: vec![],
        incognito: false,
        incognito_parent: false,
        activity_controls: None,
        background_wait: None,
        subagent_questions: vec![],
        remote_subagents: None,
        machine_move: None,
        pending_move: None,
        move_note: None,
        last_user_message_at: None,
        created_at: now,
        updated_at: now,
        load: None,
        progress: None,
    }
}

/// Writes a new conversation, and has every sidebar show it.
pub fn open_new(tx: &mut Tx, thread: &Thread) -> Result<Json<Thread>> {
    tx.put(thread)?;
    let row = row(tx, thread)?;
    tx.emit(&Created(row.clone()));
    Ok(row)
}

/// A row as the clients receive it.
pub fn one(view: &View, id: ThreadId) -> Result<Json<Thread>> {
    let row = view.one::<String>("SELECT data FROM threads WHERE id = ?1", [id])?;
    let row = row.ok_or_else(|| Error::missing(Thread::NAME, id))?;
    Ok(Json::trusted(shown(&row, view.live.get(id))))
}

fn row(tx: &Tx, thread: &Thread) -> Result<Json<Thread>> {
    Ok(Json::trusted(shown(&serde_json::to_string(thread)?, tx.app.hub.lock().live().get(thread.id))))
}

pub fn edit(tx: &mut Tx, id: ThreadId, change: impl FnOnce(&mut Thread)) -> Result<Json<Thread>> {
    let thread = tx.edit(id, change)?;
    row(tx, &thread)
}

pub fn update(tx: &mut Tx, asked: UpdateParams) -> Result<Json<Thread>> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    moves::refuse_locked(&thread)?;
    if asked.expected_selection_version.is_some_and(|seen| seen != thread.selection_version) {
        refuse!("The account or the model of this conversation has just changed. Check them, then choose again.");
    }
    let moves = asked.account_id.filter(|account| *account != thread.account_id);
    let moves = moves.map(|account| tx.get::<Account>(account)).transpose()?;
    if let Some(account) = &moves {
        refuse_busy(tx, &thread)?;
        if let Some(context) = &thread.context_mode {
            context::check(&*tx.app.providers.get(&account.provider_id)?, context)?;
        }
        turns::review(tx, thread.id);
    }
    let seen = thread.selection_version;
    let thread = tx.edit(asked.thread_id, |thread: &mut Thread| {
        let before = (thread.account_id, thread.model.clone(), thread.effort.clone(), thread.speed.clone());
        if let Some(title) = asked.title {
            thread.title = title;
            thread.title_source = TitleSource::User;
        }
        // Another account does not have what this one said: its first prompt is told.
        if let Some(account) = moves {
            if account.provider_id != thread.provider_id {
                (thread.model, thread.effort, thread.speed) = (None, None, None);
            }
            (thread.account_id, thread.provider_id) = (account.id, account.provider_id);
            (thread.session_id, thread.session_resume_at, thread.context) = (None, None, None);
            thread.session_generation += 1;
        }
        thread.permission_mode = asked.permission_mode.unwrap_or(thread.permission_mode);
        for (given, field) in
            [(asked.model, &mut thread.model), (asked.effort, &mut thread.effort), (asked.speed, &mut thread.speed)]
        {
            if let Some(given) = given {
                *field = given;
            }
        }
        if before != (thread.account_id, thread.model.clone(), thread.effort.clone(), thread.speed.clone()) {
            thread.selection_version += 1;
        }
    })?;
    if thread.selection_version != seen {
        turns::moved(tx, &thread)?;
    }
    let thread = tx.get::<Thread>(thread.id)?;
    row(tx, &thread)
}

/// What a conversation keeps of its agent's memory with another account.
fn preview(db: &Db, asked: SwitchParams) -> Result<Switch> {
    let thread = db.get::<Thread>(asked.thread_id)?;
    let account = db.get::<Account>(asked.account_id)?;
    let session = if thread.account_id == account.id { AfterSwitch::Unchanged } else { AfterSwitch::Fresh };
    Ok(Switch { session })
}

fn mark_read(tx: &mut Tx, id: ThreadId) -> Result<()> {
    if tx.get::<Thread>(id)?.unread {
        tx.edit(id, |thread: &mut Thread| thread.unread = false)?;
    }
    agent::read(tx, id)
}

/// A conversation, then those it started and those that they did.
pub fn family(db: &Db, thread: ThreadId) -> Result<Vec<ThreadId>> {
    let sql = "WITH RECURSIVE family (id) AS (
                 SELECT id FROM threads WHERE id = ?1 UNION SELECT threads.id FROM threads JOIN family ON parent = family.id
               ) SELECT id FROM family";
    match db.all(sql, [thread], |row| row.get(0))? {
        found if found.is_empty() => Err(Error::missing(Thread::NAME, thread)),
        found => Ok(found),
    }
}

fn refuse_busy(db: &Db, thread: &Thread) -> Result<()> {
    if is_busy(db, thread.id)? {
        refuse!("{} is running. Stop it first.", thread.title);
    }
    Ok(())
}

fn stats(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<StatsAnswer> {
    let count = |sql| view.one::<u32>(sql, [thread_id]).map(Option::unwrap_or_default);
    Ok(StatsAnswer {
        thread_id,
        compactions: count(
            "SELECT count(*) FROM messages JOIN parts ON message = messages.seq WHERE thread = ?1 AND head LIKE '{\"type\":\"compaction\"%'",
        )?,
        prompts: count("SELECT count(*) FROM messages WHERE thread = ?1 AND data ->> 'role' = 'user'")?,
    })
}

pub fn is_busy(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(!turns::is_free(db, thread)?)
}

/// A conversation waits on a person for as long as its agent does.
pub fn count_asks(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let count = |table| tx.one::<u32>(&format!("SELECT count(*) FROM {table} WHERE thread = ?1"), [thread]);
    let (questions, permissions) = (count("questions")?.unwrap_or(0), count("permissions")?.unwrap_or(0));
    // Those an agent does not wait for.
    let aside = tx.one::<u32>("SELECT count(*) FROM questions WHERE thread = ?1 AND data ->> 'async'", [thread])?;
    let cards = "SELECT count(*) FROM secret_requests WHERE thread = ?1 AND data ->> 'status' = 'pending'";
    let cards = tx.one::<u32>(cards, [thread])?.unwrap_or(0);
    // One that a program in the background asks for stops nobody.
    let windows = if is_busy(tx, thread)? { windows::waiting(tx, thread)? } else { 0 };
    let waits = questions + permissions + cards > aside.unwrap_or(0) || windows > 0;
    let thread = tx.edit(thread, |thread: &mut Thread| {
        thread.open_questions = questions;
        if waits {
            thread.status = ThreadStatus::Waiting;
        } else if thread.status == ThreadStatus::Waiting {
            thread.status = ThreadStatus::Running;
        }
    })?;
    thread.parent_thread_id.map_or(Ok(()), |parent| team::count(tx, parent))
}
