//! The windows of this machine, for an agent that has to see what it builds: an editor, a game, an installer. They are
//! only looked at: nothing here moves one, raises one or types in one.
//!
//! What may be seen is decided [here](Rights), once. A program that is excluded is never shown. One that its project
//! does not allow waits for a person to answer a [card](consent), and its titles are told to nobody, for they can name a
//! document, a mail or an account. A picture goes to the [file](output) it was asked for and to the conversation, and
//! never to a log.

mod capture;
mod consent;
mod output;
mod panel;
pub mod picture;

pub use consent::{recover, waiting};

use crate::{
    App, artifacts,
    attachments::in_background,
    error::{Error, Result, refuse},
    router::{Ctx, Routes},
    settings::settings,
    store::{Db, Document, Tx},
    waits::Waits,
};
use api::{
    ProjectId, ThreadId,
    threads::{Thread, ThreadParams},
    windows::{
        self, Allowed, AllowedApp, Allowlist, CaptureKind, Clip, Close, Closed, Consent, EXCLUDED, Frame, List, Listed,
        Revoke, Screenshot, Target, Watch, WindowId,
    },
};
use host::{
    compared,
    windows::{Trouble, Window},
};
use serde_json::json;
use std::path::Path;

/// How many windows a refusal names.
const NAMED: usize = 20;

#[derive(Default)]
pub struct Windows {
    cards: Waits,
    panels: panel::Panels,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(list);
    routes.call::<Screenshot, _>(capture::screenshot);
    routes.call::<Clip, _>(capture::clip);
    routes.call::<Watch, _>(panel::watch);
    routes.call::<Frame, _>(panel::frame);
    routes.write::<Close>(|tx, ThreadParams { thread_id }| {
        tx.get::<Thread>(thread_id)?;
        Ok(Closed { closed: panel::close(tx, thread_id) })
    });
    routes.write::<Consent>(consent::answer);
    routes.read::<Allowlist>(|view, asked| Ok(Allowed { apps: apps(view, asked.project_id)? }));
    routes.write::<Revoke>(|tx, asked| {
        let mut apps = apps(tx, asked.project_id)?;
        apps.retain(|app| compared(&app.path) != compared(&asked.path));
        apps.put(tx, asked.project_id)?;
        Ok(Allowed { apps })
    });
}

/// A conversation is put away: its panel and the cards it waits for close.
pub fn close_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    panel::close(tx, thread);
    consent::close_all(tx, thread)?;
    tx.then(move |app| output::erase(app, thread));
    Ok(())
}

async fn list(Ctx { app, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Listed> {
    let thread = active(app, thread_id)?;
    let (windows, reason) = match in_background(|| Ok(host::windows::list())).await? {
        Ok(windows) => (windows, None),
        Err(trouble) => (vec![], Some(told(trouble).problem().message)),
    };
    let rights = app.read(|view| Rights::of(view, &thread))?;
    let windows = windows.iter().map(|window| rights.shown(window)).collect();
    Ok(Listed { windows, support: reason.into(), watch: app.windows.panels.shown(thread_id, &rights) })
}

/// A conversation that somebody may still look at something for.
fn active(app: &'static App, thread: ThreadId) -> Result<Thread> {
    let thread = app.read(|view| view.get::<Thread>(thread))?;
    if thread.archived {
        refuse!({ "field": "archived", "expected": false }, "This conversation is archived: a window is only looked at for one that is open.");
    }
    Ok(thread)
}

/// Finds the window that is meant, once it may be looked at. Gives with it whether the project allows its program from
/// now on, rather than a person this once.
async fn granted(ctx: Ctx, thread: &Thread, target: &Target, kind: CaptureKind) -> Result<(Window, bool)> {
    let (app, now) = (ctx.app, || in_background(|| host::windows::list().map_err(told)));
    // The conversation has to say what was looked at, and asks a person in it.
    app.read(|view| artifacts::last_turn(view, thread.id))?;
    let (windows, rights) = (now().await?, app.read(|view| Rights::of(view, thread))?);
    let window = rights.find(windows, target)?;
    rights.check(&window)?;
    if rights.allows(&window) {
        return Ok((window, true));
    }
    let lasts = consent::ask(ctx, thread, &window, kind).await?;
    // That can take minutes. Its number may be that of another window since, and what is excluded may have changed.
    let Some(window) = now().await?.into_iter().find(|now| is_same(now, &window)) else {
        return Err(told(Trouble::Gone));
    };
    app.read(|view| Rights::of(view, thread))?.check(&window)?;
    Ok((window, lasts))
}

/// Whether both are one window: a number is given again once its window closed.
fn is_same(one: &Window, other: &Window) -> bool {
    (one.id, one.pid, compared(&one.path)) == (other.id, other.pid, compared(&other.path))
}

/// What a project shows its agents, and what nobody is shown.
struct Rights {
    allowed: Vec<String>,
    excluded: Vec<String>,
}

impl Rights {
    fn of(db: &Db, thread: &Thread) -> Result<Self> {
        let allowed = thread.project_id.map_or(Ok(vec![]), |project| apps(db, project))?;
        let excluded = settings(db)?.window_capture_exclusions;
        Ok(Self {
            allowed: allowed.iter().map(|app| compared(&app.path)).collect(),
            excluded: excluded.0.iter().map(|program| program.0.to_lowercase()).collect(),
        })
    }

    /// By the name of its program or by its whole path, and never by their case: too much is better than too little.
    fn excludes(&self, window: &Window) -> bool {
        let (name, path) = (name(&process(window)), window.path.to_lowercase());
        let is_it = |program: &str| self::name(program) == name || program == path;
        EXCLUDED.contains(&&*name) || self.excluded.iter().any(|program| is_it(program))
    }

    fn allows(&self, window: &Window) -> bool {
        !window.path.is_empty() && !self.excludes(window) && self.allowed.contains(&compared(&window.path))
    }

    /// A window as a client may know it.
    fn shown(&self, window: &Window) -> windows::Window {
        let allowed = self.allows(window);
        windows::Window {
            id: WindowId(window.id),
            process: process(window),
            pid: window.pid,
            width: window.width,
            height: window.height,
            minimized: window.is_minimized,
            title: Some(window.title.clone()).filter(|title| allowed && !title.is_empty()),
            allowed,
            excluded: self.excludes(window).then_some(true),
        }
    }

    fn find(&self, windows: Vec<Window>, target: &Target) -> Result<Window> {
        let is_it = |window: &Window| match target {
            Target::Id(id) => window.id == id.0,
            Target::Process(program) => name(&process(window)) == name(&program.0),
            Target::Title(part) => self.allows(window) && window.title.to_lowercase().contains(&part.0.to_lowercase()),
        };
        let mut found: Vec<_> = windows.into_iter().filter(is_it).collect();
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => {
                let of = match target {
                    Target::Title(_) => ", and titles only for the programs that this project allows",
                    Target::Id(_) | Target::Process(_) => "",
                };
                refuse!("There is no such window: `boite window list` shows them{of}.")
            }
            several => {
                let line = |window: &Window| {
                    let windows::Window { id, process, width, height, title, .. } = self.shown(window);
                    format!("  {id}  {process}  {width}x{height}  {}", title.unwrap_or_default()).trim_end().to_string()
                };
                let named: Vec<_> = found.iter().take(NAMED).map(line).collect();
                refuse!("{several} windows fit. Name one with --id:\n{}", named.join("\n"))
            }
        }
    }

    /// Whether a window may be looked at, once somebody allows it.
    fn check(&self, window: &Window) -> Result<()> {
        if self.excludes(window) {
            refuse!(
                "{} is never shown: password managers, the screens where a person signs in and the programs excluded \
                 in Settings are out of reach.",
                process(window)
            );
        }
        if window.is_minimized {
            return Err(told(Trouble::Minimized));
        }
        if window.path.is_empty() {
            refuse!("The system does not say which program window {} belongs to, so nobody can allow it.", window.id);
        }
        Ok(())
    }
}

impl Document for Vec<AllowedApp> {
    const NAME: &'static str = "windows";
    type Id = ProjectId;
}

/// The programs a project allows.
fn apps(db: &Db, project: ProjectId) -> Result<Vec<AllowedApp>> {
    db.get::<api::projects::Project>(project)?;
    Vec::of(db, project)
}

/// What the projects of the Boite before this one allow, in the place of those that `moved` there, each by its project
/// and its path.
pub fn take_over<'a>(
    tx: &mut Tx,
    programs: Vec<(ProjectId, AllowedApp)>,
    moved: impl Iterator<Item = &'a str>,
) -> Result<()> {
    for (project, path) in moved.filter_map(|name| name.split_once('/')) {
        let Ok(project) = project.parse::<ProjectId>() else { continue };
        let mut apps = Vec::<AllowedApp>::of(tx, project)?;
        apps.retain(|app| compared(&app.path) != compared(path));
        apps.put(tx, project)?;
    }
    for (project, program) in programs {
        let mut apps = Vec::<AllowedApp>::of(tx, project)?;
        if apps.iter().all(|app| compared(&app.path) != compared(&program.path)) {
            apps.push(program);
            apps.put(tx, project)?;
        }
    }
    Ok(())
}

/// The file name of its program.
fn process(window: &Window) -> String {
    let name = Path::new(&window.path).file_name().map(|name| name.to_string_lossy().into_owned());
    name.unwrap_or_else(|| "unknown".into())
}

/// The name of a program as names are compared.
fn name(program: &str) -> String {
    let name = program.trim().to_lowercase();
    name.strip_suffix(".exe").map_or(name.clone(), str::to_string)
}

/// What an agent reads of it.
fn told(trouble: Trouble) -> Error {
    match trouble {
        Trouble::Unavailable(why) => Error::Unavailable(why),
        Trouble::Gone => Error::Because(
            "This window closed. List them again.".into(),
            json!({ "says": "window-closed", "code": "gone" }),
        ),
        Trouble::Minimized => {
            let why = "This window is minimized. Somebody has to restore it first.";
            Error::Because(why.into(), json!({ "code": "minimized" }))
        }
        Trouble::Failed(why) => Error::Because(
            format!("The window could not be captured: {why}."),
            json!({ "says": "window-capture", "why": why }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{Rights, name};
    use api::{rules::Program, windows::Target};
    use host::windows::Window;

    fn window(id: u64, path: &str, title: &str) -> Window {
        let (path, title) = (path.into(), title.into());
        Window { id, pid: 7, path, title, width: 640, height: 480, is_minimized: false }
    }

    fn rights(allowed: &[&str], excluded: &[&str]) -> Rights {
        let own = |programs: &[&str]| programs.iter().map(ToString::to_string).collect();
        Rights { allowed: own(allowed), excluded: own(excluded) }
    }

    #[test]
    fn a_title_is_told_only_for_an_allowed_program() {
        let (editor, mail) = (window(1, "/opt/editor", "main.rs"), window(2, "/opt/mail", "Your invoice"));
        let rights = rights(&["/opt/editor"], &[]);
        assert_eq!(rights.shown(&editor).title.as_deref(), Some("main.rs"));
        let shown = rights.shown(&mail);
        assert!(shown.title.is_none() && !shown.allowed);
        // Nor does a search tell that there is such a title.
        let asked = Target::Title(api::rules::Name("invoice".into()));
        let refused = rights.find(vec![editor.clone(), mail.clone()], &asked).unwrap_err().problem().message;
        assert!(refused.contains("no such window") && !refused.contains("mail"), "{refused}");
        // Nor what several windows are told apart by.
        let both = vec![mail, window(3, "/opt/mail", "Another")];
        let refused = rights.find(both, &Target::Process(Program("MAIL.exe".into()))).unwrap_err().problem().message;
        assert!(refused.contains("2 windows fit") && !refused.contains("invoice"), "{refused}");
    }

    #[test]
    fn an_excluded_program_stays_out_of_reach_even_if_it_is_allowed() {
        let rights = rights(&["/opt/KeePassXC", "/opt/notes", "/opt/bank"], &["notes.exe", "/opt/bank"]);
        for path in ["/opt/KeePassXC", "/opt/notes", "/opt/bank"] {
            let window = window(1, path, "a secret");
            let shown = rights.shown(&window);
            assert!(shown.excluded == Some(true) && !shown.allowed && shown.title.is_none(), "{path}");
            assert!(rights.check(&window).unwrap_err().problem().message.contains("never shown"), "{path}");
        }
        assert!(rights.check(&window(1, "/opt/other", "")).is_ok());
        // What has no known program cannot be allowed.
        assert!(rights.check(&window(1, "", "")).is_err());
    }

    #[test]
    fn a_program_is_known_by_its_name_on_every_system() {
        assert_eq!(name(" Unity.EXE "), "unity");
        assert_eq!(name("blender"), "blender");
    }
}
