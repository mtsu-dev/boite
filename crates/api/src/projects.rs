//! Projects: the folders Boite works in.

use crate::{
    Audience::Everyone,
    DEVICE, Done, Empty, OWNER, ProjectId, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub path: String,
    pub created_at: Time,
    /// Whether the folder is in a Git repository.
    #[serde(default)]
    pub repository: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub archived: Option<bool>,
}

methods! {
    List = "projects.list" (Empty) -> Vec<Project>, DEVICE;
    Add = "projects.add" (AddParams) -> Project, DEVICE;
    Rename = "projects.rename" (RenameParams) -> Project, DEVICE;
    Remove = "projects.remove" (ProjectParams) -> Done, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddParams {
    pub path: String,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameParams {
    pub project_id: ProjectId,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectParams {
    pub project_id: ProjectId,
}

events! {
    Updated = "project.updated", |_| Everyone, DEVICE;
    Added = "project.added", |_| Everyone, DEVICE;
    Removed = "project.removed", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Project);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Added(pub Project);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    pub project_id: ProjectId,
}
