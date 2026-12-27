//! The scenes a person can choose from, in the order they are offered in.

mod aqua;
mod chrome;
mod dial;
mod echoes;
mod lake;
mod memory;
mod neon;
mod park;
mod riviera;
mod silk;
mod swell;

use super::{Page, Scene};
use crate::texts::Text;
use serde::{Deserialize, Serialize};

/// What is behind a new conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scenery {
    Off,
    #[default]
    Random,
    Neon,
    Lake,
    Park,
    Silk,
    Dial,
    Swell,
    Chrome,
    Aqua,
    Memory,
    Riviera,
    Echoes,
}

impl Scenery {
    pub const ALL: [Self; 11] = [
        Self::Neon,
        Self::Lake,
        Self::Park,
        Self::Silk,
        Self::Dial,
        Self::Swell,
        Self::Chrome,
        Self::Aqua,
        Self::Memory,
        Self::Riviera,
        Self::Echoes,
    ];

    pub const fn name(self) -> Text {
        match self {
            Self::Off | Self::Random | Self::Neon => Text("Neon", "Néons"),
            Self::Lake => Text("Lake", "Lac"),
            Self::Park => Text("Park", "Pavés"),
            Self::Silk => Text("Silk", "Soie"),
            Self::Dial => Text("Dial", "Cadran"),
            Self::Swell => Text("Swell", "Houle"),
            Self::Chrome => Text("Chrome", "Chrome"),
            Self::Aqua => Text("Aqua", "Aqua"),
            Self::Memory => Text("Memory", "Mémoire"),
            Self::Riviera => Text("Riviera", "Riviera"),
            Self::Echoes => Text("Echoes", "Échos"),
        }
    }

    pub(super) fn scene(self, page: &Page) -> Box<dyn Scene> {
        match self {
            Self::Off | Self::Random | Self::Neon => neon::new(page),
            Self::Lake => lake::new(page),
            Self::Park => park::new(page),
            Self::Silk => silk::new(page),
            Self::Dial => dial::new(page),
            Self::Swell => swell::new(page),
            Self::Chrome => chrome::new(page),
            Self::Aqua => aqua::new(page),
            Self::Memory => memory::new(page),
            Self::Riviera => riviera::new(page),
            Self::Echoes => echoes::new(page),
        }
    }
}
