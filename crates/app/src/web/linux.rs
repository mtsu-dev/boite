//! A page on Linux. WebKitGTK draws it in a program of its own, `crates/page`, which this window starts with the first
//! page and never loads anything of itself. What it draws comes here as pictures, which stand under the rest of ours,
//! and what a person does over one goes back to it.

mod card;
mod hands;
mod keys;
mod list;
mod program;

use super::{BLANK, Event, KEYS, Opening, Profile, Room, Source, allows, ground, heard};
use crate::sheet::Setter;
use egui::mutex::Mutex;
use egui::{
    Color32, ColorImage, Context, CursorIcon, Id, Key, Rect, TextureHandle, TextureId, TextureOptions, Ui,
    ViewportCommand, pos2, vec2,
};
use hands::Hands;
use list::Chosen;
use page::{Act, Ask, Jar, Said};
use program::Program;
use std::{
    cell::Cell,
    collections::HashMap,
    fs, io,
    path::PathBuf,
    sync::{Arc, OnceLock, Weak},
    thread,
    time::Duration,
};
pub use winit::raw_window_handle::HasWindowHandle;

/// What we draw goes over a page, which hides from none of it.
pub const UNDER: bool = true;
pub const CUTS: bool = false;

/// Whether pages can be drawn: looked at once, and nothing is loaded for it.
pub fn is_there() -> bool {
    static THERE: OnceLock<bool> = OnceLock::new();
    *THERE.get_or_init(|| program::path().is_some_and(|path| program::has_webkit(&path)))
}

/// Where the pages keep what they keep, and the program that draws them while there is one.
pub struct Ground {
    folder: PathBuf,
    program: Weak<Program>,
}

impl Ground {
    pub const fn new(folder: PathBuf) -> Self {
        Self { folder, program: Weak::new() }
    }

    fn jar(&self, profile: &Profile) -> Jar {
        let folder = match profile {
            Profile::Private => return Jar::Private,
            Profile::Default => self.folder.join("default"),
            Profile::Named(name) => self.folder.join("profiles").join(name),
        };
        Jar::Kept(folder.display().to_string())
    }

    /// Erases what the pages of a profile kept, once they are closed. Says how it went.
    pub fn erase(
        &self,
        _: &impl HasWindowHandle,
        name: &str,
        tell: impl Fn(Event) + Clone + Send + 'static,
    ) -> Option<View> {
        let folder = self.folder.join("profiles").join(name);
        thread::spawn(move || {
            let problem = fs::remove_dir_all(folder).err().filter(|error| error.kind() != io::ErrorKind::NotFound);
            tell(Event::Erased(problem.map(|error| error.to_string())));
        });
        None
    }

    /// The one that runs, or another one.
    fn program(&mut self) -> Result<Arc<Program>, String> {
        if let Some(program) = self.program.upgrade().filter(|program| program.runs()) {
            return Ok(program);
        }
        let path = program::path().filter(|_| is_there()).ok_or_else(String::new)?;
        let program = Arc::new(Program::start(&path, KEYS).map_err(|error| error.to_string())?);
        self.program = Arc::downgrade(&program);
        Ok(program)
    }
}

/// What the program said of a page since the last frame.
#[derive(Default)]
struct Told {
    /// What changed in its picture, and how large all of it is.
    drawn: Option<([usize; 2], [usize; 2], ColorImage)>,
    ways: (bool, bool),
    pointer: CursorIcon,
    tip: String,
    list: Option<list::Asked>,
    copied: Option<String>,
}

pub struct View {
    page: u32,
    program: Arc<Program>,
    told: Arc<Mutex<Told>>,
    /// Says to the window that the page has the keyboard, or no longer.
    tell: Box<dyn Fn(Event)>,
    /// Where it stands, in the points of the window, and how large its picture is to be, while it is seen.
    place: Option<Rect>,
    size: Option<[u32; 2]>,
    picture: Option<TextureHandle>,
    hands: Hands,
    holds: Cell<bool>,
    /// How large the person has it, on a screen of this many points.
    zoom: Cell<f32>,
    scale: f32,
}

impl Drop for View {
    fn drop(&mut self) {
        self.program.close(self.page);
    }
}

impl View {
    /// Opens a page, which nobody sees before it has its place.
    pub fn open(
        _: &impl HasWindowHandle,
        ground: &mut Ground,
        what: &Opening,
        tell: impl Fn(Event) + Clone + Send + 'static,
    ) -> Result<Self, String> {
        let (jar, program) = (ground.jar(&what.profile), ground.program()?);
        let told = Arc::new(Mutex::new(Told::default()));
        let is_ours = matches!(what.source, Source::Ours { .. });
        let (hears, says) = (told.clone(), tell.clone());
        let page = program.open(move |said| hear(said, is_ours, &hears, &says));
        let source = match &what.source {
            Source::Address(url) if allows(url) => page::Source::Address(url.clone()),
            Source::Address(_) => page::Source::Address(BLANK.into()),
            Source::Ours { html, ground, .. } => page::Source::Ours { html: html.to_string(), ground: *ground },
        };
        program.ask(page, Ask::Open(source, jar));
        let (place, size, picture, hands, holds) = <_>::default();
        let (zoom, scale) = (Cell::new(1.0), 1.0);
        Ok(Self { page, program, told, tell: Box::new(tell), place, size, picture, hands, holds, zoom, scale })
    }

    /// Puts it there, on a screen of so many pixels in a point, or out of sight.
    pub fn place(&mut self, room: Option<&Room>, scale: f32) -> Option<Duration> {
        let size = room.map(|room| {
            [room.seen.width(), room.seen.height()].map(|side| (side * scale).round().clamp(1.0, 16_000.0) as u32)
        });
        if self.size != size {
            self.ask(size.map_or(Ask::Hide, Ask::Show));
            self.size = size;
        }
        None
    }

    pub const fn begins(&mut self) {}

    pub const fn drew(&mut self) {}

    /// Takes what it drew, and gives it what the person did over it. `place` is where it stands, in the points of the
    /// window. Says whether the keyboard goes to it, or away from it.
    pub fn follow(&mut self, ctx: &Context, page: &str, place: Rect) -> Option<bool> {
        let scale = ctx.input(|input| input.viewport().native_pixels_per_point).unwrap_or(1.0);
        if self.scale != scale {
            self.scale = scale;
            self.zoom(self.zoom.get());
        }
        let mut told = self.told.lock();
        if let Some((size, at, points)) = told.drawn.take() {
            self.program.ask(self.page, Ask::Took);
            self.picture.take_if(|picture| picture.resolution() != size);
            if let Some(picture) = &mut self.picture {
                picture.set_partial(at, points, TextureOptions::NEAREST);
            } else if at == [0, 0] && points.resolution() == size {
                self.picture = Some(ctx.load_texture("a page", points, TextureOptions::NEAREST));
                // It was not there when this frame was drawn.
                ctx.request_repaint();
            }
        }
        if let Some(copied) = told.copied.take() {
            ctx.copy_text(copied);
        }
        let (pointer, tip, listing) = (told.pointer, told.tip.clone(), told.list.is_some());
        drop(told);
        self.place = Some(place);
        let shown = Shown { picture: self.picture.as_ref().map(|one| (one.id(), one.resolution())), tip };
        ctx.data_mut(|data| data.get_temp_mut_or_default::<Shows>(shows()).insert(page.into(), shown));
        let (program, id, holds) = (self.program.clone(), self.page, self.holds.get());
        let does = self.hands.over(ctx, ground(page), place, holds, |ask| program.ask(id, ask));
        if self.hands.is_over() {
            ctx.set_cursor_icon(pointer);
        }
        // What it lists is ours, and takes the keyboard for a while.
        does.filter(|_| !listing)
    }

    /// Gives it the keys of this frame, before anything of ours hears them.
    pub fn types(&mut self, ctx: &Context, page: &str) {
        self.hands.rolls(ctx);
        if self.holds.get() && self.told.lock().list.is_none() {
            self.hands.types(ctx, page, |ask| self.program.ask(self.page, ask));
        }
    }

    /// Shows the list that it wants a choice from, or what can be done where the second button was pressed.
    pub fn lists(&self, ctx: &Context, set: &Setter, page: &str) {
        // The button that opened it chooses nothing.
        let list = self.told.lock().list.clone().filter(|_| !self.hands.presses());
        let Some((list, place)) = list.zip(self.place) else { return };
        let Some(chosen) = list.show(ctx, set, page, place) else { return };
        self.told.lock().list = None;
        match chosen {
            Chosen::Line(line) => self.ask(Ask::Choose(line)),
            Chosen::Act(Act::Tab(url)) => (self.tell)(Event::Window(url)),
            Chosen::Act(Act::Link(url)) => ctx.copy_text(url),
            // The desktop answers with what there is to paste, which goes the way of the keys.
            Chosen::Act(Act::Paste) => ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
            Chosen::Act(act) => {
                let key = [(Act::Cut, Key::X), (Act::Copy, Key::C), (Act::All, Key::A)];
                let key = key.into_iter().find_map(|(one, key)| (one == act).then_some(key));
                key.into_iter().for_each(|key| hands::stroke(key, &|ask| self.ask(ask)));
            }
            Chosen::Nothing => {}
        }
    }

    fn ask(&self, ask: Ask) {
        self.program.ask(self.page, ask);
    }

    pub fn go(&self, url: &str) {
        if allows(url) {
            self.ask(Ask::Go(url.into()));
        }
    }

    /// Back or forward in what it showed.
    pub fn step(&self, forward: bool) {
        self.ask(Ask::Step(forward));
    }

    /// Whether it can go back, and forward.
    pub fn ways(&self) -> (bool, bool) {
        self.told.lock().ways
    }

    pub fn reload(&self) {
        self.ask(Ask::Reload);
    }

    pub fn zoom(&self, by: f32) {
        self.zoom.set(by);
        self.ask(Ask::Zoom((by * self.scale).into()));
    }

    pub fn run(&self, script: &str) {
        self.ask(Ask::Run(script.into()));
    }

    /// Gives the keyboard to the page, or takes it back.
    pub fn hold(&self, holds: bool) {
        if self.holds.replace(holds) != holds {
            self.ask(Ask::Hold(holds));
            (self.tell)(Event::Holds(holds));
        }
    }
}

/// Hears what the program says of a page, on the thread that reads it.
fn hear(said: Heard, is_ours: bool, told: &Mutex<Told>, tell: &impl Fn(Event)) {
    let said = match said {
        Heard::Drawn(size, at, points) => {
            told.lock().drawn = Some((size, at, points));
            return tell(Event::Changed);
        }
        Heard::Again => return tell(Event::Again),
        Heard::Said(said) => said,
    };
    tell(match said {
        Said::Refused(url) => Event::Refused(url),
        Said::Began(url) => Event::Began(url),
        Said::Done(url) => Event::Done(url),
        Said::Title(title) => Event::Title(title),
        Said::Window(url) => Event::Window(url),
        // Who has the keyboard is decided here, and a page can say nothing of that.
        Said::Says(said) => match heard(said, is_ours) {
            Some(Event::Holds(_)) | None => return,
            Some(event) => event,
        },
        Said::Broke if is_ours => Event::Said("\"failed\"".into()),
        Said::Broke => Event::Broke,
        said => {
            let mut told = told.lock();
            match said {
                Said::Ways(back, forward) => {
                    told.ways = (back, forward);
                    return;
                }
                Said::Pointer(name) => told.pointer = keys::pointer(&name),
                Said::List(at, lines) => told.list = Some(list::Asked::Lines(at, lines)),
                Said::Menu(at, what) => told.list = Some(list::Asked::Menu(at, what)),
                Said::Tip(tip) => told.tip = tip,
                Said::Copied(text) => told.copied = Some(text),
                _ => return,
            }
            Event::Changed
        }
    });
}

/// What the program said, with its pictures read.
enum Heard {
    Said(Said),
    /// The card did not draw it. It is made again, for the [card or the processor](card::failed).
    Again,
    /// How large all is, where this part begins, and the part.
    Drawn([usize; 2], [usize; 2], ColorImage),
}

/// What there is to draw of the pages, by their names.
type Shows = HashMap<String, Shown>;

#[derive(Clone)]
struct Shown {
    picture: Option<(TextureId, [usize; 2])>,
    /// What the page says of what is under the pointer.
    tip: String,
}

fn shows() -> Id {
    Id::unique("web shows")
}

/// Draws the last picture of a page where it stands, point for point, and says what the page says of what is under the
/// pointer.
pub fn paint(ui: &Ui, page: &str, place: Rect) -> Option<String> {
    let ctx = ui.ctx();
    let shown = ctx.data(|data| data.get_temp::<Shows>(shows())?.get(page).cloned())?;
    if let Some((picture, [wide, tall])) = shown.picture {
        let scale = ctx.pixels_per_point();
        let corner = pos2((place.left() * scale).round() / scale, (place.top() * scale).round() / scale);
        let whole = Rect::from_min_size(corner, vec2(wide as f32, tall as f32) / scale);
        let part = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        // One whose place just changed is drawn again in a moment.
        let seen = place.expand(1.0 / scale).intersect(ui.clip_rect());
        ui.painter().with_clip_rect(seen).image(picture, whole, part, Color32::WHITE);
    }
    Some(shown.tip).filter(|tip| !tip.is_empty())
}

/// Forgets what was drawn of the pages that are gone.
pub fn forget(ctx: &Context, stays: impl Fn(&str) -> bool) {
    let all = ctx.data(|data| data.get_temp::<Shows>(shows()));
    if let Some(mut all) = all.filter(|all| all.keys().any(|page| !stays(page))) {
        all.retain(|page, _| stays(page));
        ctx.data_mut(|data| data.insert_temp(shows(), all));
    }
}
