//! The packs, for whoever looks into what was done: the owner, and an agent that they asked.

use super::{
    Folder,
    contents::{self, records, written},
    folders,
    kinds::kinds,
    pack::{blank, weight},
    packed,
};
use crate::{
    App, attachments,
    error::{Error, Result},
    order,
    router::{Ctx, Routes},
};
use api::{
    Time,
    transcripts::{Failure, Failures, FailuresParams, List, ListParams, Open, OpenParams, Packed, Page, Record},
};
use serde_json::{Value, json};
use std::cmp::Reverse;

/// The most that one page holds, in records and in bytes. One record is a page, whatever it weighs.
const MOST: usize = 500;
const HEAVIEST: usize = 256 << 10;

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx: Ctx, asked| attachments::in_background(move || list(ctx.app, &asked)));
    routes.call::<Failures, _>(|ctx: Ctx, asked| attachments::in_background(move || failures(ctx.app, &asked)));
    routes.call::<Open, _>(|ctx: Ctx, asked| attachments::in_background(move || page(ctx.app, &asked)));
}

fn list(app: &App, asked: &ListParams) -> Result<Vec<Packed>> {
    let query = asked.query.as_deref().unwrap_or_default();
    let has = finds(query);
    let known = folders(app).into_iter().map(|folder| {
        let (name, Folder { about, files, .. }) = (folder.name(), folder);
        let (text, time) = (|text: String| Some(text).filter(|text| !text.is_empty()), |at| Some(at).filter(is_known));
        Packed {
            thread_id: name,
            title: about.title,
            project_path: text(about.cwd),
            provider: text(about.provider),
            model: about.model,
            created_at: time(about.created_at),
            updated_at: time(about.updated_at),
            deleted_at: about.deleted_at,
            compacted_at: about.packed_at,
            sessions: about.sessions.len(),
            records: about.sessions.iter().map(|session| session.records).sum(),
            bytes: weight(&files),
            failures: about.failures,
        }
    });
    let is_asked =
        |one: &Packed| has(&one.title) || one.project_path.as_deref().is_some_and(&has) || one.thread_id == query;
    let mut found = known.filter(|one| one.sessions > 0 && is_asked(one)).collect::<Vec<_>>();
    order::by_key(&mut found, |one| Reverse(one.updated_at.unwrap_or(one.compacted_at)));
    found.truncate(asked.limit.unwrap_or(50).clamp(1, 500));
    Ok(found)
}

fn failures(app: &App, asked: &FailuresParams) -> Result<Vec<Failure>> {
    let folders = match &asked.conversation {
        Some(name) => folder(app, name).into_iter().collect(),
        None => folders(app),
    };
    let has = finds(asked.query.as_deref().unwrap_or_default());
    let all =
        folders.iter().filter(|folder| folder.about.failures > 0).flat_map(|folder| contents::failures(&folder.path));
    let is_asked = |one: &Failure| has(&one.text) || has(&one.kind) || one.tool.as_deref().is_some_and(&has);
    let mut found = all.filter(is_asked).collect::<Vec<_>>();
    order::by_key(&mut found, |one| Reverse(one.at));
    found.truncate(asked.limit.unwrap_or(100).clamp(1, 1000));
    Ok(found)
}

fn page(app: &App, asked: &OpenParams) -> Result<Page> {
    if asked.conversation.is_empty() {
        let why = "conversation: expected the id of one that is packed; transcripts.list has them";
        return Err(Error::Because(why.into(), json!({ "field": "conversation" })));
    }
    let folder = folder(app, &asked.conversation);
    let known = folder.as_ref().map_or(&[][..], |folder| &folder.about.sessions);
    let sessions = known.iter().map(|session| session.id.clone()).collect::<Vec<_>>();
    let place = match &asked.session_id {
        Some(id) => sessions.iter().position(|known| known == id).ok_or_else(|| {
            let why = format!("{} has no session {id} that is packed.", asked.conversation);
            Error::Because(why, json!({ "field": "sessionId", "expected": sessions }))
        })?,
        None => 0,
    };
    let (Some(folder), Some(session)) = (&folder, known.get(place)) else { return Ok(Page::default()) };
    let mut page = Page { session_id: Some(session.id.clone()), sessions, ..Page::default() };
    let (wanted, has) = (asked.kinds.as_deref().unwrap_or_default(), finds(asked.query.as_deref().unwrap_or_default()));
    let is_kind =
        |record: &Value| wanted.is_empty() || kinds(record).iter().any(|kind| wanted.iter().any(|want| want == kind));
    let (most, mut bytes) = (asked.limit.unwrap_or(100).clamp(1, MOST), 0);
    for (line, record) in records(&folder.path.join(&session.file))? {
        let Some(mut record) = record.filter(|record| line > asked.after.unwrap_or(0) && is_kind(record)) else {
            continue;
        };
        // Whoever reads this reads words.
        blank(&mut record);
        let text = record.to_string();
        if !has(&text) {
            continue;
        }
        bytes += text.len();
        if page.records.len() == most || (bytes > HEAVIEST && !page.records.is_empty()) {
            page.next = page.records.last().map(|record| record.line);
            break;
        }
        // Each writer has its own name for the time, and some have none.
        let at = written(&record).filter(|_| record["t"].is_null());
        if let (Some(at), Some(record)) = (at, record.as_object_mut()) {
            record.insert("t".into(), at.0.into());
        }
        page.records.push(Record { line, record });
    }
    Ok(page)
}

/// The pack with this name. What names a folder elsewhere names none.
fn folder(app: &App, name: &str) -> Option<Folder> {
    let is_name = !name.contains(['/', '\\', ':']) && !name.starts_with('.');
    is_name.then(|| Folder::at(packed(app).join(name))).flatten()
}

fn finds(query: &str) -> impl Fn(&str) -> bool {
    let query = query.to_lowercase();
    move |text| text.to_lowercase().contains(&query)
}

fn is_known(at: &Time) -> bool {
    *at != Time::default()
}

impl Folder {
    fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
}
