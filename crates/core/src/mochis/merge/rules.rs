//! How each of several mochis works, in one file.
//!
//! What two of them have the same is written once: a section, or a block between `<!-- name -->` and `<!-- /name -->`,
//! which a person keeps the same in several folders. What is too long together goes to the notebook of each.

use super::Old;
use crate::mochis::{folder::FIRST_INSTRUCTIONS, words::and};
use std::collections::{BTreeSet, HashMap};

/// What a session reads of the file.
pub const LONGEST: usize = 32_000;

pub struct Rules {
    /// How the file begins: what the core says to all, then what several share.
    shared: String,
    pub parts: usize,
    /// What only one of them has, for each. It is empty for one that has nothing of its own.
    own: Vec<String>,
    whole: String,
    pub long: usize,
}

impl Rules {
    pub fn of(olds: &[Old]) -> Self {
        let texts: Vec<_> = olds.iter().map(|old| own(&old.rules)).collect();
        let mut holders = Holders::default();
        let marked: Vec<Vec<&str>> = texts.iter().map(|text| blocks(text)).collect();
        holders.count(&marked);
        let rest: Vec<String> = texts.iter().zip(&marked).map(|(text, blocks)| holders.without(text, blocks)).collect();
        let parts: Vec<_> = rest.iter().map(|text| sections(text)).collect();
        let named: Vec<Vec<&str>> =
            parts.iter().map(|(_, sections)| sections.iter().map(String::as_str).collect()).collect();
        holders.count(&named);

        let mut shared: Vec<(BTreeSet<usize>, Vec<String>)> = vec![];
        for part in marked.iter().zip(&named).flat_map(|(blocks, sections)| blocks.iter().chain(sections)) {
            let Some(who) = holders.take(part) else { continue };
            match shared.iter_mut().find(|(others, _)| *others == who) {
                Some((_, texts)) => texts.push(plain(part)),
                None => shared.push((who, vec![plain(part)])),
            }
        }
        let own: Vec<_> = parts.iter().map(|(head, sections)| holders.left(head, sections)).collect();
        let group = |(who, texts): &(BTreeSet<usize>, Vec<String>)| {
            let names = who.iter().map(|at| olds[*at].mochi.name()).collect::<Vec<_>>();
            format!("\n## Rules {} shared\n\n{}\n", and(&names), texts.join("\n\n"))
        };
        let kept = |(old, own): (&Old, &String)| {
            format!("\n## Rules {} kept (domain {})\n\n{own}\n", old.mochi.name(), old.slug)
        };
        let count = shared.iter().map(|(_, texts)| texts.len()).sum();
        let shared = format!("{FIRST_INSTRUCTIONS}{}", shared.iter().map(group).collect::<String>());
        let all = olds.iter().zip(&own).filter(|(_, own)| !own.is_empty()).map(kept).collect::<String>();
        let whole = format!("{shared}{all}");
        Self { long: whole.chars().count(), shared, parts: count, own, whole }
    }

    pub fn is_split(&self) -> bool {
        self.long > LONGEST
    }

    /// What the notebook of one says of them, when they are not in the file.
    pub fn section(&self, at: usize, name: &str) -> Option<String> {
        Some(&self.own[at]).filter(|own| self.is_split() && !own.is_empty()).map(|own| {
            format!("\n## Brain rules\n\n{name}'s own rules from its AGENTS.md, whole: follow them when you act in this domain.\n\n{own}")
        })
    }

    /// The file, where each mochi has these notebooks.
    pub fn file(&self, olds: &[Old], notebooks: &[Vec<String>]) -> String {
        if !self.is_split() {
            return self.whole.clone();
        }
        let line = |((old, own), notebooks): ((&Old, &String), &Vec<String>)| {
            let (name, slug, notebooks) = (old.mochi.name(), &old.slug, notebooks.join(", "));
            (!own.is_empty()).then(|| format!("- {name}'s rules (domain {slug}): notebook {notebooks}\n"))
        };
        let lines = olds.iter().zip(&self.own).zip(notebooks).filter_map(line).collect::<String>();
        format!(
            "{}\n## Rules of each domain\n\nTheir own rules came to {} characters together, past the {LONGEST} this file may hold, so each one's are whole in the notebook of its domain, section \"Brain rules\". Read them with `boite mochi memory --domain <notebook>` before you act in that domain.\n\n{lines}",
            self.shared, self.long
        )
    }
}

/// Which of them have each part.
#[derive(Default)]
struct Holders {
    who: HashMap<String, BTreeSet<usize>>,
    taken: BTreeSet<String>,
}

impl Holders {
    fn count(&mut self, parts: &[Vec<&str>]) {
        for (at, parts) in parts.iter().enumerate() {
            for part in parts.iter().map(|part| plain(part)).filter(|part| !part.is_empty()) {
                self.who.entry(part).or_default().insert(at);
            }
        }
    }

    fn is_shared(&self, part: &str) -> bool {
        self.who.get(&plain(part)).is_some_and(|who| who.len() > 1)
    }

    /// Who shares a part, the first time it is asked.
    fn take(&mut self, part: &str) -> Option<BTreeSet<usize>> {
        (self.is_shared(part) && self.taken.insert(plain(part))).then(|| self.who[&plain(part)].clone())
    }

    fn without(&self, text: &str, blocks: &[&str]) -> String {
        let shared = blocks.iter().filter(|block| self.is_shared(block));
        shared.fold(text.to_string(), |text, block| text.replacen(block, "", 1))
    }

    fn left(&self, head: &str, sections: &[String]) -> String {
        let mut text = head.to_string();
        for section in sections.iter().filter(|section| !self.is_shared(section)) {
            text = text + "\n" + section;
        }
        while text.contains("\n\n\n") {
            text = text.replace("\n\n\n", "\n\n");
        }
        text.trim().into()
    }
}

/// What a person or the mochi wrote, without how the core begins the file.
fn own(rules: &str) -> String {
    rules.strip_prefix(FIRST_INSTRUCTIONS).unwrap_or(rules).replace("\r\n", "\n").trim().into()
}

/// A text as it is compared: the ends of its lines say nothing.
fn plain(text: &str) -> String {
    text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().into()
}

fn blocks(text: &str) -> Vec<&str> {
    let mut marks = vec![];
    for (at, _) in text.match_indices("<!--") {
        let Some(long) = text[at..].find("-->") else { continue };
        let name = text[at + 4..at + long].trim();
        let plain = |letter: char| letter.is_alphanumeric() || "_.-".contains(letter);
        if !name.is_empty() && name.strip_prefix('/').unwrap_or(name).chars().all(plain) {
            marks.push((at, at + long + 3, name));
        }
    }
    let (mut found, mut from) = (vec![], 0);
    for (begins, _, name) in marks.iter().filter(|(_, _, name)| !name.starts_with('/')) {
        let is_end = |(at, _, end): &&(usize, usize, &str)| *at > *begins && end.strip_prefix('/') == Some(*name);
        if *begins >= from
            && let Some((_, end, _)) = marks.iter().find(is_end)
        {
            found.push(&text[*begins..*end]);
            from = *end;
        }
    }
    found
}

/// What comes before the first heading of the highest level, and the text from each one to the next.
fn sections(text: &str) -> (String, Vec<String>) {
    let mut fence = None;
    let level = |line: &str| -> Option<usize> {
        let mark = ["```", "~~~"].into_iter().find(|mark| line.trim_start().starts_with(mark));
        if mark.is_some() {
            fence = if fence.is_none() { mark } else { fence.filter(|open| Some(*open) != mark) };
            return None;
        }
        let level = line.bytes().take_while(|byte| *byte == b'#').count();
        ((1..=6).contains(&level) && line[level..].starts_with([' ', '\t']) && fence.is_none()).then_some(level)
    };
    let levels: Vec<_> = text.lines().map(level).collect();
    let Some(top) = levels.iter().flatten().min() else { return (text.into(), vec![]) };
    let (mut head, mut sections) = (vec![], Vec::<Vec<&str>>::new());
    for (line, level) in text.lines().zip(&levels) {
        match sections.last_mut() {
            _ if level.as_ref() == Some(top) => sections.push(vec![line]),
            Some(section) => section.push(line),
            None => head.push(line),
        }
    }
    (head.join("\n"), sections.into_iter().map(|section| section.join("\n")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_read_by_its_blocks_and_its_sections() {
        let text = "First.\n<!-- house -->\n## House\nAsk.\n<!-- /house -->\n## A\n```\n## no\n```\n### a\n## B\n<!-- open -->";
        assert_eq!(blocks(text), ["<!-- house -->\n## House\nAsk.\n<!-- /house -->"]);
        let (head, found) = sections("First.\n## A\n```\n## no\n```\n### a\n## B\nb");
        assert_eq!((head.as_str(), found.len()), ("First.", 2));
        assert_eq!(found[0], "## A\n```\n## no\n```\n### a");
    }
}
