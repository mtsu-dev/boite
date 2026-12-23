//! Files that pages download. Each waits in a folder of its own away from every project, under a name that says
//! nothing, until an agent copies it out or an hour passed. Whoever reads the list is told what to beware of.

use super::{google, kinds::classify};
use crate::{
    App,
    error::{Result, log, refuse},
    token,
};
use ::browser::{Begun, Chrome, Progress};
use api::{
    ThreadId, Time,
    browser::{Action, Download, DownloadState},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use ring::digest::{Context, SHA256};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::watch,
    time::{sleep, timeout_at},
};

const LARGEST: u64 = 1 << 30;
/// Of every conversation together.
const ROOM: u64 = 2 << 30;
const OF_ONE: usize = 20;
const KEPT: Duration = Duration::from_secs(60 * 60);
const CHUNK: u64 = 4 << 20;
const WAITS: u64 = 10_000;
const START: usize = 1 << 20;

#[derive(Default)]
pub struct Downloads(watch::Sender<Vec<Kept>>);

struct Kept {
    thread: ThreadId,
    /// Its name in the browser, and that of its file.
    guid: String,
    chrome: Arc<Chrome>,
    shown: Download,
    /// It holds a client of Google. No agent reads it: it goes to the core, or nowhere.
    is_sealed: bool,
}

impl App {
    /// Where every Chrome writes what it downloads.
    fn downloads(&self) -> PathBuf {
        self.dir.join("browser").join("downloads")
    }

    /// The same, there to be written in. What an earlier core left there is nobody's.
    pub(super) fn downloads_folder(&self) -> Result<PathBuf> {
        let folder = self.downloads();
        if self.browsers.downloads.0.borrow().is_empty() {
            let _ = fs::remove_dir_all(&folder);
        }
        fs::create_dir_all(&folder).map_err(anyhow::Error::from)?;
        Ok(folder)
    }

    pub(super) fn download_begun(&'static self, thread: Option<ThreadId>, chrome: &Arc<Chrome>, begun: Begun) {
        let Some(thread) = thread else { return chrome.cancel(&begun.guid) };
        let of = |kept: &&Kept| kept.thread == thread;
        let is_full = self.browsers.downloads.0.borrow().iter().filter(of).count() >= OF_ONE;
        let shown = Download {
            id: begun
                .guid
                .chars()
                .filter(char::is_ascii_hexdigit)
                .take(12)
                .fold("dl-".into(), |id, digit| format!("{id}{digit}")),
            // Google names the file of a client after it.
            name: google::masked(&named(&begun.name)),
            url: google::masked(&plain(&begun.url)),
            state: DownloadState::Downloading,
            bytes: 0,
            total_bytes: None,
            started_at: Time::now(),
            sha256: None,
            kind: None,
            warning: None,
            reason: None,
        };
        let kept = Kept { thread, guid: begun.guid.clone(), chrome: chrome.clone(), shown, is_sealed: false };
        self.browsers.downloads.0.send_modify(|all| all.push(kept));
        if is_full {
            self.download_stopped(&begun.guid, &format!("a conversation keeps {OF_ONE} downloads; discard one first"));
        }
    }

    pub(super) fn download_moved(&'static self, progress: Progress) {
        let Progress { guid, received, total, state } = progress;
        let mut held = 0;
        self.browsers.downloads.0.send_modify(|all| {
            for kept in all {
                if kept.guid == guid && kept.shown.state == DownloadState::Downloading {
                    (kept.shown.bytes, kept.shown.total_bytes) = (received, Some(total).filter(|total| *total > 0));
                }
                held += kept.shown.bytes.max(kept.shown.total_bytes.unwrap_or(0));
            }
        });
        if received.max(total) > LARGEST {
            self.download_stopped(&guid, "it is larger than 1 GiB");
        } else if held > ROOM {
            self.download_stopped(&guid, "2 GiB of downloads wait on this machine already; save or discard some first");
        } else if state == "canceled" {
            self.download_stopped(&guid, "the page or the browser cancelled it");
        } else if state == "completed" {
            tokio::task::spawn_blocking(move || {
                let read = read_whole(&self.downloads().join(&guid));
                self.download_ended(&guid, |Kept { shown, is_sealed, .. }| match read {
                    Ok((bytes, sha256, start)) => {
                        *is_sealed = google::holds_client(&String::from_utf8_lossy(&start));
                        let (kind, warning) = classify(&shown.name, &start[..start.len().min(512)]);
                        (shown.state, shown.bytes, shown.sha256) = (DownloadState::Done, bytes, Some(sha256));
                        (shown.kind, shown.warning) = (Some(kind), warning);
                    }
                    Err(error) => {
                        (shown.state, shown.reason) =
                            (DownloadState::Failed, Some(format!("it could not be read: {error}")));
                    }
                });
            });
        }
    }

    fn download_stopped(&'static self, guid: &str, why: &str) {
        self.download_ended(guid, |Kept { shown, .. }| {
            (shown.state, shown.reason) = (DownloadState::Canceled, Some(why.into()));
        });
    }

    /// One that ended is kept for a while: its file if it is whole, and why it is not if it is not.
    fn download_ended(&'static self, guid: &str, end: impl FnOnce(&mut Kept)) {
        let mut stopped = None;
        self.browsers.downloads.0.send_modify(|all| {
            let running = |kept: &&mut Kept| kept.guid == guid && kept.shown.state == DownloadState::Downloading;
            if let Some(kept) = all.iter_mut().find(running) {
                end(kept);
                stopped = (kept.shown.state != DownloadState::Done).then(|| kept.chrome.clone());
            }
        });
        if let Some(chrome) = stopped {
            chrome.cancel(guid);
            self.delete(guid);
        }
        let guid = guid.to_string();
        tokio::spawn(async move {
            sleep(KEPT).await;
            self.forget_downloads(|kept| kept.guid == guid);
        });
    }

    /// The browser is gone, and what it was still downloading with it.
    pub(super) fn downloads_lost(&'static self, chrome: &Arc<Chrome>) {
        let running =
            |kept: &&Kept| Arc::ptr_eq(&kept.chrome, chrome) && kept.shown.state == DownloadState::Downloading;
        let lost: Vec<_> =
            self.browsers.downloads.0.borrow().iter().filter(running).map(|kept| kept.guid.clone()).collect();
        lost.iter().for_each(|guid| self.download_stopped(guid, "the browser closed before its end"));
    }

    fn forget_downloads(&self, which: impl Fn(&Kept) -> bool) {
        let mut gone = vec![];
        self.browsers.downloads.0.send_modify(|all| gone.extend(all.extract_if(.., |kept| which(kept))));
        for Kept { chrome, guid, shown, .. } in gone {
            if shown.state == DownloadState::Downloading {
                chrome.cancel(&guid);
            }
            self.delete(&guid);
        }
    }

    pub(super) fn forget_downloads_of(&self, thread: ThreadId) {
        self.forget_downloads(|kept| kept.thread == thread);
    }

    fn delete(&self, guid: &str) {
        let file = self.downloads().join(guid);
        if let Err(error) = fs::remove_file(&file)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log!("the download {} stays until the next browser: {error}", file.display());
        }
    }

    pub(super) fn downloads_of(&self, thread: ThreadId) -> Vec<Download> {
        let all = self.browsers.downloads.0.borrow();
        all.iter().filter(|kept| kept.thread == thread).map(|kept| kept.shown.clone()).collect()
    }

    fn download(&self, thread: ThreadId, id: &str) -> Result<(Download, String)> {
        let all = self.browsers.downloads.0.borrow();
        let Some(kept) = all.iter().find(|kept| kept.thread == thread && kept.shown.id == id) else {
            refuse!("There is no download {id} in this conversation; boite browser downloads lists them.")
        };
        Ok((kept.shown.clone(), kept.guid.clone()))
    }

    /// Gives the core a whole file, which is not there any more after that.
    pub async fn take_download(&'static self, thread: ThreadId, id: &str, most: u64) -> Result<Vec<u8>> {
        let (shown, guid) = self.download(thread, id)?;
        if shown.state != DownloadState::Done {
            refuse!("Download {id} is not done; boite browser downloads says how it is.");
        }
        let file = self.downloads().join(&guid);
        let read = tokio::task::spawn_blocking(move || read_part(&file, 0, most + 1)).await;
        self.forget_downloads(|kept| kept.guid == guid);
        let read = read.map_err(anyhow::Error::from)??;
        if read.len() as u64 > most {
            refuse!("Download {id} is too large for what it should be; it was deleted.");
        }
        Ok(read)
    }

    fn is_sealed(&self, guid: &str) -> bool {
        self.browsers.downloads.0.borrow().iter().any(|kept| kept.guid == guid && kept.is_sealed)
    }
}

pub async fn run(app: &'static App, thread: ThreadId, action: Action) -> Result<Value> {
    Ok(match action {
        Action::DownloadWait { download_id, timeout_ms } => {
            let (end, mut all) = (
                Instant::now() + Duration::from_millis(timeout_ms.unwrap_or(WAITS)),
                app.browsers.downloads.0.subscribe(),
            );
            loop {
                let (shown, _) = app.download(thread, &download_id)?;
                let is_over = shown.state != DownloadState::Downloading;
                if is_over || !matches!(timeout_at(end.into(), all.changed()).await, Ok(Ok(()))) {
                    return Ok(json!(shown));
                }
            }
        }
        Action::DownloadRead { download_id, offset, max_bytes } => {
            let (shown, guid) = app.download(thread, &download_id)?;
            if shown.state != DownloadState::Done {
                refuse!("Download {download_id} is not done; boite browser downloads says how it is.");
            }
            if app.is_sealed(&guid) {
                refuse!(
                    "Download {download_id} holds a Google OAuth client, which no agent reads; hand it to Boite with boite mochi mail client <mailbox-id> {download_id}"
                );
            }
            let (file, most) = (app.downloads().join(guid), max_bytes.unwrap_or(CHUNK).min(CHUNK));
            let read = tokio::task::spawn_blocking(move || read_part(&file, offset, most)).await;
            let part = read.map_err(anyhow::Error::from)??;
            let next = offset + part.len() as u64;
            json!({
                "base64": BASE64_STANDARD.encode(part), "nextOffset": next, "done": next >= shown.bytes,
                "bytes": shown.bytes, "sha256": shown.sha256,
            })
        }
        Action::DownloadDiscard { download_id } => {
            let (_, guid) = app.download(thread, &download_id)?;
            app.forget_downloads(|kept| kept.guid == guid);
            json!({ "ok": true })
        }
        _ => json!({ "downloads": app.downloads_of(thread) }),
    })
}

/// How large a file is, its sum, and how it begins: a file of settings is there whole.
fn read_whole(path: &Path) -> anyhow::Result<(u64, String, Vec<u8>)> {
    let (mut file, mut sum, mut bytes) = (File::open(path)?, Context::new(&SHA256), 0);
    let (mut buffer, mut start) = (vec![0; 256 << 10], vec![]);
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        start.extend(&buffer[..read.min(START - start.len())]);
        sum.update(&buffer[..read]);
        bytes += read as u64;
    }
    let sum = token::hex(sum.finish());
    Ok((bytes, sum, start))
}

fn read_part(path: &Path, offset: u64, most: u64) -> anyhow::Result<Vec<u8>> {
    let (mut file, mut part) = (File::open(path)?, vec![]);
    file.seek(SeekFrom::Start(offset))?;
    file.take(most).read_to_end(&mut part)?;
    Ok(part)
}

/// The address without what can be a secret in it, nor a whole file.
fn plain(url: &str) -> String {
    let inline = ["data:", "blob:"].into_iter().find(|kind| url.starts_with(kind));
    inline.map_or_else(|| url.split(['?', '#']).next().unwrap_or_default().into(), Into::into)
}

/// A name that a page chose, made one that any system takes and that names nothing but a file.
fn named(said: &str) -> String {
    let last = said.rsplit(['/', '\\']).next().unwrap_or_default();
    let plain = |letter: char| if letter.is_control() || "<>:\"|?*".contains(letter) { '_' } else { letter };
    let name: String = last.chars().take(200).map(plain).collect();
    let name = name.trim_matches(|letter: char| letter == '.' || letter.is_whitespace());
    let device = name.split('.').next().unwrap_or_default().to_lowercase();
    let is_device = matches!(device.as_str(), "con" | "prn" | "aux" | "nul")
        || matches!(device.strip_prefix("com").or(device.strip_prefix("lpt")), Some(rest) if rest.len() == 1);
    match name {
        "" => "download".into(),
        name if is_device => format!("_{name}"),
        name => name.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_of_a_page_is_the_name_of_a_file() {
        for (said, name) in [
            ("report.pdf", "report.pdf"),
            ("../../etc/passwd", "passwd"),
            ("C:\\Users\\a.txt", "a.txt"),
            (" .hidden. ", "hidden"),
            ("a<b>:c?.txt", "a_b__c_.txt"),
            ("con.txt", "_con.txt"),
            ("..", "download"),
        ] {
            assert_eq!(named(said), name, "{said}");
        }
    }

    #[test]
    fn an_address_is_told_without_its_secrets() {
        assert_eq!(plain("https://a.b/c.zip?token=x#y"), "https://a.b/c.zip");
        assert_eq!(plain("data:text/plain,secret"), "data:");
    }
}
