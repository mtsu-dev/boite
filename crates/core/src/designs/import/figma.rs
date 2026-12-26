//! Figma: a file it saved, what it copied, and what its servers say of one. All three hold one tree, in two spellings.

use super::{Drawn, LARGEST, SIDES, boards::Board, draw, framed, kiwi, stem};
use crate::{
    error::{Result, refuse},
    order, policy,
    providers::unzip,
    web,
    words::{self, escaped},
};
use api::policy::Rule;
use hyper::{Request, StatusCode, Uri, header::HeaderValue};
use percent_encoding::percent_decode_str;
use serde_json::Value;
use std::{collections::HashMap, env, time::Duration};

const DEEPEST: usize = 48;
/// How long its servers may take.
const LIMIT: Duration = Duration::from_secs(30);

/// Something drawn, with what is in it.
#[derive(Default)]
pub struct Node {
    pub kind: String,
    pub name: String,
    pub is_hidden: bool,
    /// From the corner of what it is in.
    pub place: [f64; 2],
    pub sides: [f64; 2],
    /// Set when it puts what is in it one after the other: across the page, or down.
    pub flow: Option<&'static str>,
    pub gap: f64,
    /// From the top, clockwise.
    pub padding: [f64; 4],
    pub along: Option<&'static str>,
    pub across: Option<&'static str>,
    pub radius: f64,
    pub opacity: Option<f64>,
    /// The color of its letters, or what is behind the rest.
    pub color: Option<String>,
    /// The name of a picture of the file.
    pub picture: Option<String>,
    pub border: Option<(f64, String)>,
    pub text: Option<String>,
    pub size: Option<f64>,
    pub weight: Option<f64>,
    pub font: Option<String>,
    pub align: Option<&'static str>,
    pub inside: Vec<Node>,
}

/// The tree of a file whose address was given.
pub struct Fetched {
    key: String,
    node: Option<String>,
    name: Option<String>,
    tree: Value,
}

/// Which file, and which part of it, an address of Figma names.
fn named(url: &str) -> Result<(String, Option<String>)> {
    let address: Option<Uri> = url.trim().parse().ok();
    let is_theirs = |host: &str| host == "figma.com" || host.ends_with(".figma.com");
    let address = address
        .filter(|to| to.scheme_str() == Some("https") && to.host().is_some_and(|host| is_theirs(&host.to_lowercase())));
    let Some(address) = address else {
        refuse!({ "says": "figma-address", "url": url }, "{url} is not an address of figma.com.")
    };
    let mut path = address.path().split('/').skip(1);
    let plain =
        |key: &&str| !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte));
    let key = path.next().filter(|kind| matches!(*kind, "design" | "file" | "proto")).and_then(|_| path.next());
    let Some(key) = key.filter(plain) else {
        refuse!(
            { "says": "figma-file", "url": url },
            "{url} names no file of Figma: its address is https://www.figma.com/design/<file>/<name>."
        );
    };
    let node = address.query().unwrap_or_default().split('&').find_map(|part| part.strip_prefix("node-id="));
    let node = node.map(|node| percent_decode_str(node).decode_utf8_lossy().replace('-', ":"));
    Ok((key.into(), node.filter(|node| !node.is_empty())))
}

pub async fn fetch(url: &str, token: Option<&str>) -> Result<Fetched> {
    policy::check(Rule::PreviewsRemoteResources)?;
    let (key, node) = named(url)?;
    let known = env::var("FIGMA_TOKEN").ok();
    let mut tokens = [token, known.as_deref()].into_iter().flatten().map(str::trim);
    let Some(token) = tokens.find(|token| !token.is_empty()) else {
        refuse!(
            { "says": "figma-token" },
            "Figma asks who reads its files: give a personal access token, or set FIGMA_TOKEN for the core."
        );
    };
    let Ok(mut token) = HeaderValue::from_str(token) else {
        refuse!({ "says": "figma-token-wrong" }, "That is not a token of Figma.")
    };
    token.set_sensitive(true);
    let part = node.as_ref().map(|node| format!("/nodes?ids={}", escaped(node))).unwrap_or_default();
    let address = format!("https://api.figma.com/v1/files/{key}{part}");
    let request = Request::get(address).header("X-Figma-Token", token).body(vec![])?;
    let answer = match web::whole(web::open(request), LIMIT, LARGEST as usize).await {
        Ok(answer) => answer,
        Err(error) => refuse!(
            { "says": "figma-silent", "error": error.to_string() },
            "Figma does not answer: {error}."
        ),
    };
    if answer.status() != StatusCode::OK {
        refuse!(
            { "says": "figma-http", "status": answer.status().as_u16() },
            "Figma answers HTTP {} for this file.",
            answer.status().as_u16()
        );
    }
    let mut said: Value = match serde_json::from_slice(answer.body()) {
        Ok(said) => said,
        Err(error) => refuse!(
            { "says": "figma-unreadable", "error": error.to_string() },
            "What Figma answers cannot be read: {error}."
        ),
    };
    let tree = match &node {
        Some(node) => {
            let nodes = said["nodes"].as_object_mut();
            let of = |nodes: &mut serde_json::Map<String, Value>| {
                nodes.get_mut(node).map(Value::take).or_else(|| Some(nodes.values_mut().next()?.take()))
            };
            nodes.and_then(of).map(|mut found| found["document"].take()).unwrap_or_default()
        }
        None => said["document"].take(),
    };
    if !tree.is_object() {
        refuse!({ "says": "figma-nothing" }, "Figma has nothing at this address.");
    }
    Ok(Fetched { key, node, name: said["name"].as_str().map(Into::into), tree })
}

impl Fetched {
    pub fn drawn(self) -> Result<Drawn> {
        let Self { key, node, name, tree } = self;
        let mut drawn = Drawn::default();
        draw::all(screens(vec![spelled(&tree, None, 0)]), &HashMap::new(), &mut drawn);
        if drawn.boards.is_empty() {
            refuse!({ "says": "figma-frames" }, "The file of Figma has no frame that shows.");
        }
        let node = node.map(|node| format!("?node-id={}", escaped(&node))).unwrap_or_default();
        drawn.origin = Some(format!("https://www.figma.com/design/{key}{node}"));
        drawn.name = name.filter(|name| !name.trim().is_empty()).or_else(|| Some(format!("Figma {key}")));
        Ok(drawn)
    }
}

/// A file that Figma saved: its tree, and the pictures in it.
pub fn file(bytes: Vec<u8>, origin: Option<String>) -> Result<Drawn> {
    let mut drawn = Drawn { origin, ..Drawn::default() };
    let (mut tree, mut pictures, mut preview) = (None, HashMap::new(), false);
    if bytes.starts_with(b"PK") {
        for (name, bytes) in opened(&bytes)? {
            if name == "canvas.fig" || (tree.is_none() && name.ends_with(".fig")) {
                tree = Some(bytes);
            } else if name == "meta.json" {
                let said: Value = serde_json::from_slice(&bytes).unwrap_or_default();
                let named = ["file_name", "name"].iter().filter_map(|key| said[key].as_str());
                drawn.name = named.map(str::trim).find(|name| !name.is_empty()).map(Into::into);
            } else if let Some(picture) = name.strip_prefix("images/") {
                let (hash, kept) = (stem(picture).to_string(), picture_name(picture, &bytes));
                pictures.insert(hash, format!("../assets/{kept}"));
                drawn.assets.push((kept, bytes));
            } else if name == "thumbnail.png" {
                preview = true;
                drawn.assets.push(("figma-thumbnail.png".into(), bytes));
            }
        }
    } else {
        tree = Some(bytes);
    }
    match tree.map(|tree| kiwi::read(&tree, LARGEST)) {
        Some(Ok(message)) => draw::all(screens(grown(&message)), &pictures, &mut drawn),
        Some(Err(error)) if preview => drawn.warnings.push(format!("Its frames cannot be read: {error}.")),
        Some(Err(error)) => refuse!(
            { "says": "fig-error", "error": error.to_string() },
            "Boite could not decode any frames from this .fig file: {error}."
        ),
        None => {}
    }
    if drawn.boards.is_empty() {
        if !preview {
            refuse!({ "says": "fig-frames" }, "Boite could not decode any frames from this .fig file.");
        }
        drawn.warnings.push("No editable vector frames decoded; showing .fig thumbnail preview.".into());
        let name = drawn.name.as_deref().or(drawn.origin.as_deref().map(stem)).unwrap_or("Figma");
        let page = framed(
            "<style>body{margin:0;display:grid;place-items:center;min-height:100vh;background:#111}\
             img{max-width:100%;height:auto}</style>",
            &format!("<img src=\"../assets/figma-thumbnail.png\" alt=\"{}\">", draw::spelled(name)),
        );
        drawn.boards.push(Board { title: format!("{name} (Preview)"), sides: SIDES, page });
    }
    Ok(drawn)
}

/// The files of an archive that somebody gave.
pub fn opened(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    match unzip(bytes, LARGEST) {
        Ok(files) => Ok(files),
        Err(error) => refuse!(
            { "says": "import-archive", "error": error.to_string() },
            "The archive cannot be opened: {error}."
        ),
    }
}

fn picture_name(name: &str, bytes: &[u8]) -> String {
    let known = ["png", "jpg", "jpeg", "webp", "gif", "svg", "avif"];
    let kind = words::extension(name);
    let kind = if known.contains(&&*kind) {
        kind
    } else {
        let is_svg = bytes.trim_ascii_start().starts_with(b"<");
        image::guess_format(bytes).map_or(if is_svg { "svg" } else { "png" }, |kind| kind.extensions_str()[0]).into()
    };
    let plain = |letter: char| if letter.is_ascii_alphanumeric() || "._-".contains(letter) { letter } else { '-' };
    format!("figma-{}.{kind}", stem(name).chars().map(plain).collect::<String>())
}

/// What was copied in Figma, when it holds its tree. A page may show that it does and be broken.
pub fn copied(html: &str) -> Option<anyhow::Result<Drawn>> {
    use base64::prelude::*;
    let between = |start: &str, end: &str| {
        let (_, rest) = html.split_once(start)?;
        rest.split_once(end).map(|(inside, _)| inside)
    };
    let packed = between("data-buffer=\"", "\"").or_else(|| between("data-buffer='", "'"));
    let packed = packed.or_else(|| between("(figma)", "(/figma)"))?;
    let read = || {
        let packed: String = packed.chars().filter(|letter| !letter.is_whitespace()).collect();
        let message = kiwi::read(&BASE64_STANDARD.decode(packed)?, LARGEST)?;
        let mut drawn =
            Drawn { name: Some("Figma Paste".into()), origin: Some("clipboard".into()), ..Drawn::default() };
        draw::all(screens(grown(&message)), &HashMap::new(), &mut drawn);
        anyhow::ensure!(!drawn.boards.is_empty(), "it has no frame");
        Ok(drawn)
    };
    Some(read())
}

/// The tree of a message: it lists what there is, each with what it is in.
fn grown(message: &Value) -> Vec<Node> {
    let id = |of: &Value| of.is_object().then(|| (of["sessionID"].as_u64(), of["localID"].as_u64()));
    let mut listed: Vec<_> = message["nodeChanges"].as_array().into_iter().flatten().collect();
    order::by_key(&mut listed, |node| node["parentIndex"]["position"].as_str().unwrap_or_default());
    let known: HashMap<_, _> = listed.iter().filter_map(|node| Some((id(&node["guid"])?, *node))).collect();
    let (mut roots, mut inside) = (vec![], HashMap::<_, Vec<&Value>>::new());
    for node in listed {
        let Some(own) = id(&node["guid"]) else { continue };
        match id(&node["parentIndex"]["guid"]).filter(|parent| *parent != own && known.contains_key(parent)) {
            Some(parent) => inside.entry(parent).or_default().push(node),
            None => roots.push(node),
        }
    }
    fn grow<K: std::hash::Hash + Eq>(
        raw: &Value,
        inside: &HashMap<K, Vec<&Value>>,
        id: &impl Fn(&Value) -> Option<K>,
        depth: usize,
    ) -> Node {
        let within = id(&raw["guid"]).and_then(|own| inside.get(&own)).filter(|_| depth < DEEPEST);
        let within = within.into_iter().flatten().map(|raw| grow(raw, inside, id, depth + 1)).collect();
        let [across, down] = ["stackHorizontalPadding", "stackVerticalPadding"].map(|side| raw[side].as_f64());
        let style = raw["fontName"]["style"].as_str().unwrap_or_default().to_lowercase();
        let weights = [("bold", 700.0), ("medium", 600.0)];
        Node {
            place: ["m02", "m12"].map(|side| raw["transform"][side].as_f64().unwrap_or(0.0).round()),
            sides: sides(&raw["size"]["x"], &raw["size"]["y"]),
            flow: flow(&raw["stackMode"]),
            gap: raw["stackSpacing"].as_f64().unwrap_or(0.0),
            padding: [down, across, down, across].map(|side| side.unwrap_or(0.0)),
            text: raw["textData"]["characters"].as_str().map(Into::into),
            size: raw["fontSize"].as_f64(),
            weight: weights.iter().find(|(name, _)| style.contains(name)).map(|(_, weight)| *weight),
            font: raw["fontName"]["family"].as_str().map(Into::into),
            inside: within,
            ..node(raw, "fillPaints", "strokePaints")
        }
    }
    roots.into_iter().map(|root| grow(root, &inside, &id, 0)).collect()
}

/// The tree as the servers of Figma spell it.
fn spelled(raw: &Value, above: Option<[f64; 2]>, depth: usize) -> Node {
    let (bounds, style) = (&raw["absoluteBoundingBox"], &raw["style"]);
    let at = ["x", "y"].map(|side| bounds[side].as_f64().unwrap_or(0.0));
    let above = above.unwrap_or_default();
    let inside = raw["children"].as_array().filter(|_| depth < DEEPEST);
    let inside = inside.into_iter().flatten().filter(|inner| inner.is_object());
    let align = style["textAlignHorizontal"].as_str().unwrap_or_default();
    let aligns = ["left", "right", "center", "justify"];
    let mut node = Node {
        place: [(at[0] - above[0]).round(), (at[1] - above[1]).round()],
        sides: sides(&bounds["width"], &bounds["height"]),
        flow: flow(&raw["layoutMode"]),
        gap: raw["itemSpacing"].as_f64().unwrap_or(0.0),
        padding: ["paddingTop", "paddingRight", "paddingBottom", "paddingLeft"]
            .map(|side| raw[side].as_f64().unwrap_or(0.0)),
        along: put(&raw["primaryAxisAlignItems"]),
        across: put(&raw["counterAxisAlignItems"]),
        text: raw["characters"].as_str().map(Into::into),
        size: style["fontSize"].as_f64(),
        weight: style["fontWeight"].as_f64(),
        font: style["fontFamily"].as_str().map(Into::into),
        align: aligns.into_iter().find(|known| align.eq_ignore_ascii_case(known)),
        inside: inside.map(|inner| spelled(inner, Some(at), depth + 1)).collect(),
        ..node(raw, "fills", "strokes")
    };
    if node.color.is_none() && node.kind != "TEXT" {
        node.color = css(&raw["backgroundColor"], 1.0);
    }
    node
}

/// What both spellings have the same names for.
fn node(raw: &Value, fills: &str, strokes: &str) -> Node {
    let kind = raw["type"].as_str().unwrap_or("FRAME").to_string();
    let name = raw["name"].as_str().filter(|name| !name.trim().is_empty()).unwrap_or(&kind).to_string();
    let (color, picture) = paint(&raw[fills]);
    let width = raw["strokeWeight"].as_f64().unwrap_or(1.0);
    Node {
        kind,
        name,
        is_hidden: raw["visible"] == false,
        radius: raw["cornerRadius"].as_f64().unwrap_or(0.0),
        opacity: raw["opacity"].as_f64(),
        color,
        picture,
        border: paint(&raw[strokes]).0.filter(|_| width > 0.0).map(|color| (width, color)),
        ..Node::default()
    }
}

fn sides(width: &Value, height: &Value) -> [f64; 2] {
    let side = |said: &Value, usual: f64, most: f64| {
        said.as_f64().filter(|side| *side > 0.0).map_or(usual, |side| side.round().clamp(1.0, most))
    };
    [side(width, 320.0, 8000.0), side(height, 120.0, 12000.0)]
}

fn flow(mode: &Value) -> Option<&'static str> {
    match mode.as_str()? {
        "HORIZONTAL" => Some("row"),
        "VERTICAL" => Some("column"),
        _ => None,
    }
}

fn put(how: &Value) -> Option<&'static str> {
    Some(match how.as_str()? {
        "MIN" => "flex-start",
        "CENTER" => "center",
        "MAX" => "flex-end",
        "SPACE_BETWEEN" => "space-between",
        _ => return None,
    })
}

/// The first color, or the first picture, that shows.
fn paint(paints: &Value) -> (Option<String>, Option<String>) {
    for paint in paints.as_array().into_iter().flatten().filter(|paint| paint["visible"] != false) {
        let kind = paint["type"].as_str();
        if matches!(kind, None | Some("SOLID"))
            && let Some(color) = css(&paint["color"], paint["opacity"].as_f64().unwrap_or(1.0))
        {
            return (Some(color), None);
        }
        let picture = paint["imageRef"].as_str().or(paint["image"]["hash"].as_str());
        if kind == Some("IMAGE") && picture.is_some() {
            return (None, picture.map(Into::into));
        }
    }
    (None, None)
}

fn css(color: &Value, opacity: f64) -> Option<String> {
    let part = |name| color[name].as_f64().map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    let (red, green, blue) = (part("r")?, part("g")?, part("b")?);
    let alpha = (color["a"].as_f64().unwrap_or(1.0) * opacity).clamp(0.0, 1.0);
    Some(if alpha >= 0.995 {
        format!("#{red:02x}{green:02x}{blue:02x}")
    } else {
        format!("rgba({red}, {green}, {blue}, {})", draw::short(alpha))
    })
}

/// What becomes a frame each: what lies on the pages of a file, or on nothing.
fn screens(roots: Vec<Node>) -> Vec<Node> {
    let is_page = |node: &Node| matches!(&*node.kind, "CANVAS" | "PAGE");
    let pages = roots.into_iter().flat_map(|root| if root.kind == "DOCUMENT" { root.inside } else { vec![root] });
    let screens = pages.flat_map(|page| if is_page(&page) { page.inside } else { vec![page] });
    screens.filter(|screen| !screen.is_hidden).collect()
}
