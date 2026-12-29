//! What a pass over the memory of a mochi answers, and what is written of it: all of it, or nothing.

use super::{
    Mochi,
    copies::Files,
    folder::{self, ARCHIVE, LONGEST_MEMORY, MEMORY},
    followed::{self, Change},
    notebooks, open,
    pass::{End, Pass, Purpose},
    quotes::{Checked, Said, plain},
    schedule,
    shelf::{self, Planned},
    words::{joined, start},
};
use crate::{
    error::{Result, refuse},
    store::Tx,
    token::hash,
};
use serde::{Deserialize, Serialize};

/// How long a memory is to be.
pub const TARGET: usize = 12_000;
/// What the shape of an answer has in the place of a memory. A model may repeat it.
const PLACE: &str = "<the whole new MEMORY.md>";

/// The shape of an answer, for a pass that reads notebooks, or not.
pub fn shape(notebooks: bool) -> String {
    let notebooks = if notebooks {
        "\nthen, for each notebook that changes:\n<notebook name=\"<name>\">\n<its whole new text, or the lines to add>\n</notebook>"
    } else {
        ""
    };
    format!("<memory>\n{PLACE}\n</memory>{notebooks}")
}

#[derive(Default)]
pub struct Answer {
    pub summary: Option<String>,
    pub memory: Option<String>,
    pub note: Option<String>,
    notebooks: Vec<(String, String)>,
    changes: Vec<Change>,
}

impl Answer {
    pub fn of(answer: &str) -> Self {
        let mut rest = answer.replace("\r\n", "\n");
        let changes = blocks(&mut rest, "open");
        let changes = changes.iter().flat_map(|(_, lines)| lines.lines()).filter_map(followed::change).collect();
        let mut notebooks = blocks(&mut rest, "notebook");
        notebooks.retain(|(name, _)| name != "<name");
        let last =
            |blocks: Vec<(String, String)>| blocks.into_iter().map(|(_, text)| text.trim().to_string()).next_back();
        let note = last(blocks(&mut rest, "note")).filter(|note| !note.is_empty() && !note.starts_with("<two to five"));
        let memory = last(blocks(&mut rest, "memory")).filter(|text| !text.is_empty() && text != PLACE);
        let summary = rest.lines().rev().find_map(|line| line.trim().strip_prefix("SUMMARY:"));
        let summary = summary.map(|line| start(line.trim(), 300));
        let is_same = |line: &String| line.trim_end_matches('.').eq_ignore_ascii_case("no change");
        if summary.as_ref().is_some_and(is_same) {
            return Self { note, notebooks, changes, ..Self::default() };
        }
        Self { summary, memory: memory.map(|text| text + "\n"), note, notebooks, changes }
    }

    /// Asked again for a shorter memory, a pass keeps the rest of what it said first.
    pub fn after(mut self, first: Self) -> Self {
        self.notebooks.splice(0..0, first.notebooks);
        self.changes.splice(0..0, first.changes);
        self.note = self.note.or(first.note);
        self
    }
}

/// Takes the blocks of a kind out of a text: what stands in quotes in their tag, and what they hold.
fn blocks(text: &mut String, kind: &str) -> Vec<(String, String)> {
    let (open, close) = (format!("<{kind}"), format!("</{kind}>"));
    let mut found = vec![];
    while let Some(start) = text.find(&open) {
        let Some(long) = text[start..].find(&close) else { break };
        let block = &text[start + open.len()..start + long];
        let (tag, held) = block.split_once('>').unwrap_or(("", block));
        found.push((tag.split('"').nth(1).unwrap_or_default().trim().into(), held.into()));
        text.replace_range(start..start + long + close.len(), "");
    }
    found
}

/// A file that changes: what it holds after, and what it held before, if it was there.
#[derive(Clone, Serialize, Deserialize)]
pub struct Edit {
    pub name: String,
    pub before: Option<String>,
    pub after: String,
}

impl Edit {
    pub fn before(&self) -> &str {
        self.before.as_deref().unwrap_or_default()
    }
}

/// What is written of an answer, once all of it is checked.
pub struct Plan {
    /// The memory comes last: until then what leaves it is twice there, and never lost.
    pub edits: Vec<Edit>,
    /// What the pass says it did.
    pub told: Option<String>,
    /// What it had wrong, and what had no room.
    pub wrong: Option<String>,
    /// What became of the open list.
    followed: Vec<String>,
    /// How many lines left the memory for the archive.
    put_away: usize,
}

/// Writes what a pass answered, or says why nothing was written.
pub fn write(tx: &mut Tx, mochi: &Mochi, pass: &Pass, end: End) -> Result<Result<Plan, String>> {
    let answer = match end {
        End::Stopped => return Ok(Err("The pass was stopped; nothing was written.".into())),
        End::Failed(cause) => return Ok(Err(format!("{cause} Nothing was written."))),
        End::Answer(answer) => Answer::of(&answer),
    };
    let (said, first, tidies) = match &pass.purpose {
        Purpose::Memory { said, first } => (said, first, false),
        Purpose::Tidy { said, first, .. } => (said, first, true),
        Purpose::Routine(_) | Purpose::Sort { .. } => return Ok(Err("That pass writes no memory.".into())),
    };
    let answer = match first {
        Some(first) => answer.after(Answer::of(first)),
        None => answer,
    };
    let plan = match Plan::of(mochi, &pass.files, answer, said, tidies) {
        Ok(plan) => plan,
        Err(error) => return Ok(Err(format!("{}; nothing was written.", error.problem().message))),
    };
    for Edit { name, after, .. } in &plan.edits {
        folder::write(tx, mochi, name, after)?;
    }
    Ok(Ok(plan))
}

impl Plan {
    /// Checks an answer against what its pass saw. One that `tidies` keeps every line it drops, and marks what is stale.
    fn of(mochi: &Mochi, seen: &Files, answer: Answer, said: &[Said], tidies: bool) -> Result<Self> {
        let mut words = Checked::against(said);
        let current = folder::file(&mochi.brain.join(MEMORY))?;
        if answer.memory.is_some() && seen.get(MEMORY) != Some(&hash(&current)) {
            refuse!("MEMORY.md changed during the pass");
        }
        let long = |text: &str| text.chars().count();
        let Planned { mut edits, left } = shelf::plan(&mochi.brain, &answer.notebooks, seen)?;
        // A line that moves from one file to another was asked about when it was written.
        let known = [&*current].into_iter().chain(edits.iter().map(Edit::before)).collect::<Vec<_>>().join("\n");
        let memory = answer.memory.map(|text| words.text(&text, &known)).filter(|text| *text != current);
        if memory.as_ref().is_some_and(|text| long(text) > LONGEST_MEMORY) {
            refuse!("The rewritten MEMORY.md ran past {LONGEST_MEMORY} characters");
        }
        for edit in &mut edits {
            edit.after = words.text(&edit.after, &known);
        }
        let settled = followed::settle(mochi, answer.changes, &mut words, tidies)?;
        let (mut archived, mut put_away) = (settled.archived, 0);
        // They may be gone from the memory, as what a full list has no room for.
        let (mut unplaced, mut wrong) = (0, vec![]);
        for (file, lines) in left {
            let mut lines: Vec<_> = lines.iter().map(|line| words.text(line, &known)).collect();
            lines.retain(|line| !line.is_empty());
            let s = match lines.len() {
                0 => continue,
                1 => "",
                _ => "s",
            };
            wrong.push(Some(format!("{file} had no room for {} line{s}, kept in {ARCHIVE}.", lines.len())));
            unplaced += lines.iter().map(|line| long(line)).sum::<usize>();
            archived.extend(lines.iter().map(|line| away(&format!("not in {file}, which was full"), line)));
        }
        if let Some(memory) = &memory {
            let grown = |edit: &Edit| long(&edit.after).saturating_sub(long(edit.before()));
            let moved = edits.iter().map(grown).sum::<usize>() + settled.added + unplaced;
            if shelf::lost_most(long(&current).min(LONGEST_MEMORY), long(memory) + moved) {
                refuse!("The rewrite dropped most of MEMORY.md");
            }
            if tidies {
                let mut kept: Vec<&str> = edits.iter().map(|edit| edit.after.as_str()).collect();
                kept.extend(settled.file.iter().chain(&archived).map(String::as_str));
                let out = out_of(&current, memory, &kept.join("\n"));
                put_away = out.len();
                archived.extend(out);
            }
        }
        let older = folder::file(&mochi.brain.join(ARCHIVE))?;
        let archive = (!archived.is_empty()).then(|| folder::with_older(&older, &archived));
        for (name, after) in [(open::FILE, settled.file), (ARCHIVE, archive), (MEMORY, memory)] {
            if let Some(after) = after {
                let before = folder::held(&mochi.brain.join(name))?;
                edits.push(Edit { name: name.into(), before, after });
            }
        }
        let note = answer.note.map(|note| start(&words.text(&note, ""), 1_200));
        wrong.insert(0, words.note());
        let wrong = Some(joined(wrong, " ")).filter(|wrong| !wrong.is_empty());
        Ok(Self { edits, told: note.or(answer.summary), wrong, followed: settled.done, put_away })
    }

    /// What changed, as its person reads it.
    pub fn changes(&self) -> String {
        let long = |text: &str| text.chars().count();
        let memory = self.edits.iter().find(|edit| edit.name == MEMORY);
        let mut parts: Vec<String> = memory
            .map(|edit| format!("MEMORY.md from {} to {} characters", long(edit.before()), long(&edit.after)))
            .into_iter()
            .collect();
        let of_notebooks = |edit: &&Edit| edit.name.starts_with(notebooks::FOLDER);
        parts.extend(self.edits.iter().filter(of_notebooks).map(|edit| edit.name.clone()));
        if !self.followed.is_empty() {
            parts.push(format!("open list: {}", self.followed.join("; ")));
        }
        if self.put_away > 0 {
            let s = if self.put_away == 1 { "" } else { "s" };
            parts.push(format!("{} line{s} out of MEMORY.md kept in {ARCHIVE}", self.put_away));
        }
        format!("Boite: {}.", parts.join("; "))
    }
}

/// The lines that a memory loses and that no other file keeps, dated, for the archive.
fn out_of(before: &str, after: &str, kept: &str) -> Vec<String> {
    let (same, kept): (Vec<_>, _) = (after.lines().map(str::trim).collect(), plain(&format!("{after}\n{kept}")));
    let is_gone = |line: &&str| {
        let words = plain(line);
        !line.starts_with('#') && !words.trim().is_empty() && !same.contains(line) && !kept.contains(&words)
    };
    before.lines().map(str::trim).filter(is_gone).map(|line| away("out of MEMORY.md", line)).collect()
}

/// A line for the archive, with its day and why it is there.
fn away(why: &str, line: &str) -> String {
    let words = line.strip_prefix("- ").or(line.strip_prefix("* ")).unwrap_or(line);
    format!("- {} {why}: {words}", schedule::today())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_has_its_blocks_anywhere() {
        let answer = Answer::of(
            "Sure.\nSUMMARY: Noted the ink.\n<open>\nadd doing: Order ink\nnonsense\n</open>\n<memory>\n# Ink\n- low\n</memory>\n<notebook name=\"lab\">\nGrey.\n</notebook>\n<notebook name=\"<name>\">\nx\n</notebook>\n<note>\nDone.\n</note>",
        );
        assert_eq!(answer.summary.as_deref(), Some("Noted the ink."));
        assert_eq!(answer.memory.as_deref(), Some("# Ink\n- low\n"));
        assert_eq!(answer.note.as_deref(), Some("Done."));
        assert_eq!((answer.changes.len(), answer.notebooks), (1, vec![("lab".into(), "\nGrey.\n".into())]));
        let same = Answer::of(&format!("SUMMARY: No change.\n{}", shape(true)));
        assert!(same.summary.is_none() && same.memory.is_none() && same.notebooks.is_empty());
    }

    #[test]
    fn a_line_that_leaves_the_memory_is_kept_somewhere() {
        let before = "# Printer\n- The tray is grey.\n- The ink is low.\n- It stands in the hall.\n---\n";
        let out = out_of(before, "# Printer\n- It stands in the hall\n", "Notes: the ink is LOW");
        assert_eq!(out, [format!("- {} out of MEMORY.md: The tray is grey.", schedule::today())]);
    }
}
