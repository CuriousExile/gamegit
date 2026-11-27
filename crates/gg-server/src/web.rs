//! Serves the single-page web UI: embedded build by default, or files from `web_dir`.

use std::borrow::Cow;

use axum::{
    extract::State,
    http::{Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};

use crate::state::AppState;

#[derive(rust_embed::Embed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
struct Assets;

async fn load(st: &AppState, path: &str) -> Option<Cow<'static, [u8]>> {
    if path
        .split('/')
        .any(|seg| seg == ".." || seg.starts_with('.'))
    {
        return None;
    }
    match &st.config.web_dir {
        Some(dir) => tokio::fs::read(dir.join(path)).await.ok().map(Cow::Owned),
        None => Assets::get(path).map(|f| f.data),
    }
}

/// Router fallback: static file if it exists; otherwise `index.html` for client-side routes.
pub async fn serve(State(st): State<AppState>, method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    if !path.is_empty() {
        if let Some(body) = load(&st, path).await {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            let cache = if path.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            return (
                [
                    (header::CONTENT_TYPE, mime.to_string()),
                    (header::CACHE_CONTROL, cache.to_string()),
                ],
                body.into_owned(),
            )
                .into_response();
        }
        // Bundle assets and root files (favicon.ico, robots.txt) are real 404s; everything else
        // — including client routes with dots like /p/game.engine — falls back to index.html.
        let is_root_file = !path.contains('/') && path.contains('.');
        if path.starts_with("assets/") || is_root_file {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    match load(&st, "index.html").await {
        Some(body) => (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            body.into_owned(),
        )
            .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            "web UI not built: run `npm run build` in web/",
        )
            .into_response(),
    }
}
