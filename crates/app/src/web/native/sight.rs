//! What a person sees of a page on Windows. The system has a page draw only while it shows it, and its place is black
//! until then: it comes and goes beside the window, where it draws unseen. What of ours goes over it is cut out of it.

#![expect(unsafe_code, reason = "a window is cut behind a C interface")]

use crate::web::Room;
use egui::Rect;
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, HRGN, RGN_DIFF, SetWindowRgn},
};
use wry::{
    WebView, WebViewExtWindows,
    dpi::{PhysicalPosition, PhysicalSize},
};

/// Has a page say that it drew: the second frame is asked for once the first one is made.
const DRAWS: &str = "requestAnimationFrame(()=>requestAnimationFrame(()=>window.ipc.postMessage('drawn')))";
/// How long it may take to. One that is still on its way says nothing, and is seen on its own ground.
const PATIENCE: Duration = Duration::from_millis(500);
/// How long a page still draws once nothing of it is seen: a menu that was over it closes, or a person scrolls back.
const RESTS: Duration = Duration::from_secs(2);

/// Left, top, width and height, in pixels.
type Place = [i32; 4];

#[derive(Default)]
pub struct Sight {
    state: State,
    /// What it shows is there. A new page has another one before that, which goes away.
    began: bool,
    place: Option<Place>,
    /// What is cut out of it, and what is left of it before that.
    cut: Vec<Place>,
}

#[derive(Clone, Copy, Default)]
enum State {
    #[default]
    Hidden,
    /// It draws where nobody sees it, since then.
    Beside {
        since: Instant,
        drew: bool,
    },
    There,
}

impl Sight {
    /// Puts a page there, or out of sight. Gives how long until that is to be asked again.
    pub fn place(&mut self, view: &WebView, room: Option<&Room>, scale: f32) -> Option<Duration> {
        let Some(room) = room else { return self.leave(view) };
        let all = pixels(room.all, scale);
        match self.state {
            State::Hidden => {
                self.put(view, beside(all));
                view.set_visible(true).ok()?;
                if self.began {
                    let _ = view.evaluate_script(DRAWS);
                }
                self.state = State::Beside { since: Instant::now(), drew: false };
                Some(PATIENCE)
            }
            State::Beside { since, drew: false } if since.elapsed() < PATIENCE => {
                self.put(view, beside(all));
                Some(PATIENCE.saturating_sub(since.elapsed()))
            }
            State::Beside { .. } | State::There => {
                self.cuts(view, room, scale);
                self.put(view, all);
                self.state = State::There;
                None
            }
        }
    }

    fn leave(&mut self, view: &WebView) -> Option<Duration> {
        match self.state {
            State::Hidden => return None,
            State::There => {
                if let Some(place) = self.place {
                    self.put(view, beside(place));
                }
                self.state = State::Beside { since: Instant::now(), drew: true };
            }
            State::Beside { since, .. } => {
                let left = RESTS.saturating_sub(since.elapsed());
                if !left.is_zero() {
                    return Some(left);
                }
                if view.set_visible(false).is_ok() {
                    self.state = State::Hidden;
                    return None;
                }
            }
        }
        Some(RESTS)
    }

    /// It shows something else, which did not draw yet, and has as long to as the first one.
    pub fn begins(&mut self, view: &WebView) {
        self.began = true;
        if let State::Beside { since, drew } = &mut self.state {
            (*since, *drew) = (Instant::now(), false);
            let _ = view.evaluate_script(DRAWS);
        }
    }

    /// It said that it drew.
    pub const fn drew(&mut self) {
        if let State::Beside { drew, .. } = &mut self.state {
            *drew = true;
        }
    }

    fn put(&mut self, view: &WebView, place: Place) {
        if self.place == Some(place) {
            return;
        }
        let [x, y, wide, tall] = place;
        let bounds = wry::Rect {
            position: PhysicalPosition::new(x, y).into(),
            size: PhysicalSize::new(wide as u32, tall as u32).into(),
        };
        self.place = view.set_bounds(bounds).is_ok().then_some(place);
    }

    /// Leaves of it what is in view, without what goes over that.
    fn cuts(&mut self, view: &WebView, room: &Room, scale: f32) {
        let [left, top, ..] = pixels(room.all, scale);
        let within = |rect: Rect| {
            let [x, y, wide, tall] = pixels(rect, scale);
            [x - left, y - top, wide, tall]
        };
        let is_whole = room.over.is_empty() && room.seen == room.all;
        let seen = (!is_whole).then_some(room.seen);
        let cut: Vec<_> = seen.into_iter().chain(room.over.iter().copied()).map(within).collect();
        if cut == self.cut {
            return;
        }
        let Some(window) = window(view) else { return };
        // SAFETY: the window is that of a page that is there, and each shape is made here. The system takes the one that
        // it is given, and the others go here.
        let done = unsafe {
            let shape = |[x, y, wide, tall]: Place| CreateRectRgn(x, y, x + wide, y + tall);
            let whole = cut.split_first().map(|(seen, over)| {
                let whole = shape(*seen);
                for one in over.iter().copied().map(shape) {
                    CombineRgn(Some(whole), Some(whole), Some(one), RGN_DIFF);
                    let _ = DeleteObject(one.into());
                }
                whole
            });
            let done = SetWindowRgn(window, whole, true) != 0;
            if !done && let Some(whole) = whole {
                let _ = DeleteObject(HRGN::into(whole));
            }
            done
        };
        if done {
            self.cut = cut;
        }
    }
}

/// The window that a page is drawn in, which is in ours.
fn window(view: &WebView) -> Option<HWND> {
    let mut window = HWND::default();
    // SAFETY: the page is there, and says what it is in.
    unsafe { view.controller().ParentWindow(&raw mut window) }.ok()?;
    (!window.is_invalid()).then_some(window)
}

/// As large, left of all that is seen of our window.
const fn beside([_, y, wide, tall]: Place) -> Place {
    [-wide - 8, y, wide, tall]
}

fn pixels(rect: Rect, scale: f32) -> Place {
    let [left, top, right, bottom] =
        [rect.left(), rect.top(), rect.right(), rect.bottom()].map(|side| (side * scale).round() as i32);
    [left, top, (right - left).max(1), (bottom - top).max(1)]
}
