//! What a page looks like: drawn into memory of ours, whose changes go to the window one after the other. The next
//! change waits until the window took the last one, and what changes meanwhile goes together.
#![allow(unsafe_code)]

use crate::say;
use gtk::cairo::{Context, Format, ImageSurface, Rectangle};
use memmap2::MmapMut;
use page::Said;
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use std::{fs::File, os::fd::AsRawFd};

pub struct Picture {
    page: u32,
    size: [u32; 2],
    /// What the page draws in, and what the window reads: the file, and the same as memory of ours. Written as a file,
    /// line by line, it took three times as long.
    drawn: Option<(ImageSurface, File, MmapMut)>,
    /// What changed since: left, top, right and bottom.
    changed: Option<[i32; 4]>,
    /// The window did not take the last one yet.
    waits: bool,
    /// The file of that one, once the page draws in another of another size: the window may have yet to open it.
    left: Option<File>,
}

impl Picture {
    pub const fn new(page: u32) -> Self {
        Self { page, size: [0; 2], drawn: None, changed: None, waits: false, left: None }
    }

    /// Where the page draws itself again, in this part of it.
    pub fn draws(&mut self, [wide, tall]: [i32; 2], parts: &[Rectangle]) -> Option<Context> {
        let size = [wide, tall].map(|side| side.max(1) as u32);
        if self.drawn.is_none() || self.size != size {
            let drawn = ImageSurface::create(Format::Rgb24, wide.max(1), tall.max(1)).ok()?;
            let shared = File::from(memfd_create("boite-page", MemfdFlags::CLOEXEC).ok()?);
            ftruncate(&shared, u64::from(size[0]) * u64::from(size[1]) * 4).ok()?;
            // SAFETY: the file is ours and keeps its length, and the window only reads it, between a picture that we
            // hand over and the moment when it says that it took it. We write outside of that alone.
            let points = unsafe { MmapMut::map_mut(&shared) }.ok()?;
            let old = self.drawn.replace((drawn, shared, points));
            if self.waits && self.left.is_none() {
                self.left = old.map(|(_, file, _)| file);
            }
            // What changed in the old one may lie outside of this one, which is drawn whole.
            (self.size, self.changed) = (size, None);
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
        (self.waits, self.left) = (false, None);
        self.send();
    }

    /// Hands over what changed.
    pub fn send(&mut self) {
        let Some((drawn, shared, seen)) = self.drawn.as_mut().filter(|_| !self.waits) else { return };
        let Some([left, top, right, bottom]) = self.changed.take().filter(|at| at[0] < at[2] && at[1] < at[3]) else {
            return;
        };
        let (line, wide) = (drawn.stride() as usize, self.size[0] as usize * 4);
        let Ok(points) = drawn.data() else { return };
        let (from, until) = (left as usize * 4, right as usize * 4);
        for row in top as usize..bottom as usize {
            seen[row * wide + from..row * wide + until].copy_from_slice(&points[row * line + from..row * line + until]);
        }
        self.waits = true;
        let at = [left, top, right - left, bottom - top].map(|side| side as u32);
        say(self.page, &Said::Drawn { size: self.size, file: shared.as_raw_fd(), at });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_page_that_shrinks_waits_for_the_window_to_open_the_file_before() {
        crate::WINDOW.get_or_init(|| File::create("/dev/null").unwrap());
        let mut picture = Picture::new(1);
        let draw = |side: i32, picture: &mut Picture| {
            let whole = Rectangle::new(0.0, 0.0, side.into(), side.into());
            assert!(picture.draws([side; 2], &[whole]).is_some());
        };
        draw(8, &mut picture);
        picture.send();
        let handed = picture.drawn.as_ref().unwrap().1.as_raw_fd();
        // It draws all of the large one again, and is small before the window took anything.
        draw(8, &mut picture);
        draw(4, &mut picture);
        let size = || fs::metadata(format!("/proc/self/fd/{handed}")).unwrap().len();
        assert_eq!(size(), 8 * 8 * 4, "the window may have yet to open it");
        picture.took();
        assert!(picture.waits && picture.changed.is_none(), "the small one is handed over");
    }
}
