use std::io;
use std::path::{Component, Path, PathBuf};

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::http::json_response;

const INDEX: &str = "index.html";

#[derive(Debug, Clone)]
pub enum Dashboard {
    Dir(PathBuf),
    #[cfg(feature = "embed-dashboard")]
    Embedded,
}

#[cfg(feature = "embed-dashboard")]
#[derive(rust_embed::RustEmbed)]
#[folder = "../../web/build/"]
struct Assets;

struct Asset {
    body: Vec<u8>,
    path: String,
}

impl Dashboard {
    pub fn from_dir(dir: impl Into<PathBuf>) -> Option<Self> {
        let dir = dir.into();
        dir.join(INDEX).is_file().then_some(Self::Dir(dir))
    }

    pub async fn respond(&self, path: &str) -> Option<Response> {
        let clean = clean_path(path)?;
        match self.read(&clean).await {
            Ok(Some(asset)) => return Some(asset_response(asset)),
            Ok(None) => {}
            Err(failure) => return Some(failure.response()),
        }
        let has_extension = Path::new(&clean).extension().is_some();
        if has_extension {
            return None;
        }
        match self.read(INDEX).await {
            Ok(asset) => asset.map(asset_response),
            Err(failure) => Some(failure.response()),
        }
    }

    async fn read(&self, relative: &str) -> Result<Option<Asset>, ReadFailure> {
        let relative = if relative.is_empty() { INDEX } else { relative };
        match self {
            Self::Dir(dir) => {
                let mut target = dir.join(relative);
                let mut shown = relative.to_owned();
                if target.is_dir() {
                    target = target.join(INDEX);
                    shown = format!("{}/{INDEX}", relative.trim_end_matches('/'));
                }
                match tokio::fs::read(&target).await {
                    Ok(body) => Ok(Some(Asset {
                        body,
                        path: target.to_string_lossy().into_owned(),
                    })),
                    Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
                    Err(source) => Err(ReadFailure {
                        relative: shown,
                        source,
                    }),
                }
            }
            #[cfg(feature = "embed-dashboard")]
            Self::Embedded => Ok(Assets::get(relative)
                .or_else(|| Assets::get(&format!("{}/{INDEX}", relative.trim_end_matches('/'))))
                .map(|file| Asset {
                    body: file.data.into_owned(),
                    path: relative.to_owned(),
                })),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("read the dashboard file {relative}: {source}")]
struct ReadFailure {
    relative: String,
    #[source]
    source: io::Error,
}

impl ReadFailure {
    fn response(&self) -> Response {
        tracing::error!(error = %self, "dashboard file not served");
        json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": self.to_string() }),
        )
    }
}

fn clean_path(raw: &str) -> Option<String> {
    let decoded = percent_decode(raw)?;
    let mut parts = Vec::new();
    for component in Path::new(decoded.trim_start_matches('/')).components() {
        match component {
            Component::Normal(part) => {
                let part = part.to_str()?;
                if part.contains(['\\', '\0']) {
                    return None;
                }
                parts.push(part.to_owned());
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = raw.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn asset_response(asset: Asset) -> Response {
    let mime = mime_guess::from_path(&asset.path).first_or_octet_stream();
    let cache =
        if asset.path.contains("/_app/immutable/") || asset.path.starts_with("_app/immutable/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
    let mut response = (StatusCode::OK, asset.body).into_response();
    let headers = response.headers_mut();
    match HeaderValue::from_str(mime.as_ref()) {
        Ok(value) => {
            headers.insert(header::CONTENT_TYPE, value);
        }
        Err(err) => {
            tracing::warn!(mime = %mime, error = %err, "dashboard file served without a content type");
        }
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

#[cfg(test)]
mod tests {
    use http_body_util::BodyExt;
    use rstest::rstest;

    use super::*;

    fn site() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(INDEX), "<html>").unwrap();
        std::fs::create_dir_all(dir.path().join("broken").join(INDEX)).unwrap();
        dir
    }

    #[rstest]
    #[case::unreadable_file("/broken", Some(StatusCode::INTERNAL_SERVER_ERROR))]
    #[case::missing_asset("/missing.js", None)]
    #[case::spa_route("/agents/1", Some(StatusCode::OK))]
    #[tokio::test]
    async fn only_a_missing_file_falls_through(
        #[case] path: &str,
        #[case] status: Option<StatusCode>,
    ) {
        let dir = site();
        let dashboard = Dashboard::from_dir(dir.path()).unwrap();
        let response = dashboard.respond(path).await;
        assert_eq!(response.map(|r| r.status()), status, "{path}");
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_named_in_the_answer() {
        let dir = site();
        let dashboard = Dashboard::from_dir(dir.path()).unwrap();
        let response = dashboard.respond("/broken").await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let error = body["error"].as_str().unwrap();
        assert!(
            error.starts_with("read the dashboard file broken/index.html: "),
            "{error}"
        );
        assert!(!error.contains(&*dir.path().to_string_lossy()), "{error}");
    }

    #[test]
    fn clean_path_rejects_traversal() {
        let cases = [
            ("/", Some("")),
            ("/a/b.js", Some("a/b.js")),
            ("/a/./b", Some("a/b")),
            ("/../etc/passwd", None),
            ("/a/%2e%2e/b", None),
            ("/a%2Fb", Some("a/b")),
            ("/a\\b", None),
            ("/%zz", None),
        ];
        for (input, want) in cases {
            assert_eq!(clean_path(input).as_deref(), want, "{input}");
        }
    }
}
