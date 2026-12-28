//! The marks of the agents, whose shapes are letters of the icon font: `fonts/make.py` draws them in this order. What a
//! gateway has comes with a logo of its own, an image that is drawn as it is.

use crate::{
    desk::brand,
    link::Link,
    pictures,
    sheet::Setter,
    store::News,
    theme::{Face, Theme},
};
use api::{
    accounts::Quota,
    gateway::{Logo, LogoParams},
};
use egui::{
    Color32, ColorImage, Context, Id, Pos2, Rect, TextureHandle, TextureId, TextureOptions, Ui, Vec2,
    emath::GuiRounding, pos2,
};
use std::collections::HashMap;

/// A shape of a mark: its letter, then its colour on dark and on light.
type Shape = (char, u32, u32);

const MARKS: [(&str, &[Shape]); 8] = [
    ("claude", &[('\u{e100}', 0xd97757, 0xd97757)]),
    ("codex", &[('\u{e101}', 0xffffff, 0x000000)]),
    ("opencode", &[('\u{e102}', 0x4b4646, 0xcfcecd), ('\u{e103}', 0xf1ecec, 0x211e1e)]),
    ("pi", &[('\u{e104}', 0xffffff, 0xffffff), ('\u{e105}', 0xffffff, 0xffffff)]),
    ("grok", &[('\u{e106}', 0xf5f5f5, 0x0f0f0f), ('\u{e107}', 0xf5f5f5, 0x0f0f0f)]),
    (
        "vibe",
        &[
            ('\u{e108}', 0xffd700, 0xffd700),
            ('\u{e109}', 0xffaf00, 0xffaf00),
            ('\u{e10a}', 0xff8205, 0xff8205),
            ('\u{e10b}', 0xfa500f, 0xfa500f),
            ('\u{e10c}', 0xe10500, 0xe10500),
        ],
    ),
    ("muse", &[('\u{e10d}', 0x0467df, 0x0467df)]),
    ("dsh", &[('\u{e10e}', 0x4d6bfe, 0x4d6bfe)]),
];

/// The logo of a gateway for a theme, at the size it shows in pixels: one that is drawn smaller than it was made blurs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Given {
    version: String,
    is_dark: bool,
    side: u32,
}

#[derive(Clone)]
enum Held {
    /// It is to be asked for after the frame.
    Wanted,
    Asked,
    /// It did not come, and is asked for again.
    Missing,
    /// No picture can be made of it, now or later: its version is that of its bytes.
    Broken,
    Here(TextureHandle),
}

type Known = HashMap<Given, Held>;

/// Draws the logo of what this is said of: the one that its gateway gives it, or the mark of its agent.
pub fn of(ui: &Ui, set: &Setter, quota: &Quota, center: Pos2, size: f32) {
    let scale = ui.pixels_per_point();
    let given = quota.gateway.as_ref().and_then(|gateway| gateway.logo.clone()).map(|version| Given {
        version,
        is_dark: set.theme.is_dark(),
        side: (size * scale).round() as u32,
    });
    let held = given.map(|given| known(ui.ctx(), |known| known.entry(given).or_insert(Held::Wanted).clone()));
    match held {
        Some(Held::Here(texture)) => {
            let shape = texture.resolution_vec2();
            let place = Rect::from_center_size(center, shape * ((size * scale).round() / shape.max_elem() / scale));
            let place = place.translate(place.min.round_to_pixels(scale) - place.min);
            ui.painter().image(texture.id(), place, WHOLE, Color32::WHITE);
        }
        Some(Held::Wanted | Held::Asked) => {}
        Some(Held::Missing | Held::Broken) | None => {
            show(ui, set, &quota.provider_id, &quota.provider_name, center, size)
        }
    }
}

/// After a frame: asks the core for the logos that it wanted and that nobody had.
pub fn fetch(ctx: &Context, link: &Link) {
    let wanted: Vec<_> = known(ctx, |known| {
        let new = known.iter_mut().filter(|(_, held)| matches!(held, Held::Wanted));
        new.map(|(given, held)| (*held = Held::Asked, given.clone()).1).collect()
    });
    for given in wanted {
        let (asked, is_dark) = (LogoParams { version: given.version.clone() }, given.is_dark);
        let (missing, side) = (given.clone(), given.side);
        let read = pictures::little(link, side, |image| News::Logo(given, Some(image)));
        link.try_ask::<Logo>(asked, move |answer| match answer {
            Ok(logo) => read(Some(if is_dark { logo.dark } else { logo.light.unwrap_or(logo.dark) })),
            Err(_) => News::Logo(missing, None),
        });
    }
}

/// Keeps what came of one: nothing, or its picture when there can be one.
pub fn keep(ctx: &Context, given: Given, came: Option<Option<ColorImage>>) {
    let held = match came {
        None => Held::Missing,
        Some(None) => Held::Broken,
        Some(Some(image)) => Held::Here(ctx.load_texture("quota logo", image, TextureOptions::LINEAR)),
    };
    known(ctx, |known| known.insert(given, held));
}

/// Has those that did not come asked for again, once something draws them.
pub fn again(ctx: &Context) {
    known(ctx, |known| known.retain(|_, held| !matches!(held, Held::Missing)));
}

fn known<T>(ctx: &Context, with: impl FnOnce(&mut Known) -> T) -> T {
    ctx.data_mut(|data| with(data.get_temp_mut_or_default::<Known>(Id::NULL)))
}

/// All of a texture.
const WHOLE: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };

/// Draws the mark of an agent, or the first letter of its name when it has none.
pub fn show(ui: &Ui, set: &Setter, provider: &str, name: &str, center: Pos2, size: f32) {
    // Another version of an agent has its mark: `opencode-v2`, `opencode-2`.
    let base =
        provider.trim_end_matches(|letter: char| letter.is_ascii_digit()).trim_end_matches("-v").trim_end_matches('-');
    let tile = match base {
        "antigravity" => Some(tile(ui.ctx(), "antigravity", include_bytes!("../marks/antigravity.png"))),
        "boite" => Some(tile(ui.ctx(), "boite", brand::own().mark)),
        _ => None,
    };
    if let Some(tile) = tile {
        let place = Rect::from_center_size(center, Vec2::splat(size));
        ui.painter().image(tile, place, WHOLE, Color32::WHITE);
        return;
    }
    let Some((base, shapes)) = MARKS.iter().find(|(known, _)| *known == base) else {
        let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
        let letter = set.line(letter, Theme::text(Face::Title, size * 0.72, set.theme.foreground), f32::INFINITY);
        ui.painter().galley(center - letter.size() / 2.0, letter, set.theme.foreground);
        return;
    };
    if *base == "pi" {
        ui.painter().rect_filled(Rect::from_center_size(center, Vec2::splat(size)), size * 0.2, Color32::BLACK);
    }
    for (letter, dark, light) in *shapes {
        let [_, red, green, blue] = if set.theme.is_dark() { dark } else { light }.to_be_bytes();
        let shape = set.icon(*letter, size, Color32::from_rgb(red, green, blue));
        ui.painter().galley(center - shape.size() / 2.0, shape, Color32::PLACEHOLDER);
    }
}

/// A mark that is a picture. It is read once, the first time that something shows it.
fn tile(ctx: &Context, name: &str, bytes: &[u8]) -> TextureId {
    let id = Id::unique(("mark", name));
    let known = ctx.data(|data| data.get_temp::<TextureHandle>(id));
    let known = known.unwrap_or_else(|| {
        let picture = pictures::read(bytes, 128).unwrap_or_default();
        let made = ctx.load_texture(name, picture, TextureOptions::LINEAR);
        ctx.data_mut(|data| data.insert_temp(id, made.clone()));
        made
    });
    known.id()
}
