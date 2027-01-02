//! What a person does with the window: looks, waits, points and types.

#[cfg(unix)]
use super::Core;
use super::{STUCK, Window};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, accesskit::Role, pos2, vec2};
use egui_kittest::{
    Harness, Node,
    kittest::{self, NodeT, Queryable},
};
use std::time::{Duration, Instant};

/// Where this is, once it can be pressed: a button is greyed while the core does what it was asked just before, and a
/// click on it then does nothing.
pub(super) fn ready(found: Node) -> Option<Rect> {
    (!found.accesskit_node().is_disabled()).then(|| found.rect())
}

/// Whether this button is there and cannot be pressed.
pub(super) fn is_greyed(window: &Harness<App>, name: &str) -> bool {
    window.query_by_role_and_label(Role::Button, name).is_some_and(|button| ready(button).is_none())
}

#[cfg(unix)]
impl Core {
    /// Has it answer nobody while a person does this, as when it has much to do.
    pub(super) fn stalled(&self, does: impl FnOnce()) {
        /// Goes on whatever happened, or the end of the test would wait for it.
        struct Still(u32);
        impl Still {
            fn has(&self, signal: &str) -> bool {
                let told = std::process::Command::new("kill").args([signal, &self.0.to_string()]).status();
                told.is_ok_and(|status| status.success())
            }
        }
        impl Drop for Still {
            fn drop(&mut self) {
                self.has("-CONT");
            }
        }
        let still = Still(self.child.id());
        assert!(still.has("-STOP"));
        does();
    }
}

impl Window<'_> {
    /// Lets the window live until `done`, a frame each time it asks for one. What `done` asks the core is looked at in
    /// between too, with no frame: the window says some things to the core that no answer comes back for.
    #[track_caller]
    pub(super) fn until(&mut self, what: &str, done: impl Fn(&Harness<App>) -> bool) {
        let start = Instant::now();
        while !done(&self.harness) {
            // Something may move without end, and keep asking for frames.
            let left = STUCK.saturating_sub(start.elapsed());
            assert!(!left.is_zero(), "never seen: {what}, in {:#?}", self.harness.root());
            if self.woken.recv_timeout(left.min(Duration::from_millis(50))).is_ok() {
                self.harness.step();
            }
        }
    }

    /// Lets what was written reach the core, which takes a pause in the writing.
    pub(super) fn wait(&mut self) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) {
            let _ = self.woken.recv_timeout(Duration::from_millis(50));
            self.harness.step();
        }
    }

    /// Lives as one that is minimized does: nothing is drawn, and it wakes when it asked to.
    #[track_caller]
    pub(super) fn hides_until(&mut self, what: &str, done: impl Fn() -> bool) {
        let ctx = self.harness.ctx.clone();
        let mut input = egui::RawInput::default();
        input.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(true);
        let mut frame = eframe::Frame::_new_kittest();
        let start = Instant::now();
        let mut next = Some(start);
        while !done() {
            assert!(start.elapsed() < STUCK, "{what} never came");
            if let Ok(after) = self.woken.recv_timeout(Duration::from_millis(50)) {
                next = next.into_iter().chain(Instant::now().checked_add(after)).min();
            }
            if next.take_if(|at| *at <= Instant::now()).is_some() {
                let app = self.harness.state_mut();
                drop(ctx.run_logic(&input, |ctx| eframe::App::logic(app, ctx, &mut frame)));
            }
        }
    }

    /// Lets the window live until it asks for no more frames. A computer that is busy draws few of them in a second.
    #[track_caller]
    pub(super) fn lies_still(&mut self) {
        let start = Instant::now();
        while let Ok(after) = self.woken.recv_timeout(Duration::from_millis(500)) {
            assert!(start.elapsed() < STUCK, "it never lies still: {:?}", self.harness.ctx.repaint_causes());
            if after.as_secs() == 0 {
                self.harness.step();
            }
        }
    }

    #[track_caller]
    pub(super) fn see(&mut self, text: &str) {
        self.until(text, |window| window.query_all_by_label_contains(text).next().is_some());
    }

    #[track_caller]
    pub(super) fn gone(&mut self, name: &str) {
        self.until(&format!("the end of {name}"), |window| window.query_by_label(name).is_none());
    }

    /// A dialog has all of its buttons in a window that is no wider than a phone, and none over another.
    #[track_caller]
    pub(super) fn fits(&mut self, buttons: &[&str]) {
        let phone = Rect::from_min_size(Pos2::ZERO, vec2(360.0, 740.0));
        let before = self.harness.ctx.content_rect().size();
        self.harness.set_size(phone.size());
        self.until(&format!("room for {buttons:?}"), |window| {
            let place = |name: &&str| {
                let mut of = [Role::RadioButton, Role::Button].into_iter();
                of.find_map(|role| window.query_by_role_and_label(role, name)).map(|button| button.rect())
            };
            let places: Vec<_> = buttons.iter().filter_map(place).collect();
            let is_apart = |(nth, one): (usize, &Rect)| places[..nth].iter().all(|other| !other.intersects(*one));
            places.len() == buttons.len()
                && places.iter().all(|place| phone.contains_rect(*place))
                && places.iter().enumerate().all(is_apart)
        });
        self.harness.set_size(before);
        self.harness.step();
    }

    /// Clicks the one thing of this kind with this name, once it can be.
    #[track_caller]
    pub(super) fn take(&mut self, kind: Role, name: &str) {
        self.hit(name, |window| window.query_by_role_and_label(kind, name).and_then(ready));
    }

    #[track_caller]
    pub(super) fn click(&mut self, name: &str) {
        self.take(Role::Button, name);
    }

    /// Clicks the last button that says this among other things, once it can be.
    #[track_caller]
    pub(super) fn press(&mut self, text: &str) {
        let says = || kittest::By::new().role(Role::Button).label_contains(text);
        self.hit(text, |window| window.query_all(says()).last().and_then(ready));
    }

    /// Clicks what is at this place once it stays there: the news of the core can move it away from the pointer, and
    /// something else would take the click. Pushed out of the window, nothing would: a person scrolls to it again.
    #[track_caller]
    pub(super) fn hit(&mut self, what: &str, place: impl Fn(&Harness<App>) -> Option<Rect>) {
        let start = Instant::now();
        let pos = loop {
            self.until(what, |window| place(window).is_some());
            let at = place(&self.harness).unwrap();
            self.harness.event(Event::PointerMoved(at.center()));
            self.harness.step();
            if place(&self.harness) == Some(at) {
                if self.harness.ctx.content_rect().contains(at.center()) {
                    break at.center();
                }
                let placed = kittest::By::new().predicate(|node| node.bounding_box().is_some());
                let there = self.harness.query_all(placed).rfind(|one| one.rect() == at);
                there.into_iter().for_each(|one| one.scroll_to_me());
                self.harness.run_steps(30);
            }
            assert!(start.elapsed() < STUCK, "{what} never stays at its place in the window");
        };
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        }
        self.harness.step();
    }

    /// Clicks a picture of an answer once it is drawn at its own size: its place is another one until then.
    #[track_caller]
    pub(super) fn opens_picture(&mut self, picture: &str, size: egui::Vec2) {
        let place = |window: &Harness<App>| {
            let all = window.query_all_by_role_and_label(Role::Button, picture).map(|button| button.rect());
            all.max_by(|one, other| one.area().total_cmp(&other.area())).filter(|place| place.size() == size)
        };
        self.hit(picture, place);
    }

    /// A key asks for no frame by itself here.
    #[track_caller]
    pub(super) fn key(&mut self, with: Modifiers, key: Key) {
        self.harness.key_press_modifiers(with, key);
        self.harness.step();
    }

    #[track_caller]
    pub(super) fn hover(&mut self, name: &str) {
        self.see(name);
        self.harness.get_by_role_and_label(Role::Button, name).hover();
        self.harness.step();
        self.harness.step();
    }

    /// Where the column at the side of a conversation has one of its prompts.
    pub(super) fn mark(&self, prompt: usize, of: usize) -> Option<Rect> {
        let goes = kittest::By::new().role(Role::Button).label_contains("Go to message");
        let column = self.harness.query_all(goes).last()?.rect().shrink2(vec2(0.0, 6.0));
        let far = column.height() * (prompt - 1) as f32 / (of - 1) as f32;
        Some(Rect::from_center_size(pos2(column.center().x, column.top() + far), vec2(2.0, 2.0)))
    }

    /// Has the pointer there, and its button pressed or released.
    pub(super) fn points(&mut self, pos: Pos2, pressed: Option<bool>) {
        self.harness.event(Event::PointerMoved(pos));
        self.harness.step();
        if let Some(pressed) = pressed {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
            self.harness.step();
        }
    }

    /// Asks something, and lets the agent say it again.
    #[track_caller]
    pub(super) fn ask(&mut self, text: &str) {
        self.write(text);
        // The rail of the prompts says it too, on a button.
        let said = || kittest::By::new().role(Role::Label).label_contains(text);
        self.until("the question and its answer", |window| window.query_all(said()).count() == 2);
        self.gone("Stop");
    }

    #[track_caller]
    pub(super) fn write(&mut self, text: &str) {
        self.harness.get_by_role(Role::MultilineTextInput).type_text(text);
        self.harness.step();
        self.key(Modifiers::NONE, Key::Enter);
    }
}
