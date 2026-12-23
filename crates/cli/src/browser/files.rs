//! The files a browser command leaves in the folder of the agent: never over another.

use super::{Boite, told};
use anyhow::{Context, Result, bail, ensure};
use api::browser::{Action, Download, DownloadState, Ending, RECORDING_CHUNK, RECORDING_MAX, Recording, Screenshot};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::digest::{self, SHA256};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf, absolute},
};

const PNG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

pub fn create(path: &Path) -> Result<File> {
    File::create_new(path).map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => anyhow::anyhow!("{} already exists; give another path", path.display()),
        _ => anyhow::Error::new(error).context(format!("could not write {}", path.display())),
    })
}

/// A name that no other file has, for what the agent did not name.
fn unnamed(kind: &str) -> Result<PathBuf> {
    let id: String = api::random::<16>("").iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(absolute(format!("boite-browser-{id}.{kind}"))?)
}

pub fn shown(path: &Path) -> Result<&str> {
    path.to_str().context("this folder has a name that is no text")
}

pub fn picture(screenshot: &Screenshot, output: Option<&str>, tab: Option<String>) -> Result<(Value, Vec<String>)> {
    let bytes = STANDARD.decode(&screenshot.base64)?;
    ensure!(bytes.starts_with(&PNG), "browser returned a non-PNG screenshot");
    let path = output.map_or_else(|| unnamed("png"), |output| Ok(absolute(output)?))?;
    create(&path)?.write_all(&bytes)?;
    let name = shown(&path)?;
    let value = json!({ "tabId": tab, "path": name, "mime": screenshot.mime, "bytes": bytes.len() });
    Ok((value, vec![name.into()]))
}

/// Where a download may go: under this folder, through no link that leaves it, and under a name that hides nothing.
/// What a page says cannot send a file into a folder whose files run by themselves.
fn below_here(wanted: &str) -> Result<PathBuf> {
    let path = Path::new(wanted);
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let real = fs::canonicalize(folder).with_context(|| {
        format!("{} does not exist; save into an existing folder of the working directory", folder.display())
    })?;
    let here = fs::canonicalize(".")?;
    if !real.starts_with(&here) {
        let (here, there) = (here.display(), absolute(path)?);
        bail!(
            "a download is saved under the working directory {here}, not {}; move it afterwards if the task needs it elsewhere",
            there.display()
        );
    }
    Ok(real.join(boite_core::download_name(wanted)))
}

/// The first name that is free: `page.png`, `page (2).png`...
fn free(name: &str) -> Result<PathBuf> {
    let (stem, kind) = match name.rfind('.').filter(|at| *at > 0) {
        Some(at) => name.split_at(at),
        None => (name, ""),
    };
    for number in 1..1000 {
        let name = if number == 1 { name.into() } else { format!("{stem} ({number}){kind}") };
        // A link that leads nowhere has its name too.
        if fs::symlink_metadata(&name).is_err() {
            return Ok(absolute(name)?);
        }
    }
    bail!("no free file name for {name} here")
}

impl Boite {
    /// Reads a file of the core piece after piece. What was written of it is gone when it does not end.
    async fn fetch(
        &self,
        path: &Path,
        bytes: u64,
        tab: Option<&str>,
        part: impl Fn(u64) -> Action,
        check: impl Fn(&[u8]) -> Result<()>,
    ) -> Result<String> {
        let (mut file, mut offset, mut sum) = (create(path)?, 0, digest::Context::new(&SHA256));
        let copied = async {
            while offset < bytes {
                let read = self.act(tab.map(Into::into), part(offset)).await?.value.unwrap_or_default();
                let piece =
                    STANDARD.decode(read["base64"].as_str().context("the browser returned no part of its file")?)?;
                let next = offset + piece.len() as u64;
                let is_next =
                    !piece.is_empty() && next <= bytes && read["nextOffset"] == next && read["done"] == (next == bytes);
                ensure!(is_next, "the browser returned another part of its file than the next one");
                if offset == 0 {
                    check(&piece)?;
                }
                sum.update(&piece);
                file.write_all(&piece)?;
                offset = next;
            }
            anyhow::Ok(())
        };
        if let Err(error) = copied.await {
            let _ = fs::remove_file(path);
            return Err(error);
        }
        Ok(sum.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// Takes a download out of where the core keeps it, which keeps it no longer.
    pub(super) async fn save(&self, id: &str, output: Option<&str>) -> Result<(Value, Vec<String>)> {
        let listed = self.act(None, Action::Downloads).await?.value.unwrap_or_default();
        let all: Vec<Download> = serde_json::from_value(listed["downloads"].clone())?;
        let found = all.into_iter().find(|download| download.id == id);
        let download = found
            .with_context(|| format!("no download {id} in this conversation; boite browser downloads lists them"))?;
        let Some(sum) = download.sha256.as_ref().filter(|_| download.state == DownloadState::Done) else {
            if download.state == DownloadState::Downloading {
                let far = told::size(download.bytes);
                bail!("download {id} is still running ({far} so far); boite browser download wait {id}");
            }
            let why = download.reason.map(|why| format!(": {why}")).unwrap_or_default();
            bail!("download {id} {}{why}", crate::boite::word(&download.state));
        };
        let path = output.map_or_else(|| free(&boite_core::download_name(&download.name)), below_here)?;
        let part = |offset| Action::DownloadRead { download_id: id.into(), offset, max_bytes: None };
        if self.fetch(&path, download.bytes, None, part, |_| Ok(())).await? != *sum {
            let _ = fs::remove_file(&path);
            bail!("download {id} changed while it was copied: its sha256 does not match");
        }
        let _ = self.act(None, Action::DownloadDiscard { download_id: id.into() }).await;
        let mut lines = vec![format!("✓ Saved {} to {}", download.name, path.display())];
        lines.extend(told::download(&download).into_iter().skip(1));
        let mut value = json!(download);
        value["path"] = json!(path);
        Ok((value, lines))
    }

    /// Takes a recording out of the core.
    pub(super) async fn film(&self, recording: Recording, tab: Option<String>) -> Result<(Value, Vec<String>)> {
        let kind = match recording.mime.as_str() {
            "video/mp4" => "mp4",
            // Of a desktop from before a codec was chosen.
            "video/webm" => "webm",
            _ => bail!("browser returned an invalid recording"),
        };
        ensure!((1..=RECORDING_MAX).contains(&recording.bytes), "browser returned an invalid recording");
        let path = unnamed(kind)?;
        let part = |offset| Action::RecordingRead {
            recording_id: recording.id.clone(),
            offset,
            max_bytes: Some(RECORDING_CHUNK),
        };
        let is_kind = |head: &[u8]| {
            let is = if kind == "mp4" {
                head.get(4..8) == Some(b"ftyp")
            } else {
                head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
            };
            ensure!(is, "recording is not {}", kind.to_uppercase());
            Ok(())
        };
        self.fetch(&path, recording.bytes, tab.as_deref(), part, is_kind).await?;
        let _ = self.act(tab.clone(), Action::RecordingDiscard { recording_id: recording.id.clone() }).await;
        let mut value = json!(recording);
        value["path"] = json!(shown(&path)?);
        value["tabId"] = json!(tab);
        // It plays to its end either way.
        let why = recording.error.map(|error| format!(": {error}")).unwrap_or_default();
        match recording.reason {
            Ending::Stopped => {}
            Ending::Size => value["note"] = format!("The recording stopped by itself at the {} MB size limit. The saved video is complete up to that point.", RECORDING_MAX >> 20).into(),
            Ending::Error => value["note"] = format!("The recording stopped by itself after an error{why}. The saved video holds what was encoded before it.").into(),
        }
        let line = told::text(&value);
        Ok((value, vec![line]))
    }
}
