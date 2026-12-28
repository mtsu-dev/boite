//! The fonts of what is written in a picture: those it names, as this computer has them, or those of the window. They
//! are looked for once the first one with words in it is drawn.

use crate::theme::INTER;
use fontique::{
    Blob, Collection, CollectionOptions, FallbackKey, FamilyInfo, FontInfo, FontInfoOverride, FontStyle, FontWeight,
    FontWidth, GenericFamily, Script, SourceCache, SourceCacheOptions,
};
use resvg::usvg::{
    self, Font, FontFamily, FontResolver, FontStretch,
    fontdb::{Database, ID, Source},
};
use skrifa::{FontRef, MetadataProvider};
use std::{
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
    time::Instant,
};
use unicode_script::UnicodeScript;

/// What is written in no font that it says is in this one, as in a browser.
pub const USUAL: &str = "serif";
/// The font of the window.
const OURS: &str = "Inter";

struct Fonts {
    all: Collection,
    read: SourceCache,
}

static FONTS: LazyLock<Mutex<Fonts>> = LazyLock::new(|| {
    let mut all = Collection::new(CollectionOptions { shared: false, system_fonts: true });
    let named = FontInfoOverride { family_name: Some(OURS), ..FontInfoOverride::default() };
    all.register_fonts(Blob::new(Arc::new(INTER)), Some(named));
    Mutex::new(Fonts { all, read: SourceCache::new(SourceCacheOptions { shared: false }) })
});

fn fonts() -> MutexGuard<'static, Fonts> {
    FONTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Finds the fonts of the computer, when there is something to write.
pub fn ready(shapes: &[u8]) {
    if shapes.windows(5).any(|five| five == b"<text") {
        drop(fonts());
    }
}

/// What gives a picture its fonts, until it is given up.
pub fn resolver(until: Instant) -> FontResolver<'static> {
    let goes = move || Instant::now() < until;
    FontResolver {
        select_font: Box::new(move |font, brought| goes().then(|| fonts().named(font, brought)).flatten()),
        select_fallback: Box::new(move |letter, used, brought| {
            goes().then(|| fonts().having(letter, used, brought)).flatten()
        }),
    }
}

impl Fonts {
    /// The first font of those that it names, or the usual one.
    fn named(&mut self, font: &Font, brought: &mut Arc<Database>) -> Option<ID> {
        let look = (width(font.stretch()), style(font.style()), FontWeight::new(f32::from(font.weight())));
        let mut families = Vec::new();
        for family in font.families() {
            match family {
                FontFamily::Serif => families.extend(self.generic(GenericFamily::Serif)),
                FontFamily::SansSerif => families.extend(self.generic(GenericFamily::SansSerif)),
                FontFamily::Cursive => families.extend(self.generic(GenericFamily::Cursive)),
                FontFamily::Fantasy => families.extend(self.generic(GenericFamily::Fantasy)),
                FontFamily::Monospace => families.extend(self.generic(GenericFamily::Monospace)),
                FontFamily::Named(name) => match GenericFamily::parse(name) {
                    Some(generic) => families.extend(self.generic(generic)),
                    None => families.extend(self.all.family_by_name(name)),
                },
            }
        }
        families.extend(self.generic(GenericFamily::Serif));
        families.extend(self.all.family_by_name(OURS));
        families.iter().find_map(|family| self.bring(family, look, brought, |_| true))
    }

    /// A font that has this letter, which none of these has.
    fn having(&mut self, letter: char, used: &[ID], brought: &mut Arc<Database>) -> Option<ID> {
        let weight = used.first().and_then(|first| brought.face(*first)).map_or(400, |face| face.weight.0);
        let look = (FontWidth::NORMAL, FontStyle::Normal, FontWeight::new(f32::from(weight)));
        let script = Script::parse(letter.script().short_name()).ok();
        let script =
            script.map(|script| self.all.fallback_families(FallbackKey::new(script, None)).collect::<Vec<_>>());
        let script = script.into_iter().flatten().filter_map(|id| self.all.family(id));
        let mut families: Vec<_> = script.collect();
        for generic in [GenericFamily::SansSerif, GenericFamily::Emoji, GenericFamily::Math] {
            families.extend(self.generic(generic));
        }
        families.extend(self.all.family_by_name(OURS));
        let has = |face: &FontRef| face.charmap().map(letter).is_some();
        let mut found = families.iter().filter_map(|family| self.bring(family, look, brought, has));
        found.find(|one| !used.contains(one))
    }

    fn generic(&mut self, family: GenericFamily) -> Vec<FamilyInfo> {
        let all: Vec<_> = self.all.generic_families(family).collect();
        all.into_iter().filter_map(|id| self.all.family(id)).collect()
    }

    /// The face of a family that looks the most like this, put with those of the picture when it is as it has to be.
    fn bring(
        &mut self,
        family: &FamilyInfo,
        (width, style, weight): (FontWidth, FontStyle, FontWeight),
        brought: &mut Arc<Database>,
        fits: impl Fn(&FontRef) -> bool,
    ) -> Option<ID> {
        let font: &FontInfo = family.match_font(width, style, weight, false)?;
        let (bytes, index) = (font.load(Some(&mut self.read))?, font.index());
        FontRef::from_index(bytes.data(), index).ok().filter(|face| fits(face))?;
        let start = bytes.data().as_ptr();
        let same = brought.faces().find(|face| {
            face.index == index && matches!(&face.source, Source::Binary(held) if (**held).as_ref().as_ptr() == start)
        });
        if let Some(same) = same {
            return Some(same.id);
        }
        let brought = Arc::make_mut(brought);
        let faces = brought.load_font_source(Source::Binary(bytes.into_raw_parts().0));
        faces.into_iter().find(|id| brought.face(*id).is_some_and(|face| face.index == index))
    }
}

fn style(style: usvg::FontStyle) -> FontStyle {
    match style {
        usvg::FontStyle::Normal => FontStyle::Normal,
        usvg::FontStyle::Italic => FontStyle::Italic,
        usvg::FontStyle::Oblique => FontStyle::Oblique(None),
    }
}

fn width(stretch: FontStretch) -> FontWidth {
    FontWidth::from_ratio(match stretch {
        FontStretch::UltraCondensed => 0.5,
        FontStretch::ExtraCondensed => 0.625,
        FontStretch::Condensed => 0.75,
        FontStretch::SemiCondensed => 0.875,
        FontStretch::Normal => 1.0,
        FontStretch::SemiExpanded => 1.125,
        FontStretch::Expanded => 1.25,
        FontStretch::ExtraExpanded => 1.5,
        FontStretch::UltraExpanded => 2.0,
    })
}
