//! How the instructions of a merged mochi begin: who it is, and the notebook of each domain.
//!
//! A client reads this start apart from what the person writes after it, so it is written and read word by word.

use crate::mochis::words::and;

const EACH: &str = "Each one's role, instructions and memory are now its notebook:";
const WHEN: &str = "When a subject of one of those domains comes up, read its notebook first and follow the instructions there for that domain.";

/// Of one that was made on a `day` from others, each with its notebook.
pub fn write(name: &str, day: &str, domains: &[(&str, &str)]) -> String {
    let from: Vec<_> = domains.iter().map(|(from, _)| *from).collect();
    let line = |(from, notebook): &(&str, &str)| {
        format!("- {from}: notebook {notebook} (`boite mochi memory --domain {notebook}`)\n")
    };
    format!(
        "You are {name}, made on {day} from {}, which are archived.\n{EACH}\n{}{WHEN}",
        and(&from),
        domains.iter().map(line).collect::<String>()
    )
}

/// The day and the notebooks, where the instructions begin exactly like that.
pub fn read(instructions: &str) -> Option<(String, Vec<(String, String)>)> {
    let mut lines = instructions.lines();
    let first = lines.next()?.strip_prefix("You are ")?.strip_suffix(", which are archived.")?;
    if lines.next()? != EACH {
        return None;
    }
    let domain = |line: &str| {
        let line = line.strip_prefix("- ")?.strip_suffix("`)")?;
        let (named, notebook) = line.rsplit_once(" (`boite mochi memory --domain ")?;
        let from = named.strip_suffix(notebook)?.strip_suffix(": notebook ")?;
        Some((from.to_string(), notebook.to_string()))
    };
    let mut domains = vec![];
    let end = loop {
        let line = lines.next()?;
        match domain(line) {
            Some(domain) => domains.push(domain),
            None => break line,
        }
    };
    let names: Vec<_> = domains.iter().map(|(from, _)| from.as_str()).collect();
    let (_, day) = first.strip_suffix(&format!(" from {}", and(&names)))?.rsplit_once(", made on ")?;
    (end == WHEN && !domains.is_empty()).then(|| (day.into(), domains))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_written_is_read_again() {
        let domains = [("Ada", "ada"), ("Bea: notebook x", "bea-notebook-x")];
        let text = write("Ops, made on Monday", "2026-12-24", &domains);
        let expected = domains.map(|(from, notebook)| (from.to_string(), notebook.to_string())).to_vec();
        assert_eq!(read(&format!("{text}\n\nBe brief.")), Some(("2026-12-24".into(), expected)));
        assert_eq!(read(&text.replace("Each one's", "Every one's")), None);
        assert_eq!(read(&text.replacen("- Ada", "- Eve", 1)), None);
    }
}
