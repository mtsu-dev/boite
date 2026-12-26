//! What conversations wait for: `questions`, `answer`, `permissions`, `allow`, `deny`.

use crate::{
    ask,
    boite::{Boite, Said},
    rows,
    thread::{Target, target},
    usage,
};
use anyhow::{Context, Result};
use api::{
    messages::Decision,
    permissions::{self, Permission},
    questions::{self, Question, QuestionAnswer, QuestionOption, Skip, SkipParams},
    residents::{Answer, AnswerParams, Detail, List, ListParams, Read, ReadParams, Row, View, Viewed},
    threads::{AboutParams, ThreadParams},
};
use futures_util::future::join_all;
use serde::Serialize;
use serde_json::{Value, json};

/// What waits, each with its machine where that is another one, and the machines that did not answer.
struct Waiting<T> {
    items: Vec<(Option<String>, T)>,
    unavailable: Vec<String>,
}

impl<T: Serialize> Waiting<T> {
    fn here(items: Vec<T>) -> Self {
        Self { items: items.into_iter().map(|item| (None, item)).collect(), unavailable: vec![] }
    }

    /// `all` names the list where it is of every conversation of a mochi: what could not be read is told with it.
    fn said(&self, all: Option<&str>, none: &str, line: impl Fn(&T, Option<&String>) -> Vec<String>) -> Result<Said> {
        let mut lines: Vec<_> = self.items.iter().flat_map(|(machine, item)| line(item, machine.as_ref())).collect();
        if lines.is_empty() {
            lines.push(none.into());
        }
        lines.extend(self.unavailable.iter().map(|why| format!("unavailable: {why}")));
        let items = self.items.iter().map(|(machine, item)| named(machine.as_ref(), item)).collect::<Value>();
        match all {
            Some(name) => Said::new(lines, &json!({ name: items, "unavailable": self.unavailable })),
            None => Said::new(lines, &items),
        }
    }
}

/// What waits in a conversation of another machine carries `<machine>/` before the id of that, as its line does.
pub fn named(machine: Option<&String>, item: &impl Serialize) -> Value {
    let mut item = api::to_value(item).expect("a record serialises");
    if let (Some(machine), Some(id)) = (machine, item["threadId"].as_str()) {
        item["threadId"] = json!(format!("{machine}/{id}"));
    }
    item
}

async fn detail(boite: &Boite, Target { id, machine }: Target) -> Result<Detail> {
    boite.call::<Read>(ReadParams { thread_id: boite.thread()?, target: id, machine }).await
}

/// What a mochi may answer or tell of, in each of its projects and on each of their machines.
async fn of_mochi(boite: &Boite, waits: fn(&Row) -> bool) -> Result<(Vec<Detail>, Vec<String>)> {
    let thread_id = boite.thread()?;
    let Viewed { projects, started, .. } = boite.call::<View>(ThreadParams { thread_id }).await?;
    let list = |machine| boite.call::<List>(ListParams { thread_id, project: None, archived: None, machine });
    // Another agent has the refusal of this one. The mochi of the contacts has what it started instead.
    let is_here = projects.is_empty() || projects.iter().any(|project| project.machine.is_none());
    let mut found = if started.is_none() && is_here { list(None).await? } else { vec![] };
    let mut machines: Vec<_> = projects.into_iter().filter_map(|project| project.machine).collect();
    machines.sort();
    machines.dedup();
    let mut unavailable = vec![];
    for answer in join_all(machines.into_iter().map(|machine| list(Some(machine)))).await {
        match answer {
            Ok(rows) => found.extend(rows),
            Err(error) => unavailable.push(error.to_string()),
        }
    }
    let started = started.unwrap_or_default().into_iter().map(|id| Target { id, machine: None });
    let rows = found.into_iter().filter(waits).map(|row| Target { id: row.id, machine: row.machine });
    let read = started.chain(rows).map(|target| async {
        let is_away = target.machine.is_some();
        detail(boite, target).await.map_err(|error| is_away.then(|| error.to_string()))
    });
    let mut details = vec![];
    for answer in join_all(read).await {
        match answer {
            Ok(detail) => details.push(detail),
            // One of this machine may have gone meanwhile.
            Err(why) => unavailable.extend(why.filter(|why| !unavailable.contains(why))),
        }
    }
    Ok((details, unavailable))
}

async fn asked(boite: &Boite, typed: Option<&str>) -> Result<Waiting<Question>> {
    let list = |thread_id| boite.call::<questions::List>(AboutParams { thread_id });
    let named = typed.map(|typed| target(boite, typed)).transpose()?;
    Ok(match named {
        Some(Target { id, machine: None }) if boite.is_owner() || boite.agent == Some(id) => {
            Waiting::here(list(Some(id)).await?)
        }
        Some(Target { id, machine }) => {
            let found = detail(boite, Target { id, machine: machine.clone() }).await?;
            let items = found.questions.into_iter().map(|question| (machine.clone(), question)).collect();
            Waiting { items, unavailable: vec![] }
        }
        None if boite.is_owner() => Waiting::here(list(None).await?),
        None => {
            let (details, unavailable) = of_mochi(boite, |row| row.questions > 0).await?;
            let of = |Detail { thread, questions, .. }: Detail| {
                questions.into_iter().map(move |question| (thread.machine.clone(), question))
            };
            Waiting { items: details.into_iter().flat_map(of).collect(), unavailable }
        }
    })
}

pub async fn questions(boite: Boite) -> Result<Said> {
    let typed = boite.args.words.first().map(String::as_str);
    let all = (typed.is_none() && !boite.is_owner()).then_some("questions");
    asked(&boite, typed).await?.said(all, "questions: none", ask::lines)
}

pub async fn permissions(boite: Boite) -> Result<Said> {
    let typed = boite.args.words.first().map(String::as_str);
    let line = |asked: &Permission, machine: Option<&String>| vec![rows::permission(asked, machine)];
    let named = typed.map(|typed| target(&boite, typed)).transpose()?;
    let waiting = match named {
        _ if boite.is_owner() => {
            let about = AboutParams { thread_id: named.map(|target| target.id) };
            Waiting::here(boite.call::<permissions::List>(about).await?)
        }
        Some(Target { id, machine }) => {
            let found = detail(&boite, Target { id, machine: machine.clone() }).await?;
            let items = found.permissions.into_iter().map(|asked| (machine.clone(), asked)).collect();
            Waiting { items, unavailable: vec![] }
        }
        None => {
            let (details, unavailable) = of_mochi(&boite, |row| row.permissions > 0).await?;
            let of = |Detail { thread, permissions, .. }: Detail| {
                permissions.into_iter().map(move |asked| (thread.machine.clone(), asked))
            };
            let waiting = Waiting { items: details.into_iter().flat_map(of).collect(), unavailable };
            return waiting.said(Some("permissions"), "permissions: none", line);
        }
    };
    waiting.said(None, "permissions: none", line)
}

pub async fn allow(boite: Boite) -> Result<Said> {
    decide(&boite, Decision::Allow, "allowed").await
}

pub async fn deny(boite: Boite) -> Result<Said> {
    decide(&boite, Decision::Deny, "denied").await
}

async fn decide(boite: &Boite, decision: Decision, said: &str) -> Result<Said> {
    let (typed, id) = (boite.word(0, "a thread id")?, boite.word(1, "a request id (boite permissions lists them)")?);
    boite.owner_only("deciding a tool permission")?;
    let thread_id = Some(target(boite, typed)?.id);
    let waiting = boite.call::<permissions::List>(AboutParams { thread_id }).await?;
    let asked = waiting.iter().find(|asked| asked.id.to_string() == id);
    let request_id = asked.with_context(|| format!("no pending permission {id} in {typed}"))?.id;
    let answer = permissions::AnswerParams { request_id, decision, always: false, scope: None };
    let done = boite.call::<permissions::Answer>(answer).await?;
    Said::new([format!("{said}: {id}")], &done)
}

pub async fn answer(boite: Boite) -> Result<Said> {
    let (typed, id) = (boite.word(0, "a thread id")?, boite.word(1, "a question id (boite questions lists them)")?);
    let waiting = asked(&boite, Some(typed)).await?.items;
    let question = waiting.iter().find(|(_, question)| question.id.to_string() == id);
    let (_, question) = question.with_context(|| format!("no pending question {id} in {typed}"))?;
    let (skip, note) = (boite.args.has("--skip"), boite.args.own("--text"));
    let answer = match (skip, boite.args.words.get(2..).unwrap_or_default()) {
        (true, _) if note.is_some() => usage!("answer --skip takes no --text"),
        (true, _) => QuestionAnswer::default(),
        (false, []) if note.is_none() => usage!("answer needs option ids, labels or text after the question id"),
        (false, words) => chosen(question, words, note)?,
    };
    let (question_id, Target { id: thread_id, machine }) = (question.id, target(&boite, typed)?);
    if !boite.is_owner() {
        let on = ReadParams { thread_id: boite.thread()?, target: thread_id, machine };
        let QuestionAnswer { option_ids, text, .. } = answer.clone();
        let params = AnswerParams { on, question_id, option_ids, text, skip: skip.then_some(true) };
        boite.call::<Answer>(params).await?;
    } else if skip {
        boite.call::<Skip>(SkipParams { thread_id, question_id }).await?;
    } else {
        let given = questions::AnswerParams::new(thread_id, question_id, answer.clone());
        boite.call::<questions::Answer>(given).await?;
    }
    if skip {
        return Said::new([format!("skipped: {id}")], &json!({ "ok": true }));
    }
    let mut done = json!(answer);
    done["ok"] = json!(true);
    Said::new([format!("answered: {id}")], &done)
}

/// Options by their ids or their labels, or else a text of its own. `note` is a text that goes with them.
fn chosen(question: &Question, words: &[String], note: Option<String>) -> Result<QuestionAnswer> {
    let (id, takes_text) = (question.id, question.allow_text);
    if note.is_some() && !takes_text {
        usage!("question {id} does not accept text");
    }
    let find = |word: &str| {
        let is_it = |one: &&QuestionOption| one.id == word || one.label.to_lowercase() == word.to_lowercase();
        question.options.iter().find(is_it).map(|option| option.id.clone())
    };
    let whole = words.join(" ");
    if !words.is_empty() && !question.options.is_empty() {
        let each = words.iter().map(|word| find(word)).collect::<Option<Vec<_>>>();
        if each.as_ref().is_some_and(|ids| ids.len() > 1) && !question.multiple {
            usage!("question {id} takes one option");
        }
        if let Some(option_ids) = each.or_else(|| find(&whole).map(|id| vec![id])) {
            return Ok(QuestionAnswer { option_ids, text: note, ..QuestionAnswer::default() });
        }
        if !takes_text {
            let known: Vec<_> = question.options.iter().map(|option| option.id.as_str()).collect();
            usage!("question {id} expects {}", known.join(", "));
        }
    }
    if note.is_some() && !words.is_empty() {
        usage!("answer --text expects only option ids or labels before the note");
    }
    Ok(QuestionAnswer { text: Some(note.unwrap_or(whole)), ..QuestionAnswer::default() })
}
