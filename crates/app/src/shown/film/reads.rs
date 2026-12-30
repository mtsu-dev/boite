//! The same films on each system.

use super::reel::{Frame, Head, Reel, open};
use std::path::PathBuf;

fn film(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/films").join(name)
}

/// Opens one, or says plainly that this computer cannot.
fn opened(name: &str, most: u32) -> Option<(Head, Box<dyn Reel>)> {
    open(&film(name), most).inspect_err(|why| eprintln!("NOT TESTED, no film is read here: {why}")).ok()
}

/// The colour of a point, by the part that is most of it.
fn colour(frame: &Frame, across: f64, down: f64) -> &'static str {
    let [x, y] = [across * frame.size[0] as f64, down * frame.size[1] as f64].map(|at| at as usize);
    let at = (y * frame.size[0] + x) * 4;
    match frame.rgba[at..at + 4] {
        [200..=255, 200..=255, 200..=255, 255] => "white",
        [150..=255, _, 0..80, 255] => "red",
        [_, 150..=255, 0..80, 255] => "green",
        [0..80, _, 150..=255, 255] => "blue",
        _ => "none",
    }
}

#[test]
fn a_film_gives_its_pictures_in_time() {
    let Some((head, mut reel)) = opened("clip.mp4", 4096) else { return };
    assert_eq!(head.size, [320, 180]);
    assert!((head.seconds - 3.0).abs() < 0.15, "{head:?}");
    let mut all = Vec::new();
    while let Some(frame) = reel.next().unwrap() {
        assert_eq!((frame.size, frame.rgba.len()), ([320, 180], 320 * 180 * 4));
        // The last line as the others: no padding is taken for a part of it.
        assert_eq!(colour(&frame, 0.5, 0.5), colour(&frame, 0.99, 0.999));
        all.push((frame.at, colour(&frame, 0.5, 0.5)));
    }
    assert_eq!(all.len(), 75, "{all:?}");
    assert!(all.is_sorted_by(|one, next| one.0 < next.0));
    let at = |second: f64| all.iter().rfind(|(at, _)| *at <= second).unwrap().1;
    assert_eq!([0.5, 1.5, 2.5].map(at), ["red", "green", "blue"]);

    // Back from its end, and to a place between two whole pictures.
    for (to, wanted) in [(2.0, "blue"), (0.55, "red"), (1.95, "green"), (60.0, "blue")] {
        reel.to(to).unwrap();
        let frame = reel.next().unwrap().unwrap();
        assert_eq!(colour(&frame, 0.5, 0.5), wanted, "at {to}");
        assert!(to > 3.0 || (0.0..=0.05).contains(&(to - frame.at)), "{} for {to}", frame.at);
    }
}

#[test]
fn a_film_comes_upright_and_no_larger_than_it_shows() {
    let Some((head, mut reel)) = opened("aside.mp4", 4096) else { return };
    let frame = reel.next().unwrap().unwrap();
    assert_eq!((head.size, frame.size), ([90, 200], [90, 200]));
    assert_eq!([0.1, 0.9].map(|down| colour(&frame, 0.5, down)), ["blue", "red"]);

    // Turned the other way, as a telephone that is held up writes it.
    let mut bytes = std::fs::read(film("aside.mp4")).unwrap();
    let table = bytes.windows(4).position(|name| name == b"tkhd").unwrap() + 44;
    let turns = [0, 1 << 16, 0, -1 << 16, 0, 0, 90 << 16, 0, 1 << 30].map(i32::to_be_bytes);
    bytes[table..table + 36].copy_from_slice(turns.as_flattened());
    let path = std::env::temp_dir().join(format!("boite-app-turned-{}.mp4", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let (head, mut reel) = open(&path, 4096).unwrap();
    let frame = reel.next().unwrap().unwrap();
    drop(reel);
    std::fs::remove_file(&path).unwrap();
    assert_eq!((head.size, frame.size), ([90, 200], [90, 200]));
    assert_eq!([0.1, 0.9].map(|down| colour(&frame, 0.5, down)), ["red", "blue"]);

    // Its 1080 lines are kept in 1088, and its last ones are white.
    for (most, wide) in [(4096, 1920), (640, 640)] {
        let Some((head, mut reel)) = opened("large.mp4", most) else { return };
        let frame = reel.next().unwrap().unwrap();
        assert_eq!(head.size, [1920, 1080]);
        assert!(frame.size[0].abs_diff(wide) <= 2, "{:?} for {most}", frame.size);
        assert_eq!([0.5, 0.95, 0.999].map(|down| colour(&frame, 0.5, down)), ["red", "red", "white"]);
    }

    // The last third of what this one keeps is not to be seen: it is green.
    for (most, size) in [(4096, [1280, 480]), (640, [640, 240])] {
        let Some((head, mut reel)) = opened("cut.mp4", most) else { return };
        let frame = reel.next().unwrap().unwrap();
        assert_eq!((head.size, frame.size), ([1280, 480], size));
        assert_eq!([0.45, 0.55, 0.999].map(|down| colour(&frame, 0.5, down)), ["red", "blue", "blue"]);
    }
}

#[test]
fn a_film_that_is_broken_says_so() {
    let path = std::env::temp_dir().join(format!("boite-app-broken-{}.mp4", std::process::id()));
    std::fs::write(&path, &std::fs::read(film("clip.mp4")).unwrap()[..900]).unwrap();
    let mut told = open(&path, 640).map(|(_, reel)| reel);
    // What has a head and no pictures may open: it ends, or says why.
    let mut given = 0;
    if let Ok(reel) = &mut told {
        while given < 40 && matches!(reel.next(), Ok(Some(_))) {
            given += 1;
        }
    }
    drop(told);
    std::fs::remove_file(&path).unwrap();
    assert!(given < 40, "it goes on without its pictures");
}
