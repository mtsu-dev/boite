//! What stands for a project in the sidebar.

use crate::core::{Core, Folder, write};
use api::{
    Empty,
    projects::{self, Project, ProjectIcon, Updated},
};
use serde_json::json;
use std::fs;

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>";

fn tech(project: &Project) -> Option<&str> {
    match &project.icon {
        Some(ProjectIcon::Tech { id }) => Some(id),
        _ => None,
    }
}

#[tokio::test]
async fn a_project_has_the_icon_of_its_folder() {
    let folder = Folder::new();
    let path = folder.path().join("shop");
    write(&path, "go.mod", "module x");
    let mut core = Core::start(&folder).await;
    let added = core.ask::<projects::Add>(json!({ "path": path })).await;
    assert!(added.icon.is_none(), "nobody waits for it");
    let about = json!({ "projectId": added.id });
    let told = core.hear::<Updated>(|told| told.0.id == added.id).await.0;
    assert_eq!(tech(&told), Some("go"));
    let problem = core.refused::<projects::Icon>(about.clone()).await;
    assert_eq!(problem.data.unwrap()["projectId"], json!(added.id), "it has no image");

    write(&path, "logo.svg", SVG);
    let fresh = core.ask::<projects::RefreshIcon>(about.clone()).await;
    let Some(ProjectIcon::Image { version }) = fresh.icon.clone() else { panic!("{fresh:?}") };
    let told = core.hear::<Updated>(|_| true).await.0;
    assert_eq!(told.icon, fresh.icon);
    let image = core.ask::<projects::Icon>(about.clone()).await;
    assert_eq!((version.len(), &image.version), (12, &version));
    assert!(image.data_url.starts_with("data:image/svg+xml;base64,"), "{}", image.data_url);

    // The same again is no news. What it has comes back with it.
    core.ask::<projects::RefreshIcon>(about.clone()).await;
    core.ask::<projects::Remove>(about.clone()).await;
    core.refused::<projects::Icon>(about.clone()).await;
    let heard: Vec<_> = core.heard().into_iter().map(|told| told.name).collect();
    assert!(!heard.iter().any(|name| name == "project.updated"), "{heard:?}");
    let again = core.ask::<projects::Add>(json!({ "path": path })).await;
    assert_eq!((again.id, again.icon), (added.id, fresh.icon));
    assert_eq!(core.ask::<projects::Icon>(about.clone()).await.data_url, image.data_url);

    // One that never had any is looked at after the first list of a run, and nobody waits for that either.
    fs::remove_file(path.join("logo.svg")).unwrap();
    fs::remove_file(path.join("go.mod")).unwrap();
    assert!(core.ask::<projects::RefreshIcon>(about).await.icon.is_none());
    core.stop().await;
    write(&path, "Cargo.toml", "[package]");
    let mut core = Core::start(&folder).await;
    assert!(core.call::<projects::List>(Empty {}).await.iter().all(|project| project.icon.is_none()));
    let told = core.hear::<Updated>(|told| told.0.icon.is_some()).await.0;
    assert_eq!((told.id, tech(&told)), (added.id, Some("rust")));
    core.stop().await;
}
