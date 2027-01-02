use super::*;
use api::messages::Kind;
use image::{GenericImageView as _, Rgba, RgbaImage};

/// One that is hard to press: each square of it has its own color, and lets this much through.
fn noisy(width: u32, height: u32, square: u32, seen: u8) -> DynamicImage {
    let mut last = 0x9e37_79b9_u32;
    let colors: Vec<_> = std::iter::repeat_with(|| {
        last ^= last << 13;
        last ^= last >> 17;
        last ^= last << 5;
        last.to_le_bytes()
    })
    .take((width.div_ceil(square) * height.div_ceil(square)) as usize)
    .collect();
    let at = |x: u32, y: u32| colors[(y / square * width.div_ceil(square) + x / square) as usize];
    RgbaImage::from_fn(width, height, |x, y| {
        let [red, green, blue, _] = at(x, y);
        Rgba([red, green, blue, seen])
    })
    .into()
}

/// It waited for the pictures of others, and a window that closed meanwhile left nothing of it.
#[test]
fn a_file_that_is_no_picture_does_not_wait_for_those_that_are() {
    let held: Vec<_> = LANES.iter().map(|lane| lane.lock()).collect();
    let (says, made) = std::sync::mpsc::channel();
    std::thread::spawn(move || says.send(alone(b"The plan").is_none()));
    assert_eq!(made.recv_timeout(std::time::Duration::from_secs(5)), Ok(true));
    drop(held);
}

fn sides(bytes: &[u8]) -> (u32, u32) {
    image::load_from_memory(bytes).unwrap().dimensions()
}

fn file(picture: &DynamicImage) -> Arc<Attachment> {
    let Made { bytes, format } = png(picture).unwrap();
    let (mime_type, data) = (format.to_mime_type().into(), BASE64_STANDARD.encode(bytes));
    Arc::new(Attachment { kind: Kind::Image, mime_type, data, name: Some("shot.png".into()) })
}

#[test]
fn a_picture_that_is_light_goes_as_it_is() {
    let small = png(&noisy(300, 200, 1, u8::MAX)).unwrap();
    assert!(small.bytes.len() < LIGHT);
    assert_eq!(alone(&small.bytes), None);
    // What is no picture, or is broken, is not ours to change.
    assert_eq!(alone(b"no picture"), None);
    assert_eq!(alone(&small.bytes[..200]), None);
    // This one says that it is as large as a wall, and nobody makes room for it.
    let sides = [60_000_u32.to_be_bytes(); 2].concat();
    let wall = [&small.bytes[..16], &sides, &small.bytes[24..]].concat();
    assert_eq!(alone(&wall), None);
}

#[test]
fn a_picture_that_breaks_what_reads_it_is_nothing() {
    assert!((0..4).all(|_| in_turn::<()>(|| panic!("it is made wrong")).is_none()));
    assert_eq!(in_turn(|| Some(1)), Some(1));
}

#[test]
fn a_large_picture_fits_what_an_agent_is_given() {
    let large = png(&noisy(3000, 1500, 8, u8::MAX)).unwrap();
    let made = alone(&large.bytes).unwrap();
    assert_eq!(sides(&made.bytes), (2000, 1000));
    // The same that was copied, and is in no format yet.
    assert_eq!(sides(&copied(noisy(1500, 3000, 8, u8::MAX)).unwrap().bytes), (1000, 2000));
    // One that is heavy and not large keeps its size.
    let heavy = copied(noisy(900, 600, 1, u8::MAX)).unwrap();
    assert_eq!((heavy.format, sides(&heavy.bytes)), (ImageFormat::Jpeg, (900, 600)));
    let screen = copied(DynamicImage::from(RgbaImage::from_pixel(900, 600, Rgba([9, 9, 9, 255])))).unwrap();
    assert_eq!(screen.format, ImageFormat::Png);
}

/// It went to the agent as a file, which no agent looks at.
#[test]
fn a_picture_that_waits_on_the_disk_can_be_opened_again() {
    let wall = noisy(4200, 4200, 1, u8::MAX);
    assert!(wall.as_bytes().len() > MOST);
    let bytes = at_once(&wall).unwrap();
    assert!(bytes.len() <= MOST);
    assert_eq!(sides(&bytes), (2000, 2000));
    assert!(alone(&bytes).is_some());
}

#[test]
fn a_picture_keeps_its_holes_and_the_way_it_is_held() {
    let holed = copied(noisy(2400, 1200, 40, 100)).unwrap();
    assert_eq!((holed.format, sides(&holed.bytes)), (ImageFormat::Png, (2000, 1000)));
    assert!(super::holed(&image::load_from_memory(&holed.bytes).unwrap()));
    // On white where it has to lose them.
    let black = DynamicImage::from(RgbaImage::from_pixel(8, 8, Rgba([0, 0, 0, 0])));
    let flat = image::load_from_memory(&jpeg(&black, 90).unwrap().bytes).unwrap();
    assert!(flat.to_rgb8().pixels().all(|point| point.0.iter().all(|ink| *ink > 250)));
    // A photo that says that it lies on its side stands up.
    let photo = jpeg(&noisy(2400, 1200, 8, u8::MAX), 90).unwrap().bytes;
    let says = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let length = (says.len() as u16 + 2).to_be_bytes();
    let photo = [&photo[..2], b"\xff\xe1", &length, says, &photo[2..]].concat();
    assert_eq!(sides(&alone(&photo).unwrap().bytes), (1000, 2000));
}

#[test]
fn a_picture_that_moves_stays_as_it_is() {
    let mut gif = Cursor::new(Vec::new());
    noisy(2100, 1000, 1, u8::MAX).to_rgba8().write_to(&mut gif, ImageFormat::Gif).unwrap();
    assert_eq!(alone(&gif.into_inner()), None);
}

#[test]
fn a_name_says_what_the_picture_became() {
    assert_eq!(renamed("My.shot.png", ImageFormat::Jpeg), "My.shot.jpg");
    assert_eq!(renamed("photo", ImageFormat::Png), "photo.png");
    assert_eq!(renamed(".png", ImageFormat::Jpeg), ".png.jpg");
}

#[test]
fn each_has_an_even_share_once_the_light_ones_left_theirs() {
    assert_eq!(share(vec![1, 9, 9], 11), 5);
    assert_eq!(share(vec![4, 4, 4], 9), 3);
    assert_eq!(share(vec![1, 2, 3], 6), u64::MAX);
    assert_eq!(share(vec![5], 0), 0);
}

#[test]
fn those_of_a_box_fit_together_and_the_light_ones_stay() {
    let (light, heavy) = (file(&noisy(60, 40, 1, u8::MAX)), file(&noisy(1600, 900, 2, u8::MAX)));
    let held = |number, came: &Arc<Attachment>| Held { number, weight: weight(&came.data), came: came.clone() };
    let room = weight(&light.data) + weight(&heavy.data);
    let made = together(vec![held(1, &heavy), held(2, &light), held(3, &heavy)], room);
    let [(1, Some(first)), (2, None), (3, Some(last))] = &made[..] else { panic!("{:?}", made.len()) };
    assert!(weight(&first.data) + weight(&last.data) + weight(&light.data) <= room);
    assert_eq!((&*first.mime_type, first.name.as_deref()), ("image/jpeg", Some("shot.jpg")));
    // There is room for all as they are.
    let all = together(vec![held(1, &heavy), held(2, &light)], room);
    assert!(all.iter().all(|(_, made)| made.is_none()));
    // There is none for any: each is as light as it can be, and its words can still be read.
    let [(1, Some(least))] = &together(vec![held(1, &heavy)], 10)[..] else { panic!("it stayed as it was") };
    assert_eq!(sides(&BASE64_STANDARD.decode(&least.data).unwrap()), (1280, 720));
}
