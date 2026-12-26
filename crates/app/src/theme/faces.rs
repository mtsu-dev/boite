//! The faces a text is set in.

use super::Face;
use egui::{FontData, FontDefinitions, FontFamily, FontTweak, epaint::text::VariationCoords};
use std::{borrow::Cow, sync::Arc};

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

pub fn fonts() -> FontDefinitions {
    const INTER: &[u8] = include_bytes!("../../fonts/Inter-latin.ttf");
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
    add(Face::Medium, &inter, Some(500.0));
    add(Face::Title, &inter, Some(600.0));
    add(Face::Bold, &inter, Some(700.0));
    let geist: [(&str, &[u8]); 3] = [
        ("geist", include_bytes!("../../fonts/GeistMono-latin.ttf")),
        ("geist-ext", include_bytes!("../../fonts/GeistMono-latin-ext.ttf")),
        ("geist-rest", include_bytes!("../../fonts/GeistMono-rest.ttf")),
    ];
    add(Face::Mono, &geist, Some(400.0));
    add(Face::MonoBold, &geist, Some(700.0));
    add(Face::Icon, &[("icon", include_bytes!("../../fonts/Icons.ttf"))], None);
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
    fonts
}
