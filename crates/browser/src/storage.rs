//! The guest key kept in the page's `localStorage`, so that a guest who loads the
//! page again is the same user, and beside it the player's login and how the player chose
//! to look.
//!
//! The item is the native key file's `plain` form: `placewright guest key 1 plain`, a
//! line end, the seed in 64 lower-case hexadecimal digits and a line end. An item that
//! is there but does not read is an error and is left as it is, since it stands for a
//! user; a key is written only where none is.

use placewright_login::{from_text, to_text, KeyStore, LoginStore, SEED_LEN};
use placewright_roles::{hex, EnterAs};
use placewright_transport::routes::{Route, RouteMemory};
use web_sys::Storage;

/// The item's name in the origin's storage.
pub const ITEM: &str = "placewright.guest-key";

/// The item that keeps how the player chose to look.
const LOOK: &str = "placewright.look";

/// What the player chose to look like in an earlier play, if they did and the page has
/// storage it may use.
pub fn look() -> Option<String> {
    LocalKeyStore::open().ok()?.storage.get_item(LOOK).ok()?
}

/// Keeps what the player chose to look like for the next play.
pub fn keep_look(look: &str) -> Result<(), String> {
    let kept = LocalKeyStore::open()?.storage.set_item(LOOK, look);
    kept.map_err(|error| format!("cannot keep your look: {error:?}"))
}

/// The item that keeps the player's login, followed by the coordinator's address where it
/// is not the page's own.
const LOGIN: &str = "placewright.login";

/// The item of the tab's own storage that keeps a trip to a provider's page.
const TRIP: &str = "placewright.trip";

/// The player's login with one coordinator, in the page's storage. A page with none it may
/// use keeps no login.
#[derive(Clone)]
pub struct LocalLoginStore {
    item: String,
}

impl LocalLoginStore {
    /// For the coordinator at `base`, or, for the empty string, the page's own.
    pub fn new(base: &str) -> LocalLoginStore {
        let base = base.trim_end_matches('/');
        LocalLoginStore {
            item: format!("{LOGIN} {base}").trim_end().to_owned(),
        }
    }
}

impl LoginStore for LocalLoginStore {
    fn load(&mut self) -> Option<EnterAs> {
        let storage = LocalKeyStore::open().ok()?.storage;
        from_text(&storage.get_item(&self.item).ok()??)
    }

    fn keep(&mut self, entry: &EnterAs) -> Result<(), String> {
        let storage = LocalKeyStore::open()?.storage;
        storage
            .set_item(&self.item, &to_text(entry))
            .map_err(|error| format!("cannot keep the login: {error:?}"))
    }

    fn forget(&mut self) {
        if let Ok(store) = LocalKeyStore::open() {
            let _ = store.storage.remove_item(&self.item);
        }
    }
}

/// The item that keeps which route reached a game server last, followed by the
/// coordinator's address where it is not the page's own.
const ROUTE: &str = "placewright.route";

/// The route that reached one coordinator's game servers last, in the page's storage, or
/// for as long as the page is open where it may use none.
pub struct LocalRoute {
    item: String,
    last: Option<Route>,
}

impl LocalRoute {
    /// For the coordinator at `base`, or, for the empty string, the page's own.
    pub fn new(base: &str) -> LocalRoute {
        let item = format!("{ROUTE} {}", base.trim_end_matches('/'));
        let item = item.trim_end().to_owned();
        let kept = LocalKeyStore::open().ok();
        let kept = kept.and_then(|store| store.storage.get_item(&item).ok()?);
        LocalRoute {
            item,
            last: kept.and_then(|name| Route::named(&name)),
        }
    }
}

impl RouteMemory for LocalRoute {
    fn last(&self) -> Option<Route> {
        self.last
    }

    fn won(&mut self, route: Route) {
        crate::log(&format!(
            "placewright-browser: connected to the game server over {}",
            if route == Route::WebSocket {
                "WebSocket, through the coordinator"
            } else {
                "WebTransport"
            }
        ));
        if self.last.replace(route) != Some(route) {
            // One that cannot be kept costs a later join a second.
            if let Ok(store) = LocalKeyStore::open() {
                let _ = store.storage.set_item(&self.item, route.name());
            }
        }
    }
}

fn tab() -> Result<Storage, String> {
    let window = web_sys::window().ok_or("the page has no window")?;
    let storage = window.session_storage().ok().flatten();
    storage.ok_or_else(|| "This page may keep nothing, so it cannot leave for another.".to_owned())
}

/// Keeps a trip until the page is back from it.
pub fn keep_trip(text: &str) -> Result<(), String> {
    let kept = tab()?.set_item(TRIP, text);
    kept.map_err(|error| format!("cannot keep the way back: {error:?}"))
}

/// The trip that was kept, which is good once.
pub fn take_trip() -> Option<String> {
    let storage = tab().ok()?;
    let trip = storage.get_item(TRIP).ok()?;
    let _ = storage.remove_item(TRIP);
    trip
}

/// The item's first line.
const FORM: &str = "placewright guest key 1 plain";

/// The page's storage as a key store.
pub struct LocalKeyStore {
    storage: Storage,
}

impl LocalKeyStore {
    /// The origin's `localStorage`, or why there is none: a page whose storage is
    /// turned off, or an origin that is opaque.
    pub fn open() -> Result<LocalKeyStore, String> {
        let window = web_sys::window().ok_or("the page has no window")?;
        match window.local_storage() {
            Ok(Some(storage)) => Ok(LocalKeyStore { storage }),
            Ok(None) => Err("the page has no local storage".to_owned()),
            Err(error) => Err(format!(
                "the page's local storage is closed to it: {error:?}"
            )),
        }
    }

    fn read(&self) -> Result<Option<String>, String> {
        self.storage
            .get_item(ITEM)
            .map_err(|error| format!("cannot read the guest key: {error:?}"))
    }
}

impl KeyStore for LocalKeyStore {
    fn load(&mut self) -> Result<Option<[u8; SEED_LEN]>, String> {
        self.read()?.map(|text| parse(&text)).transpose()
    }

    fn keep(&mut self, seed: [u8; SEED_LEN]) -> Result<[u8; SEED_LEN], String> {
        if let Some(kept) = self.load()? {
            return Ok(kept);
        }
        self.storage
            .set_item(ITEM, &format(&seed))
            .map_err(|error| format!("cannot keep the guest key: {error:?}"))?;
        // What is there now: this seed, or one another tab kept in between.
        self.load()?
            .ok_or_else(|| "the guest key was not kept".to_owned())
    }
}

fn format(seed: &[u8; SEED_LEN]) -> String {
    format!("{FORM}\n{}\n", hex::encode(seed))
}

fn parse(text: &str) -> Result<[u8; SEED_LEN], String> {
    let unreadable = || {
        format!(
            "the guest key kept in this site's storage (`{ITEM}`) does not read; clear the \
             site's data to play as a new guest"
        )
    };
    let mut lines = text.split('\n');
    match lines.next() {
        Some(FORM) => {}
        Some(first) if first.starts_with("placewright guest key ") => {
            return Err(format!(
                "the guest key kept in this site's storage is of another form, `{first}`"
            ));
        }
        _ => return Err(unreadable()),
    }
    let digits = lines.next().ok_or_else(unreadable)?;
    if lines.next() != Some("") || lines.next().is_some() {
        return Err(unreadable());
    }
    hex::decode_array(digits).ok_or_else(unreadable)
}
