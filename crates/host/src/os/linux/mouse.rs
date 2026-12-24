//! The mouse of a display that draws in memory, and what is on the screen around it.

use super::view::colors;
use crate::{
    desktop::{Area, Motion},
    windows::Picture,
};
use anyhow::{Context, Result};
use std::os::unix::net::UnixStream;
use x11rb::{
    connection::{Connection as _, RequestConnection as _},
    image::Image,
    protocol::{
        xfixes::{self, ConnectionExt as _, GetCursorImageReply},
        xproto::{BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, MOTION_NOTIFY_EVENT, Screen},
        xtest::{self, ConnectionExt as _},
    },
    rust_connection::{DefaultStream, RustConnection},
};

/// The left one and the right one.
const BUTTONS: [u8; 2] = [1, 3];
const UPWARDS: u8 = 4;
const DOWNWARDS: u8 = 5;

/// A mouse that somebody holds. Its buttons go up when they let go.
pub struct Mouse {
    x: RustConnection,
    screen: Screen,
    down: [bool; 2],
}

impl Mouse {
    /// The mouse of a display such as `:3`, whose key is `cookie`.
    pub fn take(display: &str, cookie: Vec<u8>) -> Result<Self> {
        let stream = UnixStream::connect(format!("/tmp/.X11-unix/X{}", display.trim_start_matches(':')))?;
        let (stream, _) = DefaultStream::from_unix_stream(stream)?;
        let key = b"MIT-MAGIC-COOKIE-1".to_vec();
        let x = RustConnection::connect_to_stream_with_auth_info(stream, 0, key, cookie)?;
        for name in [xtest::X11_EXTENSION_NAME, xfixes::X11_EXTENSION_NAME] {
            x.extension_information(name)?.with_context(|| format!("this X server has no {name}"))?;
        }
        x.xfixes_query_version(4, 0)?.reply()?;
        let screen = x.setup().roots.first().context("this X server has no screen")?.clone();
        Ok(Self { x, screen, down: [false; 2] })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.screen.width_in_pixels.into(), self.screen.height_in_pixels.into())
    }

    pub fn at(&self) -> Result<(i32, i32)> {
        let known = self.x.query_pointer(self.screen.root)?.reply()?;
        Ok((known.root_x.into(), known.root_y.into()))
    }

    pub fn go(&mut self, motion: Motion) -> Result<()> {
        self.send(MOTION_NOTIFY_EVENT, 0, motion.to)?;
        for (button, is_down) in motion.down.into_iter().enumerate() {
            self.press(button, is_down)?;
        }
        let wheel = if motion.notches > 0 { UPWARDS } else { DOWNWARDS };
        for _ in 0..motion.notches.unsigned_abs() {
            self.send(BUTTON_PRESS_EVENT, wheel, (0, 0))?;
            self.send(BUTTON_RELEASE_EVENT, wheel, (0, 0))?;
        }
        Ok(())
    }

    fn press(&mut self, button: usize, is_down: bool) -> Result<()> {
        if self.down[button] == is_down {
            return Ok(());
        }
        // One of which nobody knows whether it went down is one to let go of.
        self.down[button] = true;
        self.send(if is_down { BUTTON_PRESS_EVENT } else { BUTTON_RELEASE_EVENT }, BUTTONS[button], (0, 0))?;
        self.down[button] = is_down;
        Ok(())
    }

    fn send(&self, kind: u8, button: u8, (x, y): (i32, i32)) -> Result<()> {
        let sent = self.x.xtest_fake_input(kind, button, 0, self.screen.root, x as i16, y as i16, 0)?;
        Ok(sent.check()?)
    }

    /// What is on a part of the screen, with the mouse over it as a person sees it.
    pub fn sees(&self, area: Area) -> Result<Picture> {
        let Area { x, y, width, height } = area;
        let (across, down) = (u16::try_from(width)?, u16::try_from(height)?);
        let (image, _) = Image::get(&self.x, self.screen.root, x.try_into()?, y.try_into()?, across, down)?;
        let pixels = colors(&self.x, &image, self.screen.root_visual).context("its colors cannot be read")?;
        let mut picture = Picture { width: across.into(), height: down.into(), pixels };
        draw(&mut picture, area, &self.x.xfixes_get_cursor_image()?.reply()?);
        Ok(picture)
    }
}

impl Drop for Mouse {
    fn drop(&mut self) {
        // Without its server there is none to let go of.
        let _ = (0..BUTTONS.len()).try_for_each(|button| self.press(button, false));
    }
}

/// The colors of a cursor are less by as much of what is under it as shows through.
fn draw(picture: &mut Picture, area: Area, cursor: &GetCursorImageReply) {
    let left = i32::from(cursor.x) - i32::from(cursor.xhot) - area.x;
    let top = i32::from(cursor.y) - i32::from(cursor.yhot) - area.y;
    let across = i32::from(cursor.width).max(1);
    for (place, color) in (0..).zip(&cursor.cursor_image) {
        let (x, y) = (left + place % across, top + place / across);
        if !(0..area.width).contains(&x) || !(0..area.height).contains(&y) {
            continue;
        }
        let [blue, green, red, whole] = color.to_le_bytes();
        let at = (y * area.width + x) as usize * 3;
        for (under, over) in picture.pixels[at..at + 3].iter_mut().zip([red, green, blue]) {
            let through = (u32::from(*under) * u32::from(255 - whole) + 127) / 255;
            *under = over.saturating_add(through as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_is_drawn_where_it_points() {
        let area = Area { x: 10, y: 10, width: 3, height: 2 };
        let mut picture = Picture { width: 3, height: 2, pixels: vec![100; 18] };
        // Its hot point is the second pixel of the second row. One is red, one half of a grey, and one clear.
        let cursor = GetCursorImageReply {
            x: 12,
            y: 11,
            width: 2,
            height: 2,
            xhot: 1,
            yhot: 1,
            cursor_image: vec![0xffff_0000, 0, 0x8040_4040, 0],
            ..Default::default()
        };
        draw(&mut picture, area, &cursor);
        let rows: Vec<_> = picture.pixels.chunks(9).collect();
        assert_eq!(rows[0], [100, 100, 100, 255, 0, 0, 100, 100, 100]);
        assert_eq!(rows[1], [100, 100, 100, 114, 114, 114, 100, 100, 100]);

        // Most of this one is outside.
        let aside = GetCursorImageReply { x: 10, y: 10, ..cursor };
        draw(&mut picture, area, &aside);
        assert_eq!(picture.pixels[..3], [100; 3], "what is there is clear");
    }
}
