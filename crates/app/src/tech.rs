//! The marks of what a project is made with, for one whose folder has no logo: those of Simple Icons (CC0), that
//! `fonts/make.py` puts in the icon font.

use crate::theme::{Face, Theme};
use api::projects::{Project, ProjectIcon};
use egui::{Align2, Color32, FontId, Rect, Ui};

/// The letter of the first one. The others follow in the order of `MARKS`.
const FIRST: u32 = 0xe200;
/// The name the core gives each, and its colour. One that is black or white by itself has that of the text.
const MARKS: [(&str, Option<u32>); 20] = [
    ("unity", None),
    ("unreal", None),
    ("godot", Some(0x478cbf)),
    ("flutter", Some(0x02569b)),
    ("dart", Some(0x0175c2)),
    ("electron", Some(0x47848f)),
    ("next", None),
    ("nuxt", Some(0x00dc82)),
    ("svelte", Some(0xff3e00)),
    ("angular", None),
    ("react", Some(0x61dafb)),
    ("android", Some(0x3ddc84)),
    ("swift", Some(0xf05138)),
    ("rust", None),
    ("go", Some(0x00add8)),
    ("python", Some(0x3776ab)),
    ("dotnet", Some(0x512bd4)),
    ("java", None),
    ("cpp", Some(0x00599c)),
    ("node", Some(0x5fa04e)),
];

fn mark(name: &str) -> Option<(char, Option<Color32>)> {
    let at = MARKS.iter().position(|(known, _)| *known == name)?;
    let colour = MARKS[at].1.map(|hex| {
        let [_, red, green, blue] = hex.to_be_bytes();
        Color32::from_rgb(red, green, blue)
    });
    Some((char::from_u32(FIRST + at as u32)?, colour))
}

/// Draws the one of a project on its tile. Says whether there is one.
pub fn show(ui: &Ui, theme: &Theme, project: &Project, tile: Rect) -> bool {
    let Some(ProjectIcon::Tech { id }) = &project.icon else { return false };
    let Some((letter, colour)) = mark(id) else { return false };
    let font = FontId::new((tile.width() - 2.0) * 24.0 / 28.0, Face::Icon.into());
    ui.painter().rect_filled(tile, 5, theme.surface_3);
    ui.painter().text(tile.center(), Align2::CENTER_CENTER, letter, font, colour.unwrap_or(theme.foreground));
    true
}

#[cfg(test)]
mod tests {
    use super::{MARKS, mark};

    #[test]
    fn what_a_project_is_made_with_has_its_own_mark() {
        assert_eq!(mark("unity"), Some(('\u{e200}', None)));
        assert_eq!(mark(MARKS[MARKS.len() - 1].0).map(|(letter, _)| letter as usize), Some(0xe200 + MARKS.len() - 1));
        assert_eq!(mark("of a later core"), None);
    }
}
