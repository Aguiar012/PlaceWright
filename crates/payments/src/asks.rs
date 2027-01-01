//! Asking the servers of a provider, of a relay or of a relay's host. Every call goes out
//! from here: none of them ever calls the game.

use std::sync::Arc;
use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Agent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

/// One request.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: Method,
    pub address: String,
    pub headers: Vec<(&'static str, String)>,
    /// Sent with any method but [`Method::Get`] and [`Method::Delete`].
    pub body: String,
}

/// An answer, whatever its status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

/// A piece of a file, or a call that may take its time.
#[derive(Clone, Copy, Debug)]
pub struct Piece<'a> {
    pub method: Method,
    pub address: &'a str,
    pub headers: &'a [(&'static str, String)],
    pub body: &'a [u8],
    /// How long it may take, its answer with it.
    pub wait: Duration,
}

/// What came back of a piece: the answer, and the headers by which a file is sent on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Took {
    pub reply: Reply,
    /// `Location`: where the file is to be sent.
    pub location: Option<String>,
    /// `Range`: what of the file is there.
    pub range: Option<String>,
}

/// Asks a provider's servers. Each call waits for its answer, on a thread that may. An
/// error is of the connection alone.
pub trait Asks: Send + Sync {
    fn ask(&self, request: &Request) -> Result<Reply, String>;

    /// The same with bytes, for services that take files.
    fn send(&self, _: &Piece<'_>) -> Result<Took, String> {
        Err("no files can be sent from here".to_owned())
    }
}

impl<A: Asks + ?Sized> Asks for Box<A> {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        (**self).ask(request)
    }

    fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
        (**self).send(piece)
    }
}

impl<A: Asks + ?Sized> Asks for &A {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        (**self).ask(request)
    }

    fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
        (**self).send(piece)
    }
}

/// Whether a text can be a part of an address, as every id a provider gives can.
pub(crate) fn is_plain(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The most bytes of an answer that are read.
const LARGEST: u64 = 256 * 1024;

/// The internet, over HTTPS alone.
pub struct Internet(Agent);

impl Default for Internet {
    fn default() -> Internet {
        Internet::new(true)
    }
}

impl Internet {
    /// Over HTTPS alone, but for a test of this machine's own.
    fn new(https_only: bool) -> Internet {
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
            .https_only(https_only)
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
            Method::Get | Method::Delete => {
                let mut asked = match request.method {
                    Method::Get => self.0.get(&request.address),
                    _ => self.0.delete(&request.address),
                };
                for (name, value) in &request.headers {
                    asked = asked.header(*name, value);
                }
                asked.call()
            }
            Method::Post | Method::Put | Method::Patch => {
                let address = &request.address;
                let mut asked = match request.method {
                    Method::Put => self.0.put(address),
                    Method::Patch => self.0.patch(address),
                    _ => self.0.post(address),
                };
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

    fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
        let method = match piece.method {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        };
        let mut asked = ureq::http::Request::builder()
            .method(method)
            .uri(piece.address);
        for (name, value) in piece.headers {
            asked = asked.header(*name, value);
        }
        let takes_body = !matches!(piece.method, Method::Get | Method::Delete);
        // The address of a file being sent lets anyone send it on, so it is not repeated.
        let damaged = |_| "the address is none".to_owned();
        let wait = Some(piece.wait);
        let answer = if takes_body {
            let asked = asked.body(piece.body).map_err(damaged)?;
            let asked = self.0.configure_request(asked).timeout_global(wait);
            self.0.run(asked.build())
        } else {
            let asked = asked.body(()).map_err(damaged)?;
            let asked = self.0.configure_request(asked).timeout_global(wait);
            self.0.run(asked.build())
        };
        let mut answer = answer.map_err(|error| error.to_string())?;
        let header = |name: &str| {
            let value = answer.headers().get(name)?.to_str().ok()?;
            Some(value.to_owned())
        };
        let (location, range) = (header("location"), header("range"));
        let status = answer.status().as_u16();
        let body = answer.body_mut().with_config().limit(LARGEST);
        let body = body.read_to_string().map_err(|error| error.to_string())?;
        Ok(Took {
            reply: Reply { status, body },
            location,
            range,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// Answers each request with the next of these, and gives what each request was.
    fn server(answers: &'static [&'static str]) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/file", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for answer in answers {
                let mut stream = BufReader::new(listener.accept().unwrap().0);
                let (mut head, mut len) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    let line = line.trim_end().to_ascii_lowercase();
                    if let Some(given) = line.strip_prefix("content-length: ") {
                        len = given.parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                    head.push_str(&line);
                    head.push('\n');
                }
                let mut body = vec![0; len];
                stream.read_exact(&mut body).unwrap();
                asked.push(head + &String::from_utf8_lossy(&body));
                let answer = format!("HTTP/1.1 {answer}\r\nConnection: close\r\n\r\n");
                stream.get_mut().write_all(answer.as_bytes()).unwrap();
            }
            asked
        });
        (address, thread)
    }

    /// Google says that it has a piece, and wants the next, with the status that elsewhere
    /// sends one on to another address.
    #[test]
    fn a_piece_goes_with_its_length_and_its_answer_is_no_redirect() {
        let (address, server) = server(&[
            "308 Resume Incomplete\r\nRange: bytes=0-2\r\nContent-Length: 0",
            "200 OK\r\nLocation: https://example.com/next\r\nContent-Length: 2\r\n\r\n{}",
            "204 No Content",
        ]);
        let internet = Internet::new(false);
        let send = |method, body: &[u8]| {
            let headers = [("Content-Range", "bytes 0-2/9".to_owned())];
            let piece = Piece {
                method,
                address: &address,
                headers: &headers,
                body,
                wait: Duration::from_secs(20),
            };
            internet.send(&piece).unwrap()
        };
        let took = send(Method::Put, b"abc");
        assert_eq!(
            (took.reply.status, took.range.as_deref()),
            (308, Some("bytes=0-2"))
        );
        let took = send(Method::Post, b"");
        assert_eq!(took.location.as_deref(), Some("https://example.com/next"));
        assert_eq!(send(Method::Delete, b"").reply.status, 204);
        let asked = server.join().unwrap();
        assert!(asked[0].starts_with("put /file") && asked[0].ends_with("abc"));
        assert!(asked[0].contains("content-range: bytes 0-2/9") && asked[0].contains("length: 3"));
        assert!(asked[1].starts_with("post /file") && asked[1].contains("content-length: 0"));
        assert!(asked[2].starts_with("delete /file"));
    }

    #[test]
    fn nothing_is_sent_but_over_https() {
        let piece = Piece {
            method: Method::Get,
            address: "http://127.0.0.1:9/",
            headers: &[],
            body: b"",
            wait: Duration::from_secs(5),
        };
        assert!(Internet::default().send(&piece).is_err());
    }
}
