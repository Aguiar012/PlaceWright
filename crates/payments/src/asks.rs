//! Asking a provider's own servers. Every call goes out from the game server: no provider
//! ever calls it.

use std::sync::Arc;
use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Agent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

/// One request.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: Method,
    pub address: String,
    pub headers: Vec<(&'static str, String)>,
    /// Sent with [`Method::Post`] alone.
    pub body: String,
}

/// An answer, whatever its status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

/// Asks a provider's servers. Each call waits for its answer, on a thread that may. An
/// error is of the connection alone.
pub trait Asks: Send {
    fn ask(&self, request: &Request) -> Result<Reply, String>;
}

/// The most bytes of an answer that are read.
const LARGEST: u64 = 256 * 1024;

/// The internet, over HTTPS alone.
pub struct Internet(Agent);

impl Default for Internet {
    fn default() -> Internet {
        #[expect(
            deprecated,
            reason = "ring is the provider the workspace links; post-quantum key exchange is a later choice"
        )]
        let crypto = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(crypto)
            .build();
        let agent = Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            // What is sent holds the developer's secret: it goes nowhere else.
            .max_redirects(0)
            .user_agent(concat!("PlaceWright/", env!("CARGO_PKG_VERSION")))
            .timeout_global(Some(Duration::from_secs(20)))
            .tls_config(tls)
            .build()
            .new_agent();
        Internet(agent)
    }
}

impl Asks for Internet {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        let answer = match request.method {
            Method::Get => {
                let mut asked = self.0.get(&request.address);
                for (name, value) in &request.headers {
                    asked = asked.header(*name, value);
                }
                asked.call()
            }
            Method::Post => {
                let mut asked = self.0.post(&request.address);
                for (name, value) in &request.headers {
                    asked = asked.header(*name, value);
                }
                asked.send(&request.body)
            }
        };
        let mut answer = answer.map_err(|error| error.to_string())?;
        let status = answer.status().as_u16();
        let body = answer.body_mut().with_config().limit(LARGEST);
        let body = body.read_to_string().map_err(|error| error.to_string())?;
        Ok(Reply { status, body })
    }
}
