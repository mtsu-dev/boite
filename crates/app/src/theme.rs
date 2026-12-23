//! How Boite looks. The values are those of `packages/ui/src/styles/tokens.css`, under the same names.

use egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Id, Stroke, TextFormat, epaint::Shadow,
    epaint::text::VariationCoords,
};
use std::sync::{Arc, LazyLock};

#[derive(Clone)]
pub struct Theme {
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
    pub danger: Color32,
    pub suggestion: Color32,
    pub selection: Color32,
    pub card: Color32,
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
const HUES: [f32; 7] = [260.0, 295.0, 355.0, 50.0, 85.0, 145.0, 190.0];
/// Violet: the one the palettes are written with.
pub const ACCENT: usize = 1;

/// The two palettes with each accent.
static ACCENTED: LazyLock<Vec<(Theme, Theme)>> = LazyLock::new(|| {
    let with = |theme: &Theme, hue: f32, text: (f32, f32)| {
        let accent = oklch(0.755, 0.141, hue);
        let [red, green, blue, _] = accent.to_array();
        let accent_text = oklch(text.0, text.1, hue);
        let (accent_soft, accent_edge) = (veil(red, green, blue, 46), veil(red, green, blue, 89));
        Theme { accent, accent_soft, accent_edge, accent_text, ..theme.clone() }
    };
    let one = |(place, hue)| match place {
        ACCENT => (DARK.clone(), LIGHT.clone()),
        _ => (with(&DARK, hue, (0.755, 0.141)), with(&LIGHT, hue, (0.529, 0.171))),
    };
    HUES.into_iter().enumerate().map(one).collect()
});

/// A colour by its lightness, its strength and its hue, as the style sheets write them.
fn oklch(light: f32, strong: f32, hue: f32) -> Color32 {
    let (a, b) = (strong * hue.to_radians().cos(), strong * hue.to_radians().sin());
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
    danger: Color32::from_rgb(242, 85, 90),
    suggestion: Color32::from_rgb(146, 146, 148),
    selection: veil(227, 227, 233, 46),
    card: Color32::from_rgb(25, 25, 28),
    composer_focus: veil(255, 255, 255, 51),
    shadow: Color32::from_black_alpha(100),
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
    danger: Color32::from_rgb(220, 38, 38),
    suggestion: Color32::from_rgb(108, 108, 111),
    selection: veil(28, 28, 35, 36),
    card: Color32::from_rgb(250, 250, 251),
    composer_focus: veil(0, 0, 0, 61),
    shadow: Color32::from_black_alpha(26),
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
pub const TEXT_TITLE: f32 = 16.0;
pub const TEXT_READING: f32 = 16.0;
pub const LEADING_READING: f32 = 26.4;

pub const RADIUS_SM: u8 = 6;
pub const RADIUS_MD: u8 = 8;
pub const RADIUS_LG: u8 = 12;
pub const RADIUS_BUBBLE: u8 = 18;

pub const TITLEBAR: f32 = 46.0;
pub const SIDEBAR: f32 = 312.0;
pub const FRAME_GAP: f32 = 8.0;
pub const COLUMN: f32 = 820.0;
pub const CONTROL_HEAD: f32 = 32.0;

/// A weight of Inter, the fixed width face, or the icons.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Text,
    /// Between the text and a title: what a control is set to.
    Medium,
    Title,
    Bold,
    Mono,
    MonoBold,
    Icon,
}

impl From<Face> for FontFamily {
    fn from(face: Face) -> Self {
        match face {
            Face::Text => Self::Proportional,
            Face::Medium => Self::Name("medium".into()),
            Face::Title => Self::Name("title".into()),
            Face::Bold => Self::Name("bold".into()),
            Face::Mono => Self::Monospace,
            Face::MonoBold => Self::Name("mono-bold".into()),
            Face::Icon => Self::Name("icon".into()),
        }
    }
}

/// Lucide's icons, as letters of the font that `fonts/make.py` draws in this order.
pub mod icon {
    pub const ARROW_LEFT: char = '\u{e000}';
    pub const ARROW_RIGHT: char = '\u{e001}';
    pub const PLUS: char = '\u{e002}';
    pub const PANEL_CLOSE: char = '\u{e003}';
    pub const PANEL_OPEN: char = '\u{e004}';
    pub const CHEVRON_RIGHT: char = '\u{e005}';
    pub const CHEVRON_DOWN: char = '\u{e006}';
    pub const CHEVRON_UP: char = '\u{e007}';
    pub const COPY: char = '\u{e008}';
    pub const CHECK: char = '\u{e009}';
    pub const AGAIN: char = '\u{e00a}';
    pub const ARROW_UP: char = '\u{e00b}';
    pub const ARROW_DOWN: char = '\u{e00c}';
    pub const SQUARE: char = '\u{e00d}';
    pub const TERMINAL: char = '\u{e00e}';
    pub const BRAIN: char = '\u{e00f}';
    pub const HAND: char = '\u{e010}';
    pub const ZAP: char = '\u{e011}';
    pub const ALERT: char = '\u{e012}';
    pub const CLOSE: char = '\u{e013}';
    pub const FILTER: char = '\u{e014}';
    pub const SEARCH: char = '\u{e015}';
    pub const FOLDER_PLUS: char = '\u{e016}';
    pub const FOLDER: char = '\u{e017}';
    pub const PULL_OPEN: char = '\u{e018}';
    pub const PULL_MERGED: char = '\u{e019}';
    pub const PULL_CLOSED: char = '\u{e01a}';
    pub const PULL_FAILING: char = '\u{e01b}';
    pub const CLOCK: char = '\u{e01c}';
    pub const PENCIL: char = '\u{e01d}';
    pub const BRANCH: char = '\u{e01e}';
    pub const FORK: char = '\u{e01f}';
    pub const ARCHIVE: char = '\u{e020}';
    pub const PIN: char = '\u{e021}';
    pub const MOON: char = '\u{e022}';
    pub const MORE: char = '\u{e023}';
    pub const SPARKLES: char = '\u{e024}';
    pub const TRASH: char = '\u{e025}';
    pub const BOT: char = '\u{e026}';
    pub const CHECKS: char = '\u{e027}';
    pub const PAPERCLIP: char = '\u{e028}';
    pub const STAR: char = '\u{e029}';
    pub const REFRESH: char = '\u{e02a}';
    pub const AT: char = '\u{e02b}';
    pub const SLASH: char = '\u{e02c}';
    pub const FOLDER_UP: char = '\u{e02d}';
    pub const INBOX: char = '\u{e02f}';
    pub const FILE_TEXT: char = '\u{e030}';
    pub const LOCK_OPEN: char = '\u{e031}';
    pub const PLAY: char = '\u{e032}';
    pub const FILE_PEN: char = '\u{e033}';
    pub const LIST_CHECKS: char = '\u{e034}';
    pub const BAN: char = '\u{e035}';
    pub const SHRINK: char = '\u{e036}';
    pub const STAR_FILLED: char = '\u{e037}';
    pub const ZAP_FILLED: char = '\u{e038}';
    pub const TEAM: char = '\u{e039}';
    pub const FILE: char = '\u{e03a}';
    pub const GLOBE: char = '\u{e03b}';
    pub const WRENCH: char = '\u{e03c}';
    pub const WARNING: char = '\u{e03d}';
    pub const ALLOWED: char = '\u{e03e}';
    pub const DENIED: char = '\u{e03f}';
    pub const DIFF: char = '\u{e040}';
    pub const FLASK: char = '\u{e041}';
    pub const IMAGE: char = '\u{e042}';
    pub const GAUGE: char = '\u{e043}';
    pub const GEAR: char = '\u{e044}';
    pub const HOUSE: char = '\u{e045}';
    pub const SLIDERS: char = '\u{e046}';
    pub const PALETTE: char = '\u{e047}';
    pub const KEYBOARD: char = '\u{e048}';
    pub const KEY: char = '\u{e049}';
    pub const PLUG: char = '\u{e04a}';
    pub const CHART: char = '\u{e04b}';
    pub const MONITOR: char = '\u{e04c}';
    pub const STETHOSCOPE: char = '\u{e04d}';
    pub const CPU: char = '\u{e04e}';
    pub const DOWNLOAD: char = '\u{e04f}';
    pub const ASKS: char = '\u{e050}';
    pub const CIRCLE_CHECK: char = '\u{e051}';
    pub const INFO: char = '\u{e052}';
    pub const OUT: char = '\u{e053}';
    pub const SIDE_OPEN: char = '\u{e054}';
    pub const SIDE_CLOSE: char = '\u{e055}';
    pub const LARGER: char = '\u{e056}';
    pub const TREE: char = '\u{e057}';
    pub const COMPARE: char = '\u{e058}';
    pub const LETTER: char = '\u{e059}';
    pub const COUNCIL: char = '\u{e05a}';
    pub const CREW: char = '\u{e05b}';
    pub const CIRCLE: char = '\u{e05c}';
    pub const CIRCLE_DASHED: char = '\u{e05d}';
    pub const HISTORY: char = '\u{e05e}';
    pub const COLUMNS: char = '\u{e05f}';
    pub const ROWS: char = '\u{e060}';
    pub const MOVE: char = '\u{e061}';
    pub const ALARM: char = '\u{e062}';
}

impl Theme {
    /// The one the person or the system asks for.
    pub fn of(ctx: &Context) -> &'static Self {
        let accent = ctx.data(|data| data.get_temp::<usize>(Id::unique("accent"))).unwrap_or(ACCENT);
        let (dark, light) = &ACCENTED[accent.min(HUES.len() - 1)];
        match ctx.theme() {
            egui::Theme::Dark => dark,
            egui::Theme::Light => light,
        }
    }

    /// Chooses the accent, by its place among the hues.
    pub fn wear(ctx: &Context, accent: usize) {
        ctx.data_mut(|data| data.insert_temp(Id::unique("accent"), accent));
    }

    pub fn is_dark(&self) -> bool {
        self.background == DARK.background
    }

    /// Text as the interface sets it: its lines are 1.5 times its size.
    pub fn text(face: Face, size: f32, color: Color32) -> TextFormat {
        TextFormat {
            font_id: FontId::new(size, face.into()),
            color,
            line_height: Some(size * 1.5),
            extra_letter_spacing: size * -0.006,
            coords: match face {
                // The optical size, which a browser sets by itself.
                Face::Text | Face::Medium | Face::Title | Face::Bold => {
                    VariationCoords::new([(b"opsz", size.clamp(14.0, 32.0))])
                }
                Face::Mono | Face::MonoBold | Face::Icon => VariationCoords::default(),
            },
            ..TextFormat::default()
        }
    }

    pub fn shadow(&self) -> Shadow {
        Shadow { offset: [0, 6], blur: 14, spread: 0, color: self.shadow }
    }

    pub fn hairline(color: Color32) -> Stroke {
        Stroke::new(1.0, color)
    }

    /// Installs the faces, and the few colours egui itself draws with.
    pub fn install(ctx: &Context) {
        ctx.set_fonts(fonts());
        for (theme, look) in [(egui::Theme::Dark, &DARK), (egui::Theme::Light, &LIGHT)] {
            ctx.style_mut_of(theme, |style| {
                style.visuals.selection.bg_fill = look.selection;
                style.visuals.selection.stroke = Self::hairline(look.foreground);
                style.visuals.text_cursor.stroke = Self::hairline(look.foreground);
                style.visuals.text_cursor.blink = false;
                style.visuals.weak_text_color = Some(look.suggestion);
                style.visuals.window_fill = look.surface_2;
                style.visuals.window_stroke = Self::hairline(look.edge);
                style.visuals.window_corner_radius = RADIUS_LG.into();
                style.visuals.menu_corner_radius = RADIUS_LG.into();
                style.visuals.popup_shadow = look.shadow();
                style.interaction.multi_widget_text_select = true;
                style.spacing.menu_margin = 5.into();
                style.interaction.tooltip_delay = 0.38;
                style.spacing.item_spacing = egui::Vec2::ZERO;
            });
        }
    }
}

fn fonts() -> FontDefinitions {
    const INTER: &[u8] = include_bytes!("../fonts/Inter-latin.ttf");
    const INTER_REST: &[u8] = include_bytes!("../fonts/Inter-latin-ext.ttf");
    let mut fonts = FontDefinitions::empty();
    let mut add = |family: Face, faces: &[(&'static str, &'static [u8])], weight: Option<f32>| {
        let names = faces.iter().map(|(name, bytes)| {
            let name = weight.map_or_else(|| (*name).to_string(), |weight| format!("{name}-{weight}"));
            let coords = VariationCoords::new(weight.map(|weight| (b"wght", weight)));
            let face = FontData::from_static(bytes).tweak(FontTweak { coords, ..FontTweak::default() });
            fonts.font_data.insert(name.clone(), Arc::new(face));
            name
        });
        let names = names.collect();
        fonts.families.insert(family.into(), names);
    };
    let inter = [("inter", INTER), ("inter-ext", INTER_REST)];
    add(Face::Text, &inter, Some(400.0));
    add(Face::Medium, &inter, Some(500.0));
    add(Face::Title, &inter, Some(600.0));
    add(Face::Bold, &inter, Some(700.0));
    let geist: [(&str, &[u8]); 3] = [
        ("geist", include_bytes!("../fonts/GeistMono-latin.ttf")),
        ("geist-ext", include_bytes!("../fonts/GeistMono-latin-ext.ttf")),
        ("geist-rest", include_bytes!("../fonts/GeistMono-rest.ttf")),
    ];
    add(Face::Mono, &geist, Some(400.0));
    add(Face::MonoBold, &geist, Some(700.0));
    add(Face::Icon, &[("icon", include_bytes!("../fonts/Icons.ttf"))], None);
    let symbols = FontData::from_static(include_bytes!("../fonts/NotoSansSymbols2-pictographs.ttf"));
    fonts.font_data.insert("symbols".into(), Arc::new(symbols));
    for family in [Face::Text, Face::Medium, Face::Title, Face::Bold, Face::Mono, Face::MonoBold] {
        fonts.families.entry(family.into()).or_default().push("symbols".into());
    }
    fonts
}
