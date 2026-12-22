//! Conversations that an agent had outside Boite, and that a person brings in.

use crate::{
    AccountId, Json, OWNER, ProjectId, ThreadId, Time, call::methods, projects::ProjectParams, threads::Thread,
};
use serde::{Deserialize, Serialize};

methods! {
    /// Those that Claude Code and Codex keep of the folder of a project, the newest first.
    List = "imports.list" (ProjectParams) -> Vec<Importable>, OWNER;
    /// One of them, whole. Its agent goes on with it from the next prompt.
    Run = "imports.run" (RunParams) -> Json<Thread>, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Importable {
    pub provider_id: String,
    pub account_id: AccountId,
    /// Every account that keeps its conversations in the same folder.
    pub account_ids: Vec<AccountId>,
    /// What its agent calls it.
    pub session_id: String,
    pub file: String,
    pub title: String,
    pub started_at: Time,
    pub updated_at: Time,
    pub bytes: u64,
    /// The conversation it is already.
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunParams {
    pub project_id: ProjectId,
    pub account_id: AccountId,
    pub session_id: String,
}
