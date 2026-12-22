//! A page as lines of text, with a ref for each thing that can be acted on, and what changed since it was last read.

use crate::{kit::Frame, tab::Tab};
use anyhow::Result;
use api::browser::{Look, Shown};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::Write;

const WHOLE: usize = 40_000;
/// Frames in frames in frames: a page that nests deeper is not read to its end.
const NESTED: usize = 4;

/// What an agent read last of a tab.
pub struct Seen {
    look: Look,
    document: u64,
    lines: Vec<String>,
}

#[derive(Deserialize)]
struct Read {
    lines: Vec<String>,
    frames: Vec<Hole>,
    refs: u32,
}

/// Where the lines of a frame go that only its own process can read.
#[derive(Deserialize)]
struct Hole {
    r#ref: String,
    at: usize,
    depth: usize,
}

impl Tab {
    pub(crate) async fn snapshot(&self, look: &Look) -> Result<Value> {
        let document = self.page().document;
        let main = self.main();
        let read = self.read(&main, look, 0, NESTED).await?;
        let mut text = read.lines.join("\n");
        let mut told = json!({ "refs": read.refs });
        if let Some(view) = look.view {
            let mut seen = self.seen.lock();
            let before =
                seen.take().filter(|seen| view == Shown::Diff && seen.document == document && same(&seen.look, look));
            match before.and_then(|before| difference(&before.lines, &read.lines)) {
                Some(None) => {
                    text = "no change since your last snapshot of this page; snapshot --full prints everything".into();
                    told["unchanged"] = true.into();
                }
                Some(Some(changes)) if changes.len() < text.len() => {
                    text = changes;
                    told["diff"] = true.into();
                }
                Some(Some(_)) | None => {}
            }
            *seen = Some(Seen { look: look.clone(), document, lines: read.lines });
        }
        told["text"] = text.into();
        Ok(told)
    }

    async fn read(&self, frame: &Frame, look: &Look, base: usize, deeper: usize) -> Result<Read> {
        let mut asked = json!(look);
        (asked["most"], asked["frame"], asked["base"]) =
            (look.max_chars.unwrap_or(WHOLE).into(), frame.prefix.as_str().into(), base.into());
        let mut read: Read = frame.call("snapshot", &[asked]).await?;
        // From the last to the first, so that no line moves before its turn.
        for hole in std::mem::take(&mut read.frames).into_iter().rev().filter(|_| deeper > 0) {
            let look = Look { selector: None, ..look.clone() };
            let inside = async {
                let inner = self.shown_by(frame, &hole.r#ref).await?;
                Box::pin(self.read(&inner, &look, hole.depth, deeper - 1)).await
            };
            // One that is still on its way, or that left meanwhile, has nothing to say.
            if let Ok(inside) = inside.await {
                read.refs += inside.refs;
                read.lines.splice(hole.at..hole.at, inside.lines);
            }
        }
        Ok(read)
    }
}

/// Whether two snapshots are of the same view, whatever their length.
fn same(one: &Look, other: &Look) -> bool {
    let plain = |look: &Look| Look { view: None, max_chars: None, ..look.clone() };
    plain(one) == plain(other)
}

/// Two pages that differ in more lines than this say more as a whole. It bounds the table below too.
const LINES: usize = 1500;

/// What to read to know `after` from `before`: `None` when they are too far apart, `Some(None)` when nothing changed.
fn difference(before: &[String], after: &[String]) -> Option<Option<String>> {
    let head = before.iter().zip(after).take_while(|(old, new)| old == new).count();
    let (old, new) = (&before[head..], &after[head..]);
    let tail = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
    let (old, new) = (&old[..old.len() - tail], &new[..new.len() - tail]);
    if old.is_empty() && new.is_empty() {
        return Some(None);
    }
    if old.len().max(new.len()) > LINES {
        return None;
    }
    // The longest run of lines that `old` from i and `new` from j have in common.
    let mut common = vec![vec![0_u16; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] =
                if old[i] == new[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
        }
    }
    let kept = head + tail + usize::from(common[0][0]);
    let mut told = format!(
        "diff since your last snapshot of this page, {kept} lines unchanged (+ added, - removed, = context); snapshot --full prints everything"
    );
    let mut place = after[..head].iter().rfind(|line| is_place(line));
    let mut line = |mark: char, line: &str| write!(told, "\n{mark} {line}").expect("a text takes what is written");
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            place = Some(&new[j]).filter(|line| is_place(line)).or(place);
            (i, j) = (i + 1, j + 1);
            continue;
        }
        // Where on the page it is, once for each run of changes.
        if let Some(place) = place.take() {
            line('=', place);
        }
        if i < old.len() && (j == new.len() || common[i + 1][j] >= common[i][j + 1]) {
            line('-', &old[i]);
            i += 1;
        } else {
            line('+', &new[j]);
            j += 1;
        }
    }
    Some(Some(told))
}

fn is_place(line: &str) -> bool {
    const PLACES: [&str; 10] = [
        "heading",
        "iframe",
        "navigation",
        "main",
        "form",
        "dialog",
        "complementary",
        "region",
        "banner",
        "contentinfo",
    ];
    let role = line.trim_start().trim_start_matches("- ").split(' ').next().unwrap_or_default();
    PLACES.contains(&role)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_says_where_it_is() {
        let lines = |text: &str| text.split('|').map(String::from).collect::<Vec<_>>();
        let told = |before: &str, after: &str| difference(&lines(before), &lines(after));
        let body = |told: Option<Option<String>>| told.unwrap().unwrap().split_once('\n').unwrap().1.to_string();
        assert_eq!(told("a|b", "a|b"), Some(None));
        assert_eq!(body(told("- heading \"x\"|b|c", "- heading \"x\"|b|d|c")), "= - heading \"x\"\n+ d");
        assert_eq!(body(told("a|b|c|d|e", "a|x|c|y|e")), "- b\n+ x\n- d\n+ y");
        let far = (0..LINES + 1).map(|line| line.to_string()).collect::<Vec<_>>();
        assert_eq!(difference(&far, &lines("a")), None);
    }
}
