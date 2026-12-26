//! The way to a sign-in provider's own servers.

use std::sync::Arc;
use std::time::Duration;

use rustls::crypto::CryptoProvider;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::Agent;

/// Asks a provider's servers. Each call waits for its answer, on a thread that may.
pub trait Outside: Send + Sync {
    /// The text at an address.
    fn get(&self, address: &str) -> Result<String, String>;
    /// The answer to a form.
    fn post(&self, address: &str, form: &str) -> Result<String, String>;
}

/// The most an answer may hold.
const LARGEST: u64 = 512 * 1024;

/// Asks over HTTPS, trusting the public authorities.
pub struct Https(Agent);

impl Default for Https {
    fn default() -> Https {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(provider())
            .build();
        let agent = Agent::config_builder()
            .https_only(true)
            .http_status_as_error(true)
            .user_agent(concat!("PlaceWright/", env!("CARGO_PKG_VERSION")))
            .timeout_global(Some(Duration::from_secs(15)))
            .tls_config(tls)
            .build()
            .new_agent();
        Https(agent)
    }
}

/// The crypto the connection uses: `ring`, as the engine's own connections do.
#[expect(
    deprecated,
    reason = "ring is the provider the workspace links; post-quantum key exchange is a later choice"
)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn text(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<String, String> {
    let mut answer = answer.map_err(|error| error.to_string())?;
    let body = answer.body_mut().with_config().limit(LARGEST);
    body.read_to_string().map_err(|error| error.to_string())
}

impl Outside for Https {
    fn get(&self, address: &str) -> Result<String, String> {
        text(self.0.get(address).call())
    }

    fn post(&self, address: &str, form: &str) -> Result<String, String> {
        let kind = "application/x-www-form-urlencoded";
        // What is sent proves who the player is: it goes nowhere but where it is told.
        let request = self.0.post(address).config().max_redirects(0).build();
        text(request.header("Content-Type", kind).send(form))
    }
}
