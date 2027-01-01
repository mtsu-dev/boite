//! What a person answers a card with: checked against what the card offers, its files kept for the agent to open.

use super::{Held, told};
use crate::{
    App, attachments,
    error::{Result, refuse},
    origin,
    store::Tx,
};
use agents::Prompt;
use api::{
    Done, QuestionId, ThreadId,
    messages::{Attachment, Kind},
    questions::{AnswerParams, AnsweredFile, Question, QuestionAnswer},
};
use std::collections::HashSet;

/// The card that a person answers or skips, which they say the conversation of.
pub fn named(tx: &Tx, thread: ThreadId, question: QuestionId) -> Result<Question> {
    let asked = tx.get::<Held<Question>>(question)?.asked;
    let expected = asked.thread_id;
    if expected != thread {
        refuse!(
            { "questionId": question, "threadId": thread, "expected": expected },
            "the question belongs to another thread"
        );
    }
    Ok(asked)
}

/// Files take a while to write: they are, before the answer is.
pub fn keep_files(app: &'static App, given: &mut AnswerParams) -> Result<()> {
    attachments::settle(app, &mut given.attachments, &[])
}

pub fn answer(tx: &mut Tx, given: AnswerParams) -> Result<Done> {
    let AnswerParams { thread_id, question_id, mut answer, attachments } = given;
    let asked = named(tx, thread_id, question_id)?;
    check(&asked, &answer, &attachments)?;
    if asked.decision.is_some() && answer.option_ids == ["go"] && origin::script(tx).is_some() {
        refuse!("a script gives no Go: only the user does, in Boite or with boite answer in a terminal");
    }
    if attachments.is_empty() {
        return super::answer(tx, question_id, Some(answer));
    }
    let list = attachments.iter().map(|file| {
        let mut parts = file.data.split(':').skip(1);
        AnsweredFile {
            upload_id: parts.next().map(Into::into),
            kind: file.kind,
            mime_type: file.mime_type.clone(),
            name: file.name.clone(),
            bytes: parts.next().and_then(|bytes| bytes.parse().ok()).unwrap_or_default(),
        }
    });
    answer.attachments = Some(list.collect());
    let ids = attachments.iter().map(|file| attachments::id_in(&file.data)).collect::<HashSet<_>>();
    attachments::hold_all(tx, &format!("answer/{question_id}/{thread_id}"), &ids)?;
    // The answer of a card is only words, so an image is a file to open as any other.
    let files = attachments.iter().map(|file| Attachment { kind: Kind::File, ..file.clone() }).collect();
    let files = attachments::for_agent(tx.app, tx, files)?;
    let text = answer.text.clone().unwrap_or_default();
    let (text, _) = Prompt { text, attachments: files, ..Prompt::default() }.split();
    let told_to_agent = QuestionAnswer { text: Some(text.trim_start().into()), ..answer.clone() };
    told(tx, question_id, Some(answer), Some(told_to_agent))
}

fn check(asked: &Question, given: &QuestionAnswer, files: &[Attachment]) -> Result<()> {
    let (question, chosen) = (asked.id, &given.option_ids);
    let offered = asked.options.iter().map(|option| &option.id).collect::<Vec<_>>();
    let unknown = chosen.iter().filter(|id| !offered.contains(id)).collect::<Vec<_>>();
    if !unknown.is_empty() {
        refuse!(
            { "questionId": question, "unknown": unknown, "expected": offered },
            "the question does not offer these options"
        );
    }
    if chosen.len() > 1 && !asked.multiple {
        refuse!({ "questionId": question, "optionIds": chosen }, "the question takes one option");
    }
    let has_text = given.text.as_ref().is_some_and(|text| !text.is_empty());
    let refused = match (has_text, !files.is_empty()) {
        (true, _) if !asked.allow_text => "the question takes no free text",
        (_, true) if !asked.allow_text => "the question takes no files",
        (false, false) if chosen.is_empty() => "an answer needs an option or some text",
        _ => return Ok(()),
    };
    refuse!({ "questionId": question }, "{refused}");
}
