//! Which project a plain yes to a request shares.

use crate::store::Store;
use api::{
    ProjectId,
    contacts::Request,
    projects::{Project, ProjectKind},
};

/// Those it can be: not the folder of the conversations of no project, nor one that is put away.
pub fn projects(store: &Store) -> impl Iterator<Item = &Project> {
    store.projects.iter().filter(|project| project.kind != Some(ProjectKind::Drafts) && project.archived != Some(true))
}

/// `https://host/owner/website.git` and `git@host:owner/website` both name `website`.
fn repository(remote: &str) -> Option<String> {
    let name = remote.trim().trim_end_matches('/').rsplit(['/', ':']).next()?.to_lowercase();
    Some(name.strip_suffix(".git").unwrap_or(&name).to_string()).filter(|name| !name.is_empty())
}

/// That of the conversation it names, else the one called as its repository or as the project it comes from, else the
/// one the person was in last.
pub fn chosen(store: &Store, asked: &Request) -> Option<ProjectId> {
    let of = |thread| store.thread(thread)?.project_id;
    let target = asked.target.as_ref().and_then(|target| of(target.thread_id.thread()?));
    if let Some(target) = target.filter(|target| projects(store).any(|project| project.id == *target)) {
        return Some(target);
    }
    let named = |name: String| {
        let folder = |project: &Project| {
            project.path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().map(str::to_lowercase)
        };
        projects(store).find(|project| project.name.to_lowercase() == name || folder(project).as_ref() == Some(&name))
    };
    let names = [
        asked.git_remote.as_deref().and_then(repository),
        asked.from.project.as_ref().map(|project| project.trim().to_lowercase()),
    ];
    let named = names.into_iter().flatten().filter(|name| !name.is_empty()).find_map(named);
    let last = || {
        let mine = |id: &ProjectId| projects(store).any(|project| project.id == *id);
        let threads = store.threads.iter().filter_map(|thread| Some((thread.project_id?, thread.updated_at)));
        threads.filter(|(id, _)| mine(id)).max_by_key(|(_, at)| *at).map(|(id, _)| id)
    };
    named.map(|project| project.id).or_else(last).or_else(|| Some(projects(store).next()?.id))
}

#[test]
fn a_repository_is_named_by_the_end_of_its_address() {
    assert_eq!(repository("https://host/owner/Website.git").as_deref(), Some("website"));
    assert_eq!(repository("git@host:owner/website/").as_deref(), Some("website"));
    assert_eq!(repository(" "), None);
}
