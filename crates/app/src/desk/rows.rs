//! Keeps all that the window draws in sight. For the shadow of a window without a frame, winit has its room begin a row
//! below the top, and lets it end a row below the bottom, out of sight. The OpenGL of NVIDIA fits what is drawn into
//! the rows that are seen, one fewer: each letter is then smeared over two rows, by a share that changes down the
//! window.
//!
//! The room then has a row less than the window, and winit takes both for one height. What it does from the room it
//! just read loses that row: a change of scale on Windows 10, answered here, and `set_min_inner_size` and
//! `set_max_inner_size` once the window is there, which nothing calls.

#![expect(unsafe_code, reason = "the room of a window is told by its C interface")]

use super::material::system::build;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::Threading::GetCurrentThreadId,
        UI::{
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::{
                EnumThreadWindows, GetClientRect, GetWindowRect, NCCALCSIZE_PARAMS, SET_WINDOW_POS_FLAGS,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
                SetWindowPos, WM_DPICHANGED, WM_NCCALCSIZE,
            },
        },
    },
    core::BOOL,
};

/// Among those that look at what a window is told.
const KEEPS: usize = 0xb017f;
/// It stays behind what it is behind, and takes no keyboard.
const STILL: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0 | SWP_NOZORDER.0 | SWP_NOOWNERZORDER.0);

/// Has the windows that this thread has now keep their rows.
pub fn keep() {
    // SAFETY: the function is of the program itself, and is given nothing.
    let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(0)) };
}

unsafe extern "system" fn each(window: HWND, _: LPARAM) -> BOOL {
    // SAFETY: a window of this thread, that the system just named. The one function that hears it is of the program
    // itself, and is forgotten with the window.
    unsafe {
        // Added twice it is there once.
        if SetWindowSubclass(window, Some(hears), KEEPS, 0).as_bool() && beyond(window)[1] > 0 {
            // It is asked for its room again.
            let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | STILL);
        }
    }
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
    // SAFETY: what the system said is passed on as it came. With a first number that is not zero, the second of this
    // message is the address of these places for as long as it is answered, and the first of them goes from that of the
    // window to that of its room. With another scale comes the address of the place the window should take.
    unsafe {
        match message {
            WM_NCCALCSIZE if first.0 != 0 => {
                let places = second.0 as *mut NCCALCSIZE_PARAMS;
                let bottom = (*places).rgrc[0].bottom;
                let said = DefSubclassProc(window, message, first, second);
                (*places).rgrc[0].bottom = (*places).rgrc[0].bottom.min(bottom);
                said
            }
            // On Windows 10 winit makes the window as high as its room was, on a screen of another scale: a row would go
            // each time.
            WM_DPICHANGED => {
                let (before, room) = sizes(window);
                // One with a frame misses more, and so does one that is minimized or takes the whole screen.
                let misses_a_row = before[1] - room[1] == 1;
                let told = size(*(second.0 as *const RECT));
                let said = DefSubclassProc(window, message, first, second);
                let (now, _) = sizes(window);
                if misses_a_row && now != before && now != told && build() < 22000 {
                    let _ = SetWindowPos(window, None, 0, 0, told[0], told[1], SWP_NOMOVE | STILL);
                }
                said
            }
            _ => DefSubclassProc(window, message, first, second),
        }
    }
}

/// How large a window is, and its room, in pixels.
fn sizes(window: HWND) -> ([i32; 2], [i32; 2]) {
    let (mut all, mut room) = (RECT::default(), RECT::default());
    // SAFETY: each is written to for the time of the call.
    let _ = unsafe { (GetWindowRect(window, &mut all), GetClientRect(window, &mut room)) };
    (size(all), size(room))
}

const fn size(place: RECT) -> [i32; 2] {
    [place.right - place.left, place.bottom - place.top]
}

/// How far below the top of a window its room begins, and how far below the bottom it ends.
fn beyond(window: HWND) -> [i32; 2] {
    let (mut all, mut corner) = (RECT::default(), POINT::default());
    // SAFETY: each is written to for the time of the call.
    let _ = unsafe { (GetWindowRect(window, &mut all), ClientToScreen(window, &mut corner)) };
    [corner.y - all.top, corner.y + sizes(window).1[1] - all.bottom]
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
    use winit::{
        dpi::PhysicalSize,
        event_loop::EventLoop,
        platform::windows::{EventLoopBuilderExtWindows, WindowAttributesExtWindows},
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::Window,
    };

    /// On real windows, that never show, ours made as eframe makes it.
    #[test]
    #[expect(deprecated, reason = "nothing runs the loop of these windows")]
    fn no_row_of_the_window_is_out_of_sight() {
        let events = EventLoop::builder().with_any_thread(true).build().unwrap();
        let hidden = Window::default_attributes().with_visible(false).with_inner_size(PhysicalSize::new(400, 300));
        let framed = events.create_window(hidden.clone()).unwrap();
        let ours = events.create_window(hidden.with_decorations(false).with_undecorated_shadow(true)).unwrap();
        let whole = (ours.scale_factor() * 96.0).round() as usize;
        let of = |window: &Window| {
            let RawWindowHandle::Win32(own) = window.window_handle().unwrap().as_raw() else { panic!("no window") };
            HWND(own.hwnd.get() as *mut _)
        };
        let (own, other) = (of(&ours), of(&framed));
        // To a screen of another scale, and back.
        let scaled = |window| {
            [whole * 2, whole].map(|scale| {
                let [width, height] = sizes(window).0.map(|side| if scale == whole { side / 2 } else { side * 2 });
                let place = RECT { left: 60, top: 40, right: 60 + width, bottom: 40 + height };
                let (scales, given) = (WPARAM(scale | scale << 16), LPARAM(&raw const place as isize));
                let mut taken = RECT::default();
                // SAFETY: the place is read before the call returns, and the other is written to for the time of its own.
                unsafe {
                    SendMessageW(window, WM_DPICHANGED, Some(scales), Some(given));
                    GetWindowRect(window, &mut taken).unwrap();
                }
                let exact = taken == place || build() < 22000;
                assert!(exact, "given {place:?}, it took {taken:?}, which may be back on the screen that it left");
                sizes(window).0[1]
            })
        };
        let before = scaled(other);
        assert_eq!(beyond(own), [1, 1], "winit keeps the last row in sight by itself: this module can go");

        keep();
        assert_eq!((beyond(own), sizes(own)), ([1, 0], ([400, 300], [400, 299])));
        // Asked twice, it is as asked once.
        keep();
        let _ = ours.request_inner_size(PhysicalSize::new(500, 360));
        assert_eq!((beyond(own), sizes(own)), ([1, 0], ([500, 360], [500, 359])));
        assert_eq!(scaled(own), [720, 360]);
        assert_eq!(scaled(other), before, "one with a frame is left as winit makes it");
    }
}
