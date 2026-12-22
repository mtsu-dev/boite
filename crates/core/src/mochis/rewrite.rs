//! What a pass over the memory of a mochi answers, and what is written of it: all of it, or nothing.

use super::{
    Mochi,
    copies::Files,
    folder::{self, ARCHIVE, LONGEST_MEMORY, MEMORY},
    followed::{self, Change},
    open,
    quotes::{Checked, plain},
    schedule, shelf,
};
use crate::{
    error::{Result, refuse},
    store::Tx,
};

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
        let summary = summary.map(|line| line.trim().chars().take(300).collect::<String>());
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

/// What is to be written, once all of it is checked.
#[derive(Default)]
pub struct Plan {
    /// The files that change, with what they held and what they will. The memory comes last: until then what leaves it
    /// is twice there, and never lost.
    pub files: Vec<(String, String, String)>,
    pub notebooks: Vec<String>,
    /// What became of the open list.
    pub followed: Vec<String>,
    /// How many lines left the memory for the archive.
    pub put_away: usize,
}

impl Plan {
    /// Checks an answer against what its pass saw. One that `tidies` keeps every line it drops, and marks what is stale.
    pub fn of(mochi: &Mochi, seen: &Files, answer: &Answer, words: &mut Checked, tidies: bool) -> Result<Self> {
        let current = folder::file(&mochi.brain.join(MEMORY))?;
        if answer.memory.is_some() && seen.get(MEMORY) != Some(&folder::hex(current.as_bytes())) {
            refuse!("MEMORY.md changed during the pass");
        }
        let memory = answer.memory.as_ref().map(|text| words.text(text, &current)).filter(|text| *text != current);
        if memory.as_ref().is_some_and(|text| text.chars().count() > LONGEST_MEMORY) {
            refuse!("The rewritten MEMORY.md ran past {LONGEST_MEMORY} characters");
        }
        let mut files = shelf::plan(&mochi.brain, &answer.notebooks, seen)?;
        for (_, before, after) in &mut files {
            *after = words.text(after, before);
        }
        let notebooks = files.iter().map(|(file, ..)| file.clone()).collect();
        let settled = followed::settle(mochi, answer.changes.clone(), words, tidies)?;
        let mut archived = settled.archived;
        let long = |text: &str| text.chars().count();
        if let Some(memory) = &memory {
            let grown = |(_, before, after): &(_, String, String)| long(after).saturating_sub(long(before));
            let moved = files.iter().map(grown).sum::<usize>() + settled.added;
            if shelf::lost_most(long(&current).min(LONGEST_MEMORY), long(memory) + moved) {
                refuse!("The rewrite dropped most of MEMORY.md");
            }
        }
        let mut put_away = 0;
        if let Some(memory) = memory.as_ref().filter(|_| tidies) {
            let mut kept: Vec<&str> = files.iter().map(|(_, _, after)| after.as_str()).collect();
            kept.extend(settled.file.iter().chain(&archived).map(String::as_str));
            let out = out_of(&current, memory, &kept.join("\n"));
            put_away = out.len();
            archived.extend(out);
        }
        let mut put = |name: &str, after: Option<String>| -> Result<()> {
            let before = folder::file(&mochi.brain.join(name))?;
            files.extend(after.map(|after| (name.into(), before, after)));
            Ok(())
        };
        put(open::FILE, settled.file)?;
        let archive = folder::file(&mochi.brain.join(ARCHIVE))?;
        put(ARCHIVE, (!archived.is_empty()).then(|| folder::with_older(&archive, &archived)))?;
        put(MEMORY, memory)?;
        Ok(Self { files, notebooks, followed: settled.done, put_away })
    }

    pub fn write(&self, tx: &mut Tx, mochi: &Mochi) -> Result<()> {
        self.files.iter().try_for_each(|(name, _, after)| folder::write(tx, mochi, name, after))
    }
}

/// The lines that a memory loses and that no other file keeps, dated, for the archive.
fn out_of(before: &str, after: &str, kept: &str) -> Vec<String> {
    let (same, kept): (Vec<_>, _) = (after.lines().map(str::trim).collect(), plain(&format!("{after}\n{kept}")));
    let is_gone = |line: &&str| {
        let words = plain(line);
        !line.starts_with('#') && !words.trim().is_empty() && !same.contains(line) && !kept.contains(&words)
    };
    let line = |line: &str| {
        let words = line.strip_prefix("- ").or(line.strip_prefix("* ")).unwrap_or(line);
        format!("- {} out of MEMORY.md: {words}", schedule::today())
    };
    before.lines().map(str::trim).filter(is_gone).map(line).collect()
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
