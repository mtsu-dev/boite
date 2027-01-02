//! What a conversation is called, and the branch of its worktree with it.
//!
//! The first prompt names it at once. A small model says it better once the agent has begun to answer, and again with
//! the answer when the first subject was a guess. The row says what is still to do ([`TitleState`]), so any core can go
//! on with it. A name a person wrote is never written over.

use crate::{
    App,
    ask::{Question, ask},
    attachments::for_agent,
    error::{Result, log, refuse},
    import, messages,
    providers::{Provider, small},
    router::Ctx,
    settings::settings,
    store::{Db, Tx},
    threads::{self, UNTITLED},
    words, worktrees,
};
use agents::{Prompt, Protocol};
use api::{
    AccountId, Json, ThreadId, TurnId,
    accounts::{Account, AccountStatus},
    threads::{Thread, ThreadParams, TitleSource, TitleState},
    turns::{Turn, TurnStatus},
};
use serde::Deserialize;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::time::sleep;

/// One line of the sidebar.
const LONGEST: usize = 60;
/// How much of the prompt, and of the answer, the model is shown.
const SHOWN: usize = 2000;
const LIMIT: Duration = Duration::from_secs(30);
/// What was yet to do when the last core left.
const UNNAMED: &str = "SELECT id FROM threads INDEXED BY threads_unsettled
    WHERE data ->> '$.titleState.needsRefinement' AND NOT archived";
/// Between one try and the next.
const PAUSES: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(4)];

/// The first words of a prompt, until a model has read it.
pub fn from_prompt(prompt: &str) -> Option<String> {
    let line =
        prompt.lines().map(|line| line.trim().trim_start_matches('#').trim()).find(|line| !words::is_blank(line))?;
    let short = cut(line);
    Some(if short.len() < line.len() { format!("{short}...") } else { short.into() })
}

fn cut(line: &str) -> &str {
    let Some((end, _)) = line.char_indices().nth(LONGEST) else { return line };
    let words = line[..end].rfind(' ').filter(|space| *space > end / 2);
    line[..words.unwrap_or(end)].trim_end()
}

/// Names a conversation in a moment, if its row says that this is still to do.
pub fn consider(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    // Without an agent that can, the first words stay.
    if let Some(job) = due(tx, thread)?
        && writer(tx.app, tx, Some(&job.thread))?.is_some()
    {
        tx.then(move |app| follow(app, thread));
    }
    Ok(())
}

/// Goes on with what the last core had yet to name.
pub fn recover(app: &'static App) -> Result<()> {
    app.write(|tx| {
        let unnamed = tx.all(UNNAMED, [], |row| row.get(0))?;
        for thread in unnamed {
            // There is nothing to read yet in one whose words are to come.
            if !import::is_coming(tx, thread)? {
                consider(tx, thread)?;
            }
        }
        Ok(())
    })
}

struct Job {
    thread: Thread,
    first: TurnId,
    /// Before there is an answer to learn from.
    initial: bool,
}

fn due(db: &Db, thread: ThreadId) -> Result<Option<Job>> {
    let Some(thread) = db.find::<Thread>(thread)? else { return Ok(None) };
    let Some(state) = thread.title_state.filter(|state| state.needs_refinement) else { return Ok(None) };
    if thread.archived || thread.title_source == TitleSource::User {
        return Ok(None);
    }
    let asked = "WHERE thread = ?1 AND data ->> '$.execution.operation' IS NULL ORDER BY queued, rowid LIMIT 2";
    let turns = db.rows::<Turn>(asked, [thread.id])?;
    let Some(first) = turns.first() else { return Ok(None) };
    let initial = match first.status {
        TurnStatus::Done if turns.len() == 1 => false,
        TurnStatus::Queued => return Ok(None),
        _ if state.version == 1 => true,
        _ => return Ok(None),
    };
    Ok(Some(Job { first: first.id, thread, initial }))
}

/// One at a time in a conversation, for as long as there is something to do.
fn follow(app: &'static App, thread: ThreadId) {
    if !app.naming.lock().insert((thread, false)) {
        return;
    }
    host::task::spawn(async move {
        loop {
            // Under the lock: what comes later finds nobody at it, and starts another.
            let job = {
                let mut naming = app.naming.lock();
                let job = app.read(|view| due(view, thread));
                if !matches!(job, Ok(Some(_))) {
                    naming.remove(&(thread, false));
                }
                job
            };
            let Ok(Some(job)) = job else { return };
            if let Err(error) = name(app, job).await {
                app.naming.lock().remove(&(thread, false));
                return log!("{thread}: could not be named: {error:?}");
            }
        }
    });
}

async fn name(app: &'static App, job: Job) -> Result<()> {
    let (before, initial) = (job.thread.clone(), job.initial);
    // What the answer could not name either is left for the next core to try, as its row says.
    let said = if initial { write_or(app, job, None).await } else { write(app, job).await? };
    app.write(|tx| save(tx, &before, said, initial)).map(drop)
}

/// A person asks for another name. It may replace one they wrote before, never one they write meanwhile.
pub async fn retitle(ctx: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Json<Thread>> {
    let app = ctx.app;
    let (thread, first, prompt) = app.read(|view| {
        let thread = view.get::<Thread>(thread_id)?;
        let first =
            "SELECT seq, turn FROM messages WHERE thread = ?1 AND data ->> 'role' = 'user' ORDER BY seq LIMIT 1";
        let first = view.all(first, [thread_id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, TurnId>(1)?)))?;
        let Some((seq, turn)) = first.into_iter().next() else {
            refuse!(
                { "says": "title-empty", "threadId": thread_id },
                "this thread has no prompt to write a title from"
            );
        };
        Ok((thread, turn, messages::said(view, seq)?.0))
    })?;
    // The automatic name may be on its way as well: the one that comes last finds the other and leaves it.
    if !app.naming.lock().insert((thread_id, true)) {
        refuse!({ "says": "title-busy", "threadId": thread_id }, "a title is already being written for this thread");
    }
    let said = write_or(app, Job { thread: thread.clone(), first, initial: false }, from_prompt(&prompt)).await;
    app.naming.lock().remove(&(thread_id, true));
    app.write(|tx| save(tx, &thread, said, false))
}

fn save(tx: &mut Tx, before: &Thread, said: Said, initial: bool) -> Result<Json<Thread>> {
    let is_same = is_same(&tx.get(before.id)?, before);
    threads::edit(tx, before.id, |thread| {
        if !is_same {
            return;
        }
        let known = said.title != UNTITLED;
        if known {
            (thread.title, thread.title_source) = (said.title, said.source);
        }
        thread.title_state = Some(TitleState {
            version: thread.title_state.map_or(0, |state| state.version) + 1,
            needs_refinement: initial && (said.needs_refinement || !known),
        });
    })
}

/// Nobody named it since, not even with the same words.
fn is_same(now: &Thread, before: &Thread) -> bool {
    let of =
        |thread: &Thread| (thread.title.clone(), thread.title_source, thread.title_state, thread.session_generation);
    of(now) == of(before)
}

/// The name a model finds, or this one if none can.
async fn write_or(app: &'static App, job: Job, instead: Option<String>) -> Said {
    let thread = job.thread.id;
    write(app, job).await.unwrap_or_else(|error| {
        log!("{thread}: no title: {}", error.problem().message);
        let title = instead.unwrap_or_else(|| UNTITLED.into());
        Said { title, source: TitleSource::Prompt, needs_refinement: false, branch: None }
    })
}

/// Asks the model for a name, and gives the branch its own on the way.
async fn write(app: &'static App, Job { thread, first, initial }: Job) -> Result<Said> {
    let (writer, prompt) = app.read(|view| {
        let Some(writer) = writer(app, view, Some(&thread))? else {
            refuse!({ "says": "title-nobody" }, "no agent here writes titles")
        };
        let (asked, files) = messages::prompt_of(view, first)?;
        let answer = if initial { String::new() } else { messages::texts(view, first)?.join("\n\n") };
        let text = request(&asked, &answer, initial, thread.branch_naming_pending);
        let attachments = if writer.provider.can("images") { for_agent(app, view, files)? } else { vec![] };
        Ok((writer, Prompt { text, attachments, ..Prompt::default() }))
    })?;
    let mut pauses = PAUSES.into_iter();
    let said = loop {
        let (model, effort) = (writer.model.clone(), writer.effort.clone());
        let question = Question { account: writer.account, model, effort, prompt: prompt.clone(), limit: LIMIT };
        let said = ask(app, question).await.and_then(|answer| match read(&answer) {
            Some(said) => Ok(said),
            None => {
                refuse!(
                    { "says": "title-odd", "name": writer.provider.name },
                    "{} wrote no usable title",
                    writer.provider.name
                )
            }
        });
        match said {
            Ok(said) => break said,
            Err(error) => match pauses.next() {
                Some(pause) => sleep(pause).await,
                None => return Err(error),
            },
        }
    };
    if let (true, Some(branch), Some(slug)) = (thread.branch_naming_pending, &thread.branch, &said.branch)
        && let Err(error) = worktrees::name_branch(app, &thread, branch, slug).await
    {
        // The conversation has its name all the same.
        log!("{}: its branch stays as it is called: {}", thread.id, error.problem().message);
    }
    Ok(said)
}

pub struct Writer {
    provider: Arc<Provider>,
    pub account: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// The one the settings choose, else a small model of the conversation's own account, else the one it runs on. Another
/// account of the same agent may be somebody else's: it never reads the conversation. What is of no conversation goes
/// to whoever is signed in.
pub fn writer(app: &App, db: &Db, thread: Option<&Thread>) -> Result<Option<Writer>> {
    let chosen = settings(db)?.title_model.map(|chosen| (chosen.provider_id.0, Some(chosen.model.0)));
    let own = thread.map(|thread| (thread.provider_id.clone(), None));
    for (provider, model) in chosen.into_iter().chain(own) {
        let account = match thread.filter(|thread| thread.provider_id == provider) {
            Some(thread) => db
                .find::<Account>(thread.account_id)?
                .filter(|account| account.status != AccountStatus::Unauthenticated),
            None => signed_in(db)?.into_iter().find(|account| account.provider_id == provider),
        };
        if let Some(account) = account
            && let Some(mut writer) = writer_with(app, db, &account, model)?
        {
            // The own model of an agent that has no small one may be of a company the person has no account at.
            writer.model = writer.model.or_else(|| thread.and_then(|thread| thread.model.clone()));
            return Ok(Some(writer));
        }
    }
    if thread.is_none() {
        for account in signed_in(db)? {
            if let Some(writer) = writer_with(app, db, &account, None)?
                // The test agent writes only what it is told to.
                && writer.provider.protocol != Some(Protocol::Echo)
            {
                return Ok(Some(writer));
            }
        }
    }
    Ok(None)
}

fn signed_in(db: &Db) -> Result<Vec<Account>> {
    db.rows::<Account>("WHERE data ->> 'status' = 'ok' ORDER BY rowid", [])
}

fn writer_with(app: &App, db: &Db, account: &Account, model: Option<String>) -> Result<Option<Writer>> {
    let Ok(provider) = app.providers.get(&account.provider_id) else { return Ok(None) };
    let Some(protocol) = provider.runnable().ok().map(|(protocol, _)| protocol).filter(|it| it.answers_bare()) else {
        return Ok(None);
    };
    let model = match model {
        Some(model) => Some(model),
        None => small::model(db, &provider, protocol, account.id)?,
    };
    let effort = matches!(protocol, Protocol::Codex | Protocol::Pi).then(|| "low".into());
    Ok(Some(Writer { provider, account: account.id, model, effort }))
}

fn request(prompt: &str, answer: &str, initial: bool, with_branch: bool) -> String {
    let shape = if with_branch {
        "Return JSON: title (string), needsRefinement (boolean), branch (string). Branch: 2 to 5 lowercase English task \
         words joined by hyphens, max 40 characters, no prefix or other punctuation."
    } else {
        "Return JSON with keys title (string) and needsRefinement (boolean)."
    };
    let vague = if initial {
        "Set needsRefinement to true only when the subject is still unknown, e.g. \"fix this\", an unresolved link or an \
         unexplained attachment. Otherwise set it to false."
    } else {
        "Use the answer to resolve a vague subject. Set needsRefinement to false."
    };
    let answer = if answer.is_empty() { "(no text)".into() } else { ends(answer) };
    format!(
        "Title the user's subject and goal in 2 to 6 words, under 40 characters, in their language. No quotes, emoji or \
         final period. Use the assistant only to identify an unnamed subject.\n{shape}\n{vague}\n\n<user>\n{}\n</user>\n\n\
         <assistant>\n{answer}\n</assistant>",
        ends(prompt)
    )
}

/// The subject is at the start of a long text, what it comes to at its end.
fn ends(text: &str) -> String {
    if text.len() <= SHOWN {
        return text.into();
    }
    let (start, end) = (text.floor_char_boundary(SHOWN / 2), text.ceil_char_boundary(text.len() - SHOWN / 2));
    format!("{}\n[cut]\n{}", &text[..start], &text[end..])
}

#[derive(Debug, PartialEq)]
struct Said {
    title: String,
    source: TitleSource,
    needs_refinement: bool,
    branch: Option<String>,
}

/// What a model answered: the JSON it was asked for, in a block or not, or just a title.
fn read(answer: &str) -> Option<Said> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        title: String,
        #[serde(default)]
        needs_refinement: bool,
        #[serde(default)]
        branch: Value,
    }
    let text = block(answer)?;
    let Answer { title, needs_refinement, branch } = if text.starts_with('{') {
        serde_json::from_str(&text).ok()?
    } else {
        Answer { title: text, needs_refinement: false, branch: Value::Null }
    };
    let branch = branch.as_str().filter(|name| {
        let is_word =
            |word: &str| !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        name.len() <= 40 && name.split('-').all(is_word)
    });
    Some(Said { title: clean(&title)?, source: TitleSource::Agent, needs_refinement, branch: branch.map(Into::into) })
}

/// What stands in the first whole block of code, or all of a text that has none. A block that never ends says nothing.
pub fn block(text: &str) -> Option<String> {
    let mut lines = text.trim().lines().map(str::trim);
    let is_fence = |line: &&str| line.starts_with("```") || line.starts_with("~~~");
    let Some(fence) = lines.clone().find(is_fence) else { return Some(text.trim().into()) };
    let inside: Vec<_> = lines.by_ref().skip_while(|line| *line != fence).skip(1).collect();
    let end = inside.iter().position(|line| *line == &fence[..3])?;
    Some(inside[..end].join("\n").trim().into())
}

fn clean(title: &str) -> Option<String> {
    let line = title.lines().map(str::trim).find(|line| !line.is_empty())?;
    let line = if line.get(..6).is_some_and(|start| start.eq_ignore_ascii_case("title:")) { &line[6..] } else { line };
    let line = line.trim().trim_matches(['"', '\'', '`', '*', '_', '“', '”', '‘', '’']).trim_end_matches('.').trim();
    Some(cut(line).to_string()).filter(|title| !words::is_blank(title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_gives_a_line_cut_between_words() {
        assert_eq!(from_prompt("\n  ## Fix the login \nmore").as_deref(), Some("Fix the login"));
        assert_eq!(from_prompt(&"word ".repeat(40)).unwrap(), format!("{}...", "word ".repeat(11) + "word"));
        assert_eq!(from_prompt(&"é".repeat(200)).unwrap().chars().count(), 63);
        assert_eq!(from_prompt(" \n#"), None);
        assert_eq!(from_prompt("\u{200b}\u{feff}\nFix it").as_deref(), Some("Fix it"));
    }

    #[test]
    fn a_model_answers_in_many_ways() {
        let said = |answer: &str| read(answer).map(|said| (said.title, said.needs_refinement, said.branch));
        let login = |vague, branch: Option<&str>| Some(("Login".to_string(), vague, branch.map(String::from)));
        assert_eq!(
            said(r#"{"title":"Login","needsRefinement":true,"branch":"fix-login"}"#),
            login(true, Some("fix-login"))
        );
        assert_eq!(said("Here:\n```json\n{\"title\":\"\\\"Login.\\\"\"}\n```\nDone."), said("Title: Login."));
        assert_eq!(said(r#"{"title":"Login","branch":"Fix login"}"#), login(false, None));
        for nothing in ["", "```json\n{\"title\":\"Login\"}", r#"{"title":3}"#, r#"{"title":"Login"#, "\"\""] {
            assert_eq!(said(nothing), None, "{nothing}");
        }
    }
}
