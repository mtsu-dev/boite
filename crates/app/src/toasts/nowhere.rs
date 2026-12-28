//! Why a path of an answer opened nothing: where it was looked for, the path whole, and a way to copy it. It goes by
//! itself after a while, and the next one takes its place.

/// How long it stays.
pub const LINGERS: f64 = 8.0;

#[derive(Debug)]
pub struct Nowhere {
    pub title: String,
    pub path: String,
    /// When it came on screen, and whether its path was copied since.
    pub since: Option<f64>,
    pub is_copied: bool,
}

impl Nowhere {
    pub const fn new(title: String, path: String) -> Self {
        Self { title, path, since: None, is_copied: false }
    }
}
