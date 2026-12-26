//! What a routine that ran [apart](super::apart) answered, as the pass was asked to write it.

use super::{facts::Waiting, quiet, words::start};
use api::Time;
use std::mem;

const FINDING: usize = 3_000;

pub const SHAPE: &str = "## Summary
<one or two lines on what this pass did>
## Checked
<what you looked at, with its sources>
## Not checked
<what you could not check, and where the next pass should resume>
## Report
Either one line `[quiet] <what you checked, a few words>` when nothing is new since the last checkpoint,
or a short finding for {name}: a first line `Priority: today`, `Priority: this week` or `Priority: keep`, then what is new, its source, what you did not check and the next step you suggest. Related finds go in one report; nothing the last checkpoint already reported unless it changed.";

/// What a run answered. One that skipped the shape is read whole as its report.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub summary: String,
    pub checked: String,
    not_checked: String,
    pub finding: Option<String>,
    pub priority: &'static str,
}

impl Answer {
    pub fn of(answer: &str) -> Self {
        let (mut parts, mut at, mut report, mut shaped) = (Self::default(), 3, [const { String::new() }; 4], false);
        for line in answer.lines() {
            let title = line.trim_end().trim_end_matches(':').trim_end();
            let marks = title.chars().take_while(|letter| *letter == '#').count();
            let title = title[marks..].trim().to_lowercase();
            let names = ["summary", "checked", "not checked", "report"];
            match names.iter().position(|name| *name == title).filter(|_| (1..=3).contains(&marks)) {
                Some(section) => {
                    // What it said ahead of the shape is no part of its report.
                    if !mem::replace(&mut shaped, true) {
                        report[3].clear();
                    }
                    at = section;
                }
                None => report[at] += &format!("{line}\n"),
            }
        }
        let [summary, checked, not_checked, report] = report.map(|text| text.trim().to_string());
        let (priorities, report): (Vec<_>, Vec<_>) = report.lines().partition(|line| priority(line).is_some());
        parts.priority = priorities.first().and_then(|line| priority(line)).unwrap_or("this week");
        let report = report.join("\n").trim().to_string();
        let is_quiet = quiet::is_marked(&report);
        parts.summary = match (shaped, summary.is_empty() && is_quiet) {
            (true, false) => summary,
            (_, true) => report.clone(),
            (false, false) => report.lines().next().unwrap_or_default().into(),
        };
        parts.finding = Some(start(&report, FINDING)).filter(|report| !is_quiet && !report.is_empty());
        Self { checked, not_checked, ..parts }
    }

    /// What the next run reads of it. `hears`: whether the mochi was told, which a full hour keeps from it.
    pub fn kept(&self, now: Time, name: &str, is_new: bool, hears: bool, needs: &[Waiting]) -> String {
        let at = now.iso()[..16].replace('T', " ");
        let said = |text: &str, none: &str| if text.is_empty() { none.to_string() } else { text.into() };
        let (outcome, mut finding) = match &self.finding {
            None => ("quiet".into(), "Nothing new.".into()),
            Some(finding) => {
                let sent = match (is_new, hears) {
                    (true, true) => "Sent to the mochi.",
                    (true, false) => "Not sent, for too many events this hour: report it again if it still holds.",
                    (false, _) => "The same as the last finding sent: not sent again.",
                };
                (format!("finding, priority {}", self.priority), format!("{finding}\n{sent}"))
            }
        };
        if hears && !needs.is_empty() {
            let keys: Vec<_> = needs.iter().map(|event| event.key.as_str()).collect();
            finding += &format!("\nPassed on to the mochi: {}.", keys.join(", "));
        }
        format!(
            "# {name}, {at} UTC\n\nOutcome: {outcome}\n\n## Summary\n{}\n\n## Findings\n{finding}\n\n## Checked\n{}\n\n## Not checked\n{}\n",
            said(&self.summary, "(none)"),
            said(&self.checked, "(not said)"),
            said(&self.not_checked, "(not said)")
        )
    }
}

fn priority(line: &str) -> Option<&'static str> {
    let line = line.trim().to_lowercase();
    let said = line.strip_prefix("priority")?.trim_start().strip_prefix(':')?.trim_start();
    ["today", "this week", "keep"].into_iter().find(|one| said.starts_with(one))
}

/// A cause without the names and numbers that differ from one time to the next.
pub fn alike(cause: &str) -> String {
    let is_name = |word: &str| word.contains('_') && word.chars().any(|letter| letter.is_ascii_digit());
    let words = cause.lines().next().unwrap_or_default().split_whitespace();
    let words =
        words.map(|word| if is_name(word) { "<id>".into() } else { word.replace(|c: char| c.is_ascii_digit(), "#") });
    start(&words.collect::<Vec<_>>().join(" ").to_lowercase(), 200)
}

#[cfg(test)]
mod tests {
    use super::{Answer, alike};

    #[test]
    fn a_run_says_what_it_found_in_a_shape_or_not() {
        for (answer, summary, checked, finding, priority) in [
            (
                "Well.\n## Summary\nLooked.\n### Checked:\nThe tray.\n## Not checked\n## Report\nPriority: today\nIt is empty.",
                "Looked.",
                "The tray.",
                Some("It is empty."),
                "today",
            ),
            ("## Summary\nLooked.\n## Report\n[quiet] the tray", "Looked.", "", None, "this week"),
            ("[quiet] the tray", "[quiet] the tray", "", None, "this week"),
            ("It is empty.\nAll of it.", "It is empty.", "", Some("It is empty.\nAll of it."), "this week"),
            ("## Report\npriority : KEEP it\nA leaf.", "", "", Some("A leaf."), "keep"),
        ] {
            let said = Answer::of(answer);
            let of = (&*said.summary, &*said.checked, said.finding.as_deref(), said.priority);
            assert_eq!(of, (summary, checked, finding, priority), "{answer}");
        }
    }

    #[test]
    fn a_cause_is_the_same_whatever_its_numbers() {
        assert_eq!(alike("Turn turn_8fk2 took 31 s\nmore"), alike("turn turn_1aaa took 4 s").replace('#', "##"));
        assert_ne!(alike("No paper."), alike("No ink."));
    }
}
