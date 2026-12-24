//! Pages an agent draws for a person: in its answer with `view`, or beside the conversation with `preview`.

use crate::{
    boite::{Boite, Said},
    show::{from_here, hint},
    usage,
};
use anyhow::{Context, Result};
use api::{
    artifacts::{Check, CheckParams, Checked, ClosePreview, Preview, View, ViewParams, Viewed},
    files::FileParams,
    messages::Part,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::json;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const HELP: &str = include_str!("view/help.txt");
/// A page that has a bit of everything.
const EXAMPLE: &str = include_str!("view/example.html");

pub async fn view(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let path = from_here(boite.word(0, "an HTML file")?)?;
    let title = boite.args.text("--title").map(Into::into);
    let viewed = boite.call::<View>(ViewParams { thread_id: boite.thread()?, path, title }).await?;
    let Viewed { message, checked, advice } = &viewed;
    let view = message.parts.iter().find_map(|part| match part.read() {
        Ok(Part::Artifact(artifact)) => artifact.view,
        _ => None,
    });
    let view = view.context("the message has no page")?;
    let phone = view.narrow_height.map(|height| format!(", {height}px on a phone")).unwrap_or_default();
    let checked = if *checked {
        format!("checked: loaded without an error, {}px tall on a desktop{phone}", view.height)
    } else {
        "checked: no, this machine has no browser to load it in; read the page once more before you answer".into()
    };
    let hint = hint(&view.title, view.source.as_deref().unwrap_or(&boite.args.words[0]));
    let place = format!("{hint} Do not announce it or repeat what it shows.");
    let advice = advice.iter().map(|advice| format!("advice: {advice}"));
    Said::new([format!("view: {}", view.title), checked, place].into_iter().chain(advice), &viewed)
}

pub async fn example(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    Said::new([EXAMPLE.trim_end().into()], &json!({ "example": EXAMPLE }))
}

pub async fn check(boite: Boite) -> Result<Said> {
    let [page] = &boite.args.words[..] else {
        usage!("view check expects <file.html> [--script checks.js] [--scheme dark|light]");
    };
    for option in ["--script", "--scheme"] {
        if boite.args.all(option).count() > 1 {
            usage!("{option} may only be given once");
        }
    }
    let scheme = boite.args.text("--scheme").map(|scheme| serde_json::from_value(json!(scheme))).transpose();
    let Ok(scheme) = scheme else { usage!("--scheme expects dark or light") };
    let script = boite.args.text("--script").map(|path| fs::read_to_string(path).with_context(|| path.to_string()));
    let (thread_id, path, script) = (boite.thread()?, from_here(page)?, script.transpose()?);
    let asked = CheckParams { thread_id, path, script, scheme };
    let Checked { checked, mut errors, advice, captures } = boite.call::<Check>(asked).await?;
    let mut lines = vec![format!("checked: {}", if checked { "yes" } else { "no" })];
    let mut saved = vec![];
    for capture in captures {
        let (width, height) = (capture.width, capture.height);
        match save(page, width, &capture.png) {
            Ok(path) => {
                lines.push(format!("capture: {} ({width}x{height})", path.display()));
                lines.extend(capture.value.as_ref().map(|value| format!("result: {width}px {value}")));
                let mut capture = serde_json::to_value(capture)?;
                capture["path"] = json!(path);
                saved.extend(capture.as_object_mut().map(|capture| {
                    capture.remove("png");
                    json!(capture)
                }));
            }
            Err(error) => errors.push(format!("could not save the {width}px capture: {error:#}")),
        }
    }
    lines.extend(errors.iter().map(|error| format!("error: {error}")));
    lines.extend(advice.iter().map(|advice| format!("advice: {advice}")));
    let is_good = checked && errors.is_empty();
    let value = json!({ "checked": checked, "errors": errors, "advice": advice, "captures": saved });
    Said::new(lines, &value).map(|said| if is_good { said } else { said.failed() })
}

/// Writes a capture where the command runs, under a name that nothing has.
fn save(page: &str, width: u32, png: &str) -> Result<PathBuf> {
    let stem = Path::new(page).file_stem().unwrap_or_default().to_string_lossy();
    let plain = |letter: char| if letter.is_ascii_alphanumeric() || "._-".contains(letter) { letter } else { '-' };
    let stem: String = stem.chars().take(64).map(plain).collect();
    let chance = api::random::<8>("");
    let path = env::current_dir()?.join(format!("{stem}-check-{}-{width}.png", String::from_utf8_lossy(&chance)));
    fs::File::create_new(&path)?.write_all(&BASE64_STANDARD.decode(png)?)?;
    Ok(path)
}

fn page(boite: &Boite) -> Result<FileParams> {
    boite.no_more_than(1)?;
    Ok(FileParams { thread_id: boite.thread()?, path: from_here(boite.word(0, "an HTML file")?)? })
}

pub async fn preview(boite: Boite) -> Result<Said> {
    let opened = boite.call::<Preview>(page(&boite)?).await?;
    Said::new([format!("preview: {}", opened.url), format!("shown: {}", opened.shown)], &opened)
}

pub async fn close(boite: Boite) -> Result<Said> {
    let closed = boite.call::<ClosePreview>(page(&boite)?).await?;
    Said::new(["preview closed".into()], &closed)
}
