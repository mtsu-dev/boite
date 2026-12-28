//! The files of the app, for a browser. They were compressed when the app was built.

use super::{Body, reply, whole};
use bytes::Bytes;
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    header::{
        ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG,
        HeaderName, HeaderValue, IF_NONE_MATCH, VARY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
    },
};
use serde_json::json;
use std::{
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

/// What a browser finds where the core came without the app.
const NO_APP: &str = "<!doctype html><meta charset=\"utf-8\"><title>Boite core</title>\
    <p>Boite core is running; the UI is not built</p>";

pub async fn answer<B>(folder: &Path, request: &Request<B>) -> Response<Body> {
    let path = match request.uri().path() {
        "/" => "/index.html",
        path => path,
    };
    let Some(found) = File::find(folder, path, request.headers()).await else {
        if path == "/index.html" {
            let mut page = Response::new(whole(NO_APP));
            page.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static(kind(path)));
            page.headers_mut().insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static("frame-ancestors 'self'"));
            page.headers_mut().insert(X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN"));
            return page;
        }
        return reply(StatusCode::NOT_FOUND, &json!({ "error": "There is nothing here." }));
    };
    let mut response = Response::new(Body::default());
    let headers = response.headers_mut();
    let mut set =
        |name: HeaderName, value: &str| headers.insert(name, HeaderValue::from_str(value).expect("a header we wrote"));
    set(CONTENT_TYPE, kind(path));
    set(CACHE_CONTROL, cache(path));
    set(ETAG, &found.tag);
    set(VARY, "accept-encoding");
    set(X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(encoding) = found.encoding {
        set(CONTENT_ENCODING, encoding);
    }
    if matches!(path, "/index.html" | "/window.html") {
        set(CONTENT_SECURITY_POLICY, "frame-ancestors 'self'");
        set(X_FRAME_OPTIONS, "SAMEORIGIN");
    }
    if path == "/sw.js" {
        set(HeaderName::from_static("service-worker-allowed"), "/");
    }
    let known = request.headers().get(IF_NONE_MATCH).and_then(|tags| tags.to_str().ok());
    if known.is_some_and(|tags| tags.split(',').any(|tag| tag.trim().trim_start_matches("W/") == found.tag)) {
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        return response;
    }
    set(CONTENT_LENGTH, &found.content.len().to_string());
    if request.method() == Method::GET {
        *response.body_mut() = whole(found.content);
    }
    response
}

struct File {
    content: Bytes,
    encoding: Option<&'static str>,
    tag: String,
}

impl File {
    /// The smallest form of a file that the browser can read.
    async fn find(folder: &Path, path: &str, headers: &HeaderMap) -> Option<Self> {
        let inside = PathBuf::from(path.strip_prefix('/')?);
        if !inside.components().all(|part| matches!(part, Component::Normal(_))) {
            return None;
        }
        let forms = [("br", ".br"), ("gzip", ".gz")].into_iter().filter(|(encoding, _)| reads(headers, encoding));
        for (encoding, suffix) in forms.map(|(encoding, suffix)| (Some(encoding), suffix)).chain([(None, "")]) {
            let mut file = folder.join(&inside).into_os_string();
            file.push(suffix);
            if let Ok(content) = tokio::fs::read(&file).await {
                let written =
                    tokio::fs::metadata(&file).await.ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
                let tag = format!("\"{:x}-{:x}{suffix}\"", written.as_millis(), content.len());
                return Some(Self { content: content.into(), encoding, tag });
            }
        }
        None
    }
}

/// Whether a browser takes what is packed so.
pub fn reads(headers: &HeaderMap, encoding: &str) -> bool {
    let accepted = headers.get(ACCEPT_ENCODING).and_then(|accepted| accepted.to_str().ok()).unwrap_or_default();
    accepted.split(',').any(|given| {
        let (name, quality) = given.split_once(';').unwrap_or((given, ""));
        name.trim() == encoding && quality.replace(' ', "").trim_start_matches("q=").parse() != Ok(0.0)
    })
}

/// How long a browser may go without asking again. The names of the built files change with what they hold.
fn cache(path: &str) -> &'static str {
    match path.split('/').nth(1) {
        Some("assets") => "public, max-age=31536000, immutable",
        Some("fonts" | "icons") => "public, max-age=86400, stale-while-revalidate=604800",
        _ => "no-cache",
    }
}

fn kind(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("webmanifest") => "application/manifest+json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("wasm") => "application/wasm",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_page_comes_compressed_once_and_nothing_leaves_its_folder() {
        let folder = std::env::temp_dir().join(format!("boite-assets-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        std::fs::write(folder.join("assets/app.js"), "long enough").unwrap();
        std::fs::write(folder.join("assets/app.js.br"), "short").unwrap();
        let ask = |path: &str, header: Option<(HeaderName, &str)>| {
            let mut request = Request::get(path).body(()).unwrap();
            header.map(|(name, value)| request.headers_mut().insert(name, value.parse().unwrap()));
            request
        };
        let plain = answer(&folder, &ask("/assets/app.js", Some((ACCEPT_ENCODING, "br;q=0, gzip")))).await;
        assert_eq!((plain.status(), plain.headers().get(CONTENT_ENCODING)), (StatusCode::OK, None));
        let packed = answer(&folder, &ask("/assets/app.js", Some((ACCEPT_ENCODING, "gzip, br")))).await;
        assert_eq!(packed.headers()[CONTENT_ENCODING], "br");
        std::fs::write(folder.join("window.html"), "a page").unwrap();
        for page in ["/", "/window.html"] {
            let framed = answer(&folder, &ask(page, None)).await;
            assert_eq!(framed.headers()[X_FRAME_OPTIONS], "SAMEORIGIN", "{page}");
        }
        let tag = packed.headers()[ETAG].to_str().unwrap().to_string();
        let again =
            File::find(&folder, "/assets/app.js", ask("/", Some((ACCEPT_ENCODING, "br"))).headers()).await.unwrap();
        assert_eq!(again.tag, tag);
        for outside in ["/../Cargo.toml", "/assets/../../x", "/assets"] {
            assert_eq!(answer(&folder, &ask(outside, None)).await.status(), StatusCode::NOT_FOUND, "{outside}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
