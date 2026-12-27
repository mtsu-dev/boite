//! Reads a talk: who takes part in it, what each says to whom, and what happens in turn.

use super::{Why, label, nodes::Head};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Over,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub from: usize,
    pub to: usize,
    pub text: String,
    pub dotted: bool,
    pub heads: (Head, Head),
}

/// What happens, from the top down. Those who take part are named by their place.
#[derive(Clone, Debug, PartialEq)]
pub enum Turn {
    Said(Said),
    Note(Side, usize, usize, String),
    /// Someone begins to work, or ends.
    Works(usize, bool),
    /// A frame begins: what kind it is, and when it holds.
    Opens(&'static str, String),
    /// The next part of a frame.
    Or(String),
    Ends,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    /// The name of each and what it is called.
    pub parts: Vec<(String, String)>,
    pub turns: Vec<Turn>,
    pub counts: bool,
}

const FRAMES: [&str; 7] = ["loop", "alt", "opt", "par", "critical", "break", "rect"];
const NEXT: [&str; 3] = ["else", "and", "option"];
/// What only says how it looks, or where a press leads.
const LOOKS: [&str; 7] = ["title", "accTitle", "accDescr", "link", "links", "properties", "details"];
const MOST: (usize, usize) = (30, 300);
/// Each arrow as it is written: dotted or not, and its two heads. A longer one comes before what it begins with.
const ARROWS: [(&str, bool, Head, Head); 10] = [
    ("<<-->>", true, Head::Arrow, Head::Arrow),
    ("<<->>", false, Head::Arrow, Head::Arrow),
    ("-->>", true, Head::None, Head::Arrow),
    ("->>", false, Head::None, Head::Arrow),
    ("-->", true, Head::None, Head::None),
    ("->", false, Head::None, Head::None),
    ("--x", true, Head::None, Head::Cross),
    ("-x", false, Head::None, Head::Cross),
    ("--)", true, Head::None, Head::Arrow),
    ("-)", false, Head::None, Head::Arrow),
];

pub fn read(lines: &[(usize, &str)]) -> Result<Talk, Why> {
    let mut talk = Talk::default();
    // What each `end` closes: a frame, or a box around some who take part.
    let mut open = Vec::new();
    for (number, line) in lines.iter().skip(1) {
        for said in line.split(';').map(str::trim).filter(|said| !said.is_empty()) {
            line_of(&mut talk, &mut open, said).ok_or(Why::Line(*number))?;
            if talk.parts.len() > MOST.0 || talk.turns.len() > MOST.1 {
                return Err(Why::Large);
            }
        }
    }
    // A frame that nobody closed ends with the talk.
    talk.turns.extend(open.into_iter().filter(|frame| *frame).map(|_| Turn::Ends));
    if talk.parts.is_empty() { Err(Why::Line(lines.first().map_or(1, |(number, _)| *number))) } else { Ok(talk) }
}

fn line_of(talk: &mut Talk, open: &mut Vec<bool>, line: &str) -> Option<()> {
    let (word, rest) = line.split_once([' ', '\t']).unwrap_or((line, ""));
    let rest = rest.trim();
    match word {
        "participant" | "actor" => drop(talk.named(rest)?),
        "create" => return line_of(talk, open, rest),
        "destroy" => {}
        "autonumber" => talk.counts = rest != "off",
        "activate" | "deactivate" => {
            let part = talk.part(rest)?;
            talk.turns.push(Turn::Works(part, word == "activate"));
        }
        "box" => open.push(false),
        "end" => {
            if open.pop()? {
                talk.turns.push(Turn::Ends);
            }
        }
        "Note" | "note" => talk.note(rest)?,
        _ => {
            if let Some(kind) = FRAMES.iter().find(|kind| **kind == word) {
                open.push(true);
                let when = if *kind == "rect" { String::new() } else { label(rest) };
                talk.turns.push(Turn::Opens(if *kind == "rect" { "" } else { kind }, when));
            } else if NEXT.contains(&word) && open.last() == Some(&true) {
                talk.turns.push(Turn::Or(label(rest)));
            } else if !LOOKS.contains(&word.trim_end_matches(':')) {
                talk.says(line)?;
            }
        }
    }
    Some(())
}

impl Talk {
    /// Who has this name: a new one takes part from here on.
    fn part(&mut self, name: &str) -> Option<usize> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let known = self.parts.iter().position(|(known, _)| known == name);
        Some(known.unwrap_or_else(|| {
            self.parts.push((name.into(), label(name)));
            self.parts.len() - 1
        }))
    }

    /// `A as Alice`, or `A@{ ... }` for how it looks.
    fn named(&mut self, said: &str) -> Option<usize> {
        let (name, called) = said.split_once(" as ").map_or((said, None), |(name, called)| (name, Some(called)));
        let part = self.part(name.split("@{").next()?)?;
        if let Some(called) = called {
            self.parts[part].1 = label(called);
        }
        Some(part)
    }

    fn note(&mut self, said: &str) -> Option<()> {
        let (place, text) = said.split_once(':')?;
        let sides = [("left of ", Side::Left), ("right of ", Side::Right), ("over ", Side::Over)];
        let (side, names) = sides.iter().find_map(|(name, side)| Some((*side, place.strip_prefix(name)?)))?;
        let (one, other) = names.split_once(',').unwrap_or((names, names));
        let (one, other) = (self.part(one)?, self.part(other)?);
        self.turns.push(Turn::Note(side, one.min(other), one.max(other), label(text)));
        Some(())
    }

    fn says(&mut self, line: &str) -> Option<()> {
        // A name may have a dash: the first arrow that has a name before it is the one.
        let (at, (arrow, dotted, begin, end)) = line.char_indices().skip(1).find_map(|(at, _)| {
            ARROWS.iter().find(|(arrow, ..)| line[at..].starts_with(arrow)).map(|arrow| (at, *arrow))
        })?;
        let (to, text) = line[at + arrow.len()..].split_once(':').unwrap_or((&line[at + arrow.len()..], ""));
        let works = to.trim_start().chars().next().filter(|sign| "+-".contains(*sign));
        let from = self.part(&line[..at])?;
        let to = self.part(to.trim_start().trim_start_matches(['+', '-']))?;
        self.turns.push(Turn::Said(Said { from, to, text: label(text), dotted, heads: (begin, end) }));
        match works {
            Some('+') => self.turns.push(Turn::Works(to, true)),
            Some(_) => self.turns.push(Turn::Works(from, false)),
            None => {}
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(text: &str) -> Result<Talk, Why> {
        read(&super::super::lines(text))
    }

    #[test]
    fn a_talk_is_read_from_the_top_down() {
        let read = talk(
            "sequenceDiagram\n  autonumber\n  participant W as The window\n  W->>+C: Ask: now\n  alt it is there\n\
             C-->>-W: Yes\n  else\n  Note over W,C: None<br>at all\n  end\n  box Aqua Ours\n  actor d-1\n  end\n\
             d-1-xW: Late\n  Note right of C: End",
        )
        .unwrap();
        let names: Vec<_> = read.parts.iter().map(|(_, called)| &**called).collect();
        assert_eq!((names, read.counts), (vec!["The window", "C", "d-1"], true));
        let said = |from, to, text: &str, dotted, end| {
            Turn::Said(Said { from, to, text: text.into(), dotted, heads: (Head::None, end) })
        };
        assert_eq!(
            read.turns,
            [
                said(0, 1, "Ask: now", false, Head::Arrow),
                Turn::Works(1, true),
                Turn::Opens("alt", "it is there".into()),
                said(1, 0, "Yes", true, Head::Arrow),
                Turn::Works(1, false),
                Turn::Or(String::new()),
                Turn::Note(Side::Over, 0, 1, "None\nat all".into()),
                Turn::Ends,
                said(2, 0, "Late", false, Head::Cross),
                Turn::Note(Side::Right, 1, 1, "End".into()),
            ]
        );
    }

    #[test]
    fn what_no_one_can_read_says_its_line() {
        for (text, line) in
            [("sequenceDiagram\nA->>B: x\nA says B", 3), ("sequenceDiagram\nend", 2), ("sequenceDiagram", 1)]
        {
            assert_eq!(talk(text), Err(Why::Line(line)), "{text}");
        }
    }
}
