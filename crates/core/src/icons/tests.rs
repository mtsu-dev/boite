use super::*;
use crate::words::data_url;
use std::{
    env,
    fs::{create_dir_all, remove_dir_all, write},
    process,
    sync::atomic::{AtomicU32, Ordering},
};

/// The bytes of an image that is no other's: its path ends them.
fn image_at(path: &str) -> Vec<u8> {
    let start: &[u8] = match path.rsplit_once('.').unwrap().1 {
        "svg" => b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        "ico" => b"\0\0\x01\0",
        _ => b"\x89PNG\r\n\x1a\n",
    };
    [start, path.as_bytes()].concat()
}

/// What stands for a folder with these files. An empty one is an image.
fn found(files: &[(&str, &str)]) -> Option<(ProjectIcon, Option<String>)> {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    let folder = env::temp_dir().join(format!("boite-icons-{}-{made}", process::id()));
    for (path, text) in files {
        let place = folder.join(path);
        create_dir_all(place.parent().unwrap()).unwrap();
        write(place, if text.is_empty() { image_at(path) } else { text.as_bytes().into() }).unwrap();
    }
    let found = find(&folder);
    remove_dir_all(folder).unwrap();
    found
}

#[test]
fn the_file_most_like_a_logo_is_the_image() {
    let page =
        "<html><head><link rel=\"mask-icon\" href=\"/mask.svg\"><link href=\"/brand/mark.png\" rel=\"icon\"></head>";
    let manifest =
        r#"{ "icons": [{ "src": "small.png", "sizes": "48x48" }, { "src": "big.png", "sizes": "512x512" }] }"#;
    // The first of each is the one.
    let cases: [&[(&str, &str)]; 11] = [
        &[("assets/logo.svg", ""), ("public/favicon.ico", "")],
        &[("logo.svg", ""), ("logo.png", "")],
        &[("public/logo.png", ""), ("static/logo.png", "")],
        &[("public/favicon.png", "")],
        &[("src-tauri/icons/128x128.png", ""), ("public/favicon.ico", "")],
        &[("logo.png", ""), ("src-tauri/icons/128x128.png", "")],
        &[("app/src/main/res/mipmap-hdpi/ic_launcher.png", "")],
        &[("public/brand/mark.png", ""), ("public/mask.svg", ""), ("index.html", page)],
        &[("big.png", ""), ("small.png", ""), ("site.webmanifest", manifest)],
        &[("media/mark.png", ""), ("package.json", r#"{ "icon": "media/mark.png" }"#)],
        &[("logo.png", ""), ("Cargo.toml", "[package]")],
    ];
    for files in cases {
        let path = files[0].0;
        let Some((ProjectIcon::Image { version }, image)) = found(files) else { panic!("{path}: no image") };
        let kind = mime(path.rsplit_once('.').unwrap().1);
        assert_eq!(image.unwrap(), data_url(kind, &image_at(path)), "{path}");
        assert_eq!(version, token::hash(image_at(path))[..12]);
    }
}

#[test]
fn what_is_no_image_or_too_large_stands_for_nothing() {
    assert_eq!(found(&[("logo.png", "not a png"), ("logo.svg", "no markup here"), ("logo.gif", "GIF89a")]), None);
    let of = |size: u64| format!("<svg>{}", " ".repeat(size as usize - 5));
    let Some((_, image)) = found(&[("logo.svg", &of(LARGEST + 1)), ("public/favicon.svg", &of(LARGEST))]) else {
        panic!("the smaller one is an image");
    };
    assert_eq!(image.unwrap(), data_url("image/svg+xml", of(LARGEST).as_bytes()));
    assert_eq!(found(&[("logo.svg", &of(LARGEST + 1))]), None);
}

#[test]
fn without_an_image_a_project_is_what_it_is_made_with() {
    type Files<'a> = &'a [(&'a str, &'a str)];
    let cases: [(Files, Option<&str>); 14] = [
        (&[("package.json", r#"{ "devDependencies": { "svelte": "5", "vite": "8" } }"#)], Some("svelte")),
        (&[("package.json", r#"{ "dependencies": { "react": "19", "react-dom": "19" } }"#)], Some("react")),
        (&[("package.json", r#"{ "dependencies": { "next": "16", "react": "19" } }"#)], Some("next")),
        (&[("package.json", r#"{ "dependencies": { "express": "5" } }"#)], Some("node")),
        (&[("package.json", r#"{ "dependencies": { "@sveltejs/kit": "3" } }"#), ("Cargo.toml", " ")], Some("svelte")),
        (&[("Cargo.toml", "[package]")], Some("rust")),
        (&[("go.mod", "module x")], Some("go")),
        (&[("pyproject.toml", "[project]")], Some("python")),
        (&[("pubspec.yaml", "dependencies:\n  flutter:\n")], Some("flutter")),
        (&[("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 6000")], Some("unity")),
        (&[("Game.uproject", "{}")], Some("unreal")),
        (&[("App.sln", " ")], Some("dotnet")),
        (&[("CMakeLists.txt", " ")], Some("cpp")),
        (&[("README.md", "# nothing")], None),
    ];
    for (files, expected) in cases {
        let icon = expected.map(|id| (ProjectIcon::Tech { id: id.into() }, None));
        assert_eq!(found(files), icon, "{files:?}");
    }
}
