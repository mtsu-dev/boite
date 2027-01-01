//! While a person moves the window or pulls an edge of it, Windows answers the hand from a loop of its own, on this very
//! thread: whatever a picture takes there holds the window back. None of them waits for the screen while the hand goes. At
//! each new size eframe draws one at once, and is asked for a second, by itself and by the system: that one waits for the
//! hand to rest.

#![expect(unsafe_code, reason = "a window is told of the hand by its C interface")]

use eframe::wgpu::PresentMode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{RDW_INTERNALPAINT, RedrawWindow},
        System::Threading::GetCurrentThreadId,
        UI::{
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::{
                DefWindowProcW, EnumThreadWindows, KillTimer, SetTimer, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_MOVE,
                WM_PAINT, WM_SIZE, WM_TIMER,
            },
        },
    },
    core::BOOL,
};

/// Among those that look at what a window is told, and among its timers.
const HEARS: usize = 0xb0181;
/// A hand that has not moved for this long rests, in milliseconds.
const RESTS: u32 = 50;
/// The window that a hand holds, or none.
static HELD: AtomicUsize = AtomicUsize::new(0);
/// Whether that hand moves, or pulls: not once it rests, however long it holds.
static GOES: AtomicBool = AtomicBool::new(false);
/// Whether the window was just drawn at its new size, and the hand may still pull.
static DRAWN: AtomicBool = AtomicBool::new(false);

/// Hears when the windows that this thread has now are taken, and let go.
pub fn follow() {
    // SAFETY: the function is of the program itself, and is given nothing.
    let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(0)) };
}

/// Says, before a picture is shown, whether it waits for the screen. An OpenGL is not asked: it always does.
pub fn paces(native: &mut eframe::Frame) {
    if let Some(mut surface) = native.wgpu_surface_config() {
        surface.present_mode = if GOES.load(Relaxed) { PresentMode::AutoNoVsync } else { PresentMode::AutoVsync };
        native.set_wgpu_surface_config(surface);
    }
}

unsafe extern "system" fn each(window: HWND, _: LPARAM) -> BOOL {
    // SAFETY: a window of this thread, that the system just named. The one function that hears it is of the program
    // itself, and is forgotten with the window. Added twice it is there once.
    let _ = unsafe { SetWindowSubclass(window, Some(hears), HEARS, 0) };
    true.into()
}

unsafe extern "system" fn hears(
    window: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let (own, held) = (window.0 as usize, HELD.load(Relaxed));
    // SAFETY: a window of this thread, asked for a picture the way winit asks.
    let draws = || unsafe { RedrawWindow(Some(window), None, None, RDW_INTERNALPAINT) };
    // SAFETY: what the system said is passed on as it came.
    let passes = || unsafe { DefSubclassProc(window, message, first, second) };
    match message {
        WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
            HELD.store(if message == WM_ENTERSIZEMOVE { own } else { 0 }, Relaxed);
            GOES.store(false, Relaxed);
            DRAWN.store(false, Relaxed);
            if message == WM_EXITSIZEMOVE {
                // SAFETY: the timer below, or none: the picture that it would ask for is this one.
                let _ = unsafe { KillTimer(Some(window), HEARS) };
                let _ = draws();
            }
            passes()
        }
        // At a new size it is drawn before this returns, which is no rest of the hand.
        WM_MOVE | WM_SIZE if held == own => {
            GOES.store(true, Relaxed);
            let said = passes();
            // SAFETY: the timer of a window of this thread, that calls nothing: the window is told, below.
            let ends = unsafe { SetTimer(Some(window), HEARS, RESTS, None) } != 0;
            GOES.store(ends, Relaxed);
            // A window that is only moved goes on being drawn. Where an edge moves it, its new size comes after its place.
            DRAWN.store(ends && message == WM_SIZE, Relaxed);
            said
        }
        WM_PAINT if held == own && DRAWN.load(Relaxed) => {
            // SAFETY: what the system said, answered by itself: all of the window is said to be drawn, and its ground is
            // laid where it grew (`material.rs`).
            unsafe { DefWindowProcW(window, message, first, second) }
        }
        WM_TIMER if first.0 == HEARS => {
            // SAFETY: the timer above, which would come again.
            let _ = unsafe { KillTimer(Some(window), HEARS) };
            GOES.store(false, Relaxed);
            DRAWN.store(false, Relaxed);
            let _ = draws();
            LRESULT(0)
        }
        _ => passes(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        thread,
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Graphics::Gdi::InvalidateRect,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SendMessageW,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
            },
        },
        core::w,
    };

    /// How many pictures the window was asked for, in the place of winit.
    static ASKED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn counts(
        window: HWND,
        message: u32,
        first: WPARAM,
        second: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        ASKED.fetch_add(usize::from(message == WM_PAINT), Relaxed);
        // SAFETY: what the system said is passed on as it came.
        unsafe { DefSubclassProc(window, message, first, second) }
    }

    /// On a real window, of one point in a corner, that takes no keyboard.
    #[test]
    fn a_window_pulled_is_drawn_once_at_each_size_and_again_when_the_hand_rests() {
        let quiet = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        // SAFETY: a window of a class of the system, whose name lives as long as the program.
        let window = unsafe {
            CreateWindowExW(quiet, w!("STATIC"), None, WS_POPUP | WS_VISIBLE, 0, 0, 1, 1, None, None, None, None)
        }
        .unwrap();
        // SAFETY: a window of this thread, and a function of the program. The one that comes last hears first.
        assert!(unsafe { SetWindowSubclass(window, Some(counts), 1, 0) }.as_bool());
        follow();
        // Whether it was asked for a picture. What it is told meanwhile is passed on, as by the loop of winit.
        let draws = || {
            let mut told = MSG::default();
            // SAFETY: written to for the time of each call, for this window alone, then given back as it came.
            unsafe {
                while PeekMessageW(&raw mut told, Some(window), 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&raw const told);
                }
            }
            ASKED.swap(0, Relaxed) > 0
        };
        // SAFETY: a window of this thread. None of these messages holds an address.
        let told = |message| unsafe { SendMessageW(window, message, None, None) };
        // As eframe asks, whatever it just drew, then the system, whose window has another size.
        let asked = |message| {
            told(message);
            // SAFETY: as above.
            unsafe {
                let _ = RedrawWindow(Some(window), None, None, RDW_INTERNALPAINT);
                let _ = InvalidateRect(Some(window), None, false);
            }
        };
        let rests = || thread::sleep(Duration::from_millis(u64::from(RESTS) * 3));
        let goes = || GOES.load(Relaxed);
        draws();
        asked(WM_SIZE);
        assert!(draws() && !goes(), "nobody holds it: it is drawn when it is asked for, and waits for the screen");
        told(WM_ENTERSIZEMOVE);
        assert!(!goes(), "a hand that holds it still was taken for one that moves it");
        asked(WM_MOVE);
        assert!(goes() && draws(), "what goes on in a window that is moved is not drawn");
        for _ in 0..3 {
            let since = Instant::now();
            asked(WM_SIZE);
            // A computer that is late lets the hand rest.
            let drawn = draws() && since.elapsed() < Duration::from_millis(u64::from(RESTS));
            assert!(!drawn, "it was drawn a second time under the hand");
        }
        asked(WM_MOVE);
        assert!(draws(), "it stands still for as long as it is moved, once its size changed");
        asked(WM_SIZE);
        rests();
        assert!(draws() && !goes(), "the hand rests, and what was asked for never came");
        rests();
        assert!(!draws(), "it goes on being drawn while nothing asks for it");
        asked(WM_SIZE);
        draws();
        told(WM_EXITSIZEMOVE);
        assert!(draws() && !goes() && HELD.load(Relaxed) == 0, "it was not drawn once it was let go");
        rests();
        assert!(!draws(), "it was drawn twice once it was let go");
        // SAFETY: the window made above.
        unsafe { DestroyWindow(window) }.unwrap();
    }
}
