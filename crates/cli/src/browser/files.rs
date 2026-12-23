//! The files a browser command leaves in the folder of the agent: never over another.

use super::{Boite, told};
use anyhow::{Context, Result, bail};
use api::browser::{Action, Download, DownloadState};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

/// Opens a new file under this name, or under the next that is free: `page.png`, `page (2).png`...
fn create(wanted: &Path) -> Result<(PathBuf, File)> {
    let (stem, kind) = (wanted.file_stem().unwrap_or_default(), wanted.extension());
    for number in 1..1000 {
        let mut name = stem.to_os_string();
        if number > 1 {
            name.push(format!(" ({number})"));
        }
        if let Some(kind) = kind {
            name.push(".");
            name.push(kind);
        }
        let path = std::path::absolute(wanted.with_file_name(name))?;
        match File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error).with_context(|| format!("could not write {}", path.display())),
        }
    }
    bail!("there is no free name for {}", wanted.display())
}

pub fn write(wanted: &str, base64: &str) -> Result<PathBuf> {
    let (path, mut file) = create(Path::new(wanted))?;
    file.write_all(&STANDARD.decode(base64)?)?;
    Ok(path)
}

/// Where a download may go: under this folder, through no link that leaves it. What a page says cannot send a file into
/// a folder whose files run by themselves.
fn below_here(wanted: &str) -> Result<PathBuf> {
    let wanted = Path::new(wanted);
    let folder = wanted.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let real = fs::canonicalize(folder).with_context(|| format!("there is no folder {}", folder.display()))?;
    if !real.starts_with(fs::canonicalize(".")?) {
        bail!("a download is saved in this folder or under it, not in {}; move it afterwards", real.display());
    }
    Ok(real.join(wanted.file_name().context("this names no file")?))
}

impl Boite {
    /// Takes a download out of where the core keeps it, which keeps it no longer.
    pub(super) async fn save(&self, id: &str, output: Option<&str>) -> Result<(Value, Vec<String>)> {
        let listed = self.act(None, Action::Downloads).await?.value.unwrap_or_default();
        let all: Vec<Download> = serde_json::from_value(listed["downloads"].clone())?;
        let found = all.into_iter().find(|download| download.id == id);
        let download = found
            .with_context(|| format!("no download {id} in this conversation; boite browser downloads lists them"))?;
        if download.state != DownloadState::Done {
            bail!("this one is not done:\n{}", told::download(&download).join("\n"));
        }
        let (path, mut file) = create(&below_here(output.unwrap_or(&download.name))?)?;
        let copied = async {
            let mut offset = 0;
            while offset < download.bytes {
                let read = Action::DownloadRead { download_id: id.into(), offset, max_bytes: None };
                let part = self.act(None, read).await?.value.unwrap_or_default();
                let bytes = STANDARD.decode(part["base64"].as_str().unwrap_or_default())?;
                if bytes.is_empty() {
                    bail!("the download ended before its {} bytes", download.bytes);
                }
                file.write_all(&bytes)?;
                offset += bytes.len() as u64;
            }
            Ok(())
        };
        if let Err(error) = copied.await {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        self.act(None, Action::DownloadDiscard { download_id: id.into() }).await?;
        let mut lines = vec![format!("✓ Saved {} to {}", download.name, path.display())];
        lines.extend(told::download(&download).into_iter().skip(1));
        Ok((json!({ "path": path, "download": download }), lines))
    }
}
