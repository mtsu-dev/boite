//! What draws the pictures of a scene, one at a time, on a thread of its own.

use super::{
    Input, Laid, Page, Scene, Scenery,
    hue::paint,
    pen::{Pen, Sheet},
};
use egui::{ColorImage, Context};
use std::{
    io,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};
use vello_cpu::Pixmap;

pub struct Asked {
    pub scene: Scenery,
    pub laid: Laid,
    pub time: f64,
    pub input: Input,
    /// The window is told once it is there.
    pub wakes: bool,
}

pub struct Drawer {
    asks: Sender<Asked>,
    drawn: Receiver<ColorImage>,
    pub is_busy: bool,
}

impl Drawer {
    /// It ends when this goes.
    pub fn new(ctx: &Context) -> io::Result<Self> {
        let ((asks, asked), (gives, drawn), ctx) = (channel::<Asked>(), channel(), ctx.clone());
        thread::Builder::new().name("backdrop".into()).spawn(move || {
            let mut hand = None;
            for asked in asked {
                if gives.send(draw(&mut hand, &asked)).is_err() {
                    return;
                }
                if asked.wakes {
                    ctx.request_repaint();
                }
            }
        })?;
        Ok(Self { asks, drawn, is_busy: false })
    }

    pub fn ask(&mut self, asked: Asked) {
        // One that is gone never says that it is done: the last picture stays.
        self.is_busy = self.asks.send(asked).is_ok();
    }

    pub fn take(&mut self) -> Option<ColorImage> {
        let picture = self.drawn.try_recv().ok()?;
        self.is_busy = false;
        Some(picture)
    }
}

/// What is kept from one picture to the next.
struct Hand {
    scene: Box<dyn Scene>,
    of: (Scenery, Page),
    pen: Pen,
    picture: Pixmap,
}

fn draw(hand: &mut Option<Hand>, asked: &Asked) -> ColorImage {
    let Laid { page, size: [wide, tall], scale, frame: [x, y, w, h], calm } = asked.laid;
    let of = (asked.scene, page);
    let before = hand.take().filter(|hand| hand.of == of);
    let mut now = before.unwrap_or_else(|| Hand {
        scene: asked.scene.scene(&page),
        of,
        pen: Pen::new(wide, tall),
        picture: Pixmap::new(wide, tall),
    });
    if (now.picture.width(), now.picture.height()) != (wide, tall) {
        (now.pen, now.picture) = (Pen::new(wide, tall), Pixmap::new(wide, tall));
    }
    let pen = &mut now.pen;
    pen.rect(&paint(page.paper, 1.0), 0.0, 0.0, wide.into(), tall.into());
    pen.scale(scale, scale);
    pen.save_at(x, y, 0.0, w / page.w, h / page.h);
    now.scene.draw(pen, asked.time, &asked.input);
    pen.restore();
    let [x, y, w, h] = calm;
    let stops = [(0.0, page.paper, 0.84), (0.55, page.paper, 0.68), (1.0, page.paper, 0.0)];
    pen.wash([x + w / 2.0, y + h / 2.0], [w * 0.72 + 28.0, h * 0.95 + 40.0], 0.0, 0.36, &stops);
    pen.finish(&mut now.picture);
    let image = image(&now.picture);
    *hand = Some(now);
    image
}

pub fn image(picture: &Pixmap) -> ColorImage {
    let size = [picture.width(), picture.height()].map(usize::from);
    ColorImage::from_rgba_premultiplied(size, picture.data_as_u8_slice())
}

/// A scene in small, as it begins. The finer ones are laid over themselves until their lines can be read.
pub fn small(scene: Scenery, page: &Page, [wide, tall]: [u16; 2]) -> ColorImage {
    let draws = |pen: &mut Pen| {
        pen.rect(&paint(page.paper, 1.0), 0.0, 0.0, page.w, page.h);
        scene.scene(page).draw(pen, 0.0, &Input::new(page));
    };
    let mut whole = super::pen::sheet(page.w, page.h, draws);
    // Halves, until the last step is less than one.
    while whole.wide() >= f64::from(wide) * 2.0 {
        whole = half(&whole);
    }
    let times = match scene {
        Scenery::Swell => 4,
        Scenery::Silk | Scenery::Dial | Scenery::Echoes => 2,
        _ => 1,
    };
    let (wide, tall) = (f64::from(wide), f64::from(tall));
    let tile = super::pen::sheet(wide, tall, |pen| {
        (0..times).for_each(|_| pen.fit(&whole, 0.0, 0.0, wide, tall));
    });
    image(&tile.0)
}

/// Each pixel is what four of them were.
fn half(sheet: &Sheet) -> Sheet {
    let (from, wide) = (sheet.0.data_as_u8_slice(), usize::from(sheet.0.width()));
    let (w, h) = (wide / 2, usize::from(sheet.0.height()) / 2);
    let mut pixels = Vec::with_capacity(w * h * 4);
    for (y, x) in (0..h).flat_map(|y| (0..w).map(move |x| (y, x))) {
        for part in 0..4 {
            let at = (y * 2 * wide + x * 2) * 4 + part;
            let sum: u32 = [at, at + 4, at + wide * 4, at + wide * 4 + 4].map(|at| u32::from(from[at])).iter().sum();
            pixels.push(((sum + 2) / 4) as u8);
        }
    }
    Sheet(Arc::new(Pixmap::from_parts(pixels, w as u16, h as u16, super::hue::PREMIXED)))
}
