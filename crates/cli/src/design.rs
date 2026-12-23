//! The canvas of designs: `boite design`. The pages are files, which an agent edits as any other.

use crate::{
    boite::{Boite, Said},
    commands,
    show::{from_here, panel},
};
use anyhow::{Context, Result, bail, ensure};
use api::{designs::*, panel::Surface, threads::ThreadParams};
use serde_json::json;
use std::env;

const SLUG: &str = "the slug of a design: `boite design list` has them";

impl Boite {
    async fn design(&self, slug: &str) -> Result<Bundle> {
        self.call::<Get>(DesignParams { thread_id: self.thread()?, slug: slug.into() }).await
    }
}

/// Its lines of the table, and where the files are.
pub async fn help(boite: Boite) -> Result<Said> {
    let help = commands::help(Some("design"))?;
    if let Some(word) = boite.args.words.first().filter(|word| *word != "help") {
        bail!("unknown command design {word}\n{help}");
    }
    let help = format!(
        "{help}\n\nFiles live in {ROOT}/<slug>/ (design.json, tokens.css, frames/*.html, assets/*).\n\
         Edit tokens.css or frames/*.html directly: the canvas follows. Use boite design for design.json."
    );
    Said::new([help.clone()], &json!({ "help": help }))
}

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let designs = boite.call::<List>(ThreadParams { thread_id: boite.thread()? }).await?;
    if designs.is_empty() {
        return Said::new(["designs: none".into()], &designs);
    }
    let line = |design: &Summary| {
        let Summary { slug, title, frame_count, open_annotations, .. } = design;
        format!("{slug} {title:?} frames={frame_count} openPins={open_annotations}")
    };
    Said::new(designs.iter().map(line), &designs)
}

pub async fn create(boite: Boite) -> Result<Said> {
    let asked = CreateParams {
        thread_id: boite.thread()?,
        slug: boite.args.text("--slug").map(Into::into),
        title: boite.rest(0, "a title")?,
        description: None,
        tokens_css: None,
        from_project_tokens: boite.args.has("--from-project"),
    };
    let design = boite.call::<Create>(asked).await?;
    let frames: Vec<_> = design.frames.iter().map(|frame| format!("{} ({})", frame.id, frame.file)).collect();
    let lines = [
        format!("created: {}", design.slug),
        format!("dir: {ROOT}/{}", design.slug),
        format!("frames: {}", frames.join(", ")),
    ];
    Said::new(lines, &design)
}

pub async fn open(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let (slug, frame_id) = (boite.args.words.first().cloned(), boite.args.text("--frame").map(Into::into));
    ensure!(slug.is_some() || frame_id.is_none(), "--frame needs {SLUG}");
    if let Some(slug) = &slug {
        boite.design(slug).await?;
    }
    panel(&boite, Surface::Design { slug, frame_id }).await
}

pub async fn inspect(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let bundle = boite.design(boite.word(0, SLUG)?).await?;
    let Document { slug, title, tokens_file, frames, edges, tweaks, annotations, .. } = &bundle.document;
    let mut lines = vec![
        format!("design: {slug} {title:?}"),
        format!("dir: {ROOT}/{slug}"),
        format!("tokens: {tokens_file} ({} bytes)", bundle.tokens_css.len()),
        format!("frames ({}):", frames.len()),
    ];
    lines.extend(frames.iter().map(|Frame { id, title, width, height, file, .. }| {
        format!("  - {id} {title:?} {}x{} ({file})", width.0, height.0)
    }));
    if !edges.is_empty() {
        lines.push(format!("edges ({}):", edges.len()));
        lines.extend(edges.iter().map(|edge| format!("  - {} -> {}{}", edge.from, edge.to, noted(&edge.label))));
    }
    if !tweaks.is_empty() {
        let values: Vec<_> = tweaks.iter().map(|tweak| format!("{}={}", tweak.variable, tweak.value)).collect();
        lines.push(format!("tweaks ({}): {}", tweaks.len(), values.join(", ")));
    }
    let open: Vec<_> = annotations.iter().filter(|pin| pin.resolved != Some(true)).collect();
    lines.push(format!("open pins ({}):", open.len()));
    lines.extend(open.iter().map(|pin| {
        let on = pin.selector.as_ref().map(|selector| format!(" [{selector}]")).unwrap_or_default();
        format!("  - {} @{} ({:.0},{:.0}){on}: {}", pin.id, pin.frame_id, pin.x.0, pin.y.0, pin.text)
    }));
    Said::new(lines, &bundle)
}

fn noted(label: &Option<String>) -> String {
    label.as_ref().map(|label| format!(" ({label})")).unwrap_or_default()
}

pub async fn delete(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let slug = boite.word(0, SLUG)?;
    let gone = boite.call::<Delete>(DesignParams { thread_id: boite.thread()?, slug: slug.into() }).await?;
    Said::new([format!("{}: {slug}", if gone.deleted { "deleted" } else { "not found" })], &gone)
}

pub async fn add_frame(boite: Boite) -> Result<Said> {
    let (slug, id) = (boite.word(0, SLUG)?, boite.word(1, "a name for the frame")?);
    let args = &boite.args;
    let known = boite.design(slug).await?.document.frames.into_iter().find(|frame| frame.id == id);
    let is_new = known.is_none();
    let mut frame = known.unwrap_or_else(|| Frame {
        id: id.into(),
        title: id.into(),
        file: format!("frames/{id}.html"),
        url: None,
        x: Number(0.0),
        y: Number(0.0),
        width: Number(1280.0),
        height: Number(800.0),
        device: None,
        variant: None,
        locked: None,
    });
    let title = args.text("--title").map(Into::into).or_else(|| boite.rest(2, "a title").ok());
    frame.title = title.unwrap_or(frame.title);
    frame.width = args.value("--width")?.map_or(frame.width, Number);
    frame.height = args.value("--height")?.map_or(frame.height, Number);
    if let Some(device) = args.text("--device") {
        let device = serde_json::from_value(json!(device)).context("--device is desktop, tablet, mobile or none")?;
        frame.device = Some(device);
    }
    let html_file = args.text("--file").map(from_here).transpose()?;
    if html_file.is_some() {
        frame.url = None;
    }
    let html = (is_new && html_file.is_none()).then(|| {
        let title = frame.title.replace(['<', '>', '&'], "");
        format!(
            "<!doctype html>\n<html><head><meta charset=\"utf-8\"><link rel=\"stylesheet\" href=\"../tokens.css\">\
             </head><body><h1>{title}</h1></body></html>\n"
        )
    });
    let line = format!("frame: {id} written to {ROOT}/{slug}/{}", frame.file);
    let asked = WriteFrameParams { thread_id: boite.thread()?, slug: slug.into(), frame, html, html_file };
    Said::new([line], &boite.call::<WriteFrame>(asked).await?)
}

pub async fn link(boite: Boite) -> Result<Said> {
    boite.no_more_than(3)?;
    let (slug, from, to) = (boite.word(0, SLUG)?, boite.word(1, "a frame")?, boite.word(2, "the frame it leads to")?);
    let mut document = boite.design(slug).await?.document;
    let label = boite.args.text("--label").map(String::from);
    let line = format!("linked: {from} -> {to}{}", noted(&label));
    document.edges.retain(|edge| (&*edge.from, &*edge.to) != (from, to));
    let id = String::from_utf8_lossy(&api::random::<12>("e_")).into_owned();
    document.edges.push(Edge { id, from: from.into(), to: to.into(), from_side: None, to_side: None, label });
    let asked = SaveParams { thread_id: boite.thread()?, slug: slug.into(), document, tokens_css: None };
    Said::new([line], &boite.call::<Save>(asked).await?)
}

pub async fn remove_frame(boite: Boite) -> Result<Said> {
    boite.no_more_than(2)?;
    let (slug, frame_id) = (boite.word(0, SLUG)?.to_string(), boite.word(1, "a frame")?.to_string());
    let line = format!("removed frame: {frame_id}");
    let asked = RemoveFrameParams { thread_id: boite.thread()?, slug, frame_id };
    Said::new([line], &boite.call::<RemoveFrame>(asked).await?)
}

pub async fn import(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let named = boite.word(0, "a .fig, a .zip, an HTML page, an SVG, a picture or an address of Figma")?;
    let text = |option| boite.args.text(option).map(String::from);
    let kind = boite.args.text("--kind");
    let host = named.split_once("://").map_or("", |(_, rest)| rest.split('/').next().unwrap_or_default());
    let is_figma = kind.is_none() && (host == "figma.com" || host.ends_with(".figma.com"));
    let source = if is_figma || kind == Some("figma-api") {
        let token = text("--token").or_else(|| env::var("FIGMA_TOKEN").ok());
        ImportSource::FigmaApi { url: named.into(), token }
    } else {
        let path = Some(from_here(named)?);
        let extension = named.rsplit_once('.').map(|(_, extension)| extension.to_lowercase()).unwrap_or_default();
        match (kind, &*extension) {
            (Some("figma-file"), _) | (None, "fig") => {
                ImportSource::FigmaFile { path, bytes_base64: None, file_name: None }
            }
            (Some("claude-design"), _) | (None, "zip" | "html" | "htm") => {
                ImportSource::ClaudeDesign { path, html: None, zip_base64: None, file_name: None }
            }
            (Some("html") | None, _) => ImportSource::Html { path, html: None, title: None, width: None, height: None },
            (Some(kind), _) => bail!("--kind is figma-file, claude-design, figma-api or html, not {kind}"),
        }
    };
    let asked = ImportParams { thread_id: boite.thread()?, source, slug: text("--slug"), title: text("--title") };
    let made = boite.call::<Import>(asked).await?;
    let Imported { document: Document { slug, title, .. }, frames_imported, tokens_extracted, assets_imported, .. } =
        &made;
    let mut lines = vec![
        format!("imported: {slug} ({title})"),
        format!("frames: {frames_imported}, tokens: {tokens_extracted}, assets: {assets_imported}"),
        format!("dir: {ROOT}/{slug}"),
    ];
    if boite.args.text("--token").is_some() {
        lines.push(
            "warning: other programs can read what a command is given: set FIGMA_TOKEN instead of --token".into(),
        );
    }
    lines.extend(made.warnings.iter().map(|warning| format!("warning: {warning}")));
    Said::new(lines, &made)
}

pub async fn extract(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let slug = boite.args.text("--slug").map(Into::into).or_else(|| boite.args.words.first().cloned());
    let written = slug.as_ref().map(|slug| format!("updated: {ROOT}/{slug}/tokens.css"));
    let system = boite.call::<ExtractSystem>(ExtractParams { thread_id: boite.thread()?, slug }).await?;
    let written = written.filter(|_| system.token_count > 0);
    Said::new([system.summary.clone()].into_iter().chain(written), &system)
}

pub async fn resolve(boite: Boite) -> Result<Said> {
    boite.no_more_than(2)?;
    let (slug, id) = (boite.word(0, SLUG)?, boite.word(1, "a pin: `boite design inspect` has them")?);
    let resolved = !boite.args.has("--reopen");
    let asked = AnnotateParams {
        thread_id: boite.thread()?,
        slug: slug.into(),
        annotation: None,
        remove_id: None,
        resolve_id: Some(id.into()),
        resolved: Some(resolved),
    };
    let line = format!("{}: {id} in {slug}", if resolved { "resolved" } else { "reopened" });
    Said::new([line], &boite.call::<Annotate>(asked).await?)
}
