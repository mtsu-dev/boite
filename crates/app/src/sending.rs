//! What becomes of what a person writes and gives: the core keeps it as it is written, and sends it.

use crate::{
    app::Shown,
    composer::Composer,
    drafts::Letter,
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
use rfd::AsyncFileDialog;
use std::time::Instant;
use tokio::runtime::Runtime;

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
    Put(Letter, Result<PutAnswer, Problem>),
    Read(Place, Box<Read>),
    Piece(Box<Upload>),
    File(Place, Named),
    NoFile(Place, String),
    Found(ProjectId, String, Files),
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
            Err(problem) => Heard::NoFile(place, problem.message).into(),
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
            Err(problem) => Heard::NoFile(self.place, problem.message).into(),
        });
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
        Err(problem) => Heard::NoFile(place, problem.message).into(),
    });
}

impl Composer {
    /// Takes what was said of a box. Gives what went wrong, for the person.
    pub fn hear(&mut self, ctx: &Context, link: &Link, heard: Heard) -> Option<String> {
        match heard {
            Heard::Kept(record) => self.drafts.hear(record),
            Heard::Given(shown, given) => self.attach(ctx, link, shown, given),
            Heard::Inside(shown, given) => {
                self.folders -= 1;
                self.attach(ctx, link, shown, given);
            }
            Heard::Put(letter, answer) => return self.drafts.kept(letter, answer),
            Heard::Read(place, mut read) => {
                let private = self.drafts.holding(place.1).is_some_and(|written| written.private);
                self.learns(ctx, place, read.file.kind == Kind::Image);
                if let Some(file) = self.file(place) {
                    file.show(ctx, &mut read);
                    if private && file.is_picture && read.bytes.is_none() {
                        file.hold(&read.file);
                    }
                    match read.bytes {
                        Some(bytes) => Upload::begin(link, place, read.file, bytes),
                        None => put(link, place, read.file, private),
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
                if let Some(file) = self.file(place) {
                    file.keep(named);
                }
                // It may have gone to another draft with the rest.
                self.drafts.holding(place.1).into_iter().for_each(|written| written.typed(0.0));
            }
            Heard::NoFile(place, why) => {
                self.drops(ctx, place);
                return Some(why);
            }
            Heard::Found(project, query, found) => self.suggest.found(project, &query, found),
        }
        None
    }

    /// Gives the core again a file that it forgot.
    pub fn resend(&mut self, link: &Link, place: Place, file: Attachment) {
        if let Some(written) = self.drafts.holding(place.1) {
            put(link, place, file, written.private);
        }
    }

    fn file(&mut self, (_, number): Place) -> Option<&mut File> {
        self.drafts.holding(number)?.files.iter_mut().find(|file| file.number == number)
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
            link.aside(move || match given.read() {
                Ok(read) => Heard::Read(place, Box::new(read)).into(),
                Err(error) => Heard::NoFile(place, error.to_string()).into(),
            });
        }
    }

    /// Has the person choose files, or a folder of them, in the window their system has for it.
    pub fn choose(&self, link: &Link, shown: Shown, folder: bool) {
        // It is made here, since some systems only show one from the thread of the window.
        let dialog = AsyncFileDialog::new();
        let (files, folder) =
            if folder { (None, Some(dialog.pick_folder())) } else { (Some(dialog.pick_files()), None) };
        link.aside(move || {
            let chosen = async {
                match (files, folder) {
                    (Some(files), _) => files.await.unwrap_or_default().iter().map(|file| file.path().into()).collect(),
                    (_, Some(folder)) => folder.await.iter().map(|folder| folder.path().into()).collect(),
                    (None, None) => Vec::new(),
                }
            };
            let files = Runtime::new().map(|runtime| runtime.block_on(chosen)).unwrap_or_default();
            Heard::Given(shown, files.into_iter().map(Given::Path).collect()).into()
        });
    }

    /// Asks for the box of what is shown, and writes down those that changed.
    pub fn keep(&mut self, ctx: &Context, link: &Link, shown: Shown) {
        if let Some(key) = self.drafts.missing(shown) {
            link.try_ask::<Get>(key, |answer| match answer {
                Ok(record) => Heard::Kept(record).into(),
                // It is asked again once the core is back.
                Err(problem) if problem.code == code::UNAVAILABLE => News::Done,
                Err(problem) => News::Refused(problem.message),
            });
        }
        let now = self.now(ctx);
        let (puts, next) = self.drafts.due(now);
        for (letter, params) in puts {
            link.try_ask::<Put>(params, move |answer| Heard::Put(letter, answer).into());
        }
        if let Some(seconds) = next {
            ctx.request_repaint_after_secs(seconds as f32);
        }
    }

    /// What time it is. The clock of the window stands still for as long as nothing is drawn.
    fn now(&mut self, ctx: &Context) -> f64 {
        let time = ctx.input(|input| input.time);
        if self.drawn.is_none_or(|(last, _)| last.total_cmp(&time).is_ne()) {
            self.drawn = Some((time, Instant::now()));
        }
        time + self.drawn.map_or(0.0, |(_, since)| since.elapsed().as_secs_f64())
    }

    /// Has the core keep now all that is written here with its files, and waits until it does: the window goes. What it
    /// does not take by then is on the disk.
    pub fn leave_written(&mut self, link: &Link, until: Instant) {
        self.drafts.leave();
        // Nothing of it is seen any more, and what is seen may be what broke.
        let ctx = Context::default();
        loop {
            // One that another device changed meanwhile is written down a second time.
            for (letter, params) in self.drafts.due(f64::MAX).0 {
                link.try_ask::<Put>(params, move |answer| Heard::Put(letter, answer).into());
            }
            if self.folders == 0 && !self.drafts.waits() && !self.drafts.is_coming() {
                return;
            }
            let Ok(news) = link.news.recv_timeout(until.saturating_duration_since(Instant::now())) else {
                // A file may have come meanwhile.
                return self.drafts.leave();
            };
            if let News::Box(heard) = news {
                drop(self.hear(&ctx, link, *heard));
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

    #[test]
    fn a_window_that_closes_waits_for_the_files_of_a_folder() {
        let folder = std::env::temp_dir().join(format!("boite-given-folder-{}", std::process::id()));
        fs::create_dir_all(folder.join("doors")).unwrap();
        fs::write(folder.join("doors/sizes.txt"), "80 by 200").unwrap();
        // No core answers there: the file is found, and goes no further.
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let mut composer = Composer::default();
        composer.attach(&Context::default(), &link, Shown::Nothing, vec![Given::Path(folder.join("doors"))]);
        assert_eq!(composer.folders, 1);
        composer.leave_written(&link, Instant::now() + Duration::from_secs(5));
        assert_eq!(composer.folders, 0);
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }
}
