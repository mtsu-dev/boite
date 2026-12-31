//! What has been laid out and where: kept while it does not change, so that drawing it again costs nothing but the
//! drawing. A sheet is made by a [`Setter`] and placed in others.

mod draw;
mod known;
mod lines;
mod press;

pub use draw::{COPIED, IS_COPIED, meta, spinner};
pub use known::whole;
pub use lines::Lines;
pub use press::{extent, icon_button, ink, part, press, ring, steps, taken, told_button, turn, turning};

use crate::{
    app::Order,
    lit::Ends,
    markdown::Target,
    order::State,
    phone,
    pictures::Picture,
    portraits::Portrait,
    shown::{Which, film::Told, live::Live},
    theme::{Face, Theme, figures},
    tint::{self, Code, Language, Marked},
    words::Words,
};
use api::{Time, projects::Project};
use egui::{
    Align2, Color32, Context, CornerRadius, Galley, Id, Pos2, Rect, Shape, Vec2, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};
use std::{rc::Rc, sync::Arc};

#[derive(Clone, Default)]
pub struct Sheet {
    pieces: Vec<Piece>,
    pub size: Vec2,
}

#[derive(Clone)]
enum Piece {
    Fill {
        rect: Rect,
        corners: CornerRadius,
        fill: Color32,
        edge: Color32,
    },
    /// Words a person can select and copy.
    Text {
        at: Pos2,
        galley: Arc<Galley>,
        ends: Ends,
    },
    /// The same, for a code.
    Code {
        at: Pos2,
        code: Rc<Code>,
        ends: Ends,
    },
    /// An icon, or the name of a button.
    Mark {
        at: Pos2,
        galley: Arc<Galley>,
    },
    /// The name of a button that says something, which is found as what is said is.
    Name {
        at: Pos2,
        galley: Arc<Galley>,
    },
    Press {
        rect: Rect,
        name: String,
        look: Look,
        order: Order,
        /// What it does, in a sentence.
        hint: String,
        /// What is settled with it.
        about: Option<Id>,
    },
    /// Words that lead somewhere, and what else can be done with that.
    Link {
        rect: Rect,
        name: String,
        target: Rc<Target>,
        words: &'static Words,
    },
    /// A small button that is an icon, a word it shows, or both.
    Tool {
        center: Pos2,
        icon: Option<char>,
        said: Option<&'static str>,
        name: String,
        act: Act,
        words: &'static Words,
        about: Option<Id>,
    },
    /// Who speaks: an agent by its mark, a mochi by its face.
    Sign {
        at: Pos2,
        sign: Sign,
    },
    /// Whole in its place, or all over it.
    Picture {
        rect: Rect,
        picture: Picture,
        corners: CornerRadius,
        fills: bool,
    },
    /// How long something has gone on, up to this second, and an arc after it when it `turns`.
    Clock {
        anchor: Align2,
        at: Pos2,
        since: Time,
        ink: Color32,
        words: &'static Words,
        turns: bool,
    },
    /// A sound that can be heard here: a part of a message, by its name.
    Sound {
        rect: Rect,
        of: Which,
        name: String,
        words: &'static Words,
    },
    /// A film that plays here.
    Film {
        rect: Rect,
        film: Arc<Told>,
        corners: CornerRadius,
        words: &'static Words,
    },
    /// A page that an agent published.
    Live {
        rect: Rect,
        live: Rc<Live>,
    },
    /// What a drawing says, for who cannot see it. It `tells` it under the pointer too.
    Told {
        rect: Rect,
        name: String,
        tells: bool,
    },
    /// A line or a form of a drawing.
    Shape(Shape),
    /// Something at work.
    Spin {
        at: Pos2,
    },
    /// The same, as a thin line in which a shorter one goes by.
    Sweep {
        rect: Rect,
    },
    /// What shows only while the pointer is over a place, or the keyboard in it.
    Aside {
        over: Rect,
        sheet: Sheet,
    },
    /// Another sheet, kept as it is and drawn only where it is seen.
    Part {
        at: Pos2,
        sheet: Rc<Sheet>,
        /// Whether its texts are among those of the whole.
        is_read: bool,
        /// When it came, for one that came while a person looked.
        begun: Option<f64>,
    },
}

/// What a small button does.
#[derive(Clone)]
pub enum Act {
    Does(Order),
    /// Asks which of these.
    Offers(Vec<(char, &'static str, Order)>),
    /// Only says its name, which holds what there is to know.
    Tells,
}

#[derive(Clone)]
pub enum Sign {
    /// What identifies the agent, then its name.
    Agent(String, String),
    /// The same in a frame of its own, where it is larger.
    Framed(String, String),
    Mochi(Portrait),
    /// How a conversation stands.
    State(State),
    /// The logo of a project, or its letter.
    Project(Rc<Project>),
}

/// How a thing that is pressed looks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A button whose ground is drawn by who asks for it.
    Drawn,
    /// Nothing until the pointer is over it.
    Bare,
    /// A link: only the pointer's shape tells.
    Link,
    Outline,
    /// A framed line over the page, round as a card.
    Pill,
    Primary,
}

/// What laying out needs to know.
#[derive(Clone, Copy)]
pub struct Setter<'a> {
    pub ctx: &'a Context,
    pub theme: &'a Theme,
    pub words: &'static Words,
}

impl Setter<'_> {
    /// Another one for each palette and each language: what is laid out for one is laid out again for the next.
    pub fn number(&self) -> (u64, usize) {
        (self.theme.number(), std::ptr::from_ref(self.words).addr())
    }

    pub fn job(&self, job: LayoutJob) -> Arc<Galley> {
        self.ctx.fonts_mut(|fonts| fonts.layout_job(job))
    }

    pub fn text(&self, text: impl Into<String>, format: TextFormat, width: f32) -> Arc<Galley> {
        let mut job = one(text.into(), format);
        job.wrap = TextWrapping::wrap_at_width(width);
        self.job(job)
    }

    /// One line, cut where the room ends.
    pub fn line(&self, text: impl Into<String>, format: TextFormat, width: f32) -> Arc<Galley> {
        let mut job = one(text.into(), format);
        job.wrap = TextWrapping::truncate_at_width(width);
        self.job(job)
    }

    pub fn icon(&self, icon: char, size: f32, color: Color32) -> Arc<Galley> {
        self.text(icon, Theme::text(Face::Icon, size, color), f32::INFINITY)
    }
}

fn one(text: String, mut format: TextFormat) -> LayoutJob {
    figures(&text, &mut format);
    LayoutJob::single_section(text, format)
}

impl Sheet {
    pub fn fill(&mut self, rect: Rect, corners: impl Into<CornerRadius>, fill: Color32, edge: Color32) {
        self.pieces.push(Piece::Fill { rect, corners: corners.into(), fill, edge });
        self.reach(rect.max);
    }

    pub fn text(&mut self, at: Pos2, galley: Arc<Galley>) {
        self.reach(at + galley.size());
        self.pieces.push(Piece::Text { at, galley, ends: Ends::Line });
    }

    /// The same for a time or a count, that a copy of what is around it leaves out.
    pub fn note(&mut self, at: Pos2, galley: Arc<Galley>) {
        self.text(at, galley);
        self.ends(Ends::Never);
    }

    /// A code, with the language it is in if that is known. Returns its size.
    pub fn code(
        &mut self,
        set: &Setter,
        at: Pos2,
        (text, marked): (String, Marked),
        language: Option<&'static Language>,
        of: (TextFormat, f32),
    ) -> Vec2 {
        let Some(language) = language else {
            let galley = tint::plain(set, text, &marked, of);
            let size = galley.size();
            self.text(at, galley);
            return size;
        };
        let code = Code::new(set, text, marked, language, of);
        let size = code.plain.size();
        self.reach(at + size);
        self.pieces.push(Piece::Code { at, code: Rc::new(code), ends: Ends::Line });
        size
    }

    pub fn mark(&mut self, anchor: Align2, at: Pos2, galley: Arc<Galley>) {
        let rect = anchor.anchor_size(at, galley.size());
        self.reach(rect.max);
        self.pieces.push(Piece::Mark { at: rect.min, galley });
    }

    /// The name of a button that says something of the conversation.
    pub fn name(&mut self, anchor: Align2, at: Pos2, galley: Arc<Galley>) {
        let rect = anchor.anchor_size(at, galley.size());
        self.reach(rect.max);
        self.pieces.push(Piece::Name { at: rect.min, galley });
    }

    pub fn press(&mut self, rect: Rect, name: impl Into<String>, look: Look, order: Order) {
        self.pieces.push(Piece::Press { rect, name: name.into(), look, order, hint: String::new(), about: None });
        self.reach(rect.max);
    }

    /// Words that lead somewhere.
    pub fn link(&mut self, set: &Setter, rect: Rect, name: impl Into<String>, target: Rc<Target>) {
        self.pieces.push(Piece::Link { rect, name: name.into(), target, words: set.words });
    }

    /// A button named by its words, whose right end is at `right`. Returns its left one.
    pub fn button(&mut self, set: &Setter, right: f32, middle: f32, name: &str, look: Look, order: Order) -> f32 {
        let ink = if look == Look::Primary { set.theme.accent_ink } else { set.theme.muted };
        let galley = set.line(name, Theme::text(Face::Text, 14.0, ink), f32::INFINITY);
        let size = vec2(galley.size().x + 26.0, 30.0);
        let rect = Rect::from_min_size(pos2(right - size.x, middle - 15.0), size);
        self.press(rect, name, look, order);
        self.mark(Align2::CENTER_CENTER, rect.center(), galley);
        rect.left()
    }

    /// What the last button does, for who points at it.
    pub fn hint(&mut self, says: &str) {
        let last = self.pieces.iter_mut().rev().find_map(|piece| match piece {
            Piece::Press { hint, .. } => Some(hint),
            _ => None,
        });
        last.into_iter().for_each(|hint| *hint = says.into());
    }

    /// What its buttons are about, but for those that were told already. Each is known by that and by what it does: one
    /// that takes the place of another while it is pressed is not pressed, and one that moves still is.
    pub fn about(&mut self, what: Id) {
        let mut names = Vec::new();
        for piece in &mut self.pieces {
            if let Piece::Press { about: about @ None, name, .. } | Piece::Tool { about: about @ None, name, .. } =
                piece
            {
                // Two options can say the same.
                let nth = names.iter().filter(|known| *known == name).count();
                *about = Some(what.with(&*name).with(nth));
                names.push(name.clone());
            }
        }
    }

    /// The same button with what it does, whose name is cut when it is long. `whole` is all of it.
    pub fn answer(
        &mut self,
        set: &Setter,
        right: f32,
        middle: f32,
        (name, whole, hint): (&str, &str, &str),
        look: Look,
        order: Order,
    ) -> f32 {
        let ink = if look == Look::Primary { set.theme.accent_ink } else { set.theme.muted };
        let said = set.line(name, Theme::text(Face::Text, 14.0, ink), 200.0);
        let size = vec2(said.size().x + 26.0, 30.0);
        let rect = Rect::from_min_size(pos2(right - size.x, middle - 15.0), size);
        self.press(rect, whole, look, order);
        self.hint(hint);
        self.mark(Align2::CENTER_CENTER, rect.center(), said);
        rect.left()
    }

    /// The texts that are read in it and in its parts, and where.
    pub fn texts(&self) -> Vec<(Pos2, &Arc<Galley>)> {
        let mut texts = Vec::new();
        self.gather(Vec2::ZERO, &mut texts);
        texts
    }

    fn gather<'a>(&'a self, by: Vec2, texts: &mut Vec<(Pos2, &'a Arc<Galley>)>) {
        for piece in &self.pieces {
            match piece {
                Piece::Text { at, galley, .. } | Piece::Name { at, galley } => texts.push((*at + by, galley)),
                Piece::Code { at, code, .. } => texts.push((*at + by, &code.plain)),
                Piece::Part { at, sheet, is_read: true, .. } => sheet.gather(at.to_vec2() + by, texts),
                _ => {}
            }
        }
    }

    pub fn clock(&mut self, set: &Setter, anchor: Align2, at: Pos2, since: Time, turns: bool) {
        self.pieces.push(Piece::Clock { anchor, at, since, ink: set.theme.muted, words: set.words, turns });
        self.reach(at);
    }

    pub fn spin(&mut self, at: Pos2) {
        self.pieces.push(Piece::Spin { at });
        self.reach(at);
    }

    /// A thin line that moves as long as something is at work.
    pub fn sweep(&mut self, rect: Rect) {
        self.pieces.push(Piece::Sweep { rect });
        self.reach(rect.max);
    }

    pub fn sound(&mut self, set: &Setter, rect: Rect, of: Which, name: &str) {
        self.pieces.push(Piece::Sound { rect, of, name: name.into(), words: set.words });
        self.reach(rect.max);
    }

    pub fn film(&mut self, set: &Setter, rect: Rect, film: Told, corners: CornerRadius) {
        self.pieces.push(Piece::Film { rect, film: Arc::new(film), corners, words: set.words });
        self.reach(rect.max);
    }

    /// Puts another sheet in this one.
    pub fn place(&mut self, sheet: &Self, by: Vec2) {
        self.pieces.extend(sheet.pieces.iter().cloned().map(|mut piece| {
            match &mut piece {
                Piece::Fill { rect, .. }
                | Piece::Press { rect, .. }
                | Piece::Link { rect, .. }
                | Piece::Sound { rect, .. }
                | Piece::Film { rect, .. }
                | Piece::Told { rect, .. }
                | Piece::Live { rect, .. }
                | Piece::Sweep { rect }
                | Piece::Picture { rect, .. } => *rect = rect.translate(by),
                Piece::Text { at, .. }
                | Piece::Code { at, .. }
                | Piece::Mark { at, .. }
                | Piece::Name { at, .. }
                | Piece::Clock { at, .. }
                | Piece::Spin { at }
                | Piece::Sign { at, .. }
                | Piece::Part { at, .. }
                | Piece::Tool { center: at, .. } => *at += by,
                Piece::Shape(shape) => shape.translate(by),
                Piece::Aside { over, sheet } => {
                    let mut moved = Self::default();
                    moved.place(sheet, by);
                    (*over, *sheet) = (over.translate(by), moved);
                }
            }
            piece
        }));
        self.reach((by + sheet.size).to_pos2());
    }

    /// The same for one that serves again: it is not copied, and costs nothing while it is out of sight.
    pub fn part(&mut self, sheet: Rc<Self>, by: Vec2) {
        self.begun(sheet, by, None);
    }

    /// The same for one that came at that moment, and eases in.
    pub fn begun(&mut self, sheet: Rc<Self>, by: Vec2, begun: Option<f64>) {
        self.reach((by + sheet.size).to_pos2());
        self.pieces.push(Piece::Part { at: by.to_pos2(), sheet, is_read: true, begun });
    }

    /// The same for what is no part of what is said, as the steps of an answer are.
    pub fn beside(&mut self, sheet: Rc<Self>, by: Vec2) {
        self.reach((by + sheet.size).to_pos2());
        self.pieces.push(Piece::Part { at: by.to_pos2(), sheet, is_read: false, begun: None });
    }

    pub fn shape(&mut self, shape: Shape) {
        self.reach(shape.visual_bounding_rect().max);
        self.pieces.push(Piece::Shape(shape));
    }

    /// Another sheet that shows while the pointer is over a place of this one. Its own room is always kept.
    pub fn aside(&mut self, over: Rect, sheet: Self) {
        self.reach(sheet.size.to_pos2());
        self.pieces.push(Piece::Aside { over, sheet });
    }

    /// The same for what a person presses. A finger points at nothing: a phone always shows it.
    pub fn tools(&mut self, set: &Setter, over: Rect, tools: Self) {
        if phone::is_on(set.ctx) {
            self.place(&tools, Vec2::ZERO);
        } else {
            self.aside(over, tools);
        }
    }

    pub fn picture(&mut self, rect: Rect, picture: Picture, corners: impl Into<CornerRadius>, fills: bool) {
        self.pieces.push(Piece::Picture { rect, picture, corners: corners.into(), fills });
        self.reach(rect.max);
    }

    pub fn sign(&mut self, at: Pos2, sign: Sign) {
        self.pieces.push(Piece::Sign { at, sign });
        self.reach(at);
    }

    fn reach(&mut self, to: Pos2) {
        self.size = self.size.max(to.to_vec2());
    }
}

const TOOL: Vec2 = vec2(28.0, 24.0);
