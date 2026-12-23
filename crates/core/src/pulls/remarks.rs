//! What people and bots write on a pull request, and whether it wants something of an agent.

use super::news::{after, plain};
use crate::{token, words};

/// Characters of one that are quoted.
const QUOTED: usize = 200;
const HIDDEN: (&str, &str) = ("<!--", "-->");
const FOLDED: (&str, &str) = ("<details>", "</details>");
const CODE: (&str, &str) = ("```", "```");
/// How a bot says that it will not review now.
const NOTICES: [&str; 5] =
    ["review limit reached", "rate limit exceeded", "rate limit reached", "usage limit reached", "review skipped"];
/// The summaries that bots keep writing anew.
const SUMMARIES: [&str; 2] = ["auto-generated comment: summarize by coderabbit.ai", "mtsu-patrol:summary"];
const THANKS: [&str; 8] =
    ["thanks", "thank you", "verified", "you're right", "i withdraw", "understood", "got it", "confirmed"];

#[derive(Clone, Debug)]
pub struct Remark {
    pub id: String,
    pub author: String,
    pub bot: bool,
    pub body: String,
    pub url: String,
    pub at: String,
    /// When a bot wrote it anew. What a person corrects is no news.
    pub edited: Option<String>,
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
    /// When it was last written.
    pub fn moved(&self) -> &str {
        self.edited.as_ref().unwrap_or(&self.at)
    }

    /// Whether somebody else than `viewer` says something. A review that nobody sent yet does not, nor does one that
    /// only holds the lines it is about.
    pub fn is_said(&self, viewer: &str) -> bool {
        let is_sent = match self.state.as_deref() {
            Some("PENDING") => false,
            Some("COMMENTED") => !self.body.trim().is_empty(),
            _ => true,
        };
        is_sent && !self.at.is_empty() && (self.bot || !self.author.eq_ignore_ascii_case(viewer))
    }

    /// What makes it another remark when it changes: neither what GitHub hides, nor spaces.
    pub fn content(&self) -> String {
        format!("{}#{}", self.id, &token::hash(words::line(&without(&self.body, &[HIDDEN])))[..16])
    }

    /// Whether it wants something of the agent. What a person writes always does. What a bot writes does too, unless
    /// it is a notice, or agrees; what it writes `again` only when it counts findings.
    pub fn asks(&self, again: bool) -> bool {
        if !self.bot {
            return true;
        }
        let body = self.body.to_lowercase().replace('\u{2019}', "'");
        let has_some = |none: bool| findings(&body).map_or(none, |count| count > 0);
        match self.kind {
            RemarkKind::Comment if is_notice(&body) => false,
            RemarkKind::Review => {
                self.state.as_deref() == Some("CHANGES_REQUESTED") || has_some(!body.trim().is_empty())
            }
            _ if again || SUMMARIES.iter().any(|mark| body.contains(mark)) => has_some(false),
            RemarkKind::Line { reply: true } => !agrees(&body),
            _ => true,
        }
    }

    pub fn line(&self) -> String {
        let author = match (&*self.author, self.bot && !self.author.ends_with("[bot]")) {
            ("", _) => "someone".into(),
            (author, true) => format!("{author}[bot]"),
            (author, false) => author.to_string(),
        };
        let place = self.path.as_ref().map(|path| format!(" on {path}")).unwrap_or_default();
        let mut said = words::line(&without(&self.body, &[HIDDEN, FOLDED]));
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
        let rest = body.split_once(sign)?.1.trim_start_matches(['*', ' ', '(']);
        rest.split(|digit: char| !digit.is_ascii_digit()).next()?.parse::<u32>().ok()
    };
    match (after("actionable comments posted:"), after("outside diff range comments")) {
        (None, None) if body.contains("**no comments posted**") => Some(0),
        (None, None) => body.contains("**comments posted**").then_some(1),
        (posted, outside) => Some(posted.unwrap_or(0) + outside.unwrap_or(0)),
    }
}

/// A bot saying that it will not review now, or not any more.
fn is_notice(body: &str) -> bool {
    let is_one = |line: &str| {
        let line = line.trim_start_matches(['>', ' ', '\t']);
        let title = line.trim_start_matches('#');
        title.len() < line.len() && NOTICES.iter().any(|notice| title.trim_start().starts_with(notice))
    };
    ["", "the ", "your "].iter().any(|whose| body.contains(&format!("you've used all {whose}free")))
        || body.lines().any(is_one)
}

/// A bot that answers the agent by saying it is right, and nothing else. One that takes back what it said goes on to
/// explain the code, so that less turns it around.
fn agrees(body: &str) -> bool {
    let shown = without(body, &[HIDDEN, FOLDED, CODE]);
    let said = words::line(shown.split("\n---\n").next().unwrap_or_default());
    let Some((_, said)) = said.trim_start_matches('`').strip_prefix('@').and_then(|said| said.split_once(' ')) else {
        return false;
    };
    let gives_in = ["i withdraw", "you're right"].iter().any(|word| said.contains(word));
    let words: Vec<_> = said.split(|sign: char| !sign.is_alphanumeric() && sign != '\'').collect();
    let turns = |(at, word): (usize, &&str)| {
        let next = words.get(at + 1).copied().unwrap_or_default();
        match *word {
            "however" | "but" | "still" | "missing" | "incomplete" => true,
            "not" => matches!(next, "yet" | "fully" | "quite"),
            "instead" | "doesn't" => !gives_in,
            "does" => next == "not" && !gives_in,
            _ => word.starts_with("reopen"),
        }
    };
    THANKS.iter().any(|word| said.starts_with(word)) && !words.iter().enumerate().any(turns)
}

/// A body without what stands between these.
fn without(body: &str, what: &[(&str, &str)]) -> String {
    let mut rest = body.to_string();
    for (from, to) in what {
        while let Some(start) = rest.find(from) {
            let inside = start + from.len();
            let end = rest[inside..].find(to).map_or(rest.len(), |end| inside + end + to.len());
            rest.replace_range(start..end, " ");
        }
    }
    rest
}
