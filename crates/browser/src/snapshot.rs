//! A page as lines of text, with a ref for each thing that can be acted on, and what changed since it was last read.

use crate::{
    kit::{Evaluated, Frame, Remote},
    tab::Tab,
};
use anyhow::{Result, bail};
use api::browser::{Look, Shown};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;

/// Of a snapshot with its frames, in the characters a page counts.
const WHOLE: usize = 40_000;
/// A page can show hundreds of ads, and each frame of another site takes several questions.
pub(crate) const FRAMES: u32 = 30;
/// The ways of looking at a page whose last answer is kept.
const VIEWS: usize = 4;

/// What was read of a tab.
#[derive(Default)]
pub struct Seen {
    /// The document whose refs were given last, and its address.
    document: u64,
    url: String,
    /// What an agent was shown last, for each way of looking.
    views: VecDeque<View>,
}

struct View {
    look: Look,
    document: u64,
    lines: Vec<String>,
    /// Whether nothing of it was cut.
    whole: bool,
}

/// What a frame says of itself.
#[derive(Deserialize)]
struct Read {
    lines: Vec<String>,
    hints: Vec<(usize, String)>,
    frames: Vec<Hole>,
    refs: u32,
    size: usize,
    cut: bool,
    url: String,
    title: String,
}

/// Where the lines of a frame go that only its own process can read.
#[derive(Deserialize)]
struct Hole {
    r#ref: String,
    at: usize,
    depth: usize,
}

/// A line, and the same with what tells it apart from its likes.
type Line = (String, Option<String>);

struct Reading {
    left: usize,
    frames: u32,
    refs: u32,
    cut: bool,
}

impl Tab {
    /// Refuses a ref of a page that was there before: another gives the same numbers again.
    pub(crate) fn of_this_page(&self, target: &str) -> Result<()> {
        let (seen, document) = (self.seen.lock(), self.page().document);
        if seen.document != 0 && seen.document != document {
            let url = &seen.url;
            bail!("ref {target} belongs to an earlier page, {url}; take a new snapshot of this one");
        }
        Ok(())
    }

    pub(crate) async fn snapshot(&self, look: &Look) -> Result<Value> {
        let document = self.page().document;
        let mut reading = Reading { left: WHOLE, frames: 0, refs: 0, cut: false };
        let (mut lines, url, title) = self.lines(&self.main(), look, 0, &mut reading).await?;
        let mut room = WHOLE.saturating_sub(lines.iter().map(|(line, _)| length(line) + 1).sum());
        for (line, hinted) in &mut lines {
            if let Some(hinted) = hinted.take().filter(|hinted| length(hinted) - length(line) <= room) {
                room -= length(&hinted) - length(line);
                *line = hinted;
            }
        }
        let lines: Vec<_> = lines.into_iter().map(|(line, _)| line).collect();
        let mut text = lines.join("\n");
        let mut told = json!({ "refs": reading.refs, "url": url, "title": title });
        let mut seen = self.seen.lock();
        (seen.document, seen.url) = (document, url);
        let plain = Look { view: None, max_chars: None, ..look.clone() };
        let before = seen.views.iter().position(|view| view.look == plain);
        // What no agent is shown leaves what it saw as it is.
        let before = before.filter(|_| look.view.is_some()).and_then(|at| seen.views.remove(at));
        let before = before.filter(|before| look.view == Some(Shown::Diff) && before.document == document);
        let before = before.filter(|before| before.whole && !reading.cut);
        let is_same = before.as_ref().is_some_and(|before| before.lines == lines);
        let changes = before.and_then(|before| difference(&before.lines, &lines));
        // One that is longer than half of the page says less than the page.
        let changes = changes.filter(|changes| is_same || changes.len() * 2 <= text.len());
        let cut = look.max_chars.filter(|most| changes.is_none() && length(&text) > *most);
        if let Some(changes) = changes {
            (text, told["diff"]) = (changes, true.into());
        } else if let Some(most) = cut {
            text = shortened(&lines, most);
        }
        if is_same {
            told["unchanged"] = true.into();
        }
        if look.view.is_some() {
            if seen.views.len() == VIEWS {
                seen.views.pop_front();
            }
            let whole = !reading.cut && cut.is_none();
            seen.views.push_back(View { look: plain, document, lines, whole });
        }
        told["text"] = text.into();
        Ok(told)
    }

    /// How many elements the page has, then the places of those with an `onclick`: only a script of its own can tell.
    async fn clicks(&self) -> Result<Value> {
        let script = "(all => [all.length, ...all.flatMap((el, at) => typeof el.onclick === 'function' ? at : [])])(
            [...document.querySelectorAll('*')])";
        let asked = json!({ "expression": script, "returnByValue": true });
        let read = async { Ok(self.session.ask::<Evaluated>("Runtime.evaluate", asked).await) };
        let clicks = self.main().soon(read).await?.and_then(Evaluated::read).map(Remote::value).unwrap_or_default();
        Ok(if clicks.is_array() { clicks } else { json!([]) })
    }

    /// The lines of a frame and of those in it, with its address and its title.
    async fn lines(
        &self,
        frame: &Frame,
        look: &Look,
        base: usize,
        reading: &mut Reading,
    ) -> Result<(Vec<Line>, String, String)> {
        let mut asked = json!(look);
        for (name, value) in
            [("most", reading.left), ("limit", WHOLE), ("frame", frame.number as usize), ("base", base)]
        {
            asked[name] = value.into();
        }
        if frame.number == 0 {
            asked["clicks"] = self.clicks().await?;
        }
        let read: Read = frame.call("snapshot", &[asked]).await?;
        reading.refs += read.refs;
        reading.left = reading.left.saturating_sub(read.size);
        reading.cut |= read.cut;
        let mut lines: Vec<Line> = read.lines.into_iter().map(|line| (line, None)).collect();
        for (at, hinted) in read.hints {
            lines[at].1 = Some(hinted);
        }
        let acting = look.interactive;
        let mut added = 0_isize;
        for hole in read.frames {
            let at = hole.at.saturating_add_signed(added);
            let note = |note: &str| vec![("  ".repeat(if acting { 0 } else { hole.depth }) + "- note: " + note, None)];
            let inside = if reading.frames == FRAMES || reading.left == 0 {
                reading.cut = true;
                note("not read, the snapshot is full; snapshot -s <selector> reads a part of the page")
            } else {
                reading.frames += 1;
                self.inside(frame, &hole, look, reading).await.unwrap_or_else(|_| note("this frame could not be read"))
            };
            // Nothing can be done in it.
            let empty = inside.is_empty() && acting;
            added += if empty { -1 } else { inside.len() as isize };
            lines.splice(if empty { at - 1..at } else { at..at }, inside);
        }
        Ok((lines, read.url, read.title))
    }

    async fn inside(&self, frame: &Frame, hole: &Hole, look: &Look, reading: &mut Reading) -> Result<Vec<Line>> {
        let look = Look { selector: None, ..look.clone() };
        let inner = self.shown_by(frame, &hole.r#ref).await?;
        Ok(Box::pin(self.lines(&inner, &look, hole.depth, reading)).await?.0)
    }
}

/// As a page counts them.
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The first lines that go in `most` characters, and how many more there are.
fn shortened(lines: &[String], most: usize) -> String {
    let mut size = 0;
    let goes = |line: &&String| {
        size += length(line) + 1;
        size <= most
    };
    let kept: Vec<_> = lines.iter().take_while(goes).map(String::as_str).collect();
    let more = format!("({} more lines; snapshot -i prints them all)", lines.len() - kept.len());
    kept.into_iter().chain([more.as_str()]).collect::<Vec<_>>().join("\n")
}

/// The table of what two pages have in common has no more places than this: two that differ in more are told whole.
const PLACES: usize = 4_000_000;
const WHOLE_AGAIN: &str = "snapshot --full prints everything";

/// What to read to know `after` from `before`: `None` when they are too far apart.
fn difference(before: &[String], after: &[String]) -> Option<String> {
    let head = before.iter().zip(after).take_while(|(old, new)| old == new).count();
    let (old, new) = (&before[head..], &after[head..]);
    let tail = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
    let (old, new) = (&old[..old.len() - tail], &new[..new.len() - tail]);
    if old.is_empty() && new.is_empty() {
        let lines = after.len();
        return Some(format!(
            "no change since your last snapshot of this page, {lines} lines unchanged; {WHOLE_AGAIN}"
        ));
    }
    if (old.len() + 1) * (new.len() + 1) > PLACES {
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
    let mut told = vec![format!(
        "diff since your last snapshot of this page, {kept} lines unchanged (+ added, - removed, = context); {WHOLE_AGAIN}"
    )];
    let mut place = after[..head].iter().rfind(|line| is_place(line));
    let (mut gone, mut come) = (vec![], vec![]);
    let (mut i, mut j) = (0, 0);
    loop {
        let same = i < old.len() && j < new.len() && old[i] == new[j];
        let over = i == old.len() && j == new.len();
        if (same || over) && !(gone.is_empty() && come.is_empty()) {
            // Where on the page it is, once for all that changed there.
            told.extend(place.take().map(|place| format!("= {place}")));
            told.append(&mut gone);
            told.append(&mut come);
        }
        if over {
            return Some(told.join("\n"));
        }
        if same {
            place = Some(&new[j]).filter(|line| is_place(line)).or(place);
            (i, j) = (i + 1, j + 1);
        } else if j < new.len() && (i == old.len() || common[i][j + 1] >= common[i + 1][j]) {
            come.push(format!("+ {}", new[j]));
            j += 1;
        } else {
            gone.push(format!("- {}", old[i]));
            i += 1;
        }
    }
}

fn is_place(line: &str) -> bool {
    const LANDMARKS: [&str; 10] = [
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
    LANDMARKS.contains(&role)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_says_where_it_is() {
        let lines = |text: &str| text.split('|').map(String::from).collect::<Vec<_>>();
        let told = |before: &str, after: &str| difference(&lines(before), &lines(after)).unwrap();
        let body = |told: String| told.split_once('\n').unwrap().1.replace('\n', "|");
        assert!(told("a|b", "a|b").starts_with("no change since your last snapshot of this page, 2 lines unchanged; "));
        assert!(told("a|b|c", "a|x|c").starts_with("diff since your last snapshot of this page, 2 lines unchanged ("));
        assert_eq!(body(told("- heading \"x\"|b|c", "- heading \"x\"|b|d|c")), "= - heading \"x\"|+ d");
        assert_eq!(body(told("a|b|c|d|e", "a|x|c|y|e")), "- b|+ x|- d|+ y");
        assert_eq!(
            body(told("- main|b|c|- form|d", "- main|x|y|- form|z")),
            "= - main|- b|- c|+ x|+ y|= - form|- d|+ z"
        );
        let far = |from: usize| (from..from + 2000).map(|line| line.to_string()).collect::<Vec<_>>();
        assert_eq!(difference(&far(0), &far(5000)), None);
    }

    #[test]
    fn a_page_cut_short_counts_the_rest() {
        let lines = ["one", "two", "three"].map(String::from);
        assert_eq!(shortened(&lines, 8), "one\ntwo\n(1 more lines; snapshot -i prints them all)");
        assert_eq!(shortened(&lines, 3), "(3 more lines; snapshot -i prints them all)");
    }
}
