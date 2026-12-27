//! What a person does, given to a page as the events that GTK would have made of it. GTK makes no event from its parts
//! in a safe way, and `webkit2gtk` lacks one call: this is the only place where that is done.
#![allow(unsafe_code)]

use gtk::{
    gdk::{
        self, Event, EventType,
        ffi::{GDK_SCROLL_SMOOTH, GdkEvent},
        prelude::*,
    },
    glib::{self, translate::*},
    prelude::*,
};
use webkit2gtk::{AuthenticationRequest, Credential, WebView, ffi::webkit_authentication_request_authenticate};

/// Hands an event of this kind to the page, once `fill` said the rest of it.
fn give(view: &WebView, to: &impl IsA<gtk::Widget>, kind: EventType, fill: impl FnOnce(&mut GdkEvent, u32)) -> bool {
    let Some(window) = to.as_ref().window() else { return false };
    let mut event = Event::new(kind);
    let window: *mut gdk::ffi::GdkWindow = window.to_glib_full();
    // SAFETY: the event is ours alone, `fill` writes the fields of its own kind, and it frees the window it is given.
    unsafe {
        let raw: *mut GdkEvent = event.to_glib_none_mut().0;
        let raw = &mut *raw;
        raw.any.window = window;
        raw.any.send_event = 1;
        fill(raw, (glib::monotonic_time() / 1000) as u32);
    }
    let seat = view.display().default_seat();
    let device = if matches!(kind, EventType::KeyPress | EventType::KeyRelease) {
        seat.and_then(|seat| seat.keyboard())
    } else {
        seat.and_then(|seat| seat.pointer())
    };
    if device.is_some() {
        event.set_device(device.as_ref());
    }
    if kind == EventType::FocusChange { to.as_ref().send_focus_change(&event) } else { to.as_ref().event(&event) }
}

pub fn moves(view: &WebView, [x, y]: [f32; 2], held: u32) {
    give(view, view, EventType::MotionNotify, |event, time| {
        // SAFETY: a motion.
        let one = unsafe { &mut event.motion };
        (one.x, one.y, one.x_root, one.y_root) = (x.into(), y.into(), x.into(), y.into());
        (one.time, one.state) = (time, held);
    });
}

pub fn leaves(view: &WebView) {
    give(view, view, EventType::LeaveNotify, |event, time| {
        // SAFETY: a crossing.
        let one = unsafe { &mut event.crossing };
        (one.time, one.x, one.y) = (time, -1.0, -1.0);
    });
}

pub fn presses(view: &WebView, [x, y]: [f32; 2], button: u32, down: bool, held: u32) {
    let kind = if down { EventType::ButtonPress } else { EventType::ButtonRelease };
    give(view, view, kind, |event, time| {
        // SAFETY: a button.
        let one = unsafe { &mut event.button };
        (one.x, one.y, one.x_root, one.y_root) = (x.into(), y.into(), x.into(), y.into());
        (one.time, one.state, one.button) = (time, held, button);
    });
}

pub fn rolls(view: &WebView, [x, y]: [f32; 2], [across, down]: [f32; 2], held: u32) {
    give(view, view, EventType::Scroll, |event, time| {
        // SAFETY: a scroll.
        let one = unsafe { &mut event.scroll };
        (one.x, one.y, one.x_root, one.y_root) = (x.into(), y.into(), x.into(), y.into());
        (one.time, one.state, one.direction) = (time, held, GDK_SCROLL_SMOOTH);
        (one.delta_x, one.delta_y) = (across.into(), down.into());
    });
}

pub fn types(view: &WebView, key: u32, code: u16, down: bool, held: u32) {
    let kind = if down { EventType::KeyPress } else { EventType::KeyRelease };
    give(view, view, kind, |event, time| {
        // SAFETY: a key.
        let one = unsafe { &mut event.key };
        (one.time, one.state, one.keyval, one.hardware_keycode) = (time, held, key, code);
    });
}

/// The window of the page is in front, or no longer.
pub fn holds(view: &WebView, around: &impl IsA<gtk::Widget>, holds: bool) {
    give(view, around, EventType::FocusChange, |event, _| {
        event.focus_change.in_ = holds.into();
    });
}

/// Hands over the name and the password that a page wanted.
pub fn signs(asked: &AuthenticationRequest, mut known: Credential) {
    // SAFETY: both live until this is done, and WebKit takes a copy of what it is given.
    unsafe { webkit_authentication_request_authenticate(asked.to_glib_none().0, known.to_glib_none_mut().0) }
}
