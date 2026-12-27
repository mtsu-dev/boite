//! What a mochi looks like, and how its person changes that: another robot at a press, one that is put together part by
//! part on the robot itself, or a picture of their own.

use super::beside;
use crate::{
    app::Order,
    faces::{self, Mood},
    facts::{Fact, Mark},
    form::{Form, button, button_wide},
    link::Link,
    order::State,
    portraits::{Portrait, ROUND, Stand},
    robots::{Family, Part, Robot},
    sheet::{Look, icon_button, press},
    store::News,
    texts::{CUSTOMIZE, DONE, NONE, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    MochiId,
    attachments::IMAGES,
    mochis::{Draft, PutPicture, PutPictureParams},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::{
    Color32, Rect, Role, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2, WidgetInfo, epaint::RectShape,
    pos2, vec2,
};
use image::{ImageFormat, imageops::FilterType};
use rfd::AsyncFileDialog;
use std::{collections::HashMap, fs, io::Cursor, time::Instant};
use tokio::runtime::Runtime;

const STYLE: Text = Text("Style", "Style");
const SHUFFLE: Text = Text("Shuffle", "Mélanger");
const PICTURE: Text = Text("Use your own picture", "Utiliser votre propre image");
const UNREADABLE: Text = Text(
    "This file is not an image Boite can read. Pick a PNG, JPEG, WebP or GIF.",
    "Ce fichier n'est pas une image lisible par Boite. Choisissez un fichier PNG, JPEG, WebP ou GIF.",
);
const FAMILIES: [Text; 4] =
    [Text("Jelly", "Gelée"), Text("Bubble", "Bulle"), Text("Capsule", "Capsule"), Text("Retro", "Rétro")];
/// The side of a picture that a person brings, four times the largest that is drawn of it.
const SIDE: u32 = 256;
/// What the core takes of one, in bytes. One that moves goes as it is below that.
const LARGEST: usize = 512 * 1024;
/// The robot while it is dressed, and the column it has.
const LARGE: f32 = 52.0;
const COLUMN: f32 = 2.0 * LARGE + 24.0;
/// A choice, the robot in it, and what is between two.
const CHOICE: f32 = 42.0;
const THUMB: f32 = 17.0;
const SWATCH: f32 = 28.0;
const GAP: f32 = 6.0;
const LABEL: f32 = 20.0;
/// How long a frame may draw robots, in milliseconds. The rest come in the next ones.
const BUDGET: u128 = 5;

const fn called(part: Part) -> Text {
    match part {
        Part::Shape => Text("Shape", "Forme"),
        Part::Color => Text("Color", "Couleur"),
        Part::Eyes => Text("Eyes", "Yeux"),
        Part::Mouth => Text("Mouth", "Bouche"),
        Part::Top => Text("Top", "Sur la tête"),
        Part::Cheeks => Text("Cheeks", "Joues"),
        Part::Gear => Text("Gear", "Accessoire"),
    }
}

#[derive(Default)]
pub struct Dress {
    open: bool,
    /// Every robot that the choices show, for the one that is worn.
    drawn: HashMap<(Robot, u16), TextureHandle>,
    worn: Option<Robot>,
    /// The picture that a person chose last, on its way to the core.
    sent: Option<Mark>,
}

impl Dress {
    /// Its face, and what changes it. Gives what it wears from now on, as its profile says it.
    pub fn show(&mut self, form: &mut Form, id: MochiId, own: &Draft, about: &str) -> Option<String> {
        const SIGN: f32 = 32.0;
        let (set, words) = (form.view.set, form.view.set.words);
        let robot = Portrait::of(id, &own.name, &own.avatar).robot(id);
        let shuffle = words.say(SHUFFLE);
        let wide = [2.0 * ROUND + 8.0, button_wide(set, shuffle), SIGN, SIGN];
        let rect = form.line(words.say(STYLE), about, wide.iter().sum::<f32>() + 24.0);
        let places = beside(rect, &wide);
        let stand = Stand { state: State::Rests, asleep: false, lit: true, round: ROUND };
        let asks = Portrait::of(id, &own.name, &own.avatar).show(form.ui, set, places[0].center(), stand);
        form.orders.extend(asks.map(Order::Portrait));
        let mut wears = button(form.ui, set, places[1], ("face", shuffle), Look::Outline).then(|| robot.another());
        if icon_button(form.ui, set, places[2].center(), icon::PALETTE, 16.0, words.say(CUSTOMIZE), true) {
            self.open = !self.open;
        }
        if icon_button(form.ui, set, places[3].center(), icon::IMAGE, 16.0, words.say(PICTURE), true) {
            let mark = Mark::next();
            self.sent = Some(mark);
            form.orders.push(Order::Wears(mark));
        }
        if self.open {
            wears = self.parts(form, robot).or(wears);
        } else {
            self.drawn.clear();
        }
        if wears.is_some() {
            // The last choice counts, also when the picture chosen before it is still on its way.
            self.sent = None;
        }
        wears.map(Robot::code).or_else(|| self.brought(form))
    }

    /// The picture that a person chose, once the core has it.
    fn brought(&mut self, form: &Form) -> Option<String> {
        let picture = form.view.store.facts.to::<PutPicture>(self.sent?)?.ok()?;
        (self.sent, self.open) = (None, false);
        Some(picture.avatar.clone())
    }

    /// The robot large, and a row for each of its parts, where every choice is drawn on the robot.
    fn parts(&mut self, form: &mut Form, robot: Robot) -> Option<Robot> {
        if self.worn.replace(robot) != Some(robot) {
            self.drawn.retain(|(one, _), _| *one == robot);
        }
        let (set, words) = (form.view.set, form.view.set.words);
        let room = form.wide() - COLUMN;
        let across = |size: f32| (((room + GAP) / (size + GAP)) as usize).max(1);
        let rows = Part::ALL.map(|part| {
            let size = if part == Part::Color { SWATCH } else { CHOICE };
            // The lively colours, then the soft ones under them.
            let across = if part == Part::Color { across(size).min(9) } else { across(size) };
            (Some(part), usize::from(part.many()), size, across)
        });
        let rows = [(None, Family::ALL.len(), CHOICE, across(CHOICE))].into_iter().chain(rows).collect::<Vec<_>>();
        let tall = |(_, count, size, across): &(Option<Part>, usize, f32, usize)| {
            LABEL + count.div_ceil(*across) as f32 * (size + GAP) + GAP
        };
        let rect = form.more(rows.iter().map(tall).sum::<f32>() + GAP);
        let since = Instant::now();
        let large = pos2(rect.left() + LARGE, rect.top() + LARGE);
        self.face(form, robot, (large, LARGE), since);
        let done = Rect::from_center_size(large + vec2(0.0, LARGE + 28.0), vec2(2.0 * LARGE, 32.0));
        if button(form.ui, set, done, ("face", words.say(DONE)), Look::Outline) {
            self.open = false;
        }
        let (mut top, mut wears) = (rect.top(), None);
        for row in &rows {
            let (part, count, size, across) = *row;
            let title = words.say(part.map_or(STYLE, called));
            let label = set.line(title, Theme::text(Face::Medium, TEXT_META, set.theme.muted), room);
            form.ui.painter().galley(pos2(rect.left() + COLUMN, top), label, set.theme.muted);
            for nth in 0..count {
                let at = vec2((nth % across) as f32, (nth / across) as f32) * (size + GAP);
                let place = Rect::from_min_size(pos2(rect.left() + COLUMN, top + LABEL) + at, Vec2::splat(size));
                if self.choice(form, place, (part, nth as u8, robot), since) {
                    wears = Some(with(robot, part, nth as u8));
                }
            }
            top += tall(row);
        }
        wears
    }

    /// One of them. Says whether it was chosen.
    fn choice(
        &mut self,
        form: &mut Form,
        place: Rect,
        (part, nth, robot): (Option<Part>, u8, Robot),
        since: Instant,
    ) -> bool {
        let theme = form.view.set.theme;
        let (name, option) = (name(form.view.set.words, part, nth), with(robot, part, nth));
        let on = option == robot;
        let pressed = press(form.ui, form.ui.scope_id().with(("robot", part, nth)), place, &name, Look::Drawn, theme);
        pressed.widget_info(|| WidgetInfo::selected(Role::RadioButton, form.ui.is_enabled(), on, &name));
        let edge = if on {
            Stroke::new(1.5, theme.foreground)
        } else {
            Theme::hairline(if pressed.hovered() { theme.foreground } else { theme.edge })
        };
        if part == Some(Part::Color) {
            let circle = Shape::circle_filled(place.center(), SWATCH / 2.0 - 3.0, faces::color(option));
            form.ui.painter().add(circle);
            form.ui.painter().circle_stroke(place.center(), SWATCH / 2.0 - 1.0, if on { edge } else { Stroke::NONE });
        } else {
            form.ui.painter().rect(place, RADIUS_MD, theme.surface_2, edge, StrokeKind::Inside);
            self.face(form, option, (place.center(), THUMB), since);
        }
        pressed.on_hover_text(&name).clicked() && !on
    }

    /// A robot on its disc, or the disc alone until there is time to draw it.
    fn face(&mut self, form: &Form, robot: Robot, (middle, round): (egui::Pos2, f32), since: Instant) {
        let place = Rect::from_center_size(middle, Vec2::splat(2.0 * round));
        let ui = &form.ui;
        if !ui.is_rect_visible(place) {
            return;
        }
        let side = (2.0 * round * ui.pixels_per_point()).round() as u16;
        let drawn = self.drawn.get(&(robot, side)).cloned();
        if drawn.is_none() && since.elapsed().as_millis() >= BUDGET {
            ui.painter().circle_filled(middle, round, form.view.set.theme.surface_3);
            return ui.request_repaint();
        }
        let drawn = drawn.unwrap_or_else(|| {
            let image = faces::draw(robot, Mood::Awake, side, true);
            let drawn = ui.load_texture("robot", image, TextureOptions::LINEAR);
            self.drawn.insert((robot, side), drawn.clone());
            drawn
        });
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let disc = RectShape::filled(place, round, Color32::WHITE).with_texture(drawn.id(), whole);
        ui.painter().add(disc);
    }
}

/// The same robot with another of one of its parts, or of its family.
fn with(mut robot: Robot, part: Option<Part>, nth: u8) -> Robot {
    match part {
        Some(part) => *robot.part(part) = nth,
        None => robot.family = Family::ALL[usize::from(nth)],
    }
    robot
}

fn name(words: &Words, part: Option<Part>, nth: u8) -> String {
    let Some(part) = part else { return words.say(FAMILIES[usize::from(nth)]).into() };
    let of = words.say(called(part));
    match (part.is_optional(), nth) {
        (true, 0) => format!("{of}: {}", words.say(NONE)),
        (true, _) => format!("{of} {nth}"),
        (false, _) => format!("{of} {}", nth + 1),
    }
}

/// Has the person choose a picture, in the window their system has for it, and brings it to the core.
pub fn choose(link: &Link, words: &'static Words, mark: Mark) {
    // It is made here, since some systems only show one from the thread of the window.
    let chosen = AsyncFileDialog::new().add_filter("PNG, JPEG, WebP, GIF", &["png", "jpg", "jpeg", "webp", "gif"]);
    let chosen = chosen.pick_file();
    link.aside(move || {
        let Some(file) = Runtime::new().ok().and_then(|runtime| runtime.block_on(chosen)) else {
            return News::Done;
        };
        let Some(data_url) = fs::read(file.path()).ok().and_then(|bytes| shrunk(&bytes)) else {
            return News::Refused(words.say(UNREADABLE).into());
        };
        let has = move |picture| News::Learned(Fact::of::<PutPicture>(Ok(picture)).to(mark));
        News::Then(Box::new(Order::ask::<PutPicture>(PutPictureParams { data_url, thread_id: None }, has)))
    });
}

/// The square in the middle of a picture, as small as the core takes it. A small one that moves stays as it is.
fn shrunk(bytes: &[u8]) -> Option<String> {
    let format = image::guess_format(bytes).ok().filter(|format| IMAGES.contains(&format.to_mime_type()))?;
    let url = |format: ImageFormat, bytes: &[u8]| {
        format!("data:{};base64,{}", format.to_mime_type(), BASE64_STANDARD.encode(bytes))
    };
    let picture = image::load_from_memory(bytes).ok()?;
    if format == ImageFormat::Gif && bytes.len() <= LARGEST {
        return Some(url(format, bytes));
    }
    let side = SIDE.min(picture.width()).min(picture.height()).max(1);
    let mut png = Cursor::new(Vec::new());
    picture.resize_to_fill(side, side, FilterType::CatmullRom).to_rgba8().write_to(&mut png, ImageFormat::Png).ok()?;
    Some(url(ImageFormat::Png, png.get_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_a_small_square_and_what_is_none_is_refused() {
        let mut wide = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(900, 400, image::Rgb([200, 30, 30]))
            .write_to(&mut wide, ImageFormat::Jpeg)
            .unwrap();
        let url = shrunk(wide.get_ref()).unwrap();
        let png = BASE64_STANDARD.decode(url.strip_prefix("data:image/png;base64,").unwrap()).unwrap();
        let square = image::load_from_memory(&png).unwrap();
        assert_eq!((square.width(), square.height()), (SIDE, SIDE));
        // One that moves would stand still in another format.
        let mut moves = Cursor::new(Vec::new());
        image::RgbaImage::new(3, 5).write_to(&mut moves, ImageFormat::Gif).unwrap();
        assert!(shrunk(moves.get_ref()).unwrap().starts_with("data:image/gif;base64,"));
        assert_eq!(shrunk(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), None);
    }
}
