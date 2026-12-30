//! A picture that is written as shapes: an SVG. It is drawn at the size it shows, away from the frame and from what
//! talks to the core.
//!
//! An agent wrote it, or somebody that nobody here knows. So it reads nothing outside itself, neither a file nor the
//! web, it runs nothing, and one that is too heavy, too deep or too slow is given up.

mod letters;
mod near;
mod room;

pub use near::Near;

use api::attachments::IMAGES;
use egui::{ColorImage, Vec2, vec2};
use image::ImageReader;
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{ImageHrefResolver, Options, Tree},
};
use std::{
    io::Cursor,
    str,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    thread,
};
use web_time::{Duration, Instant};

/// Its bytes, as they are written.
pub type Shapes = Arc<[u8]>;

const KIND: &str = "image/svg+xml";
/// The heaviest that is read. A page waits while one is drawn.
const HEAVIEST: usize = if cfg!(target_arch = "wasm32") { 4 << 20 } else { 16 << 20 };
/// So many elements within one another. What draws them goes in each from the one before.
const DEEPEST: u32 = 200;
/// How long one is waited for.
const PATIENCE: Duration = Duration::from_secs(2);
/// What the deepest one takes, in a build that is not made small too. Only what is used of it is ever taken.
const STACK: usize = 64 << 20;
/// The longest side that one is drawn at.
const LONGEST: f32 = 4096.0;
/// The pixels of all the photos in one.
const PHOTOS: u64 = 64 << 20;
/// Nothing stops one that was given up, which ends by itself. While so many have not, no other begins.
const LEFT: usize = 3;

/// How large one is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// As it says that it is.
    Own,
    /// Its longest side, in pixels.
    Side(u32),
    Part(Part),
}

/// A part of one that is drawn larger than its place: so many pixels for all of it, and which of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    whole: Vec2,
    from: Vec2,
    size: Vec2,
}

/// Whether a file of this kind is seen in its place in a conversation.
pub fn is_seen(kind: &str) -> bool {
    IMAGES.contains(&kind) || is_kind(kind)
}

pub fn is_kind(kind: &str) -> bool {
    kind == KIND
}

/// Whether these are the bytes of one, by what the core knows them by.
pub fn is(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(4096)];
    image::guess_format(bytes).is_err() && start.windows(4).any(|four| four == b"<svg")
}

/// Draws one, or gives it up. It takes a while: it is called away from the window and from what talks to the core.
pub fn draw(shapes: &Shapes, size: Size) -> Option<ColorImage> {
    /// One at a time: a conversation can have a hundred.
    static TURN: Mutex<()> = Mutex::new(());
    if shapes.len() > HEAVIEST {
        return None;
    }
    // The first look at the fonts of a computer is long, and no fault of the picture.
    letters::ready(shapes);
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    apart(shapes, size, Instant::now() + PATIENCE)
}

/// On a thread that is left behind when it takes too long.
#[cfg(not(target_arch = "wasm32"))]
fn apart(shapes: &Shapes, size: Size, until: Instant) -> Option<ColorImage> {
    static RUNNING: AtomicUsize = AtomicUsize::new(0);
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            RUNNING.fetch_sub(1, Relaxed);
        }
    }
    if RUNNING.load(Relaxed) >= LEFT {
        return None;
    }
    let (tell, told) = mpsc::sync_channel(1);
    let shapes = shapes.clone();
    RUNNING.fetch_add(1, Relaxed);
    let running = Running;
    let job = move || {
        let drawn = drawn(&shapes, size, until);
        drop(running);
        let _ = tell.send(drawn);
    };
    thread::Builder::new().name("shapes".into()).stack_size(STACK).spawn(job).ok()?;
    // One that breaks what draws it says nothing either.
    told.recv_timeout(PATIENCE).ok()?
}

/// A page has no other thread. Reading one looks at the time by itself.
#[cfg(target_arch = "wasm32")]
fn apart(shapes: &Shapes, size: Size, until: Instant) -> Option<ColorImage> {
    drawn(shapes, size, until)
}

fn drawn(shapes: &[u8], size: Size, until: Instant) -> Option<ColorImage> {
    let tree = Tree::from_str(str::from_utf8(shapes).ok()?, &options(until)).ok()?;
    let own = vec2(tree.size().width(), tree.size().height());
    let long = own.max_elem();
    let to = |long: f32| (own * (long.min(LONGEST) / own.max_elem())).round().max(Vec2::splat(1.0));
    let Part { whole, from, size } = match size {
        Size::Part(part) => part,
        Size::Own | Size::Side(_) => {
            let whole = to(if let Size::Side(side) = size { side as f32 } else { long });
            Part { whole, from: Vec2::ZERO, size: whole }
        }
    };
    let by = whole / own;
    if Instant::now() > until || !room::has(&tree, by.max_elem(), size) {
        return None;
    }
    let mut pixels = Pixmap::new(size.x as u32, size.y as u32)?;
    resvg::render(&tree, Transform::from_row(by.x, 0.0, 0.0, by.y, -from.x, -from.y), &mut pixels.as_mut());
    let size = [size.x as usize, size.y as usize];
    Some(ColorImage::from_rgba_premultiplied(size, pixels.data()).with_source_size(own))
}

/// What one is read with: nothing but itself, and the fonts.
fn options(until: Instant) -> Options<'static> {
    let (reads, left) = (ImageHrefResolver::default_data_resolver(), AtomicU64::new(PHOTOS));
    let photo = move |bytes: &[u8]| {
        let (wide, tall) = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        let pixels = u64::from(wide) * u64::from(tall);
        left.try_update(Relaxed, Relaxed, |left| left.checked_sub(pixels)).ok()
    };
    let within = ImageHrefResolver {
        resolve_data: Box::new(move |kind, bytes, options| {
            if Instant::now() > until || !is(&bytes) && photo(&bytes).is_none() {
                return None;
            }
            reads(kind, bytes, options)
        }),
        // What it comes with here reads the file of that name.
        resolve_string: Box::new(|_, _| None),
    };
    Options {
        image_href_resolver: within,
        font_resolver: letters::resolver(until),
        font_family: letters::USUAL.into(),
        max_depth: DEEPEST,
        ..Options::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, prelude::BASE64_STANDARD};
    use egui::Color32;

    const RED: Color32 = Color32::from_rgb(255, 0, 0);

    fn svg(inside: &str) -> Shapes {
        format!("<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'>{inside}</svg>").into_bytes().into()
    }

    fn within(image: &ColorImage, x: usize, y: usize) -> Color32 {
        image.pixels()[y * image.width() + x]
    }

    #[test]
    fn one_is_drawn_at_the_size_it_shows() {
        let bikes = svg("<rect width='20' height='20' fill='red'/>");
        assert!(is(&bikes) && !is(b"\x89PNG\r\n\x1a\n <svg") && !is(b"A bike"));
        for (size, wide) in [(Size::Own, 40), (Size::Side(400), 400), (Size::Side(9), 9)] {
            let image = draw(&bikes, size).unwrap();
            assert_eq!((image.width(), image.source_size()), (wide, vec2(40.0, 20.0)), "{size:?}");
            assert_eq!((within(&image, 1, 1), within(&image, wide - 1, 1)), (RED, Color32::TRANSPARENT));
        }
        // A hundred times as large, around the edge of the red: it is an edge there too.
        let part = Part { whole: vec2(4000.0, 2000.0), from: vec2(1990.0, 500.0), size: vec2(20.0, 10.0) };
        let image = draw(&bikes, Size::Part(part)).unwrap();
        assert_eq!((image.width(), image.height()), (20, 10));
        assert_eq!((within(&image, 9, 5), within(&image, 10, 5)), (RED, Color32::TRANSPARENT));
    }

    #[test]
    fn one_reads_nothing_outside_itself() {
        let folder = std::env::temp_dir().join(format!("boite-shapes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let red = image::RgbImage::from_pixel(40, 20, image::Rgb([255, 0, 0]));
        red.save(folder.join("red.png")).unwrap();
        let bytes = std::fs::read(folder.join("red.png")).unwrap();
        let path = folder.join("red.png").to_string_lossy().replace('\\', "/");
        let shown = |href: &str| {
            let image = draw(&svg(&format!("<image href='{href}' width='40' height='20'/>")), Size::Own).unwrap();
            within(&image, 20, 10)
        };
        let far = [&*path, &format!("file://{path}"), "/etc/passwd", "http://127.0.0.1:9/red.png"].map(shown);
        // Nor by a declaration of what stands for a word.
        let word = format!("<!DOCTYPE svg [<!ENTITY x SYSTEM '{path}'>]>");
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'><text y='15'>&x;</text></svg>";
        let read = draw(&format!("{word}{svg}").into_bytes().into(), Size::Own);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(far, [Color32::TRANSPARENT; 4]);
        assert!(read.is_none_or(|image| image.pixels().iter().all(|pixel| *pixel == Color32::TRANSPARENT)));
        // One that it has in itself is seen.
        assert_eq!(shown(&format!("data:image/png;base64,{}", BASE64_STANDARD.encode(bytes))), RED);
    }

    #[test]
    fn one_that_asks_for_too_much_is_given_up() {
        let start = Instant::now();
        // A hundred megabytes, and so many that are light to write and long to draw.
        let one = "<rect width='9' height='9'/>";
        assert!(draw(&svg(&one.repeat((100 << 20) / one.len())), Size::Own).is_none());
        // Ten thousand within one another.
        let deep = format!("{}{}", "<g>".repeat(10_000), "</g>".repeat(10_000));
        assert!(draw(&svg(&deep), Size::Own).is_none());
        // Ten that each show the ten after them, eight times over.
        let level = |at: usize| {
            let next = format!("<use href='#a{}'/>", at + 1).repeat(10);
            format!("<g id='a{at}'>{next}</g>")
        };
        let bomb: String = (0..8).map(level).collect();
        assert!(draw(&svg(&format!("<defs>{bomb}<g id='a8'>{one}</g></defs><use href='#a0'/>")), Size::Own).is_none());
        // Layers that each take the memory of the screen, within one another.
        let open = "<g opacity='.9'><rect x='-900' y='-900' width='9999' height='9999'/>";
        let layers = format!("{}{}", open.repeat(100), "</g>".repeat(100));
        assert!(draw(&svg(&layers), Size::Side(2048)).is_none());
        // A tile of a pattern that is larger than any screen.
        let tile =
            "<pattern id='p' width='99999' height='99999' patternUnits='userSpaceOnUse'><path d='M0 0h9v9'/></pattern>";
        assert!(draw(&svg(&format!("{tile}<rect width='9' height='9' fill='url(#p)'/>")), Size::Own).is_none());
        // Each is given up at once or after two seconds, the wait for a turn aside.
        assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
        // The next one is drawn all the same.
        assert!(draw(&svg(one), Size::Own).is_some());
    }

    #[test]
    fn its_words_are_written() {
        let ink = |inside: &str| {
            let image = draw(&svg(inside), Size::Side(400)).unwrap();
            image.pixels().iter().filter(|pixel| pixel.a() > 0).count()
        };
        // In a font that no computer has, in one that each has another of, and in none.
        for font in ["font-family='No Such Font'", "font-family='sans-serif' font-weight='700'", ""] {
            assert!(ink(&format!("<text y='15' {font}>Bikes</text>")) > 200, "{font}");
        }
        assert_eq!(ink("<text y='15'></text>"), 0);
    }
}
