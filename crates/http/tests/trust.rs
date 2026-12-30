//! Which coordinators a client trusts: the game key, a public authority's certificate for
//! a domain name, and neither where only one of them will do. The authority is the
//! tests' own, given to the client in place of the public ones, so nothing here needs
//! the internet.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use placewright_http::{trust, CoordinatorUrl, GamePublicKey, HttpsClient, KeyPin};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, PublicKeyData};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::RootCertStore;

fn key() -> KeyPair {
    KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap()
}

/// A certificate authority of the test's own.
struct Authority {
    issuer: Issuer<'static, KeyPair>,
    root: CertificateDer<'static>,
}

impl Authority {
    fn new() -> Authority {
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = key();
        let root = params.self_signed(&key).unwrap().der().clone();
        Authority {
            issuer: Issuer::new(params, key),
            root,
        }
    }

    fn roots(&self) -> RootCertStore {
        let mut roots = RootCertStore::empty();
        roots.add(self.root.clone()).unwrap();
        roots
    }

    /// A certificate for `name`, valid between two years.
    fn issue(&self, name: &str, holder: &KeyPair, years: (i32, i32)) -> CertificateDer<'static> {
        let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
        params.not_before = rcgen::date_time_ymd(years.0, 1, 1);
        params.not_after = rcgen::date_time_ymd(years.1, 1, 1);
        params
            .signed_by(holder, &self.issuer)
            .unwrap()
            .der()
            .clone()
    }
}

/// Now, by any clock these tests will run by.
const VALID: (i32, i32) = (2020, 2090);

/// Serves the certificate over HTTPS from a thread, and returns the port.
fn serve(certificate: CertificateDer<'static>, key: &KeyPair) -> u16 {
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.serialize_der()));
    serve_with(trust::server_config(vec![certificate], key).unwrap())
}

fn serve_with(config: Arc<rustls::ServerConfig>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let connection = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut stream = rustls::StreamOwned::new(connection, stream);
            let mut request = [0; 2048];
            if matches!(stream.read(&mut request), Ok(1..)) {
                let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
                let _ = stream.write_all(answer);
                stream.conn.send_close_notify();
                let _ = stream.flush();
            }
        }
    });
    port
}

fn url(host: &str, port: u16) -> CoordinatorUrl {
    CoordinatorUrl::parse(&format!("https://{host}:{port}")).unwrap()
}

fn game_key(key: &KeyPair) -> GamePublicKey {
    GamePublicKey(key.subject_public_key_info())
}

/// What a client gets: nothing if it trusts the server, and else its words.
fn asked(client: Result<HttpsClient, String>) -> Result<(), String> {
    let answer = client.unwrap().request("GET", "/", None)?;
    assert_eq!(answer, (200, b"ok".to_vec()));
    Ok(())
}

const NAME: &str = "localhost";
const ADDRESS: &str = "127.0.0.1";
const NOT_THE_KEY: &str = "its certificate does not hold this game's key";

#[test]
fn a_name_is_proved_by_the_game_key_or_a_public_certificate_and_an_address_by_the_key_alone() {
    let authority = Authority::new();
    let (game, other) = (key(), key());
    let trusting = |host: &str, port: u16| {
        HttpsClient::with_authorities(url(host, port), Some(game_key(&game)), authority.roots())
    };

    // The game key, whatever else its certificate says: here it is the wrong name, long
    // expired, and no public authority's.
    let own = Authority::new().issue("elsewhere.example", &game, (2001, 2002));
    let port = serve(own, &game);
    for host in [NAME, ADDRESS] {
        asked(trusting(host, port)).unwrap();
    }

    // A public certificate for the name, which does for the name alone.
    let port = serve(authority.issue(NAME, &other, VALID), &other);
    asked(trusting(NAME, port)).unwrap();
    let why = asked(trusting(ADDRESS, port)).unwrap_err();
    assert!(why.contains(NOT_THE_KEY), "{why}");
    assert!(!why.contains("public"), "{why}");
    // Even one issued for the address itself.
    let port = serve(authority.issue(ADDRESS, &other, VALID), &other);
    let why = asked(trusting(ADDRESS, port)).unwrap_err();
    assert!(why.contains(NOT_THE_KEY), "{why}");
}

#[test]
fn a_certificate_that_is_no_good_is_refused_and_the_words_say_why() {
    let authority = Authority::new();
    let (game, other) = (key(), key());
    let self_signed = CertificateParams::new(vec![NAME.to_owned()]).unwrap();
    let rows = [
        (
            authority.issue(NAME, &other, (2001, 2002)),
            "it has expired",
        ),
        (
            authority.issue(NAME, &other, (2089, 2090)),
            "it is not valid yet, or this computer's clock is wrong",
        ),
        (
            authority.issue("play.example.com", &other, VALID),
            "it is for another name than localhost",
        ),
        (
            Authority::new().issue(NAME, &other, VALID),
            "no public authority issued it",
        ),
        (
            self_signed.self_signed(&other).unwrap().der().clone(),
            "no public authority issued it",
        ),
    ];
    for (certificate, words) in rows {
        let port = serve(certificate, &other);
        let key = Some(game_key(&game));
        let client = HttpsClient::with_authorities(url(NAME, port), key, authority.roots());
        let why = asked(client).unwrap_err();
        assert!(why.contains(NOT_THE_KEY), "{why}");
        assert!(why.contains(words), "`{words}` is not in: {why}");
    }
}

/// A server that serves a certificate anyone can fetch, but does not hold its key.
#[test]
fn a_copied_certificate_without_its_private_key_is_refused() {
    let authority = Authority::new();
    let (game, other, thief) = (key(), key(), key());
    let thief = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(thief.serialize_der()));
    for copied in [
        authority.issue(NAME, &other, VALID),
        authority.issue(NAME, &game, VALID),
    ] {
        let signer = trust::provider()
            .key_provider
            .load_private_key(thief.clone_key());
        let held = CertifiedKey::new(vec![copied], signer.unwrap());
        let config = rustls::ServerConfig::builder_with_provider(trust::provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(SingleCertAndKey::from(held)));
        let port = serve_with(Arc::new(config));
        let key = Some(game_key(&game));
        let client = HttpsClient::with_authorities(url(NAME, port), key, authority.roots());
        let why = asked(client).unwrap_err();
        assert!(why.contains("BadSignature"), "{why}");
    }
}

#[test]
fn a_game_that_is_locked_down_and_a_join_code_take_the_key_alone() {
    let authority = Authority::new();
    let (game, other) = (key(), key());
    let public = serve(authority.issue(NAME, &other, VALID), &other);
    let own = serve(authority.issue("elsewhere.example", &game, VALID), &game);
    let whole = KeyPin::Key(game_key(&game));
    let print = KeyPin::Fingerprint(game_key(&game).fingerprint());
    for pin in [whole, print] {
        for host in [NAME, ADDRESS] {
            asked(HttpsClient::pinned(url(host, own), Some(pin.clone()))).unwrap();
            let refused = HttpsClient::pinned(url(host, public), Some(pin.clone()));
            let why = asked(refused).unwrap_err();
            assert!(why.contains(NOT_THE_KEY), "{why}");
        }
    }
}

/// The list the client is built with is one that reads, and holds authorities.
#[test]
fn the_public_authorities_are_there() {
    assert!(trust::public_authorities().len() > 50);
}
