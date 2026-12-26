//! `boite ask`: a question the agent does not wait for.

use crate::{
    args::Args,
    boite::{Boite, Said},
    show::{at_line, from_here},
    usage,
};
use anyhow::{Context, Result};
use api::{
    panel::Surface,
    questions::{Ask, AskParams, DecisionAsk, List, Question},
    threads::AboutParams,
};

pub async fn ask(boite: Boite) -> Result<Said> {
    let (thread_id, text) = (boite.thread()?, boite.word(0, "a question")?.to_string());
    let options = boite.args.words[1..].to_vec();
    // The card of a decision has none, not even a no.
    let multiple = boite.args.has("--multiple").then_some(true).into();
    let open = boite.args.text("--open").map(Into::into);
    let (options, decision) = match decision(&boite.args, &options)? {
        Some(decision) => (vec![], Some(decision)),
        None => (options, None),
    };
    let next = if decision.is_some() {
        "Wait for the answer, a message: Go is good once, for exactly these lines; Not yet means nothing goes."
    } else {
        "Keep working. The answer arrives as a message quoting the question; without one, go on with a sensible default."
    };
    let asked = boite.call::<Ask>(AskParams { thread_id, text, options, multiple, open, decision }).await?;
    Said::new([format!("asked: {}", asked.question_id), next.into()], &asked)
}

/// What a mochi waits for a Go for: each word after the title is a line of it.
fn decision(args: &Args, lines: &[String]) -> Result<Option<DecisionAsk>> {
    let (not_done, review) = (args.text("--not-done"), args.text("--review"));
    if !args.has("--decide") {
        if not_done.or(review).is_some() {
            usage!("--not-done and --review go with ask --decide");
        }
        return Ok(None);
    }
    if lines.is_empty() {
        usage!("ask --decide needs the title, then one argument per line of exactly what goes");
    }
    let Some(not_done) = not_done else { usage!("ask --decide needs --not-done \"<what you leave undone>\"") };
    if args.has("--multiple") || args.has("--open") {
        usage!(
            "ask --decide takes no --multiple or --open: the card offers Go and Not yet, and --review opens what to check"
        );
    }
    let not_done = not_done.into();
    Ok(Some(DecisionAsk { lines: lines.to_vec(), not_done, review: review.map(reviewed).transpose()?, mail: None }))
}

fn reviewed(what: &str) -> Result<Surface> {
    Ok(match what.split_once(':') {
        None if what == "diff" => Surface::Diff { path: None },
        Some(("diff", path)) => Surface::Diff { path: Some(from_here(path)?) },
        Some(("http" | "https", _)) => Surface::Browser { url: what.into(), artifact: None },
        _ => {
            let (path, line) = at_line(what);
            Surface::File { path: from_here(path)?, line }
        }
    })
}

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let waiting = boite.call::<List>(AboutParams { thread_id: Some(boite.thread()?) }).await?;
    if waiting.is_empty() {
        return Said::new(["questions: none".into()], &waiting);
    }
    Said::new(waiting.iter().flat_map(|question| lines(question, None)), &waiting)
}

pub async fn show(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let id = boite.word(0, "a question id (boite ask list has them)")?;
    let waiting = boite.call::<List>(AboutParams { thread_id: Some(boite.thread()?) }).await?;
    let found = waiting.into_iter().find(|question| question.id.to_string() == id);
    let question = found
        .with_context(|| format!("no question {id} waits in this conversation; boite ask list has those that do"))?;
    Said::new(lines(&question, None), &question)
}

pub fn lines(question: &Question, machine: Option<&String>) -> Vec<String> {
    let kind = match (question.options.is_empty(), question.multiple) {
        (true, _) => "free text",
        (_, true) => "several options",
        (_, false) => "one option",
    };
    let or_text = if question.allow_text && !question.options.is_empty() { ", or text" } else { "" };
    let there = machine.map(|machine| format!("{machine}/")).unwrap_or_default();
    let mut lines =
        vec![format!("question {} ({there}{}, {kind}{or_text}): {}", question.id, question.thread_id, question.text)];
    if let Some(DecisionAsk { lines: goes, not_done, .. }) = &question.decision {
        lines.extend(goes.iter().map(|line| format!("  goes: {line}")));
        lines.push(format!("  not done: {not_done}\n  only the owner answers it"));
    }
    lines.extend(question.options.iter().map(|option| format!("  option {}: {}", option.id, option.label)));
    lines
}
