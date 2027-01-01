//! The pictures of what is being written and their names in it: a name comes with its picture, goes with it, is copied
//! with it, and opens it.

use super::{
    Composer,
    field::{field, is_undoing, put_caret, select, selection, undo_past, undo_to},
};
use crate::{
    app::{Order, Shown},
    drafts::Written,
    files::{self, File},
    numbered,
    sending::Place,
    theme::{RADIUS_SM, Theme},
};
use egui::{
    Context, CursorIcon, Event, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, text_edit::TextEditOutput,
    vec2,
};
use std::{mem, ops::Range};

/// What was copied out of a box, with the pictures that its text names, by their numbers there.
pub(super) struct Clip {
    text: String,
    count: usize,
    pictures: Vec<(usize, File)>,
}

/// Where a letter begins in a text.
fn byte(text: &str, letters: usize) -> usize {
    text.char_indices().nth(letters).map_or(text.len(), |(at, _)| at)
}

fn letters(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

/// The clipboard of some systems ends its lines in two signs.
fn same(one: &str, other: &str) -> bool {
    one.lines().eq(other.lines())
}

impl Composer {
    /// What is selected in this box, or the end of its text when it is not in view.
    pub(crate) fn selected(&mut self, ctx: &Context, shown: Shown) -> Range<usize> {
        let is_here = self.is_here(shown);
        let text = &self.drafts.of(shown).text;
        match selection(ctx).filter(|_| is_here) {
            Some(range) => byte(text, range.start)..byte(text, range.end),
            None => text.len()..text.len(),
        }
    }

    pub(crate) fn is_here(&self, shown: Shown) -> bool {
        self.had.is_some_and(|(had, _)| had == shown)
    }

    pub(crate) fn puts(&mut self, ctx: &Context, shown: Shown, caret: usize) {
        if self.is_here(shown) {
            // It may have been empty: then the caret would go to its end.
            self.had = Some((shown, self.drafts.of(shown).text.is_empty()));
            put_caret(ctx, letters(&self.drafts.of(shown).text, caret));
        }
    }

    /// Writes in a box for the person, who may be elsewhere: this is then selected, and an undo goes back to that text, which
    /// is the one there now or an earlier one.
    pub(crate) fn rewrites(
        &mut self,
        ctx: &Context,
        shown: Shown,
        (text, selected): (String, Range<usize>),
        back: &str,
    ) {
        let (is_here, caret) = (self.is_here(shown), self.selected(ctx, shown).end);
        let written = self.drafts.of(shown);
        let before = mem::replace(&mut written.text, text);
        written.typed(ctx.input(|input| input.time));
        if !is_here {
            return;
        }
        if before == back {
            undo_to(ctx, Some((letters(&before, caret), before)));
        } else {
            undo_past(ctx, before, back);
        }
        let text = &self.drafts.of(shown).text;
        select(ctx, letters(text, selected.start)..letters(text, selected.end));
        self.had = Some((shown, text.is_empty()));
    }

    /// Takes a file out of the box in view, with its name in the text.
    pub fn take_out(&mut self, ctx: &Context, number: u64) {
        let Some((shown, _)) = self.had else { return };
        let caret = self.selected(ctx, shown).end;
        let written = self.drafts.of(shown);
        if written.files.iter().any(|file| file.number == number && file.is_picture) {
            let before = (letters(&written.text, caret), written.text.clone());
            undo_to(ctx, written.remember(&before.1).then_some(before));
        }
        self.drops(ctx, (shown, number));
    }

    /// Takes out one that is not to go, wherever it is by now.
    pub(crate) fn drops(&mut self, ctx: &Context, (_, number): Place) {
        let Some(shown) = self.drafts.home(number) else { return };
        let caret = self.selected(ctx, shown).end;
        if let Some(written) = self.drafts.holding(number) {
            let caret = written.take_out(number, caret.min(written.text.len()));
            self.puts(ctx, shown, caret);
        }
    }

    /// Learns whether a file is a picture, now that it was read.
    pub(crate) fn learns(&mut self, ctx: &Context, (_, number): Place, is_picture: bool) {
        // It may have gone to another box with the rest since it was given.
        let Some(shown) = self.drafts.home(number) else { return };
        let caret = self.selected(ctx, shown).end;
        self.follows(shown, |composer| {
            let written = composer.drafts.of(shown);
            if written.is_other(number, is_picture) {
                let caret = written.knows(number, is_picture, caret.min(written.text.len()));
                composer.puts(ctx, shown, caret);
            }
        });
    }

    /// Has the pictures go with the text that is copied, and come with it where it is pasted.
    pub(super) fn clips(&mut self, ui: &Ui, shown: Shown) {
        if !ui.memory(|memory| memory.has_focus(field())) {
            return;
        }
        let (copies, pastes) = ui.input(|input| {
            let has = |is: fn(&Event) -> bool| input.events.iter().any(is);
            (has(|event| matches!(event, Event::Copy | Event::Cut)), has(|event| matches!(event, Event::Paste(_))))
        });
        let written = self.drafts.of(shown);
        if copies && let Some(range) = selection(ui.ctx()).filter(|range| !range.is_empty()) {
            self.clip = clip(written, byte(&written.text, range.start)..byte(&written.text, range.end));
        }
        let Some(clip) = self.clip.as_ref().filter(|_| pastes) else {
            return;
        };
        ui.input_mut(|input| {
            for event in &mut input.events {
                if let Event::Paste(text) = event
                    && same(text, &clip.text)
                {
                    clip.comes(written, text);
                }
            }
        });
    }

    /// Takes all of a name that was cut into, and its picture. `before` is what the text was, and where the caret was
    /// in it. An undo brings both back.
    pub(super) fn wholes(&mut self, ctx: &Context, shown: Shown, (caret, before): (usize, String)) {
        let written = self.drafts.of(shown);
        if written.text == before {
            return;
        }
        let (count, undoes) = (written.pictures(), is_undoing(ctx));
        if undoes {
            if count > 0 {
                written.remember(&before);
            }
            if written.undo() {
                return ctx.request_discard("the pictures of a text came back");
            }
        }
        let Some(range) = selection(ctx).filter(|_| count > 0) else {
            return;
        };
        let Some(cut) = numbered::cut(&before, &written.text, byte(&written.text, range.end), count) else {
            return;
        };
        if !undoes {
            undo_to(ctx, written.remember(&before).then_some((caret, before)));
        }
        for number in cut.gone {
            let gone = written.picture(number).map(|file| file.number);
            written.files.retain(|file| Some(file.number) != gone);
        }
        put_caret(ctx, letters(&cut.text, cut.caret));
        written.text = cut.text;
        // What was drawn still has a part of the name, and the box is as high as before.
        ctx.request_discard("the name of a picture went");
    }

    /// Lights the name under the pointer and the tile of its picture, which a press opens.
    pub(super) fn points(&mut self, ui: &Ui, theme: &Theme, shown: Shown, drawn: &TextEditOutput) -> Option<Order> {
        let written = self.drafts.of(shown);
        let count = written.pictures();
        let (mut lit, mut order) = (None, None);
        let painter = ui.painter().with_clip_rect(drawn.text_clip_rect);
        for (nth, (number, place)) in numbered::places(&drawn.galley, count).into_iter().enumerate() {
            let place = place.translate(drawn.galley_pos.to_vec2()).expand2(vec2(2.0, -2.0));
            let Some(file) = written.picture(number).map(|file| file.number) else {
                continue;
            };
            let seen: Rect = place.intersect(drawn.text_clip_rect);
            if !seen.is_positive() {
                continue;
            }
            let id = Id::unique(("picture named", nth));
            // The keyboard stays in the text.
            let name = ui.interact(seen, id, Sense::CLICK);
            name.widget_info(|| WidgetInfo::labeled(Role::Link, true, numbered::name(number)));
            if name.hovered() {
                ui.set_cursor_icon(CursorIcon::PointingHand);
                painter.rect(place, RADIUS_SM, theme.accent_soft, Stroke::new(1.0, theme.accent), StrokeKind::Outside);
                lit = Some(file);
            }
            if name.clicked() {
                order = files::look(&written.files, file);
            }
        }
        if self.lit != lit {
            self.lit = lit;
            ui.ctx().request_repaint();
        }
        order
    }
}

fn clip(written: &Written, range: Range<usize>) -> Option<Clip> {
    let (text, count) = (written.text[range].to_string(), written.pictures());
    let mut numbers: Vec<_> = numbered::tokens(&text, count).into_iter().map(|token| token.number).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let pictures = numbers.into_iter().filter_map(|number| Some((number, written.picture(number)?.again()?)));
    let pictures: Vec<_> = pictures.collect();
    (!pictures.is_empty()).then_some(Clip { text, count, pictures })
}

impl Clip {
    /// Brings its pictures where its text is pasted, under the numbers they have there.
    fn comes(&self, written: &mut Written, text: &mut String) {
        let is_there = |(number, file): &(usize, File)| written.picture(*number).is_some_and(|own| own.is_same(file));
        if self.pictures.iter().all(is_there) {
            return;
        }
        let mut to = Vec::new();
        for (number, file) in &self.pictures {
            let own = (1..=written.pictures()).find(|own| written.picture(*own).is_some_and(|own| own.is_same(file)));
            if own.is_none() {
                written.files.extend(file.again());
                written.joined = true;
            }
            to.push((*number, own.unwrap_or(written.pictures())));
        }
        *text =
            numbered::again(text, self.count, |number| to.iter().find(|(old, _)| *old == number).map(|(_, now)| *now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{ThreadId, composer::Named, messages::Kind};

    fn boxes() -> [Shown; 2] {
        [(); 2].map(|()| Shown::Thread(ThreadId::new()))
    }

    #[test]
    fn what_was_copied_stays_on_the_machine_that_has_its_picture() {
        let ([shown, _], [mut here, mut there]) = (boxes(), [(); 2].map(|()| Composer::default()));
        let (asset_id, mime_type) = ("one".into(), "image/png".into());
        let written = here.drafts.of(shown);
        written.files.push(File::known(Named { asset_id, kind: Kind::Image, mime_type, name: None }));
        written.text = "[Image 1]".into();
        here.clip = clip(written, 0..9);
        assert!(here.clip.is_some());
        // The window goes to the other machine, and back.
        here.trade(&mut there);
        assert!(here.clip.is_none(), "the core in front does not know that picture");
        here.trade(&mut there);
        assert!(here.clip.is_some());
    }

    #[test]
    fn a_picture_that_is_there_already_under_another_number_does_not_come_twice() {
        let [from, to] = boxes();
        let mut composer = Composer::default();
        let known = |asset: &str| {
            let (asset_id, mime_type) = (asset.into(), "image/png".into());
            File::known(Named { asset_id, kind: Kind::Image, mime_type, name: None })
        };
        let written = composer.drafts.of(from);
        (written.text, written.files) = ("[Image 1]".into(), vec![known("one")]);
        let clip = clip(written, 0..9).unwrap();
        let written = composer.drafts.of(to);
        written.files = vec![known("two"), known("one")];
        let mut text = clip.text.clone();
        clip.comes(written, &mut text);
        assert_eq!((&*text, written.pictures()), ("[Image 2]", 2));
    }

    #[test]
    fn a_file_that_went_to_another_box_is_named_there() {
        let (ctx, mut composer, [here, there]) = (Context::default(), Composer::default(), boxes());
        composer.drafts.of(here).text = "abcd".into();
        composer.had = Some((here, false));
        put_caret(&ctx, 1);
        let file = File::coming("photo".into(), false);
        let number = file.number;
        let written = composer.drafts.of(there);
        (written.text, written.files) = ("é".into(), vec![file]);
        composer.learns(&ctx, (here, number), true);
        assert_eq!(composer.drafts.of(there).text, "é [Image 1] ");
        assert_eq!((&*composer.drafts.of(here).text, selection(&ctx)), ("abcd", Some(1..1)));
    }
}
