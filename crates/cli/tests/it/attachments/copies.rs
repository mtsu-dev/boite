//! The smaller copies of a picture that a conversation shows, and the addresses they are read at.

use super::emptied;
use crate::{
    core::{Core, Folder},
    workspace::{fetch, head},
};
use api::{
    MessageId, ThreadId,
    attachments::{Bytes, Read},
    messages::{Attachment, Kind, Role},
    threads::{self, ThreadParams},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{DynamicImage, GenericImageView, ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use std::io::Cursor;

/// A picture no format makes light: each point has a colour of its own.
fn photo(wide: u32, high: u32) -> String {
    let color = |x: u32, y: u32| {
        let [red, green, blue, _] = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(1_597_334_677)).to_be_bytes();
        Rgb([red, green, blue])
    };
    let mut bytes = Cursor::new(vec![]);
    DynamicImage::from(RgbImage::from_fn(wide, high, color)).write_to(&mut bytes, ImageFormat::Png).unwrap();
    BASE64_STANDARD.encode(bytes.into_inner())
}

fn picture(mime: &str, data: &str) -> Attachment {
    Attachment { kind: Kind::Image, mime_type: mime.into(), data: data.into(), name: Some("the street.png".into()) }
}

/// The picture of a message, read as `how` says.
async fn read(core: &Core, (thread, message): (ThreadId, MessageId), how: Value) -> Bytes {
    let mut asked = json!({ "threadId": thread, "messageId": message, "partIndex": 1 });
    asked.as_object_mut().unwrap().extend(how.as_object().unwrap().clone());
    core.ask::<Read>(asked).await
}

fn sides(bytes: &[u8]) -> (u32, u32) {
    image::load_from_memory(bytes).unwrap().dimensions()
}

#[tokio::test]
async fn a_picture_is_shown_smaller_than_it_is() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let (street, small) = (photo(1600, 900), photo(120, 60));
    let still = BASE64_STANDARD.encode(b"GIF89a\x01\x00\x01\x00\x00\x00\x00;");
    for (mime, data) in [("image/png", &street), ("image/png", &small), ("image/gif", &still)] {
        core.attach(thread, vec![picture(mime, data)], vec![]).await;
    }
    let said = core.said_by(Role::User, thread).await;
    let [of_street, of_small, of_still] = [0, 1, 2].map(|at| (thread, said[at]));

    let mut lighter = street.len();
    for (thumb, expected) in [(false, (1280, 720)), (true, (320, 180))] {
        let copy = read(&core, of_street, json!({ "display": true, "thumb": thumb })).await;
        assert_eq!((copy.mime_type.as_deref(), copy.url), (Some("image/jpeg"), None));
        assert_eq!(sides(&BASE64_STANDARD.decode(&copy.data).unwrap()), expected);
        assert!(copy.data.len() * 2 < lighter, "{} of {lighter}", copy.data.len());
        lighter = copy.data.len();
        let again = read(&core, of_street, json!({ "display": true, "thumb": thumb })).await;
        assert!(again.data == copy.data, "it is made once");
    }
    // What is asked for as it is comes as it is, and so does what is light or may move.
    assert!(read(&core, of_street, json!({})).await.data == street);
    for (of, data) in [(of_small, &small), (of_still, &still)] {
        assert!(&read(&core, of, json!({ "display": true })).await.data == data, "{of:?}");
    }

    let copy = read(&core, of_street, json!({ "display": true, "ticket": true })).await;
    let whole = read(&core, of_street, json!({ "ticket": true })).await;
    assert_eq!((&*copy.data, &*whole.data, whole.mime_type.as_deref()), ("", "", Some("image/png")));
    let (copy, whole) = (copy.url.unwrap(), whole.url.unwrap());
    assert_ne!(copy, whole);
    // It never changes, so a page that is drawn again asks for nothing.
    assert_eq!(head(&core.url, &copy, "cache-control"), "private, max-age=31536000, immutable");
    assert_eq!(head(&core.url, &copy, "content-type"), "image/jpeg");
    assert_eq!(head(&core.url, &whole, "content-disposition"), "attachment; filename*=UTF-8''the%20street.png");
    let again = read(&core, of_street, json!({ "display": true, "ticket": true })).await.url;
    assert_eq!(again.as_ref(), Some(&copy), "for as long as somebody asks");

    let other = core.thread(&folder).await.id;
    let foreign = json!({ "threadId": other, "messageId": of_street.1, "partIndex": 1, "display": true });
    core.refused::<Read>(foreign).await;
    core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
    core.stop().await;
    folder.journal().execute_batch("UPDATE trash SET at = 0; UPDATE timers SET at = 0").unwrap();
    let core = Core::start(&folder).await;
    emptied(&folder.data().join("files")).await;
    assert_eq!(fetch(&core.url, &copy, "").0, "404");
    core.stop().await;
}
