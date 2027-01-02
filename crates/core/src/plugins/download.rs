//! The program of a plugin, brought from where its author publishes it. Nobody announced its size, so it has a limit.

use crate::{
    error::{Result, log, refuse},
    token, web,
};
use api::plugins::Artifact;
use http_body_util::BodyExt;
use hyper::header::CONTENT_LENGTH;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tokio::{fs::File, io::AsyncWriteExt, time::timeout};

const LARGEST: u64 = 64 << 20;
/// How long a server may say nothing, and how long it may take in all.
const SILENCE: Duration = Duration::from_secs(30);
const LIMIT: Duration = Duration::from_secs(30 * 60);
/// What a program weighs, more or less, for a server that does not say.
const USUAL: u64 = 3_000_000;

/// Writes it to `to`, if it is the very file that the manifest names. `heard` is told how much of it came, from 0 to 1.
pub async fn download(id: &str, artifact: &Artifact, to: &Path, heard: impl Fn(f64)) -> Result<()> {
    let digest = match timeout(LIMIT, receive(id, artifact, to, heard)).await {
        Ok(digest) => digest?,
        Err(_) => refuse!(
            { "says": "plugin-late", "id": id, "minutes": LIMIT.as_secs() / 60 },
            "{id} download did not finish within {} minutes.",
            LIMIT.as_secs() / 60
        ),
    };
    if digest != artifact.sha256 {
        refuse!(
            { "says": "plugin-sha", "id": id },
            "{id} download sha256 does not match the one its manifest publishes."
        );
    }
    Ok(())
}

async fn receive(id: &str, artifact: &Artifact, to: &Path, heard: impl Fn(f64)) -> Result<String> {
    let answer = match web::follow(&artifact.url, SILENCE).await {
        Ok(answer) => answer,
        Err(error) => {
            log!("plugin {id}: no answer from {}: {error:#}", artifact.url);
            refuse!(
                { "says": "plugin-failed", "id": id },
                "{id} could not be downloaded: its server did not answer. Check the connection of this machine, then try again."
            )
        }
    };
    if !answer.status().is_success() {
        refuse!(
            { "says": "plugin-http", "id": id, "status": answer.status().as_u16() },
            "{id} download returned HTTP {}.",
            answer.status().as_u16()
        );
    }
    let announced = answer.headers().get(CONTENT_LENGTH).and_then(|size| size.to_str().ok()?.parse::<u64>().ok());
    if let Some(size) = announced.filter(|size| *size > LARGEST) {
        refuse!(
            { "says": "plugin-large", "id": id, "size": size },
            "{id} download is {size} bytes, past the 64 MB a plugin may take."
        );
    }
    let (mut file, mut hash, mut size) = (File::create(to).await?, Sha256::new(), 0);
    let mut body = answer.into_body();
    loop {
        let bytes = match timeout(SILENCE, body.frame()).await {
            Err(_) => refuse!(
                { "says": "plugin-stalled", "id": id, "seconds": SILENCE.as_secs(), "size": size },
                "{id} download stalled: no data for {} seconds after {size} bytes.",
                SILENCE.as_secs()
            ),
            Ok(None) => break,
            Ok(Some(Err(error))) => {
                log!("plugin {id}: the download broke after {size} bytes: {error}");
                refuse!(
                    { "says": "plugin-broke", "id": id },
                    "{id} could not be downloaded: the connection dropped on the way. Check it, then try again."
                )
            }
            Ok(Some(Ok(frame))) => frame.into_data().unwrap_or_default(),
        };
        size += bytes.len() as u64;
        if size > LARGEST {
            refuse!({ "says": "plugin-larger", "id": id }, "{id} download exceeds the 64 MB a plugin may take.");
        }
        hash.update(&bytes);
        file.write_all(&bytes).await?;
        heard((size as f64 / announced.unwrap_or(USUAL).max(1) as f64).min(1.0));
    }
    file.flush().await?;
    Ok(token::hex(hash.finalize()))
}
