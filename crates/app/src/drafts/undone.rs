//! The pictures that went with a text, for when an undo brings that text back: the field of egui has the words alone.

use super::written::Written;
use crate::files::File;
use std::mem;

/// How many texts are remembered in each box.
const MOST: usize = 20;

pub(super) struct Past {
    text: String,
    pictures: Vec<File>,
}

impl Written {
    /// Remembers that the pictures that are here go with this text. Says whether they can come back: not while one of
    /// them is on its way to the core.
    pub fn remember(&mut self, text: &str) -> bool {
        let pictures = self.files.iter().filter(|file| file.is_picture).map(File::again);
        let Some(pictures) = pictures.collect::<Option<Vec<_>>>() else {
            return false;
        };
        self.undone.retain(|past| past.text != text);
        if self.undone.len() == MOST {
            self.undone.remove(0);
        }
        self.undone.push(Past { text: text.into(), pictures });
        true
    }

    /// Has the pictures of the text that is here again, if it is one of those. The other files stay.
    pub fn undo(&mut self) -> bool {
        let Some(past) = self.undone.iter().find(|past| past.text == self.text) else {
            return false;
        };
        let mut left = mem::take(&mut self.files);
        for picture in &past.pictures {
            let here = left.iter().position(|file| file.is_picture && file.is_same(picture));
            self.files.extend(here.map(|at| left.remove(at)).or_else(|| picture.again()));
        }
        self.files.extend(left.into_iter().filter(|file| !file.is_picture));
        self.joined = true;
        true
    }
}
