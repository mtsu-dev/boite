//! What becomes of what a person writes and gives: the core keeps it as it is written, and sends it.

use crate::{
    app::Shown,
    composer::Composer,
    dialogs,
    drafts::{Held, Letter, Next},
    files::{self, File, Given, Read, Whole, light},
    link::{self, Link},
    store::News,
};
use api::{
    Problem, ProjectId,
    attachments::{Append, AppendParams, Appended, Begin, BeginParams, PIECE},
    code,
    composer::{Asset, AssetGet, AssetPut, AssetPutParams, Get, Key, Named, Put, PutAnswer, Record},
    messages::{Attachment, Kind},
    projects::{Files, FilesParams, ListFiles},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::Context;
use std::{mem, sync::Arc};
use web_time::{Duration, Instant};

/// How many files are asked for at once.
const FILES: usize = 20;
/// How long after a core that is there could not take a file it is asked again, in seconds.
const LATER: f64 = 3.0;
/// How long the window waits for the files that it still reads, as it goes. The next one reads the others.
const READS: Duration = Duration::from_secs(5);

/// A file in the box of what is shown, by its number.
pub type Place = (Shown, u64);

/// All of one, and what it weighs.
type Loaded = (Arc<Attachment>, Option<u64>);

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
    bytes: Arc<Vec<u8>>,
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
                (self.file, self.bytes) = (file, Arc::default());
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

fn read(place: Place, given: Given) -> Heard {
    match given.read() {
        Ok(read) => Heard::Read(place, Box::new(read)),
        Err(error) => Heard::NoFile(place, error.to_string()),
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

    const fn number(&self) -> u64 {
        match self {
            Self::File((_, number), ..) | Self::Weight((_, number), _) => *number,
            Self::Upload(upload) => upload.place.1,
        }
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

/// Asks for what the core has of one box.
fn ask_box(link: &Link, key: Key) {
    link.try_ask::<Get>(key, |answer| match answer {
        Ok(record) => Heard::Kept(record).into(),
        // It is asked again once the core is back.
        Err(problem) if problem.code == code::UNAVAILABLE => News::Done,
        Err(problem) => News::Refused(problem.message),
    });
}

impl Composer {
    /// Takes what was said of a box. Gives what went wrong, for the person.
    pub fn hear(&mut self, ctx: &Context, (link, is_there): (&Link, bool), heard: Heard) -> Option<String> {
        match heard {
            Heard::Kept(record) => self.drafts.hear(record),
            Heard::Given(shown, given) => self.attach(ctx, link, shown, given),
            Heard::Inside(shown, given) => {
                // Those of a machine that the window is of no more are counted by nobody.
                self.folders = self.folders.saturating_sub(1);
                self.attach(ctx, link, shown, given);
            }
            Heard::Put(letter, answer) => {
                // One that is there and busy says nothing once it is not.
                if matches!(&answer, Err(problem) if problem.code == code::UNAVAILABLE && !link::is_cut(problem)) {
                    self.later = Some(self.now(ctx) + LATER);
                }
                return self.drafts.kept(letter, answer);
            }
            Heard::Read(place, mut read) => {
                let written = self.drafts.holding(place.1);
                let (private, is_here) =
                    written.map_or((false, false), |written| (written.private, written.is_in_box(place.1)));
                self.learns(ctx, place, read.file.kind == Kind::Image);
                // One that was taken out goes no further.
                let file = self.file(place.1)?;
                file.show(ctx, &mut read);
                let bytes = file.bytes();
                if let Some(whole) = read.bytes {
                    let upload =
                        Upload { place, file: read.file, bytes: whole.into(), id: String::new(), at: 0, link: 0 };
                    self.begin(link, is_there, upload);
                } else if is_here {
                    file.comes(read.file, private);
                } else {
                    // The prompt that it goes with left the box, or it was taken out of what is changed there.
                    self.put(link, is_there, place, (read.file.into(), bytes), private);
                }
                self.give_all(link, is_there);
            }
            // One that was taken out goes no further.
            Heard::Piece(upload) => {
                let on = self.drafts.link();
                if self.file(upload.place.1).is_some() {
                    if upload.link == on { upload.go_on(link) } else { self.begin(link, is_there, *upload) }
                }
            }
            Heard::Refused(upload, why) => {
                let (on, place) = (self.drafts.link(), upload.place);
                if upload.link == on {
                    return Some(self.refused(ctx, place, why));
                }
                // It is the end of a connection that it was refused for.
                if self.file(place.1).is_some() {
                    self.begin(link, is_there, *upload);
                }
            }
            Heard::Weighed(place, whole) => {
                if let Some(file) = self.file(place.1) {
                    file.weighed(whole.map(|whole| *whole));
                }
                self.give_all(link, is_there);
            }
            Heard::Lighter(made) => {
                for (number, made) in made {
                    let is_here = self.drafts.holding(number).is_some_and(|written| written.is_in_box(number));
                    if let Some(file) = self.file(number) {
                        // The prompt that it went with again names the one that was there.
                        file.lightens(made.filter(|_| is_here));
                    }
                }
                self.give_all(link, is_there);
            }
            Heard::File(place, named, bytes) => {
                // It may have gone to another draft with the rest.
                if let Some(written) = self.drafts.holding(place.1) {
                    written.settles(place.1, Some((named, bytes)));
                    written.typed(0.0);
                }
            }
            Heard::NoFile(place, why) => {
                return Some(self.refused(ctx, place, why));
            }
            Heard::Late(late) => self.puts_off(late),
            Heard::Later(late) => {
                self.puts_off(late);
                self.later = Some(self.now(ctx) + LATER);
            }
            Heard::Found(project, query, found) => self.suggest.found(project, &query, found),
        }
        None
    }

    fn refused(&mut self, ctx: &Context, place: Place, why: String) -> String {
        self.drafts.holding(place.1).into_iter().for_each(|written| written.settles(place.1, None));
        self.drops(ctx, place);
        why
    }

    /// The core is not there for this one, or not now: it stays here, and can be sent with its prompt as it is.
    fn puts_off(&mut self, late: Late) {
        let Some(file) = self.file(late.number()) else { return };
        match &late {
            // Another one was made of it since, and waits or will.
            Late::File(_, _, bytes) if file.bytes() != *bytes => return,
            Late::File(_, whole, _) => file.wait(Whole { file: whole.clone(), bytes: None }),
            Late::Upload(upload) => {
                file.wait(Whole { file: upload.file.clone().into(), bytes: Some(upload.bytes.clone()) });
            }
            Late::Weight(..) => {}
        }
        // The core is asked for the last one that was made of it alone.
        self.late.retain(|one| one.number() != late.number());
        self.late.push(late);
    }

    /// Has the core take a file, or keeps it here until that is there: what is asked meanwhile waits for the core, and a
    /// window that closes would lose it.
    fn put(&mut self, link: &Link, is_there: bool, place: Place, (file, bytes): Loaded, private: bool) {
        if is_there { put(link, place, (file, bytes), private) } else { self.puts_off(Late::File(place, file, bytes)) }
    }

    fn begin(&mut self, link: &Link, is_there: bool, upload: Upload) {
        if !is_there {
            return self.puts_off(Late::Upload(upload.into()));
        }
        if let Some(file) = self.file(upload.place.1) {
            file.flies(Whole { file: upload.file.clone().into(), bytes: Some(upload.bytes.clone()) });
        }
        upload.begin(link, self.drafts.link());
    }

    /// Reads again the files that waited in the window before this one.
    pub fn held(&mut self, link: &Link, held: Vec<Held>) {
        for (place, given) in self.drafts.held(held) {
            link.aside(move || read(place, given).into());
        }
    }

    /// Gives the core what was read for each box, or came back there and is forgotten.
    fn give_all(&mut self, link: &Link, is_there: bool) {
        self.drafts.waiting(self.leaves).into_iter().for_each(|shown| self.give(link, is_there, shown));
    }

    /// The same for one box, all of it once it fits in one prompt. A window that goes has no time for that: the next one
    /// sees to it.
    fn give(&mut self, link: &Link, is_there: bool, shown: Shown) {
        let written = self.drafts.of(shown);
        let private = written.private;
        match if self.leaves { Next::Give(written.gives()) } else { written.next() } {
            Next::Wait => {}
            Next::Weigh(files) => {
                for (number, asset_id) in files {
                    let place = (shown, number);
                    if is_there { weigh(link, place, asset_id) } else { self.puts_off(Late::Weight(place, asset_id)) }
                }
            }
            Next::Lighten(held, room) => link.aside(move || Heard::Lighter(light::together(held, room)).into()),
            Next::Give(files) => {
                for (number, bytes, file) in files {
                    self.put(link, is_there, (shown, number), (file, bytes), private);
                }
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
            // One that was taken out goes no further.
            let Some(written) = self.drafts.holding(late.number()) else { continue };
            let private = written.private;
            written.file(late.number()).into_iter().for_each(File::goes);
            match late {
                Late::File(place, file, bytes) => put(link, place, (file, bytes), private),
                Late::Upload(upload) => upload.begin(link, on),
                Late::Weight(place, asset_id) => weigh(link, place, asset_id),
            }
        }
    }

    /// One of a box, or of what was sent from it.
    fn file(&mut self, number: u64) -> Option<&mut File> {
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
            let file = File::given(&given);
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

    /// The disk said what the core had the last time.
    pub fn knew(&mut self, link: &Link, known: Vec<Record>) {
        self.drafts.knew(known).into_iter().for_each(|key| ask_box(link, key));
    }

    /// The core said what it has of every box: those that it no longer names are asked for.
    pub fn is_whole(&mut self, link: &Link) {
        self.drafts.is_whole().into_iter().for_each(|key| ask_box(link, key));
    }

    /// Asks for the box of what is shown, and writes down those that changed.
    pub fn keep(&mut self, ctx: &Context, (link, is_there): (&Link, bool), shown: Shown) {
        if let Some(key) = self.drafts.missing(shown) {
            ask_box(link, key);
        }
        let now = self.now(ctx);
        if is_there && self.later.is_some_and(|at| at <= now) {
            self.drafts.retry();
            self.ask_late(link);
        }
        self.give_all(link, is_there);
        // Those of a conversation wait there for its agent, as any other.
        while let Some((shown, prompt)) = self.goes(false) {
            self.drafts.of(shown).send(prompt, false);
        }
        // Until it is drawn again.
        self.viewed = None;
        let next = if is_there { self.hands(link, now) } else { self.drafts.stays(now) };
        let later = self.later.filter(|_| is_there).map(|at| at - now);
        if let Some(seconds) = next.into_iter().chain(later).min_by(f64::total_cmp) {
            ctx.request_repaint_after_secs(seconds as f32);
        }
    }

    /// Has the core write down what is due by then. Says in how many seconds something else will be.
    pub fn hands(&mut self, link: &Link, now: f64) -> Option<f64> {
        let (puts, next) = self.drafts.due(now);
        for (letter, params) in puts {
            link.try_ask::<Put>(params, move |answer| Heard::Put(letter, answer).into());
        }
        next
    }

    /// What time it is. The clock of the window stands still for as long as nothing is drawn.
    pub fn now(&mut self, ctx: &Context) -> f64 {
        let time = ctx.input(|input| input.time);
        if self.drawn.is_none_or(|(last, _)| last.total_cmp(&time).is_ne()) {
            self.drawn = Some((time, Instant::now()));
        }
        time + self.drawn.map_or(0.0, |(_, since)| since.elapsed().as_secs_f64())
    }

    /// Has the core keep now all that is written here with its files, and waits until it does: the window goes. What it
    /// does not take by then is on the disk: as long as a file comes, it waits so long for the rest.
    pub fn leave_written(&mut self, link: &Link, is_there: bool, wait: Duration) {
        self.leaves = true;
        self.waits_until_written(link, is_there, wait);
        self.leaves = false;
    }

    fn waits_until_written(&mut self, link: &Link, is_there: bool, wait: Duration) {
        // The next window reads again what this one did not: that takes as long, and a file may be gone by then.
        let is_reading = self.folders > 0 || self.drafts.is_reading();
        let mut until = Instant::now() + if is_reading { wait.max(READS) } else { wait };
        self.drafts.leave();
        // Nothing of it is seen any more, and what is seen may be what broke.
        let ctx = Context::default();
        loop {
            self.give_all(link, is_there);
            // One that another device changed meanwhile is written down a second time.
            self.hands(link, f64::MAX);
            let is_reading = self.folders > 0 || self.drafts.is_reading();
            if !is_reading && !self.drafts.waits() && !self.drafts.is_coming() {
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
                drop(self.hear(&ctx, (link, is_there), *heard));
                if is_of_files {
                    // What was found may have more to be read.
                    let is_reading = self.folders > 0 || self.drafts.is_reading();
                    until = until.max(Instant::now() + if is_reading { wait.max(READS) } else { wait });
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
    use crate::{desk::Desk, waiting::Wish};
    use api::{ThreadId, Time, attachments::LARGEST};
    use std::fs;

    /// It waited for the answer that the core was away, and a window that closed before that left nothing of it.
    #[test]
    fn a_file_is_kept_at_once_while_the_core_is_away() {
        let folder = std::env::temp_dir().join(format!("boite-given-away-{}", std::process::id()));
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let (ctx, mut composer) = (Context::default(), Composer::default());
        let shown = Shown::Thread(ThreadId::new());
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
        assert!(composer.file(place.1).unwrap().is_waiting());
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }

    /// Nothing else had it, and a window that goes waits only so long for what it reads: a busy computer took longer. The
    /// core has the text by then, which names it.
    #[test]
    fn a_picture_that_is_not_read_yet_is_there_in_the_next_window() {
        let folder = std::env::temp_dir().join(format!("boite-given-copied-{}", std::process::id()));
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let disk = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let file = folder.join("unsent.json");
        let goes = |composer: &mut Composer| {
            composer.drafts.leave();
            composer.drafts.writes_again();
            if let Ok(keep) = composer.drafts.holds(f64::MAX, true) {
                assert!(disk.block_on(keep.write(&file)));
            }
            let all = fs::read_dir(folder.join("unsent")).into_iter().flatten().flatten();
            all.map(|kept| kept.file_name()).collect::<Vec<_>>()
        };
        let heard = || {
            let mut news = link.news.iter();
            news.find_map(|news| if let News::Box(heard) = news { Some(heard) } else { None }).unwrap()
        };
        let (ctx, shown) = (Context::default(), Shown::Thread(ThreadId::new()));
        let colors = (0..6_u8).map(|at| egui::Color32::from_rgb(at, 40 * at, 255 - at)).collect();
        let picture = Given::Picture(egui::ColorImage::new([3, 2], colors).into());
        let mut private = Composer::default();
        private.drafts.of(shown).private = true;
        private.attach(&ctx, &link, shown, vec![picture.clone()]);
        assert!(goes(&mut private).is_empty(), "a private one leaves nothing");
        drop(heard());

        let mut composer = Composer::default();
        fs::create_dir_all(&folder).unwrap();
        let first = folder.join("first.png");
        image::RgbImage::new(4, 4).save(&first).unwrap();
        composer.attach(&ctx, &link, shown, vec![Given::Path(first.clone()), picture]);
        // The core has the last one already.
        let last = Named { kind: Kind::Image, mime_type: "image/png".into(), name: None, asset_id: "last".into() };
        let (written, last) = (composer.drafts.of(shown), File::known(last));
        let number = last.number;
        written.files.push(last);
        let end = written.text.len();
        written.name(number, end..end);
        let (letter, asked) = composer.drafts.due(f64::MAX).0.remove(0);
        let record =
            Record { key: asked.key, revision: 1, updated_at: Time(1), value: asked.value, private_mode: None };
        assert_eq!(composer.drafts.kept(letter, Ok(PutAnswer { accepted: true, record })), None);
        // It is not told yet that it was read.
        let raw = goes(&mut composer);
        let mut next = Composer::default();
        let held = disk.block_on(next.drafts.left().read(&file, None));
        let mut reads = next.drafts.held(held);
        assert_eq!(reads.len(), 2, "one is lost");
        let ((place, given), (behind, from)) = (reads.remove(1), reads.remove(0));
        assert!(matches!(from, Given::Path(path) if path == first));
        let read = given.read().unwrap().file;
        let same = image::load_from_memory(&BASE64_STANDARD.decode(read.data).unwrap()).unwrap().to_rgb8();
        assert!((0..6).all(|at| same.get_pixel(at % 3, at / 3).0 == [at as u8, 40 * at as u8, 255 - at as u8]));
        let written = next.drafts.of(shown);
        // Each name stands for the same one.
        let files: Vec<_> = written.files.iter().map(|file| file.number).collect();
        assert_eq!((files.len(), &files[..2]), (3, &[behind.1, place.1][..]));
        assert!(written.files[2].is_there());
        assert_eq!(written.text.split_whitespace().collect::<String>(), "[Image1][Image2][Image3]");

        // Once it is read, that one takes the place of the copy.
        (0..2).for_each(|_| drop(composer.hear(&ctx, (&link, false), *heard())));
        let light = goes(&mut composer);
        assert_eq!((raw.len(), light.len()), (1, 2));
        assert!(!light.contains(&raw[0]));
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
        let (mut composer, shown) = (Composer::default(), Shown::Thread(ThreadId::new()));
        composer.attach(&Context::default(), &link, shown, vec![Given::Path(folder.join("doors"))]);
        assert_eq!(composer.folders, 1);
        let wait = Duration::from_secs(5);
        let until = Instant::now() + wait;
        composer.leave_written(&link, true, wait);
        assert_eq!(composer.folders, 0);
        assert!(Instant::now() < until, "the window closes without it");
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
            Box::new(Upload { place, file, bytes: vec![7; 9].into(), id: "one".into(), at: 4, link: 0 })
        };
        composer.again(&link);
        // The core may have refused the next piece by the time the window hears that it was away.
        for heard in [Heard::Piece(half()), Heard::Refused(half(), "No such file".into())] {
            assert_eq!(composer.hear(&ctx, (&link, true), heard), None);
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
        assert_eq!(composer.hear(&ctx, (&link, true), refused), Some("Too large".into()));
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
        composer.keep(&Context::default(), (&link, false), Shown::Nothing);
        assert!(!composer.drafts.waits());
        composer.again(&link);
        composer.keep(&Context::default(), (&link, true), Shown::Nothing);
        assert!(composer.drafts.waits());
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
                    assert_eq!(composer.hear(&Context::default(), (&link, true), *heard), None);
                }
            }
            assert_eq!(composer.drafts.of(shown).files.len(), 2);
            composer.again(&link);
            assert!(composer.late.is_empty() && composer.drafts.of(shown).is_coming());
        }
        // A core that is there and could not take one says nothing once it can.
        let place = (shown, composer.drafts.of(shown).files[0].number);
        composer.hear(&Context::default(), (&link, true), Heard::Later(Late::Weight(place, "sizes".into())));
        composer.keep(&Context::default(), (&link, true), Shown::Nothing);
        assert!(!composer.late.is_empty() && composer.later.is_some());
        composer.later = Some(0.0);
        composer.keep(&Context::default(), (&link, true), Shown::Nothing);
        assert!(composer.late.is_empty() && composer.later.is_none());
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }

    /// Pictures that came one by one were made lighter while the core was away: it was given the heavy ones after those.
    #[test]
    fn a_picture_made_lighter_while_the_core_is_away_goes_as_it_is_then() {
        let folder = std::env::temp_dir().join(format!("boite-given-lighter-{}", std::process::id()));
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let (ctx, mut composer, shown) = (Context::default(), Composer::default(), Shown::Thread(ThreadId::new()));
        let picture = |name: &str, size: usize| {
            let (kind, mime_type) = (Kind::Image, "image/jpeg".into());
            Attachment { kind, mime_type, data: BASE64_STANDARD.encode(vec![1; size]), name: Some(name.into()) }
        };
        let named = |name: &str| {
            let (kind, mime_type) = (Kind::Image, "image/jpeg".into());
            Named { kind, mime_type, name: Some(name.into()), asset_id: name.into() }
        };
        let place = composer.expect(shown, &named("heavy"));
        composer.hear(&ctx, (&link, false), Heard::Read(place, Box::new(Read::sent(picture("heavy", 4000)))));
        let heavy = composer.drafts.of(shown).files[0].waiting(Some(0)).unwrap();
        composer.hear(&ctx, (&link, false), Heard::Lighter(vec![(place.1, Some(picture("light", 1000)))]));
        let light = composer.drafts.of(shown).files[0].waiting(Some(0)).unwrap();
        assert_eq!(light.whole.unwrap().all().unwrap().len(), 1000);
        assert_ne!(heavy.kept, light.kept, "what is on the disk under that name is the heavy one");
        let written = composer.drafts.of(shown);
        assert!(written.can_wait());
        let item = written.leave();
        written.send(item, false);
        // Those that the core is asked for, in that order.
        for late in mem::take(&mut composer.late) {
            let Late::File(place, file, bytes) = late else { panic!("it is a file") };
            composer.hear(&ctx, (&link, true), Heard::File(place, named(file.name.as_ref().unwrap()), bytes));
        }
        let sent = composer.drafts.due(f64::MAX).0.remove(0).1.value.unwrap().input.queued.remove(0);
        assert_eq!(sent.attachments[0].asset_id, "light");
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }

    /// What was being done with its file as the prompt was changed in the box ends once that is elsewhere: the core was
    /// never given it, and nothing left that box any more.
    #[test]
    fn a_prompt_that_waits_again_goes_with_a_file_that_was_still_worked_on() {
        let folder = std::env::temp_dir().join(format!("boite-given-again-{}", std::process::id()));
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let ctx = Context::default();
        let file = |size: usize| {
            let (kind, mime_type) = (Kind::Image, "image/jpeg".into());
            Attachment { kind, mime_type, data: BASE64_STANDARD.encode(vec![1; size]), name: Some("site".into()) }
        };
        let named = Named { kind: Kind::Image, mime_type: "image/jpeg".into(), name: None, asset_id: "site".into() };
        for is_read in [true, false] {
            let (mut composer, shown) = (Composer::default(), Shown::Thread(ThreadId::new()));
            let place = composer.expect(shown, &named);
            composer.hear(&ctx, (&link, false), Heard::Read(place, Box::new(Read::sent(file(4000)))));
            let written = composer.drafts.of(shown);
            let item = written.leave();
            let id = item.id.clone();
            written.send(item, false);
            written.grant(Wish::Change(id));
            if is_read {
                composer.late.clear();
                composer.drafts.of(shown).take_out(place.1, 0);
                composer.hear(&ctx, (&link, false), Heard::Read(place, Box::new(Read::sent(file(4000)))));
                composer.drafts.of(shown).let_go();
            } else {
                composer.drafts.of(shown).let_go();
                composer.hear(&ctx, (&link, false), Heard::Lighter(vec![(place.1, Some(file(1000)))]));
            }
            for late in mem::take(&mut composer.late) {
                let Late::File(place, _, bytes) = late else { panic!("it is a file") };
                composer.hear(&ctx, (&link, true), Heard::File(place, named.clone(), bytes));
            }
            let mut puts = composer.drafts.due(f64::MAX).0;
            assert_eq!(puts.len(), 1, "nothing leaves this box, read: {is_read}");
            let sent = puts.remove(0).1.value.unwrap().input.queued.remove(0);
            assert_eq!(sent.attachments.iter().map(|file| &*file.asset_id).collect::<Vec<_>>(), ["site"]);
        }
        drop(link);
        let _ = fs::remove_dir_all(folder);
    }
}
