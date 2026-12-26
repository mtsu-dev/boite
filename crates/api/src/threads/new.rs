//! What a conversation is made of, and the prompt that comes with it.

use super::PermissionMode;
use crate::{AccountId, ProjectId, ThreadId, context::Asked, messages::Attachment, none, turns::StartParams};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateParams {
    pub project_id: ProjectId,
    pub provider_id: String,
    pub account_id: AccountId,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub cwd: Option<String>,
    /// Works in a new worktree of the project, on a branch of its own.
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<NewWorktree>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub speed: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub permission_mode: Option<PermissionMode>,
    /// Only in the drafts, in a folder the core makes for it.
    #[serde(default)]
    pub incognito: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Asked>,
    /// What this connection had [prepared](crate::composer::Prepare) for it, under a name of its own.
    #[serde(default, skip_serializing_if = "none")]
    pub preparation_id: Option<String>,
    /// A client that lost the answer asks again under the same id, and gets the conversation that it made.
    #[serde(default, skip_serializing_if = "none")]
    pub client_request_id: Option<String>,
    /// The caller hears its events at once, without opening it.
    #[serde(default)]
    pub subscribe: bool,
    /// Its first prompt, so that a client far away waits for one trip and not for two. The client asks for that turn as
    /// for any other once it has the conversation, under the same request: it hears then why there is none, and a core
    /// that does not know of this starts it.
    #[serde(default, skip_serializing_if = "none")]
    pub first: Option<First>,
}

/// A prompt for a conversation that is not there yet.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct First {
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachment_ids: Vec<Option<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview_references: Vec<Value>,
    #[serde(default, skip_serializing_if = "none")]
    pub client_request_id: Option<String>,
}

impl First {
    pub fn of(self, thread_id: ThreadId) -> StartParams {
        let Self { prompt, attachments, attachment_ids, preview_references, client_request_id } = self;
        let expected_selection_version = None;
        StartParams {
            thread_id,
            prompt,
            attachments,
            attachment_ids,
            preview_references,
            expected_selection_version,
            client_request_id,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NewWorktree {
    /// Named by the core when absent.
    #[serde(default, skip_serializing_if = "none")]
    pub branch: Option<String>,
}
