//! Files that go with a prompt: read or pasted, shown in the box, and given to the core before the prompt that names them.

mod given;
pub mod light;

pub use given::{Given, Read, inside};

use crate::{
    app::{Order, View},
    cut, numbered,
    pictures::{
        kept::{self, Stored, TILE},
        picture_name,
    },
    sheet::{Look, Setter, press, spinner},
    shown::{Player, Want, Which, sound},
    texts::{ATTACH_MORE, REMOVE_IT, Text},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
    voice,
    words::Words,
};
use api::{
    MessageId,
    attachments::LARGEST,
    composer::Named,
    messages::{Attachment, Kind},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::{Color32, ColorImage, Id, Rect, Sense, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use light::Held;
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

const GAP: f32 = 6.0;
/// The width of a file with its name, of a sound, and of what is said of those that have no room.
const NAMED: f32 = 168.0;
const HEARD: f32 = 240.0;
const MORE: f32 = 44.0;
/// Under the cross of a picture, so that it is seen on any.
const SCRIM: Color32 = Color32::from_rgba_premultiplied(3, 3, 4, 140);

const ATTACH_LESS: Text = Text("Show fewer", "Afficher moins");
const ATTACH_LOADING: Text = Text("Loading", "Chargement");
const PREVIEW: Text = Text("Preview {}", "Aperçu de {}");

/// A file in a box.
pub struct File {
    /// What this window calls it until the core named it.
    pub number: u64,
    name: Option<String>,
    named: Option<Named>,
    /// Whether it is a picture, by its name until it was read.
    pub is_picture: bool,
    picture: Option<TextureHandle>,
    bytes: Option<u64>,
    /// The sound of one that was just said.
    note: Option<Note>,
    /// All of a picture in a box that leaves no trace: the core forgets it as soon as no box names it.
    whole: Option<Arc<Attachment>>,
    /// A picture as it came, to make lighter ones from.
    came: Option<Arc<Attachment>>,
    /// All of it, for as long as the core was not given it.
    ready: Option<Arc<Attachment>>,
    /// The box waits for what it weighs, or for a lighter one.
    works: bool,
    /// The core has it as it was before it was made lighter.
    is_old: bool,
    /// What the core called it before it was made lighter.
    before: Vec<String>,
    /// The core was not there for it.
    waits: Option<Waits>,
    /// The core is there, and has yet to say that it took it: a window that goes before that keeps it here.
    flight: Option<Waits>,
    /// What the next window reads, for as long as this one did not.
    unread: Option<Unread>,
    /// The core took it from this window, and no box there named it since.
    pub is_given: bool,
}

/// One that a person gave and that is still being read.
struct Unread {
    /// What it is kept under here.
    kept: String,
    /// Nothing else has one that was copied.
    copied: Option<Arc<ColorImage>>,
    path: Option<String>,
}

/// One that the core was not there for: it is given again once it is back.
struct Waits {
    /// What it is kept under here, should the window close before that.
    kept: String,
    whole: Option<Whole>,
    /// It is on its way again.
    goes: bool,
}

/// All of a file, for as long as the core has yet to take it.
#[derive(Clone)]
pub struct Whole {
    pub file: Arc<Attachment>,
    /// When it is too large to go at once.
    pub bytes: Option<Arc<Vec<u8>>>,
}

impl Whole {
    /// Its bytes, unless the core has them and this only stands for them.
    pub fn all(&self) -> Option<Vec<u8>> {
        let large = self.bytes.as_ref().map(|bytes| bytes.to_vec());
        large.or_else(|| BASE64_STANDARD.decode(&self.file.data).ok())
    }

    fn is_there(&self) -> bool {
        self.file.data.starts_with("upload:")
    }
}

impl From<Read> for Whole {
    fn from(read: Read) -> Self {
        Self { file: Arc::new(read.file), bytes: read.bytes.map(Arc::new) }
    }
}

impl fmt::Debug for Whole {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Whole").field("name", &self.file.name).finish_non_exhaustive()
    }
}

/// What is kept here of one that waits.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Waiting {
    pub kept: String,
    /// Its place among the files of the box, whose text names the pictures by it. Nothing for one that was sent.
    pub at: Option<usize>,
    pub name: String,
    is_picture: bool,
    /// Its bytes are beside this, and large.
    #[serde(skip)]
    pub whole: Option<Whole>,
    /// One that was copied. It is let go of once it was read: another write has what came of it.
    #[serde(skip)]
    copied: Weak<ColorImage>,
    #[serde(skip)]
    pub bytes: Option<Vec<u8>>,
    /// They are not beside this: there was no room for them, or the window went before it had read them.
    #[serde(default)]
    pub missing: bool,
    /// Where they are to be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    /// What stands for them, where the core has them already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sent: Option<Attachment>,
}

impl Waiting {
    /// Its bytes, when they are in this window.
    pub fn all(&self) -> Option<Vec<u8>> {
        let whole = self.whole.as_ref().and_then(Whole::all);
        whole.or_else(|| light::at_once(&given::drawn(&*self.copied.upgrade()?)?))
    }
}

/// A recording that can be heard before it is sent. It is over when this goes.
struct Note {
    of: Which,
    data: String,
    player: Option<Player>,
}

impl Note {
    fn hear(&mut self, ctx: &egui::Context, want: Want) {
        let goes = self.player.as_ref().is_some_and(|player| match want {
            Want::From(second) => player.to(second),
            _ => player.turn(),
        });
        if !goes && let Ok(bytes) = BASE64_STANDARD.decode(&self.data) {
            self.player = Some(Player::new(ctx, self.of, bytes, want.second()));
        }
    }
}

/// How many bytes these letters stand for.
fn weight(data: &str) -> u64 {
    let filler = data.bytes().rev().take_while(|sign| *sign == b'=').count();
    (data.len() / 4 * 3).saturating_sub(filler) as u64
}

impl File {
    /// One that is being read.
    pub fn coming(name: String, is_picture: bool) -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let number = LAST.fetch_add(1, Relaxed);
        Self {
            number,
            name: Some(name),
            named: None,
            is_picture,
            picture: None,
            bytes: None,
            note: None,
            whole: None,
            came: None,
            ready: None,
            works: false,
            is_old: false,
            before: Vec::new(),
            waits: None,
            flight: None,
            unread: None,
            is_given: false,
        }
    }

    /// One that a person just gave, which is being read.
    pub fn given(given: &Given) -> Self {
        let (copied, path) = match given {
            Given::Picture(picture) => (Some(picture.clone()), None),
            Given::Path(path) => (None, path.to_str().map(String::from)),
            _ => (None, None),
        };
        let unread = Some(Unread { kept: MessageId::new().to_string(), copied, path });
        Self { unread, ..Self::coming(given.name(), given.is_picture()) }
    }

    /// One that waited in the window before this one, with what is to be read again.
    pub fn waited(waiting: Waiting) -> (Self, Given) {
        let Waiting { kept, name, is_picture, bytes, path, sent, .. } = waiting;
        // The core has it: a page that closes before it is read again still knows that.
        let whole = sent.clone().map(|file| Whole { file: Arc::new(file), bytes: None });
        let waits = Some(Waits { kept: kept.clone(), whole, goes: true });
        let unread = path.clone().map(|path| Unread { kept, copied: None, path: Some(path) });
        let file = Self { waits, unread, ..Self::coming(name.clone(), is_picture) };
        let given = match (sent, bytes) {
            // The core may have let go of what it had.
            (_, Some(bytes)) => Given::Bytes(name, bytes),
            (Some(sent), None) => Given::Sent(sent.into()),
            (None, None) => path.map_or(Given::Lost(name), |path| Given::Path(path.into())),
        };
        (file, given)
    }

    /// The core is not there: it stays until that is.
    pub fn wait(&mut self, whole: impl Into<Whole>) {
        let known = self.waits.take().or(self.flight.take());
        let kept = known.map_or_else(|| MessageId::new().to_string(), |waits| waits.kept);
        self.waits = Some(Waits { kept, whole: Some(whole.into()), goes: false });
    }

    /// The core is given it, or will be.
    pub fn flies(&mut self, whole: impl Into<Whole>) {
        if self.waits.is_none() {
            let kept = self.flight.take().map_or_else(|| MessageId::new().to_string(), |flight| flight.kept);
            self.flight = Some(Waits { kept, whole: Some(whole.into()), goes: true });
        }
    }

    /// Whether the core is there and has yet to say that it took it.
    pub const fn is_flying(&self) -> bool {
        self.flight.is_some()
    }

    /// All of it is here, and is to go.
    fn readies(&mut self, file: Arc<Attachment>) {
        self.flies(Whole { file: file.clone(), bytes: None });
        self.ready = Some(file);
    }

    /// The core is given it again, now that it is there.
    pub fn goes(&mut self) {
        self.waits.iter_mut().for_each(|waits| waits.goes = true);
    }

    /// Whether the core has yet to come back for it.
    pub fn is_waiting(&self) -> bool {
        self.waits.as_ref().is_some_and(|waits| !waits.goes)
    }

    /// Whether this is the one that a prompt names so.
    pub fn stands_for(&self, kept: &str) -> bool {
        self.waits.as_ref().is_some_and(|waits| waits.kept == kept)
    }

    /// What a prompt calls it: as the core does, or until that has a name for it as it is kept here.
    pub fn goes_as(&self) -> Option<Named> {
        let Some(waits) = &self.waits else { return self.named() };
        let file = waits.whole.as_ref().map(|whole| &whole.file);
        Some(Named {
            kind: if self.is_picture { Kind::Image } else { Kind::File },
            mime_type: file.map_or("application/octet-stream", |file| &file.mime_type).into(),
            name: self.name.clone(),
            asset_id: waits.kept.clone(),
        })
    }

    /// The same for one that goes with its prompt from now on, be it on its way to the core.
    pub fn goes_along(&mut self) -> Option<Named> {
        self.waits = self.waits.take().or(self.flight.take());
        self.goes_as()
    }

    /// Draws its picture where the prompt that has it waits.
    pub fn paint(&self, ui: &Ui, place: Rect) {
        match &self.picture {
            Some(picture) => kept::tile(ui, picture, place, RADIUS_MD, 1.0),
            None => drop(ui.painter().rect_filled(place, RADIUS_MD, Theme::of(ui.ctx()).surface_3)),
        }
    }

    /// Whether it is kept here: the core has yet to say that it took it.
    pub const fn is_kept(&self) -> bool {
        self.waits.is_some()
    }

    /// What to keep here of it, at this place.
    pub fn waiting(&self, at: Option<usize>) -> Option<Waiting> {
        let waits = self.waits.as_ref().or(self.flight.as_ref());
        let whole = waits.and_then(|waits| waits.whole.as_ref());
        let unread = self.unread.as_ref().filter(|_| whole.is_none());
        Some(Waiting {
            kept: waits.map(|waits| &waits.kept).or(unread.map(|unread| &unread.kept))?.clone(),
            at,
            name: self.name.clone().unwrap_or_default(),
            is_picture: self.is_picture,
            whole: whole.cloned(),
            copied: unread.and_then(|unread| unread.copied.as_ref()).map(Arc::downgrade).unwrap_or_default(),
            bytes: None,
            missing: unread.is_some_and(|unread| unread.copied.is_none()),
            path: unread.and_then(|unread| unread.path.clone()),
            sent: whole.filter(|whole| whole.is_there()).map(|whole| Attachment::clone(&whole.file)),
        })
    }

    /// Whether a person gave it and it is still being read.
    pub const fn is_unread(&self) -> bool {
        self.unread.is_some()
    }

    /// One the core has already.
    pub fn known(named: Named) -> Self {
        Self { named: Some(named.clone()), ..Self::coming(named.name.unwrap_or_default(), named.kind == Kind::Image) }
    }

    /// What a person just said, with its sound.
    pub fn note(named: Named, data: String) -> Self {
        let bytes = Some(weight(&data));
        Self { bytes, note: Some(Note { of: (MessageId::new(), 0), data, player: None }), ..Self::known(named) }
    }

    /// Takes what was read of it, which tells what it is.
    pub fn show(&mut self, ctx: &egui::Context, read: &mut Read) {
        // One of the window before this one stays there by its path until the core has it.
        self.unread.take_if(|_| self.waits.is_none());
        if let Some(small) = read.small.take() {
            let small = kept::sharp(ctx, small);
            self.picture = Some(ctx.load_texture(format!("file {}", self.number), small, TextureOptions::LINEAR));
        }
        if let Some(bytes) = &read.bytes {
            self.bytes = Some(bytes.len() as u64);
        } else if self.bytes.is_none() {
            self.bytes = Some(weight(&read.file.data));
        }
        self.name = read.file.name.clone().or(self.name.take());
    }

    /// Takes all of it, which the core is to be given. In a `private` box a picture stays here for as long as something in
    /// this window can bring it back.
    pub fn comes(&mut self, file: Attachment, private: bool) {
        let file = Arc::new(file);
        self.whole = (private && self.is_picture).then(|| file.clone());
        self.came = self.is_picture.then(|| file.clone());
        self.readies(file);
    }

    /// Learns what one that the core has weighs, with all of it when that is there.
    pub fn weighed(&mut self, file: Option<Attachment>) {
        self.works = false;
        self.bytes = Some(file.as_ref().map_or(0, |file| weight(&file.data)));
        self.came = file.map(Arc::new);
    }

    /// Takes the lighter one that was made of it, if there is one.
    pub fn lightens(&mut self, file: Option<Attachment>) {
        self.works = false;
        let Some(file) = file.map(Arc::new) else { return };
        (self.bytes, self.name) = (Some(weight(&file.data)), file.name.clone());
        self.is_old = self.named.is_some();
        // What is kept here is the heavy one: this one is kept under another name, once it waits.
        (self.waits, self.flight) = (None, None);
        self.whole = self.whole.take().map(|_| file.clone());
        self.readies(file);
    }

    /// Takes what the core calls it. One that was made lighter since is given again, and has another name then.
    pub fn keep(&mut self, named: Named, bytes: Option<u64>) {
        if self.bytes == bytes {
            self.is_given |= self.named.is_none();
            self.before.extend(self.named.replace(named).map(|named| named.asset_id));
            (self.is_old, self.waits, self.flight, self.unread) = (false, None, None, None);
        }
    }

    /// What it weighs, once that is known.
    pub const fn bytes(&self) -> Option<u64> {
        self.bytes
    }

    /// Whether the core has it as it goes.
    pub const fn is_there(&self) -> bool {
        self.named.is_some() && !self.is_old && !self.works
    }

    /// Whether it is a picture that the core has and nobody here knows the weight of.
    pub const fn is_unknown(&self) -> bool {
        self.named.is_some() && self.is_picture && self.bytes.is_none()
    }

    /// Whether it is still being read.
    pub const fn is_read_soon(&self) -> bool {
        self.named.is_none() && self.bytes.is_none()
    }

    pub const fn is_ready(&self) -> bool {
        self.ready.is_some()
    }

    /// Whether the box waits for it.
    pub const fn works(&self) -> bool {
        self.works
    }

    /// What it takes of what one prompt may carry. An agent opens a file where it is, but the core keeps none of a
    /// `private` box anywhere.
    pub fn weight(&self, private: bool) -> u64 {
        let counts = self.is_picture || private;
        self.bytes.filter(|bytes| counts && *bytes <= LARGEST).unwrap_or_default()
    }

    /// What the core calls a picture whose weight nobody knows here. The box waits for it from now on.
    pub fn weighs(&mut self) -> Option<(u64, String)> {
        let named = self.named.as_ref().filter(|_| self.is_unknown())?;
        self.works = true;
        Some((self.number, named.asset_id.clone()))
    }

    /// A picture that can be made lighter. The box waits for it from now on.
    pub fn held(&mut self) -> Option<Held> {
        let came = self.came.clone().filter(|came| light::can(came))?;
        let held = Held { number: self.number, weight: self.bytes?, came };
        self.works = true;
        Some(held)
    }

    pub fn is(&self, asset: &str) -> bool {
        self.named.as_ref().is_some_and(|named| named.asset_id == asset)
    }

    /// Whether the core calls it so, or did before it was made lighter. One that waits has a name here.
    pub fn was(&self, asset: &str) -> bool {
        self.is(asset) || self.stands_for(asset) || self.before.iter().any(|before| before == asset)
    }

    /// What a prompt calls it, once the core has it.
    pub fn named(&self) -> Option<Named> {
        self.named.clone()
    }

    /// What it is called for a person.
    fn said(&self, words: &Words) -> String {
        let name = self.name.as_deref().unwrap_or_default();
        let note = voice::length(name).map(|lasts| lasts.round().max(1.0) as u64);
        note.map_or_else(|| name.into(), |lasts| format!("{} {}:{:02}", words.say(voice::NOTE), lasts / 60, lasts % 60))
    }

    /// Its own number, for what is drawn of it.
    fn id(&self, what: &str) -> Id {
        Id::unique((what, self.number))
    }

    const fn width(&self) -> f32 {
        if self.note.is_some() {
            HEARD
        } else if self.is_picture {
            TILE.x
        } else {
            NAMED
        }
    }

    /// What shows it larger, once the core has it.
    pub fn looks(&self) -> Option<(String, String)> {
        let named = self.named.as_ref().filter(|_| self.is_picture)?;
        Some((named.asset_id.clone(), named.name.clone().unwrap_or_else(|| picture_name(None, &named.mime_type))))
    }

    /// The core has it no more: it is given again, when all of it stays here.
    pub fn forgotten(self) -> Self {
        let Some(whole) = self.whole.clone() else { return self };
        Self { named: None, ready: Some(whole), is_old: false, ..self }
    }

    /// The same one in another box, or put back in this one.
    pub fn again(&self) -> Option<Self> {
        let named = self.named().filter(|_| self.whole.is_none() && !self.is_old);
        let (is_known, mut bytes) = (named.is_some(), self.bytes);
        let same = named.map(Self::known);
        let mut same = same.unwrap_or_else(|| Self::coming(self.name.clone().unwrap_or_default(), self.is_picture));
        if !is_known {
            // The core does not have it as it goes: it is given what is here.
            let waits = self.waits.as_ref().and_then(|waits| waits.whole.as_ref());
            let waits = waits.filter(|whole| whole.bytes.is_none()).map(|whole| &whole.file);
            let here = self.whole.as_ref().or(self.ready.as_ref()).or(self.came.as_ref()).or(waits)?.clone();
            bytes = Some(weight(&here.data));
            same.readies(here);
        }
        let (whole, picture, came, before) =
            (self.whole.clone(), self.picture.clone(), self.came.clone(), self.before.clone());
        Some(Self { whole, picture, bytes, came, before, ..same })
    }

    /// Whether both are the same file, given once.
    pub fn is_same(&self, other: &Self) -> bool {
        let came = self.came.as_ref().zip(other.came.as_ref()).is_some_and(|(one, other)| Arc::ptr_eq(one, other));
        let mut names = other.named.iter().map(|named| &named.asset_id).chain(&other.before);
        came || names.any(|name| self.was(name))
    }

    /// What the core is to be given, once, and what that weighs.
    pub fn gives(&mut self) -> Option<(u64, Option<u64>, Arc<Attachment>)> {
        Some((self.number, self.bytes, self.ready.take()?))
    }
}

/// Opens the pictures of a box on this one.
pub fn look(files: &[File], number: u64) -> Option<Order> {
    let there = || files.iter().filter(|file| file.looks().is_some());
    let at = there().position(|file| file.number == number)?;
    Some(Order::LookKept(there().filter_map(File::looks).collect(), at))
}

/// Which picture each file is, from one on.
fn numbers(files: &[File]) -> impl Iterator<Item = Option<usize>> {
    files.iter().scan(0, |count, file| {
        *count += usize::from(file.is_picture);
        Some(file.is_picture.then_some(*count))
    })
}

/// Where the tiles go, from the corner of the box on. Those that one line has no room for are behind the last one, until
/// they are asked for.
struct Places {
    tiles: Vec<Rect>,
    /// What shows the others, or puts them away.
    more: Option<Rect>,
}

impl Places {
    fn of(files: &[File], width: f32, unfolded: bool) -> Self {
        let widths: Vec<_> = files.iter().map(File::width).collect();
        let whole = widths.iter().sum::<f32>() + GAP * widths.len().saturating_sub(1) as f32;
        let mut room = if whole > width && !unfolded { width - MORE - GAP } else { f32::INFINITY };
        let fits = widths.iter().take_while(|wide| {
            room -= **wide;
            let fits = room >= 0.0;
            room -= GAP;
            fits
        });
        let shown = fits.count();
        let mut at = pos2(0.0, 0.0);
        let mut place = |wide: f32| {
            if at.x > 0.0 && at.x + wide > width {
                at = pos2(0.0, at.y + TILE.y + GAP);
            }
            let place = Rect::from_min_size(at, vec2(wide, TILE.y));
            at.x += wide + GAP;
            place
        };
        let tiles = widths[..shown].iter().map(|wide| place(*wide)).collect();
        Self { tiles, more: (whole > width).then(|| place(MORE)) }
    }
}

/// The room the files of a box take above its text.
pub fn height(files: &[File], width: f32, unfolded: bool) -> f32 {
    let Places { tiles, more } = Places::of(files, width, unfolded);
    more.as_ref().or(tiles.last()).map_or(0.0, |last| last.bottom() + 10.0)
}

/// The files of a box, each with the way to take it out. `lit` is the one that a name in the text points at.
pub fn show(
    ui: &Ui,
    view: &View,
    (files, unfolded): (&mut [File], &mut bool),
    area: Rect,
    lit: Option<u64>,
) -> Vec<Order> {
    let (set, mut orders) = (view.set, Vec::new());
    let Places { tiles, more } = Places::of(files, area.width(), *unfolded);
    let numbers: Vec<_> = numbers(files).collect();
    let hidden = files.len() - tiles.len();
    let mut looked = None;
    for ((file, place), number) in files.iter_mut().zip(tiles).zip(numbers) {
        let place = place.translate(area.min.to_vec2());
        let over = ui.rect_contains_pointer(place)
            || ui.memory(|memory| memory.has_focus(file.id("file")) || memory.has_focus(file.id("out")));
        let lit = over || lit == Some(file.number);
        ground(ui, set.theme, place, lit);
        if file.tile(ui, set, place, number, &mut orders) {
            looked = Some(file.number);
        }
        edge(ui, set.theme, place, lit);
        if file.out(ui, set, place, over) {
            orders.push(Order::TakeOut(file.number));
        }
    }
    if let Some(place) = more {
        let place = place.translate(area.min.to_vec2());
        let name = if hidden > 0 { set.words.fill(ATTACH_MORE, hidden) } else { set.words.say(ATTACH_LESS).into() };
        ground(ui, set.theme, place, false);
        let pressed = press(ui, Id::unique("more files"), place, &name, Look::Bare, set.theme).on_hover_text(name);
        let ink = crate::sheet::ink(ui, &pressed, set.theme);
        let said = if hidden > 0 {
            set.line(format!("+{hidden}"), Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY)
        } else {
            set.icon(icon::CHEVRON_UP, 16.0, ink)
        };
        ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
        edge(ui, set.theme, place, false);
        if pressed.clicked() {
            *unfolded = !*unfolded;
        }
    }
    orders.extend(looked.and_then(|number| look(files, number)));
    orders
}

fn ground(ui: &Ui, theme: &Theme, place: Rect, lit: bool) {
    ui.painter().rect_filled(place, RADIUS_MD, theme.card);
    if lit {
        ui.painter().rect_filled(place, RADIUS_MD, theme.active);
    }
}

fn edge(ui: &Ui, theme: &Theme, place: Rect, lit: bool) {
    let ink = if lit { theme.muted } else { theme.border };
    ui.painter().rect_stroke(place, RADIUS_MD, Theme::hairline(ink), StrokeKind::Inside);
}

impl File {
    /// What is in its tile. Says whether it is to be seen larger.
    fn tile(&mut self, ui: &Ui, set: &Setter, place: Rect, number: Option<usize>, orders: &mut Vec<Order>) -> bool {
        let said = self.said(set.words);
        let Some(number) = number else {
            self.words(ui, set, place, &said);
            ui.interact(place, self.id("file"), Sense::hover()).on_hover_text(&said);
            self.heard(ui, set, place);
            return false;
        };
        let (image, inner) = (numbered::name(number), place.shrink(1.0));
        let comes = !self.is_there() && !self.is_waiting();
        match (&self.picture, &self.named) {
            (Some(picture), _) => {
                kept::tile(ui, picture, inner, RADIUS_MD - 1, if comes { 0.5 } else { 1.0 });
            }
            (None, Some(named)) => {
                let kept = Stored { asset: named.asset_id.clone(), whole: false };
                if kept.paint(ui, inner, RADIUS_MD - 1) {
                    orders.push(Order::FetchKept(kept));
                }
            }
            (None, None) => drop(ui.painter().rect_filled(inner, RADIUS_MD - 1, set.theme.surface_3)),
        }
        if comes {
            spinner(ui, place.center(), 7.0, set.theme.foreground);
        }
        let hint =
            if comes { format!("{image} · {}", set.words.say(ATTACH_LOADING)) } else { format!("{image} · {said}") };
        let name = if comes { hint.clone() } else { set.words.fill(PREVIEW, image) };
        press(ui, self.id("file"), place, &name, Look::Drawn, set.theme).on_hover_text(hint).clicked()
    }

    /// A sign, the name and the size of one that is no picture.
    fn words(&self, ui: &Ui, set: &Setter, place: Rect, said: &str) {
        if self.note.is_some() {
            return;
        }
        let theme = set.theme;
        let middle = pos2(place.left() + 20.0, place.center().y);
        let about = if self.named.is_none() && !self.is_waiting() {
            spinner(ui, middle, 8.0, theme.muted);
            Some(set.words.say(ATTACH_LOADING).to_string())
        } else {
            let mark = set.icon(icon::FILE_TEXT, 20.0, theme.muted);
            ui.painter().galley(middle - mark.size() / 2.0, mark, theme.muted);
            self.bytes.map(|bytes| set.words.weight(bytes))
        };
        let line = |text: &str, ink| set.line(text, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY);
        let lines: Vec<_> = [Some((said, theme.foreground)), about.as_deref().map(|about| (about, theme.muted))]
            .into_iter()
            .flatten()
            .map(|(text, ink)| line(text, ink))
            .collect();
        let tall = 17.0;
        let mut top = place.center().y - tall * lines.len() as f32 / 2.0;
        for text in lines {
            let row = Rect::from_min_max(pos2(place.left() + 38.0, top), pos2(place.right() - 24.0, top + tall));
            cut::line(ui, text, row);
            top += tall;
        }
    }

    /// The sound of one that was just said.
    fn heard(&mut self, ui: &Ui, set: &Setter, place: Rect) {
        if let (Some(note), Some(own)) = (&mut self.note, &self.name) {
            let mut wants = Vec::new();
            let place = (Id::unique("what was just said"), place.with_max_x(place.right() - 18.0));
            sound::show(ui, set, place, (note.of, own), &mut wants);
            for want in wants {
                if let Order::File(_, want) = want {
                    note.hear(ui.ctx(), want);
                }
            }
        }
    }

    /// The cross in its corner, for the pointer that is over it and for the keyboard. Says whether it was pressed.
    fn out(&self, ui: &Ui, set: &Setter, tile: Rect, over: bool) -> bool {
        let theme = set.theme;
        let place = Rect::from_min_size(pos2(tile.right() - 20.0, tile.top() + 2.0), Vec2::splat(18.0));
        let name = set.words.fill(REMOVE_IT, self.said(set.words));
        // It is pressed as far as the corner.
        let reach = Rect::from_min_max(place.min - Vec2::splat(4.0), tile.right_top() + vec2(0.0, 22.0));
        let pressed = press(ui, self.id("out"), reach, &name, Look::Drawn, theme).on_hover_text(name);
        if over {
            let (ground, ink) = if pressed.hovered() {
                (theme.danger, theme.background)
            } else if self.is_picture {
                (SCRIM, Color32::WHITE)
            } else {
                (Color32::TRANSPARENT, theme.foreground)
            };
            ui.painter().rect_filled(place, RADIUS_SM, ground);
            let mark = set.icon(icon::CLOSE, 12.0, ink);
            ui.painter().galley(place.center() - mark.size() / 2.0, mark, ink);
        }
        pressed.clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(at: usize) -> File {
        File::coming(format!("{at}.png"), true)
    }

    #[test]
    fn a_line_of_files_keeps_what_it_has_no_room_for_behind_one_tile() {
        let files: Vec<_> = (0..10).map(picture).collect();
        let places = |width, unfolded| {
            let Places { tiles, more } = Places::of(&files, width, unfolded);
            (tiles.len(), more.map(|more| (more.left(), more.top())))
        };
        assert_eq!(places(614.0, false), (10, None));
        assert_eq!(places(613.0, false), (9, Some((558.0, 0.0))));
        assert_eq!(places(200.0, false), (2, Some((124.0, 0.0))));
        assert_eq!(places(200.0, true), (10, Some((62.0, 144.0))));
        assert_eq!((height(&files, 613.0, false), height(&[], 613.0, false)), (52.0, 0.0));
    }

    #[test]
    fn only_pictures_are_counted() {
        let files = [picture(1), File::coming("notes.md".into(), false), picture(2)];
        assert_eq!(numbers(&files).collect::<Vec<_>>(), [Some(1), None, Some(2)]);
    }
}
