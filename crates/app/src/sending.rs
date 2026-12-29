//! What becomes of what a person writes and gives: the core keeps it as it is written, and sends it.

use crate::{
    app::Shown,
    composer::Composer,
    drafts::{Letter, Next},
    files::{self, File, Given, Read, light},
    link::{self, Link},
    store::News,
};
use api::{
    Problem, ProjectId,
    attachments::{Append, AppendParams, Appended, Begin, BeginParams, PIECE},
    code,
    composer::{Asset, AssetGet, AssetPut, AssetPutParams, Get, Named, Put, PutAnswer, Record},
    messages::{Attachment, Kind},
    projects::{Files, FilesParams, ListFiles},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::Context;
use rfd::AsyncFileDialog;
use std::{
    mem,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::runtime::Runtime;

/// How many files are asked for at once.
const FILES: usize = 20;
/// How long after a core that is there could not take a file it is asked again, in seconds.
const LATER: f64 = 3.0;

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
    /// The core has it, under this name. It weighs so much, if that is known.
    File(Place, Named, Option<u64>),
    /// One that the core has, for what it weighs.
    Weighed(Place, Option<Box<Attachment>>),
    /// What became of the pictures of a box that were too heavy.
    Lighter(Vec<(u64, Option<Attachment>)>),
    NoFile(Place, String),
    /// Why the core takes no more of this one.
    Refused(Box<Upload>, String),
    /// It could not be asked, or not just now.
    Late(Late),
    Later(Late),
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
    /// Which connection it goes on: the core forgets the pieces it has once that one ends.
    link: u64,
}

impl Upload {
    fn begin(mut self, link: &Link, on: u64) {
        self.link = on;
        let (name, mime_type) = (self.file.name.clone().unwrap_or_default(), self.file.mime_type.clone());
        let params = BeginParams { thread_id: None, name, mime_type, bytes: self.bytes.len() as u64 };
        link.try_ask::<Begin>(params, move |answer| match answer {
            Ok(sent) => {
                (self.id, self.at) = (sent.id, 0);
                Heard::Piece(Box::new(self)).into()
            }
            Err(problem) => self.fails(problem),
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
            Err(problem) => self.fails(problem),
        });
    }

    fn fails(self, problem: Problem) -> News {
        if problem.code == code::UNAVAILABLE {
            return Late::Upload(Box::new(self)).after(&problem);
        }
        Heard::Refused(Box::new(self), problem.message).into()
    }
}

/// What the core went away before: it is asked for again once it is back.
pub enum Late {
    File(Place, Arc<Attachment>, Option<u64>),
    Upload(Box<Upload>),
    Weight(Place, String),
}

impl Late {
    /// A core that is there says nothing once it can take it: it is asked a little later.
    fn after(self, problem: &Problem) -> News {
        if link::is_cut(problem) { Heard::Late(self) } else { Heard::Later(self) }.into()
    }
}

/// Has the core keep a file, which weighs so much, under the name of its bytes.
fn put(link: &Link, place: Place, (file, bytes): (Arc<Attachment>, Option<u64>), incognito: bool) {
    let params = AssetPutParams { attachment: Attachment::clone(&file), incognito };
    link.try_ask::<AssetPut>(params, move |answer| match answer {
        Ok(Asset { asset_id }) => {
            let (kind, mime_type, name) = (file.kind, file.mime_type.clone(), file.name.clone());
            Heard::File(place, Named { kind, mime_type, name, asset_id }, bytes).into()
        }
        Err(problem) if problem.code == code::UNAVAILABLE => Late::File(place, file, bytes).after(&problem),
        Err(problem) => Heard::NoFile(place, problem.message).into(),
    });
}

/// Asks for one that the core has, for what it weighs.
fn weigh(link: &Link, place: Place, asset_id: String) {
    link.try_ask::<AssetGet>(Asset { asset_id: asset_id.clone() }, move |file| match file {
        Err(problem) if problem.code == code::UNAVAILABLE => Late::Weight(place, asset_id).after(&problem),
        file => Heard::Weighed(place, file.ok().map(Box::new)).into(),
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
                let on = self.drafts.link();
                self.learns(ctx, place, read.file.kind == Kind::Image);
                if let Some(file) = self.file(place.1) {
                    file.show(ctx, &mut read);
                    match read.bytes {
                        Some(bytes) => {
                            Upload { place, file: read.file, bytes, id: String::new(), at: 0, link: on }
                                .begin(link, on);
                        }
                        None => file.comes(read.file, private),
                    }
                }
                self.give_all(link);
            }
            // One that was taken out goes no further.
            Heard::Piece(upload) => {
                let on = self.drafts.link();
                if self.file(upload.place.1).is_some() {
                    if upload.link == on { upload.go_on(link) } else { upload.begin(link, on) }
                }
            }
            Heard::Refused(upload, why) => {
                let on = self.drafts.link();
                if upload.link == on {
                    self.drops(ctx, upload.place);
                    return Some(why);
                }
                // It is the end of a connection that it was refused for.
                if self.file(upload.place.1).is_some() {
                    upload.begin(link, on);
                }
            }
            Heard::Weighed(place, whole) => {
                if let Some(file) = self.file(place.1) {
                    file.weighed(whole.map(|whole| *whole));
                }
                self.give_all(link);
            }
            Heard::Lighter(made) => {
                for (number, made) in made {
                    if let Some(file) = self.file(number) {
                        file.lightens(made);
                    }
                }
                self.give_all(link);
            }
            Heard::File(place, named, bytes) => {
                if let Some(file) = self.file(place.1) {
                    file.keep(named, bytes);
                }
                // It may have gone to another draft with the rest.
                self.drafts.holding(place.1).into_iter().for_each(|written| written.typed(0.0));
            }
            Heard::NoFile(place, why) => {
                self.drops(ctx, place);
                return Some(why);
            }
            Heard::Late(late) => self.late.push(late),
            Heard::Later(late) => {
                self.late.push(late);
                self.later = Some(self.now(ctx) + LATER);
            }
            Heard::Found(project, query, found) => self.suggest.found(project, &query, found),
        }
        None
    }

    /// Gives the core what was read for each box, or came back there and is forgotten.
    fn give_all(&mut self, link: &Link) {
        self.drafts.waiting(self.leaves).into_iter().for_each(|shown| self.give(link, shown));
    }

    /// The same for one box, all of it once it fits in one prompt. A window that goes has no time for that: the next one
    /// sees to it.
    fn give(&mut self, link: &Link, shown: Shown) {
        let written = self.drafts.of(shown);
        let private = written.private;
        match if self.leaves { Next::Give(written.gives()) } else { written.next() } {
            Next::Wait => {}
            Next::Weigh(files) => {
                files.into_iter().for_each(|(number, asset_id)| weigh(link, (shown, number), asset_id));
            }
            Next::Lighten(held, room) => link.aside(move || Heard::Lighter(light::together(held, room)).into()),
            Next::Give(files) => {
                files.into_iter().for_each(|(number, bytes, file)| put(link, (shown, number), (file, bytes), private));
            }
        }
    }

    /// The core is there again, or another one is.
    pub fn again(&mut self, link: &Link) {
        self.drafts.again();
        self.suggest.again();
        self.ask_late(link);
    }

    fn ask_late(&mut self, link: &Link) {
        self.later = None;
        let on = self.drafts.link();
        for late in mem::take(&mut self.late) {
            let number = match &late {
                Late::File((_, number), ..) | Late::Weight((_, number), _) => *number,
                Late::Upload(upload) => upload.place.1,
            };
            // One that was taken out goes no further.
            let Some(written) = self.drafts.holding(number) else { continue };
            match late {
                Late::File(place, file, bytes) => put(link, place, (file, bytes), written.private),
                Late::Upload(upload) => upload.begin(link, on),
                Late::Weight(place, asset_id) => weigh(link, place, asset_id),
            }
        }
    }

    fn file(&mut self, number: u64) -> Option<&mut File> {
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
    pub fn keep(&mut self, ctx: &Context, link: &Link, is_there: bool, shown: Shown) {
        if let Some(key) = self.drafts.missing(shown) {
            link.try_ask::<Get>(key, |answer| match answer {
                Ok(record) => Heard::Kept(record).into(),
                // It is asked again once the core is back.
                Err(problem) if problem.code == code::UNAVAILABLE => News::Done,
                Err(problem) => News::Refused(problem.message),
            });
        }
        let now = self.now(ctx);
        if self.later.is_some_and(|at| at <= now) {
            self.ask_late(link);
        }
        self.give_all(link);
        // Those of a conversation wait there for its agent, as any other.
        while let Some((shown, prompt)) = self.goes(false) {
            self.drafts.of(shown).send(prompt, false);
        }
        // Until it is drawn again.
        self.viewed = None;
        let (puts, next) = self.drafts.due(now);
        for (letter, params) in puts {
            // A core that starts would have it first of all, whatever the person did with it meanwhile.
            if !is_there {
                self.drafts.kept(letter, Err(link::away()));
                continue;
            }
            link.try_ask::<Put>(params, move |answer| Heard::Put(letter, answer).into());
        }
        if let Some(seconds) = next.into_iter().chain(self.later.map(|at| at - now)).min_by(f64::total_cmp) {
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
    /// does not take by then is on the disk, but for its files: as long as something of them comes, it waits so long for
    /// the rest.
    pub fn leave_written(&mut self, link: &Link, wait: Duration) {
        self.leaves = true;
        self.waits_until_written(link, wait);
        self.leaves = false;
    }

    fn waits_until_written(&mut self, link: &Link, wait: Duration) {
        let mut until = Instant::now() + wait;
        self.drafts.leave();
        // Nothing of it is seen any more, and what is seen may be what broke.
        let ctx = Context::default();
        loop {
            self.give_all(link);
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
                // One about the text says nothing of them, and may come for ever.
                let is_of_files = matches!(
                    *heard,
                    Heard::Given(..)
                        | Heard::Inside(..)
                        | Heard::Read(..)
                        | Heard::Piece(_)
                        | Heard::File(..)
                        | Heard::NoFile(..)
                );
                drop(self.hear(&ctx, link, *heard));
                if is_of_files {
                    until = until.max(Instant::now() + wait);
                }
            }
        }
    }

    /// The files of a project whose name is like what is written after `@`.
    pub fn find(link: &Link, project_id: ProjectId, query: String) {
        let params = FilesParams { project_id, query: query.clone(), limit: Some(FILES) };
        link.show::<ListFiles>(params, move |found| Heard::Found(project_id, query, found).into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::Desk;
    use api::{ThreadId, attachments::LARGEST};
    use std::fs;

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
        let wait = Duration::from_secs(5);
        composer.leave_written(&link, wait);
        assert_eq!(composer.folders, 0);
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_file_goes_from_its_beginning_when_the_connection_ended_between_two_pieces() {
        let folder = std::env::temp_dir().join(format!("boite-given-pieces-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let (mut composer, shown, ctx) = (Composer::default(), Shown::Thread(ThreadId::new()), Context::default());
        let file = File::coming("plan.bin".into(), false);
        let place = (shown, file.number);
        composer.drafts.of(shown).files.push(file);
        let half = || {
            let data = String::new();
            let file = Attachment { kind: Kind::File, mime_type: "text/plain".into(), data, name: None };
            Box::new(Upload { place, file, bytes: vec![7; 9], id: "one".into(), at: 4, link: 0 })
        };
        composer.again(&link);
        // The core may have refused the next piece by the time the window hears that it was away.
        for heard in [Heard::Piece(half()), Heard::Refused(half(), "No such file".into())] {
            assert_eq!(composer.hear(&ctx, &link, heard), None);
            let heard = loop {
                let news = link.news.recv_timeout(Duration::from_secs(30)).expect("the core is away");
                if let News::Box(heard) = news {
                    break heard;
                }
            };
            let Heard::Late(Late::Upload(upload)) = *heard else { panic!("it was not begun again") };
            assert_eq!((upload.link, upload.bytes.len()), (1, 9));
        }
        let refused = Heard::Refused(Box::new(Upload { link: 1, ..*half() }), "Too large".into());
        assert_eq!(composer.hear(&ctx, &link, refused), Some("Too large".into()));
        assert!(composer.drafts.of(shown).files.is_empty());
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_core_that_starts_is_not_given_what_can_still_be_taken_back() {
        let folder = std::env::temp_dir().join(format!("boite-given-starts-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let (mut composer, shown) = (Composer::default(), Shown::Thread(ThreadId::new()));
        let written = composer.drafts.of(shown);
        written.text = "Not that".into();
        let prompt = written.leave();
        written.send(prompt, false);
        composer.keep(&Context::default(), &link, false, Shown::Nothing);
        assert!(!composer.drafts.is_kept_soon());
        composer.again(&link);
        assert!(composer.drafts.is_kept_soon());
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_file_waits_in_its_box_for_a_core_that_went_away() {
        let folder = std::env::temp_dir().join(format!("boite-given-late-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("sizes.txt"), "80 by 200").unwrap();
        fs::write(folder.join("plan.bin"), vec![7; LARGEST as usize + 1]).unwrap();
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let (mut composer, shown) = (Composer::default(), Shown::Thread(ThreadId::new()));
        let given = ["sizes.txt", "plan.bin"].map(|name| Given::Path(folder.join(name)));
        composer.attach(&Context::default(), &link, shown, given.into());
        // Each time the core is there it is given both, and here it goes away each time.
        for _ in 0..2 {
            while composer.late.len() < 2 {
                let news = link.news.recv_timeout(Duration::from_secs(30)).expect("the core is away");
                if let News::Box(heard) = news {
                    assert_eq!(composer.hear(&Context::default(), &link, *heard), None);
                }
            }
            assert_eq!(composer.drafts.of(shown).files.len(), 2);
            composer.again(&link);
            assert!(composer.late.is_empty() && composer.drafts.of(shown).is_coming());
        }
        // A core that is there and could not take one says nothing once it can.
        let place = (shown, composer.drafts.of(shown).files[0].number);
        composer.hear(&Context::default(), &link, Heard::Later(Late::Weight(place, "sizes".into())));
        composer.keep(&Context::default(), &link, true, Shown::Nothing);
        assert!(!composer.late.is_empty() && composer.later.is_some());
        composer.later = Some(0.0);
        composer.keep(&Context::default(), &link, true, Shown::Nothing);
        assert!(composer.late.is_empty() && composer.later.is_none());
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }
}
