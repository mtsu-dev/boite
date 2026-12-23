//! The windows of this session, and pictures of them by `PrintWindow`: each window draws itself, so one that lies under
//! another is whole, and one that is not asked for is never in it. What draws none is asked of the system.

use super::{checked, compositor};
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
/// The brightest part of a pixel that is still black.
const BLACK: u8 = 8;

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
pub struct View(u64);

impl View {
    pub fn open(id: u64) -> Result<Self, Trouble> {
        let view = Self(id);
        view.look().map(|_| view)
    }

    /// The window, and whether it hangs.
    fn look(&self) -> Result<(HWND, bool), Trouble> {
        let id = self.0 as usize as HWND;
        // SAFETY: these take any number.
        let (is_there, is_minimized, hangs) =
            unsafe { (IsWindow(id) != 0, IsIconic(id) != 0, IsHungAppWindow(id) != 0) };
        match (is_there, is_minimized, hangs) {
            (false, ..) => Err(Trouble::Gone),
            (_, true, _) => Err(Trouble::Minimized),
            _ => Ok((id, hangs)),
        }
    }

    /// What it shows now.
    pub fn picture(&mut self) -> Result<Picture, Trouble> {
        let (_pixels, (id, hangs)) = (Pixels::new(), self.look()?);
        // It draws itself when it is asked to, and whoever asks waits for it.
        let drawn = if hangs { Err(Trouble::Failed("it does not respond".into())) } else { draw(id) };
        match drawn {
            Ok(picture) if picture.pixels.iter().any(|part| *part > BLACK) => Ok(picture),
            none => compositor::picture(id).or(none),
        }
    }
}

fn draw(id: HWND) -> Result<Picture, Trouble> {
    let (Some(outer), Some(frame)) = (outer(id), frame(id)) else { return Err(Trouble::Gone) };
    let whole = size(&outer);
    let canvas = Canvas::new(whole).map_err(|error| Trouble::Failed(error.to_string()))?;
    // SAFETY: the canvas is as large as the window was.
    checked(unsafe { PrintWindow(id, canvas.context, PW_RENDERFULLCONTENT) })
        .map_err(|error| Trouble::Failed(error.to_string()))?;
    let inset = |from: i32, to: i32| u32::try_from(to - from).unwrap_or(0);
    let (left, top) = (inset(outer.left, frame.left), inset(outer.top, frame.top));
    let (width, height) = size(&frame);
    let (width, height) = (width.min(whole.0.saturating_sub(left)), height.min(whole.1.saturating_sub(top)));
    Ok(Picture { width, height, pixels: cut(canvas.all(), whole.0 as usize * 4, (left, top), (width, height)) })
}

/// A part of a picture whose lines are that many bytes apart, as three bytes a pixel, red first. It has four, blue first.
pub fn cut(all: &[u8], line: usize, (left, top): (u32, u32), (width, height): (u32, u32)) -> Vec<u8> {
    let rows = all.chunks_exact(line).skip(top as usize).take(height as usize);
    let seen = rows.flat_map(|row| row.as_chunks::<4>().0.iter().skip(left as usize).take(width as usize));
    seen.flat_map(|&[blue, green, red, _]| [red, green, blue]).collect()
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

    fn all(&self) -> &[u8] {
        // SAFETY: that many bytes were made, and nothing draws on them once this is flushed.
        unsafe {
            GdiFlush();
            slice::from_raw_parts(self.pixels, self.size.0 as usize * self.size.1 as usize * 4)
        }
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
        super::{compositor, desktop::Desktop, wide},
        View, list,
    };
    use crate::windows::Trouble;
    use std::{
        env, process,
        ptr::{null, null_mut},
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Graphics::Gdi::UpdateWindow,
        System::StationsAndDesktops::SetThreadDesktop,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, ShowWindow, WS_OVERLAPPEDWINDOW,
            WS_POPUP,
        },
    };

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
            let known = || list().unwrap().into_iter().find(|window| window.title == title);
            assert!(known().is_none(), "nobody sees it yet");

            // SAFETY: the window is ours and there.
            unsafe { ShowWindow(id, SW_SHOWNOACTIVATE) };
            let window = known().expect("it is on the list");
            assert_eq!((window.pid, window.is_minimized), (process::id(), false));
            assert!(window.path.ends_with(".exe") && window.width > 0 && window.height > 0, "{window:?}");
            let mut view = View::open(window.id).unwrap();
            let picture = view.picture().unwrap();
            assert_eq!((picture.width, picture.height), (window.width, window.height));
            assert_eq!(picture.pixels.len(), (picture.width * picture.height * 3) as usize);

            // SAFETY: the same.
            unsafe { ShowWindow(id, SW_SHOWMINNOACTIVE) };
            assert_eq!(view.picture().err(), Some(Trouble::Minimized));
            assert!(known().unwrap().is_minimized);
            // SAFETY: the same, and it is not used after.
            unsafe { DestroyWindow(id) };
            assert_eq!(view.picture().err(), Some(Trouble::Gone));
        });
        hidden.join().unwrap();
    }

    #[test]
    fn the_system_has_the_picture_of_a_window_that_draws_none() {
        /// It is all white.
        const SS_WHITERECT: u32 = 6;
        // One beside all screens is never drawn, and stays black.
        if env::var_os("CI").is_none() {
            return eprintln!("skipped: it shows a window, which is for a machine nobody sits at");
        }
        let class = wide("STATIC");
        // SAFETY: the window is ours, and drawn before it is looked at.
        let id = unsafe {
            let (style, none) = (WS_POPUP | SS_WHITERECT, null_mut());
            let id = CreateWindowExW(0, class.as_ptr(), null(), style, 40, 40, 200, 100, none, none, none, null());
            assert!(!id.is_null());
            ShowWindow(id, SW_SHOWNOACTIVATE);
            UpdateWindow(id);
            id
        };
        let start = Instant::now();
        loop {
            let picture = compositor::picture(id).unwrap();
            assert_eq!((picture.width, picture.height), (200, 100));
            let other = picture.pixels.chunks(3).enumerate().filter(|(_, color)| *color != [255; 3]);
            let other: Vec<_> = other.map(|(at, color)| (at % 200, at / 200, color)).collect();
            if other.is_empty() {
                break;
            }
            // The system puts the windows together some times a second.
            let (many, some) = (other.len(), &other[..other.len().min(9)]);
            assert!(start.elapsed() < Duration::from_secs(5), "{many} points are not white: {some:?}");
            thread::sleep(Duration::from_millis(50));
        }
        // SAFETY: the window is ours.
        unsafe { DestroyWindow(id) };
    }
}
