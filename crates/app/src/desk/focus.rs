//! Keeps the keyboard in the window in use. Windows leaves that window without it when what had it goes, as a page of
//! the web does. The letters still come, as those of a menu do, but nothing says then that the window has the
//! keyboard: no caret is drawn where a person writes.

#![expect(unsafe_code, reason = "who has the keyboard is told by the C interface of Windows")]

use windows::Win32::{
    Foundation::HWND,
    UI::{
        Input::KeyboardAndMouse::{GetActiveWindow, GetFocus, SetFocus},
        WindowsAndMessaging::IsIconic,
    },
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Gives the keyboard to this window, when it is the one in use and no window has it. Says whether it did.
pub fn keep(window: &impl HasWindowHandle) -> bool {
    let own = window.window_handle().map(|handle| handle.as_raw());
    matches!(own, Ok(RawWindowHandle::Win32(own)) if gives(HWND(own.hwnd.get() as *mut _)))
}

fn gives(own: HWND) -> bool {
    // SAFETY: each names a window at most, and a window that is gone is refused.
    unsafe {
        // A minimized one waits without it until it is brought back.
        if !GetFocus().is_invalid() || GetActiveWindow() != own || IsIconic(own).as_bool() {
            return false;
        }
        let _ = SetFocus(Some(own));
        GetFocus() == own
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{
        Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD, WS_POPUP,
        },
        core::w,
    };

    /// On real windows, that never show.
    #[test]
    fn the_window_in_use_has_the_keyboard_when_nothing_has_it() {
        // SAFETY: windows of this thread, which has them for itself and closes them at its end.
        let make = |style: WINDOW_STYLE, over: Option<HWND>| unsafe {
            let more = WINDOW_EX_STYLE::default();
            CreateWindowExW(more, w!("STATIC"), w!("boite"), style, 0, 0, 200, 200, over, None, None, None).unwrap()
        };
        let [ours, other] = [(); 2].map(|()| make(WS_POPUP, None));
        let page = make(WS_CHILD, Some(ours));
        // SAFETY: the same windows, or none.
        let hands = |window: Option<HWND>| unsafe { (SetFocus(window).ok(), GetActiveWindow(), GetFocus()) };
        // SAFETY: it is given nothing.
        let has = || unsafe { GetFocus() };
        hands(Some(ours));
        // As when a page that had it closes.
        let (_, active, keyboard) = hands(None);
        assert_eq!((active, keyboard), (ours, HWND::default()));
        assert!(!gives(other), "it is not the one in use");
        assert_eq!(has(), HWND::default());
        assert!(gives(ours));
        assert_eq!(has(), ours);

        // What a page in it has is left to the page.
        hands(Some(page));
        assert!(!gives(ours));
        assert_eq!(has(), page);
        for window in [ours, other] {
            // SAFETY: the same windows, which nothing uses after this. The page goes with the one it is in.
            unsafe { DestroyWindow(window) }.unwrap();
        }
    }
}
