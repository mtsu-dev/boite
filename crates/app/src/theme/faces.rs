//! The faces a text is set in.

use super::own::Own;
use egui::{
    FontData, FontDefinitions, FontFamily, FontTweak,
    epaint::text::{FontInsert, VariationCoords},
};
use std::{borrow::Cow, sync::Arc};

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
    /// Of a terminal: a font of the system, whatever the person chose for the code.
    Terminal,
    TerminalBold,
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
            Face::Terminal => Self::Name("terminal".into()),
            Face::TerminalBold => Self::Name("terminal-bold".into()),
            Face::Icon => Self::Name("icon".into()),
        }
    }
}

/// Our own regular faces, whatever the person chose.
pub const OURS: &str = "ours";
pub const OURS_CODE: &str = "ours-code";

/// Those of the formulas.
pub const FORMULAS: [&str; 19] = [
    "KaTeX_AMS-Regular",
    "KaTeX_Caligraphic-Regular",
    "KaTeX_Fraktur-Bold",
    "KaTeX_Fraktur-Regular",
    "KaTeX_Main-Bold",
    "KaTeX_Main-BoldItalic",
    "KaTeX_Main-Italic",
    "KaTeX_Main-Regular",
    "KaTeX_Math-BoldItalic",
    "KaTeX_Math-Italic",
    "KaTeX_SansSerif-Bold",
    "KaTeX_SansSerif-Italic",
    "KaTeX_SansSerif-Regular",
    "KaTeX_Script-Regular",
    "KaTeX_Size1-Regular",
    "KaTeX_Size2-Regular",
    "KaTeX_Size3-Regular",
    "KaTeX_Size4-Regular",
    "KaTeX_Typewriter-Regular",
];

/// The name that the icons are installed under.
pub const ICONS: &str = "icon";

pub static INTER: &[u8] = include_bytes!("../../fonts/Inter-latin.ttf");

/// All of them. A font of the computer goes before ours, which has the letters that it lacks.
pub fn fonts(own: &Own) -> FontDefinitions {
    const INTER_REST: &[u8] = include_bytes!("../../fonts/Inter-latin-ext.ttf");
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
    // The pages ask for 500 and are given their regular face, which goes up to 400.
    add(Face::Medium, &inter, Some(400.0));
    add(Face::Title, &inter, Some(600.0));
    add(Face::Bold, &inter, Some(700.0));
    let geist: [(&str, &[u8]); 3] = [
        ("geist", include_bytes!("../../fonts/GeistMono-latin.ttf")),
        ("geist-ext", include_bytes!("../../fonts/GeistMono-latin-ext.ttf")),
        ("geist-rest", include_bytes!("../../fonts/GeistMono-rest.ttf")),
    ];
    add(Face::Mono, &geist, Some(400.0));
    add(Face::MonoBold, &geist, Some(700.0));
    add(Face::Icon, &[(ICONS, include_bytes!("../../fonts/Icons.ttf"))], None);
    for name in FORMULAS {
        if let Some(Cow::Borrowed(bytes)) = ratex_katex_fonts::ttf_bytes(&format!("{name}.ttf")) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
            fonts.families.insert(FontFamily::Name(name.into()), vec![name.into()]);
        }
    }
    let symbols = FontData::from_static(include_bytes!("../../fonts/NotoSansSymbols2-pictographs.ttf"));
    fonts.font_data.insert("symbols".into(), Arc::new(symbols));
    for family in [Face::Text, Face::Medium, Face::Title, Face::Bold, Face::Mono, Face::MonoBold] {
        fonts.families.entry(family.into()).or_default().push("symbols".into());
    }
    for (name, family) in [(OURS, Face::Text), (OURS_CODE, Face::Mono)] {
        let ours = fonts.families.get(&family.into()).cloned().unwrap_or_default();
        fonts.families.insert(FontFamily::Name(name.into()), ours);
    }
    for (nth, (family, face)) in own.faces().enumerate() {
        let name = format!("chosen-{nth}");
        fonts.font_data.insert(name.clone(), Arc::new(face.clone()));
        fonts.families.entry((*family).into()).or_default().insert(0, name);
    }
    fonts
}

/// Those that a face of ours is made of, in the order they are asked.
pub fn ours(face: Face) -> Vec<FontInsert> {
    let mut all = fonts(&Own::default());
    let names = all.families.remove(&face.into()).unwrap_or_default();
    let fonts = names.into_iter().filter_map(|name| {
        let font = all.font_data.remove(&name)?;
        Some(FontInsert::new(&name, Arc::unwrap_or_clone(font), Vec::new()))
    });
    fonts.collect()
}
