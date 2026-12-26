//! Files that pages download. Each waits in a folder of its own away from every project, under a name that says
//! nothing, until an agent copies it out or an hour passed. Whoever reads the list is told what to beware of.

use super::{guard, kinds::classify};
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

pub(super) const LARGEST: u64 = 1 << 30;
/// Of every conversation together.
const ROOM: u64 = 2 << 30;
const OF_ONE: usize = 20;
const KEPT: Duration = Duration::from_secs(60 * 60);
pub(super) const CHUNK: u64 = 4 << 20;
const WAITS: u64 = 10_000;
const START: usize = 1 << 20;

#[derive(Default)]
pub struct Downloads(watch::Sender<Vec<Kept>>);

impl Downloads {
    /// Changes when a download begins, moves or ends.
    pub fn has_changed(&self) -> watch::Receiver<Vec<Kept>> {
        self.0.subscribe()
    }
}

pub struct Kept {
    thread: ThreadId,
    /// Its name in the browser, and that of its file.
    guid: String,
    chrome: Arc<Chrome>,
    shown: Download,
    /// It holds a client of Google, which no agent reads.
    sealed: bool,
}

impl App {
    /// Where every Chrome writes what it downloads.
    fn downloads(&self) -> PathBuf {
        self.dir.join("browser-downloads")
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
        let is_full = {
            let all = self.browsers.downloads.0.borrow();
            let of_one: Vec<_> = all.iter().filter(|kept| kept.thread == thread).collect();
            let over = of_one.iter().find(|kept| kept.shown.state != DownloadState::Downloading);
            (of_one.len() >= OF_ONE).then(|| over.map(|kept| kept.guid.clone()))
        };
        // The oldest that is over makes room.
        if let Some(Some(oldest)) = &is_full {
            self.forget_downloads(|kept| kept.guid == *oldest);
        }
        let shown = Download {
            id: begun
                .guid
                .chars()
                .filter(char::is_ascii_hexdigit)
                .take(12)
                .fold("dl-".into(), |id, digit| format!("{id}{digit}")),
            name: download_name(&begun.name),
            url: plain(&begun.url),
            state: DownloadState::Downloading,
            bytes: 0,
            total_bytes: None,
            started_at: Time::now(),
            sha256: None,
            kind: None,
            warning: None,
            reason: None,
        };
        let kept = Kept { thread, guid: begun.guid.clone(), chrome: chrome.clone(), shown, sealed: false };
        self.browsers.downloads.0.send_modify(|all| all.push(kept));
        if is_full == Some(None) {
            let why = format!("a conversation keeps {OF_ONE} downloads; wait for one to end or discard one");
            self.download_stopped(&begun.guid, &why);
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
                // The file of one that was stopped is gone.
                if matches!(kept.shown.state, DownloadState::Downloading | DownloadState::Done) {
                    held += kept.shown.bytes.max(kept.shown.total_bytes.unwrap_or(0));
                }
            }
        });
        if received.max(total) > LARGEST {
            self.download_stopped(&guid, "larger than 1 GiB");
        } else if held > ROOM {
            let why = "the download quarantine of this machine already holds 2 GiB; save or discard downloads first";
            self.download_stopped(&guid, why);
        } else if state == "canceled" {
            self.download_stopped(&guid, "the page or the browser cancelled it");
        } else if state == "completed" {
            host::task::spawn_blocking(move || {
                let read = read_whole(&self.downloads().join(&guid));
                self.download_ended(&guid, |Kept { shown, sealed, .. }| match read {
                    Ok((bytes, sha256, start)) => {
                        *sealed = guard::holds_client(&start);
                        shown.total_bytes = Some(bytes);
                        let (kind, warning) = classify(&shown.name, &start[..start.len().min(512)]);
                        (shown.state, shown.bytes, shown.sha256) = (DownloadState::Done, bytes, Some(sha256));
                        (shown.kind, shown.warning) = (Some(kind), warning);
                    }
                    Err(error) => {
                        (shown.state, shown.reason) =
                            (DownloadState::Failed, Some(format!("the file could not be read: {error}")));
                    }
                });
            });
        }
    }

    fn download_stopped(&'static self, guid: &str, why: &str) {
        self.download_ended(guid, |kept| {
            (kept.shown.state, kept.shown.reason) = (DownloadState::Canceled, Some(why.into()));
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
        host::task::spawn(async move {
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
        for guid in lost {
            self.download_ended(&guid, |kept| {
                let why = "the browser closed before it finished";
                (kept.shown.state, kept.shown.reason) = (DownloadState::Failed, Some(why.into()));
            });
        }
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
        // Chrome writes under the second name until it has the whole.
        for name in [guid.to_string(), format!("{guid}.crdownload")] {
            let file = self.downloads().join(name);
            if let Err(error) = fs::remove_file(&file)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                log!("the download {} stays until the next browser: {error}", file.display());
            }
        }
    }

    pub(super) fn downloads_of(&self, thread: ThreadId) -> Vec<Download> {
        let all = self.browsers.downloads.0.borrow();
        all.iter().filter(|kept| kept.thread == thread).map(|kept| kept.shown.clone()).collect()
    }

    /// The names of all there ever were a trace of, to know later which are new.
    pub(super) fn downloads_begun(&self) -> Vec<String> {
        self.browsers.downloads.0.borrow().iter().map(|kept| kept.shown.id.clone()).collect()
    }

    fn download(&self, thread: ThreadId, id: &str) -> Result<(Download, String, bool)> {
        let all = self.browsers.downloads.0.borrow();
        let Some(kept) = all.iter().find(|kept| kept.thread == thread && kept.shown.id == id) else {
            refuse!("no download {id} in this conversation; browser downloads lists them")
        };
        Ok((kept.shown.clone(), kept.guid.clone(), kept.sealed))
    }

    /// A download that the core itself reads, whatever it holds, and then deletes: how the mailbox of a mochi is given a
    /// client of Google.
    pub fn take_download(&self, thread: ThreadId, id: &str, most: u64) -> Result<Vec<u8>> {
        let (Download { state, bytes, .. }, guid, _) = self.download(thread, id)?;
        match state {
            DownloadState::Done if bytes > most => {
                refuse!("download {id} holds {bytes} bytes, more than the {most} expected")
            }
            DownloadState::Done => {}
            DownloadState::Downloading => refuse!("download {id} is still running; browser download wait {id}"),
            DownloadState::Canceled => refuse!("download {id} canceled"),
            DownloadState::Failed => refuse!("download {id} failed"),
        }
        let read = fs::read(self.downloads().join(&guid));
        self.forget_downloads(|kept| kept.guid == guid);
        Ok(read.map_err(anyhow::Error::from)?)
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
                let (shown, ..) = app.download(thread, &download_id)?;
                let is_over = shown.state != DownloadState::Downloading;
                if is_over || !matches!(timeout_at(end.into(), all.changed()).await, Ok(Ok(()))) {
                    return Ok(json!(shown));
                }
            }
        }
        Action::DownloadRead { download_id, offset, max_bytes } => {
            let (shown, guid, sealed) = app.download(thread, &download_id)?;
            let why = shown.reason.map(|why| format!(": {why}")).unwrap_or_default();
            match shown.state {
                DownloadState::Done if sealed => refuse!(
                    "download {download_id} holds a Google OAuth client, which no agent reads; hand it to Boite with \
                     boite mochi mail client <mailbox-id> {download_id}"
                ),
                DownloadState::Done => {}
                DownloadState::Downloading => refuse!(
                    "download {download_id} is still running ({} bytes so far); browser download wait {download_id}",
                    shown.bytes
                ),
                DownloadState::Canceled => refuse!("download {download_id} canceled{why}"),
                DownloadState::Failed => refuse!("download {download_id} failed{why}"),
            }
            if offset > shown.bytes {
                refuse!("download {download_id} holds {} bytes", shown.bytes);
            }
            let (file, most) = (app.downloads().join(guid), max_bytes.unwrap_or(CHUNK).min(CHUNK));
            let read = host::task::spawn_blocking(move || read_part(&file, offset, most)).await;
            let part = read.map_err(anyhow::Error::from)??;
            let next = offset + part.len() as u64;
            json!({
                "base64": BASE64_STANDARD.encode(part), "nextOffset": next, "done": next >= shown.bytes,
                "bytes": shown.bytes, "sha256": shown.sha256,
            })
        }
        Action::DownloadDiscard { download_id } => {
            let (_, guid, _) = app.download(thread, &download_id)?;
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
pub fn download_name(said: &str) -> String {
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
            assert_eq!(download_name(said), name, "{said}");
        }
    }

    #[test]
    fn an_address_is_told_without_its_secrets() {
        assert_eq!(plain("https://a.b/c.zip?token=x#y"), "https://a.b/c.zip");
        assert_eq!(plain("data:text/plain,secret"), "data:");
    }
}
