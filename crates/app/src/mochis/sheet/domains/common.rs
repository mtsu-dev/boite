//! The rules that hold for all the domains of a merged mochi, apart from how Boite begins its instructions.

use crate::{form::Form, texts::Text};
use api::mochis::Draft;

const COMMON: Text = Text("Common rules", "Règles communes");
const COMMON_HINT: Text = Text(
    "What holds for every domain. The rules of one domain are on its card.",
    "Ce qui vaut pour tous les domaines. Les règles d'un seul domaine sont sur sa carte.",
);
const WROTE: Text =
    Text("What Boite wrote at the merge (kept by Boite)", "Ce que Boite a écrit au regroupement (géré par Boite)");

/// What the person wrote for all of its domains, without how Boite begins its instructions. That can be read under it.
pub fn common(form: &mut Form, own: &Draft) -> Option<String> {
    let words = form.view.set.words;
    let [start, gap, rules] = apart(&own.instructions).unwrap_or(["", "", &own.instructions]);
    let written = form.prose(words.say(COMMON), words.say(COMMON_HINT), rules, "");
    if !start.is_empty() && form.unfold(words.say(WROTE)) {
        form.note(start, form.view.set.theme.muted);
    }
    written.map(|written| join(start, gap, &written))
}

/// How Boite begins the instructions of one that it merged, as the core writes it, the air after it, and the rest.
fn apart(text: &str) -> Option<[&str; 3]> {
    const EACH: &str = "Each one's role, instructions and memory are now its notebook:";
    const WHEN: &str = "When a subject of one of those domains comes up, read its notebook first and follow the instructions there for that domain.";
    let mut lines = text.split('\n');
    let first = lines.next()?;
    let begins = first.starts_with("You are ") && first.ends_with(", which are archived.") && lines.next()? == EACH;
    let last = lines.find(|line| !line.starts_with("- "))?;
    if !begins || last != WHEN {
        return None;
    }
    let (start, rest) = text.split_at(text.find(WHEN)? + WHEN.len());
    let rules = rest.trim_start();
    Some([start, &rest[..rest.len() - rules.len()], rules])
}

fn join(start: &str, gap: &str, rules: &str) -> String {
    match rules.trim() {
        "" => start.into(),
        _ if start.is_empty() => rules.into(),
        _ => format!("{start}{}{rules}", if gap.contains('\n') { gap } else { "\n\n" }),
    }
}

#[test]
fn the_start_of_a_merge_stays_as_boite_wrote_it() {
    let start = "You are Ops, made on 2026-12-24 from Ada and Bea, which are archived.\nEach one's role, instructions and memory are now its notebook:\n- Ada: notebook ada (`boite mochi memory --domain ada`)\nWhen a subject of one of those domains comes up, read its notebook first and follow the instructions there for that domain.";
    assert_eq!(apart(start), Some([start, "", ""]));
    let whole = join(start, "", "Be brief.");
    assert_eq!(apart(&whole), Some([start, "\n\n", "Be brief."]));
    assert_eq!(join(start, "\n\n", " "), start);
    assert_eq!(apart(&whole.replace("- Ada", "* Ada")), None);
    assert_eq!(apart("You are a cook."), None);
    assert_eq!(join("", "", "Mine."), "Mine.");
}
