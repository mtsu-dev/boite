//! The program in which the core before this one left its agents and terminals, so that they outlive it. None of them
//! can speak to this core, and that program gives them ten minutes before it ends them: they are ended here, before the
//! turns they were in go on.

use crate::{
    error::{Result, log},
    token::hex,
};
use anyhow::{Context, anyhow};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    time::timeout,
};

/// Both words of it are the same in all its versions.
const PROTOCOL: u8 = 2;

#[derive(Deserialize)]
struct Shared {
    token: String,
}

/// What it says first.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Word {
    Welcome { processes: Vec<Kept> },
    Refused { message: String },
}

#[derive(Deserialize)]
struct Kept {
    id: String,
}

pub async fn release(folder: &Path) {
    // Where that core ran on Windows there is none.
    let Ok(shared) = fs::read(folder.join("keeper.json")) else { return };
    match timeout(Duration::from_secs(5), end(folder, &shared)).await {
        Ok(Ok(0)) => {}
        Ok(Ok(ended)) => log!("import: {ended} agents and terminals of the Boite before this one ended"),
        Ok(Err(error)) => log!("import: the Boite before this one may have left agents running: {error:?}"),
        Err(_) => log!("import: the agents that the Boite before this one left do not answer"),
    }
}

/// How many it held.
async fn end(folder: &Path, shared: &[u8]) -> Result<usize> {
    let Shared { token } = serde_json::from_slice(shared)?;
    let real = fs::canonicalize(folder)?;
    let name = hex(&Sha256::digest(real.as_os_str().as_encoded_bytes())[..6]);
    let path = host::keepers().join(format!("keeper-{name}-v{PROTOCOL}.sock"));
    if !path.exists() {
        return Ok(0);
    }
    let mut stream = BufReader::new(host::dial(&path).await?);
    let (pid, version) = (process::id(), env!("CARGO_PKG_VERSION"));
    let hello = json!({ "op": "hello", "token": token, "protocol": PROTOCOL, "pid": pid, "version": version });
    stream.write_all(format!("{hello}\n").as_bytes()).await?;
    let mut said = String::new();
    stream.read_line(&mut said).await?;
    let kept = match serde_json::from_str(&said).context("it says something else")? {
        Word::Welcome { processes } => processes,
        Word::Refused { message } => return Err(anyhow!("it refused: {message}").into()),
    };
    for Kept { id } in &kept {
        stream.write_all(format!("{}\n", json!({ "op": "release", "id": id })).as_bytes()).await?;
    }
    stream.shutdown().await?;
    Ok(kept.len())
}
