//! The films of `tests/films`, whose first second is red, the next one green and the last one blue. A computer that lacks
//! what reads them fails here, and says what it lacks.

use super::{Frame, Head, open};
use std::{env, fs, path::PathBuf, process};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn film(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/films").join(name)
}

/// Whether the picture has this colour at this place, where each side goes from 0 to 1.
fn has(frame: &Frame, place: [f64; 2], colour: [u8; 3]) -> bool {
    let [x, y] = [0, 1].map(|side| (place[side] * frame.size[side] as f64) as usize);
    let at = (y * frame.size[0] + x) * 4;
    let is_near = |nth: usize| frame.rgba[at + nth].abs_diff(colour[nth]) < 40;
    (0..3).all(is_near) && frame.rgba[at + 3] == 255
}

fn colour_at(second: f64) -> [u8; 3] {
    [RED, GREEN, BLUE][(second + 0.01) as usize]
}

/// Reads on to the end: each picture has the colour of its second, and comes after the one before.
fn all(reel: &mut dyn super::Reel, size: [usize; 2]) -> Vec<f64> {
    let mut seconds = Vec::new();
    while let Some(frame) = reel.next().unwrap() {
        assert_eq!((frame.size, frame.rgba.len()), (size, size[0] * size[1] * 4));
        assert!(has(&frame, [0.5, 0.5], colour_at(frame.at)), "at {} s", frame.at);
        assert!(seconds.last().is_none_or(|last| *last < frame.at), "{} s after {seconds:?}", frame.at);
        seconds.push(frame.at);
    }
    seconds
}

#[test]
fn a_film_is_read_from_its_beginning_and_from_a_second() {
    let (head, mut reel) = open(&film("colours.mp4"), 1000).unwrap();
    assert_eq!(head.size, [64, 48]);
    assert!((head.seconds - 3.0).abs() < 0.05, "{head:?}");
    let seconds = all(&mut *reel, [64, 48]);
    assert_eq!(seconds.len(), 30, "{seconds:?}");
    assert!(seconds[0] < 0.01 && (seconds[29] - 2.9).abs() < 0.01, "{seconds:?}");
    // It is at its end, and goes back.
    for (second, colour) in
        [(2.0, BLUE), (0.5, RED), (1.5, GREEN), (1.95, GREEN), (2.95, BLUE), (3.0, BLUE), (90.0, BLUE)]
    {
        reel.to(second).unwrap();
        let frame = reel.next().unwrap().unwrap();
        assert!(has(&frame, [0.5, 0.5], colour), "at {second} s, which gave {} s", frame.at);
        assert!(frame.at <= second + 0.01 && frame.at > second.min(3.0) - 0.11, "{second} s gave {} s", frame.at);
    }
    reel.to(2.0).unwrap();
    let left = all(&mut *reel, [64, 48]);
    assert_eq!(left.len(), 10, "{left:?}");
}

#[test]
fn a_larger_film_comes_smaller() {
    let (head, mut reel) = open(&film("colours.mp4"), 32).unwrap();
    assert_eq!(head.size, [64, 48], "it still says how large it is");
    assert_eq!(all(&mut *reel, [32, 24]).len(), 30);
}

#[test]
fn a_turned_film_is_seen_upright_and_with_square_points() {
    // It lies on its side, and each of its points is twice as wide as it is tall.
    for (most, size) in [(1000, [48, 128]), (64, [24, 64])] {
        let (head, mut reel) = open(&film("turned.mp4"), most).unwrap();
        assert_eq!(head.size, [48, 128]);
        let frame = reel.next().unwrap().unwrap();
        assert_eq!(frame.size, size);
        assert!(has(&frame, [0.5, 0.2], BLUE) && has(&frame, [0.5, 0.8], RED), "it is upside down, or on its side");
    }
}

#[test]
fn a_film_that_does_not_say_its_length_is_read() {
    // The other system reads no WebM.
    let names: &[&str] = if cfg!(target_os = "linux") { &["unsaid.mp4", "unsaid.webm"] } else { &["unsaid.mp4"] };
    for name in names {
        let (Head { seconds, .. }, mut reel) = open(&film(name), 1000).unwrap();
        assert!((seconds - 3.0).abs() < 0.05, "{name} says {seconds} s");
        assert_eq!(all(&mut *reel, [64, 48]).len(), 30, "{name}");
        reel.to(2.0).unwrap();
        assert!(has(&reel.next().unwrap().unwrap(), [0.5, 0.5], BLUE), "{name}");
    }
}

#[test]
fn a_film_that_is_left_or_broken_ends() {
    let (_, mut reel) = open(&film("colours.mp4"), 1000).unwrap();
    reel.next().unwrap();
    drop(reel);

    let folder = env::temp_dir().join(format!("boite-reel-{}", process::id()));
    fs::create_dir_all(&folder).unwrap();
    let whole = fs::read(film("colours.mp4")).unwrap();
    let half = &whole[..whole.len() / 2];
    for (name, bytes) in [("half.mp4", half), ("noise.mp4", &[7; 5000]), ("empty.mp4", &[])] {
        let path = folder.join(name);
        fs::write(&path, bytes).unwrap();
        let why = open(&path, 1000).map(|_| ()).expect_err(name);
        println!("{name}: {why}");
        assert!(!why.trim().is_empty(), "{name} says nothing");
    }
    // It begins well, and what is missing is only met on the way.
    let path = folder.join("cut.mp4");
    let whole = fs::read(film("unsaid.mp4")).unwrap();
    fs::write(&path, &whole[..whole.len() * 2 / 3]).unwrap();
    let count = open(&path, 1000)
        .map_or(0, |(_, mut reel)| (0..100).take_while(|_| matches!(reel.next(), Ok(Some(_)))).count());
    // macOS reads ahead, and drops what it has as soon as it meets the break: how much was given by then is luck.
    let least = if cfg!(target_os = "macos") { 0 } else { 5 };
    assert!((least..30).contains(&count), "{count}");

    assert!(open(&folder.join("none.mp4"), 1000).is_err());
    fs::remove_dir_all(&folder).unwrap();
}
