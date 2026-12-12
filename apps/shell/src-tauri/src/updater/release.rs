//! Which release a check offers: the channel's tag from its feed branch,
//! then that release from GitHub's API, or its manifest alone when the API
//! refuses for its rate limit.
use std::{collections::HashMap, sync::Mutex, time::Duration};
use serde::Deserialize;
use crate::update_throttle::rate_limit;
use super::{offer_version, release_client, Track, DOWNLOADS, READ_TIMEOUT};

const RELEASES: &str = "https://api.github.com/repos/mtsu-dev/boite/releases";
const DESKTOP_FEED: &str = "https://raw.githubusercontent.com/mtsu-dev/boite/refs/heads/desktop-feed-";

#[derive(Deserialize)]
pub(super) struct Asset { pub(super) name: String, pub(super) browser_download_url: String }
#[derive(Deserialize)]
pub(super) struct Release {
    pub(super) tag_name: String, pub(super) draft: bool, pub(super) assets: Vec<Asset>,
    pub(super) published_at: Option<String>, pub(super) body: Option<String>,
}
impl Release {
    /// A published release known by its tag alone: its manifest at the download URL, no notes.
    fn named(tag: &str) -> Self {
        Self { tag_name: tag.into(), draft: false, published_at: None, body: None,
            assets: vec![Asset { name: "latest.json".into(), browser_download_url: format!("{}{tag}/latest.json", DOWNLOADS[0]) }] }
    }
}

pub(super) fn candidate(releases: &[Release], track: Track) -> Option<&Release> {
    releases.iter().filter(|r| !r.draft && Track::of(&r.tag_name) == track
        && r.assets.iter().any(|a| a.name == "latest.json"))
        .filter_map(|r| semver::Version::parse(r.tag_name.trim_start_matches('v')).ok().map(|v| (v, r)))
        .max_by(|a, b| a.0.cmp(&b.0)).map(|(_, r)| r)
}

/// Why a check found nothing to offer.
#[derive(Debug)]
pub(super) enum Lookup {
    Failed(String),
    /// GitHub's rate limit, with the wait it named if any.
    Limited(Option<Duration>),
}
impl From<String> for Lookup { fn from(error: String) -> Self { Self::Failed(error) } }
impl From<&str> for Lookup { fn from(error: &str) -> Self { Self::Failed(error.into()) } }

fn unix_now() -> u64 { crate::shell_log::unix_ms() / 1000 }

fn release_response(response: reqwest::Response) -> Result<reqwest::Response, Lookup> {
    let header = |name: &str| response.headers().get(name).and_then(|value| value.to_str().ok());
    if let Some(wait) = rate_limit(response.status().as_u16(), header("retry-after"),
        header("x-ratelimit-remaining"), header("x-ratelimit-reset"), unix_now()) {
        return Err(Lookup::Limited(wait));
    }
    response.error_for_status().map_err(|e| format!("Release lookup failed: {e}").into())
}

#[derive(Deserialize)]
struct Feed { tag: String }

#[derive(Clone)]
pub(super) struct FeedEntry { pub(super) tag: String, etag: Option<reqwest::header::HeaderValue> }

fn feed_version(track: Track, tag: &str) -> Result<semver::Version, String> {
    let version = tag.strip_prefix('v').and_then(|value| semver::Version::parse(value).ok())
        .ok_or_else(|| format!("Invalid desktop feed tag: {tag}"))?;
    if Track::of(tag) != track { return Err(format!("Desktop feed tag {tag} is outside the {} channel", track.name())); }
    Ok(version)
}

pub(super) async fn read_feed(client: &reqwest::Client, url: &str, track: Track, feeds: &Mutex<HashMap<Track, FeedEntry>>) -> Result<Option<FeedEntry>, Lookup> {
    let previous = feeds.lock().unwrap().get(&track).cloned();
    let mut request = client.get(url);
    if let Some(etag) = previous.as_ref().and_then(|entry| entry.etag.clone()) {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    let response = request.send().await.map_err(|e| format!("Desktop feed lookup failed: {e}"))?;
    match response.status() {
        reqwest::StatusCode::NOT_MODIFIED => return previous.map(Some).ok_or_else(|| "Desktop feed returned 304 without a cached tag".into()),
        // Releases published before the feed may still be the newest on a channel.
        reqwest::StatusCode::NOT_FOUND => return Ok(None),
        _ => {}
    }
    let response = release_response(response)?;
    let etag = response.headers().get(reqwest::header::ETAG).cloned();
    let Feed { tag } = response.json().await.map_err(|e| format!("Invalid desktop feed: {e}"))?;
    feed_version(track, &tag)?;
    let entry = FeedEntry { tag, etag };
    feeds.lock().unwrap().insert(track, entry.clone());
    Ok(Some(entry))
}

/// The release the feed names, with its notes from GitHub's API. The API
/// shares 60 anonymous calls an hour with every program on the network
/// (#1390): when it refuses for that limit, the release's manifest still sits
/// at its download URL, which counts against no quota, and the updater checks
/// its signature as for any other release. Only the notes are missing then.
pub(super) async fn tagged_release(client: &reqwest::Client, releases: &str, track: Track, tag: &str) -> Result<Release, Lookup> {
    let response = client.get(format!("{releases}/tags/{tag}")).send().await
        .map_err(|e| format!("Release lookup failed: {e}"))?;
    let release: Release = match release_response(response) {
        Ok(response) => response.json().await.map_err(|e| format!("Invalid release {tag}: {e}"))?,
        Err(Lookup::Limited(_)) => {
            crate::shell_log::warn("updater", "shell.update.limited",
                format!("GitHub refused the release lookup for its rate limit; reading {tag}'s manifest from its download URL"),
                serde_json::json!({ "tag": tag }));
            return Ok(Release::named(tag));
        }
        Err(error) => return Err(error),
    };
    if release.tag_name != tag || candidate(std::slice::from_ref(&release), track).is_none() {
        return Err(format!("Desktop feed tag {tag} must name a published release with latest.json").into());
    }
    Ok(release)
}

pub(super) async fn find_release(track: Track, current: &str, feeds: &Mutex<HashMap<Track, FeedEntry>>) -> Result<Option<Release>, Lookup> {
    let client = release_client(READ_TIMEOUT)?;
    let url = format!("{DESKTOP_FEED}{}/latest.json", track.name());
    if let Some(FeedEntry { tag, .. }) = read_feed(&client, &url, track, feeds).await? {
        let next = feed_version(track, &tag)?;
        let current = semver::Version::parse(current).map_err(|e| format!("Invalid installed Boite version: {e}"))?;
        if !offer_version(&current, &next, track) { return Ok(None); }
        return tagged_release(&client, RELEASES, track, &tag).await.map(Some);
    }
    // The listing arrives gzipped, a quarter of its size, and pages of release
    // notes grow with every nightly: a total deadline would fail every check
    // on a slow link once they are large enough.
    for page in 1..=10 {
        let response = client.get(format!("{RELEASES}?per_page=100&page={page}"))
            .send().await.map_err(|e| format!("Release lookup failed: {e}"))?;
        let releases: Vec<Release> = release_response(response)?
            .json().await.map_err(|e| format!("Invalid release list: {e}"))?;
        if let Some(selected) = candidate(&releases, track) {
            let tag = selected.tag_name.clone();
            return Ok(releases.into_iter().find(|r| r.tag_name == tag));
        }
        if releases.len() < 100 { break; }
    }
    Err(Lookup::Failed(format!("No signed {track:?} desktop release is published yet")))
}

pub(super) fn release_asset_url(release: &Release) -> Result<&str, String> {
    let asset = release.assets.iter().find(|a| a.name == "latest.json").ok_or("Release is missing latest.json")?;
    if !DOWNLOADS.iter().any(|base| asset.browser_download_url == format!("{base}{}/latest.json", release.tag_name)) {
        return Err(format!("latest.json URL must be {}{}/latest.json", DOWNLOADS[0], release.tag_name));
    }
    Ok(&asset.browser_download_url)
}
