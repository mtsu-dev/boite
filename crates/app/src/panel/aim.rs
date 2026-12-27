//! What an agent wants a person to see in the panel, and where in it. It comes to the front of its conversation, and
//! waits there when another one is on screen. While the person writes in the panel, it waits behind what they write in.

use super::{Layout, Surface, Wish};
use crate::markdown;
use api::{
    ThreadId, Time, browser, mobiles, panel,
    panel_apps::{self, Change},
    windows,
};
use client::Told;

/// How long ago a device that was just opened was, in milliseconds.
const JUST: i64 = 2000;

pub struct Brought {
    pub thread: ThreadId,
    pub surface: Surface,
    /// Where in it: the number of a line, a folder, a file that changed, an address, or a design and its frame.
    pub at: Option<String>,
}

/// What this event brings, if it brings anything.
pub fn brings(told: &Told) -> Option<Brought> {
    if let Ok(changed) = told.read::<windows::Changed>() {
        return changed.watch.map(|_| Brought { thread: changed.thread_id, surface: Surface::Window, at: None });
    }
    if let Ok(changed) = told.read::<browser::Changed>() {
        let shown = changed.show && changed.live;
        return shown.then_some(Brought { thread: changed.thread_id, surface: Surface::Browser, at: None });
    }
    if let Ok(changed) = told.read::<panel_apps::Changed>() {
        let app = Surface::App(changed.id);
        return (changed.change == Change::Open).then_some(Brought {
            thread: changed.thread_id,
            surface: app,
            at: None,
        });
    }
    if let Ok(changed) = told.read::<mobiles::Changed>() {
        // One that was open already changed for another reason.
        let opened = changed.sessions.iter().any(|one| Time::now().0 - one.opened_at.0 < JUST);
        return opened.then_some(Brought { thread: changed.thread_id, surface: Surface::Devices, at: None });
    }
    let panel::Requested { thread_id: thread, surface, .. } = told.read().ok()?;
    let (surface, at) = match surface {
        panel::Surface::File { path, line } => (Surface::File(path), line.map(|line| line.to_string())),
        panel::Surface::Files { path } => (Surface::Files, path),
        panel::Surface::Diff { path } => (Surface::Changes, path),
        panel::Surface::Browser { url, .. } => (Surface::Browser, Some(url)),
        panel::Surface::Trace => (Surface::Trace, None),
        panel::Surface::Tasks => (Surface::Tasks, None),
        panel::Surface::Workflow { run_id } => (Surface::Agents, run_id),
        panel::Surface::Design { slug, frame_id } => {
            let at = slug.map(|slug| format!("{slug}#{}", frame_id.unwrap_or_default()));
            (Surface::Design, at)
        }
    };
    Some(Brought { thread, surface, at })
}

/// A file has one tab, whichever of its lines a person goes to.
pub(super) fn at_line(wish: Wish) -> (Wish, Option<String>) {
    let Wish::Show(Surface::File(path)) = &wish else { return (wish, None) };
    let (path, line) = markdown::lined(path);
    (Wish::Show(Surface::File(path.into())), line.map(|line| line.to_string()))
}

impl Layout {
    /// Puts it in front in its conversation, on screen or not, or `behind` what is.
    pub fn bring(&mut self, Brought { thread, surface, at }: Brought, behind: bool) {
        let tabs = self.of.iter_mut().find(|(of, _)| *of == thread).map(|(_, tabs)| tabs);
        match tabs.filter(|tabs| behind && tabs.open && tabs.front().is_some_and(|front| *front != surface)) {
            Some(tabs) => {
                if !tabs.surfaces.contains(&surface) {
                    tabs.surfaces.push(surface.clone());
                }
                tabs.later = Some((surface, at));
            }
            None => self.go(thread, Wish::Show(surface), at),
        }
    }

    /// Does what was wanted, and goes to that place in what comes in front.
    pub(super) fn go(&mut self, thread: ThreadId, wish: Wish, at: Option<String>) {
        self.change(thread, wish);
        if let Some((_, tabs)) = self.of.last_mut().filter(|_| at.is_some()) {
            tabs.aim = at;
        }
    }

    /// Where to look in what is in front, said once.
    pub(super) fn aim(&mut self, thread: ThreadId) -> Option<String> {
        let tabs = &mut self.of.iter_mut().find(|(of, _)| *of == thread)?.1;
        let front = tabs.surfaces.get(tabs.at);
        let later = tabs.later.take_if(|(surface, _)| Some(&*surface) == front);
        tabs.aim.take().or_else(|| later?.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_names_a_line_in_one_tab() {
        for (path, said) in [
            ("src/a.rs", ("src/a.rs", None)),
            ("src/a.rs:12", ("src/a.rs", Some("12"))),
            ("src/a.rs:12:4", ("src/a.rs", Some("12"))),
            ("src/a.rs#L12", ("src/a.rs", Some("12"))),
            ("odd:name", ("odd:name", None)),
        ] {
            let (wish, line) = at_line(Wish::Show(Surface::File(path.into())));
            assert!(matches!(wish, Wish::Show(Surface::File(path)) if path == said.0));
            assert_eq!(line.as_deref(), said.1);
        }
    }

    #[test]
    fn what_an_agent_brings_waits_where_it_works() {
        let (mut layout, here, there) = (Layout::default(), ThreadId::new(), ThreadId::new());
        layout.change(here, Wish::Show(Surface::Tasks));
        let file = Surface::File("src/main.rs".into());
        layout.bring(Brought { thread: there, surface: file.clone(), at: Some("12".into()) }, false);
        assert!(layout.shows(here, &Surface::Tasks), "what a person looks at stays");
        assert!(layout.shows(there, &file));
        assert_eq!((layout.aim(there).as_deref(), layout.aim(there)), (Some("12"), None), "it goes there once");
        layout.bring(Brought { thread: there, surface: file.clone(), at: Some("40".into()) }, false);
        layout.go(there, Wish::Flip("a.rs".into()), None);
        assert_eq!(layout.aim(there).as_deref(), Some("40"), "what the surface asks for itself changes nothing");
        layout.bring(Brought { thread: there, surface: file.clone(), at: Some("40".into()) }, false);
        layout.change(there, Wish::Show(Surface::Tasks));
        assert_eq!(layout.aim(there), None, "the place was in what the person left");
        layout.bring(Brought { thread: there, surface: file.clone(), at: Some("7".into()) }, true);
        assert!(layout.shows(there, &Surface::Tasks), "what a person writes in stays");
        assert_eq!(layout.aim(there), None);
        layout.change(there, Wish::Show(file));
        assert_eq!(layout.aim(there).as_deref(), Some("7"), "it goes there once the person comes");
    }
}
