//! What an agent puts before a person: something in the panel of its conversation, a file or a proof in the chat.

use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    artifacts::{Prove, ProveParams, Publish},
    files::FileParams,
    messages::Part,
    panel::{Open, OpenParams, Surface},
};
use std::env;

/// A path as the core reads it: the terminal may have moved since the conversation began.
pub fn from_here(path: &str) -> Result<String> {
    Ok(env::current_dir()?.join(path).to_string_lossy().into_owned())
}

pub async fn panel(boite: &Boite, surface: Surface) -> Result<Said> {
    let shown = boite.call::<Open>(OpenParams { thread_id: boite.thread()?, surface }).await?;
    let line = if shown.shown { "shown: yes" } else { "shown: no, nobody has this thread open" };
    Said::new([line.into()], &shown)
}

pub async fn file(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let (path, line) = at_line(boite.word(0, "a file, or file:line")?);
    panel(&boite, Surface::File { path: from_here(path)?, line }).await
}

/// `src/main.rs:12` is a line of a file.
pub fn at_line(word: &str) -> (&str, Option<u32>) {
    match word.rsplit_once(':').and_then(|(path, line)| Some((path, line.parse().ok()?))) {
        Some((path, line)) if !path.is_empty() => (path, Some(line)),
        _ => (word, None),
    }
}

pub async fn diff(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let path = boite.args.words.first().map(|path| from_here(path)).transpose()?;
    panel(&boite, Surface::Diff { path }).await
}

pub async fn browse(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let url = boite.word(0, "the address of a page")?.into();
    panel(&boite, Surface::Browser { url, artifact: None }).await
}

pub async fn open(boite: Boite) -> Result<Said> {
    boite.no_more_than(2)?;
    let which = boite.args.words.get(1).cloned();
    let surface = match boite.word(0, "a page of the panel")? {
        "files" => Surface::Files { path: which.map(|path| from_here(&path)).transpose()? },
        "workflow" => Surface::Workflow { run_id: which },
        "design" => Surface::Design { slug: which, frame_id: None },
        _ if which.is_some() => bail!("what is {:?} for?", which.unwrap_or_default()),
        "trace" => Surface::Trace,
        "tasks" => Surface::Tasks,
        page => bail!("the panel has no page {page}"),
    };
    panel(&boite, surface).await
}

pub async fn attach(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let path = from_here(boite.word(0, "a file")?)?;
    let message = boite.call::<Publish>(FileParams { thread_id: boite.thread()?, path }).await?;
    let source = message.parts.iter().find_map(|part| match part.read().ok()? {
        Part::File(file) => file.source,
        Part::Artifact(artifact) => artifact.source,
        _ => None,
    });
    let source = source.context("the message has no file")?;
    let place = format!(
        "place: {} alone on a line of your answer, right after the paragraph it explains; text between the brackets \
         shows as its caption. Without that line it is drawn under your final text when this turn ends.",
        place("", &source)
    );
    Said::new([format!("attached: {source}"), format!("message: {}", message.head.id), place], &message)
}

/// The line of an answer that shows a file where it stands. The page reads `%20` back.
pub fn place(title: &str, path: &str) -> String {
    let title = title.replace(['[', ']', '\r', '\n'], " ");
    let mut path = path.chars().fold(String::new(), |path, letter| match letter {
        '%' | '<' | '>' | ':' | '\r' | '\n' | '\t' => path + &format!("%{:02X}", letter as u32),
        _ => path + &letter.to_string(),
    });
    if path.trim() != path {
        path = path.replace(' ', "%20");
    }
    let apart = path.contains(|letter: char| letter.is_whitespace() || "()".contains(letter));
    format!("![{}]({})", title.trim(), if apart { format!("<{path}>") } else { path })
}

pub async fn proof(boite: Boite) -> Result<Said> {
    let named = boite.args.words.first().and_then(|word| word.parse().ok());
    let first = usize::from(named.is_some());
    boite.no_more_than(first + 3)?;
    let message = boite
        .call::<Prove>(ProveParams {
            thread_id: boite.thread()?,
            message_id: named,
            line: boite.word(first, "the line a command printed, then what it does not prove")?.into(),
            unchecked: boite.word(first + 1, "what remains unchecked")?.into(),
            path: boite.args.words.get(first + 2).map(|path| from_here(path)).transpose()?,
        })
        .await?;
    Said::new([format!("proof: {}", message.head.id)], &message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_places_a_file_whatever_it_is_called() {
        for (path, line) in [
            ("ui/a.png", "![A plan](ui/a.png)"),
            ("my shots/a (1).png", "![A plan](<my shots/a (1).png>)"),
            ("100%:<a>.png", "![A plan](100%25%3A%3Ca%3E.png)"),
            (" a.png", "![A plan](%20a.png)"),
        ] {
            assert_eq!(place(" A\nplan ", path), line);
        }
    }

    #[test]
    fn a_number_after_a_file_is_a_line() {
        assert_eq!(at_line("src/main.rs:12"), ("src/main.rs", Some(12)));
        assert_eq!(at_line(r"C:\a.rs"), (r"C:\a.rs", None));
        assert_eq!(at_line(":12"), (":12", None));
    }
}
