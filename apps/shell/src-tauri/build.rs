fn main() {
    // Since tauri-build 2.8 this also links the Windows resource, with the
    // Common Controls v6 manifest the native updater tests need, into the
    // library test executable.
    tauri_build::build();
    journal_schema();
}

/// The journal schema of the core this shell ships, which the updater compares
/// with a release's before offering it. scripts/ci/core-kind.ts says which core
/// that is, and scripts/ci/updater-manifest.ts writes the same number into each
/// release's latest.json.
fn journal_schema() {
    let root = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../..");
    let read = |name: &str| {
        let path = root.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    // A nightly writes its version into that file, and all of it in another form.
    let package: serde_json::Value = serde_json::from_str(&read("package.json")).unwrap_or_else(|e| panic!("package.json: {e}"));
    let core = package["boite"]["core"].as_str();
    let version = match core {
        Some("rust") => rust_journal(&read("crates/core/src/store/steps.rs")),
        Some("ts") => read("packages/core/src/journal/schema.ts").lines()
            .find_map(|line| line.strip_prefix("export const SCHEMA_VERSION = ")?.strip_suffix(';')?.parse::<u64>().ok())
            .expect("packages/core/src/journal/schema.ts: expected `export const SCHEMA_VERSION = <number>;`"),
        _ => panic!("package.json: boite.core is rust or ts, not {core:?}"),
    };
    println!("cargo:rustc-env=BOITE_JOURNAL_SCHEMA={version}");
    // Which core a shell without one beside it looks for in the repository (local_core/locate.rs).
    println!("cargo:rustc-env=BOITE_PACKED_CORE={}", core.unwrap_or_default());
}

/// `rustJournal` of scripts/ci/core-kind.ts.
fn rust_journal(store: &str) -> u64 {
    let steps = store.split_once("const STEPS: &[&str] = &[").and_then(|(_, rest)| rest.split_once("];"));
    let (steps, _) = steps.expect("crates/core/src/store/steps.rs: expected `const STEPS: &[&str] = &[...];`");
    1000 + steps.matches("include_str!(").count() as u64
}
