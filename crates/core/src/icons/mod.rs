//! What stands for a project in the sidebar: a logo found in its folder, or else what the project is made with.

mod declared;

use crate::{files::mime, order, token, words};
use api::projects::ProjectIcon;
use std::{
    cmp::Reverse,
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

const LARGEST: u64 = 256 << 10;
/// The names that are read of one folder, at most.
const NAMES: usize = 2000;
/// Folders looked at for a file named like a logo, the likeliest first.
const FOLDERS: [&str; 36] = [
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
    "store",
    "fastlane/metadata/android/en-US/images",
    "web/static",
    "web/public",
    "frontend/public",
    "frontend/static",
    "client/public",
    "client/static",
    "site/static",
    "www",
];
/// Where some kinds of project have their icon.
const PLACES: [&str; 8] = [
    "src-tauri/icons/128x128.png",
    "src-tauri/icons/icon.png",
    "src-tauri/icons/32x32.png",
    "build/appicon.png",
    ".idea/icon.svg",
    ".idea/icon.png",
    "web/icons/Icon-512.png",
    "web/icons/Icon-192.png",
];
/// The icons of an Android app, the largest first.
const ANDROID: [&str; 2] = ["app/src/main/res", "android/app/src/main/res"];
const DENSITIES: [&str; 5] = ["xxxhdpi", "xxhdpi", "xhdpi", "hdpi", "mdpi"];
const LAUNCHERS: [&str; 3] = ["ic_launcher.png", "ic_launcher_round.png", "ic_launcher_foreground.png"];
/// From the best to the least.
const KINDS: [&str; 5] = ["svg", "png", "webp", "jpg", "ico"];

/// The icon of a folder. An image comes with its `data:` address.
pub fn find(root: &Path) -> Option<(ProjectIcon, Option<String>)> {
    if let Some((mime, bytes)) = image(root) {
        let icon = ProjectIcon::Image { version: token::hash(&bytes)[..12].into() };
        return Some((icon, Some(words::data_url(mime, &bytes))));
    }
    made_with(root).map(|id| (ProjectIcon::Tech { id: id.into() }, None))
}

/// The images there may be, each with how good it is: less is better.
#[derive(Default)]
struct Images {
    found: Vec<(usize, Reverse<u64>, PathBuf)>,
    known: HashSet<PathBuf>,
}

impl Images {
    /// A link could lead anywhere on the machine, so only a plain file is one.
    fn add(&mut self, path: PathBuf, rank: usize) {
        let plain = fs::symlink_metadata(&path).ok().filter(|metadata| metadata.is_file());
        let size = plain.map_or(0, |metadata| metadata.len());
        if kind(&path).is_some() && (1..=LARGEST).contains(&size) && self.known.insert(path.clone()) {
            self.found.push((rank, Reverse(size), path));
        }
    }
}

fn image(root: &Path) -> Option<(&'static str, Vec<u8>)> {
    let mut images = Images::default();
    for (place, folder) in FOLDERS.iter().enumerate() {
        for name in names(&root.join(folder)) {
            let path = root.join(folder).join(&name);
            if let (Some(rank), Some(kind)) = (rank(&name), kind(&path)) {
                images.add(path, rank * 1000 + kind * 100 + place);
            }
        }
    }
    // A logo is better than these, and they are better than what a browser shows on a tab.
    for (place, path) in PLACES.iter().enumerate() {
        images.add(root.join(path), 2500 + place);
    }
    for resources in ANDROID.map(|resources| root.join(resources)) {
        for (place, density) in DENSITIES.iter().enumerate() {
            let folder = resources.join(format!("mipmap-{density}"));
            LAUNCHERS.iter().for_each(|name| images.add(folder.join(name), 2600 + place));
        }
    }
    for (place, path) in declared::all(root).into_iter().enumerate() {
        images.add(path, 3000 + place);
    }
    order::by_key(&mut images.found, |image| (image.0, image.1));
    images.found.into_iter().find_map(|(.., path)| {
        let mime = mime(KINDS[kind(&path)?]);
        // It may have grown since.
        let bytes = fs::read(path).ok().filter(|bytes| bytes.len() as u64 <= LARGEST)?;
        looks_like(mime, &bytes).then_some((mime, bytes))
    })
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().take(NAMES);
    entries.map(|entry| entry.file_name().to_string_lossy().into()).collect()
}

fn kind(path: &Path) -> Option<usize> {
    let ending = path.extension()?.to_string_lossy().to_lowercase();
    KINDS.iter().position(|kind| *kind == if ending == "jpeg" { "jpg" } else { &ending })
}

/// How much a name is that of a logo: less is better.
fn rank(name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    let stem = name.rsplit_once('.').map_or(&*name, |(stem, _)| stem);
    Some(match stem {
        "logo" => 0,
        "app-icon" | "appicon" | "app_icon" | "icon" | "brand" | "logotype" => 2,
        "favicon" => 4,
        _ if stem.starts_with("logo") => 1,
        _ if stem.starts_with("icon") => 3,
        _ if ["favicon", "apple-touch-icon", "android-chrome"].iter().any(|name| stem.starts_with(name)) => 5,
        _ if stem.contains("logo") => 6,
        _ if stem.contains("icon") => 7,
        _ => return None,
    })
}

fn looks_like(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(b"\x89PNG"),
        "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
        "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        "image/x-icon" => bytes.starts_with(b"\0\0\x01\0"),
        _ => bytes
            .windows(5)
            .any(|five| five[..4].eq_ignore_ascii_case(b"<svg") && (five[4].is_ascii_whitespace() || five[4] == b'>')),
    }
}

/// What the packages of a project say it is made with, the first that it has.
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

/// The names are those the interface has a mark for: `TECH_ICON_IDS`.
fn made_with(root: &Path) -> Option<&'static str> {
    let has = |path: &str| root.join(path).exists();
    let any = |paths: &[&str]| paths.iter().any(|path| has(path));
    let names = names(root);
    let ends = |end: &str| names.iter().any(|name| name.to_lowercase().ends_with(end));
    let package = declared::json(&root.join("package.json")).unwrap_or_default();
    let uses = |(name, _): &&(&str, &str)| {
        ["dependencies", "devDependencies"].iter().any(|list| package[*list].get(name).is_some())
    };
    Some(match () {
        () if has("ProjectSettings/ProjectVersion.txt") => "unity",
        () if ends(".uproject") => "unreal",
        () if has("project.godot") => "godot",
        () if has("pubspec.yaml") => {
            let is_flutter = declared::small(&root.join("pubspec.yaml")).is_some_and(|text| text.contains("flutter"));
            if is_flutter { "flutter" } else { "dart" }
        }
        () if let Some((_, id)) = STACKS.iter().find(uses) => id,
        () if any(&["settings.gradle", "settings.gradle.kts"]) => "android",
        () if has("gradlew") && any(&["build.gradle", "build.gradle.kts"]) => "android",
        () if has("Package.swift") || ends(".xcodeproj") => "swift",
        () if has("Cargo.toml") => "rust",
        () if has("go.mod") => "go",
        () if any(&["pyproject.toml", "requirements.txt", "setup.py"]) => "python",
        () if ends(".sln") || ends(".csproj") => "dotnet",
        () if has("pom.xml") => "java",
        () if has("CMakeLists.txt") => "cpp",
        () if has("package.json") => "node",
        () => return None,
    })
}

#[cfg(test)]
mod tests;
