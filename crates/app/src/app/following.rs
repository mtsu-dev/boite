//! A file that a text names: found by the core, then shown in the panel, or outside of the window when it is not of the
//! folder or not of a kind that is read here.

use super::App;
use crate::{
    outside,
    panel::{Surface, Wish},
    store::News,
    texts::Text,
};
use api::{
    ThreadId,
    files::{FileParams, Locate},
};
use egui::Context;
use std::path::{Component, Path, PathBuf};

const MISSING: Text = Text("Not found on this computer: {}", "Introuvable sur cet ordinateur : {}");
const SEVERAL: Text = Text("{} names several files: ", "{} désigne plusieurs fichiers : ");

/// Read in the program that the system has for them.
const ELSEWHERE: [&str; 24] = [
    "aac", "avi", "doc", "docx", "flac", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "odp", "ods", "odt", "ogg", "opus",
    "pdf", "ppt", "pptx", "wav", "webm", "xls", "xlsx", "zip",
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
}

impl App {
    /// Goes to a file that the conversation in view names.
    pub(super) fn follow(&self, ctx: &Context, path: String, with: With) -> Option<()> {
        let thread_id = self.shown.thread()?;
        if let With::Copies = with {
            let folder = Path::new(&self.store.thread(thread_id)?.cwd);
            ctx.copy_text(whole(folder, &path).display().to_string());
            return Some(());
        }
        let params = FileParams { thread_id, path: path.clone() };
        self.link.ask::<Locate>(params, move |found| News::Located(thread_id, path, with, found));
        Some(())
    }

    /// Opens it where it was found, unless the person went elsewhere meanwhile.
    pub(super) fn located(&mut self, thread: ThreadId, path: &str, with: With, found: &[String]) -> Option<()> {
        self.shown.thread().filter(|shown| *shown == thread)?;
        let folder = PathBuf::from(&self.store.thread(thread)?.cwd);
        let [one] = found else {
            let text = if found.is_empty() { MISSING } else { SEVERAL };
            self.store.problems.say(self.words.fill(text, path) + &found.join(", "));
            return None;
        };
        let place = whole(&folder, one);
        let With::Opens(line) = with else {
            outside::show(&self.link, self.words, place);
            return Some(());
        };
        let inside = place.strip_prefix(&folder).ok().map(|path| path.display().to_string().replace('\\', "/"));
        match inside.filter(|_| {
            !self.store.reading.outside && !place.is_dir() && !ELSEWHERE.contains(&&*outside::ending(&place))
        }) {
            Some(inside) => {
                let line = line.map(|line| format!(":{line}")).unwrap_or_default();
                self.grant(Wish::Show(Surface::File(inside + &line)))
            }
            None => {
                outside::open(&self.link, self.words, place);
                Some(())
            }
        }
    }
}

impl App {
    /// Opens an address: a page in the browser, a file as what an agent may have made, any other in the program that the system has for it.
    pub(super) fn leave(&self, ctx: &Context, url: String) {
        if let Some(path) = url.strip_prefix("file://") {
            // One of Windows begins with its drive.
            let path = path.strip_prefix('/').filter(|path| path.get(1..2) == Some(":")).unwrap_or(path);
            outside::open(&self.link, self.words, whole(Path::new(""), path));
        } else if url.starts_with("http") {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        } else {
            outside::address(&self.link, self.words, url);
        }
    }
}

/// The path from the root of the disk, with none of its steps going back.
fn whole(folder: &Path, path: &str) -> PathBuf {
    let mut whole = PathBuf::new();
    for part in folder.join(path).components() {
        match part {
            Component::ParentDir => drop(whole.pop()),
            Component::CurDir => {}
            part => whole.push(part),
        }
    }
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_read_from_its_folder() {
        assert_eq!(whole(Path::new("/a/b"), "./c.rs"), Path::new("/a/b/c.rs"));
        assert_eq!(whole(Path::new("/a/b"), "../c/d.rs"), Path::new("/a/c/d.rs"));
        assert_eq!(whole(Path::new("/a/b"), "/etc/hosts"), Path::new("/etc/hosts"));
    }
}
