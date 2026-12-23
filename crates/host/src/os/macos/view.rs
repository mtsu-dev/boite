//! The windows of a Mac. It shows them to Boite once a person allowed that, and what a window has in it is asked for by
//! its number, so what covers it is not in the picture.

use super::processes::program;
use crate::windows::{Picture, Trouble, Window};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize, ConcreteType,
};
use objc2_core_graphics::{
    CGDataProvider, CGImage, CGImageByteOrderInfo, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess,
    CGWindowImageOption, CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowBounds, kCGWindowIsOnscreen,
    kCGWindowLayer, kCGWindowName, kCGWindowNumber, kCGWindowOwnerPID,
};
use rustix::process::Pid;

/// The programs that are open without a window a person knows of keep small ones aside, as this large or less.
const SMALLEST: u32 = 40;
/// How many bytes of a picture are one pixel.
const BYTES: usize = 4;

/// What the system tells of one window.
type About = CFDictionary<CFString, CFType>;

/// The windows a person sees or has minimized.
pub fn list() -> Result<Vec<Window>, Trouble> {
    allowed()?;
    Ok(known(CGWindowListOption::ExcludeDesktopElements, 0)?.iter().filter_map(|about| window(&about)).collect())
}

/// Boite sees the names and the insides of windows only with a right of its own. The system asks for it once, and a
/// person gives it in its settings.
fn allowed() -> Result<(), Trouble> {
    if CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() {
        return Ok(());
    }
    Err(Trouble::Unavailable(
        "macOS lets no app see the windows of others until you allow it: turn Boite on in System Settings > Privacy & \
         Security > Screen & System Audio Recording, then start Boite again"
            .into(),
    ))
}

fn known(which: CGWindowListOption, id: u32) -> Result<CFRetained<CFArray<About>>, Trouble> {
    let windows = CGWindowListCopyWindowInfo(which, id).ok_or_else(|| {
        Trouble::Unavailable("nobody is signed in to the screen of this Mac, so there are no windows to capture".into())
    })?;
    // SAFETY: the system documents this list as one of dictionaries whose keys are strings.
    Ok(unsafe { CFRetained::cast_unchecked(windows) })
}

fn told<T: ConcreteType>(about: &About, name: &CFString) -> Option<CFRetained<T>> {
    about.get(name)?.downcast().ok()
}

fn number(about: &About, name: &CFString) -> Option<i64> {
    told::<CFNumber>(about, name)?.as_i64()
}

/// What a person calls a window: neither a menu, nor what a program keeps aside and never showed.
fn window(about: &About) -> Option<Window> {
    // SAFETY: the system never changes these names.
    let [id, layer, pid, name, bounds, on_screen] = unsafe {
        [kCGWindowNumber, kCGWindowLayer, kCGWindowOwnerPID, kCGWindowName, kCGWindowBounds, kCGWindowIsOnscreen]
    };
    if number(about, layer)? != 0 {
        return None;
    }
    let is_seen = told::<CFBoolean>(about, on_screen).is_some_and(|seen| seen.as_bool());
    let title = told::<CFString>(about, name).map(|title| title.to_string()).unwrap_or_default();
    let (width, height) = size(about, bounds)?;
    if !is_seen && title.is_empty() || width.min(height) <= SMALLEST {
        return None;
    }
    let pid = number(about, pid).and_then(|pid| Pid::from_raw(i32::try_from(pid).ok()?));
    Some(Window {
        id: number(about, id)?.try_into().ok()?,
        pid: pid.map_or(0, |pid| pid.as_raw_pid().cast_unsigned()),
        path: pid.and_then(program).map_or(String::new(), |path| path.to_string_lossy().into()),
        title,
        width,
        height,
        // One on another desktop is not drawn either.
        is_minimized: !is_seen,
    })
}

fn size(about: &About, bounds: &CFString) -> Option<(u32, u32)> {
    let bounds = told::<CFDictionary>(about, bounds)?;
    // SAFETY: the system documents this one as made of four numbers by their names.
    let bounds: CFRetained<About> = unsafe { CFRetained::cast_unchecked(bounds) };
    let side = |name| Some(told::<CFNumber>(&bounds, &CFString::from_static_str(name))?.as_f64()? as u32);
    Some((side("Width")?, side("Height")?))
}

/// A window that is looked at.
pub struct View {
    id: u32,
}

impl View {
    pub fn open(id: u64) -> Result<Self, Trouble> {
        allowed()?;
        let view = Self { id: u32::try_from(id).map_err(|_| Trouble::Gone)? };
        view.look()?;
        Ok(view)
    }

    fn look(&self) -> Result<(), Trouble> {
        let about = known(CGWindowListOption::OptionIncludingWindow, self.id)?;
        let window = about.iter().find_map(|about| window(&about)).ok_or(Trouble::Gone)?;
        if window.is_minimized { Err(Trouble::Minimized) } else { Ok(()) }
    }

    /// What it shows now, in the pixels of its screen.
    pub fn picture(&mut self) -> Result<Picture, Trouble> {
        self.look()?;
        // The rectangle that means "as large as the window".
        let whole = CGRect::new(CGPoint::new(f64::INFINITY, f64::INFINITY), CGSize::new(0., 0.));
        let how = CGWindowImageOption::BoundsIgnoreFraming | CGWindowImageOption::BestResolution;
        #[expect(
            deprecated,
            reason = "what replaces it answers later, through a stream, and shows no more of a window"
        )]
        let image = objc2_core_graphics::CGWindowListCreateImage(
            whole,
            CGWindowListOption::OptionIncludingWindow,
            self.id,
            how,
        );
        let image = image.ok_or_else(|| Trouble::Failed("macOS gave no picture of this window".into()))?;
        colors(&image)
    }
}

fn colors(image: &CGImage) -> Result<Picture, Trouble> {
    let image = Some(image);
    let (width, height, row) = (CGImage::width(image), CGImage::height(image), CGImage::bytes_per_row(image));
    let is_known = CGImage::bits_per_pixel(image) == 8 * BYTES && CGImage::bits_per_component(image) == 8;
    let data = CGDataProvider::data(CGImage::data_provider(image).as_deref()).map(|data| data.to_vec());
    let data = data.filter(|data| is_known && width > 0 && row >= BYTES * width && data.len() >= row * height);
    let data = data.ok_or_else(|| Trouble::Failed("this window has colors that cannot be read".into()))?;
    // Blue first, unless it says that red is.
    let is_little = CGImage::byte_order_info(image) == CGImageByteOrderInfo::Order32Little;
    let places = if is_little { [2, 1, 0] } else { [0, 1, 2] };
    let lines = data.chunks(row).take(height).flat_map(|line| line[..BYTES * width].as_chunks::<BYTES>().0);
    let pixels = lines.flat_map(|pixel| places.map(|place| pixel[place])).collect();
    Ok(Picture { width: width as u32, height: height as u32, pixels })
}

#[cfg(test)]
mod tests {
    use super::{Picture, Trouble, View, Window, list};
    use rustix::process::{Pid, Signal, kill_process};
    use std::{
        env,
        fmt::Debug,
        process::Command,
        thread::sleep,
        time::{Duration, Instant},
    };

    /// A program of the system, which ends with the test.
    struct Opened(Window);

    impl Opened {
        fn open(name: &str) -> Self {
            let before = list().unwrap();
            assert!(Command::new("/usr/bin/open").args(["-n", "-a", name]).status().unwrap().success());
            let is_new = |window: &Window| before.iter().all(|old| old.id != window.id) && !window.is_minimized;
            let part = format!("/{name}.app/");
            Self(soon(name, || {
                let all = list().unwrap();
                all.iter().find(|one| one.path.contains(&part) && is_new(one)).cloned().ok_or(all)
            }))
        }

        fn end(&self) {
            let _ = kill_process(Pid::from_raw(self.0.pid.cast_signed()).unwrap(), Signal::KILL);
        }
    }

    impl Drop for Opened {
        fn drop(&mut self) {
            self.end();
        }
    }

    /// What `look` finds in the end. Until then it gives what there is in its place.
    fn soon<T, E: Debug>(what: &str, mut look: impl FnMut() -> Result<T, E>) -> T {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            match look() {
                Ok(found) => return found,
                Err(there) => assert!(Instant::now() < until, "{what} never came, there is {there:?}"),
            }
            sleep(Duration::from_millis(50));
        }
    }

    fn fails(view: &mut View, trouble: &Trouble) -> Result<(), Option<Trouble>> {
        let seen = view.picture().err();
        if seen.as_ref() == Some(trouble) { Ok(()) } else { Err(seen) }
    }

    /// How much of the first is not in the second, in hundredths.
    fn differs(one: &Picture, other: &Picture) -> usize {
        assert_eq!((one.width, one.height), (other.width, other.height));
        let pairs = one.pixels.iter().zip(&other.pixels);
        100 * pairs.filter(|(one, other)| one.abs_diff(**other) > 32).count() / one.pixels.len()
    }

    #[test]
    fn a_window_is_seen_under_another_until_it_is_put_away() {
        if env::var_os("CI").is_none() {
            eprintln!("skipped: it opens two programs on the screen of this Mac");
            return;
        }
        let below = Opened::open("Calculator");
        let mut view = View::open(below.0.id).unwrap();
        let alone = view.picture().unwrap();
        assert!(!alone.is_black() && alone.width.is_multiple_of(below.0.width), "{}x{}", alone.width, alone.height);
        assert_eq!(alone.pixels.len(), (alone.width * alone.height * 3) as usize);

        let above = Opened::open("TextEdit");
        let covered = view.picture().unwrap();
        assert!(differs(&alone, &covered) < 5, "{} of 100", differs(&alone, &covered));
        let other = View::open(above.0.id).unwrap().picture().unwrap();
        assert_ne!((other.width, other.height), (alone.width, alone.height));

        let away = "tell application \"System Events\" to set visible of process \"Calculator\" to false";
        assert!(Command::new("/usr/bin/osascript").args(["-e", away]).status().unwrap().success());
        soon("it is away", || fails(&mut view, &Trouble::Minimized));
        assert!(list().unwrap().iter().any(|one| one.id == below.0.id && one.is_minimized));
        below.end();
        soon("it is gone", || fails(&mut view, &Trouble::Gone));
        assert_eq!(View::open(below.0.id).err(), Some(Trouble::Gone));
    }
}
