//! The page's files, compiled in. They are served at `/`, and at `/admin/` for a proxy that
//! has the panel on the game's own name; every address in them is relative, or the API's.

use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;

use crate::panel::Shared;

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const SCRIPT: &str = "text/javascript; charset=utf-8";
const FONT: &str = "font/woff2";

/// A file of the page: its path from it, its type and its bytes.
type File = (&'static str, &'static str, &'static [u8]);

macro_rules! web {
    ($($path:literal as $kind:expr),* $(,)?) => {
        &[$(($path, $kind, include_bytes!(concat!("../web/", $path)))),*]
    };
}

/// The files of `web/`.
const FILES: &[File] = web![
    "chart.js" as SCRIPT,
    "index.html" as HTML,
    "lib.js" as SCRIPT,
    "page.css" as CSS,
    "page.js" as SCRIPT,
    "restart.js" as SCRIPT,
    "screens/access.js" as SCRIPT,
    "screens/data.js" as SCRIPT,
    "screens/log.js" as SCRIPT,
    "screens/overview.js" as SCRIPT,
    "screens/performance.js" as SCRIPT,
    "screens/players.js" as SCRIPT,
    "screens/purchases.js" as SCRIPT,
    "screens/servers.js" as SCRIPT,
    "screens/settings.js" as SCRIPT,
];

/// The documentation site's fonts and PlaceWright's logo.
const SHARED: &[File] = &[
    (
        "fonts/text.woff2",
        FONT,
        include_bytes!("../../../docs/theme/fonts/WixMadeforText.woff2"),
    ),
    (
        "fonts/mono.woff2",
        FONT,
        include_bytes!("../../../docs/theme/fonts/RobotoMono.woff2"),
    ),
    (
        "logo.svg",
        "image/svg+xml",
        include_bytes!("../../../branding/placewright.svg"),
    ),
];

pub(crate) fn routes() -> Router<Shared> {
    let mut router = Router::new()
        .route("/admin", get(|| async { Redirect::permanent("/admin/") }))
        .fallback(|| async { (StatusCode::NOT_FOUND, "no such path\n") });
    for &(path, kind, bytes) in FILES.iter().chain(SHARED) {
        let path = if path == "index.html" { "" } else { path };
        for root in ["/", "/admin/"] {
            let served = move || async move { file(kind, bytes) };
            router = router.route(&format!("{root}{path}"), get(served));
        }
    }
    router
}

fn file(kind: &'static str, bytes: &'static [u8]) -> Response {
    // A new version of the program is seen at the next opening; the fonts do not change.
    let kept = if kind == FONT {
        "max-age=86400"
    } else {
        "no-cache"
    };
    let headers = [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, kept)];
    (headers, bytes).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name, a line of a log or a saved value must never be read as markup or as script:
    /// what would do that is in none of the page's files, and nor is anything from
    /// elsewhere.
    #[test]
    fn nothing_in_the_page_writes_markup_or_loads_from_elsewhere() {
        for (path, _, bytes) in FILES {
            let text = std::str::from_utf8(bytes).unwrap();
            // The name of SVG's elements is an address, and is not loaded.
            let text = text.replace("http://www.w3.org/2000/svg", "");
            for wrong in [
                "innerHTML",
                "outerHTML",
                "insertAdjacentHTML",
                "document.write",
                "srcdoc",
                "DOMParser",
                "createContextualFragment",
                "eval(",
                "new Function",
                "javascript:",
                "https://",
                "http://",
            ] {
                assert!(!text.contains(wrong), "{path} has `{wrong}`");
            }
        }
    }

    /// The demo of the page, in `demo/`, answers what the panel does: every route that its
    /// sources name is there. That the answers are alike, `admin-demo.mjs` looks at.
    #[test]
    fn the_demo_has_every_route_of_the_panel() {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let demo = std::fs::read_to_string(here.join("demo/server.js")).unwrap();
        let mut routes = 0;
        for (path, _) in placewright_native::files::under(&here.join("src")) {
            let source = std::fs::read_to_string(here.join("src").join(&path)).unwrap();
            for line in source.lines() {
                let Some((_, route)) = line.split_once(".route(\"/v1/admin/") else {
                    continue;
                };
                let (name, how) = route.split_once('"').unwrap();
                for (call, method) in [("get(", "GET"), ("post(", "POST")] {
                    if how.contains(call) {
                        routes += 1;
                        let wanted = format!("\"{method} {name}\"");
                        assert!(
                            demo.contains(&wanted),
                            "the demo has no {wanted}, of {path}"
                        );
                    }
                }
            }
        }
        assert!(routes > 40, "{routes}");
    }

    #[test]
    fn every_file_of_the_page_is_compiled_in() {
        let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
        let mut there: Vec<_> = placewright_native::files::under(&web)
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        there.sort_unstable();
        let served: Vec<_> = FILES.iter().map(|(path, ..)| *path).collect();
        assert_eq!(there, served);
    }
}
