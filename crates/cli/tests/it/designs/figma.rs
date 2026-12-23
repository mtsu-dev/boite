//! What Figma draws: a file it saved, what its servers say of one, and what was copied there.

use super::{made, params};
use crate::{
    core::{Core, Folder},
    installs::zip,
    internet::Internet,
};
use api::designs::{Device, Get, Import};
use base64::prelude::{BASE64_STANDARD, Engine};
use flate2::{Compression, write::DeflateEncoder};
use serde_json::json;
use std::{fs, io::Write};

/// Writes Kiwi, the binary form of a message.
#[derive(Default)]
struct Kiwi(Vec<u8>);

impl Kiwi {
    fn number(&mut self, mut number: u32) -> &mut Self {
        while number > 127 {
            self.0.push(number as u8 | 128);
            number >>= 7;
        }
        self.0.push(number as u8);
        self
    }

    fn numbers(&mut self, numbers: &[u32]) -> &mut Self {
        numbers.iter().fold(self, |kiwi, number| kiwi.number(*number))
    }

    fn float(&mut self, number: f32) -> &mut Self {
        if number == 0.0 {
            self.0.push(0);
        } else {
            self.0.extend(number.to_bits().rotate_left(9).to_le_bytes());
        }
        self
    }

    fn text(&mut self, text: &str) -> &mut Self {
        self.0.extend([text.as_bytes(), &[0]].concat());
        self
    }

    /// A shape, as `name:kind`, and its fields as `name:type`, with `*` for a list.
    fn shape(&mut self, name: &str, kind: u8, fields: &str) -> &mut Self {
        let fields: Vec<_> = fields.split(' ').collect();
        self.text(name).0.push(kind);
        self.number(fields.len() as u32);
        for (tag, field) in (1..).zip(fields) {
            let (name, is) = field.split_once(':').unwrap();
            let number: i32 = is.trim_end_matches('*').parse().unwrap();
            self.text(name).number(((number << 1) ^ (number >> 31)) as u32).0.push(u8::from(is.ends_with('*')));
            self.number(tag);
        }
        self
    }

    fn packed(&self) -> Vec<u8> {
        let mut packed = DeflateEncoder::new(vec![], Compression::default());
        packed.write_all(&self.0).unwrap();
        packed.finish().unwrap()
    }
}

/// A page with one screen, which has a headline and a picture under each other.
fn canvas() -> Vec<u8> {
    let (mut shapes, mut message) = (Kiwi::default(), Kiwi::default());
    shapes.number(9);
    shapes.shape("GUID", 1, "sessionID:-4 localID:-4").shape("ParentIndex", 1, "guid:0 position:-6");
    shapes.shape("Vector", 1, "x:-5 y:-5").shape("Color", 1, "r:-5 g:-5 b:-5 a:-5").shape("Image", 2, "hash:-2*");
    shapes.shape("Paint", 2, "type:-6 color:3 opacity:-5 image:4").shape("TextData", 2, "characters:-6");
    let node =
        "guid:0 parentIndex:1 type:-6 name:-6 size:2 stackMode:-6 stackSpacing:-5 fillPaints:5* textData:6 fontSize:-5";
    shapes.shape("NodeChange", 2, node).shape("Message", 2, "nodeChanges:7*");

    message.numbers(&[1, 5]);
    message.numbers(&[1, 0, 0, 3]).text("DOCUMENT").number(0);
    message.numbers(&[1, 0, 1, 2, 0, 0]).text("!").number(3).text("CANVAS").number(4).text("Page 1").number(0);
    // The last of the screen comes first in the file.
    message.numbers(&[1, 1, 4, 2, 1, 2]).text("b").number(3).text("ROUNDED_RECTANGLE").number(4).text("Photo");
    message.numbers(&[8, 1, 1]).text("IMAGE").numbers(&[4, 1, 2]).0.extend(b"\xab\xcd\0\0\0");
    message.numbers(&[1, 1, 2, 2, 0, 1]).text("!").number(3).text("FRAME").number(4).text("Hero <Screen>");
    message.number(5).float(390.0).float(844.0).number(6).text("VERTICAL").number(7).float(16.0);
    message.numbers(&[8, 1, 1]).text("SOLID").number(2).float(0.2).float(0.4).float(0.6).float(1.0).numbers(&[0, 0]);
    message.numbers(&[1, 1, 3, 2, 1, 2]).text("a").number(3).text("TEXT").number(4).text("Headline");
    message.numbers(&[9, 1]).text("Welcome & hello").numbers(&[0, 10]).float(32.0).numbers(&[0, 0]);

    let mut file = b"fig-kiwi\x14\0\0\0".to_vec();
    for part in [shapes.packed(), message.packed()] {
        file.extend((part.len() as u32).to_le_bytes());
        file.extend(part);
    }
    file
}

#[tokio::test]
async fn a_file_of_figma_becomes_pages_that_one_edits() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let meta = br#"{"file_name":"Deck"}"#;
    let file = zip(&[
        ("canvas.fig", &canvas(), 0),
        ("meta.json", meta, 0),
        ("images/abcd", b"\x89PNG\r\n\x1a\n", 0),
        ("thumbnail.png", b"\x89PNG\r\n\x1a\n", 0),
    ]);
    fs::write(folder.path().join("project/app.fig"), &file).unwrap();
    let said = made(&mut core, thread, &["import app.fig"]).await;
    assert!(said.contains("imported: deck (Deck)\nframes: 1, tokens: 1, assets: 2"), "{said}");
    let read = core.call::<Get>(params(thread, json!({ "slug": "deck" }))).await;
    let frame = &read.document.frames[0];
    assert_eq!((&*frame.title, frame.width.0, frame.device), ("Hero <Screen>", 390.0, Some(Device::Mobile)));
    let page = &read.frames[&frame.id];
    let places = [
        "<main data-figma-name=\"Hero &lt;Screen&gt;\"",
        "display:flex;flex-direction:column;gap:16px",
        "background:var(--figma-color-1)",
        "<h2",
        ">Welcome &amp; hello</h2>",
        "<img",
        "src=\"../assets/figma-abcd.png\"",
    ];
    let places: Vec<_> =
        places.iter().map(|part| page.find(part).unwrap_or_else(|| panic!("{part}: {page}"))).collect();
    assert!(places.is_sorted(), "{page}");
    assert!(read.tokens_css.contains("--figma-color-1: #336699;"), "{}", read.tokens_css);
    assert_eq!(read.document.tweaks[0].variable, "--figma-color-1");
    assert!(read.asset_urls.contains_key("assets/figma-abcd.png"));

    // The same bytes chosen in a window, then only what a file that cannot be read shows of itself.
    let chosen = json!({ "source": { "kind": "figma-file", "bytesBase64": BASE64_STANDARD.encode(&file), "fileName": "a.fig" }, "title": "Mine" });
    let chosen = core.call::<Import>(params(thread, chosen)).await;
    assert_eq!((&*chosen.document.slug, chosen.warnings.len()), ("mine", 0));
    let broken = zip(&[("canvas.fig", b"fig-kiwi", 0), ("thumbnail.png", b"\x89PNG\r\n\x1a\n", 0)]);
    let broken = json!({ "source": { "kind": "figma-file", "bytesBase64": BASE64_STANDARD.encode(broken), "fileName": "old.fig" } });
    let broken = core.call::<Import>(params(thread, broken)).await;
    assert_eq!(broken.document.frames[0].title, "old (Preview)");
    assert!(broken.warnings.iter().any(|warning| warning.contains("thumbnail preview")), "{:?}", broken.warnings);
    let nothing = json!({ "threadId": thread, "source": { "kind": "figma-file", "bytesBase64": "aGVsbG8=" } });
    assert!(core.refused::<Import>(nothing).await.message.contains("could not decode any frames"));

    // Pasted, the same tree is in the page that Figma copies. Where it is broken, the drawing beside it is taken.
    let paste = |buffer: &str| json!({ "source": { "kind": "figma-clipboard", "html": format!("<span data-buffer=\"{buffer}\"></span><svg width=\"64\" height=\"90\"></svg>") } });
    let pasted = core.call::<Import>(params(thread, paste(&BASE64_STANDARD.encode(canvas())))).await;
    assert_eq!((&*pasted.document.slug, &*pasted.document.frames[0].title), ("figma-paste", "Hero <Screen>"));
    let pasted = core.call::<Import>(params(thread, paste("aGVsbG8="))).await;
    assert_eq!((pasted.document.frames[0].height.0, pasted.warnings.len()), (90.0, 1));
    core.stop().await;
}

#[tokio::test]
async fn figma_is_asked_for_a_file_by_its_address() {
    let folder = Folder::new();
    let internet = Internet::new().await;
    let policy = folder.path().join("policy.json");
    let env = [("BOITE_WEB", internet.address.clone()), ("BOITE_POLICY_FILE", policy.to_string_lossy().into_owned())];
    let mut core = Core::start_with(&folder, env).await;
    let thread = core.thread(&folder).await.id;
    let place = |x: u32, y: u32| json!({ "x": x, "y": y, "width": 800, "height": 40 });
    let title = json!({ "type": "TEXT", "name": "Title", "characters": "Hi", "absoluteBoundingBox": place(120, 230),
        "style": { "fontSize": 14, "fontWeight": 600, "fontFamily": "In\"ter;}", "textAlignHorizontal": "CENTER" },
        "fills": [{ "type": "SOLID", "color": { "r": 1, "g": 0, "b": 0, "a": 0.5 } }] });
    let hidden = json!({ "type": "FRAME", "name": "Old", "visible": false });
    let card = json!({ "type": "INSTANCE", "name": "Card", "absoluteBoundingBox": place(100, 200), "children": [title, hidden] });
    let answer = json!({ "name": "Shop", "nodes": { "1:2": { "document": card } } });
    internet.put("api.figma.com/v1/files/Key1/nodes?ids=1%3A2", answer.to_string());

    let address = "https://www.figma.com/design/Key1/Shop?node-id=1-2";
    let said = made(&mut core, thread, &[&format!("import {address} --token abc")]).await;
    assert!(said.contains("imported: shop (Shop)\nframes: 1, tokens: 2, assets: 0"), "{said}");
    assert!(said.contains("warning: other programs can read") && !said.contains("abc\n"), "{said}");
    let read = core.call::<Get>(params(thread, json!({ "slug": "shop" }))).await;
    let page = read.frames.values().next().unwrap();
    for part in ["left:20px;top:30px;width:800px", "text-align:center", "font-weight:600", ">Hi</p>"] {
        assert!(page.contains(part), "{part}: {page}");
    }
    assert!(!page.contains("Old"), "{page}");
    assert!(read.tokens_css.contains("--figma-font-1: \"Inter\";"), "{}", read.tokens_css);
    assert!(read.tokens_css.contains("rgba(255, 0, 0, 0.5)"), "{}", read.tokens_css);
    let origin = read.document.source.unwrap().origin.unwrap();
    assert_eq!(origin, "https://www.figma.com/design/Key1?node-id=1%3A2");

    let refused = async |url: &str, token: Option<&str>| {
        let mut source = json!({ "kind": "figma-api", "url": url });
        if let Some(token) = token {
            source["token"] = token.into();
        }
        core.refused::<Import>(json!({ "threadId": thread, "source": source })).await.message
    };
    assert!(refused(address, None).await.contains("FIGMA_TOKEN"));
    assert!(refused("https://figma.com.evil.test/design/Key1", Some("abc")).await.contains("figma.com"));
    assert!(refused("https://www.figma.com/design/Key2", Some("abc")).await.contains("404"));
    let asked = internet.asked("api.figma.com/v1/files/Key1/nodes?ids=1%3A2").len();
    fs::write(&policy, json!({ "previews": { "remoteResources": "never" } }).to_string()).unwrap();
    let rule = refused(address, Some("abc")).await;
    assert!(rule.contains("previews.remoteResources"), "{rule}");
    assert_eq!(internet.asked("api.figma.com/v1/files/Key1/nodes?ids=1%3A2").len(), asked, "it was not asked again");
    core.stop().await;
}
