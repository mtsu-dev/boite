//! `boite mochi`: what the agent of a mochi does with its memory, its open list, its routines and its desk.

pub mod mail;
pub mod triggers;

use crate::{
    boite::{Boite, Said, word},
    settings::{NEXT, reason, typed},
};
use anyhow::{Context, Result, bail};
use api::{
    Time,
    mochi_settings::{self, Reading, RequestParams, Setting},
    mochis::{
        self, Create, CreateAnswer, CreateParams, GetParams, NewSession, NewSessionParams, PutOnDesk, PutPicture,
        PutPictureParams, Selection, SetAvatar, SetAvatarParams, WatchParams, When, Who,
    },
    notebooks::{
        AddItem, AddItemParams, CloseItem, CloseItemParams, Hit, Item, ItemState, List, ListItems, ListItemsParams,
        ListTidies, Note, NoteParams, Placement, Read, ReadParams, Recall, RecallParams, Source, Speaker, TidyStatus,
        UndoParams, UndoTidy, UpdateItem, UpdateItemParams, Waits, Write, WriteParams,
    },
    remote::{Leave, LeaveParams},
    routines::{self, Checkpoints, CheckpointsParams, Noticed, Remove, Routine, RoutineParams},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{fs, path::Path};

fn who(boite: &Boite) -> Result<Who> {
    Ok(Who { thread_id: Some(boite.thread()?), agent_id: None })
}

/// The memory with the names of the notebooks, or one of these.
pub async fn memory(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let who = who(&boite)?;
    if let Some(name) = boite.args.value("--domain")? {
        let read = boite.call::<Read>(ReadParams { who, name }).await?;
        return Said::new([read.notebook.path.clone(), read.text.clone()], &read);
    }
    let brain = boite.call::<mochis::GetBrain>(who).await?;
    let shelf = boite.call::<List>(who).await?;
    let about = |about: &str| if about.is_empty() { String::new() } else { format!(": {about}") };
    let notebooks = shelf
        .notebooks
        .iter()
        .map(|one| format!("notebook {}, {} characters{}", one.name, one.characters, about(&one.about)));
    let lines: Vec<_> =
        [format!("{}/MEMORY.md", brain.path), brain.memory.clone()].into_iter().chain(notebooks).collect();
    let value = json!({ "path": brain.path, "text": brain.memory, "notebooks": shelf.notebooks });
    Said::new(lines, &value)
}

pub async fn remember(boite: Boite) -> Result<Said> {
    let (who, text) = (who(&boite)?, boite.rest(0, "the fact to note")?);
    let place = Placement { replace: boite.args.value("--replace")?, section: boite.args.value("--section")? };
    let about = boite.args.value("--about")?;
    if let Some(name) = boite.args.value("--domain")? {
        let noted = boite.call::<Write>(WriteParams { who, name, text, place, about }).await?;
        let new = if noted.created { "a new notebook, " } else { "" };
        let line = format!("noted in {new}{}, {} characters", noted.text.notebook.path, noted.text.notebook.characters);
        return Said::new([line], &noted);
    }
    if about.is_some() {
        bail!("--about says what a new notebook covers: name it with --domain");
    }
    let brain = boite.call::<Note>(NoteParams { who, text, place }).await?;
    Said::new([format!("noted in {}/MEMORY.md, {} characters", brain.path, brain.memory.chars().count())], &brain)
}

pub async fn recall(boite: Boite) -> Result<Said> {
    let query = boite.rest(0, "words to look for")?;
    let found =
        boite.call::<Recall>(RecallParams { who: who(&boite)?, query, limit: boite.args.value("--limit")? }).await?;
    let mut lines: Vec<_> = found.hits.iter().map(hit).collect();
    if lines.is_empty() {
        lines.push("nothing found, which proves nothing: try another word".into());
    }
    if found.more > 0 {
        lines.push(format!("{} more: --limit or more words", found.more));
    }
    Said::new(lines, &found)
}

fn hit(Hit { source, r#where, title, role, at, snippet, .. }: &Hit) -> String {
    let place = match source {
        Source::Notebook => format!("notebook {where}", where = r#where),
        Source::Archive => "older notes".into(),
        Source::Conversation if *role == Some(Speaker::User) => "earlier conversation (asked)".into(),
        Source::Conversation => "earlier conversation (you answered)".into(),
        Source::Desk => format!("desk thread {where} {}", json!(title), where = r#where),
    };
    format!("{} {place}: {snippet}", at.map_or("undated".into(), |at| at.iso()[..10].to_string()))
}

pub async fn open(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let waiting = boite.args.has("--waiting").then_some(true);
    let list = boite.call::<ListItems>(ListItemsParams { who: who(&boite)?, waiting }).await?;
    let mut lines = vec![list.path.clone()];
    lines.extend(list.items.iter().map(item));
    if list.items.is_empty() {
        lines.push(match (list.exists, waiting) {
            (false, _) => "no list yet: boite mochi open add <text> starts it".into(),
            (true, Some(_)) => "nothing waits for the user".into(),
            (true, None) => "the list is empty".into(),
        });
    }
    Said::new(lines, &list)
}

fn item(item: &Item) -> String {
    let Item { id, state, text, changed, due, blocked_by, see, stale, .. } = item;
    let state = match state {
        ItemState::Doing => "doing",
        ItemState::WaitsUser => "waits user",
        ItemState::WaitsOther => "waits other",
    };
    let mut line = format!("[{id}] {state}: {text} | changed {changed}");
    for (name, field) in [("due", due), ("blocked by", blocked_by), ("see", see)] {
        line += &field.as_ref().map(|field| format!(" | {name} {field}")).unwrap_or_default();
    }
    line + if stale.is_some() { " | stale" } else { "" }
}

pub async fn add_item(boite: Boite) -> Result<Said> {
    let text = boite.rest(0, "the text of the item")?;
    let waits = given(&boite, "--waits")?.map(|waits| waits.context("--waits takes user or other")).transpose()?;
    let asked = AddItemParams {
        who: who(&boite)?,
        text,
        waits: waits.map(|waits| person(&waits)).transpose()?,
        due: boite.args.value("--due")?,
        blocked_by: boite.args.value("--blocked")?,
        see: boite.args.value("--see")?,
    };
    let added = boite.call::<AddItem>(asked).await?;
    Said::new([format!("{}, {} items", item(&added.item), added.count)], &added)
}

/// `none` empties a field.
fn given(boite: &Boite, option: &str) -> Result<Option<Option<String>>> {
    Ok(boite.args.value::<String>(option)?.map(|value| Some(value).filter(|value| value != "none")))
}

fn person(waits: &str) -> Result<Waits> {
    match waits {
        "user" => Ok(Waits::User),
        "other" => Ok(Waits::Other),
        _ => bail!("--waits takes user, other or none, not {waits:?}"),
    }
}

pub async fn update_item(boite: Boite) -> Result<Said> {
    let id = boite.word(0, "an item id (boite mochi open lists them)")?.into();
    let waits = given(&boite, "--waits")?.map(|waits| waits.map(|waits| person(&waits)).transpose()).transpose()?;
    let asked = UpdateItemParams {
        who: who(&boite)?,
        id,
        text: boite.args.words.get(1).map(|_| boite.args.words[1..].join(" ")),
        waits,
        due: given(&boite, "--due")?,
        blocked_by: given(&boite, "--blocked")?,
        see: given(&boite, "--see")?,
    };
    let updated = boite.call::<UpdateItem>(asked).await?;
    Said::new([item(&updated.item)], &updated)
}

pub async fn close_item(boite: Boite) -> Result<Said> {
    let id = boite.word(0, "an item id (boite mochi open lists them)")?.into();
    let reason = boite.args.words.get(1).map(|_| boite.args.words[1..].join(" "));
    let closed = boite.call::<CloseItem>(CloseItemParams { who: who(&boite)?, id, reason }).await?;
    Said::new([format!("closed [{}], now in {}, {} left", closed.item.id, closed.archive, closed.count)], &closed)
}

async fn all(boite: &Boite) -> Result<Vec<Routine>> {
    let asked = GetParams { thread_id: Some(boite.thread()?), ..GetParams::default() };
    Ok(boite.call::<mochis::Get>(asked).await?.routines)
}

pub async fn routines(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let routines = all(&boite).await?;
    let lines = routines.iter().map(serde_json::to_string).collect::<Result<Vec<_>, _>>()?;
    Said::new(if lines.is_empty() { vec!["no routine".into()] } else { lines }, &routines)
}

/// What the last run of each routine apart left, or the last ones of one routine.
pub async fn checkpoints(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let routine_id = boite.args.words.first().map(|word| word.parse()).transpose();
    let routine_id = routine_id.ok().context("this is no routine id (boite mochi routines lists them)")?;
    let found = boite.call::<Checkpoints>(CheckpointsParams { who: who(&boite)?, routine_id }).await?;
    let lines = found.iter().map(|one| match &one.text {
        Some(text) => format!("{}\n{text}", one.path),
        None => {
            let outcome = if one.outcome == Noticed::Quiet { "quiet" } else { "finding" };
            let name = one.routine_name.as_deref().unwrap_or("a routine that is gone");
            format!("{}  {name}  {}  {outcome}  {}", one.routine_id, one.at.iso(), one.path)
        }
    });
    Said::new(if found.is_empty() { vec!["no checkpoint".into()] } else { lines.collect() }, &found)
}

/// What the last nights did to the memory.
pub async fn tidy(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let nights = boite.call::<ListTidies>(who(&boite)?).await?;
    let state = match (nights.running, nights.enabled) {
        (true, _) => "a tidy runs now",
        (false, true) => "the nightly tidy is on",
        (false, false) => "the nightly tidy is off",
    };
    let mut lines = vec![state.to_string()];
    for night in &nights.notes {
        let how = match (night.undone_at, night.status) {
            (Some(at), _) => format!("undone on {}", at.iso()),
            (None, TidyStatus::Done) => format!("wrote {}", night.files.join(", ")),
            (None, TidyStatus::Unchanged) => "changed nothing".into(),
            (None, TidyStatus::Error) => "failed".into(),
        };
        lines.push(format!("{} ({}), {how}\n{}", night.at.0, night.at.iso(), night.note));
    }
    Said::new(lines, &nights)
}

pub async fn undo_tidy(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let at = boite.args.words.first().map(|at| at.parse().map(Time)).transpose();
    let at = at.context("this is no time of a tidy (boite mochi tidy lists them)")?;
    let force = boite.args.has("--force").then_some(true);
    let undone = boite.call::<UndoTidy>(UndoParams { who: who(&boite)?, at, force }).await?;
    Said::new([format!("put back: {}", undone.restored.join(", "))], &undone)
}

/// Makes a routine, or changes the fields of one that are given.
pub async fn schedule(boite: Boite) -> Result<Said> {
    let typed = boite.rest(0, "a JSON object")?;
    let mut value: Map<String, Value> = serde_json::from_str(&typed).context("this needs a JSON object")?;
    let id = value.remove("id").map(serde_json::from_value).transpose().context("id: expected the id of a routine")?;
    let seen = value.remove("expectedRevision").and_then(|seen| seen.as_u64());
    let known = match id {
        Some(id) => {
            let mut routines = all(&boite).await?.into_iter();
            let known = routines.find(|routine| routine.id == id);
            Some(known.with_context(|| format!("no routine {id}; boite mochi routines lists yours"))?.revision)
        }
        None => None,
    };
    let asked = routines::SaveParams { id, expected_revision: seen.or(known), thread_id: Some(boite.thread()?), value };
    whole(&boite.call::<routines::Save>(asked).await?)
}

pub async fn unschedule(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let routine_id = boite.word(0, "a routine id (boite mochi routines lists them)")?.parse();
    let routine_id = routine_id.ok().context("this is no routine id (boite mochi routines lists them)")?;
    let removed = boite.call::<Remove>(RoutineParams { routine_id, thread_id: Some(boite.thread()?) }).await?;
    Said::new([if removed.removed { "removed" } else { "there was none" }.into()], &removed)
}

pub async fn watch(boite: Boite) -> Result<Said> {
    put_on_desk(boite, true).await
}

pub async fn unwatch(boite: Boite) -> Result<Said> {
    put_on_desk(boite, false).await
}

async fn put_on_desk(boite: Boite, watched: bool) -> Result<Said> {
    boite.no_more_than(1)?;
    let watch_thread_id = boite.word(0, "a thread id")?.parse().ok().context("this is no thread id")?;
    match boite.call::<PutOnDesk>(WatchParams { who: who(&boite)?, watch_thread_id, watched, machine: None }).await? {
        Some(watch) => whole(&watch),
        None => Said::new([format!("{watch_thread_id} is no longer on your desk")], &Value::Null),
    }
}

pub async fn notice(boite: Boite) -> Result<Said> {
    let (text, access) = (boite.rest(0, "the note")?, boite.args.value("--access")?);
    let left = boite.call::<Leave>(LeaveParams { thread_id: boite.thread()?, text, access }).await?;
    Said::new(left.notices.iter().map(|note| format!("left for {}", note.name)), &left)
}

pub async fn new_session(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let begun =
        boite.call::<NewSession>(NewSessionParams { who: who(&boite)?, note: boite.args.value("--note")? }).await?;
    let when = match begun.when {
        When::Done => "the next turn opens a fresh session",
        When::TurnEnd => "once this turn ends, the next one opens a fresh session",
    };
    Said::new([format!("{when}; memory, routines, desk, settings and the thread's history are kept")], &begun)
}

pub async fn create(boite: Boite) -> Result<Said> {
    let asked = CreateParams {
        thread_id: boite.thread()?,
        name: boite.rest(0, "a name")?,
        domain: boite.args.value("--domain")?,
        instructions: boite.args.value("--instructions")?,
        model: boite.args.value("--model")?,
        effort: boite.args.value("--effort")?,
        projects: None,
    };
    let answer = boite.call::<Create>(asked).await?;
    let lines = match &answer {
        CreateAnswer::Made(made) => {
            let Selection { provider_id, model, effort, .. } = &made.agent.own.selection;
            let effort = effort.as_ref().map(|effort| format!(" ({effort})")).unwrap_or_default();
            let mut lines = vec![
                format!("created: {} ({})", made.agent.own.name, made.agent.id),
                format!("route: {provider_id}/{}{effort}", model.as_deref().unwrap_or("default")),
            ];
            let own = made.thread_id;
            lines.extend(own.map(|own| format!("conversation: {own}; boite send {own} <text> writes to it")));
            lines
        }
        CreateAnswer::Asked(asked) => vec![
            format!("asked: {}", asked.question_id),
            "card: the owner approves or declines the mochi, which would have full access".into(),
            "Nothing is created yet: the setting agentBotCreation is \"ask\" on this machine. To create mochis without \
             a card, ask with: boite settings request agentBotCreation free --why <reason>"
                .into(),
            "Keep working. The outcome arrives as a message (approved, declined); without one, nothing was created."
                .into(),
        ],
    };
    Said::new(lines, &answer)
}

/// Its own, or those of the one that `--mochi` names.
fn about(boite: &Boite) -> Result<mochi_settings::ReadParams> {
    Ok(mochi_settings::ReadParams { thread_id: boite.thread()?, agent: boite.args.value("--mochi")? })
}

pub async fn settings(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let mut reading = boite.call::<mochi_settings::Read>(about(&boite)?).await?;
    if let Some(key) = boite.args.words.first() {
        reading.settings.retain(|setting| json!(setting.key) == **key);
        if reading.settings.is_empty() {
            bail!("a mochi has no setting {key}: boite settings mochi lists them");
        }
    }
    let line = |Setting { key, value, choices }: &Setting| {
        let choices = choices
            .iter()
            .flatten()
            .map(|one| if one.id == one.label { one.id.clone() } else { format!("{} ({})", one.label, one.id) });
        let choices = choices.collect::<Vec<_>>().join(", ");
        let choices = if choices.is_empty() { choices } else { format!(" | one of: {choices}") };
        format!("{} {value}{choices}", word(key))
    };
    let Reading { agent_id, agent_name, settings } = &reading;
    let lines = [format!("{agent_name} ({agent_id})")].into_iter().chain(settings.iter().map(line));
    Said::new(lines, &reading)
}

pub async fn request(boite: Boite) -> Result<Said> {
    let key = boite.word(0, "a setting: boite settings mochi lists them")?;
    let key = serde_json::from_value(json!(key)).with_context(|| format!("a mochi has no setting {key}"))?;
    let (value, reason) = (typed(&boite)?, reason(&boite)?);
    let asked = RequestParams { about: about(&boite)?, key, value, reason };
    let answer = boite.call::<mochi_settings::Request>(asked).await?;
    let mochi_settings::Ask { agent_name, key, value, previous, .. } = &answer.setting;
    let card = format!("change: {agent_name}'s {} {previous} -> {value}", word(key));
    Said::new([format!("requested: {}", answer.question_id), card, NEXT.into()], &answer)
}

pub async fn picture(boite: Boite) -> Result<Said> {
    let file = boite.rest(0, "an image file")?;
    let extension = Path::new(&file).extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let kind = if extension == "jpg" { "jpeg" } else { &extension };
    let bytes = fs::read(&file).with_context(|| format!("cannot read {file}"))?;
    let data_url = format!("data:image/{kind};base64,{}", BASE64_STANDARD.encode(bytes));
    let mochi_settings::ReadParams { thread_id, agent } = about(&boite)?;
    let picture = boite.call::<PutPicture>(PutPictureParams { data_url, thread_id: Some(thread_id) }).await?;
    let worn = boite.call::<SetAvatar>(SetAvatarParams { thread_id, agent, avatar: picture.avatar }).await?;
    Said::new([format!("{} wears {}", worn.own.name, worn.own.avatar)], &worn)
}

fn whole(value: &impl Serialize) -> Result<Said> {
    Said::new([serde_json::to_string(value)?], value)
}
