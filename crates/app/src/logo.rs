//! The marks of the providers, whose shapes are letters of the icon font: `fonts/make.py` draws them in this order.

use crate::{
    desk::brand,
    pictures,
    sheet::Setter,
    theme::{Face, Theme},
};
use egui::{Color32, Context, Id, Pos2, Rect, TextureHandle, TextureId, TextureOptions, Ui, Vec2, pos2};

/// A shape of a mark: its letter, then its colour on dark and on light.
type Shape = (char, u32, u32);

const MARKS: [(&str, &[Shape]); 10] = [
    ("claude", &[('\u{e100}', 0xd97757, 0xd97757)]),
    ("codex", &[('\u{e101}', 0xffffff, 0x000000)]),
    ("opencode", &[('\u{e102}', 0x4b4646, 0xcfcecd), ('\u{e103}', 0xf1ecec, 0x211e1e)]),
    ("pi", &[('\u{e104}', 0xffffff, 0xffffff), ('\u{e105}', 0xffffff, 0xffffff)]),
    ("grok", &[('\u{e106}', 0xf5f5f5, 0x0f0f0f), ('\u{e107}', 0xf5f5f5, 0x0f0f0f)]),
    (
        "mistral",
        &[
            ('\u{e108}', 0xffd700, 0xffd700),
            ('\u{e109}', 0xffaf00, 0xffaf00),
            ('\u{e10a}', 0xff8205, 0xff8205),
            ('\u{e10b}', 0xfa500f, 0xfa500f),
            ('\u{e10c}', 0xe10500, 0xe10500),
        ],
    ),
    ("openrouter", &[('\u{e10d}', 0xffffff, 0x000000)]),
    ("muse", &[('\u{e10e}', 0x0467df, 0x0467df)]),
    ("dsh", &[('\u{e10f}', 0x4d6bfe, 0x4d6bfe)]),
    ("nexus", &[('\u{e110}', 0xffffff, 0x5019c5)]),
];

/// Draws the mark of a provider, or the first letter of its name when it has none.
pub fn show(ui: &Ui, set: &Setter, provider: &str, name: &str, center: Pos2, size: f32) {
    // Another version of an agent has its mark: `opencode-v2`, `opencode-2`.
    let base =
        provider.trim_end_matches(|letter: char| letter.is_ascii_digit()).trim_end_matches("-v").trim_end_matches('-');
    // What a gateway calls the same services.
    let base = match base {
        "vibe" => "mistral",
        "deepseek" => "dsh",
        "meta" => "muse",
        "opencode_go" | "opencode-go" => "opencode",
        "xai" => "grok",
        base => base,
    };
    let tile = match base {
        "antigravity" => Some(tile(ui.ctx(), "antigravity", include_bytes!("../marks/antigravity.png"))),
        "boite" => Some(tile(ui.ctx(), "boite", brand::own().mark)),
        _ => None,
    };
    if let Some(tile) = tile {
        let place = Rect::from_center_size(center, Vec2::splat(size));
        ui.painter().image(tile, place, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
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
