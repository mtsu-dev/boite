//! The plan that an agent hands over before it changes anything, or writes out under the heading "Plan".

use api::messages::Part;

/// The call with which an agent hands it over.
const HANDED: &str = "ExitPlanMode";

/// The plan that a part of a message is, if it is one.
pub fn of(part: &Part) -> Option<&str> {
    match part {
        Part::Tool(call) if call.name == HANDED => {
            call.input.get("plan")?.as_str().filter(|plan| !plan.trim().is_empty())
        }
        Part::Text(text) => written(&text.text).map(|_| &*text.text),
        _ => None,
    }
}

/// Whether a part is a plan of which this window has no words yet.
pub fn comes(part: &Part) -> bool {
    matches!(part, Part::Tool(call) if call.name == HANDED && call.input_deferred == Some(true))
}

/// What comes under the heading "Plan" that a text opens with.
pub fn written(text: &str) -> Option<&str> {
    let (first, rest) = text.trim_start().split_once('\n')?;
    let name = first.trim_start_matches('#');
    let is_heading = (1..=6).contains(&(first.len() - name.len())) && name.starts_with([' ', '\t']);
    (is_heading && name.trim().eq_ignore_ascii_case("plan")).then_some(rest)
}

/// Its steps with a box: those that are ticked, and all.
pub fn steps(plan: &str) -> (usize, usize) {
    let boxes = plan.lines().filter_map(|line| {
        let line = line.trim_start();
        let digits = line.trim_start_matches(|sign: char| sign.is_ascii_digit());
        let item = if digits.len() < line.len() {
            digits.strip_prefix(['.', ')'])
        } else {
            line.strip_prefix(['-', '*', '+'])
        };
        let item = item.filter(|item| item.starts_with([' ', '\t']))?.trim_start().strip_prefix('[')?;
        let mut signs = item.chars();
        signs.next().filter(|_| signs.next() == Some(']'))
    });
    let ticked: Vec<_> = boxes.filter(|sign| " xX".contains(*sign)).map(|sign| sign != ' ').collect();
    (ticked.iter().filter(|ticked| **ticked).count(), ticked.len())
}

/// The file it is kept in, by its first heading or its first line: plain letters, and a number when that is taken.
pub fn file(plan: &str, taken: &[String]) -> String {
    let lines = || plan.lines().map(str::trim).filter(|line| !line.is_empty());
    let heading = |line: &&str| line.trim_start_matches('#').starts_with([' ', '\t']) && line.starts_with('#');
    let title = lines().find(heading).or_else(|| lines().next()).unwrap_or_default().trim_start_matches('#').trim();
    let mut name = String::new();
    for sign in title.chars().filter(|sign| !"*_`".contains(*sign)).take(80).flat_map(char::to_lowercase) {
        match plain(sign) {
            Some(letter) => name.push(letter),
            None if !name.is_empty() && !name.ends_with('-') => name.push('-'),
            None => {}
        }
    }
    name.truncate(48);
    let name = name.trim_end_matches('-');
    let base = if name.is_empty() { "plan".into() } else { format!("plan-{name}") };
    let names = std::iter::once(format!("{base}.md")).chain((2..).map(|number| format!("{base}-{number}.md")));
    let is_free = |name: &String| !taken.iter().any(|known| known.eq_ignore_ascii_case(name));
    names.into_iter().find(is_free).unwrap_or_default()
}

/// A letter without its accent, or nothing for what is no letter of a file.
fn plain(sign: char) -> Option<char> {
    const ACCENTS: [(&str, char); 8] = [
        ("àáâãäå", 'a'),
        ("ç", 'c'),
        ("èéêë", 'e'),
        ("ìíîï", 'i'),
        ("ñ", 'n'),
        ("òóôõö", 'o'),
        ("ùúûü", 'u'),
        ("ýÿ", 'y'),
    ];
    let accent = || ACCENTS.iter().find(|(accents, _)| accents.contains(sign)).map(|(_, plain)| *plain);
    if sign.is_ascii_alphanumeric() { Some(sign) } else { accent() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_named_by_its_title() {
        assert_eq!(file("# Réparer le *vélo*, vite !\nx", &[]), "plan-reparer-le-velo-vite.md");
        assert_eq!(file("Go\n## Then", &["PLAN-THEN.md".into(), "plan-then-2.md".into()]), "plan-then-3.md");
        assert_eq!(file("???", &[]), "plan.md");
    }

    #[test]
    fn a_plan_counts_its_boxes_and_loses_its_heading() {
        assert_eq!(steps("- [x] a\n  1. [ ] b\n* [X] c\n- d\n-[x] e\n- [é] f"), (2, 3));
        assert_eq!(written("\n## plan \n- a"), Some("- a"));
        assert_eq!((written("Plan\na"), written("# Plan B\na"), written("# Plan")), (None, None, None));
    }
}
