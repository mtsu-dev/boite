//! A path that a text names: found by the core of its conversation, or on this computer when that machine does not have
//! it, then shown in the panel, or outside of the window when it is not of the folder or not of a kind that is read here.

use super::{App, Machines, Order};
use crate::{
    ask::Ask,
    desk::sure::Sure,
    outside::{self, Kind},
    panel::{Brought, Surface, Wish},
    paths,
    store::News,
    texts::{SHOW_IN_FOLDER, Text},
    toasts::nowhere::Nowhere,
};
use api::{
    ThreadId,
    files::{FileParams, List, ListParams, Locate},
};
use egui::Context;
use std::path::{Path, PathBuf};

const NOT_HERE: Text = Text("Not found on this computer", "Introuvable sur cet ordinateur");
const NOT_ON: Text = Text("Not found on {}", "Introuvable sur {}");
const APART: Text = Text("Outside the project on {}", "Hors du projet sur {}");
const ELSEWHERE: Text = Text(
    "Only the computer that holds this file can open it",
    "Seul l'ordinateur qui contient ce fichier peut l'ouvrir",
);
const SEVERAL: Text = Text("{} names several files: ", "{} désigne plusieurs fichiers : ");
const LAUNCH: Text = Text("Launch", "Lancer");
const LAUNCH_IT: Text = Text("Launch {}?", "Lancer {} ?");
const LAUNCHES: Text = Text(
    "{} is a program: it runs on this computer with your rights. Launch it only if you trust where it comes from.",
    "{} est un programme : il s'exécute sur cet ordinateur avec vos droits. Lancez-le seulement si vous savez d'où il vient.",
);

/// Read in the program that the system has for them.
const APPS: [&str; 24] = [
    "aac", "avi", "doc", "docx", "flac", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "odp", "ods", "odt", "ogg", "opus",
    "pdf", "ppt", "pptx", "wav", "webm", "xls", "xlsx", "zip",
];
/// Those that a person who presses them wants to run.
const PROGRAMS: [&str; 17] = [
    "apk", "app", "appimage", "bat", "cmd", "com", "command", "deb", "desktop", "dmg", "exe", "lnk", "msi", "ps1",
    "rpm", "sh", "vbs",
];

/// What a person wants of a file that a text names.
#[derive(Clone, Copy, Debug)]
pub enum With {
    /// At this line.
    Opens(Option<u32>),
    /// In its folder.
    Shows,
    /// Its whole path.
    Copies,
    /// The one from the folder of the conversation.
    CopiesWithin,
}

/// How far a path was followed.
#[derive(Debug)]
pub enum Step {
    /// What the core of the conversation has under this name.
    Found(String, With, Vec<String>),
    /// What this computer has there.
    Here(String, With, Kind),
    /// One of the folder of the conversation, and whether it is a folder itself.
    Within(String, Option<u32>, bool),
}

impl App {
    /// Goes to a file that the conversation in view names.
    pub(super) fn follow(&self, ctx: &Context, path: String, with: With) -> Option<()> {
        let thread_id = self.shown.thread()?;
        if paths::is_foreign(&path, &self.store.os) {
            match with {
                With::Copies | With::CopiesWithin => ctx.copy_text(paths::whole(&path, None)),
                With::Opens(_) | With::Shows => self.look_here(thread_id, &path, with, false),
            }
            return Some(());
        }
        let params = FileParams { thread_id, path: path.clone() };
        self.link.try_ask::<Locate>(params, move |found| match (found, with) {
            (Ok(found), _) => News::Followed(thread_id, Step::Found(path, with, found)),
            // What is written can be copied without the machine.
            (Err(_), With::Copies | With::CopiesWithin) => {
                News::Followed(thread_id, Step::Found(path, with, Vec::new()))
            }
            (Err(problem), _) => News::Refused(problem.message),
        });
        Some(())
    }

    /// Looks for a path on this computer, away from the window: a network drive that sleeps takes seconds to answer.
    fn look_here(&self, thread: ThreadId, path: &str, with: With, found: bool) {
        let path = paths::whole(path, None);
        self.link.aside(move || {
            let kind = outside::kind(Path::new(&path), found);
            News::Followed(thread, Step::Here(path, with, kind))
        });
    }

    /// Goes on with it, unless the person went elsewhere meanwhile.
    pub(super) fn followed(&mut self, ctx: &Context, thread: ThreadId, step: Step) -> Option<()> {
        self.shown.thread().filter(|shown| *shown == thread)?;
        match step {
            Step::Found(path, with, found) => self.found(ctx, thread, (&path, with), &found),
            Step::Here(path, with, kind) => {
                self.had_here(path, with, kind);
                Some(())
            }
            Step::Within(path, _, true) => {
                let brought =
                    Brought { thread, surface: Surface::Files, at: Some(path).filter(|path| !path.is_empty()) };
                self.sidebar.kept.panel.bring(brought, false);
                Some(())
            }
            Step::Within(path, line, false) => {
                let line = line.map(|line| format!(":{line}")).unwrap_or_default();
                self.grant(Wish::Show(Surface::File(path + &line)))
            }
        }
    }

    /// Opens, shows or copies what the core of the conversation found.
    fn found(&mut self, ctx: &Context, thread: ThreadId, (path, with): (&str, With), found: &[String]) -> Option<()> {
        let folder = self.store.thread(thread)?.cwd.clone();
        let whole = paths::whole(if let [one] = found { one } else { path }, Some(&folder));
        let within = paths::within(&folder, &whole);
        let line = match with {
            With::Copies => {
                ctx.copy_text(whole);
                return Some(());
            }
            With::CopiesWithin => {
                // The folder itself has no path from there.
                let within = within.filter(|path| !path.is_empty());
                let within = within.map(|path| if folder.contains('\\') { path.replace('/', "\\") } else { path });
                ctx.copy_text(within.unwrap_or(whole));
                return Some(());
            }
            With::Opens(line) => Some(line),
            With::Shows => None,
        };
        if found.is_empty() {
            // The machine of the conversation is this computer: it has already answered.
            if self.store.afar && paths::is_absolute(path) {
                self.look_here(thread, path, with, false);
            } else {
                self.nowhere(self.missing(!self.store.afar), whole);
            }
            return Some(());
        }
        if found.len() > 1 {
            self.store.problems.say(self.words.fill(SEVERAL, path) + &found.join(", "));
            return None;
        }
        match (line, within) {
            (None, _) if self.store.afar => self.nowhere(self.words.say(ELSEWHERE).into(), whole),
            (None, _) => outside::show(&self.link, self.words, whole.into()),
            (Some(line), Some(within)) if self.store.afar || self.is_read_here(&within) => {
                let params = ListParams { thread_id: thread, path: within.clone() };
                self.link.try_ask::<List>(params, move |list| {
                    News::Followed(thread, Step::Within(within, line, list.is_ok()))
                });
            }
            (Some(_), _) if self.store.afar => self.nowhere(self.words.fill(APART, self.machine()), whole),
            (Some(_), _) => self.look_here(thread, &whole, with, true),
        }
        Some(())
    }

    /// Whether the panel is where a person reads a file of the folder.
    fn is_read_here(&self, path: &str) -> bool {
        let ending = outside::ending(Path::new(path));
        !self.store.reading.outside && !APPS.contains(&&*ending) && !PROGRAMS.contains(&&*ending)
    }

    /// Opens or shows what this computer has there. A program only once the person said so.
    fn had_here(&mut self, path: String, with: With, kind: Kind) {
        let place = PathBuf::from(&path);
        match (kind, with) {
            (Kind::Missing, _) => {
                // One that nothing here can be called was only looked for there.
                let is_asked = !self.store.afar || paths::is_foreign(&path, &self.store.os) || place.is_absolute();
                self.nowhere(self.missing(is_asked), path);
            }
            (_, With::Shows) => outside::show(&self.link, self.words, place),
            (Kind::Read, _) => outside::open(&self.link, self.words, place),
            (Kind::Runs, _) => {
                let (words, shown) = (self.words, place.clone());
                let launches = Ask::by("launch", move |link| outside::launch(link, words, place.clone()));
                let shows = Ask::by("show", move |link| outside::show(link, words, shown.clone()));
                let title = words.fill(LAUNCH_IT, paths::name(&path));
                let sure = Sure::of(title, words.fill(LAUNCHES, &path), LAUNCH, Order::Ask(launches));
                self.sure = Some(sure.or(SHOW_IN_FOLDER, Order::Ask(shows)));
            }
        }
    }

    fn machine(&self) -> &str {
        Machines::of(&self.hub, &self.store, self.shown).name(self.hub.seat)
    }

    fn missing(&self, is_here: bool) -> String {
        if is_here { self.words.say(NOT_HERE).into() } else { self.words.fill(NOT_ON, self.machine()) }
    }

    fn nowhere(&mut self, title: String, path: String) {
        self.toasts.nowhere = Some(Nowhere::new(title, path));
    }
}

impl App {
    /// Opens an address: a page in the browser, a file as what an agent may have made, any other in the program that the system has for it.
    pub(super) fn leave(&self, ctx: &Context, url: String) {
        if let Some(path) = url.strip_prefix("file://") {
            // One of Windows begins with its drive.
            let path = path.strip_prefix('/').filter(|path| path.get(1..2) == Some(":")).unwrap_or(path);
            outside::open(&self.link, self.words, paths::whole(path, None).into());
        } else if url.starts_with("http") {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        } else {
            outside::address(&self.link, self.words, url);
        }
    }
}
