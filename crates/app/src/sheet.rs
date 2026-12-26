//! What has been laid out and where: kept while it does not change, so that drawing it again costs nothing but the
//! drawing. A sheet is made by a [`Setter`] and placed in others.

mod draw;
mod press;

pub use draw::{COPIED, IS_COPIED, meta, spinner};
pub use press::{extent, icon_button, part, press, ring};

use crate::{
    app::Order,
    markdown::Target,
    order::State,
    pictures::Picture,
    portraits::Portrait,
    shown::Which,
    theme::{Face, Theme},
    tint::{self, Code, Language, Marked},
    words::Words,
};
use api::Time;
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
    },
    /// The same, for a code.
    Code {
        at: Pos2,
        code: Rc<Code>,
    },
    /// An icon, or the name of a button.
    Mark {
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
    /// A small button that is an icon.
    Tool {
        center: Pos2,
        icon: char,
        name: String,
        act: Act,
        words: &'static Words,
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
    /// What shows only while the pointer is over a place, or the keyboard in it.
    Aside {
        over: Rect,
        sheet: Sheet,
    },
    /// Another sheet, kept as it is and drawn only where it is seen.
    Part {
        at: Pos2,
        sheet: Rc<Sheet>,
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
    Mochi(Portrait),
    /// How a conversation stands.
    State(State),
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
        let mut job = LayoutJob::single_section(text.into(), format);
        job.wrap = TextWrapping::wrap_at_width(width);
        self.job(job)
    }

    /// One line, cut where the room ends.
    pub fn line(&self, text: impl Into<String>, format: TextFormat, width: f32) -> Arc<Galley> {
        let mut job = LayoutJob::single_section(text.into(), format);
        job.wrap = TextWrapping::truncate_at_width(width);
        self.job(job)
    }

    pub fn icon(&self, icon: char, size: f32, color: Color32) -> Arc<Galley> {
        self.text(icon, Theme::text(Face::Icon, size, color), f32::INFINITY)
    }
}

impl Sheet {
    pub fn fill(&mut self, rect: Rect, corners: impl Into<CornerRadius>, fill: Color32, edge: Color32) {
        self.pieces.push(Piece::Fill { rect, corners: corners.into(), fill, edge });
        self.reach(rect.max);
    }

    pub fn text(&mut self, at: Pos2, galley: Arc<Galley>) {
        self.reach(at + galley.size());
        self.pieces.push(Piece::Text { at, galley });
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
        self.pieces.push(Piece::Code { at, code: Rc::new(code) });
        size
    }

    pub fn mark(&mut self, anchor: Align2, at: Pos2, galley: Arc<Galley>) {
        let rect = anchor.anchor_size(at, galley.size());
        self.reach(rect.max);
        self.pieces.push(Piece::Mark { at: rect.min, galley });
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

    /// What its buttons are about. One that takes the place of another while it is pressed is not pressed.
    pub fn about(&mut self, what: Id) {
        for piece in &mut self.pieces {
            if let Piece::Press { about, .. } = piece {
                *about = Some(what);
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

    /// The texts that are read in it, and where.
    pub fn texts(&self) -> impl Iterator<Item = (Pos2, &Arc<Galley>)> {
        self.pieces.iter().filter_map(|piece| match piece {
            Piece::Text { at, galley } => Some((*at, galley)),
            _ => None,
        })
    }

    pub fn clock(&mut self, set: &Setter, anchor: Align2, at: Pos2, since: Time, turns: bool) {
        self.pieces.push(Piece::Clock { anchor, at, since, ink: set.theme.muted, words: set.words, turns });
        self.reach(at);
    }

    pub fn spin(&mut self, at: Pos2) {
        self.pieces.push(Piece::Spin { at });
        self.reach(at);
    }

    pub fn sound(&mut self, set: &Setter, rect: Rect, of: Which, name: &str) {
        self.pieces.push(Piece::Sound { rect, of, name: name.into(), words: set.words });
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
                | Piece::Told { rect, .. }
                | Piece::Picture { rect, .. } => *rect = rect.translate(by),
                Piece::Text { at, .. }
                | Piece::Code { at, .. }
                | Piece::Mark { at, .. }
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
        self.reach((by + sheet.size).to_pos2());
        self.pieces.push(Piece::Part { at: by.to_pos2(), sheet });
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

    pub fn picture(&mut self, rect: Rect, picture: Picture, corners: impl Into<CornerRadius>, fills: bool) {
        self.pieces.push(Piece::Picture { rect, picture, corners: corners.into(), fills });
        self.reach(rect.max);
    }

    /// A small button that is an icon, around there.
    pub fn tool(&mut self, set: &Setter, center: Pos2, icon: char, name: impl Into<String>, act: Act) {
        self.pieces.push(Piece::Tool { center, icon, name: name.into(), act, words: set.words });
        self.reach(center + TOOL / 2.0);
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
