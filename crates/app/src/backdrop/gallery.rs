//! The scenes in small, for the page that offers them: drawn away from the frame the first time they are in view, and
//! let go with the page.

use super::{Page, Scenery, drawer};
use crate::{tasks, theme::Theme};
use egui::{ColorImage, Context, Id, TextureHandle, TextureOptions};
use std::sync::{
    Arc, Mutex,
    mpsc::{Receiver, channel},
};

/// Twice as many pixels as points.
pub const SIZE: [u16; 2] = [256, 174];

/// Those that came, in their order, and where the others come from.
struct Tiles {
    page: Page,
    there: Vec<TextureHandle>,
    drawn: Receiver<ColorImage>,
}

type Held = Option<Arc<Mutex<Tiles>>>;

impl Tiles {
    fn new(ctx: &Context, page: Page) -> Self {
        let ((gives, drawn), ctx) = (channel(), ctx.clone());
        let draws = tasks::Hand::new("scenes", move || {
            move |scene| {
                if gives.send(drawer::small(scene, &page, SIZE)).is_ok() {
                    ctx.request_repaint();
                }
            }
        });
        // It ends with the last of them.
        if let Ok(hand) = &draws {
            Scenery::ALL.into_iter().for_each(|scene| {
                hand.give(scene);
            });
        }
        Self { page, there: Vec::new(), drawn }
    }
}

/// The one of each scene that is there, in the colours of the window.
pub fn tiles(ctx: &Context, theme: &Theme) -> Vec<TextureHandle> {
    let page = Page::new(false, theme, theme.background);
    let held = ctx.data(|data| data.get_temp::<Held>(Id::NULL)).flatten();
    let held = held.filter(|held| held.lock().is_ok_and(|tiles| tiles.page == page)).unwrap_or_else(|| {
        let tiles = Arc::new(Mutex::new(Tiles::new(ctx, page)));
        ctx.data_mut(|data| data.insert_temp::<Held>(Id::NULL, Some(tiles.clone())));
        tiles
    });
    let Ok(mut tiles) = held.lock() else { return Vec::new() };
    while let Ok(image) = tiles.drawn.try_recv() {
        tiles.there.push(ctx.load_texture("scene", image, TextureOptions::LINEAR));
    }
    tiles.there.clone()
}

/// Lets them go, once the page is no longer in view.
pub fn leave(ctx: &Context) {
    ctx.data_mut(|data| data.remove_temp::<Held>(Id::NULL));
}
