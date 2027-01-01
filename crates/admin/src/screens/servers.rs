//! Game servers. Not built yet: its page is `web/screens/servers.js`.

use axum::Router;

use crate::panel::Shared;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
}
