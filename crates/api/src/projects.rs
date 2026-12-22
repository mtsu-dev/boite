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
    /// The folder is gone from the disk.
    #[serde(default, skip_serializing_if = "none")]
    pub missing: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub kind: Option<ProjectKind>,
    #[serde(default, skip_serializing_if = "none")]
    pub archived: Option<bool>,
    /// New conversations start in a worktree unless told otherwise.
    #[serde(default, skip_serializing_if = "none")]
    pub worktree_default: Option<bool>,
    /// The worktree of a conversation that is over goes once nothing in it would be lost. On unless turned off.
    #[serde(default, skip_serializing_if = "none")]
    pub auto_remove_worktrees: Option<bool>,
    /// The agent of a conversation whose pull requests are all merged is asked whether it is done. On unless turned off.
    #[serde(default, skip_serializing_if = "none")]
    pub auto_archive_merged_pr: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub icon: Option<ProjectIcon>,
    #[serde(default, skip_serializing_if = "none")]
    pub category: Option<String>,

    // Of its archived conversations: counted on the way out and never stored.
    #[serde(default, skip_serializing_if = "none")]
    pub archived_threads: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub done_threads: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub archived_activity_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectKind {
    /// Where conversations about no project in particular go.
    Drafts,
}

/// What stands for a project in the sidebar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProjectIcon {
    /// Its logo, which `projects.icon` gives.
    Image { version: String },
    /// What it is made with, by the names of `TECH_ICON_IDS`.
    Tech { id: String },
}

/// A group of projects, named and ordered by the person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
}

methods! {
    List = "projects.list" (Empty) -> Vec<Project>, DEVICE;
    Add = "projects.add" (AddParams) -> Project, DEVICE;
    Rename = "projects.rename" (RenameParams) -> Project, DEVICE;
    Remove = "projects.remove" (ProjectParams) -> Done, OWNER;
    Archive = "projects.archive" (ArchiveParams) -> Project, DEVICE;
    SetWorktreeDefault = "projects.setWorktreeDefault" (SwitchParams) -> Project, OWNER;
    SetAutoRemoveWorktrees = "projects.setAutoRemoveWorktrees" (SwitchParams) -> Project, OWNER;
    SetAutoArchiveMergedPr = "projects.setAutoArchiveMergedPr" (SwitchParams) -> Project, OWNER;
    /// Looks at its folder again.
    Look = "projects.git" (ProjectParams) -> Looked, DEVICE;
    /// The folders of the machine, to choose a project among them.
    Browse = "projects.browse" (BrowseParams) -> Browsed, DEVICE;
    ListFiles = "projects.files" (FilesParams) -> Files, DEVICE;
    Drafts = "projects.drafts" (Empty) -> Project, DEVICE;
    Icon = "projects.icon" (ProjectParams) -> IconImage, DEVICE;
    RefreshIcon = "projects.refreshIcon" (ProjectParams) -> Project, OWNER;
    Categories = "projects.categories" (Empty) -> Vec<Category>, DEVICE;
    AddCategory = "projects.addCategory" (AddCategoryParams) -> Category, DEVICE;
    RenameCategory = "projects.renameCategory" (RenameCategoryParams) -> Category, DEVICE;
    RemoveCategory = "projects.removeCategory" (CategoryParams) -> Done, DEVICE;
    OrderCategories = "projects.orderCategories" (OrderParams) -> Vec<Category>, DEVICE;
    SetCategory = "projects.setCategory" (SetCategoryParams) -> Project, DEVICE;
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

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveParams {
    pub project_id: ProjectId,
    /// Absent archives it; `false` brings it back.
    #[serde(default, skip_serializing_if = "none")]
    pub archived: Option<bool>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchParams {
    pub project_id: ProjectId,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Looked {
    pub repository: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub missing: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BrowseParams {
    /// The home folder when absent.
    #[serde(default, skip_serializing_if = "none")]
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Browsed {
    pub path: String,
    pub parent: Option<String>,
    pub directories: Vec<Folder>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesParams {
    pub project_id: ProjectId,
    pub query: String,
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

/// The files that answer a query, the best first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Files {
    pub files: Vec<String>,
    pub total: usize,
    /// There were too many to look at them all.
    pub capped: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IconImage {
    pub version: String,
    pub data_url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddCategoryParams {
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryParams {
    pub category_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameCategoryParams {
    pub category_id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderParams {
    pub category_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetCategoryParams {
    pub project_id: ProjectId,
    pub category_id: Option<String>,
}

events! {
    Updated = "project.updated", |_| Everyone, DEVICE;
    Added = "project.added", |_| Everyone, DEVICE;
    Removed = "project.removed", |_| Everyone, DEVICE;
    CategoriesChanged = "project.categories", |_| Everyone, DEVICE;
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CategoriesChanged {
    pub categories: Vec<Category>,
}
