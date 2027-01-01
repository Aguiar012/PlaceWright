//! The key a game's Android outputs are signed with: made once, kept in a folder of the
//! project, and read by every later build, since Android takes an update only from the
//! key that signed what it updates. It is RSA, the one kind Google Play takes for an
//! upload.

use std::fmt;
use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use placewright_native::files::{cannot_read, cannot_write, keep_secret, make_folder, write};
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY, SHA256};
use ring::rand::SystemRandom;
use ring::signature::{KeyPair, RsaKeyPair, RSA_PKCS1_SHA256};
use rsa::pkcs8::EncodePrivateKey;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

use crate::der::{key_bits, Certificate};

/// The file of the private key and its certificate, both in PEM. Whoever has it can
/// publish updates to the game.
pub const PRIVATE_FILE: &str = "android-key.pem";
/// The file of the certificate alone, in PEM: what Google Play asks for when an upload
/// key is replaced. There is nothing secret in it.
pub const CERTIFICATE_FILE: &str = "android-certificate.pem";

/// How long a key made here is, in bits: as Google Play's own.
const BITS: usize = 4096;

const CERTIFICATE: &str = "CERTIFICATE";

/// A game's signing key.
pub struct SigningKey {
    pair: RsaKeyPair,
    pem: String,
    certificate: Vec<u8>,
}

/// What a certificate is known by, as Google's consoles take it: pairs of hex with a
/// colon between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fingerprints {
    pub sha1: String,
    pub sha256: String,
}

impl SigningKey {
    /// Reads the key kept in `folder`, or makes one and keeps it there if there is none;
    /// `game` is the name its certificate is made out to. Gives the key and whether it
    /// was made now. Making one takes a few seconds.
    pub fn load_or_make(folder: &Path, game: &str) -> Result<(SigningKey, bool), String> {
        if let Some(key) = SigningKey::load(folder)? {
            return Ok((key, false));
        }
        make_folder(folder)?;
        SigningKey::generate(game, BITS)?.keep(folder)
    }

    /// The key kept in `folder`, if there is one. The certificate's own file is written
    /// again, in case it was lost.
    pub fn load(folder: &Path) -> Result<Option<SigningKey>, String> {
        let path = folder.join(PRIVATE_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(cannot_read(&path, &error)),
        };
        let key = SigningKey::from_pem(&text).map_err(|error| cannot_read(&path, &error))?;
        key.write_certificate(folder)?;
        Ok(Some(key))
    }

    /// Keeps this new key in `folder`. If another build kept one there first, that one is
    /// the game's: gives it and `false`.
    fn keep(self, folder: &Path) -> Result<(SigningKey, bool), String> {
        let path = folder.join(PRIVATE_FILE);
        let kept = keep_secret(&path, self.pem.as_bytes());
        if !kept.map_err(|error| cannot_write(&path, &error))? {
            let key = SigningKey::load(folder)?
                .ok_or_else(|| cannot_read(&path, &"it vanished as it was made"))?;
            return Ok((key, false));
        }
        self.write_certificate(folder)?;
        Ok((self, true))
    }

    fn write_certificate(&self, folder: &Path) -> Result<(), String> {
        let text = pem(CERTIFICATE, &self.certificate);
        write(folder.join(CERTIFICATE_FILE), text.as_bytes())
    }

    /// Makes a new key of `bits` from the operating system's randomness.
    pub fn generate(game: &str, bits: usize) -> Result<SigningKey, String> {
        let failed =
            |error: &dyn fmt::Display| format!("cannot make a signing key for Android: {error}");
        let mut random = rsa::rand_core::UnwrapErr(getrandom::SysRng);
        let key = rsa::PrivateKey::new(&mut random, bits).map_err(|error| failed(&error))?;
        let key = key.to_pkcs8_der().map_err(|error| failed(&error))?;
        let pair = PrivatePkcs8KeyDer::from(key.as_bytes());
        let pair = rcgen::KeyPair::try_from(&pair).map_err(|error| failed(&error))?;
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, game);
        // An app cannot be updated once its key's certificate has run out, and Google Play
        // wants one that lasts beyond 2033; so it lasts longer than any game.
        params.not_before = rcgen::date_time_ymd(2020, 1, 1);
        params.not_after = rcgen::date_time_ymd(2120, 1, 1);
        let certificate = params.self_signed(&pair).map_err(|error| failed(&error))?;
        let text = pem("PRIVATE KEY", key.as_bytes()) + &pem(CERTIFICATE, certificate.der());
        SigningKey::from_pem(&text)
    }

    /// Reads a private key and its certificate, both in PEM in one text.
    pub fn from_pem(text: &str) -> Result<SigningKey, String> {
        let key = PrivatePkcs8KeyDer::from_pem_slice(text.as_bytes())
            .map_err(|error| format!("it holds no PKCS#8 private key in PEM: {error}"))?;
        let certificate = CertificateDer::from_pem_slice(text.as_bytes())
            .map_err(|error| format!("it holds no certificate in PEM: {error}"))?
            .to_vec();
        let pair = RsaKeyPair::from_pkcs8(key.secret_pkcs8_der())
            .map_err(|error| format!("its key is not an RSA key of 2048 to 4096 bits: {error}"))?;
        let parts = Certificate::read(&certificate).ok_or("its certificate is damaged")?;
        if key_bits(parts.public_key) != Some(pair.public_key().as_ref()) {
            return Err("its certificate is for another key".to_owned());
        }
        Ok(SigningKey {
            pair,
            pem: text.to_owned(),
            certificate,
        })
    }

    /// The fingerprints of the key's certificate, which the developer registers with
    /// Google. An app that Google Play hands out is signed with a key of Play's own, so
    /// its fingerprints are others, which the Play Console shows.
    pub fn fingerprints(&self) -> Fingerprints {
        let hex = |algorithm| {
            let sum = digest(algorithm, &self.certificate);
            let pairs: Vec<String> = sum.as_ref().iter().map(|b| format!("{b:02X}")).collect();
            pairs.join(":")
        };
        Fingerprints {
            sha1: hex(&SHA1_FOR_LEGACY_USE_ONLY),
            sha256: hex(&SHA256),
        }
    }

    /// The key's certificate, as DER.
    pub fn certificate(&self) -> &[u8] {
        &self.certificate
    }

    /// The private key and its certificate, as they are kept.
    pub fn pem(&self) -> &str {
        &self.pem
    }

    /// Signs with RSA, PKCS#1 version 1.5 and SHA-256: the same bytes each time.
    pub(crate) fn sign(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let mut signature = vec![0; self.pair.public().modulus_len()];
        self.pair
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                bytes,
                &mut signature,
            )
            .map_err(|_| "cannot sign with the game's Android key".to_owned())?;
        Ok(signature)
    }
}

/// Bytes as PEM, with the label that says what they are.
fn pem(label: &str, der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let lines = text.as_bytes().chunks(64);
    let lines: String = lines
        .map(|line| String::from_utf8_lossy(line) + "\n")
        .collect();
    format!("-----BEGIN {label}-----\n{lines}-----END {label}-----\n")
}
