//! What an agent asks a person to look at: beside its conversation, or in the window of the app.
//!
//! It is told to those who are there, and kept nowhere: the answer says whether anybody was.

use crate::{
    App, browser,
    error::{Error, Result, refuse},
    files, group,
    router::{Ctx, Routes},
};
use api::{
    Audience, ThreadId, Time,
    panel::{Delivered, Open, OpenParams, Requested, Reveal, RevealParams, Revealed, Shown, Surface, Target},
    threads::Thread,
};
use std::path::Path;
use tokio::task::spawn_blocking;

pub fn routes(routes: &mut Routes) {
    routes.call::<Open, _>(open);
    routes.call::<Reveal, _>(reveal);
}

async fn open(ctx: Ctx, OpenParams { thread_id, surface }: OpenParams) -> Result<Shown> {
    let cwd = files::folder(ctx.app, thread_id).await?;
    let shown = match spawn_blocking(move || checked(&cwd, surface)).await?? {
        Surface::Browser { url, .. } => {
            browser::show(ctx, thread_id, url).await?;
            ctx.app.hub.lock().is_watched(Audience::Watchers(thread_id))
        }
        surface => show(ctx.app, thread_id, surface),
    };
    Ok(Shown { shown })
}

/// Shows something in the panel of a conversation. Says whether anybody has it open.
pub fn show(app: &App, thread_id: ThreadId, surface: Surface) -> bool {
    let mut hub = app.hub.lock();
    hub.emit(&Requested { thread_id, surface, at: Time::now() });
    hub.is_watched(Audience::Watchers(thread_id))
}

/// The same surface once it is one that a panel can show, its path told from the folder.
pub fn checked(cwd: &Path, surface: Surface) -> Result<Surface> {
    Ok(match surface {
        Surface::File { path, line } => {
            let (found, metadata) = files::existing(cwd, &path)?;
            if !metadata.is_file() {
                refuse!("{path} is not a file.");
            }
            if line == Some(0) {
                return Err(Error::Invalid("surface.line: expected a line number, from 1".into()));
            }
            Surface::File { path: found.relative, line }
        }
        Surface::Files { path: Some(path) } => {
            let (found, metadata) = files::existing(cwd, &path)?;
            if !metadata.is_dir() {
                refuse!("{path} is not a folder.");
            }
            Surface::Files { path: Some(found.relative) }
        }
        // The file may be one that was removed.
        Surface::Diff { path: Some(path) } => Surface::Diff { path: Some(files::inside(cwd, &path)?.relative) },
        Surface::Browser { url, .. } => {
            if !is_web(&url) {
                return Err(Error::Invalid("surface.url: expected an http:// or https:// address".into()));
            }
            Surface::Browser { url, artifact: None }
        }
        Surface::Design { slug, frame_id } => {
            if !slug.iter().chain(&frame_id).all(|name| is_name(name)) {
                return Err(Error::Invalid("surface.slug: expected the name of a design".into()));
            }
            Surface::Design { slug, frame_id }
        }
        Surface::Workflow { run_id: Some(id) } if !id.strip_prefix("wfr_").is_some_and(is_name) => {
            return Err(Error::Invalid("surface.runId: expected the id of a workflow run".into()));
        }
        surface => surface,
    })
}

pub fn is_web(url: &str) -> bool {
    let host = url.split_once("://").filter(|(scheme, _)| matches!(&*scheme.to_lowercase(), "http" | "https"));
    host.is_some_and(|(_, host)| host.starts_with(|letter: char| letter.is_alphanumeric() || letter == '['))
        && !url.contains(|letter: char| letter.is_whitespace() || letter.is_control())
}

fn is_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.starts_with(|letter: char| letter.is_ascii_alphanumeric())
        && name.chars().all(|letter| letter.is_ascii_alphanumeric() || "_-".contains(letter))
}

/// Another app of the owner wants something shown in the window of this one.
async fn reveal(ctx: Ctx, RevealParams { mut target }: RevealParams) -> Result<Delivered> {
    if let Target::Thread { core_id, .. } | Target::Agent { core_id, .. } = &mut target {
        // One without a machine is on this one, for a window that knows of no other.
        core_id.take_if(|id| *id == ctx.app.keys.id);
        if let Some(id) = core_id
            && ctx.app.read(|view| group::member(view, id)).is_err()
        {
            refuse!({ "field": "target.coreId" }, "target.coreId: expected this machine or one of its group");
        }
    }
    match &target {
        // The window finds out when it opens it there.
        Target::Thread { thread_id, core_id: Some(_) } if (1..=200).contains(&thread_id.len()) => {}
        Target::Thread { core_id: Some(_), .. } => {
            refuse!({ "field": "target.threadId" }, "target.threadId: expected 1 to 200 characters")
        }
        Target::Thread { thread_id, .. } => {
            let Ok(id) = thread_id.parse::<ThreadId>() else { return Err(Error::missing("conversation", thread_id)) };
            ctx.app.read(|view| view.get::<Thread>(id).map(drop))?;
        }
        Target::Agent { .. } | Target::Update => {}
    }
    let mut hub = ctx.app.hub.lock();
    hub.emit(&Revealed { target });
    Ok(Delivered { delivered: hub.owners() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_shows_what_it_can() {
        let cwd = std::env::temp_dir().join(format!("boite-panel-{}", std::process::id()));
        std::fs::create_dir_all(cwd.join("src")).unwrap();
        std::fs::write(cwd.join("src/main.rs"), "").unwrap();
        let text = |text: &str| Some(text.to_string());
        let web = |url: &str| Surface::Browser { url: url.into(), artifact: None };
        for (asked, wanted) in [
            (Surface::File { path: "./src/main.rs".into(), line: Some(3) }, true),
            (Surface::File { path: "src/main.rs".into(), line: Some(0) }, false),
            (Surface::File { path: "src".into(), line: None }, false),
            (Surface::Files { path: text("src") }, true),
            (Surface::Files { path: text("src/main.rs") }, false),
            (Surface::Diff { path: text("src/gone.rs") }, true),
            (Surface::Diff { path: text("../other") }, false),
            (web("HTTPS://example.com/a?b"), true),
            (web("http://[::1]:80"), true),
            (web("file:///etc/passwd"), false),
            (web("http://"), false),
            (Surface::Workflow { run_id: text("wfr_abc") }, true),
            (Surface::Workflow { run_id: text("abc") }, false),
            (Surface::Design { slug: text("../x"), frame_id: None }, false),
        ] {
            assert_eq!(checked(&cwd, asked.clone()).is_ok(), wanted, "{asked:?}");
        }
        std::fs::remove_dir_all(cwd).unwrap();
    }
}
