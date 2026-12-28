//! Where a page is, and how large, is the affair of its browser.

use egui::ViewportInfo;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {}

impl Place {
    pub const fn now(_: Option<Self>, _: &ViewportInfo, _: f32) -> Option<Self> {
        None
    }
}
