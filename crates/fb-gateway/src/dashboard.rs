//! Serves the compiled dashboard (`web/` build output) under `/` (specs
//! 8.1.2): the browser reaches the dashboard, the API and the WebSocket on
//! one origin.
//!
//! The Go gateway never served it (specs 9.0.0 says it embeds `web/` with
//! `embed`; the code does not), so in the Go deployment a separate server
//! sat in front. Here the gateway does what 8.1.2 says: the build is read
//! from a directory, or, with the `embed-dashboard` feature, compiled into
//! the binary. Any `GET` that matches no API route and no file answers the
//! SPA shell (`index.html`) when the path looks like a page (no file
//! extension), as `adapter-static` with `fallback: 'index.html'` expects.

use std::path::{Component, Path, PathBuf};

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

const INDEX: &str = "index.html";

/// Where the dashboard files come from.
#[derive(Debug, Clone)]
pub enum Dashboard {
    /// A directory holding the SvelteKit build (`web/build`).
    Dir(PathBuf),
    /// Files compiled into the binary.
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
    /// The dashboard in `dir`, if it holds an `index.html`.
    pub fn from_dir(dir: impl Into<PathBuf>) -> Option<Self> {
        let dir = dir.into();
        dir.join(INDEX).is_file().then_some(Self::Dir(dir))
    }

    /// The response for `GET path`, or `None` when the dashboard has nothing
    /// for it (so the caller answers 404).
    pub async fn respond(&self, path: &str) -> Option<Response> {
        let clean = clean_path(path)?;
        if let Some(asset) = self.read(&clean).await {
            return Some(asset_response(asset));
        }
        let has_extension = Path::new(&clean).extension().is_some();
        if has_extension {
            return None;
        }
        self.read(INDEX).await.map(asset_response)
    }

    async fn read(&self, relative: &str) -> Option<Asset> {
        let relative = if relative.is_empty() { INDEX } else { relative };
        match self {
            Self::Dir(dir) => {
                let mut target = dir.join(relative);
                if target.is_dir() {
                    target = target.join(INDEX);
                }
                let body = tokio::fs::read(&target).await.ok()?;
                Some(Asset {
                    body,
                    path: target.to_string_lossy().into_owned(),
                })
            }
            #[cfg(feature = "embed-dashboard")]
            Self::Embedded => {
                let file = Assets::get(relative).or_else(|| {
                    Assets::get(&format!("{}/{INDEX}", relative.trim_end_matches('/')))
                })?;
                Some(Asset {
                    body: file.data.into_owned(),
                    path: relative.to_owned(),
                })
            }
        }
    }
}

/// Decodes `%xx`, rejects anything that could leave the root and returns the
/// path relative to it (empty for `/`).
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
    if let Ok(value) = HeaderValue::from_str(mime.as_ref()) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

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
