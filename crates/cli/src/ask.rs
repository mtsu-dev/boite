//! `boite ask`: a question the agent does not wait for.

use crate::commands::{Boite, Said};
use anyhow::Result;
use api::{
    permissions::ListParams,
    questions::{Ask, AskParams, List, Question},
};

pub async fn ask(boite: Boite) -> Result<Said> {
    let (thread_id, text) = (boite.thread()?, boite.word(0, "a question")?.to_string());
    let (options, multiple) = (boite.args.words[1..].to_vec(), boite.args.has("--multiple"));
    let asked = boite.call::<Ask>(AskParams { thread_id, text, options, multiple }).await?;
    let next = "Keep working. The answer arrives as a message quoting the question; without one, go on with a sensible default.";
    Said::new([format!("asked: {}", asked.question_id), next.into()], &asked)
}

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let waiting = boite.call::<List>(ListParams { thread_id: Some(boite.thread()?) }).await?;
    if waiting.is_empty() {
        return Said::new(["questions: none".into()], &waiting);
    }
    Said::new(waiting.iter().flat_map(lines), &waiting)
}

pub fn lines(question: &Question) -> Vec<String> {
    let kind = match (question.options.is_empty(), question.multiple) {
        (true, _) => "free text",
        (_, true) => "several options",
        (_, false) => "one option",
    };
    let or_text = if question.allow_text && !question.options.is_empty() { ", or text" } else { "" };
    let first = format!("question {} ({}, {kind}{or_text}): {}", question.id, question.thread_id, question.text);
    let options = question.options.iter().map(|option| format!("  option {}: {}", option.id, option.label));
    [first].into_iter().chain(options).collect()
}
