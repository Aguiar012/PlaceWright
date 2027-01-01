//! A client's end of the coordinator's API: a small HTTP/1.1 client over `rustls`
//! that trusts what [`trust`] says, and the [`CoordinatorLink`] that asks through it on a
//! thread of its own.
//!
//! It speaks only what the coordinator answers with, through `placewright_http1`: one
//! request to a connection, closed after the answer. It is not a general HTTP client.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use placewright_http1::Answer;
use placewright_login::{GuestKey, NotJoined};
use placewright_roles::{
    CoordinatorLink, EnterAs, GameId, JoinAnswer, Joined, LoginAsk, LoginReply, PlaceId, ServerId,
    UserId, UserRecord,
};
use rustls::pki_types::ServerName;

use crate::api;
use crate::{trust, GamePublicKey, KeyPin};

/// How long a connect to the coordinator waits.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a request waits for its answer. A join that starts a server waits for
/// the server to load its place.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
/// The most bytes of an answer's head, and of its body.
const MOST_HEAD: usize = 16 * 1024;
const MOST_BODY: u64 = 1024 * 1024;

/// Where a coordinator is: `https://<host>[:<port>]`, or `http://` for one on this
/// machine. The host is a name, an IPv4 address or an IPv6 address in brackets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoordinatorUrl {
    /// Whether it is HTTPS.
    pub secure: bool,
    /// The host, without brackets.
    pub host: String,
    pub port: u16,
}

impl CoordinatorUrl {
    /// Reads an address, with or without a `/` at the end. Plain `http://` is taken
    /// only for this machine: `localhost`, `127.0.0.1` and the like, or `[::1]`.
    pub fn parse(text: &str) -> Result<CoordinatorUrl, String> {
        let wrong = |why: &str| format!("`{text}` is not a coordinator address: {why}");
        let (secure, rest) = if let Some(rest) = text.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = text.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err(wrong("it must start with https://"));
        };
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        if authority.contains('/') {
            return Err(wrong("it must have no path"));
        }
        let (host, port) = placewright_http1::split_authority(authority).map_err(wrong)?;
        let valid = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == ':';
        if host.is_empty() || !host.chars().all(valid) {
            return Err(wrong("the host is not a name or an address"));
        }
        let port = match port {
            Some(port) => placewright_http1::read_port(port).map_err(wrong)?,
            None if secure => 443,
            None => 80,
        };
        let url = CoordinatorUrl {
            secure,
            host: host.to_owned(),
            port,
        };
        if !secure && !url.on_this_machine() {
            return Err(wrong(
                "plain http:// is only for a coordinator on this machine; use https://",
            ));
        }
        Ok(url)
    }

    /// Whether the host names this machine.
    fn on_this_machine(&self) -> bool {
        self.host.eq_ignore_ascii_case("localhost")
            || self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }

    /// The `Host` header's value.
    pub(crate) fn authority(&self) -> String {
        placewright_http1::authority(&self.host, self.port)
    }
}

impl std::fmt::Display for CoordinatorUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        write!(f, "{scheme}://{}", self.authority())
    }
}

/// Makes requests of one coordinator, each on a connection of its own. A request
/// waits for its answer, so a game makes them on a thread of their own, as
/// [`HttpsCoordinator`] does.
#[derive(Clone)]
pub struct HttpsClient {
    url: CoordinatorUrl,
    /// `None` for plain HTTP.
    tls: Option<Arc<rustls::ClientConfig>>,
}

impl HttpsClient {
    /// A client of the coordinator at `url`, which trusts the coordinator if it holds the
    /// game key `key`, or, where `url` names it by a domain name, if it has a public
    /// authority's certificate for that name. A plain `http://` address needs no key.
    pub fn new(url: CoordinatorUrl, key: Option<GamePublicKey>) -> Result<HttpsClient, String> {
        HttpsClient::with_authorities(url, key, trust::public_authorities())
    }

    /// As [`new`](Self::new), with `authorities` in place of the public ones, for tests.
    pub fn with_authorities(
        url: CoordinatorUrl,
        key: Option<GamePublicKey>,
        authorities: rustls::RootCertStore,
    ) -> Result<HttpsClient, String> {
        HttpsClient::trusting(url, key, |key| {
            trust::CoordinatorVerifier::key_or_public(key, authorities)
        })
    }

    /// A client of the coordinator at `url`, which trusts the coordinator only if it
    /// holds the key pinned, whatever its address and its certificate: the key of a game
    /// that is locked down, or the key a join code's fingerprint names.
    pub fn pinned(url: CoordinatorUrl, pin: Option<KeyPin>) -> Result<HttpsClient, String> {
        HttpsClient::trusting(url, pin, |pin| Ok(trust::CoordinatorVerifier::pinned(pin)))
    }

    fn trusting<K>(
        url: CoordinatorUrl,
        key: Option<K>,
        verifier: impl FnOnce(K) -> Result<trust::CoordinatorVerifier, String>,
    ) -> Result<HttpsClient, String> {
        let tls = match (url.secure, key) {
            (true, Some(key)) => Some(trust::client_config(verifier(key)?)?),
            (true, None) => return Err("an https:// coordinator needs the game key".to_owned()),
            (false, _) => None,
        };
        Ok(HttpsClient { url, tls })
    }

    /// The TLS set-up its requests are made with, for a WebSocket to the same
    /// coordinator. `None` for plain HTTP.
    pub fn tls(&self) -> Option<Arc<rustls::ClientConfig>> {
        self.tls.clone()
    }

    pub fn url(&self) -> &CoordinatorUrl {
        &self.url
    }

    /// Makes one request and waits for the answer: its status and its body.
    pub fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<(u16, Vec<u8>), String> {
        let stream = self.connect()?;
        let mut headers = Vec::new();
        if let Some(body) = body {
            headers.push(("Content-Type", "application/octet-stream".to_owned()));
            headers.push(("Content-Length", body.len().to_string()));
        }
        let head = placewright_http1::request_head(method, &self.url.authority(), path, &headers);
        match &self.tls {
            None => exchange(stream, &head, body),
            Some(config) => {
                let name = ServerName::try_from(self.url.host.clone())
                    .map_err(|_| format!("`{}` is not a host name", self.url.host))?;
                let connection = rustls::ClientConnection::new(Arc::clone(config), name)
                    .map_err(|error| error.to_string())?;
                exchange(rustls::StreamOwned::new(connection, stream), &head, body)
            }
        }
        .map_err(|error| format!("{}: {error}", self.url))
    }

    fn connect(&self) -> Result<TcpStream, String> {
        placewright_http1::connect(
            &self.url.host,
            self.url.port,
            &self.url,
            CONNECT_TIMEOUT,
            ANSWER_TIMEOUT,
        )
    }

    /// Sends a frame of `placewright_login::wire` to the coordinator, and returns
    /// the frame it answers with.
    pub fn exchange(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        match self.request("POST", api::JOIN, Some(request))? {
            (200, answer) => Ok(answer),
            (status, _) => Err(format!(
                "the coordinator at {} answered with status {status}",
                self.url
            )),
        }
    }

    /// Asks to join `place` of `game` as `entry` says: as the guest `key` is, by asking
    /// for a challenge and joining with the proof, or as the user of a session. Waits
    /// for the answers.
    pub fn join(
        &self,
        key: &GuestKey,
        entry: &EnterAs,
        game: GameId,
        place: PlaceId,
    ) -> Result<(JoinAnswer, UserRecord), NotJoined> {
        let exchange = |request: &[u8]| self.exchange(request).map_err(unreachable);
        placewright_login::join(exchange, key, entry, game, place)
    }

    /// Asks something of signing in and waits for the answer. An error is words for the
    /// player. `key` is the guest that is deleted, if one is.
    pub fn ask_login(&self, key: &GuestKey, ask: LoginAsk) -> Result<LoginReply, String> {
        let exchange = |request: &[u8]| self.exchange(request).map_err(unreachable);
        placewright_login::ask_login(exchange, key, ask)
    }
}

fn unreachable(why: String) -> String {
    format!("Cannot reach the game's server: {why}")
}

/// Sends a request on a stream and reads the answer.
fn exchange(
    mut stream: impl Read + Write,
    head: &str,
    body: Option<&[u8]>,
) -> Result<(u16, Vec<u8>), String> {
    let mut request = head.as_bytes().to_vec();
    request.extend_from_slice(body.unwrap_or_default());
    stream
        .write_all(&request)
        .and_then(|()| stream.flush())
        .map_err(|error| send_failed(&error))?;
    let answer = Answer::read_head(stream, MOST_HEAD).map_err(|error| error.to_string())?;
    let status = answer.status;
    let body = answer.body(MOST_BODY).map_err(|error| error.to_string())?;
    Ok((status, body))
}

/// Words for a request that could not be sent. The TLS handshake runs on the first
/// write, so a server refused by its certificate is found here.
fn send_failed(error: &std::io::Error) -> String {
    match error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        // Our own reason reads as words, not as rustls's debug form.
        Some(rustls::Error::InvalidCertificate(rustls::CertificateError::Other(why))) => {
            format!("the server is refused: {}", why.0)
        }
        Some(tls) => format!("the secure connection failed: {tls}"),
        None => format!("cannot send the request: {error}"),
    }
}

/// What the thread is asked.
enum Ask {
    Join(EnterAs, GameId, PlaceId),
    Login(LoginAsk),
}

enum Answered {
    Join(Box<Result<(JoinAnswer, UserRecord), NotJoined>>),
    Login(Result<LoginReply, String>),
}

/// The coordinator's API, asked on a thread of its own: an ask returns at once and
/// its answer is polled for, so no frame waits on the network.
pub struct HttpsCoordinator {
    asks: mpsc::Sender<Ask>,
    answers: mpsc::Receiver<Answered>,
    entry: EnterAs,
    joins: VecDeque<Joined>,
    logins: VecDeque<Result<LoginReply, String>>,
    session_ended: bool,
}

impl HttpsCoordinator {
    /// Starts the thread that asks `client`'s coordinator. The guest is the one `key` is.
    pub fn new(client: HttpsClient, key: GuestKey) -> Result<HttpsCoordinator, String> {
        let (asks, asked) = mpsc::channel::<Ask>();
        let (answer, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("placewright-coordinator".to_owned())
            .spawn(move || {
                // Ends when the link is dropped, after the ask it is on.
                for ask in asked {
                    let answered = match ask {
                        Ask::Join(entry, game, place) => {
                            Answered::Join(Box::new(client.join(&key, &entry, game, place)))
                        }
                        Ask::Login(ask) => Answered::Login(client.ask_login(&key, ask)),
                    };
                    if answer.send(answered).is_err() {
                        return;
                    }
                }
            })
            .map_err(|error| format!("cannot start a thread for the coordinator: {error}"))?;
        Ok(HttpsCoordinator {
            asks,
            answers,
            entry: EnterAs::default(),
            joins: VecDeque::new(),
            logins: VecDeque::new(),
            session_ended: false,
        })
    }

    fn take_answers(&mut self) {
        for answered in self.answers.try_iter() {
            match answered {
                Answered::Join(joined) => {
                    self.session_ended = joined.as_ref().as_ref().is_err_and(|no| no.session_ended);
                    self.joins.push_back(joined.map_err(|no| no.why));
                }
                Answered::Login(answer) => self.logins.push_back(answer),
            }
        }
    }
}

impl CoordinatorLink for HttpsCoordinator {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        // The thread ends only when this is dropped.
        let _ = self.asks.send(Ask::Join(self.entry.clone(), game, place));
    }

    fn poll_join(&mut self) -> Option<Joined> {
        self.take_answers();
        self.joins.pop_front()
    }

    /// The game server tells the coordinator of the leave itself: a client has
    /// nothing to wait for.
    fn poll_left(&mut self, _: GameId, _: ServerId, _: UserId) -> bool {
        true
    }

    fn enter_as(&mut self, entry: EnterAs) {
        self.entry = entry;
    }

    fn session_ended(&self) -> bool {
        self.session_ended
    }

    fn ask_login(&mut self, ask: LoginAsk) {
        let _ = self.asks.send(Ask::Login(ask));
    }

    fn poll_login(&mut self) -> Option<Result<LoginReply, String>> {
        self.take_answers();
        self.logins.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinator_addresses_are_read() {
        let url = CoordinatorUrl::parse("https://example.org:8443/").unwrap();
        assert_eq!(
            url,
            CoordinatorUrl {
                secure: true,
                host: "example.org".to_owned(),
                port: 8443
            }
        );
        assert_eq!(
            CoordinatorUrl::parse("https://example.org").unwrap().port,
            443
        );
        let v6 = CoordinatorUrl::parse("https://[::1]:9").unwrap();
        assert_eq!((v6.host.as_str(), v6.port), ("::1", 9));
        assert_eq!(v6.to_string(), "https://[::1]:9");
        assert!(CoordinatorUrl::parse("http://127.0.0.1:80").is_ok());
        assert!(CoordinatorUrl::parse("http://localhost:80").is_ok());
        assert!(CoordinatorUrl::parse("http://example.org").is_err());
        assert!(CoordinatorUrl::parse("http://10.0.0.1:80").is_err());
        assert!(CoordinatorUrl::parse("ftp://example.org").is_err());
        assert!(CoordinatorUrl::parse("https://example.org:0").is_err());
        assert!(CoordinatorUrl::parse("https://example.org/v1").is_err());
        assert!(CoordinatorUrl::parse("https://").is_err());
        assert!(CoordinatorUrl::parse("https://[::1]9").is_err());
    }
}
