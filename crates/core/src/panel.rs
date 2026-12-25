//! What an agent asks a person to look at: beside its conversation, or in the window of the app.
//!
//! It is told to those who are there, and kept nowhere: the answer says whether anybody was.

use crate::{
    App, browser,
    error::{Error, Result},
    files, group,
    router::{Ctx, Routes},
    settings::experiments,
};
use api::{
    Audience, ThreadId, Time,
    panel::{Delivered, Open, OpenParams, Requested, Reveal, RevealParams, Revealed, Shown, Surface, Target},
    threads::Thread,
};
use serde_json::json;
use std::path::Path;
use tokio::task::spawn_blocking;

pub fn routes(routes: &mut Routes) {
    routes.call::<Open, _>(open);
    routes.call::<Reveal, _>(reveal);
}

async fn open(ctx: Ctx, OpenParams { thread_id, surface, boiteos }: OpenParams) -> Result<Shown> {
    let cwd = files::folder(ctx.app, thread_id).await?;
    browser::learn(ctx.app, ctx.caller, thread_id, boiteos);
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
            let (found, _) = files::a_file(cwd, ("panel.open file path", &path))?;
            if line == Some(0) {
                return Err(Error::Invalid("surface.line: expected a line number, from 1".into()));
            }
            Surface::File { path: found.relative, line }
        }
        Surface::Files { path: Some(path) } => {
            let (found, _) = files::a_folder(cwd, ("panel.open files path", &path))?;
            Surface::Files { path: Some(found.relative) }
        }
        // The file may be one that was removed.
        Surface::Diff { path: Some(path) } => {
            Surface::Diff { path: Some(files::inside(cwd, ("panel.open diff path", &path))?.relative) }
        }
        Surface::Browser { url, .. } => {
            if !is_web(&url) {
                return Err(Error::Invalid("surface.url: expected an http:// or https:// address".into()));
            }
            Surface::Browser { url, artifact: None }
        }
        Surface::Design { slug, frame_id } => {
            experiments::refuse_without("design")?;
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

/// Whether a user name or a password is written in an address.
pub fn has_login(url: &str) -> bool {
    let host = url.split_once("://").and_then(|(_, rest)| rest.split(['/', '?', '#']).next());
    host.is_some_and(|host| host.contains('@'))
}

fn is_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.starts_with(|letter: char| letter.is_ascii_alphanumeric())
        && name.chars().all(|letter| letter.is_ascii_alphanumeric() || "_-".contains(letter))
}

/// Another app of the owner wants something shown in the window of this one. What is on another machine is opened there.
async fn reveal(ctx: Ctx, RevealParams { mut target }: RevealParams) -> Result<Delivered> {
    let (Target::Thread { core_id, .. } | Target::Agent { core_id, .. }) = &mut target else {
        return Ok(tell(ctx, target));
    };
    let is_away = is_away(ctx, core_id.as_deref())?;
    if !is_away {
        *core_id = None;
    }
    if let Target::Thread { thread_id: id, .. } = &target {
        let refused =
            |why: String| Err(Error::Wrong(why, json!({ "field": "target.threadId", "expected": "a thread id" })));
        if is_away && !(1..=200).contains(&id.encode_utf16().count()) {
            return refused("ui.reveal target.threadId must be 1 to 200 characters".into());
        }
        let has = |id| ctx.app.read(|view| view.find::<Thread>(id)).map(|found| found.is_some());
        if !is_away && !id.parse().is_ok_and(|id| has(id).unwrap_or_default()) {
            return refused(format!("ui.reveal target.threadId {id} is not a thread of this core"));
        }
    }
    Ok(tell(ctx, target))
}

/// Whether what is to be shown is on another machine, which has to be one we know.
fn is_away(ctx: Ctx, machine: Option<&str>) -> Result<bool> {
    let Some(id) = machine.filter(|id| *id != ctx.app.keys.id) else { return Ok(false) };
    let known = "this core's id, a machine of its group or a machine trusted for coordination";
    let refused = |why: String| Err(Error::Wrong(why, json!({ "field": "target.coreId", "expected": known })));
    if id.len() != 64 || !id.bytes().all(|letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f')) {
        return refused(format!("ui.reveal target.coreId must be {known}, 64 lowercase hex characters"));
    }
    let others = ctx.app.read(|view| group::links::machines(view, ctx.app))?;
    if others.iter().any(|other| other.card.core_id == id) {
        return Ok(true);
    }
    refused(format!("ui.reveal target.coreId {id} is not {known}"))
}

fn tell(ctx: Ctx, target: Target) -> Delivered {
    let mut hub = ctx.app.hub.lock();
    hub.emit(&Revealed { target });
    Delivered { delivered: hub.owners() }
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

    #[test]
    fn a_login_in_an_address_is_before_its_host() {
        for (url, has) in [
            ("https://ada:pass@ink.dev/tray", true),
            ("https://ada@ink.dev?by=1", true),
            ("https://ink.dev?by=ada@ink.dev", false),
            ("https://ink.dev#@tray", false),
            ("https://ink.dev/@ada", false),
        ] {
            assert_eq!(has_login(url), has, "{url}");
        }
    }
}
