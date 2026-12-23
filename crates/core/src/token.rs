//! What is made at random and what stands for a content: ids, tokens and hashes. A token is a secret that says who
//! calls: whoever makes one gives it away once, and the journal keeps only its hash.

use sha2::{Digest, Sha256};

/// An id of `N` characters, its prefix among them.
pub fn id<const N: usize>(prefix: &str) -> String {
    String::from_utf8_lossy(&api::random::<N>(prefix)).into()
}

/// 320 bits, in as many letters as those of the Boite before this one.
pub fn new() -> String {
    id::<64>("")
}

/// What stands for a token wherever it is kept or compared. How long a comparison of hashes takes says nothing of the
/// token.
pub fn hash(token: impl AsRef<[u8]>) -> String {
    hex(Sha256::digest(token))
}

pub fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}
