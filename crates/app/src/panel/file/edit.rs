//! What a person changes in a file, how it is saved, and how the file is taken elsewhere.

use super::{
    super::{Asks, Wish},
    File, LINE, Origin, saving,
    typed::{Closing, Edit, Shared},
};
use crate::{
    app::{Order, View},
    dialogs::{self, Place},
    folders,
    panel::files::split,
    sheet::{Look, Setter},
    texts::{CANCEL, Text},
    theme::{Face, Theme},
    tint,
};
use api::{
    Problem,
    files::{Content, FileContent},
};
use egui::{
    Color32, Context, Event, Id, Key, Modifiers, Rect, Role, ScrollArea, Sense, Shape, TextBuffer, TextEdit,
    TextWrapMode, Ui, WidgetInfo, pos2, vec2,
};
use std::{fs, io, path::Path};

/// Also the name of the wish that `keys` sends.
pub const SAVE: &str = "save";
pub const TAKE: &str = "take";
const MINE: &str = "mine";
const THEIRS: &str = "theirs";
const DROP: &str = "drop";
const STAY: &str = "stay";

pub const UNSAVED: Text = Text("Unsaved changes", "Modifications non enregistrées");
pub const TAKEN: Text = Text("Download this file", "Télécharger ce fichier");
const CONTENTS: Text = Text("File contents", "Contenu du fichier");
pub const REFUSED: Text = Text("This file could not be saved. {}", "Ce fichier n'a pas pu être enregistré. {}");
const MEANWHILE: Text = Text(
    "This file changed on the disk since you opened it. Nothing was saved.",
    "Ce fichier a changé sur le disque depuis son ouverture. Rien n'a été enregistré.",
);
const KEEP_MINE: Text = Text("Save mine", "Enregistrer le mien");
const TAKE_THEIRS: Text = Text("Take the new one", "Prendre le nouveau");
const CLOSE: Text = Text("Close {} without saving?", "Fermer {} sans enregistrer ?");
const LOST: Text =
    Text("What was typed since the last save is lost.", "Le texte saisi depuis le dernier enregistrement sera perdu.");
const CLOSE_IT: Text = Text("Close without saving", "Fermer sans enregistrer");

/// Where the field of the file in view is said, for its keys.
fn field() -> Id {
    Id::unique("the field of a file")
}

/// Whether the keyboard is in the text of a file.
pub fn is_in_file(ctx: &Context) -> bool {
    let field = ctx.data(|data| data.get_temp::<Id>(field()));
    field.is_some_and(|field| ctx.memory(|memory| memory.has_focus(field)))
}

/// Whether its key was pressed in the field of a file. The window has another use for that key elsewhere.
pub fn saves(ui: &Ui) -> bool {
    is_in_file(ui.ctx()) && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::S))
}

/// All of the text of a file as it is in it, which is the only one that can be saved.
pub fn whole(file: &Result<FileContent, Problem>) -> Option<Result<String, Problem>> {
    match file {
        Ok(FileContent { content: Content::Text { text, truncated: false, lossy: false, .. }, .. }) => {
            Some(Ok(text.clone()))
        }
        Ok(_) => None,
        Err(problem) => Some(Err(problem.clone())),
    }
}

/// What there is to say of a file that is no longer a text to change here.
pub fn unlike() -> Problem {
    Problem { code: 0, message: String::new(), data: None }
}

impl File {
    pub(super) fn does(&mut self, what: &str, asks: &Asks) {
        self.problem = None;
        match (what, self.edit.clone()) {
            (TAKE, edit) => self.take(asks, edit),
            (SAVE, Some(edit)) => saving::save(asks.link, asks.thread, &self.path, &edit),
            (MINE, Some(edit)) => saving::write(asks.link, asks.thread, &self.path, &edit),
            (THEIRS, Some(edit)) => {
                let mut edit = edit.lock();
                if let Some(Ok(theirs)) = edit.theirs.take() {
                    edit.choose(theirs);
                }
            }
            (DROP, Some(edit)) => {
                let mut edit = edit.lock();
                let disk = edit.disk.clone();
                edit.choose(disk);
            }
            (STAY, Some(edit)) => edit.lock().closing = Closing::No,
            _ => {}
        }
        self.prose = None;
    }

    /// Has the person say where, in the window their system has for it.
    fn take(&self, asks: &Asks, edit: Option<Shared>) {
        // It is made here, since some systems only show one from the thread of the window.
        let place = dialogs::place(split(&self.path).0.into());
        // The file itself is the truest copy of it, for as long as nothing was typed here.
        // A text of another machine is whole here already.
        let is_told = |edit: &Edit| edit.is_dirty() || asks.store.afar;
        let typed = edit.and_then(|edit| Some(edit.lock()).filter(|edit| is_told(edit)).map(|edit| edit.written()));
        let from = self.origin(asks);
        asks.later::<Self, _, _>(
            move || async move { copied(typed, from, place.await?).await.err() },
            |pane, problem, _| pane.problem = problem.map(|problem| (REFUSED, problem.to_string())),
        );
    }

    /// The text to change, with the numbers of its lines.
    pub(super) fn editor(&mut self, ui: &mut Ui, view: &View, edit: &mut Edit) -> bool {
        let (set, theme) = (view.set, view.set.theme);
        let mut format = Theme::text(Face::Mono, crate::diff::CODE, theme.foreground);
        format.line_height = Some(LINE);
        let count = edit.text.matches('\n').count() + 1;
        let digits = count.to_string().len();
        let gutter = 24.0 + 8.0 * digits as f32;
        let id = ui.scope_id().with("text");
        ui.data_mut(|data| data.insert_temp(field(), id));
        if ui.memory(|memory| memory.has_focus(id)) {
            let tab = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Tab));
            if tab {
                ui.input_mut(|input| input.events.push(Event::Text("  ".into())));
            }
        }
        let room = ui.available_size();
        let language = tint::language(&self.path, None);
        let (colours, mut laid) = (set.number(), self.laid.take());
        let mut layouter = |ui: &Ui, text: &dyn TextBuffer, _: f32| {
            // To put its colours together takes longer than the rest of the frame, for a file that nobody types in.
            let same = laid.as_ref().filter(|(of, galley)| *of == colours && galley.text() == text.as_str());
            if let Some((_, galley)) = same {
                return galley.clone();
            }
            let (job, done) = tint::job(ui.ctx(), text.as_str(), language, &format, f32::INFINITY);
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            laid = done.then(|| (colours, galley.clone()));
            galley
        };
        let mut area = ScrollArea::both().auto_shrink(false);
        area = match self.aimed(room.y) {
            Some(top) => area.vertical_scroll_offset(top),
            None => area,
        };
        let band = ui.painter().add(Shape::Noop);
        let shown = area.show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(gutter);
                ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                TextEdit::multiline(&mut edit.text)
                    .id(id)
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .margin(vec2(0.0, 0.0))
                    .desired_width(room.x - gutter)
                    .min_size(vec2(0.0, room.y))
                    .layouter(&mut layouter)
                    .show(ui)
            })
            .inner
        });
        self.laid = laid;
        crate::over::says(id, &edit.text);
        let (field, top) = (shown.inner.response.response, shown.inner.galley_pos.y);
        ui.ctx().accesskit_node_builder(id, |node| node.set_label(set.words.say(CONTENTS)));
        let seen = shown.inner_rect;
        let first = ((seen.top() - top) / LINE).max(0.0) as usize;
        let painter = ui.painter().with_clip_rect(seen);
        for number in first..count.min(first + (seen.height() / LINE) as usize + 2) {
            let lit = self.lit.is_some_and(|(line, _)| line == number + 1);
            let ink = if lit { theme.foreground } else { theme.faint };
            let sign = Theme::text(Face::Mono, crate::diff::CODE, ink);
            let sign = set.line((number + 1).to_string(), sign, f32::INFINITY);
            let at = pos2(field.rect.left() - 14.0 - sign.size().x, top + number as f32 * LINE);
            painter.galley(at + vec2(0.0, (LINE - sign.size().y) / 2.0), sign, ink);
            if lit {
                let place = Rect::from_x_y_ranges(seen.x_range(), at.y..=at.y + LINE).intersect(seen);
                ui.painter().set(band, Shape::rect_filled(place, 0, theme.selection));
            }
        }
        let changed = field.changed();
        if changed {
            edit.typed(ui.input(|input| input.time));
        }
        changed
    }

    /// What the person has to know before going on with this file, and what they choose then.
    pub(super) fn notices(&self, ui: &mut Ui, set: &Setter, edit: Option<&mut Edit>, orders: &mut Vec<Order>) {
        let (theme, words) = (set.theme, set.words);
        if let Some((what, why)) = &self.problem {
            strip(ui, set, &words.fill(*what, why), theme.danger, &[]);
        }
        let Some(edit) = edit else { return };
        if let Some(why) = &edit.refused {
            strip(ui, set, &words.fill(REFUSED, why), theme.danger, &[]);
        }
        let flip = |key: &str| Order::Panel(Wish::Flip(key.into()));
        if let Some(theirs) = &edit.theirs {
            let why = theirs.as_ref().err().filter(|why| !why.is_empty());
            let said = [Some(words.say(MEANWHILE)), why.map(String::as_str)].into_iter().flatten().collect::<Vec<_>>();
            let ways = [(KEEP_MINE, MINE), (TAKE_THEIRS, THEIRS)];
            let chosen = strip(ui, set, &said.join(" "), theme.live, if theirs.is_ok() { &ways } else { &ways[..1] });
            orders.extend(chosen.map(flip));
        }
        if edit.closing != Closing::No {
            let asked = format!("{} {}", words.fill(CLOSE, split(&self.path).0), words.say(LOST));
            match strip(ui, set, &asked, theme.live, &[(CLOSE_IT, DROP), (CANCEL, STAY)]) {
                Some(DROP) => orders.extend([flip(DROP), Order::Panel(Wish::Shut)]),
                chosen => orders.extend(chosen.map(flip)),
            }
            if std::mem::replace(&mut edit.closing, Closing::Asked) == Closing::Wished {
                ui.memory_mut(|memory| memory.request_focus(folders::end_id(words.say(CANCEL))));
            }
        }
    }
}

fn strip(ui: &mut Ui, set: &Setter, text: &str, ink: Color32, ways: &[(Text, &'static str)]) -> Option<&'static str> {
    let room = ui.available_width() - 32.0;
    let said = set.text(text, Theme::text(Face::Text, crate::theme::TEXT_META, ink), room);
    let names: Vec<_> = ways.iter().map(|(name, _)| set.words.say(*name)).collect();
    let (places, tall) = folders::ends(set, &names, room);
    let under = if ways.is_empty() { 0.0 } else { tall + 10.0 };
    let place = ui.allocate_response(vec2(room + 32.0, said.size().y + under + 20.0), Sense::hover());
    place.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let place = place.rect;
    ui.painter().galley(place.min + vec2(16.0, 10.0), said, ink);
    let mut chosen = None;
    let end = place.right_bottom() - vec2(16.0, 10.0);
    for ((name, at), (_, does)) in names.into_iter().zip(places).zip(ways) {
        chosen = folders::end(ui, set, end + at, name, Look::Outline).1.then_some(*does).or(chosen);
    }
    chosen
}

/// The text as it is typed, or the file itself.
async fn copied(typed: Option<String>, from: Option<Origin>, to: Place) -> io::Result<()> {
    let bytes = match (typed, from) {
        (Some(typed), _) => typed.into_bytes(),
        #[cfg(not(afar))]
        (None, Some(Origin::Disk(from))) => return copy(&from, to.path()),
        (None, from) => from.ok_or(io::ErrorKind::NotFound)?.read().await?,
    };
    to.write(&bytes).await
}

#[cfg(not(afar))]
#[expect(clippy::disallowed_methods, reason = "both are written the same way, and nobody reads them")]
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    // A copy begins by emptying the place it goes to.
    if to.exists() && from.canonicalize()? == to.canonicalize()? {
        return Ok(());
    }
    fs::copy(from, to).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_has_the_bytes_of_the_file_and_never_empties_it() {
        let folder = std::env::temp_dir().join(format!("boite-copy-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("from.txt"), folder.join("to.txt"));
        let bytes = b"\xef\xbb\xbfcaf\xe9\r\n";
        fs::write(&from, bytes).unwrap();
        copy(&from, &to).unwrap();
        copy(&from, &folder.join(".").join("from.txt")).unwrap();
        let read = [fs::read(&from).unwrap(), fs::read(&to).unwrap()];
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(read, [bytes, bytes]);
    }
}
