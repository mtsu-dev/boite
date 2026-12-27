//! What a page looks like: drawn into memory of ours, whose changes go to the window one after the other. The next
//! change waits until the window took the last one, and what changes meanwhile goes together.

use crate::say;
use gtk::cairo::{Context, Format, ImageSurface, Rectangle};
use page::Said;
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use std::{
    fs::File,
    os::{fd::AsRawFd, unix::fs::FileExt},
};

pub struct Picture {
    page: u32,
    size: [u32; 2],
    drawn: Option<(ImageSurface, File)>,
    /// What changed since: left, top, right and bottom.
    changed: Option<[i32; 4]>,
    /// The window did not take the last one yet.
    waits: bool,
}

impl Picture {
    pub const fn new(page: u32) -> Self {
        Self { page, size: [0; 2], drawn: None, changed: None, waits: false }
    }

    /// Where the page draws itself again, in this part of it.
    pub fn draws(&mut self, [wide, tall]: [i32; 2], parts: &[Rectangle]) -> Option<Context> {
        let size = [wide, tall].map(|side| side.max(1) as u32);
        if self.drawn.is_none() || self.size != size {
            let drawn = ImageSurface::create(Format::Rgb24, wide.max(1), tall.max(1)).ok()?;
            let shared = File::from(memfd_create("boite-page", MemfdFlags::CLOEXEC).ok()?);
            ftruncate(&shared, u64::from(size[0]) * u64::from(size[1]) * 4).ok()?;
            (self.drawn, self.size) = (Some((drawn, shared)), size);
        }
        let context = Context::new(&self.drawn.as_ref()?.0).ok()?;
        for part in parts {
            context.rectangle(part.x(), part.y(), part.width(), part.height());
            let sides = [part.x(), part.y(), part.x() + part.width(), part.y() + part.height()];
            let [left, top, right, bottom] = [sides[0].floor(), sides[1].floor(), sides[2].ceil(), sides[3].ceil()];
            let part = [left.max(0.0), top.max(0.0), right.min(wide.into()), bottom.min(tall.into())];
            let part = part.map(|side| side as i32);
            self.changed = Some(self.changed.map_or(part, |old| {
                [old[0].min(part[0]), old[1].min(part[1]), old[2].max(part[2]), old[3].max(part[3])]
            }));
        }
        context.clip();
        Some(context)
    }

    pub fn took(&mut self) {
        self.waits = false;
        self.send();
    }

    /// Hands over what changed.
    pub fn send(&mut self) {
        let Some((drawn, shared)) = self.drawn.as_mut().filter(|_| !self.waits) else { return };
        let Some([left, top, right, bottom]) = self.changed.take().filter(|at| at[0] < at[2] && at[1] < at[3]) else {
            return;
        };
        let (line, wide) = (drawn.stride() as usize, self.size[0] as usize * 4);
        let Ok(points) = drawn.data() else { return };
        let (from, until) = (left as usize * 4, right as usize * 4);
        for row in top as usize..bottom as usize {
            let _ = shared.write_all_at(&points[row * line + from..row * line + until], (row * wide + from) as u64);
        }
        self.waits = true;
        let at = [left, top, right - left, bottom - top].map(|side| side as u32);
        say(self.page, &Said::Drawn { size: self.size, file: shared.as_raw_fd(), at });
    }
}
