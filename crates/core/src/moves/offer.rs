//! What crosses from one machine to the other. The TypeScript core says it in the same words, so nothing here changes;
//! and whoever hears it believes none of it before it is [checked](Offer::check).

use crate::error::{Error, Result, refuse};
use api::{Done, Time, messages::Role, moves::Link, threads::PermissionMode};
use serde::{Deserialize, Serialize};

/// The files of a conversation may weigh this in all, and travel in pieces of this size.
pub const MOST: usize = 8 << 20;
pub const PIECE: usize = 128 << 10;
/// How much of what was said goes along: messages, their characters as JavaScript counts them, and their bytes.
pub const MESSAGES: usize = 200;
pub const CHARACTERS: usize = 48_000;
pub const BYTES: usize = 120_000;
/// How many first commits tell a repository from another, and how many commits both may have.
pub const ROOTS: usize = 200;
const CANDIDATES: usize = 64;

/// One step of a move. Each may come twice.
#[derive(Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum Asked {
    /// Which projects are the same as this one, and which of these commits they have.
    Find {
        identity: Identity,
        #[serde(default)]
        candidates: Vec<Commit>,
    },
    /// Some of the files.
    Chunk {
        id: String,
        index: usize,
        data: String,
    },
    /// All the rest. It is made ready, and shown to nobody.
    #[serde(deserialize_with = "api::apart")]
    Prepare(Box<Offer>),
    /// Publishes it.
    Activate {
        id: String,
    },
    Discard {
        id: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    #[serde(deserialize_with = "api::apart")]
    Found(Vec<Match>),
    Thread {
        thread: Link,
    },
    /// The last word on a move.
    Refused {
        refused: String,
    },
    Done(Done),
}

/// What a project is on every machine that has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Identity {
    Folder { name: String },
    Git { remote: Option<String>, roots: Vec<Commit> },
}

impl Identity {
    pub fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Folder { name }, Self::Folder { name: other }) => name == other,
            (Self::Git { remote: Some(remote), .. }, Self::Git { remote: Some(other), .. }) => remote == other,
            (Self::Git { roots, .. }, Self::Git { roots: others, .. }) => {
                roots.iter().any(|root| others.contains(root))
            }
            _ => false,
        }
    }
}

/// The name of a commit, which git can be given as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Commit(pub String);

impl TryFrom<String> for Commit {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        let is_one = [40, 64].contains(&name.len()) && name.bytes().all(|it| matches!(it, b'0'..=b'9' | b'a'..=b'f'));
        if is_one { Ok(Self(name)) } else { Err("expected a Git commit hash".into()) }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub project_id: String,
    pub project: String,
    pub head: Option<Commit>,
    /// The newest of the candidates that it has.
    pub base: Option<Commit>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub id: String,
    pub project_id: String,
    pub identity: Identity,
    pub from: Link,
    pub agent: Agent,
    pub workspace: Option<Work>,
    pub history: History,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub provider_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    /// Of a conversation always the default: what an agent may do is a matter of each machine.
    pub permission_mode: PermissionMode,
}

/// What the files are, besides the pieces: the commit under them, and how many of the bytes are the commits, what is
/// staged, what is not, and what git does not follow.
#[derive(Serialize, Deserialize)]
pub struct Work {
    pub head: Commit,
    pub branch: Option<String>,
    /// Where in the repository the agent works.
    pub subdirectory: String,
    pub sizes: [usize; 4],
}

/// The end of what was said, as text.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub messages: Vec<Said>,
    /// How many came before.
    pub omitted: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Said {
    pub role: Role,
    pub text: String,
    /// Which turn it is of. The oldest is 0.
    pub turn: usize,
    pub at: Time,
}

/// The id of a move, which names files here.
pub fn check_id(id: &str) -> Result<()> {
    let is_one = id
        .strip_prefix("tm_")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|it| it.is_ascii_digit() || it.is_ascii_lowercase()));
    if is_one && id.len() <= 128 { Ok(()) } else { Err(Error::Refused("id: expected a thread move ID".into())) }
}

pub fn check_find(identity: &Identity, candidates: &[Commit]) -> Result<()> {
    if matches!(identity, Identity::Git { roots, .. } if roots.len() > ROOTS) {
        refuse!("project.roots: expected up to {ROOTS} Git root commits");
    }
    if candidates.len() > CANDIDATES {
        refuse!("candidates: expected up to {CANDIDATES} Git commits");
    }
    Ok(())
}

impl Offer {
    pub fn check(&self) -> Result<()> {
        check_find(&self.identity, &[])?;
        let names = [&self.from.thread_id, &self.from.title, &self.from.project_id, &self.from.project];
        if names.iter().any(|name| name.is_empty() || length(name) > 512) {
            refuse!("from: expected names of 1 to 512 characters");
        }
        self.workspace.as_ref().map_or(Ok(()), Work::check)?;
        self.history.check()
    }
}

impl Work {
    pub fn check(&self) -> Result<()> {
        if self.sizes.iter().try_fold(0_usize, |sum, size| sum.checked_add(*size)).is_none_or(|sum| sum > MOST) {
            return Err(too_large());
        }
        let is_name = |name: &str| !["", ".", ".."].contains(&name) && !name.contains(['\\', ':', '\0']);
        let within = self.subdirectory.is_empty() || self.subdirectory.split('/').all(is_name);
        if !within || self.subdirectory.len() > 4096 {
            refuse!("workspace.subdirectory: expected a path within the worktree");
        }
        Ok(())
    }
}

impl History {
    pub fn check(&self) -> Result<()> {
        let characters: usize = self.messages.iter().map(|said| length(&said.text)).sum();
        let is_turn = |said: &Said| said.turn <= MESSAGES;
        if self.messages.len() > MESSAGES || characters > CHARACTERS || !self.messages.iter().all(is_turn) {
            refuse!("history: expected {MESSAGES} messages and {CHARACTERS} characters at most");
        }
        Ok(())
    }
}

/// How long JavaScript finds a text.
pub fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

pub fn too_large() -> Error {
    let most = MOST >> 20;
    Error::Refused(format!(
        "The Git work exceeds {most} MiB in a machine move. Push the local commits or reduce the uncommitted changes \
         before trying again."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_path_inside_is_one() {
        let work = |subdirectory: &str| {
            let head = Commit("a".repeat(40));
            Work { head, branch: None, subdirectory: subdirectory.into(), sizes: [0; 4] }.check().is_ok()
        };
        assert!(["", "app", "app/src"].into_iter().all(work));
        assert!(!["/", "..", "a/../..", "a//b", "a/.", "C:/x", "a\\b"].into_iter().any(work));
    }

    #[test]
    fn a_project_is_known_by_its_remote_then_by_its_beginning() {
        let git = |remote: Option<&str>, root: &str| Identity::Git {
            remote: remote.map(Into::into),
            roots: vec![Commit(root.repeat(40))],
        };
        assert!(git(Some("a/b"), "1").is(&git(Some("a/b"), "2")));
        assert!(!git(Some("a/b"), "1").is(&git(Some("a/c"), "1")));
        assert!(git(None, "1").is(&git(Some("a/c"), "1")));
        assert!(!git(None, "1").is(&Identity::Folder { name: "b".into() }));
    }

    #[test]
    fn an_id_names_a_file() {
        assert!(check_id("tm_a1").is_ok());
        assert!(["tm_", "tm_../x", "tm_A", "xx_a1"].into_iter().all(|id| check_id(id).is_err()));
    }
}
