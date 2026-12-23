//! Names that several folders have, in the one that all of them go to.

use crate::mochis::{notebooks, words::start};
use std::collections::{HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

/// What a file is called, at most.
pub const FILE: usize = 255;
/// The notebook of a mochi has a name short enough to stand before others.
const SLUG: usize = 24;

/// Those that one folder gave out. There, `A` and `a` may be the same file.
#[derive(Default)]
pub struct Names(HashSet<String>);

impl Names {
    fn has(&self, name: &str) -> bool {
        self.0.contains(&name.to_lowercase())
    }

    pub fn all(&self) -> impl Iterator<Item = &String> {
        self.0.iter()
    }

    /// The wanted one, or the same with a number.
    pub fn take(&mut self, wanted: &str, most: usize) -> String {
        let nth = |nth: usize| match nth {
            1 => start(wanted, most),
            nth => format!("{}-{nth}", start(wanted, most - nth.to_string().len() - 1)),
        };
        let name = (1..).map(nth).find(|name| !self.has(name)).unwrap_or_default();
        self.0.insert(name.to_lowercase());
        name
    }

    /// The name of the notebook that a mochi becomes.
    pub fn slug(&mut self, of: &str) -> String {
        let is_plain = |letter: char| letter.is_alphanumeric() || letter == '-' || letter == '_';
        let mut slug = String::new();
        for letter in of.nfc().flat_map(char::to_lowercase) {
            match letter {
                letter if is_plain(letter) => slug.push(letter),
                _ if slug.ends_with('-') => {}
                _ => slug.push('-'),
            }
        }
        let slug = start(slug.trim_start_matches(['-', '_']), SLUG);
        let slug = slug.trim_end_matches(['-', '_']);
        self.take(&notebooks::named(slug).unwrap_or_else(|_| "mochi".into()), SLUG)
    }

    /// Where the entries of each folder go. What one other has too, or is taken, gets the slug of its mochi before it.
    /// Two are the same whatever is after their `key`.
    pub fn place(
        &mut self,
        folders: &[(&str, Vec<String>)],
        key: fn(&str) -> &str,
        most: usize,
    ) -> Vec<Vec<(String, String)>> {
        let mut count = HashMap::<String, usize>::new();
        for name in folders.iter().flat_map(|(_, names)| names) {
            *count.entry(key(name).to_lowercase()).or_default() += 1;
        }
        let mut place = |slug: &str, name: &String| {
            let is_shared = count[&key(name).to_lowercase()] > 1 || self.has(name);
            let wanted = if is_shared { format!("{slug}-{name}") } else { name.clone() };
            (name.clone(), self.take(&wanted, most))
        };
        folders.iter().map(|(slug, names)| names.iter().map(|name| place(slug, name)).collect()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_never_get_the_same_name() {
        let mut names = Names::default();
        for (of, expected) in [
            ("Release Bot!", "release-bot"),
            ("release bot", "release-bot-2"),
            ("\u{c9}t\u{e9}", "\u{e9}t\u{e9}"),
            ("-- ??", "mochi"),
            ("a very long name that goes on", "a-very-long-name-that-go"),
        ] {
            assert_eq!(names.slug(of), expected);
        }
        let folders = [("ada", vec!["Notes".into(), "own".into()]), ("bea", vec!["notes".into(), "ada-own".into()])];
        let mut names = Names::default();
        names.take("own", 40);
        let placed = names.place(&folders, |name| name, 40);
        let to: Vec<_> = placed.iter().flatten().map(|(_, to)| to.as_str()).collect();
        assert_eq!(to, ["ada-Notes", "ada-own", "bea-notes", "bea-ada-own"]);
    }
}
