//! How Boite looks. The values are those of `packages/ui/src/styles/tokens.css`, under the same names.

mod faces;
mod grain;
pub mod icon;
mod letters;
mod lift;
pub mod mix;
mod own;
pub mod palettes;

use egui::{
    Color32, Context, FontId, Id, Stroke, TextFormat,
    epaint::{self, text::VariationCoords},
};
pub use faces::{FORMULAS, Face, INTER, OURS, OURS_CODE};
pub use grain::Ground;
pub use letters::figures;
pub use lift::raised;
pub use own::{Family, Fonts, Own, SYSTEM};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::LazyLock,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Theme {
    pub dark: bool,
    /// Over the fade and the grain of `theme/grain.rs`.
    pub grain: bool,
    /// Over what the system puts behind the window: `desk/material.rs`.
    pub glass: bool,
    /// Another number for each choice of fonts, whose text is not as wide.
    letters: u32,
    pub background: Color32,
    pub frame: Color32,
    pub frame_edge: Color32,
    pub surface_2: Color32,
    pub surface_3: Color32,
    pub border: Color32,
    pub edge: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub foreground: Color32,
    pub muted: Color32,
    pub subtle: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_edge: Color32,
    pub accent_ink: Color32,
    /// The accent as an ink, which light paper wants darker.
    pub accent_text: Color32,
    pub live: Color32,
    pub live_soft: Color32,
    pub success: Color32,
    /// Of a limit that comes near its end. `live` is for what waits on the person.
    pub low: Color32,
    pub danger: Color32,
    pub suggestion: Color32,
    pub selection: Color32,
    pub card: Color32,
    /// Under the code of a text, and its ink.
    pub code: Color32,
    pub code_ink: Color32,
    pub composer_focus: Color32,
    pub shadow: Color32,
    /// Around a switch that is off.
    pub switch_rim: Color32,
    pub wave_think: Color32,
    pub wave_read: Color32,
    pub wave_edit: Color32,
    pub rest_edit: Color32,
    /// The number of a pull request that is open, and of one that was closed without a merge.
    pub pull_open: Color32,
    pub pull_closed: Color32,
    /// Under what the person says.
    pub said: Color32,
    /// Under the lines a change took away, and those it brought.
    pub gone: Color32,
    pub come: Color32,
}

/// A colour of `tokens.css` that lets the ground through.
const fn veil(red: u8, green: u8, blue: u8, alpha: u8) -> Color32 {
    const fn part(value: u8, alpha: u8) -> u8 {
        ((value as u16 * alpha as u16 + 127) / 255) as u8
    }
    Color32::from_rgba_premultiplied(part(red, alpha), part(green, alpha), part(blue, alpha), alpha)
}

/// The accents a person can choose from: blue, violet, rose, orange, amber, green and teal.
pub const HUES: [f32; 7] = [260.0, 295.0, 355.0, 50.0, 85.0, 145.0, 190.0];
/// Violet: the one the palettes are written with.
pub const ACCENT: usize = 1;

/// The two palettes with each accent.
static ACCENTED: LazyLock<Vec<(Theme, Theme)>> = LazyLock::new(|| {
    let one = |(place, hue)| if place == ACCENT { (DARK, LIGHT) } else { (tinted(true, hue), tinted(false, hue)) };
    HUES.into_iter().enumerate().map(one).collect()
});

/// The palette of the night or of the day with an accent of this hue.
fn tinted(dark: bool, hue: f32) -> Theme {
    let (theme, text) = if dark { (&DARK, (0.755, 0.141)) } else { (&LIGHT, (0.529, 0.171)) };
    let accent = oklch(0.755, 0.141, hue);
    let [red, green, blue, _] = accent.to_array();
    let accent_text = oklch(text.0, text.1, hue);
    let (accent_soft, accent_edge) = (veil(red, green, blue, 46), veil(red, green, blue, 89));
    Theme { accent, accent_soft, accent_edge, accent_text, ..*theme }
}

/// The accent that looks the most like this hue, by its place among them.
pub fn nearest(hue: f32) -> usize {
    let far = |at: &usize| {
        let far = (HUES[*at] - hue).abs();
        far.min(360.0 - far)
    };
    (0..HUES.len()).min_by(|one, other| far(one).total_cmp(&far(other))).unwrap_or_default()
}

/// A colour by its lightness, its strength and its hue, as the style sheets write them.
fn oklch(light: f32, strong: f32, hue: f32) -> Color32 {
    oklab(light, strong * hue.to_radians().cos(), strong * hue.to_radians().sin())
}

fn oklab(light: f32, a: f32, b: f32) -> Color32 {
    let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    Color32::from(egui::Rgba::from_rgb(
        (4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s).clamp(0.0, 1.0),
        (-1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s).clamp(0.0, 1.0),
        (-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s).clamp(0.0, 1.0),
    ))
}

static DARK: Theme = Theme {
    dark: true,
    grain: false,
    glass: false,
    letters: 0,
    background: Color32::from_rgb(17, 17, 20),
    frame: Color32::from_rgb(3, 3, 6),
    frame_edge: veil(255, 255, 255, 23),
    surface_2: Color32::from_rgb(33, 33, 36),
    surface_3: Color32::from_rgb(37, 37, 40),
    border: veil(255, 255, 255, 23),
    edge: veil(255, 255, 255, 33),
    hover: veil(255, 255, 255, 11),
    active: veil(255, 255, 255, 19),
    foreground: Color32::WHITE,
    muted: Color32::from_rgb(246, 246, 247),
    subtle: Color32::from_rgb(237, 237, 239),
    faint: Color32::from_rgb(74, 74, 80),
    accent: Color32::from_rgb(182, 156, 255),
    accent_soft: veil(183, 155, 255, 46),
    accent_edge: veil(183, 155, 255, 89),
    accent_ink: Color32::from_rgb(21, 17, 31),
    accent_text: Color32::from_rgb(182, 156, 255),
    live: Color32::from_rgb(245, 184, 74),
    live_soft: veil(247, 181, 74, 31),
    success: Color32::from_rgb(76, 195, 138),
    low: Color32::from_rgb(247, 209, 84),
    danger: Color32::from_rgb(242, 85, 90),
    suggestion: Color32::from_rgb(146, 146, 148),
    selection: veil(227, 227, 233, 46),
    card: Color32::from_rgb(25, 25, 28),
    code: Color32::from_rgb(33, 33, 36),
    code_ink: Color32::WHITE,
    composer_focus: veil(255, 255, 255, 51),
    shadow: Color32::from_black_alpha(128),
    switch_rim: Color32::from_gray(154),
    wave_think: Color32::from_rgb(117, 118, 120),
    wave_read: Color32::from_rgb(137, 137, 139),
    wave_edit: Color32::from_rgb(182, 156, 255),
    rest_edit: Color32::from_rgb(154, 133, 215),
    pull_open: Color32::from_rgb(246, 204, 135),
    pull_closed: Color32::from_rgb(251, 155, 152),
    said: Color32::from_rgb(45, 41, 59),
    gone: Color32::from_rgb(53, 44, 46),
    come: Color32::from_rgb(45, 51, 50),
};

static LIGHT: Theme = Theme {
    dark: false,
    grain: false,
    glass: false,
    letters: 0,
    background: Color32::from_rgb(243, 243, 246),
    frame: Color32::from_rgb(223, 223, 229),
    frame_edge: veil(0, 0, 0, 36),
    surface_2: Color32::WHITE,
    surface_3: Color32::from_rgb(233, 233, 238),
    border: veil(0, 0, 0, 24),
    edge: veil(0, 0, 0, 48),
    hover: veil(0, 0, 0, 10),
    active: veil(0, 0, 0, 18),
    foreground: Color32::from_rgb(11, 11, 14),
    muted: Color32::from_rgb(20, 20, 23),
    subtle: Color32::from_rgb(26, 26, 31),
    faint: Color32::from_rgb(180, 180, 187),
    accent: Color32::from_rgb(182, 156, 255),
    accent_soft: veil(183, 155, 255, 46),
    accent_edge: veil(183, 155, 255, 89),
    accent_ink: Color32::from_rgb(21, 17, 31),
    accent_text: Color32::from_rgb(117, 80, 194),
    live: Color32::from_rgb(185, 120, 6),
    live_soft: veil(181, 123, 8, 31),
    success: Color32::from_rgb(22, 163, 74),
    low: Color32::from_rgb(160, 116, 0),
    danger: Color32::from_rgb(220, 38, 38),
    suggestion: Color32::from_rgb(108, 108, 111),
    selection: veil(28, 28, 35, 36),
    card: Color32::from_rgb(250, 250, 251),
    code: Color32::WHITE,
    code_ink: Color32::from_rgb(11, 11, 14),
    composer_focus: veil(0, 0, 0, 61),
    shadow: Color32::from_black_alpha(36),
    switch_rim: Color32::from_gray(95),
    wave_think: Color32::from_rgb(113, 113, 116),
    wave_read: Color32::from_rgb(104, 104, 107),
    wave_edit: Color32::from_rgb(114, 103, 164),
    rest_edit: Color32::from_rgb(103, 93, 149),
    pull_open: Color32::from_rgb(131, 88, 30),
    pull_closed: Color32::from_rgb(134, 41, 37),
    said: Color32::from_rgb(231, 226, 248),
    gone: Color32::from_rgb(246, 236, 235),
    come: Color32::from_rgb(236, 243, 237),
};

/// What a robot can wear: nine lively colours, then nine soft ones. They are the same on both grounds.
pub const ROBOTS: [Color32; 18] = [
    hex(0xfb_c5_3a),
    hex(0xfa_9d_45),
    hex(0xf5_6d_5f),
    hex(0xf9_8b_bd),
    hex(0xa9_79_e6),
    hex(0x50_9e_f0),
    hex(0x3c_c5_b2),
    hex(0x7c_c9_5c),
    hex(0x7f_88_9b),
    hex(0xff_8a_7a),
    hex(0xff_b3_5c),
    hex(0xff_d4_4d),
    hex(0x6f_d6_a0),
    hex(0x6c_bc_ff),
    hex(0x8f_9b_ff),
    hex(0xc2_94_ff),
    hex(0xff_92_c2),
    hex(0x8e_98_ab),
];

/// What the parts of a robot are drawn with.
pub mod robot {
    use super::{Color32, hex};

    pub const INK: Color32 = hex(0x1d_1f_24);
    pub const SHINE: Color32 = Color32::WHITE;
    pub const FACE: Color32 = hex(0xff_f6_e9);
    pub const SCREEN: Color32 = hex(0x1f_25_33);
    pub const LED: Color32 = hex(0x8f_f5_d0);
    pub const BLUSH: Color32 = hex(0xff_7a_9a);
    pub const LEAF: Color32 = hex(0x59_c9_7b);
    pub const HALO: Color32 = hex(0xff_d4_47);
    pub const BULB: Color32 = hex(0xff_6b_6b);
    pub const BANDAGE: Color32 = hex(0xf6_d6_b4);
    pub const BANDAGE_PAD: Color32 = hex(0xe7_b9_8f);
}

const fn hex(colour: u32) -> Color32 {
    let [_, red, green, blue] = colour.to_be_bytes();
    Color32::from_rgb(red, green, blue)
}

pub const TEXT_META: f32 = 13.5;
pub const TEXT_BODY: f32 = 14.0;
/// Between two letters of any size: the pages have it from the size of their body, and what is in there inherits it.
pub const SPACING: f32 = TEXT_BODY * -0.006;
pub const TEXT_TITLE: f32 = 16.0;
pub const TEXT_READING: f32 = 16.0;
pub const LEADING_READING: f32 = 26.4;

pub const RADIUS_SM: u8 = 6;
pub const RADIUS_MD: u8 = 8;
pub const RADIUS_LG: u8 = 12;
pub const RADIUS_BUBBLE: u8 = 18;

/// The room of a card and of the box where a person writes, the same for all that stands in them.
pub mod pad {
    /// From the edge to what they hold.
    pub const IN: f32 = 18.0;
    /// The middle of the sign that begins a row.
    pub const SIGN: f32 = IN + 8.0;
    /// Where the words after that sign begin.
    pub const WORDS: f32 = IN + 26.0;
    /// Between a card and the one below it, or the box.
    pub const APART: f32 = 10.0;
}

pub const TITLEBAR: f32 = 46.0;
/// Under the button that closes the window, as on Windows, and its sign.
pub const CAPTION_CLOSE: Color32 = Color32::from_rgb(196, 43, 28);
pub const CAPTION_INK: Color32 = Color32::WHITE;
pub const SIDEBAR: f32 = 312.0;
/// The list of the settings, in its place.
pub const NAV: f32 = 264.0;
pub const FRAME_GAP: f32 = 8.0;
pub const COLUMN: f32 = 820.0;
pub const CONTROL_HEAD: f32 = 32.0;

/// What a person chose to see.
#[derive(Clone, Copy)]
pub struct Worn {
    pub dark: Theme,
    pub light: Theme,
    pub column: f32,
    pub hides_bars: bool,
}

/// How much of a bar shows while the pointer is far from it, when it does not hide.
const BAR: f32 = 0.5;

impl Theme {
    /// The colours of a chart, by the place of what is measured: the processors, the graphics card, the memory of the
    /// agents and the disks. They are the same with any accent.
    pub const fn series(&self, nth: usize) -> Color32 {
        const DARK: [Color32; 4] = [hex(0xd9_5926), hex(0x39_87e5), hex(0x19_9e70), hex(0x90_85e9)];
        const LIGHT: [Color32; 4] = [hex(0xeb_6834), hex(0x2a_78d6), hex(0x18_a070), hex(0x4a_3aa7)];
        if self.dark { DARK[nth] } else { LIGHT[nth] }
    }

    /// The one the person or the system asks for.
    pub fn of(ctx: &Context) -> Self {
        let dark = ctx.theme() == egui::Theme::Dark;
        let worn = ctx.data(|data| data.get_temp::<Worn>(Id::unique("worn")));
        let theme = worn.map_or_else(|| *Self::plain(dark, ACCENT), |worn| if dark { worn.dark } else { worn.light });
        Self { letters: own::number(ctx), ..theme }
    }

    /// Chooses the two that are worn, one by day and one by night, and how wide a conversation is.
    pub fn wear(ctx: &Context, worn: Worn) {
        ctx.data_mut(|data| data.insert_temp(Id::unique("worn"), worn));
        for (theme, look) in [(egui::Theme::Dark, &worn.dark), (egui::Theme::Light, &worn.light)] {
            ctx.style_mut_of(theme, |style| {
                look.visuals(&mut style.visuals);
                style.spacing.scroll.dormant_handle_opacity = if worn.hides_bars { 0.0 } else { BAR };
            });
        }
    }

    /// How wide a conversation is at most.
    pub fn column(ctx: &Context) -> f32 {
        ctx.data(|data| data.get_temp::<Worn>(Id::unique("worn"))).map_or(COLUMN, |worn| worn.column)
    }

    /// Another number for each: what is laid out with one is laid out again with the next.
    pub fn number(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }

    /// The inks of a code: a word of the language, a value, a remark.
    pub fn syntax(&self) -> [Color32; 3] {
        let (share, value) = if self.dark { (0.2, oklch(0.8, 0.1, 225.0)) } else { (0.45, oklch(0.5, 0.13, 240.0)) };
        [mix::blend(mix::number(self.accent), mix::number(self.foreground), share), value, self.subtle]
    }

    pub const fn is_dark(&self) -> bool {
        self.dark
    }

    /// The few colours egui itself draws with.
    fn visuals(&self, visuals: &mut egui::Visuals) {
        visuals.selection.bg_fill = self.selection;
        visuals.selection.stroke = Self::hairline(self.foreground);
        visuals.text_cursor.stroke = Self::hairline(self.accent_text);
        visuals.weak_text_color = Some(self.suggestion);
        // What a frame begins from, and what shows for a moment where the window grew.
        visuals.panel_fill = if self.glass { Color32::TRANSPARENT } else { self.frame };
        visuals.window_fill = self.overlay();
        visuals.window_stroke = Self::hairline(self.over_edge());
        visuals.window_shadow = self.shadow();
        visuals.popup_shadow = self.low_shadow();
        // White letters as heavy as a browser draws them: egui thickens them. On Windows only the icons are left to it,
        // which a browser draws as they are.
        if self.dark {
            use epaint::FontColorTransferFunction::{Gamma, Off};
            visuals.text_options.color_transfer_function = if cfg!(windows) { Off } else { Gamma(0.8) };
        }
    }

    /// Text as the interface sets it: its lines are 1.5 times its size.
    pub fn text(face: Face, size: f32, color: Color32) -> TextFormat {
        TextFormat {
            font_id: FontId::new(size, face.into()),
            color,
            line_height: Some(size * 1.5),
            extra_letter_spacing: SPACING,
            coords: match face {
                // The optical size, which a browser sets by itself.
                Face::Text | Face::Medium | Face::Title | Face::Bold => {
                    VariationCoords::new([(b"opsz", size.clamp(14.0, 32.0))])
                }
                Face::Mono | Face::MonoBold | Face::Terminal | Face::TerminalBold | Face::Icon => {
                    VariationCoords::default()
                }
            },
            ..TextFormat::default()
        }
    }

    /// Under the one that is chosen among a few side by side: a step over them, and white on a light page.
    pub fn lit(&self) -> Color32 {
        if self.dark { self.surface_3.lerp_to_gamma(self.foreground, 0.09) } else { self.surface_2 }
    }

    pub fn hairline(color: Color32) -> Stroke {
        Stroke::new(1.0, color)
    }

    /// Installs the faces, and how egui itself draws.
    pub fn install(ctx: &Context) {
        letters::install();
        ctx.set_fonts(faces::fonts(&Own::default()));
        for (theme, look) in [(egui::Theme::Dark, &DARK), (egui::Theme::Light, &LIGHT)] {
            ctx.style_mut_of(theme, |style| {
                look.visuals(&mut style.visuals);
                style.visuals.text_cursor.blink = false;
                style.visuals.window_corner_radius = RADIUS_LG.into();
                style.visuals.menu_corner_radius = RADIUS_LG.into();
                // What can be selected goes through `lit`: egui would begin a second selection beside it.
                style.interaction.selectable_labels = false;
                style.spacing.menu_margin = 5.into();
                style.interaction.tooltip_delay = 0.38;
                if crate::over::is_touched() {
                    // A finger that comes down beside a button of 30 points means it.
                    style.interaction.interact_radius = 8.0;
                }
                style.animation_time = crate::motion::SLIDE;
                // A stripe of 6 points, 2 off the edge, as wide at rest as under the pointer.
                let bar = &mut style.spacing.scroll;
                (bar.bar_width, bar.floating_width, bar.bar_outer_margin) = (6.0, 6.0, 2.0);
                bar.handle_min_length = 32.0;
                style.spacing.item_spacing = egui::Vec2::ZERO;
            });
        }
        // The wheel asks the system whether anything moves, and stills the styles above.
        ctx.add_plugin(crate::markdown::Copied);
        ctx.add_plugin(crate::pan::Pan::default());
        ctx.add_plugin(crate::wheel::Wheel::default());
        ctx.add_plugin(crate::motion::Overs::default());
        ctx.add_plugin(crate::lit::Lit::default());
    }
}
