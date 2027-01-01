//! What the server executable's tests share: a place, a folder for each test, and the
//! executable run as a coordinator.
#![allow(dead_code)]

pub mod panel;

use std::path::{Path, PathBuf};
use std::process::Command;

use placewright_http::{CoordinatorUrl, GamePublicKey, HttpsClient};
use placewright_login::GuestKey;
use placewright_roles::{EnterAs, GameId, JoinAnswer, PlaceId, UserRecord};

pub use placewright_testkit::process::Process;

/// An empty folder of one test's own, under the target folder. `tests` is the file of
/// tests it is in.
pub fn folder(tests: &str, name: &str) -> PathBuf {
    placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), tests, name)
}

/// A place with nothing in it.
pub const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
  </Item>
</roblox>
"#;

/// Writes [`PLACE`] in the folder and returns its path.
pub fn place(dir: &Path) -> String {
    let path = dir.join("place.rbxlx");
    std::fs::write(&path, PLACE).unwrap();
    path.to_str().unwrap().to_owned()
}

/// The server executable.
pub fn server() -> Command {
    Command::new(env!("CARGO_BIN_EXE_placewright-server"))
}

/// A coordinator's process, its save folder and how to reach it.
pub struct Coordinator {
    pub process: Process,
    pub save: PathBuf,
    pub url: CoordinatorUrl,
    /// The game key's public half, if it serves with one.
    pub key: Option<GamePublicKey>,
}

impl Coordinator {
    /// Starts the executable with `args`, which make it a coordinator, and waits until
    /// it says where it is.
    pub fn start(args: &[&str], save: PathBuf) -> Coordinator {
        let process = Process::start(server().args(args).arg("--save").arg(&save));
        Coordinator::of(process, save)
    }

    /// A coordinator that has been started, once it says where it is.
    pub fn of(mut process: Process, save: PathBuf) -> Coordinator {
        let url = process.coordinator_address();
        let url = CoordinatorUrl::parse(&url).unwrap();
        let key = std::fs::read_to_string(save.join(placewright_http::PUBLIC_FILE))
            .ok()
            .and_then(|text| GamePublicKey::from_hex(&text));
        Coordinator {
            process,
            save,
            url,
            key,
        }
    }

    /// A client of it, which trusts its key.
    pub fn client(&self) -> HttpsClient {
        HttpsClient::new(self.url.clone(), self.key.clone()).unwrap()
    }

    /// Logs in as guest `seed` and joins game 0, place 0.
    pub fn join(&self, seed: u8) -> Result<JoinAnswer, String> {
        self.join_as(seed).map(|(answer, _)| answer)
    }

    /// [`Self::join`], with who the guest is.
    pub fn join_as(&self, seed: u8) -> Result<(JoinAnswer, UserRecord), String> {
        let key = GuestKey::from_seed(&[seed; 32]);
        self.client()
            .join(&key, &EnterAs::Guest, GameId(0), PlaceId(0))
            .map_err(|no| no.why)
    }

    /// How many game servers the coordinator knows, by its health check, which shows it
    /// still works.
    pub fn servers(&self) -> usize {
        let (status, body) = self.client().request("GET", "/v1/health", None).unwrap();
        assert_eq!(status, 200);
        let health: placewright_http::api::Health = serde_json::from_slice(&body).unwrap();
        health.servers.len()
    }
}

/// The browser the browser checks run.
pub fn chrome() -> PathBuf {
    if let Some(path) = std::env::var_os("PLACEWRIGHT_CHROME") {
        return PathBuf::from(path);
    }
    let known = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ];
    known
        .iter()
        .map(PathBuf::from)
        .find(|path| path.exists())
        .expect("no Chrome found: set PLACEWRIGHT_CHROME to the browser's executable")
}
