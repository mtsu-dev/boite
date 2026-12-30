//! See `feed.rs`: nothing is installed here, so nothing is checked.

use super::{Why, release::Offer};
use std::path::Path;

pub const fn check(_: &Path, _: &Offer, _: &str, _: &str) -> Result<(), Why> {
    Err(Why::Unsigned)
}
