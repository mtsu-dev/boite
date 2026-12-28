//! The fonts to choose from: those that come with this window, what the computer has, and the one that a person chose in
//! the place of ours.

use super::faces::{self, Face};
use egui::{
    Context, FontData, FontFamily, Id,
    epaint::text::{FontInsert, FontProvider, VariationCoords},
};
use fontique::{
    Blob, Collection, CollectionOptions, FamilyInfo, FontInfo, FontInfoOverride, FontStyle, FontWeight, FontWidth,
    GenericFamily,
};
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, pen::NullPen},
    raw::TableProvider,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

/// What the person chose for the text, then for the code, or none for ours.
pub type Names = [Option<String>; 2];

/// Each weight of ours that one of the computer goes before.
const TEXT: &[(Face, f32)] = &[(Face::Text, 400.0), (Face::Medium, 500.0), (Face::Title, 600.0), (Face::Bold, 700.0)];
const CODE: &[(Face, f32)] = &[(Face::Mono, 400.0), (Face::MonoBold, 700.0)];

/// What a person chose who wants the text, or the code, in what the system itself is written in.
pub const SYSTEM: [&str; 2] = ["system", "system-code"];

enum Pick {
    Named(&'static str),
    /// What a Mac alone has no name for: others give any font of theirs.
    Mac(GenericFamily),
    Any(GenericFamily),
}

use Pick::{Any, Mac, Named};

/// The first of them that the computer has: `--face-system`, `--face-mono-system` and `--font-terminal` of the pages.
const TEXTS: &[Pick] = &[
    Named("Segoe UI Variable Text"),
    Mac(GenericFamily::SystemUi),
    Named("Segoe UI"),
    Named("Adwaita Sans"),
    Named("Cantarell"),
    Named("Ubuntu"),
    Named("Noto Sans"),
    Named("Roboto"),
    Named("DejaVu Sans"),
    Named("Liberation Sans"),
    Named("Arial"),
    Any(GenericFamily::SansSerif),
];
const CODES: &[Pick] = &[
    Named("Cascadia Mono"),
    Mac(GenericFamily::UiMonospace),
    Named("SFMono-Regular"),
    Named("Consolas"),
    Any(GenericFamily::Monospace),
];
const TERMINALS: &[Pick] = &[
    Named("Cascadia Mono"),
    Named("Consolas"),
    Named("SF Mono"),
    Named("Menlo"),
    Mac(GenericFamily::UiMonospace),
    Any(GenericFamily::Monospace),
];

fn first(fonts: &mut Collection, picks: &[Pick]) -> Option<FamilyInfo> {
    picks.iter().find_map(|pick| {
        let kind = match pick {
            Named(name) => return fonts.family_by_name(name),
            Mac(kind) => cfg!(target_os = "macos").then_some(*kind)?,
            Any(kind) => *kind,
        };
        let id = fonts.generic_families(kind).next()?;
        fonts.family(id)
    })
}

fn family(fonts: &mut Collection, name: &str) -> Option<FamilyInfo> {
    match SYSTEM.iter().position(|one| *one == name) {
        Some(0) => first(fonts, TEXTS),
        Some(_) => first(fonts, CODES),
        None => fonts.family_by_name(name),
    }
}

/// How heavy a face of a font is. The pages know those that they bring from 100 to 400 and from 600 on, and what Windows
/// is written in has no weight between either: what asks for 500 is given 400.
fn heavy(name: &str, face: Face, weight: f32) -> f32 {
    let has_none = brought(name).is_some() || (cfg!(windows) && name == SYSTEM[0]);
    if face == Face::Medium && has_none { 400.0 } else { weight }
}

/// A font that comes with this window, whatever the computer has.
struct Brought {
    name: &'static str,
    face: &'static [u8],
    /// The letters that fewer languages use.
    rest: &'static [u8],
}

macro_rules! brought {
    ($name:literal, $file:literal) => {
        Brought {
            name: $name,
            face: include_bytes!(concat!("../../fonts/", $file, "-latin.ttf")),
            rest: include_bytes!(concat!("../../fonts/", $file, "-latin-ext.ttf")),
        }
    };
}

static BROUGHT: [Brought; 4] = [
    brought!("Atkinson Hyperlegible Next", "AtkinsonHyperlegibleNext"),
    brought!("IBM Plex Sans", "IBMPlexSans"),
    brought!("JetBrains Mono", "JetBrainsMono"),
    brought!("Source Sans 3", "SourceSans3"),
];

fn brought(name: &str) -> Option<&'static Brought> {
    BROUGHT.iter().find(|one| one.name == name)
}

/// The faces of what the person chose.
#[derive(Default)]
pub struct Own {
    names: Names,
    /// Empty for ours, and for one that is not there or cannot be read.
    faces: [Vec<(Face, FontData)>; 2],
}

impl Own {
    pub fn faces(&self) -> impl Iterator<Item = &(Face, FontData)> {
        self.faces.iter().flatten()
    }
}

/// Fonts that go together under one name, which this window can draw with.
pub struct Family {
    pub name: String,
    /// All its letters are as wide.
    pub is_fixed: bool,
    face: FontData,
}

impl Family {
    /// What sets its own name in it.
    pub fn face(&self) -> FontFamily {
        FontFamily::Name(own(&self.name).into())
    }
}

const OWN: &str = "own ";

/// The families that a page asked for, by the age of what else it knows.
type Listed = Option<(u64, Arc<[Family]>)>;

#[derive(Clone, Default)]
pub struct Fonts {
    /// Where they are looked for in the place of where the system has them.
    pub folder: Option<PathBuf>,
    listed: Arc<Mutex<Listed>>,
    asked: Names,
    /// That what was chosen for the text, then for the code, is not there or cannot be read.
    pub lacks: [bool; 2],
    /// Those of a terminal, once there was one: the regular ones, then the bold ones.
    terminal: Arc<OnceLock<[Vec<FontInsert>; 2]>>,
}

impl Fonts {
    /// What the computer has, once it was read for a page of this age.
    pub fn listed(&self, age: u64) -> Option<Arc<[Family]>> {
        let listed = self.listed.lock().unwrap_or_else(PoisonError::into_inner);
        listed.as_ref().filter(|(of, _)| *of == age).map(|(_, all)| all.clone())
    }

    /// Reads all that the computer has, which takes a while.
    pub fn read(&self, age: u64) {
        let mut fonts = self.collection();
        let mut names: Vec<_> = fonts.family_names().chain(SYSTEM).map(ToString::to_string).collect();
        // The system hides its own behind a dot, and writes from top to bottom with those of an at sign.
        names.retain(|name| !name.starts_with(['.', '@']));
        // Those that every computer can show come first, then what the system is written in.
        names.sort_by_cached_key(|name| {
            (brought(name).is_none(), !SYSTEM.contains(&name.as_str()), name.to_lowercase())
        });
        names.dedup();
        let all = names.into_iter().filter_map(|name| {
            let family = family(&mut fonts, &name)?;
            let face =
                load(family.match_font(FontWidth::NORMAL, FontStyle::Normal, FontWeight::NORMAL, false)?, 400.0)?;
            Some(Family { is_fixed: is_fixed(&face)?, name, face })
        });
        let all = all.collect();
        *self.listed.lock().unwrap_or_else(PoisonError::into_inner) = Some((age, all));
    }

    /// Whether these are to be looked for: they are not the ones in use.
    pub fn wants(&mut self, names: &Names) -> bool {
        let is_new = self.asked != *names;
        self.asked.clone_from(names);
        is_new
    }

    /// Finds what the person chose, which takes a while too.
    pub fn find(&self, names: Names) -> Own {
        if names == Names::default() {
            return Own::default();
        }
        let mut fonts = self.collection();
        let mut faces = |name: &Option<String>, weights: &[(Face, f32)]| {
            let name = name.as_deref().unwrap_or_default();
            let weights: Vec<_> = weights.iter().map(|(face, weight)| (*face, heavy(name, *face, *weight))).collect();
            let family = family(&mut fonts, name);
            let all = weights.iter().map(|(face, weight)| Some((*face, drawn(family.as_ref()?, *weight)?)));
            let mut all = all.collect::<Option<Vec<_>>>().unwrap_or_default();
            if let Some(own) = brought(name) {
                let rest = weights.iter().map(|(face, weight)| (*face, at(FontData::from_static(own.rest), *weight)));
                // The last goes before the others.
                all.splice(0..0, rest);
            }
            all
        };
        let faces = [faces(&names[0], TEXT), faces(&names[1], CODE)];
        Own { names, faces }
    }

    /// Has the window written with them, unless the person chose others since.
    pub fn wear(&mut self, ctx: &Context, own: &Own) {
        if own.names == self.asked {
            self.lacks = [0, 1].map(|which| own.names[which].is_some() && own.faces[which].is_empty());
            ctx.set_fonts(faces::fonts(own));
            ctx.data_mut(|data| *data.get_temp_mut_or_default::<u32>(worn()) += 1);
        }
    }

    /// What a terminal is set in: a font of the system for that, then ours, which has the letters that it lacks.
    fn terminal(&self, is_bold: bool) -> Vec<FontInsert> {
        let both = self.terminal.get_or_init(|| {
            let family = first(&mut self.collection(), TERMINALS);
            [("terminal", Face::Mono, 400.0), ("terminal-bold", Face::MonoBold, 700.0)].map(|(name, ours, weight)| {
                let font = family.as_ref().and_then(|family| drawn(family, weight));
                let font = font.map(|font| FontInsert::new(name, font, Vec::new()));
                font.into_iter().chain(faces::ours(ours)).collect()
            })
        });
        both[usize::from(is_bold)].clone()
    }

    fn collection(&self) -> Collection {
        let mut fonts = Collection::new(CollectionOptions { shared: false, system_fonts: self.folder.is_none() });
        fonts.load_fonts_from_paths(&self.folder);
        for one in &BROUGHT {
            let named = FontInfoOverride { family_name: Some(one.name), ..FontInfoOverride::default() };
            fonts.register_fonts(Blob::new(Arc::new(one.face)), Some(named));
        }
        fonts
    }
}

/// Gives the face of a name only once that name is drawn.
impl FontProvider for Fonts {
    fn fonts_for_family(&self, family: &FontFamily) -> Vec<FontInsert> {
        if let Some(is_bold) = [Face::Terminal, Face::TerminalBold].iter().position(|face| *family == (*face).into()) {
            return self.terminal(is_bold == 1);
        }
        let FontFamily::Name(name) = family else { return Vec::new() };
        let Some(name) = name.strip_prefix(OWN) else { return Vec::new() };
        let listed = self.listed.lock().unwrap_or_else(PoisonError::into_inner);
        let family = listed.iter().flat_map(|(_, all)| all.iter()).find(|family| family.name == name);
        family.map(|family| FontInsert::new(&own(name), family.face.clone(), Vec::new())).into_iter().collect()
    }
}

fn own(name: &str) -> String {
    format!("{OWN}{name}")
}

fn worn() -> Id {
    Id::unique("letters")
}

/// Another number each time the faces change: what was laid out with the ones before is laid out again.
pub fn number(ctx: &Context) -> u32 {
    ctx.data(|data| data.get_temp(worn())).unwrap_or_default()
}

/// The face of a family at a weight, unless it cannot be drawn with.
fn drawn(family: &FamilyInfo, weight: f32) -> Option<FontData> {
    let font = family.match_font(FontWidth::NORMAL, FontStyle::Normal, FontWeight::new(weight), false)?;
    load(font, weight).filter(|font| is_fixed(font).is_some())
}

fn load(font: &FontInfo, weight: f32) -> Option<FontData> {
    let face = FontData::from_blob(font.load(None)?.into_raw_parts().0, font.index());
    Some(if font.has_weight_axis() { at(face, weight) } else { face })
}

fn at(mut face: FontData, weight: f32) -> FontData {
    face.tweak.coords = VariationCoords::new([(b"wght", weight)]);
    face
}

/// Whether all the letters of a font are as wide, or nothing when it cannot be drawn with, or has none of ours.
fn is_fixed(face: &FontData) -> Option<bool> {
    let font = FontRef::from_index(face.bytes(), face.index).ok()?;
    // Half a file still has its first letters.
    if font.table_directory().table_records().iter().any(|table| font.table_data(table.tag()).is_none()) {
        return None;
    }
    font.head().ok()?;
    font.hhea().ok()?;
    font.maxp().ok()?;
    let (letters, outlines) = (font.charmap(), font.outline_glyphs());
    let widths = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let wide = "iaMW0".chars().map(|letter| {
        let glyph = letters.map(letter)?;
        let look = DrawSettings::unhinted(Size::new(16.0), LocationRef::default());
        outlines.get(glyph)?.draw(look, &mut NullPen).ok()?;
        widths.advance_width(glyph)
    });
    let wide = wide.collect::<Option<Vec<_>>>()?;
    Some(wide.iter().all(|one| (one - wide[0]).abs() < 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer that has our font for code under these names.
    fn computer(names: &[&str]) -> Collection {
        let mut fonts = Collection::new(CollectionOptions { shared: false, system_fonts: false });
        for name in names {
            let named = FontInfoOverride { family_name: Some(name), ..FontInfoOverride::default() };
            fonts.register_fonts(Blob::new(Arc::new(BROUGHT[2].face)), Some(named));
        }
        fonts
    }

    #[test]
    fn what_the_system_is_written_in_is_the_first_of_the_pages_that_it_has() {
        let mut fonts = computer(&["Arial", "Consolas", "Segoe UI", "Menlo", "Cascadia Mono"]);
        let mut name = |picks| first(&mut fonts, picks).map(|family| family.name().to_string());
        let found = [TEXTS, CODES, TERMINALS].map(|picks| name(picks).unwrap());
        assert_eq!(found, ["Segoe UI", "Cascadia Mono", "Cascadia Mono"]);
        let mut old = computer(&["Consolas", "Arial"]);
        assert_eq!(family(&mut old, "system").unwrap().name(), "Arial");
        assert_eq!(family(&mut old, "system-code").unwrap().name(), "Consolas");
        assert!(family(&mut computer(&["Bikes"]), "system").is_none());
    }

    #[test]
    fn a_font_of_the_pages_has_no_weight_between_the_text_and_a_title() {
        let own =
            Fonts { folder: Some("nowhere".into()), ..Fonts::default() }.find([Some("IBM Plex Sans".into()), None]);
        let mut weights = Vec::new();
        for (face, font) in own.faces() {
            let weight = font.tweak.coords.as_ref()[0].1;
            weights.push((matches!(face, Face::Medium), weight));
        }
        let of = |is_medium| weights.iter().filter(move |one| one.0 == is_medium).map(|one| one.1).collect::<Vec<_>>();
        assert_eq!(of(true), [400.0, 400.0]);
        assert_eq!(of(false), [400.0, 600.0, 700.0, 400.0, 600.0, 700.0]);
        assert_eq!(heavy("Another", Face::Medium, 500.0), 500.0, "one of the computer may have it");
    }

    #[test]
    fn a_terminal_is_set_in_ours_where_the_system_has_none() {
        let fonts = Fonts { folder: Some("nowhere".into()), ..Fonts::default() };
        for face in [Face::Terminal, Face::TerminalBold] {
            let names: Vec<_> = fonts.fonts_for_family(&face.into()).into_iter().map(|font| font.name).collect();
            assert!(names[0].starts_with("geist-") && names.last().unwrap() == "symbols", "{names:?}");
        }
    }
}
