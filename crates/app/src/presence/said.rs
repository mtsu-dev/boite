//! The words of it, in English whatever the window speaks: the friends of a person read them, each in their language.

use super::Shares;
use api::{Time, presence::Activity};

/// They refuse a line that is longer.
const LONGEST: usize = 128;

/// One conversation at work.
#[derive(PartialEq)]
pub struct Work {
    pub project: Option<String>,
    /// Another one gave it its work.
    pub is_child: bool,
    /// When it last changed: the latest names its project first.
    pub at: Time,
}

/// What is known of the day. Nothing before the core said it.
#[derive(Default)]
pub struct Counts {
    pub tokens: Option<u64>,
    pub whips: Option<u64>,
    /// Since when something works.
    pub since: Option<Time>,
}

/// `4.2M`, and never the comma of another language.
fn short(count: u64) -> String {
    let mut shown = count as f64;
    for unit in ["", "K", "M", "B"] {
        let rounded = if unit.is_empty() { shown } else { (shown * 10.0).round() / 10.0 };
        if rounded < 1000.0 {
            return format!("{rounded}{unit}");
        }
        shown /= 1000.0;
    }
    format!("{}T", (shown * 10.0).round() / 10.0)
}

fn several(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

fn line(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= LONGEST {
        return text.into();
    }
    text.chars().take(LONGEST - 1).chain(['.']).collect()
}

/// The line under the first: the tokens of the day, its cracks when they are shared, or both.
fn second(tokens: Option<u64>, whips: Option<u64>) -> Option<String> {
    let whips = whips.map(|whips| format!("{} whip{}", short(whips), if whips == 1 { "" } else { "s" }));
    match (tokens.map(short), whips) {
        (Some(tokens), Some(whips)) => Some(format!("{tokens} tokens today - {whips}")),
        (Some(tokens), None) => Some(format!("{tokens} tokens burned today")),
        (None, Some(whips)) => Some(format!("{whips} today")),
        (None, None) => None,
    }
}

pub fn activity(work: &[Work], shares: &Shares, counts: &Counts) -> Activity {
    let state = second(counts.tokens, shares.whips.then(|| counts.whips.unwrap_or_default()));
    let mut latest: Vec<_> = work.iter().collect();
    latest.sort_by_key(|one| std::cmp::Reverse(one.at));
    let children = work.iter().filter(|one| one.is_child).count();
    let parts = [(work.len() - children, "agent"), (children, "sub agent")];
    let who: Vec<_> = parts.iter().filter(|(count, _)| *count > 0).map(|(count, one)| several(*count, one)).collect();
    let mut projects: Vec<_> =
        latest.iter().filter_map(|one| one.project.as_deref()).filter(|name| !name.is_empty()).collect();
    let mut seen = std::collections::HashSet::new();
    projects.retain(|name| shares.projects && seen.insert(*name));
    let who = who.join(" - ");
    let details = match projects[..] {
        _ if work.is_empty() => "Idle".into(),
        [] => who,
        [project] => format!("{who} on {project}"),
        [project, ..] => format!("{who} on {project} +{}", projects.len() - 1),
    };
    let started_at = counts.since.filter(|_| !work.is_empty());
    Activity { details: line(&details), state, started_at, button: Some("Get Boite".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(project: Option<&str>, is_child: bool, at: i64) -> Work {
        Work { project: project.map(Into::into), is_child, at: Time(at) }
    }

    #[test]
    fn friends_read_what_the_person_shares_and_no_more() {
        let work = [of(Some("shop"), false, 1), of(Some("site"), false, 3), of(Some("site"), true, 2)];
        let counts = Counts { tokens: Some(4_249_000), whips: None, since: Some(Time(1)) };
        let said = |shares: &Shares| {
            let said = activity(&work, shares, &counts);
            (said.details, said.state.unwrap_or_default())
        };
        assert_eq!(said(&Shares::default()), ("2 agents - 1 sub agent".into(), "4.2M tokens burned today".into()));
        let shares = Shares { projects: true, whips: true };
        assert_eq!(said(&shares), ("2 agents - 1 sub agent on site +1".into(), "4.2M tokens today - 0 whips".into()));

        let idle = activity(&[], &shares, &counts);
        assert_eq!((&*idle.details, idle.started_at), ("Idle", None));
        let long = "n".repeat(300);
        assert_eq!(activity(&[of(Some(&long), false, 1)], &shares, &counts).details.chars().count(), LONGEST);
    }

    #[test]
    fn a_count_is_short() {
        let all = [950, 1000, 1234, 999_960, 100_500, 7_000_000_000];
        assert_eq!(all.map(short), ["950", "1K", "1.2K", "1M", "100.5K", "7B"]);
    }
}
