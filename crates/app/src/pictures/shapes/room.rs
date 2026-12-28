//! How much memory a picture takes to be drawn. Each group that is seen through, cut or blurred is drawn on a layer of
//! its own, which can be 25 times as large as the picture, and all of those that are within one another are there at once.

use egui::Vec2;
use resvg::usvg::{Group, ImageKind, Node, NonZeroRect, Tree};

/// The most pixels that wait on layers at once: 400 MB.
const MOST: f64 = 100e6;
/// So many groups are looked at. A mask that many share is there for each of them.
const LOOKS: u32 = 1_000_000;

struct Reckoning {
    looks: u32,
    /// So many pixels are one of the units of the picture.
    by: f64,
    /// A layer goes no further.
    largest: f64,
}

/// Whether one can be drawn this much larger than it says, on so many pixels.
pub fn has(tree: &Tree, by: f32, pixels: Vec2) -> bool {
    let largest = f64::from(pixels.x) * f64::from(pixels.y) * 25.0;
    Reckoning { looks: LOOKS, by: f64::from(by), largest }.tree(tree).is_some_and(|all| all <= MOST)
}

impl Reckoning {
    /// The most that is there at once.
    fn tree(&mut self, tree: &Tree) -> Option<f64> {
        let mut most = self.group(tree.root())?;
        for pattern in tree.patterns() {
            // Its tile is as large as it says.
            let turned = pattern.transform().get_scale();
            let tile = area(pattern.rect()) * f64::from(turned.0) * f64::from(turned.1) * self.by * self.by;
            most = most.max(tile + self.group(pattern.root())?);
        }
        Some(most)
    }

    fn group(&mut self, group: &Group) -> Option<f64> {
        self.looks = self.looks.checked_sub(1)?;
        let mut within: f64 = 0.0;
        for node in group.children() {
            let one = match node {
                Node::Group(group) => self.group(group)?,
                Node::Text(text) => self.group(text.flattened())?,
                Node::Image(image) => match image.kind() {
                    // It has a scale of its own, which nobody says: each of its layers may be the largest.
                    ImageKind::SVG(tree) => {
                        let by = std::mem::replace(&mut self.by, 1e6);
                        let all = self.tree(tree)? + self.largest / 25.0;
                        self.by = by;
                        all
                    }
                    _ => 0.0,
                },
                Node::Path(_) => 0.0,
            };
            within = within.max(one);
        }
        if !group.should_isolate() {
            return Some(within);
        }
        let place = group.abs_layer_bounding_box().map_or(0.0, area);
        let layer = (place * self.by * self.by).min(self.largest);
        // What a filter makes at each of its steps is there until its end.
        let steps: usize = group.filters().iter().map(|filter| filter.primitives().len() + 1).sum();
        let mut all = within.max(layer * steps as f64);
        let mut mask = group.mask();
        while let Some(one) = mask {
            all = all.max(layer * 2.0 + self.group(one.root())?);
            mask = one.mask();
        }
        let mut clip = group.clip_path();
        while let Some(one) = clip {
            all = all.max(layer * 2.0 + self.group(one.root())?);
            clip = one.clip_path();
        }
        Some(layer + all)
    }
}

fn area(place: NonZeroRect) -> f64 {
    f64::from(place.width()) * f64::from(place.height())
}
