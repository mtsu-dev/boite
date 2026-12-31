//! Cargo builds the program again for a test of its own package only, and those that play it are in `boite-it`: this one
//! is named beside them, or they would play the program of before. It then leaves word, for `it/core/built.rs`, that the
//! program is the one of the sources. A filter meant for the others would pass over a test, so it is a plain `main`.

use std::{fs, path::Path};

fn main() {
    let program = Path::new(env!("CARGO_BIN_EXE_boite"));
    assert!(program.is_file(), "cargo did not make {}", program.display());
    fs::write(program.with_extension("built"), "Cargo found the program up to date at the date of this file.\n")
        .unwrap();
    // Whoever runs the tests of this package alone would think that those ran.
    println!("The tests that play the program are in `boite-it`: cargo it <filter>");
}
