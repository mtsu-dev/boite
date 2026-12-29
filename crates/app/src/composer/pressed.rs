//! Enter, while a file of the box is on its way to the core: what was there goes once it can, also when the person is
//! elsewhere by then, unless anything of it changed since.

use super::{Composer, cold::Cold};
use crate::{
    app::{Shown, View},
    drafts::Written,
    store::{Request, Store, Which},
};
use api::composer::Queued;

pub(super) struct Pressed {
    shown: Shown,
    /// What the agent asked for then: it is an answer to that.
    asked: Option<Which>,
    text: String,
    files: Vec<u64>,
    /// It is a prompt like any other, which goes from wherever the person is.
    is_plain: bool,
}

impl Pressed {
    fn holds(&self, written: &Written) -> bool {
        self.text == written.text && written.files.iter().map(|file| file.number).eq(self.files.iter().copied())
    }
}

impl Composer {
    /// Whether what is in view goes now, by `entered` or by one before that can only count now.
    pub(super) fn presses(&mut self, view: &View, asked: Option<&Request>, entered: bool) -> bool {
        let shown = view.shown;
        let before = self.pressed.iter().position(|pressed| pressed.shown == shown);
        let before = before.map(|at| self.pressed.swap_remove(at));
        let written = self.drafts.of(shown);
        let which = asked.map(Request::which);
        let entered = entered || before.is_some_and(|before| before.asked == which && before.holds(written));
        // A machine that is away is given its files later.
        let can_wait = !view.store.connected && !shown.is_private() && written.can_wait();
        let waits =
            written.is_coming() && !can_wait || asked.and_then(Request::question).is_some() && !written.is_kept();
        if !entered || !waits || written.is_empty() || written.is_going() {
            return entered;
        }
        self.waits(view.store, shown, which);
        false
    }

    /// Has what is in a box go once its files are with the core. Whether it does so wherever the person is by then.
    fn waits(&mut self, store: &Store, shown: Shown, asked: Option<Which>) -> bool {
        let written = self.drafts.of(shown);
        let is_plain = asked.is_none()
            && written.instead.is_none()
            && !written.text.trim_start().starts_with('/')
            && Cold::of(store, shown, written).is_none();
        let files = written.files.iter().map(|file| file.number).collect();
        self.pressed.push(Pressed { shown, asked, text: written.text.clone(), files, is_plain });
        is_plain
    }

    /// The same as Enter while a file is on its way, for a person who goes on elsewhere: whether they may leave it.
    pub fn sends_later(&mut self, store: &Store, shown: Shown) -> Option<bool> {
        let written = self.drafts.of(shown);
        if !written.is_coming() || written.is_empty() || written.is_going() {
            return None;
        }
        self.pressed.retain(|pressed| pressed.shown != shown);
        Some(self.waits(store, shown, None))
    }

    /// Whether what is in the box of this one goes by itself.
    pub(super) fn is_pressed(&self, shown: Shown) -> bool {
        self.pressed.iter().any(|pressed| pressed.shown == shown)
    }

    /// Whether something of a box begins a conversation as soon as it can.
    pub fn begins(&self) -> bool {
        self.pressed.iter().any(|pressed| pressed.shown.thread().is_none())
    }

    /// The box took something else in the place of what was there: what was to go still is.
    pub(super) fn follows(&mut self, shown: Shown, change: impl FnOnce(&mut Self)) {
        let written = self.drafts.of(shown);
        let at = self.pressed.iter().position(|pressed| pressed.shown == shown && pressed.holds(written));
        change(self);
        if let Some(pressed) = at.and_then(|at| self.pressed.get_mut(at)) {
            pressed.text.clone_from(&self.drafts.of(shown).text);
        }
    }

    /// Takes a prompt out of a box that is not in view, once it can go. Those of a conversation, or `new` ones.
    pub fn goes(&mut self, new: bool) -> Option<(Shown, Queued)> {
        let (drafts, viewed) = (&mut self.drafts, self.viewed);
        let holds = |pressed: &Pressed| drafts.get(pressed.shown).is_some_and(|written| pressed.holds(written));
        // The others wait for the person to look at them again, unless they are at another one.
        let stays = |pressed: &Pressed| if pressed.is_plain { holds(pressed) } else { viewed.is_none() };
        self.pressed.retain(|pressed| viewed == Some(pressed.shown) || stays(pressed));
        let can = |pressed: &Pressed| {
            let (is_new, is_away) = (pressed.shown.thread().is_none(), viewed != Some(pressed.shown));
            is_away && pressed.is_plain && is_new == new && drafts.get(pressed.shown).is_some_and(Written::is_ready)
        };
        let at = self.pressed.iter().position(can)?;
        let shown = self.pressed.swap_remove(at).shown;
        Some((shown, drafts.of(shown).leave()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::File;
    use api::{ThreadId, composer::Named, messages::Kind};
    use egui::Context;

    /// A box with this text and a file that was read by now, where Enter was pressed before that.
    fn pressed(text: &str) -> (Composer, Shown, u64) {
        let (mut composer, shown) = (Composer::default(), Shown::Thread(ThreadId::new()));
        let mut file = File::coming("sizes.webp".into(), true);
        let named = Named { kind: Kind::Image, mime_type: "image/webp".into(), name: None, asset_id: "a".into() };
        file.keep(named, None);
        let number = file.number;
        let written = composer.drafts.of(shown);
        written.files.push(file);
        written.text = text.into();
        let (text, files) = (written.text.clone(), vec![number]);
        composer.pressed.push(Pressed { shown, asked: None, text, files, is_plain: true });
        (composer, shown, number)
    }

    #[test]
    fn what_was_to_go_does_unless_the_box_changed_since() {
        let (mut composer, shown, _) = pressed("Look");
        composer.viewed = Some(shown);
        assert!(composer.goes(false).is_none(), "the box in view sends it by itself");
        composer.viewed = None;
        assert!(composer.goes(true).is_none(), "it begins nothing");
        assert_eq!(composer.goes(false).map(|(from, item)| (from, item.text)), Some((shown, "Look".into())));
        assert!(composer.goes(false).is_none(), "it went");

        let (mut composer, shown, _) = pressed("Look");
        composer.drafts.of(shown).text.push_str(" again");
        assert!(composer.goes(false).is_none() && !composer.is_pressed(shown), "the person went on writing");

        // An answer or a command goes only where the person sees it go: it is there still once they look at it again.
        let (mut composer, shown, _) = pressed("/compact");
        composer.pressed[0].is_plain = false;
        assert!(composer.goes(false).is_none() && composer.is_pressed(shown));
        composer.viewed = Some(Shown::Nothing);
        assert!(composer.goes(false).is_none() && !composer.is_pressed(shown), "they are at another one");
    }

    #[test]
    fn what_was_to_go_does_when_a_file_is_not_the_picture_it_looked_like() {
        let (mut composer, shown, number) = pressed("Look at [Image 1] ");
        composer.learns(&Context::default(), (shown, number), false);
        let gone = composer.goes(false).map(|(_, item)| (item.text, item.attachments.len()));
        assert_eq!(gone, Some(("Look at".into(), 1)));
    }
}
