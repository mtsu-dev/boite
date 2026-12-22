//! What stands for a project in the sidebar: a logo found in its folder, or else what the project is made with.

use crate::files::mime;
use api::projects::ProjectIcon;
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::Value;
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};

const LARGEST: u64 = 256 << 10;
/// Folders looked at for a file named like a logo, the likeliest first.
const FOLDERS: &[&str] = &[
    "",
    "public",
    "static",
    "assets",
    "docs",
    "images",
    "img",
    "media",
    "art",
    "web",
    "resources",
    "branding",
    ".github",
    "src",
    "src/assets",
    "src/app",
    "app",
    "static/img",
    "public/images",
    "public/img",
    "public/icons",
    "docs/assets",
    "docs/images",
    "assets/images",
    "assets/icons",
    "buildResources",
    "src-tauri/icons",
    "frontend/public",
    "client/public",
    "app/src/main/res/mipmap-xxxhdpi",
    "android/app/src/main/res/mipmap-xxxhdpi",
];
const KINDS: [&str; 6] = ["svg", "png", "webp", "jpg", "jpeg", "ico"];

/// The icon of a folder. An image comes with its `data:` address.
pub fn find(root: &Path) -> Option<(ProjectIcon, Option<String>)> {
    if let Some((mime, bytes)) = image(root) {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let icon = ProjectIcon::Image { version: format!("{:016x}", hasher.finish()) };
        return Some((icon, Some(format!("data:{mime};base64,{}", BASE64_STANDARD.encode(&bytes)))));
    }
    made_with(root).map(|id| (ProjectIcon::Tech { id: id.into() }, None))
}

fn image(root: &Path) -> Option<(&'static str, Vec<u8>)> {
    let mut found = vec![];
    for (place, folder) in FOLDERS.iter().enumerate() {
        for entry in fs::read_dir(root.join(folder)).into_iter().flatten().flatten().take(2000) {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let Some((stem, extension)) = name.rsplit_once('.') else { continue };
            let Some(kind) = KINDS.iter().position(|kind| *kind == extension) else { continue };
            let Some(rank) = rank(stem) else { continue };
            found.push(((rank, place, kind), mime(extension), entry.path()));
        }
    }
    found.sort();
    found.into_iter().find_map(|(_, mime, path)| {
        let metadata = path.metadata().ok()?;
        let bytes = (metadata.is_file() && metadata.len() <= LARGEST).then(|| fs::read(path).ok())??;
        looks_like(mime, &bytes).then_some((mime, bytes))
    })
}

/// How much a name is that of a logo: less is better.
fn rank(stem: &str) -> Option<u8> {
    Some(match stem {
        "logo" => 0,
        _ if stem.starts_with("logo") => 1,
        "app-icon" | "appicon" | "app_icon" | "icon" | "brand" | "logotype" | "ic_launcher" => 2,
        _ if stem.starts_with("icon") => 3,
        "favicon" => 4,
        _ if ["favicon", "apple-touch-icon", "android-chrome"].iter().any(|name| stem.starts_with(name)) => 5,
        _ if stem.contains("logo") => 6,
        _ => return None,
    })
}

fn looks_like(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(b"\x89PNG"),
        "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
        "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        "image/x-icon" => bytes.starts_with(b"\0\0\x01\0"),
        _ => bytes.windows(4).any(|four| four == b"<svg"),
    }
}

/// The names are those the interface has a mark for: `TECH_ICON_IDS`.
fn made_with(root: &Path) -> Option<&'static str> {
    let has = |path: &str| root.join(path).exists();
    let names: Vec<_> = fs::read_dir(root).ok()?.flatten().take(2000).map(|entry| entry.file_name()).collect();
    let ends = |end: &str| names.iter().any(|name| name.to_string_lossy().to_lowercase().ends_with(end));
    let package = fs::read(root.join("package.json")).ok();
    let package: Option<Value> = package.map(|text| serde_json::from_slice(&text).unwrap_or_default());
    let uses = |name: &&(&str, &str)| {
        package.as_ref().is_some_and(|package| {
            ["dependencies", "devDependencies"].iter().any(|list| package[*list].get(name.0).is_some())
        })
    };
    const STACKS: [(&str, &str); 8] = [
        ("electron", "electron"),
        ("next", "next"),
        ("nuxt", "nuxt"),
        ("@sveltejs/kit", "svelte"),
        ("svelte", "svelte"),
        ("@angular/core", "angular"),
        ("react-native", "react"),
        ("react", "react"),
    ];
    Some(match () {
        () if has("ProjectSettings/ProjectVersion.txt") => "unity",
        () if ends(".uproject") => "unreal",
        () if has("project.godot") => "godot",
        () if has("pubspec.yaml") => {
            let flutter = fs::read_to_string(root.join("pubspec.yaml")).is_ok_and(|text| text.contains("flutter"));
            if flutter { "flutter" } else { "dart" }
        }
        () if let Some((_, id)) = STACKS.iter().find(uses) => id,
        () if has("settings.gradle") || has("settings.gradle.kts") => "android",
        () if has("Package.swift") || ends(".xcodeproj") => "swift",
        () if has("Cargo.toml") => "rust",
        () if has("go.mod") => "go",
        () if has("pyproject.toml") || has("requirements.txt") || has("setup.py") => "python",
        () if ends(".sln") || ends(".csproj") => "dotnet",
        () if has("pom.xml") => "java",
        () if has("CMakeLists.txt") => "cpp",
        () if package.is_some() => "node",
        () => return None,
    })
}
