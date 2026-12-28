//! What a mochi looks like, on a disc: its robot, the picture that its person gave it, or the letters they chose. It is
//! grey while it has nothing to say, and the ring around it says how it stands.

use crate::{
    faces::{self, Mood},
    link::Link,
    order::State,
    pictures,
    robots::{Family, Robot},
    sheet::Setter,
    store::News,
    theme::{Face, Theme},
};
use api::{
    MochiId,
    mochis::{GetPicture, Picture},
    projects::{self, Project, ProjectIcon, ProjectParams},
};
use egui::{
    Align2, Color32, ColorImage, Context, FontId, Id, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Ui,
    Vec2, emath::GuiRounding, epaint::RectShape, pos2,
};
use std::{collections::HashMap, f32::consts::TAU};

/// How far the picture reaches from its middle, and the ring around it.
pub const ROUND: f32 = 20.0;
const RING: f32 = 2.5;
/// The same for a small one, beside what it said.
const SMALL: f32 = 9.0;
/// The longest side of a picture, in pixels: enough for a screen that has three for a point.
const LARGEST: u32 = 128;

#[derive(Clone)]
pub enum Portrait {
    Robot(Robot),
    /// The picture the core keeps under this name, and the robot in its place when it has none.
    Given(String, Robot),
    Letters(String),
}

/// How it stands: what the ring says, whether it sleeps, whether it shows its colours, and how large it is.
#[derive(Clone, Copy)]
pub struct Stand {
    pub state: State,
    pub asleep: bool,
    pub lit: bool,
    pub round: f32,
}

impl Stand {
    /// One that sleeps is fainter.
    fn tint(self) -> Color32 {
        let sleeps = self.asleep && matches!(self.state, State::Rests);
        if sleeps { Color32::WHITE.gamma_multiply(0.7) } else { Color32::WHITE }
    }
}

/// What was drawn, or came.
#[derive(Clone, Default)]
struct Known {
    robots: HashMap<(Robot, Mood, u16, bool), TextureHandle>,
    /// In greys and in colours. Without them, one that was asked for, or that the core has not.
    given: HashMap<String, Given>,
}

#[derive(Clone)]
enum Given {
    Asked,
    Missing,
    Here([TextureHandle; 2]),
}

impl Portrait {
    pub fn of(id: MochiId, name: &str, avatar: &str) -> Self {
        let (own, id) = (avatar.trim(), id.to_string());
        if own.is_empty() {
            Self::Robot(Robot::drawn(&id))
        } else if own.starts_with("img:") {
            Self::Given(own.to_string(), Robot::drawn(&id))
        } else if let Some(robot) = Robot::parse(own) {
            Self::Robot(robot)
        } else if own.chars().filter(|letter| !matches!(letter, '\u{200d}' | '\u{fe0f}')).count() <= 2 {
            // An emoji may be two that are joined.
            Self::Letters(own.to_string())
        } else {
            Self::Letters(initials(name))
        }
    }

    /// Its robot, also when it wears something else: it is what its person begins from.
    pub fn robot(&self, id: MochiId) -> Robot {
        match self {
            Self::Robot(robot) | Self::Given(_, robot) => *robot,
            Self::Letters(_) => Robot::drawn(&id.to_string()),
        }
    }

    /// Draws a small one, in greys and without its ring. Returns the same.
    pub fn small(&self, ui: &Ui, middle: Pos2) -> Option<String> {
        self.sized(ui, middle, SMALL, false)
    }

    /// The same of another size, and with its colours when it is lit.
    pub fn sized(&self, ui: &Ui, middle: Pos2, round: f32, lit: bool) -> Option<String> {
        let robot = match self {
            Self::Robot(robot) => robot,
            Self::Given(name, robot) => match given(ui.ctx(), name) {
                Some(Given::Here(both)) => {
                    paint(ui, &both[usize::from(lit)], middle, round);
                    return None;
                }
                Some(Given::Asked | Given::Missing) => robot,
                None => return Some(name.clone()),
            },
            Self::Letters(letters) => {
                let font = FontId::new(round, Face::Title.into());
                ui.painter().text(middle, Align2::CENTER_CENTER, letters, font, Theme::of(ui.ctx()).foreground);
                return None;
            }
        };
        paint(ui, &drawn(ui, *robot, Stand { state: State::Rests, asleep: false, lit, round: ROUND }), middle, round);
        None
    }

    /// Draws it. Returns the name of the picture that is still to be asked for.
    pub fn show(&self, ui: &Ui, set: &Setter, middle: Pos2, stand: Stand) -> Option<String> {
        let theme = set.theme;
        let mut asks = None;
        let own = match self {
            Self::Robot(robot) => Some(robot),
            Self::Given(name, robot) => match given(ui.ctx(), name) {
                Some(Given::Here(both)) => {
                    seen(ui, &both[usize::from(stand.lit)], middle, stand.round, stand.tint());
                    None
                }
                Some(Given::Missing) => Some(robot),
                before @ (Some(Given::Asked) | None) => {
                    ui.painter().circle_filled(middle, stand.round, theme.surface_3);
                    asks = before.is_none().then(|| name.clone());
                    None
                }
            },
            Self::Letters(letters) => {
                ui.painter().circle_filled(middle, stand.round, theme.surface_3);
                let letters =
                    set.line(letters, Theme::text(Face::Title, stand.round * 0.75, theme.foreground), f32::INFINITY);
                ui.painter().galley(middle - letters.size() / 2.0, letters, theme.foreground);
                None
            }
        };
        if let Some(robot) = own {
            seen(ui, &drawn(ui, *robot, stand), middle, stand.round, stand.tint());
        }
        let rest = own.map_or(theme.edge, |robot| faces::color(*robot).gamma_multiply(0.5));
        ui.painter().extend(ring(theme, stand, rest, middle));
        asks
    }
}

/// The ring, dashed while it waits for its turn or sleeps.
fn ring(theme: &Theme, stand: Stand, rest: Color32, middle: Pos2) -> Vec<Shape> {
    let (color, dashed) = match stand.state {
        State::Waits => (theme.live, false),
        State::Failed | State::Stopped => (theme.danger, false),
        State::Works | State::Awaits(_) => (theme.accent, false),
        State::New => (theme.foreground, false),
        State::Queued => (theme.muted.gamma_multiply(0.7), true),
        State::Rests if stand.asleep => (theme.edge, true),
        State::Rests => (rest, false),
    };
    let (stroke, reach) = (Stroke::new(1.5, color), stand.round + RING);
    if !dashed {
        return vec![Shape::circle_stroke(middle, reach, stroke)];
    }
    let around = (0..=72).map(|step| middle + reach * Vec2::angled(TAU * step as f32 / 72.0)).collect::<Vec<_>>();
    // A whole number of them, so that the last one ends where the first begins.
    let whole = TAU * reach;
    let (count, dash) = if stand.state == State::Queued { (10.0, whole * 0.04) } else { (14.0, whole * 0.02 + 1.5) };
    Shape::dashed_line(&around, stroke, dash, whole / count - dash)
}

/// The robot, drawn once for each way it looks.
fn drawn(ui: &Ui, robot: Robot, stand: Stand) -> TextureHandle {
    let mood = match stand.state {
        State::Failed | State::Stopped => Mood::Dizzy,
        State::Rests if stand.asleep => Mood::Asleep,
        State::Waits | State::Works | State::Awaits(_) | State::Queued | State::New | State::Rests => Mood::Awake,
    };
    face(ui, (robot, mood, stand.lit), ROUND)
}

/// The robot of the house, where there is nothing else to show.
pub fn house(ui: &Ui, middle: Pos2, round: f32) {
    let robot = Robot { family: Family::Jelly, shape: 0, color: 6, eyes: 0, mouth: 1, top: 0, cheeks: 1, gear: 0 };
    paint(ui, &face(ui, (robot, Mood::Awake, true), round), middle, round);
}

fn face(ui: &Ui, (robot, mood, lit): (Robot, Mood, bool), round: f32) -> TextureHandle {
    let side = (2.0 * round * ui.pixels_per_point()).round() as u16;
    let key = (robot, mood, side, lit);
    if let Some(known) = known(ui.ctx(), |known| known.robots.get(&key).cloned()) {
        return known;
    }
    let texture = load(ui.ctx(), faces::draw(robot, mood, side, lit));
    known(ui.ctx(), |known| known.robots.insert(key, texture.clone()));
    texture
}

/// The picture of that name. One that nobody asked for is from now on.
fn given(ctx: &Context, name: &str) -> Option<Given> {
    known(ctx, |known| {
        let before = known.given.get(name).cloned();
        if before.is_none() {
            known.given.insert(name.to_string(), Given::Asked);
        }
        before
    })
}

fn known<T>(ctx: &Context, with: impl FnOnce(&mut Known) -> T) -> T {
    ctx.data_mut(|data| with(data.get_temp_mut_or_default::<Known>(Id::NULL)))
}

fn load(ctx: &Context, image: ColorImage) -> TextureHandle {
    ctx.load_texture("mochi", image, TextureOptions::LINEAR)
}

/// The middle of it, cut to the disc.
fn paint(ui: &Ui, texture: &TextureHandle, middle: Pos2, round: f32) {
    seen(ui, texture, middle, round, Color32::WHITE);
}

/// The same behind a tint, as that of one that sleeps.
fn seen(ui: &Ui, texture: &TextureHandle, middle: Pos2, round: f32, tint: Color32) {
    let place = Rect::from_center_size(middle, Vec2::splat(2.0 * round));
    let place = place.translate(place.min.round_to_pixels(ui.pixels_per_point()) - place.min);
    let size = texture.resolution_vec2();
    let part = Rect::from_center_size(pos2(0.5, 0.5), Vec2::splat(size.min_elem()) / size);
    let disc = RectShape::filled(place, round, tint).with_texture(texture.id(), part);
    ui.painter().add(disc);
}

/// Asks the core for a picture that a person gave to a mochi.
pub fn fetch(link: &Link, avatar: String) {
    let asked = Picture { avatar: avatar.clone() };
    let read = pictures::little(link, LARGEST, |image| News::Portrait(avatar, image));
    link.try_ask::<GetPicture>(asked, move |answer| read(answer.ok().map(|picture| picture.data_url)));
}

/// Asks the core for the logo of a project, once for each version of it.
pub fn fetch_logo(ctx: &Context, link: &Link, project: &Project) {
    let Some(name) = logo(project).filter(|name| given(ctx, name).is_none()) else {
        return;
    };
    let read = pictures::little(link, LARGEST, |image| News::Portrait(name, image));
    link.try_ask::<projects::Icon>(ProjectParams { project_id: project.id }, move |answer| {
        read(answer.ok().map(|icon| icon.data_url))
    });
}

fn logo(project: &Project) -> Option<String> {
    let Some(ProjectIcon::Image { version }) = &project.icon else {
        return None;
    };
    Some(format!("{} {version}", project.id))
}

/// Draws the logo of a project. Says whether it has one that is here.
pub fn show_logo(ui: &Ui, project: &Project, place: Rect) -> bool {
    let known = logo(project).and_then(|name| known(ui.ctx(), |known| known.given.get(&name).cloned()));
    let Some(Given::Here([_, texture])) = known else {
        return false;
    };
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().add(RectShape::filled(place, 4, Color32::WHITE).with_texture(texture.id(), whole));
    true
}

/// Keeps one that came.
pub fn keep(ctx: &Context, name: String, image: Option<ColorImage>) {
    let came = image.map_or(Given::Missing, |image| {
        let mut grey = image.clone();
        grey.pixels_mut().iter_mut().for_each(|pixel| *pixel = faces::grey(*pixel));
        Given::Here([load(ctx, grey), load(ctx, image)])
    });
    known(ctx, |known| known.given.insert(name, came));
}

/// The first letter of the first two words of a name.
fn initials(name: &str) -> String {
    name.split_whitespace().take(2).filter_map(|word| word.chars().next()).flat_map(char::to_uppercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mochi_wears_what_its_person_chose() {
        let id = MochiId::new();
        let worn = |avatar: &str| match Portrait::of(id, "petit loup gris", avatar) {
            Portrait::Robot(robot) if robot == Robot::drawn(&id.to_string()) => "its own".to_string(),
            Portrait::Robot(robot) => format!("{robot:?}"),
            Portrait::Given(name, _) => name,
            Portrait::Letters(letters) => letters,
        };
        assert_eq!(worn(" "), "its own");
        assert!(worn("bot:c.2.8.4.2").contains("Retro"));
        assert_eq!(worn("img:0123456789abcdef"), "img:0123456789abcdef");
        assert_eq!(worn("\u{1f469}\u{200d}\u{1f4bb}"), "\u{1f469}\u{200d}\u{1f4bb}", "one emoji");
        assert_eq!(worn("something else"), "PL");
    }
}
