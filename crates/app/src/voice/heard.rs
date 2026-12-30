//! What a microphone gives, whichever system it is read from: sound, or why there is none.

use crate::texts::Text;

/// Sound of one voice, at the rate of its microphone.
pub struct Piece {
    pub rate: u32,
    pub samples: Vec<f32>,
}

/// Why there is no sound, or no more of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// This machine has none.
    Missing,
    /// The one that was chosen is not there.
    Away,
    /// Another program has it.
    Held,
    Denied,
    /// A page that anybody on the way could read has none.
    #[cfg_attr(not(target_arch = "wasm32"), expect(dead_code, reason = "a program is not read on its way"))]
    Open,
    /// It went away while it was heard.
    Unplugged,
    Failed,
}

impl Trouble {
    pub const fn text(self) -> Text {
        match self {
            Self::Missing => Text(
                "No microphone was found. Connect one and try again.",
                "Aucun micro trouvé. Branchez-en un et réessayez.",
            ),
            Self::Away => Text(
                "The selected microphone is unavailable. Choose another input.",
                "Le micro choisi est indisponible. Choisissez un autre micro.",
            ),
            Self::Open => Text(
                "This connection uses HTTP. Open Boite through HTTPS to speak.",
                "Cette connexion est en HTTP. Ouvrez Boite en HTTPS pour parler.",
            ),
            Self::Held => Text(
                "The microphone is unavailable. Check whether another app is using it.",
                "Le micro est indisponible. Vérifiez qu'une autre application ne l'utilise pas.",
            ),
            Self::Denied => Text(
                "Microphone permission was denied. Allow it in your system settings, then try again.",
                "L'accès au micro a été refusé. Autorisez-le dans les réglages du système, puis réessayez.",
            ),
            Self::Unplugged => Text(
                "The microphone was disconnected. Choose another input and try again.",
                "Le micro a été débranché. Choisissez un autre micro et réessayez.",
            ),
            Self::Failed => Text("Could not record audio. Try again.", "Enregistrement impossible. Réessayez."),
        }
    }
}
