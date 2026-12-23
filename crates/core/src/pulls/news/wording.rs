//! The words an agent is told changes in.

use super::{Change, Kind};
use crate::pulls::{reading::Run, remarks::Remark};

/// Lines of a list.
const LISTED: usize = 10;
const DELEGATED: &str = "While you watch a pull request, your answer to this update shows in your parent's conversation \
                         without waking its agent: when your parent must decide or know something now, write to it \
                         with `boite send <parent-thread-id> <text>`. Your answer reaches its agent again once you \
                         watch no pull request.";

pub fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

/// `CHANGES_REQUESTED` as a person would write it.
pub fn plain(word: &str) -> String {
    word.to_lowercase().replace('_', " ")
}

/// A check that failed, with how when that is not by failing.
pub fn failure(run: &Run) -> String {
    let how = if run.conclusion == "FAILURE" { "".into() } else { format!(" ({})", run.conclusion.to_lowercase()) };
    format!("{}{how}{}", run.name, after(&run.url))
}

pub fn after(url: &str) -> String {
    if url.is_empty() { String::new() } else { format!(" {url}") }
}

impl Change {
    pub(super) fn new(kind: Kind, on: &str, items: Vec<(String, String)>) -> Self {
        Self { kind, on: on.into(), items }
    }

    pub fn said(remarks: &[Remark]) -> Self {
        let items = remarks.iter().map(|remark| (remark.id.clone(), remark.line())).collect();
        Self::new(Kind::Remarks, "", items)
    }

    pub(super) fn lines(&self) -> Vec<String> {
        let Self { kind, on, items } = self;
        let first = items.first().map_or("", |item| &item.1);
        let head = match kind {
            Kind::Base => return vec![format!("- Base {on} {first}")],
            Kind::Passed => return vec![format!("- {first} on {on}.")],
            Kind::Failed => format!("- Checks failed on {on}:"),
            Kind::Remarks if items.len() == 1 => "- 1 new comment or review:".into(),
            Kind::Remarks => format!("- {} new comments or reviews:", items.len()),
            Kind::Conflict => format!("- The branch now conflicts with {on}."),
            Kind::Behind => format!(
                "- The branch is behind {on}, which requires it up to date before merging: merge {on} into it if your \
                 task asks for the merge."
            ),
            Kind::Dequeued => format!(
                "- It left the merge queue of {on} without merging: read why on the pull request, fix it and queue it \
                 again if your task asks for the merge."
            ),
            Kind::Merged => format!("- {on} merged the pull request; its watch ended."),
            Kind::Closed => format!("- {on} closed the pull request; its watch ended."),
        };
        let more = items.len().checked_sub(LISTED).filter(|more| *more > 0).map(|more| format!("  - and {more} more"));
        let listed = items.iter().take(LISTED).map(|item| format!("  - {}", item.1));
        [head].into_iter().chain(listed).chain(more).collect()
    }

    fn label(&self) -> &'static str {
        match self.kind {
            Kind::Base => "base check failed",
            Kind::Failed => "checks failed",
            Kind::Passed => "checks passed",
            Kind::Remarks => "new comments",
            Kind::Conflict => "merge conflict",
            Kind::Dequeued => "left the merge queue",
            Kind::Behind => "behind base",
            Kind::Merged => "merged",
            Kind::Closed => "closed",
        }
    }
}

/// The words that wake an agent, and the line a person sees in their place. A `delegated` one has a parent, whose agent
/// its answer does not wake.
pub fn message(updates: &[(u64, String, Vec<Change>)], hint: Option<&str>, delegated: bool) -> (String, String) {
    let (these, they) = if updates.len() == 1 { ("this pull request", "it") } else { ("these pull requests", "they") };
    let mut lines = vec![format!("Boite is watching {these} for you and {they} changed.")];
    let mut labels = vec![];
    for (number, url, changes) in updates {
        lines.push(format!("Pull request #{number} ({url}):"));
        lines.extend(changes.iter().flat_map(Change::lines));
        labels.push(format!("#{number}: {}", changes.iter().map(Change::label).collect::<Vec<_>>().join(", ")));
    }
    let then = "Look into each item and act on it as your task requires, then end your turn: Boite keeps watching and \
                wakes you on the next change, so do not poll. `boite pr unwatch <url>` stops a watch.";
    lines.extend([String::new(), then.into()]);
    lines.extend(hint.map(str::to_string));
    lines.extend(delegated.then(|| DELEGATED.to_string()));
    (lines.join("\n"), format!("Pull request update, {}", labels.join("; ")))
}
