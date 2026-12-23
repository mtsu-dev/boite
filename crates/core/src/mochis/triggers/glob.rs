//! Which paths a person means: `docs`, `src/**/*.ts`, `{lib,test}/[a-z]?.txt`.

/// The ways to read the braces of one, at most.
const READINGS: usize = 256;
const LONGEST: usize = 160;

/// For each way to read its braces, its parts between the slashes.
#[derive(Clone, Debug)]
pub struct Glob(Vec<Vec<String>>);

/// What is wrong with one, if something is.
pub fn check(pattern: &str) -> Result<(), &'static str> {
    if pattern.trim().is_empty() || pattern.chars().count() > LONGEST {
        return Err("expected 1 to 160 characters");
    }
    let is_apart = |letter: char| matches!(letter, '\\' | ':') || (letter as u32) < 32;
    if pattern.contains(is_apart) || pattern.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err("expected a relative path or glob with forward slashes");
    }
    readings(pattern, &mut vec![]).ok_or("expected a valid glob")
}

impl Glob {
    pub fn of(pattern: &str) -> Self {
        let mut all = vec![];
        if readings(pattern, &mut all).is_none() {
            all = vec![pattern.into()];
        }
        Self(all.iter().map(|one| one.split('/').map(String::from).collect()).collect())
    }

    /// Whether it means this path, or names a folder that holds it.
    pub fn holds(&self, path: &str) -> bool {
        let path: Vec<_> = path.split('/').collect();
        self.0
            .iter()
            .any(|parts| path.starts_with(&parts.iter().map(String::as_str).collect::<Vec<_>>()) || means(parts, &path))
    }

    /// Whether it can mean something in this folder.
    pub fn enters(&self, folder: &str) -> bool {
        let leads = |parts: &Vec<String>| {
            for (at, name) in folder.split('/').enumerate() {
                match parts.get(at) {
                    None => return true,
                    Some(part) if part == "**" => return true,
                    Some(part) if !part_holds(part, name) => return false,
                    Some(_) => {}
                }
            }
            true
        };
        self.0.iter().any(leads)
    }

    /// The names it says in full.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().flatten().map(String::as_str).filter(|part| !part.contains(['*', '?', '[']))
    }
}

/// All it can mean once each brace is read one way. `None` when one is not closed, or there are too many.
fn readings(pattern: &str, found: &mut Vec<String>) -> Option<()> {
    let Some(open) = pattern.find('{') else {
        found.push(pattern.into());
        return (found.len() <= READINGS).then_some(());
    };
    let (mut deep, mut from, mut options) = (0, open + 1, vec![]);
    for (at, letter) in pattern.char_indices().skip_while(|(at, _)| *at < open) {
        match letter {
            '{' => deep += 1,
            ',' if deep == 1 => {
                options.push(from..at);
                from = at + 1;
            }
            '}' if deep == 1 => {
                options.push(from..at);
                let (before, after) = (&pattern[..open], &pattern[at + 1..]);
                return options
                    .into_iter()
                    .try_for_each(|option| readings(&format!("{before}{}{after}", &pattern[option]), found));
            }
            '}' => deep -= 1,
            _ => {}
        }
    }
    None
}

/// Whether the parts mean this path, where `**` is any number of names.
fn means(parts: &[String], path: &[&str]) -> bool {
    // The parts that may come next. After a `**` the one behind it may too.
    let start = |at: usize, next: &mut Vec<bool>| {
        let stars = parts[at..].iter().take_while(|part| *part == "**").count();
        next[at..=at + stars].fill(true);
    };
    let mut next = vec![false; parts.len() + 1];
    start(0, &mut next);
    for name in path {
        let mut after = vec![false; parts.len() + 1];
        for (at, part) in parts.iter().enumerate().filter(|(at, _)| next[*at]) {
            if part == "**" {
                start(at, &mut after);
            } else if part_holds(part, name) {
                start(at + 1, &mut after);
            }
        }
        next = after;
    }
    next[parts.len()]
}

/// Whether one part means one name.
fn part_holds(part: &str, name: &str) -> bool {
    let (part, name): (Vec<_>, Vec<_>) = (part.chars().collect(), name.chars().collect());
    let (mut at, mut read, mut star) = (0, 0, None);
    while read < name.len() {
        if part.get(at) == Some(&'*') {
            star = Some((at, read));
            at += 1;
        } else if let Some(next) = letter_holds(&part, at, name[read]) {
            (at, read) = (next, read + 1);
        } else if let Some((from, taken)) = star {
            // The last star takes one letter more.
            star = Some((from, taken + 1));
            (at, read) = (from + 1, taken + 1);
        } else {
            return false;
        }
    }
    part[at..].iter().all(|letter| *letter == '*')
}

/// Where the part goes on, if what is `at` there means this letter.
fn letter_holds(part: &[char], at: usize, letter: char) -> Option<usize> {
    let wanted = *part.get(at)?;
    let end = part.iter().skip(at + 2).position(|one| *one == ']').map(|end| at + 2 + end);
    match (wanted, end) {
        ('?', _) => Some(at + 1),
        ('[', Some(end)) => {
            let is_not = matches!(part[at + 1], '!' | '^');
            let (mut set, mut is_in) = (&part[at + 1 + usize::from(is_not)..end], false);
            while let Some(first) = set.first() {
                let (last, taken) = if set.len() > 2 && set[1] == '-' { (set[2], 3) } else { (*first, 1) };
                is_in |= (*first..=last).contains(&letter);
                set = &set[taken..];
            }
            (is_in != is_not).then_some(end + 1)
        }
        _ => (wanted == letter).then_some(at + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glob_means_what_a_person_would_say() {
        for (pattern, path, means) in [
            ("docs", "docs", true),
            ("docs", "docs/guide/a.md", true),
            ("docs", "docs2/a.md", false),
            ("*.md", "a.md", true),
            ("*.md", "docs/a.md", false),
            ("src/*", "src/a/b.ts", false),
            ("src/**/*.ts", "src/a.ts", true),
            ("src/**/*.ts", "src/a/b/c.ts", true),
            ("src/**", "src/a/b", true),
            ("**/*.ts", "a.ts", true),
            ("**/dist/*", "a/b/dist/c", true),
            ("{src,lib/a}/*.{ts,js}", "lib/a/x.js", true),
            ("{src,lib/a}/*.{ts,js}", "lib/x.js", false),
            ("a?c.txt", "abc.txt", true),
            ("[a-c]x", "bx", true),
            ("[!a-c]x", "bx", false),
            ("a*b*c", "aXbYbZc", true),
            ("a*b*c", "aXbYbZ", false),
        ] {
            assert_eq!(Glob::of(pattern).holds(path), means, "{pattern} and {path}");
        }
    }

    #[test]
    fn a_folder_that_can_hold_nothing_meant_is_not_entered() {
        for (pattern, folder, enters) in [
            ("src/*.ts", "src", true),
            ("src/*.ts", "lib", false),
            ("src/*.ts", "src/a", false),
            ("src/**/a.ts", "src/x/y", true),
            ("docs", "docs/deep/er", true),
            ("{a,b}/c", "b", true),
            ("p*/c", "q", false),
        ] {
            assert_eq!(Glob::of(pattern).enters(folder), enters, "{pattern} and {folder}");
        }
    }

    #[test]
    fn a_glob_that_leaves_the_project_or_never_ends_is_refused() {
        for wrong in ["", "../a", "a/../b", "/a", "a//b", "a\\b", "C:/a", "a/", "{a,b", "a\n"] {
            assert!(check(wrong).is_err(), "{wrong:?}");
        }
        assert!(check(&"{a,b}".repeat(9)).is_err());
        assert!(check("src/**/*.{ts,svelte}").is_ok());
    }
}
