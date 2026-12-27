//! What a page opens over itself: the lines of a list to choose from, and what can be done where the second button was
//! pressed. WebKit leaves both to the program it is in, and ours has no window of its own.

use crate::{
    menu,
    sheet::Setter,
    texts::{COPY, COPY_LINK, Text},
    web::ground,
};
use egui::{Context, Id, Popup, PopupCloseBehavior, PopupKind, Rect, ScrollArea, Ui, vec2};
use page::{Act, Line};

const TAB: Text = Text("Open link in new tab", "Ouvrir le lien dans un nouvel onglet");
const CUT: Text = Text("Cut", "Couper");
const PASTE: Text = Text("Paste", "Coller");
const ALL: Text = Text("Select all", "Tout sélectionner");
const TALLEST: f32 = 420.0;

#[derive(Clone)]
pub enum Asked {
    Lines([i32; 4], Vec<Line>),
    Menu([i32; 2], Vec<Act>),
}

pub enum Chosen {
    /// This one, or none of them: the page waits for either.
    Line(Option<u32>),
    Act(Act),
    Nothing,
}

impl Asked {
    /// Shows it over the page that stands there. Says what became of it, once something did.
    pub fn show(&self, ctx: &Context, set: &Setter, page: &str, place: Rect) -> Option<Chosen> {
        let scale = ctx.pixels_per_point();
        let ([left, top, wide, tall], none) = match self {
            Self::Lines(at, _) => (*at, Chosen::Line(None)),
            Self::Menu([left, top], _) => ([*left, *top, 0, 0], Chosen::Nothing),
        };
        let corner = place.min + vec2(left as f32, top as f32) / scale;
        let under = Rect::from_min_size(corner, vec2(wide as f32, tall as f32) / scale);
        let layer = ctx.read_response(ground(page)).map_or(egui::LayerId::background(), |floor| floor.layer_id);
        let (mut open, mut chosen) = (true, None);
        Popup::new(Id::unique(("page list", page)), ctx.clone(), under, layer)
            .kind(PopupKind::Menu)
            .gap(2.0)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .open_bool(&mut open)
            .show(|ui| {
                ScrollArea::vertical().max_height(TALLEST).show(ui, |ui| chosen = self.lines(ui, set));
            });
        chosen.or_else(|| (!open).then_some(none))
    }

    fn lines(&self, ui: &mut Ui, set: &Setter) -> Option<Chosen> {
        let mut chosen = None;
        match self {
            Self::Menu(_, acts) => {
                for act in acts {
                    let name = match act {
                        Act::Tab(_) => TAB,
                        Act::Link(_) => COPY_LINK,
                        Act::Cut => CUT,
                        Act::Copy => COPY,
                        Act::Paste => PASTE,
                        Act::All => ALL,
                    };
                    if menu::word(ui, set, set.words.say(name)) {
                        chosen = Some(Chosen::Act(act.clone()));
                    }
                }
            }
            Self::Lines(_, lines) => {
                for (nth, line) in (0..).zip(lines) {
                    // Two of them can have one name.
                    ui.push_id(nth, |ui| match line {
                        Line { heads: true, name, .. } => menu::head(ui, set, name),
                        Line { on: false, name, .. } => {
                            ui.add_enabled_ui(false, |ui| menu::choice(ui, set, false, name, None));
                        }
                        Line { chosen: is_chosen, name, .. } => {
                            if menu::choice(ui, set, *is_chosen, name, None) {
                                chosen = Some(Chosen::Line(Some(nth)));
                            }
                        }
                    });
                }
            }
        }
        chosen
    }
}
