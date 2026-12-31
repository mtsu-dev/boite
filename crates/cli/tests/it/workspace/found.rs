//! The files of a project that a person finds by some letters of their names.

use super::add_project;
use crate::core::{Core, Folder, git, repository, soon, write};
use api::{ProjectId, files, projects};
use serde_json::json;
use std::{
    fs::{self, File},
    process::Command,
};

async fn found(core: &Core, project: ProjectId, query: &str) -> Vec<String> {
    let mut files = core.ask::<projects::ListFiles>(json!({ "projectId": project, "query": query })).await.files;
    files.sort();
    files
}

#[tokio::test]
async fn a_repository_inside_a_project_is_looked_through_as_well() {
    let folder = Folder::new();
    let path = repository(&folder);
    let other = folder.path().join("other");
    git(folder.path(), &["clone", "-q", "project", "other"]);
    for name in ["target/wanted.rs", "wanted.rs"] {
        write(&other, name, "");
    }
    write(&other, ".gitignore", "target\n");
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "wanted"]);
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q", other.to_str().unwrap(), "libs/module"];
    git(&path, &add);
    git(&path, &["clone", "-q", other.to_str().unwrap(), "clone"]);
    git(&path, &["worktree", "add", "-q", "-b", "twin", "twin"]);
    write(&path, "twin/wanted.rs", "");
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    assert_eq!(found(&core, project.id, "wanted").await, ["clone/wanted.rs", "libs/module/wanted.rs"]);
    assert_eq!(found(&core, project.id, "libs/module").await.len(), 4, "its files, and not itself");
    core.stop().await;
}

/// As many as a list has room for, and one more in a repository among them.
#[tokio::test]
async fn a_list_that_is_full_says_so() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, "inner/wanted.rs", "");
    git(&path.join("inner"), &["init", "-q"]);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    // Git knows them all, and none is on the disk.
    let blob = git(&path, &["rev-parse", "HEAD:src/main.rs"]);
    let names = folder.path().join("names");
    fs::write(&names, (2..200_000).map(|at| format!("100644 {blob}\t{at}.txt\n")).collect::<String>()).unwrap();
    let mut index = Command::new("git");
    index.current_dir(&path).args(["update-index", "--index-info"]).stdin(File::open(names).unwrap());
    assert!(index.status().unwrap().success());
    let found = core.ask::<projects::ListFiles>(json!({ "projectId": project.id, "query": "main.rs" })).await;
    assert_eq!((found.files, found.capped), (vec!["src/main.rs".to_string()], true));
    core.stop().await;
}

#[tokio::test]
async fn a_project_that_a_repository_around_it_ignores_is_not_empty() {
    let folder = Folder::new();
    let path = folder.path().join("project");
    git(folder.path(), &["init", "-q"]);
    write(folder.path(), ".gitignore", "*\n");
    write(&path, "src/wanted.rs", "");
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    assert_eq!(found(&core, project.id, "wanted").await, ["src/wanted.rs"]);
    core.stop().await;
}

/// On Windows and on a Mac it is looked for beside where it usually is too.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn files_are_found_on_a_machine_without_git() {
    let folder = Folder::new();
    let path = repository(&folder);
    let bin = folder.path().join("bin").to_string_lossy().into_owned();
    let core = Core::start_with(&folder, [("PATH", bin)]).await;
    let project = add_project(&core, &path).await;
    assert_eq!(found(&core, project.id, "main").await, ["src/main.rs"]);
    let thread = core.thread(&folder).await;
    let refused = core.refused::<api::git::Status>(json!({ "threadId": thread.id })).await;
    assert!(refused.message.starts_with("git did not start (could not run git"), "{}", refused.message);
    core.stop().await;
}

#[tokio::test]
async fn a_link_of_a_message_finds_its_file() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, "deep/docs/Guide.md", "");
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let any_case = if cfg!(target_os = "linux") { vec![] } else { vec!["deep/docs/Guide.md"] };
    for (link, wanted) in [
        ("docs/Guide.md", vec!["deep/docs/Guide.md"]),
        ("docs//Guide.md", vec!["deep/docs/Guide.md"]),
        ("./docs/./Guide.md", vec!["deep/docs/Guide.md"]),
        ("DOCS/guide.md", any_case),
        ("nobody.md", vec![]),
    ] {
        let found = core.ask::<files::Locate>(json!({ "threadId": id, "path": link })).await;
        assert_eq!(found, wanted, "{link}");
    }
    core.stop().await;
}

/// The first files it shows are there at once the next time, but not those of a folder that is gone.
#[tokio::test]
async fn a_folder_that_is_gone_shows_no_files() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    assert!(!found(&core, project.id, "").await.is_empty());
    fs::rename(&path, folder.path().join("elsewhere")).unwrap();
    let asked = json!({ "projectId": project.id, "query": "" });
    let is_gone = async || match core.attempt::<projects::ListFiles>(asked.clone()).await {
        Ok(found) => found.files.is_empty(),
        Err(_) => true,
    };
    // The names it read are good for a few seconds more.
    soon("its files are gone too", is_gone).await;
    core.stop().await;
}
