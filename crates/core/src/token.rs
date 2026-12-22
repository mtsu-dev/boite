//! Tokens: secrets that say who calls. Whoever makes one gives it away once, and the journal keeps only its hash.

use sha2::{Digest, Sha256};

/// 260 bits.
pub fn new() -> String {
    String::from_utf8_lossy(&api::random::<52>("")).into()
}

/// What stands for a token wherever it is kept or compared. How long a comparison of hashes takes says nothing of the
/// token.
pub fn hash(token: impl AsRef<[u8]>) -> String {
    Sha256::digest(token).iter().map(|byte| format!("{byte:02x}")).collect()
}
