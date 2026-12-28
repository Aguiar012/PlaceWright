//! What payment providers tell the coordinator: each notification is looked into on a
//! thread of its own, which may wait for the provider's servers and for the data store,
//! and marks the order it is of as paid. The game servers see that in the data store they
//! share with it. Nothing here gives a player anything.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::Router;
use placewright_payments::{notify_path, settle, Asks, Provider, Settings, Settled};
use placewright_roles::DataStore;
use tokio::sync::{mpsc, oneshot};

/// How many notifications may wait their turn. One sent past them is told to come later.
const MOST_WAITING: usize = 64;

/// How long a provider waits for its answer at most: a notification still being looked
/// into then goes on, and the provider is told to send it again.
const PATIENCE: Duration = Duration::from_secs(25);

struct Notification {
    body: String,
    answer: oneshot::Sender<StatusCode>,
}

/// The way in for one provider's notifications.
#[derive(Clone)]
pub struct Payments {
    provider: &'static dyn Provider,
    send: mpsc::Sender<Notification>,
}

/// The time now, in milliseconds since 1970.
pub type Now = fn() -> u64;

impl Payments {
    /// Starts taking notifications for a provider. `open` opens the game's data store, on
    /// the thread that uses it. The thread ends when nothing is left to send to it.
    pub fn start(
        provider: &'static dyn Provider,
        settings: Settings,
        asks: Box<dyn Asks>,
        now: Now,
        open: impl FnOnce() -> Result<Box<dyn DataStore>, String> + Send + 'static,
    ) -> Result<Payments, String> {
        let (send, mut notifications) = mpsc::channel::<Notification>(MOST_WAITING);
        let (opened, is_open) = std::sync::mpsc::channel();
        let work = move || {
            let mut store = match open() {
                Ok(store) => store,
                Err(why) => return drop(opened.send(Err(why))),
            };
            let _ = opened.send(Ok(()));
            while let Some(Notification { body, answer }) = notifications.blocking_recv() {
                let settled = settle(provider, &settings, &body, &*asks, &mut *store, now());
                // Anyone may send anything here: only what names an order is worth a line.
                if let Some(order) = provider.names(&body) {
                    let what = match &settled {
                        Settled::Paid => "is paid".to_owned(),
                        Settled::Ignored(why) => format!("is not taken for paid: {why}"),
                        Settled::Later(why) => format!("cannot be looked into now: {why}"),
                    };
                    eprintln!("placewright-server: payments: order {order} {what}");
                }
                let _ = answer.send(match settled {
                    // It is done with, whatever it was: it need not be sent again.
                    Settled::Paid | Settled::Ignored(_) => StatusCode::OK,
                    Settled::Later(_) => StatusCode::SERVICE_UNAVAILABLE,
                });
            }
        };
        std::thread::Builder::new()
            .name("payments".to_owned())
            .spawn(work)
            .map_err(|error| format!("cannot start the payments' thread: {error}"))?;
        is_open
            .recv()
            .unwrap_or_else(|_| Err("the payments' thread stopped".to_owned()))?;
        Ok(Payments { provider, send })
    }

    /// The route the provider sends its notifications to.
    pub(crate) fn routes<S: Clone + Send + Sync + 'static>(&self) -> Router<S> {
        Router::new()
            .route(&notify_path(self.provider.name()), post(notified))
            .with_state(Arc::new(self.clone()))
    }
}

async fn notified(State(payments): State<Arc<Payments>>, body: Bytes) -> StatusCode {
    let Ok(body) = String::from_utf8(body.to_vec()) else {
        return StatusCode::BAD_REQUEST;
    };
    let (answer, answered) = oneshot::channel();
    let sent = payments.send.try_send(Notification { body, answer });
    if sent.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    match tokio::time::timeout(PATIENCE, answered).await {
        Ok(Ok(status)) => status,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}
