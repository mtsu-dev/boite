//! What a person said to Claude Code or Codex outside Boite: the list of it, and one conversation brought in.
//!
//! The agents write it to files, which may weigh a hundred megabytes. The list reads the start of each, up to the first
//! prompt, and its end, where the title is.

mod shape;

use crate::{
    App, accounts,
    attachments::{in_background, settle},
    error::{Error, Result, log, refuse},
    files, messages, order,
    router::{Ctx, Routes},
    settings::experiments,
    store::{Db, Tx},
    threads, titles,
    turns::{self, Elsewhere},
};
use agents::{
    Protocol,
    past::{Exchange, Past},
};
use api::{
    Json, ThreadId, Time,
    accounts::Account,
    imports::{Importable, List, Run, RunParams},
    projects::{Project, ProjectParams},
    threads::{GetShape, Thread, TitleSource},
};
use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    iter,
    path::{Path, PathBuf},
};

/// How much the list reads of a file: from its start to the first prompt, and of its end.
const HEAD: u64 = 8 << 20;
const TAIL: u64 = 256 << 10;

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(list);
    routes.call::<Run, _>(run);
    routes.call::<GetShape, _>(shape::of);
}

/// A folder, under the names an agent may have for it.
struct Folder {
    path: PathBuf,
    real: PathBuf,
}

impl Folder {
    fn of(project: &Project) -> Self {
        let path = PathBuf::from(&project.path);
        Self { real: host::real(&path).unwrap_or_else(|_| path.clone()), path }
    }

    /// Whether a conversation began here. One that does not say is where its file is.
    fn has(&self, past: &Past) -> bool {
        past.cwd.as_ref().is_none_or(|cwd| {
            let cwd = Path::new(cwd);
            cwd == self.path || host::real(cwd).is_ok_and(|real| real == self.real)
        })
    }
}

/// The file of one conversation.
pub struct Kept {
    pub file: PathBuf,
    /// What its agent calls it.
    pub session: String,
}

/// Those of an agent whose login folder is `home`, and which it had in one of `folders`, the first of them first, or
/// anywhere. Codex keeps all of its in one place, whatever their folder. Those it put away or packed itself are only
/// among all there are.
pub fn kept(protocol: Protocol, home: &Path, folders: Option<[&Path; 2]>) -> Vec<Kept> {
    let projects = home.join("projects");
    let files = match (protocol, folders) {
        (Protocol::Claude, Some(folders)) => {
            let [asked, real] = folders.map(claude_name);
            let other = (real != asked).then_some(real);
            iter::once(asked).chain(other).flat_map(|name| inside(&projects.join(name))).collect()
        }
        (Protocol::Claude, None) => inside(&projects).iter().flat_map(|folder| inside(folder)).collect(),
        (Protocol::Codex, _) => {
            let days = (0..3).fold(inside(&home.join("sessions")), |level, _| {
                level.iter().flat_map(|folder| inside(folder)).collect()
            });
            let away = if folders.is_none() { inside(&home.join("archived_sessions")) } else { vec![] };
            days.into_iter().chain(away).collect()
        }
        _ => vec![],
    };
    let kept = files.into_iter().filter_map(|file| {
        let name = file.file_name()?.to_str()?;
        let name = if folders.is_none() { name.strip_suffix(".zst").unwrap_or(name) } else { name };
        let name = name.strip_suffix(".jsonl")?;
        // Codex writes when it began before its name.
        let dated = "rollout-2026-01-01T00-00-00-".len();
        let session = if protocol == Protocol::Codex { name.get(dated..)? } else { name };
        Some(Kept { session: session.into(), file })
    });
    kept.collect()
}

/// The session whose agent began this one of Codex.
pub fn parent(said: impl Read) -> Option<String> {
    read(Protocol::Codex, said.take(HEAD), |past| past.id.is_some()).ok()?.parent
}

fn inside(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect()
}

/// The file of a conversation that Claude Code had in this folder, by the name it or the system gives the folder.
pub fn claude_file(home: &Path, folder: &Path, session: &str) -> Option<PathBuf> {
    let real = host::real(folder).unwrap_or_else(|_| folder.into());
    let file = |folder: &Path| home.join("projects").join(claude_name(folder)).join(format!("{session}.jsonl"));
    [file(folder), file(&real)].into_iter().find(|file| file.is_file())
}

/// What Claude Code calls the folder of the conversations it had in another.
fn claude_name(folder: &Path) -> String {
    folder.to_string_lossy().replace(|letter: char| !letter.is_ascii_alphanumeric(), "-")
}

/// The titles that Codex keeps, all in one file whose last word on a conversation counts.
fn codex_titles(home: &Path) -> HashMap<String, String> {
    let index = fs::read_to_string(home.join("session_index.jsonl")).unwrap_or_default();
    let titles = index.lines().filter_map(|line| {
        let line = serde_json::from_str::<Value>(line).ok()?;
        let (id, title) = (line["id"].as_str()?, line["thread_name"].as_str()?.trim());
        (!title.is_empty()).then(|| (id.into(), title.into()))
    });
    titles.collect()
}

pub fn protocol(app: &App, account: &Account) -> Result<Option<Protocol>> {
    Ok(app.providers.get(&account.provider_id)?.protocol.filter(|protocol| protocol.past().is_some()))
}

async fn list(ctx: Ctx, ProjectParams { project_id }: ProjectParams) -> Result<Vec<Importable>> {
    allowed()?;
    let app = ctx.app;
    in_background(move || {
        let (project, accounts) = app.read(|view| Ok((view.get(project_id)?, view.rows::<Account>("true", [])?)))?;
        let folder = Folder::of(&project);
        let mut found = HashMap::<PathBuf, Option<Importable>>::new();
        for account in accounts {
            let Some(protocol) = protocol(app, &account)? else { continue };
            let home = accounts::home(app, &account)?;
            let titles = codex_titles(&home);
            // A folder with two names may have a conversation under both, which is one to its agent.
            let mut sessions = HashSet::new();
            for kept in kept(protocol, &home, Some([&folder.path, &folder.real])) {
                let file = host::real(&kept.file).unwrap_or_else(|_| kept.file.clone());
                if sessions.contains(&kept.session) {
                    continue;
                }
                let known = found.entry(file).or_insert_with(|| glance(protocol, &kept, &folder, &titles, &account));
                if let Some(known) = known {
                    sessions.insert(known.session_id.clone());
                }
                if let Some(known) = known.as_mut().filter(|known| !known.account_ids.contains(&account.id)) {
                    known.account_ids.push(account.id);
                }
            }
        }
        let mut found: Vec<_> = found.into_values().flatten().collect();
        order::by_key(&mut found, |found| Reverse(found.updated_at));
        app.read(|view| {
            found.iter_mut().try_for_each(|found| already(view, &found.session_id).map(|id| found.thread_id = id))
        })?;
        Ok(found)
    })
    .await
}

/// What the first line of a file of Codex says of its conversation, or what is wrong with it: the field, and what it
/// had to be.
fn opening(file: &Path) -> Result<Past, String> {
    let (mut line, mut past) = (vec![], Past::default());
    let read = File::open(file).and_then(|file| BufReader::new(file.take(HEAD)).read_until(b'\n', &mut line));
    read.map_err(|error| error.to_string())?;
    let Some(line) = api::json::read::<Value>(&line).ok().filter(|line| line["type"] == "session_meta") else {
        return Err("line 1: expected a session_meta record".into());
    };
    Protocol::Codex.past().expect("its files are read").line(&line, &mut past);
    match (&past.id, &past.cwd) {
        (None, _) => Err("payload.id: expected the name of the session".into()),
        (_, None) => Err("payload.cwd: expected the folder of the session".into()),
        _ => Ok(past),
    }
}

/// The files of this session. What the first line of one of Codex says counts, and the name of the file nearly always
/// says the same: the others are opened only when it does not.
fn files_of(protocol: Protocol, kept: Vec<Kept>, session: &str) -> Result<Vec<Kept>> {
    let (named, others): (Vec<_>, Vec<_>) = kept.into_iter().partition(|kept| kept.session == session);
    if protocol != Protocol::Codex {
        return Ok(named);
    }
    let is_it = |kept: &Kept| opening(&kept.file).map(|past| past.id.as_deref() == Some(session));
    let (mut found, mut flaw) = (vec![], None);
    for kept in named {
        match is_it(&kept) {
            Ok(true) => found.push(kept),
            Ok(false) => {}
            Err(why) => flaw = Some(why),
        }
    }
    if found.is_empty() {
        found.extend(others.into_iter().filter(|kept| is_it(kept).unwrap_or(false)));
    }
    match flaw.filter(|_| found.is_empty()) {
        Some(flaw) => refuse!({ "says": "import-damaged" }, "the file of this session cannot be read: {flaw}"),
        None => Ok(found),
    }
}

/// Whether an agent can be told to go on with a session of this name.
fn is_name(session: &str) -> bool {
    !session.is_empty() && session.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_".contains(letter))
}

/// What the list says of a conversation, if a person had it in this folder.
fn glance(
    protocol: Protocol,
    kept: &Kept,
    folder: &Folder,
    titles: &HashMap<String, String>,
    account: &Account,
) -> Option<Importable> {
    let session = if protocol == Protocol::Codex {
        match opening(&kept.file) {
            Ok(past) if is_ours(&past, folder) => past.id?,
            Ok(_) => return None,
            Err(flaw) => {
                log!("import: {} is left out: {flaw}", kept.file.display());
                return None;
            }
        }
    } else {
        kept.session.clone()
    };
    if !is_name(&session) {
        return None;
    }
    let mut file = File::open(&kept.file).ok()?;
    let about = file.metadata().ok()?;
    let mut past = read(protocol, (&file).take(HEAD), |past| past.asked().is_some() || !folder.has(past)).ok()?;
    if !is_ours(&past, folder) {
        return None;
    }
    // The last title counts. The line that this begins in the middle of says nothing.
    file.seek(SeekFrom::Start(about.len().saturating_sub(TAIL))).ok()?;
    past.title = read(protocol, &file, |_| false).ok()?.title.or(past.title);
    let subject = past.subject()?;
    let title = titles.get(&session).cloned().or(past.title.clone());
    Some(Importable {
        provider_id: account.provider_id.clone(),
        account_id: account.id,
        account_ids: vec![account.id],
        session_id: session,
        file: kept.file.to_string_lossy().into(),
        title: title.or_else(|| titles::from_prompt(subject)).unwrap_or_else(|| threads::UNTITLED.into()),
        started_at: moment(&past.exchanges.first()?.asked_at),
        updated_at: files::modified(&about),
        bytes: about.len(),
        thread_id: None,
    })
}

fn is_ours(past: &Past, folder: &Folder) -> bool {
    !past.is_subagent && folder.has(past)
}

/// Reads a conversation until its end, or until it is `enough`. A line that is no JSON is left out.
fn read(protocol: Protocol, file: impl Read, enough: impl Fn(&Past) -> bool) -> io::Result<Past> {
    let (mut file, mut line, mut past) = (BufReader::new(file), vec![], Past::default());
    let mut reader = protocol.past().expect("its files are read");
    while !enough(&past) && file.read_until(b'\n', &mut line)? > 0 {
        if let Ok(line) = api::json::read(&line) {
            reader.line(&line, &mut past);
        }
        line.clear();
    }
    past.close();
    Ok(past)
}

async fn run(ctx: Ctx, asked: RunParams) -> Result<Json<Thread>> {
    allowed()?;
    if !is_name(&asked.session_id) {
        refuse!("a session id is letters, digits, dashes and underscores");
    }
    let app = ctx.app;
    in_background(move || {
        let (project, account) = app.read(|view| {
            free(view, &asked.session_id)?;
            Ok((view.get::<Project>(asked.project_id)?, view.get::<Account>(asked.account_id)?))
        })?;
        let Some(protocol) = protocol(app, &account)? else {
            refuse!({ "says": "import-account" }, "only a Claude or Codex account keeps sessions Boite can import");
        };
        let (home, folder) = (accounts::home(app, &account)?, Folder::of(&project));
        let files = files_of(protocol, kept(protocol, &home, Some([&folder.path, &folder.real])), &asked.session_id)?;
        if files.is_empty() {
            return Err(Error::missing("session", asked.session_id));
        }
        let mut is_subagent = false;
        let mut pasts = files.iter().map(|kept| read(protocol, File::open(&kept.file)?, |_| false));
        let is_one = |past: &io::Result<Past>| {
            past.as_ref().map_or(true, |past| {
                is_subagent |= past.is_subagent;
                is_ours(past, &folder)
            })
        };
        let Some(past) = pasts.find(is_one).transpose()? else {
            if is_subagent {
                refuse!(
                    { "says": "import-subagent" },
                    "this session is the work of a subagent: import the one that started it"
                );
            }
            refuse!("transcript cwd: expected {}", project.path);
        };
        let session = asked.session_id;
        let title = codex_titles(&home).remove(&session).or(past.title.clone());
        let Some(subject) = past.subject() else {
            refuse!({ "says": "import-no-prompt" }, "this transcript has no prompt to import")
        };
        let mut thread = threads::blank(Time::now(), &account, project.path.clone());
        thread.project_id = Some(project.id);
        thread.title_source = if title.is_some() { TitleSource::Agent } else { TitleSource::Prompt };
        thread.title = title.or_else(|| titles::from_prompt(subject)).unwrap_or(thread.title);
        (thread.session_id, thread.model) = (Some(session), past.model);
        let said: Vec<_> = past.exchanges.into_iter().map(|exchange| elsewhere(app, exchange)).collect();
        ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| bring_in(tx, thread, &said))
    })
    .await
}

fn elsewhere(app: &'static App, exchange: Exchange) -> Elsewhere {
    // One that no agent takes is left out.
    let kept = |mut image| settle(app, std::slice::from_mut(&mut image), &[]).is_ok().then_some(image);
    let images = exchange.images.into_iter().filter_map(kept).collect();
    let asked = moment(&exchange.asked_at);
    Elsewhere {
        asked: (asked, messages::sent(exchange.prompt, images)),
        answered: (exchange.answered_at.map_or(asked, |at| moment(&at)), exchange.parts),
        ended: moment(&exchange.ended_at),
    }
}

fn bring_in(tx: &mut Tx, mut thread: Thread, said: &[Elsewhere]) -> Result<Json<Thread>> {
    // Two clicks read the file twice, and only one of them comes here first.
    free(tx, thread.session_id.as_deref().unwrap_or_default())?;
    thread.created_at = said.first().map_or(tx.now, |first| first.asked.0);
    thread.updated_at = said.last().map_or(tx.now, |last| last.ended);
    thread.last_user_message_at = said.last().map(|last| last.asked.0);
    let row = threads::open_new(tx, &thread)?;
    for exchange in said {
        turns::add_done(tx, &thread, exchange)?;
    }
    messages::came_late(tx, thread.id)?;
    Ok(row)
}

/// A conversation that was deleted has it too, for as long as it can come back.
fn already(db: &Db, session: &str) -> Result<Option<ThreadId>> {
    let named = "SELECT id FROM threads WHERE data ->> 'sessionId' = ?1
        UNION ALL SELECT id FROM trash WHERE data ->> 'sessionId' = ?1";
    if let Some(thread) = db.one(named, [session])? {
        return Ok(Some(thread));
    }
    // One of an account that its conversation left, and may come back to.
    let left = "SELECT substr(documents.id, 6) FROM documents, json_each(data, '$.saved') AS saved
                WHERE documents.id GLOB 'left/*' AND saved.value ->> 'session' = ?1";
    db.one(left, [session])
}

fn free(db: &Db, session: &str) -> Result<()> {
    if already(db, session)?.is_some() {
        refuse!("this session is already a thread");
    }
    Ok(())
}

fn allowed() -> Result<()> {
    if !experiments::has("session-import") {
        refuse!(
            { "says": "import-nightly" },
            "This version of Boite does not bring in conversations yet: only the Nightly does."
        );
    }
    Ok(())
}

pub fn moment(iso: &str) -> Time {
    iso.parse::<jiff::Timestamp>().map_or(Time::default(), |at| Time(at.as_millisecond()))
}
