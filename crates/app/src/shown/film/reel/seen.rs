//! The picture that a film shows at a second, for what can only read on from a place.

use std::{
    fs::File,
    path::{self, Path, PathBuf},
    time::Duration,
};

/// A film that gives nothing for this long gives nothing at all. A computer that is busy elsewhere takes over 5 seconds.
pub const PATIENCE: Duration = Duration::from_secs(20);
pub const SLOW: &str = "This film gave no picture for 20 seconds.";
/// Two times that are nearer than this are the same: each system rounds them its own way.
const NEAR: f64 = 0.0005;
/// How far before a second it is read from. A picture may stay for long, and past the last one nothing begins.
const BACK: [f64; 4] = [0.0, 1.0, 8.0, f64::INFINITY];

pub trait Source {
    type Shot;
    /// Has it read from this second on.
    fn from(&mut self, second: f64) -> Result<(), String>;
    /// The next picture with its second, or nothing at the end.
    fn read(&mut self) -> Result<Option<(f64, Self::Shot)>, String>;
}

/// A picture with its second, and the one that was read after it.
pub type Pair<T> = [Option<(f64, T)>; 2];

/// The picture that is seen at this second. The one after it had to be read to know.
pub fn seen<S: Source>(film: &mut S, second: f64) -> Result<Pair<S::Shot>, String> {
    let second = second.max(0.0);
    for back in BACK {
        let from = (second - back).max(0.0);
        film.from(from)?;
        let mut last = None;
        while let Some(shot) = film.read()? {
            if shot.0 <= second + NEAR {
                last = Some(shot);
            } else if last.is_some() || from == 0.0 {
                return Ok([last, Some(shot)]);
            } else {
                break;
            }
        }
        if last.is_some() {
            return Ok([last, None]);
        }
    }
    Ok([None, None])
}

/// The size a picture is drawn at: its longest side is `most` at the most.
pub fn within(size: [u32; 2], most: u32) -> [u32; 2] {
    let longest = size[0].max(size[1]);
    if longest <= most {
        return size;
    }
    size.map(|side| (f64::from(side) * f64::from(most) / f64::from(longest)).round().max(1.0) as u32)
}

/// The whole path of a film that is there and may be read. What the systems say of one that is not is no sentence.
pub fn whole(path: &Path) -> Result<PathBuf, String> {
    File::open(path).and_then(|_| path::absolute(path)).map_err(|why| format!("This film cannot be opened: {why}."))
}
