//! What people and bots write on a pull request, and whether it wants something of an agent.

use super::news::{after, plain};

/// Characters of one that are quoted.
const QUOTED: usize = 200;

#[derive(Clone, Debug)]
pub struct Remark {
    pub id: String,
    pub author: String,
    pub bot: bool,
    pub body: String,
    pub url: String,
    pub at: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    /// What a review says.
    pub state: Option<String>,
    pub kind: RemarkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemarkKind {
    Comment,
    Review,
    Line { reply: bool },
}

impl Remark {
    /// Whether it wants something of the agent: what a person writes always does, what a bot writes not always.
    pub fn asks(&self, viewer: &str) -> bool {
        if !self.bot {
            return !self.author.eq_ignore_ascii_case(viewer);
        }
        let body = self.body.to_lowercase();
        let findings = findings(&body);
        match self.kind {
            RemarkKind::Review if self.state.as_deref() == Some("CHANGES_REQUESTED") => true,
            RemarkKind::Review => findings.map_or(!body.trim().is_empty(), |count| count > 0),
            RemarkKind::Comment => findings != Some(0) && !is_notice(&body) && !is_summary(&body),
            RemarkKind::Line { reply } => !(reply && agrees(&flat(&body))),
        }
    }

    pub fn line(&self) -> String {
        let author = if self.author.is_empty() { "someone" } else { &self.author };
        let place = self.path.as_ref().map(|path| format!(" on {path}")).unwrap_or_default();
        let mut said = flat(&self.body);
        if said.chars().count() > QUOTED {
            said = said.chars().take(QUOTED - 3).chain("...".chars()).collect();
        }
        let said = match &self.state {
            state if said.is_empty() => plain(state.as_deref().unwrap_or("reviewed")),
            _ => format!("\"{said}\""),
        };
        format!("{author}{place}: {said}{}", after(&self.url))
    }
}

/// How many findings a bot says its review has.
fn findings(body: &str) -> Option<u32> {
    let after = |sign: &str| {
        let rest = body.split_once(sign)?.1.trim_start_matches(['*', ' ']);
        rest.split(|digit: char| !digit.is_ascii_digit()).next()?.parse::<u32>().ok()
    };
    match (after("actionable comments posted:"), after("outside diff range comments (")) {
        (None, None) => body.contains("**no comments posted**").then_some(0),
        (posted, outside) => Some(posted.unwrap_or(0) + outside.unwrap_or(0)),
    }
}

/// A bot saying that it will not review now.
fn is_notice(body: &str) -> bool {
    let notices =
        ["review limit reached", "rate limit exceeded", "rate limit reached", "usage limit reached", "review skipped"];
    let title = |line: &str| {
        line.trim_start_matches(['>', ' '])
            .strip_prefix('#')
            .map(|line| line.trim_start_matches(['#', ' ']).to_string())
    };
    body.contains("used all your free")
        || body.contains("used all the free")
        || body.lines().filter_map(title).any(|title| notices.iter().any(|notice| title.starts_with(notice)))
}

/// The summary that a bot keeps rewriting, unless it counts findings.
fn is_summary(body: &str) -> bool {
    let marks = ["auto-generated comment: summarize by coderabbit.ai", "mtsu-patrol:summary"];
    marks.iter().any(|mark| body.contains(mark)) && findings(body).is_none()
}

/// A bot that answers the agent by saying it is right, and nothing else.
fn agrees(said: &str) -> bool {
    let said = said.trim_start_matches('`');
    let said = said.strip_prefix('@').and_then(|said| said.split_once(' ')).map_or(said, |(_, said)| said);
    let thanks = ["thanks", "thank you", "verified", "you're right", "i withdraw", "understood", "got it", "confirmed"];
    let doubts = ["however", "but", "still", "not", "missing", "incomplete", "instead", "doesn't"];
    let word = |word: &str| doubts.contains(&word.trim_matches(|sign: char| !sign.is_alphanumeric()));
    thanks.iter().any(|word| said.starts_with(word)) && !said.split(' ').any(word)
}

/// What a body says, on one line and without what GitHub hides.
fn flat(body: &str) -> String {
    let mut rest = body.to_string();
    for (from, to) in [("<!--", "-->"), ("<details>", "</details>")] {
        while let Some(start) = rest.find(from) {
            let end = rest[start..].find(to).map_or(rest.len(), |end| start + end + to.len());
            rest.replace_range(start..end, " ");
        }
    }
    rest.split_whitespace().collect::<Vec<_>>().join(" ")
}
