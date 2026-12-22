//! Councils: several models answer one request, each alone and read-only, with a score out of 10.

use crate::{
    AGENT,
    Audience::Everyone,
    CouncilId, DEVICE, ThreadId, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How many members sit.
pub const MEMBERS: std::ops::RangeInclusive<usize> = 2..=6;
/// The longest request, and the longest word on what changed since the last round.
pub const REQUEST: usize = 12_000;
/// The longest part of a member's own.
pub const ROLE: usize = 200;
/// The longest round, in minutes.
pub const LONGEST: u32 = 120;

/// Who writes a post, when it is not a member.
pub const OWNER: &str = "owner";
/// The conversation that started the council, on what changed.
pub const AUTHOR: &str = "author";
/// The salon itself.
pub const SYSTEM: &str = "system";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// A round is under way.
    Running,
    /// The round is over, and the members stay for the next one.
    Waiting,
    /// Closed between two rounds.
    Done,
    /// Cut during a round.
    Stopped,
    Failed,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

/// What keeps a member from changing anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadOnly {
    /// The plan mode of its agent.
    Native,
    /// Boite, which refuses all that it asks leave for.
    Approvals,
    /// Only what it is told.
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    /// `p1`, `p2` and so on.
    pub id: String,
    /// The name of its model, which no other member has.
    pub name: String,
    /// What `@` finds it by in the salon.
    pub handle: String,
    pub provider_id: String,
    pub model: String,
    pub effort: Option<String>,
    /// What it alone is told beside the request.
    #[serde(default, skip_serializing_if = "none")]
    pub role: Option<String>,
    pub thread_id: Option<ThreadId>,
    pub read_only: ReadOnly,
    /// The rounds that it did not answer.
    pub absent: Vec<u32>,
    /// Whether its answer of this round is still to come.
    pub pending: bool,
    /// One per round, if it gave one.
    pub scores: Vec<Option<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Council {
    pub id: CouncilId,
    pub request: String,
    /// Where the answers go.
    pub parent_thread_id: ThreadId,
    /// Where the owner follows it.
    pub salon_thread_id: ThreadId,
    /// The one under way, or the last one.
    pub round: u32,
    /// Those that were played to their end.
    pub rounds_done: u32,
    pub status: Status,
    pub members: Vec<Member>,
    pub timeout_minutes: u32,
    /// Why it stopped or failed.
    pub note: Option<String>,
    /// Whether the conversation has the answers of the last round.
    pub delivered: bool,
    pub round_deadline: Option<Time>,
    /// What its members lack, said once at the start.
    pub warnings: Vec<String>,
    pub created_at: Time,
    pub updated_at: Time,
    pub finished_at: Option<Time>,
    /// Goes up with each change of it or of its posts.
    pub version: u64,
}

impl Council {
    /// The section of its scores, the same for a pull request and for the salon.
    pub fn table(&self) -> String {
        let line = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
        let rounds = 0..self.rounds_done as usize;
        let head = rounds.clone().map(|round| format!("Round {}", round + 1));
        let mut table = format!("## Council review\n\nRounds: {}\n\n", self.rounds_done);
        table += &line(["Delegate".into()].into_iter().chain(head).collect());
        table += &line(vec!["---".into(); rounds.len() + 1]);
        for member in &self.members {
            let scores = rounds.clone().map(|round| member.score(round));
            table += &line([member.label().replace('|', "\\|")].into_iter().chain(scores).collect());
        }
        table.truncate(table.trim_end().len());
        table
    }
}

impl Member {
    /// Its name, its effort and the start of its role.
    pub fn label(&self) -> String {
        let more: Vec<_> = self.effort.iter().cloned().chain(self.brief()).collect();
        if more.is_empty() { self.name.clone() } else { format!("{} ({})", self.name, more.join(", ")) }
    }

    /// Its role on one line, as much as a row can hold.
    pub fn brief(&self) -> Option<String> {
        const MOST: usize = 40;
        let role = self.role.as_deref()?.split_whitespace().collect::<Vec<_>>().join(" ");
        if role.chars().count() <= MOST {
            return Some(role).filter(|role| !role.is_empty());
        }
        Some(role.chars().take(MOST - 3).collect::<String>().trim_end().to_string() + "...")
    }

    /// What it runs on, as a council is asked for one.
    pub fn route(&self) -> String {
        let effort = self.effort.as_ref().map(|effort| format!(":{effort}")).unwrap_or_default();
        format!("{}/{}{effort}", self.provider_id, self.model)
    }

    /// Its score of a round, counted from 0, in words.
    pub fn score(&self, round: usize) -> String {
        match self.scores.get(round) {
            Some(Some(score)) => format!("{score}/10"),
            _ => "no score".into(),
        }
    }
}

/// Something said in the salon.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Post {
    pub id: String,
    pub council_id: CouncilId,
    /// Its place, from 1.
    pub seq: u32,
    /// The round it is about, or the one that the words of the owner wait for.
    pub round: u32,
    /// A member, or [`OWNER`], [`AUTHOR`] or [`SYSTEM`].
    pub author: String,
    pub text: String,
    /// The only member that reads it.
    pub to: Option<String>,
    /// The words of the owner that it answers.
    pub in_reply_to: Option<String>,
    pub created_at: Time,
}

methods! {
    Start = "council.start" (StartParams) -> Council, AGENT;
    /// The same members review again, from zero.
    Again = "council.again" (AgainParams) -> Council, AGENT;
    /// Those of one conversation, or all of them, the newest first.
    List = "council.list" (ListParams) -> Councils, DEVICE | AGENT;
    Get = "council.get" (CouncilParams) -> Whole, DEVICE;
    Table = "council.table" (OwnParams) -> Scores, AGENT;
    /// The owner writes in the salon, for the next round.
    Write = "council.post" (WriteParams) -> Post, DEVICE;
    /// Ends the round without those that have not answered.
    CloseRound = "council.closeRound" (CouncilParams) -> Council, DEVICE;
    Stop = "council.stop" (OwnParams) -> Council, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartParams {
    pub thread_id: ThreadId,
    pub request: String,
    /// `provider/model`, or `provider/model:effort`.
    #[serde(default, skip_serializing_if = "none")]
    pub models: Option<Vec<String>>,
    /// For those that name none.
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    /// What some members alone are told, by the name `models` has for them.
    #[serde(default, skip_serializing_if = "none")]
    pub roles: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub timeout_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub request_id: Option<String>,
}

/// A council is named by whatever was typed, so that an answer can say there is none.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgainParams {
    pub council_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub changes: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub request: Option<String>,
    /// The members read what changed too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub send_changes: bool,
    /// The conversation that asks.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub request_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Councils {
    pub councils: Vec<Council>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CouncilParams {
    pub council_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnParams {
    pub council_id: String,
    /// The conversation that asks.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Whole {
    pub council: Council,
    pub posts: Vec<Post>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scores {
    pub table: String,
    pub council: Council,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteParams {
    pub council_id: String,
    pub text: String,
    /// The name of the post, so that a client can repeat it.
    #[serde(default, skip_serializing_if = "none")]
    pub id: Option<String>,
}

events! {
    Changed = "council.changed", |_| Everyone, DEVICE;
}

/// A council or its posts are not what they were.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub council_id: CouncilId,
    /// The conversation that started it.
    pub thread_id: ThreadId,
    pub salon_thread_id: ThreadId,
    pub version: u64,
}
