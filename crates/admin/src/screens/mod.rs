//! The screens: what each one's routes are. A screen's file is its own; the crate's own
//! documentation says what a handler in one has.

mod access;
mod data;
mod heading;
mod log;
mod overview;
mod performance;
mod players;
mod purchases;
mod restart;
mod servers;
mod settings;

use axum::Router;

#[allow(
    unused_imports,
    reason = "for the Overview screen, which is not built yet"
)]
pub(crate) use purchases::sales_since;
pub(crate) use purchases::KeptTotals;

use crate::panel::Shared;

/// Every route that only someone signed in may ask.
pub(crate) fn routes() -> Router<Shared> {
    [
        heading::routes(),
        overview::routes(),
        servers::routes(),
        players::routes(),
        performance::routes(),
        log::routes(),
        purchases::routes(),
        data::routes(),
        settings::routes(),
        restart::routes(),
        access::routes(),
    ]
    .into_iter()
    .fold(Router::new(), Router::merge)
}
