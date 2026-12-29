//! What becomes of what a person writes and gives: the core keeps it as it is written, and sends it.

use crate::{
    app::Shown,
    composer::Composer,
    dialogs,
    drafts::Held,
    files::{self, File, Given, Read},
    link::Link,
    store::News,
};
use api::{
    Problem, ProjectId,
    attachments::{Append, AppendParams, Appended, Begin, BeginParams, PIECE},
    code,
    composer::{Asset, AssetPut, AssetPutParams, Get, Named, Put, PutAnswer, Record},
    messages::{Attachment, Kind},
    projects::{Files, FilesParams, ListFiles},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::Context;
use web_time::Instant;

/// How many files are asked for at once.
const FILES: usize = 20;

/// A file in the box of what is shown, by its number.
pub type Place = (Shown, u64);

/// What the core and the disk say of it.
pub enum Heard {
    Kept(Record),
    /// The files a person chose.
    Given(Shown, Vec<Given>),
    /// Those of a folder.
    Inside(Shown, Vec<Given>),
    /// What became of a box that was written down, or why the core did not take it.
    Put(Shown, Result<PutAnswer, Problem>),
    Read(Place, Box<Read>),
    Piece(Box<Upload>),
    File(Place, Named),
    NoFile(Place, String),
    /// The core is not there for it.
    Later(Place, Box<Read>),
    Found(ProjectId, String, Files),
}

impl Heard {
    /// Whether what was given to the core did not get there, or found it busy.
    pub const fn is_later(&self) -> bool {
        matches!(self, Self::Later(..) | Self::Put(_, Err(Problem { code: code::UNAVAILABLE, .. })))
    }
}

impl From<Heard> for News {
    fn from(heard: Heard) -> Self {
        Self::Box(Box::new(heard))
    }
}

/// A file too large to go at once, on its way in pieces.
pub struct Upload {
    place: Place,
    file: Attachment,
    bytes: Vec<u8>,
    id: String,
    at: usize,
}

impl Upload {
    fn begin(link: &Link, place: Place, file: Attachment, bytes: Vec<u8>) {
        let (name, mime_type) = (file.name.clone().unwrap_or_default(), file.mime_type.clone());
        let params = BeginParams { thread_id: None, name, mime_type, bytes: bytes.len() as u64 };
        link.try_ask::<Begin>(params, move |answer| match answer {
            Ok(sent) => Heard::Piece(Box::new(Self { place, file, bytes, id: sent.id, at: 0 })).into(),
            Err(problem) => refused(place, problem, Read::again(file, Some(bytes))).into(),
        });
    }

    fn go_on(mut self, link: &Link) {
        let end = (self.at + PIECE).min(self.bytes.len());
        let data = BASE64_STANDARD.encode(&self.bytes[self.at..end]);
        let params = AppendParams { id: self.id.clone(), offset: self.at as u64, data };
        link.try_ask::<Append>(params, move |answer| match answer {
            Ok(Appended { file: Some(file), .. }) => {
                // The whole is there: this one stands for it.
                (self.file, self.bytes) = (file, Vec::new());
                Heard::Read(self.place, Box::new(Read::sent(self.file))).into()
            }
            Ok(Appended { .. }) => {
                self.at = end;
                Heard::Piece(Box::new(self)).into()
            }
            Err(problem) => refused(self.place, problem, Read::again(self.file, Some(self.bytes))).into(),
        });
    }
}

fn read(place: Place, given: Given) -> Heard {
    match given.read() {
        Ok(read) => Heard::Read(place, Box::new(read)),
        Err(error) => Heard::NoFile(place, error.to_string()),
    }
}

/// The core did not take a file: one that is away is waited for.
fn refused(place: Place, problem: Problem, read: Read) -> Heard {
    if problem.code == code::UNAVAILABLE {
        Heard::Later(place, Box::new(read))
    } else {
        Heard::NoFile(place, problem.message)
    }
}

/// Has the core keep a file under the name of its bytes, or in pieces when it is too large for that.
fn give(link: &Link, place: Place, read: Read, incognito: bool) {
    match read.bytes {
        Some(bytes) => Upload::begin(link, place, read.file, bytes),
        None => put(link, place, read.file, incognito),
    }
}

/// Has the core keep a file under the name of its bytes.
fn put(link: &Link, place: Place, attachment: Attachment, incognito: bool) {
    let named = attachment.clone();
    link.try_ask::<AssetPut>(AssetPutParams { attachment, incognito }, move |answer| match answer {
        Ok(Asset { asset_id }) => {
            let Attachment { kind, mime_type, name, .. } = named;
            Heard::File(place, Named { kind, mime_type, name, asset_id }).into()
        }
        Err(problem) => refused(place, problem, Read::sent(named)).into(),
    });
}

impl Composer {
    /// Takes what was said of a box. Gives what went wrong, for the person.
    pub fn hear(&mut self, ctx: &Context, (link, is_there): (&Link, bool), heard: Heard) -> Option<String> {
        match heard {
            Heard::Kept(record) => self.drafts.hear(record),
            Heard::Given(shown, given) => self.attach(ctx, link, shown, given),
            Heard::Inside(shown, given) => {
                self.folders -= 1;
                self.attach(ctx, link, shown, given);
            }
            Heard::Put(shown, answer) => return self.drafts.kept(shown, answer),
            Heard::Read(place, mut read) => {
                let private = self.drafts.holding(place.1).is_some_and(|written| written.private);
                self.learns(ctx, place, read.file.kind == Kind::Image);
                if let Some(file) = self.file(place) {
                    file.show(ctx, &mut read);
                    if private && file.is_picture && read.bytes.is_none() {
                        file.hold(&read.file);
                    }
                    // What is asked meanwhile waits for the core, and a window that closes would lose it.
                    if is_there {
                        give(link, place, *read, private);
                    } else {
                        file.wait(*read);
                    }
                }
            }
            // One that was taken out goes no further.
            Heard::Piece(upload) => {
                if self.file(upload.place).is_some() {
                    upload.go_on(link);
                }
            }
            Heard::File(place, named) => {
                // It may have gone to another draft with the rest.
                if let Some(written) = self.drafts.holding(place.1) {
                    written.settles(place.1, Some(named));
                    written.typed(0.0);
                }
            }
            Heard::NoFile(place, why) => {
                self.drafts.holding(place.1).into_iter().for_each(|written| written.settles(place.1, None));
                self.drops(ctx, place);
                return Some(why);
            }
            Heard::Later(place, read) => {
                if let Some(file) = self.file(place) {
                    file.wait(*read);
                }
            }
            Heard::Found(project, query, found) => self.suggest.found(project, &query, found),
        }
        None
    }

    /// The core is there again: it is given the files that waited for it.
    pub fn gives_files(&mut self, link: &Link) {
        for (place, read, private) in self.drafts.goes() {
            give(link, place, read, private);
        }
    }

    /// Reads again the files that waited in the window before this one.
    pub fn held(&mut self, link: &Link, held: Vec<Held>) {
        for (place, given) in self.drafts.held(held) {
            link.aside(move || read(place, given).into());
        }
    }

    /// Gives the core again a file that it forgot.
    pub fn resend(&mut self, link: &Link, place: Place, file: Attachment) {
        if let Some(written) = self.drafts.holding(place.1) {
            put(link, place, file, written.private);
        }
    }

    fn file(&mut self, (_, number): Place) -> Option<&mut File> {
        self.drafts.holding(number)?.file(number)
    }

    /// Has room in a box for a file that comes from elsewhere.
    pub fn expect(&mut self, shown: Shown, file: &Named) -> Place {
        let file = File::coming(file.name.clone().unwrap_or_else(|| file.mime_type.clone()), file.kind == Kind::Image);
        let place = (shown, file.number);
        self.drafts.of(shown).files.push(file);
        place
    }

    /// Puts files in the box, each read away from the window.
    pub fn attach(&mut self, ctx: &Context, link: &Link, shown: Shown, given: Vec<Given>) {
        let mut at = self.selected(ctx, shown);
        for given in given {
            if let Given::Path(folder) = &given
                && folder.is_dir()
            {
                let folder = folder.clone();
                let files = move || files::inside(folder).into_iter().map(Given::Path).collect();
                self.folders += 1;
                link.aside(move || Heard::Inside(shown, files()).into());
                continue;
            }
            let file = File::coming(given.name(), given.is_picture());
            let place = (shown, file.number);
            let written = self.drafts.of(shown);
            written.files.push(file);
            // What comes back is named already in the text that it comes with.
            if !matches!(given, Given::Sent(_)) && given.is_picture() {
                let caret = written.name(place.1, at);
                written.typed(ctx.input(|input| input.time));
                self.puts(ctx, shown, caret);
                at = caret..caret;
            }
            link.aside(move || read(place, given).into());
        }
    }

    /// Has the person choose files, or a folder of them, in the window their system has for it.
    pub fn choose(&self, link: &Link, shown: Shown, folder: bool) {
        if folder {
            let chosen = dialogs::folder();
            link.later(move || async move {
                Heard::Given(shown, chosen.await.map(Given::Path).into_iter().collect()).into()
            });
        } else {
            let chosen = dialogs::files();
            link.later(move || async move { Heard::Given(shown, chosen.await).into() });
        }
    }

    /// Asks for the box of what is shown, and writes down those that changed.
    pub fn keep(&mut self, ctx: &Context, (link, is_there): (&Link, bool), shown: Shown) {
        let beside = self.drafts.missing_beside();
        for key in self.drafts.missing(shown).into_iter().chain(beside) {
            link.try_ask::<Get>(key, |answer| match answer {
                Ok(record) => Heard::Kept(record).into(),
                // It is asked again once the core is back.
                Err(problem) if problem.code == code::UNAVAILABLE => News::Done,
                Err(problem) => News::Refused(problem.message),
            });
        }
        let now = ctx.input(|input| input.time);
        if self.again.take_if(|at| *at <= now).is_some() {
            self.drafts.leave();
            self.gives_files(link);
        }
        let next = if is_there { self.hands(link, now) } else { self.drafts.stays(now) };
        let next = [next, self.again.map(|at| at - now)];
        if let Some(seconds) = next.into_iter().flatten().min_by(f64::total_cmp) {
            ctx.request_repaint_after_secs(seconds as f32);
        }
    }

    /// Has the core write down what is due by then. Says in how many seconds something else will be.
    pub fn hands(&mut self, link: &Link, now: f64) -> Option<f64> {
        let (puts, next) = self.drafts.due(now);
        for (shown, params) in puts {
            link.try_ask::<Put>(params, move |answer| Heard::Put(shown, answer).into());
        }
        next
    }

    /// Has the core keep now all that is written here with its files, and waits until it does: the window goes.
    pub fn leave_written(&mut self, link: &Link, is_there: bool, until: Instant) {
        self.drafts.leave();
        // Nothing of it is seen any more, and what is seen may be what broke.
        let ctx = Context::default();
        loop {
            // One that another device changed meanwhile is written down a second time.
            self.hands(link, f64::MAX);
            if self.folders == 0 && !self.drafts.waits() && !self.drafts.is_coming() {
                return;
            }
            let Ok(news) = link.news.recv_timeout(until.saturating_duration_since(Instant::now())) else { return };
            if let News::Box(heard) = news {
                drop(self.hear(&ctx, (link, is_there), *heard));
            }
        }
    }

    /// The files of a project whose name is like what is written after `@`.
    pub fn find(link: &Link, project_id: ProjectId, query: String) {
        let params = FilesParams { project_id, query: query.clone(), limit: Some(FILES) };
        link.ask::<ListFiles>(params, move |found| Heard::Found(project_id, query, found).into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::Desk;
    use std::{fs, time::Duration};

    /// It waited for the answer that the core was away, and a window that closed before that left nothing of it.
    #[test]
    fn a_file_is_kept_at_once_while_the_core_is_away() {
        let folder = std::env::temp_dir().join(format!("boite-given-away-{}", std::process::id()));
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let (ctx, mut composer) = (Context::default(), Composer::default());
        let shown = Shown::Thread(api::ThreadId::new());
        let place = composer.expect(
            shown,
            &Named {
                kind: Kind::File,
                mime_type: "text/plain".into(),
                name: Some("sizes.txt".into()),
                asset_id: String::new(),
            },
        );
        let heard = read(place, Given::Bytes("sizes.txt".into(), b"80 by 200".to_vec()));
        assert!(composer.hear(&ctx, (&link, false), heard).is_none());
        assert!(composer.file(place).unwrap().is_waiting());
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_window_that_closes_waits_for_the_files_of_a_folder() {
        let folder = std::env::temp_dir().join(format!("boite-given-folder-{}", std::process::id()));
        fs::create_dir_all(folder.join("doors")).unwrap();
        fs::write(folder.join("doors/sizes.txt"), "80 by 200").unwrap();
        // No core answers there: the file is found, and waits here for one.
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let (mut composer, shown) = (Composer::default(), Shown::Thread(api::ThreadId::new()));
        composer.attach(&Context::default(), &link, shown, vec![Given::Path(folder.join("doors"))]);
        assert_eq!(composer.folders, 1);
        // A box that the core is asked for is one that it is given.
        assert!(composer.drafts.missing(shown).is_some());
        let until = Instant::now() + Duration::from_secs(5);
        composer.leave_written(&link, true, until);
        assert_eq!(composer.folders, 0);
        assert!(Instant::now() < until, "the window closes without it");
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }
}
