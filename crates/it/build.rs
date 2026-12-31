//! Says what the tests need to know of the program, which cargo tells only to the package that has it.

use std::{env, fs, path::Path};

fn main() {
    // The program is beside the folder `build` that this script has a place in.
    let out = env::var("OUT_DIR").unwrap();
    let made = Path::new(&out).ancestors().find(|folder| folder.ends_with("build")).unwrap().parent().unwrap();
    let program = made.join(format!("boite{}", env::consts::EXE_SUFFIX));
    println!("cargo::rustc-env=CARGO_BIN_EXE_boite={}", program.display());

    // `JOURNAL` of `boite_core::update`, counted as its own test counts it.
    let steps = "../core/src/store/steps.rs";
    let text = fs::read_to_string(steps).unwrap();
    let steps_only = text.split_once("const STEPS: &[&str] = &[").unwrap().1.split_once("];").unwrap().0;
    let journal = 1000 + steps_only.matches("include_str!(").count();
    fs::write(Path::new(&out).join("journal.rs"), format!("const JOURNAL: usize = {journal};\n")).unwrap();
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={steps}");
}
