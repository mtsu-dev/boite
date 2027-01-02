//! What an agent puts before a person: something in the panel of its conversation, a file or a proof in the chat.

use crate::{
    boite::{Boite, Said, refused},
    reach::boiteos,
    usage, view,
};
use anyhow::{Result, bail};
use api::{
    MessageId,
    artifacts::{Prove, ProveParams, Publish},
    files::FileParams,
    messages::Part,
    panel::{Open, OpenParams, Shown, Surface},
};
use std::path::{self, Path};

/// A path as the core reads it: the terminal may have moved since the conversation began.
pub fn from_here(path: &str) -> Result<String> {
    Ok(path::absolute(path)?.to_string_lossy().into_owned())
}

pub async fn reveal(boite: &Boite, surface: Surface) -> Result<Shown> {
    boite.call::<Open>(OpenParams { thread_id: boite.thread()?, surface, boiteos: boiteos() }).await
}

pub async fn panel(boite: &Boite, surface: Surface) -> Result<Said> {
    let shown = reveal(boite, surface).await?;
    let line =
        if shown.shown { "shown: yes" } else { "shown: no, nobody is watching this thread; it is queued on its panel" };
    Said::new([line.into()], &shown)
}

pub async fn file(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let (path, line) = placed(boite.word(0, "a file")?)?;
    panel(&boite, Surface::File { path: from_here(path)?, line }).await
}

/// `src/main.rs:12` is a line of a file.
fn at_line(word: &str) -> (&str, Option<u32>) {
    let read = |line: &str| line.parse().ok().filter(|_| !line.starts_with('+'));
    match word.rsplit_once(':').and_then(|(path, line)| Some((path, read(line)?))) {
        Some((path, line)) if !path.is_empty() => (path, Some(line)),
        _ => (word, None),
    }
}

/// The file that was typed, and its line. What follows the name of a file that is there and is no line is refused:
/// the whole would be looked for as a file.
pub fn placed(word: &str) -> Result<(&str, Option<u32>)> {
    let (path, line) = at_line(word);
    let mut names = path.match_indices(':').map(|(at, _)| &path[..at]);
    if !Path::new(path).exists()
        && let Some(file) = names.rfind(|name| Path::new(name).is_file())
    {
        bail!("{word} names no line of {file}: expected <file>:<line>, with a whole number from 1");
    }
    Ok((path, line))
}

pub async fn diff(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let path = boite.args.words.first().map(|path| from_here(path)).transpose()?;
    panel(&boite, Surface::Diff { path }).await
}

pub async fn browse(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let target = boite.word(0, "a url or an HTML file")?;
    let low = target.to_ascii_lowercase();
    let is_file = !low.starts_with("http:") && !low.starts_with("https:");
    if is_file && (low.ends_with(".htm") || low.ends_with(".html")) {
        return view::preview(boite).await;
    }
    let url = target.into();
    panel(&boite, Surface::Browser { url, artifact: None }).await
}

pub async fn open(boite: Boite) -> Result<Said> {
    boite.no_more_than(2)?;
    let which = boite.args.words.get(1).cloned();
    let surface = match boite.word(0, "trace, tasks, changes, files, workflow or design")? {
        "files" => Surface::Files { path: which.map(|path| from_here(&path)).transpose()? },
        "workflow" => Surface::Workflow { run_id: which },
        "design" => Surface::Design { slug: which, frame_id: None },
        "trace" => Surface::Trace,
        "tasks" => Surface::Tasks,
        "changes" => Surface::Diff { path: None },
        page => usage!("open: unknown surface {page}"),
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
    let typed = &boite.args.words[0];
    let place = source.map(|source| hint("", &source));
    let lines = [format!("attached: {typed}"), format!("message: {}", message.head.id)];
    Said::new(lines.into_iter().chain(place), &message)
}

/// How to have a file shown where the answer speaks of it.
pub fn hint(title: &str, path: &str) -> String {
    format!(
        "place: {} alone on a line of your answer, right after the paragraph it explains; text between the brackets \
         shows as its caption. Without that line it is drawn under your final text when this turn ends.",
        place(title, path)
    )
}

/// The line of an answer that shows a file where it stands. The page reads `%20` back.
fn place(title: &str, path: &str) -> String {
    let mut title = title.split(|letter: char| letter.is_whitespace() || "[]".contains(letter)).collect::<Vec<_>>();
    title.retain(|word| !word.is_empty());
    let path = path.chars().fold(String::new(), |path, letter| match letter {
        '%' | '<' | '>' | ':' | '\r' | '\n' | '\t' => path + &format!("%{:02X}", letter as u32),
        _ => path + &letter.to_string(),
    });
    let (start, end) = (path.len() - path.trim_start_matches(' ').len(), path.trim_end_matches(' ').len());
    let edge = |spaces: &str| "%20".repeat(spaces.len());
    let path = edge(&path[..start]) + path.trim_matches(' ') + &edge(&path[end.max(start)..]);
    let apart = path.contains(|letter: char| letter.is_whitespace() || "()".contains(letter));
    format!("![{}]({})", title.join(" "), if apart { format!("<{path}>") } else { path })
}

/// The older form names the message first. Three words are either form: only the core knows whether the first is a
/// message of this conversation.
pub async fn proof(boite: Boite) -> Result<Said> {
    let words: Vec<_> = boite.args.words.iter().map(String::as_str).collect();
    let named = words.first().and_then(|word| word.parse::<MessageId>().ok());
    let (thread_id, usage) = (boite.thread()?, "boite proof <output-line> <unchecked> [capture]");
    let asked = |message_id, line: &str, unchecked: &str, capture: Option<&str>| {
        let path = capture.map(from_here).transpose()?;
        anyhow::Ok(ProveParams { thread_id, message_id, line: line.into(), unchecked: unchecked.into(), path })
    };
    let message = match words[..] {
        [line, unchecked] => boite.call::<Prove>(asked(None, line, unchecked, None)?).await?,
        [first, second, third] if named.is_some() => {
            match boite.ask::<Prove>(&asked(named, second, third, None)?).await {
                Err(problem) if problem.data.as_ref().is_some_and(|data| data["messageId"] == *first) => {
                    boite.call::<Prove>(asked(None, first, second, Some(third))?).await?
                }
                proven => proven.map_err(refused)?,
            }
        }
        [line, unchecked, capture] => boite.call::<Prove>(asked(None, line, unchecked, Some(capture))?).await?,
        [_, line, unchecked, capture] if named.is_some() => {
            boite.call::<Prove>(asked(named, line, unchecked, Some(capture))?).await?
        }
        _ => usage!("{usage}"),
    };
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
        assert_eq!(at_line("a.rs:+1"), ("a.rs:+1", None));
    }
}
