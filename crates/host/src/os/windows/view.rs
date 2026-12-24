//! The windows of this session, and pictures of them: what the system [has](frames) of the window, or what the window
//! draws when it is asked to by `PrintWindow`. One that lies under another is whole both ways, and one that is not asked
//! for is never in it.

use super::{checked, frames::Frames};
use crate::windows::{Picture, Trouble, Window};
use std::{
    collections::HashMap,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
    slice,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
            GdiFlush, HBITMAP, HDC, SelectObject,
        },
    },
    Storage::Xps::PrintWindow,
    System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
            InternalGetWindowText, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, PW_RENDERFULLCONTENT,
            WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
        },
    },
};

/// How much of a title is read.
const TITLE: usize = 512;

/// Sizes are pixels of the screen for as long as this lives, and not those of a program that knows no other scale.
struct Pixels(DPI_AWARENESS_CONTEXT);

impl Pixels {
    fn new() -> Self {
        // SAFETY: it is about this thread only.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for Pixels {
    fn drop(&mut self) {
        // SAFETY: it is what the thread had.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

/// The windows a person sees or has minimized.
pub fn list() -> Result<Vec<Window>, Trouble> {
    let (_pixels, mut paths) = (Pixels::new(), HashMap::new());
    let ids = ids().map_err(|error| Trouble::Failed(error.to_string()))?;
    Ok(ids.into_iter().filter_map(|id| window(id, &mut paths)).collect())
}

fn ids() -> io::Result<Vec<HWND>> {
    unsafe extern "system" fn add(id: HWND, ids: LPARAM) -> i32 {
        // SAFETY: it is the list below, which nobody else holds until all are told.
        unsafe { &mut *(ids as *mut Vec<HWND>) }.push(id);
        1
    }
    let mut ids: Vec<HWND> = vec![];
    // SAFETY: the function has the type that is asked for, and the list outlives the call.
    checked(unsafe { EnumWindows(Some(add), (&raw mut ids) as LPARAM) })?;
    Ok(ids)
}

/// Nothing here sends the window a message, so one that hangs makes nobody wait.
fn window(id: HWND, paths: &mut HashMap<u32, String>) -> Option<Window> {
    let (mut hidden, mut title, mut pid) = (0_u32, [0_u16; TITLE], 0);
    // SAFETY: a number of no window is refused by each of these, and what they write to is as large as they are told.
    let (length, is_minimized) = unsafe {
        let shown = DwmGetWindowAttribute(id, DWMWA_CLOAKED as u32, (&raw mut hidden).cast(), 4);
        let style = GetWindowLongW(id, GWL_EXSTYLE).cast_unsigned();
        let is_tool = style & WS_EX_TOOLWINDOW != 0 && style & WS_EX_APPWINDOW == 0;
        if IsWindowVisible(id) == 0 || shown == 0 && hidden != 0 || is_tool || !GetWindow(id, GW_OWNER).is_null() {
            return None;
        }
        GetWindowThreadProcessId(id, &raw mut pid);
        (InternalGetWindowText(id, title.as_mut_ptr(), TITLE as i32), IsIconic(id) != 0)
    };
    let title = String::from_utf16_lossy(&title[..usize::try_from(length).unwrap_or(0)]);
    let (width, height) = frame(id).map_or((0, 0), |frame| size(&frame));
    if title.is_empty() && (width == 0 || height == 0) {
        return None;
    }
    let path = paths.entry(pid).or_insert_with(|| path(pid).unwrap_or_default()).clone();
    Some(Window { id: id.addr() as u64, pid, path, title, width, height, is_minimized })
}

fn path(pid: u32) -> io::Result<String> {
    let (mut path, mut length) = ([0_u16; 1024], 1024);
    // SAFETY: the handle is new and ours if there is one, and the length is that of the text it goes with.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(process);
        checked(QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &raw mut length))?;
    }
    Ok(String::from_utf16_lossy(&path[..length as usize]))
}

/// What a person sees of it, without the borders that only a mouse finds.
fn frame(id: HWND) -> Option<RECT> {
    let mut frame = RECT::default();
    let size = size_of::<RECT>() as u32;
    // SAFETY: the size is that of what is written.
    let known = unsafe { DwmGetWindowAttribute(id, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut frame).cast(), size) };
    if known == 0 { Some(frame) } else { outer(id) }
}

fn outer(id: HWND) -> Option<RECT> {
    let mut outer = RECT::default();
    // SAFETY: it writes one of these.
    (unsafe { GetWindowRect(id, &raw mut outer) } != 0).then_some(outer)
}

fn size(rect: &RECT) -> (u32, u32) {
    let side = |from: i32, to: i32| u32::try_from(to - from).unwrap_or(0);
    (side(rect.left, rect.right), side(rect.top, rect.bottom))
}

/// A window that is looked at.
pub struct View {
    id: u64,
    /// `None` once it is better asked to draw itself.
    frames: Option<Frames>,
}

impl View {
    pub fn open(id: u64) -> Result<Self, Trouble> {
        let mut view = Self { id, frames: None };
        view.frames = Frames::open(view.look()?).ok();
        Ok(view)
    }

    fn look(&self) -> Result<HWND, Trouble> {
        let id = self.id as usize as HWND;
        // SAFETY: these take any number.
        match unsafe { (IsWindow(id) != 0, IsIconic(id) != 0) } {
            (false, _) => Err(Trouble::Gone),
            (_, true) => Err(Trouble::Minimized),
            _ => Ok(id),
        }
    }

    /// What it shows now.
    pub fn picture(&mut self) -> Result<Picture, Trouble> {
        let (_pixels, id) = (Pixels::new(), self.look()?);
        let Some(seen) = self.frames.as_mut().map(Frames::picture) else { return printed(id) };
        let seen = match seen {
            Ok(seen) if !seen.is_black() => return Ok(seen),
            seen => seen,
        };
        self.look()?;
        match (seen, printed(id)) {
            // A game or a film that keeps itself from the one way can be there the other way.
            (Ok(seen), Err(_)) => Ok(seen),
            (Ok(seen), Ok(printed)) if printed.is_black() => Ok(seen),
            (_, Ok(printed)) => {
                self.frames = None;
                Ok(printed)
            }
            (Err(seen), Err(Trouble::Failed(why))) => {
                Err(Trouble::Failed(format!("the system says {}, and the window {why}", seen.message())))
            }
            (_, Err(trouble)) => Err(trouble),
        }
    }
}

/// What the window draws now that it is asked to.
fn printed(id: HWND) -> Result<Picture, Trouble> {
    // SAFETY: it takes any number.
    if unsafe { IsHungAppWindow(id) } != 0 {
        // Whoever asks waits for it.
        return Err(Trouble::Failed("it does not respond".into()));
    }
    let failed = |error: io::Error| Trouble::Failed(error.to_string());
    let (Some(outer), Some(frame)) = (outer(id), frame(id)) else { return Err(Trouble::Gone) };
    let whole = size(&outer);
    let canvas = Canvas::new(whole).map_err(failed)?;
    // SAFETY: the canvas is as large as the window was.
    checked(unsafe { PrintWindow(id, canvas.context, PW_RENDERFULLCONTENT) }).map_err(failed)?;
    let inset = |from: i32, to: i32| u32::try_from(to - from).unwrap_or(0);
    let (left, top) = (inset(outer.left, frame.left), inset(outer.top, frame.top));
    let (width, height) = size(&frame);
    let (width, height) = (width.min(whole.0.saturating_sub(left)), height.min(whole.1.saturating_sub(top)));
    Ok(Picture { width, height, pixels: canvas.cut(left, top, width, height) })
}

/// Pixels in memory that a window can draw on.
struct Canvas {
    context: HDC,
    bitmap: HBITMAP,
    /// Four bytes each, blue first, rows from the top.
    pixels: *const u8,
    size: (u32, u32),
}

impl Canvas {
    fn new((width, height): (u32, u32)) -> io::Result<Self> {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width.cast_signed(),
            // Upwards is the usual way.
            biHeight: -height.cast_signed(),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let (about, mut pixels) = (BITMAPINFO { bmiHeader: header, ..Default::default() }, null_mut());
        // SAFETY: both are new and ours, and are given back when the canvas is dropped, whatever of them there is. The
        // pixels live as long as the bitmap.
        unsafe {
            let context = CreateCompatibleDC(null_mut());
            let bitmap = CreateDIBSection(context, &raw const about, DIB_RGB_COLORS, &raw mut pixels, null_mut(), 0);
            let canvas = Self { context, bitmap, pixels: pixels.cast(), size: (width, height) };
            if context.is_null() || bitmap.is_null() || pixels.is_null() {
                return Err(io::Error::other(format!("no picture of {width}x{height} can be made")));
            }
            SelectObject(context, bitmap);
            Ok(canvas)
        }
    }

    fn cut(&self, left: u32, top: u32, width: u32, height: u32) -> Vec<u8> {
        let (across, down) = (self.size.0 as usize, self.size.1 as usize);
        // SAFETY: that many bytes were made, and nothing draws on them once this is flushed.
        let all = unsafe {
            GdiFlush();
            slice::from_raw_parts(self.pixels, across * down * 4)
        };
        let rows = all.chunks_exact(across * 4).skip(top as usize).take(height as usize);
        let seen = rows.flat_map(|row| row.as_chunks::<4>().0.iter().skip(left as usize).take(width as usize));
        seen.flat_map(|&[blue, green, red, _]| [red, green, blue]).collect()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: they are ours, and nobody has them any more. The bitmap leaves with what it is selected in.
        unsafe {
            DeleteDC(self.context);
            DeleteObject(self.bitmap);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{desktop::Desktop, frames::Frames, wide},
        View, list, printed,
    };
    use crate::windows::{Picture, Trouble, Window};
    use std::{
        process,
        ptr::{null, null_mut},
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::HWND,
        Graphics::Gdi::{CreateSolidBrush, InvalidateRect, UpdateWindow},
        System::StationsAndDesktops::SetThreadDesktop,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GCLP_HBRBACKGROUND, RegisterClassW, SW_SHOWMINNOACTIVE,
            SW_SHOWNOACTIVATE, SetClassLongPtrW, ShowWindow, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
            WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW,
        },
    };

    fn known(title: &str) -> Option<Window> {
        list().unwrap().into_iter().find(|window| window.title == title)
    }

    #[test]
    fn a_window_is_listed_until_it_closes() {
        // On a desktop that no screen shows, so whoever runs this sees no window. A thread has one desktop from its
        // first window on, so it is one of its own.
        let hidden = thread::spawn(|| {
            let desktop = Desktop::create(&format!("boite-test-{}", process::id())).unwrap();
            let title = format!("Boite test {}", process::id());
            let (class, name) = (wide("STATIC"), wide(&title));
            // SAFETY: the desktop outlives the window, and the texts end with a zero.
            let id = unsafe {
                assert_ne!(SetThreadDesktop(desktop.0), 0);
                let (style, none) = (WS_OVERLAPPEDWINDOW, null_mut());
                CreateWindowExW(0, class.as_ptr(), name.as_ptr(), style, 10, 10, 400, 300, none, none, none, null())
            };
            assert!(!id.is_null());
            assert!(known(&title).is_none(), "nobody sees it yet");

            // SAFETY: the window is ours and there.
            unsafe { ShowWindow(id, SW_SHOWNOACTIVATE) };
            let window = known(&title).expect("it is on the list");
            assert_eq!((window.pid, window.is_minimized), (process::id(), false));
            assert!(window.path.ends_with(".exe") && window.width > 0 && window.height > 0, "{window:?}");
            let picture = printed(id).unwrap();
            assert_eq!((picture.width, picture.height), (window.width, window.height));
            assert_eq!(picture.pixels.len(), (picture.width * picture.height * 3) as usize);

            let mut view = View::open(window.id).unwrap();
            // The system refuses to follow what no screen shows, so the window draws itself.
            assert!(view.frames.is_none());
            let drawn = view.picture().unwrap();
            assert_eq!((drawn.width, drawn.height, drawn.is_black()), (window.width, window.height, false));
            // SAFETY: the same.
            unsafe { ShowWindow(id, SW_SHOWMINNOACTIVE) };
            assert_eq!(view.picture().err(), Some(Trouble::Minimized));
            assert!(known(&title).unwrap().is_minimized);
            // SAFETY: the same, and it is not used after.
            unsafe { DestroyWindow(id) };
            assert_eq!(view.picture().err(), Some(Trouble::Gone));
        });
        hidden.join().unwrap();
    }

    const RED: u32 = 0x00_00ff;
    const BLUE: u32 = 0xff_0000;

    /// A window of one color, which takes nothing of whoever works on this machine.
    fn colored(title: &str, color: u32, at: i32, more: u32) -> HWND {
        let (class, name) = (wide(title), wide(title));
        let (style, none) = (WS_OVERLAPPEDWINDOW, null_mut());
        // SAFETY: the texts end with a zero and outlive the calls, and the brush is for the class alone.
        unsafe {
            let about = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hbrBackground: CreateSolidBrush(color),
                lpszClassName: class.as_ptr(),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&raw const about), 0);
            // Without the second, one that is never active is no window of a program for whoever captures them.
            let (class, name, more) = (class.as_ptr(), name.as_ptr(), more | WS_EX_NOACTIVATE | WS_EX_APPWINDOW);
            let id = CreateWindowExW(more, class, name, style, at, at, 360, 260, none, none, none, null());
            ShowWindow(id, SW_SHOWNOACTIVATE);
            UpdateWindow(id);
            id
        }
    }

    /// How much of a picture is of one color.
    fn share(picture: &Picture, wanted: [u8; 3]) -> f64 {
        let pixels = picture.pixels.as_chunks::<3>().0;
        pixels.iter().filter(|pixel| **pixel == wanted).count() as f64 / pixels.len() as f64
    }

    #[test]
    fn a_window_under_another_is_followed_as_it_changes() {
        let title = format!("Boite red {}", process::id());
        let red = colored(&title, RED, 40, 0);
        let above = colored(&format!("Boite blue {}", process::id()), BLUE, 40, WS_EX_TOPMOST);
        let window = known(&title).unwrap();

        let mut frames = Frames::open(red).unwrap();
        let picture = frames.picture().unwrap();
        assert_eq!((picture.width, picture.height), (window.width, window.height));
        assert!(share(&picture, [255, 0, 0]) > 0.6 && share(&picture, [0, 0, 255]) < 0.05, "it is the red one");
        let again = frames.picture().unwrap();
        assert!(again.pixels == picture.pixels, "nothing changed");

        // SAFETY: the window is ours, and so is the brush.
        unsafe {
            SetClassLongPtrW(red, GCLP_HBRBACKGROUND, CreateSolidBrush(BLUE) as isize);
            InvalidateRect(red, null(), 1);
            UpdateWindow(red);
        }
        let until = Instant::now() + Duration::from_secs(5);
        while share(&frames.picture().unwrap(), [0, 0, 255]) < 0.6 {
            assert!(Instant::now() < until, "it is blue now");
            thread::sleep(Duration::from_millis(20));
        }
        assert!(share(&View::open(window.id).unwrap().picture().unwrap(), [0, 0, 255]) > 0.6);
        assert!(share(&printed(red).unwrap(), [0, 0, 255]) > 0.6);
        // SAFETY: they are ours, and nobody uses them after.
        unsafe { _ = [red, above].map(|id| DestroyWindow(id)) };
    }
}
