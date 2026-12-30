//! Gives the program its icon, which Windows shows in the task bar and beside its file, the version of the journal that
//! it writes: a release that reads less is no update, and whether its core is on another machine.

use std::{env, fs};

const STEPS: &str = "../core/src/store/steps.rs";

fn main() {
    println!("cargo:rerun-if-changed={STEPS}");
    println!("cargo:rustc-env=BOITE_JOURNAL={}", journal());
    // A window whose core is on another machine: a page of a browser, and that of a phone.
    println!("cargo:rustc-check-cfg=cfg(afar)");
    let is = |what: &str, name: &str| env::var(what).is_ok_and(|value| value == name);
    if is("CARGO_CFG_TARGET_ARCH", "wasm32") || is("CARGO_CFG_TARGET_OS", "android") {
        println!("cargo:rustc-cfg=afar");
    }
    // As `src/desk/brand.rs` tells them apart.
    println!("cargo:rerun-if-env-changed=BOITE_VERSION");
    let is_nightly = env::var("BOITE_VERSION").is_ok_and(|version| version.contains("-nightly."));
    let drawn = if is_nightly { "icons-nightly" } else { "icons-dev" };
    let icon = format!("../../apps/shell/src-tauri/{drawn}/icon.ico");
    println!("cargo:rerun-if-changed={icon}");
    #[cfg(windows)]
    if let Err(error) = winresource::WindowsResource::new().set_icon(&icon).compile() {
        println!("cargo:warning=the program has no icon: {error}");
    }
}

/// `rustJournal` of scripts/ci/core-kind.ts.
fn journal() -> usize {
    let file = fs::read_to_string(STEPS).expect("the steps of the journal are in the core");
    let steps = file.split_once("const STEPS: &[&str] = &[").and_then(|(_, rest)| rest.split_once("];"));
    let (steps, _) = steps.expect("expected `const STEPS: &[&str] = &[...];`");
    1000 + steps.matches("include_str!(").count()
}
