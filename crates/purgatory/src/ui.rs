//! The dashboard: the static SvelteKit app built into `web/build`, embedded
//! in the binary (read from disk in debug builds) and served at `/ui`.
//! Unknown paths under `/ui` get `index.html` (client-side routing).
//! Without a web build, `/ui/` serves a short "dashboard not built" page.

use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/build"]
#[allow_missing = true]
struct Dashboard;

const NOT_BUILT: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>purgatory</title></head>\
<body style=\"font-family:sans-serif;padding:2rem\"><h1>purgatory</h1>\
<p>The dashboard was not built into this binary. Run <code>pnpm --filter ./web build</code>, \
then rebuild purgatory. The JSON-RPC proxy and the REST API (<code>/api/mempool</code>) work without it.</p>\
</body></html>";

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" => "text/plain; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

fn index() -> Response {
    match Dashboard::get("index.html") {
        Some(file) => (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            file.data,
        )
            .into_response(),
        None => (StatusCode::OK, Html(NOT_BUILT)).into_response(),
    }
}

/// `GET /ui` and `GET /ui/`
pub async fn root() -> Response {
    index()
}

/// `GET /ui/{*path}`: the file, else `index.html`.
pub async fn file(Path(path): Path<String>) -> Response {
    let path = path.trim_start_matches('/');
    match (!path.is_empty()).then(|| Dashboard::get(path)).flatten() {
        Some(file) => {
            // content-hashed files never change
            let cache = if path.starts_with("_app/immutable/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            (
                [
                    (header::CONTENT_TYPE, content_type(path)),
                    (header::CACHE_CONTROL, cache),
                ],
                file.data,
            )
                .into_response()
        }
        None => index(),
    }
}

/// `GET /`: the dashboard.
pub async fn redirect_root() -> Redirect {
    Redirect::to("/ui/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types() {
        assert_eq!(
            content_type("_app/immutable/entry/app.js"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            content_type("_app/immutable/assets/0.css"),
            "text/css; charset=utf-8"
        );
        assert_eq!(content_type("index.html"), "text/html; charset=utf-8");
        assert_eq!(content_type("_app/version.json"), "application/json");
        assert_eq!(content_type("unknown"), "application/octet-stream");
    }

    #[tokio::test]
    async fn unknown_paths_get_the_app_page() {
        let response = file(Path("some/route".into())).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
    }
}
