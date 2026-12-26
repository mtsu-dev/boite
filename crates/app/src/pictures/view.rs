//! How near a picture is looked at, and which part of it.

use egui::Vec2;

/// The nearest.
pub const MOST: f32 = 4.0;
/// How near two clicks go.
const TWICE: f32 = 2.0;

/// One is a picture that fits its stage; then how far its middle is from the middle of the stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub scale: f32,
    pub by: Vec2,
}

impl View {
    pub const FITTED: Self = Self { scale: 1.0, by: Vec2::ZERO };

    /// The same, never past the edges of a picture that is larger than its stage.
    pub fn bounded(self, fitted: Vec2, stage: Vec2) -> Self {
        let scale = self.scale.clamp(1.0, MOST);
        let most = ((fitted * scale - stage) / 2.0).max(Vec2::ZERO);
        Self { scale, by: self.by.clamp(-most, most) }
    }

    /// So near, with what is under this point left where it is.
    pub fn around(self, scale: f32, focus: Vec2) -> Self {
        let scale = scale.clamp(1.0, MOST);
        Self { scale, by: focus - (focus - self.by) * (scale / self.scale) }
    }

    /// Near where two clicks came, or all of it again.
    pub fn turned(self, focus: Vec2) -> Self {
        if self.scale > 1.0 { Self::FITTED } else { self.around(TWICE, focus) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let focus = vec2(120.0, -40.0);
        let near = View::FITTED.around(3.0, focus);
        assert_eq!((focus - near.by) / near.scale, focus);
        assert_eq!(near.turned(focus), View::FITTED);
        assert_eq!(View::FITTED.turned(focus).scale, 2.0);
    }

    #[test]
    fn a_picture_never_leaves_its_stage() {
        let (fitted, stage) = (vec2(400.0, 100.0), vec2(500.0, 300.0));
        let far = View { scale: 9.0, by: vec2(5000.0, 5000.0) }.bounded(fitted, stage);
        assert_eq!(far, View { scale: MOST, by: vec2(550.0, 50.0) });
        assert_eq!(View { scale: 0.2, by: vec2(9.0, 9.0) }.bounded(fitted, stage), View::FITTED);
    }
}
