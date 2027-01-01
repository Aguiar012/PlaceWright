//! Accounts deleted while a game runs, by the player in the game and on the page of its
//! server: what is left of them, in which store, and what refuses to delete anything.

use std::net::SocketAddr;
use std::path::Path;

use placewright_http::HttpsClient;
use placewright_login::GuestKey;
use placewright_native::worker::ask_and_wait;
use placewright_replication::close;
use placewright_roles::{
    DataKey, DataReply, DataRequest, EnterAs, Erasure, GameId, LoginAsk, LoginReply, Secret,
    SignIn, UserRecords, Write,
};
use placewright_store::{SqliteDataStore, SqliteUserRecords};
use serde_json::{json, Value};

use super::running::{until, Host, Player, SAVING};
use super::support::panel::{ask, Answer};
use super::support::{folder, server, Coordinator, Process};
use super::{set_password, Hosted, NAME, PASSWORD};

const GAME: GameId = GameId(0);

fn saved(user: u64) -> DataKey {
    key("Save", &format!("Player_{user}"))
}

fn key(store: &str, key: &str) -> DataKey {
    DataKey {
        game: GAME,
        ordered: false,
        store: store.to_owned(),
        scope: "global".to_owned(),
        key: key.to_owned(),
    }
}

/// What a store holds of a key, read beside the server that writes it.
fn holds(save: &Path, key: DataKey) -> bool {
    let mut store = SqliteDataStore::open_in(save).unwrap();
    let request = DataRequest::Get(key);
    !matches!(
        ask_and_wait(&mut store, request).unwrap(),
        DataReply::Got(None)
    )
}

/// Writes a key whose writer said nothing of whose it is.
fn write(save: &Path, key: DataKey) {
    let mut store = SqliteDataStore::open_in(save).unwrap();
    let write = Write {
        value: b"{}".to_vec(),
        ..Write::default()
    };
    let request = DataRequest::Set(key, write);
    ask_and_wait(&mut store, request).unwrap();
}

fn deletions(save: &Path) -> Vec<Erasure> {
    let mut records = SqliteUserRecords::open_in(save).unwrap();
    records.deleted(GAME, 10).unwrap()
}

fn is_erased(save: &Path) -> Erasure {
    until("erased", || {
        let all = deletions(save);
        all.into_iter().next().filter(|erasure| erasure.passes > 0)
    })
}

/// A guest plays, deletes their account from the game and is put out. What the script saves
/// of them as they leave goes too, as does what it saved before, and the same guest who comes
/// back is somebody new. Another player keeps what is theirs.
#[test]
fn a_guest_who_deletes_their_account_is_put_out_and_leaves_nothing() {
    let dir = folder("admin", "guest-deletes");
    let place = dir.join("saving.rbxlx");
    std::fs::write(&place, SAVING).unwrap();
    let args = ["run", place.to_str().unwrap(), "--plain-http"];
    let game = Coordinator::start(&args, dir.join("save"));
    let mut ada = Player::arrive(game.join(1).unwrap());
    let _bob = Player::arrive(game.join(2).unwrap());
    until("both saved", || {
        (holds(&game.save, saved(1)) && holds(&game.save, saved(2))).then_some(())
    });
    write(&game.save, key("Notes", "About_1"));

    let ada_key = GuestKey::from_seed(&[1; 32]);
    let delete = LoginAsk::Delete(GAME, EnterAs::Guest);
    let reply = game.client().ask_login(&ada_key, delete);
    assert_eq!(reply, Ok(LoginReply::Deleted));
    let why = ada.closed();
    assert_eq!(why.code, close::KICKED);
    assert!(why.reason.contains("deleted"), "{}", why.reason);

    let done = is_erased(&game.save);
    assert_eq!((done.user.0, done.left), (1, 1));
    assert!(!holds(&game.save, saved(1)) && holds(&game.save, saved(2)));
    // A key of which nothing says whose it is stays, and the host is told.
    assert!(holds(&game.save, key("Notes", "About_1")));
    game.process
        .wait_for("1 key that may be about them is left");
    let (_, back) = game.join_as(1).unwrap();
    assert_eq!(back.user.0, 3);
}

/// A game stopped between a deletion and its erasing erases when it runs again.
#[test]
fn an_erasing_cut_short_goes_on_when_the_game_runs_again() {
    let dir = folder("admin", "cut-short");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    let place = dir.join("saving.rbxlx");
    std::fs::write(&place, SAVING).unwrap();
    let args = ["run", place.to_str().unwrap(), "--plain-http"];
    let mut game = Coordinator::start(&args, save.clone());
    let player = Player::arrive(game.join(1).unwrap());
    until("saved", || holds(&save, saved(1)).then_some(()));
    drop(player);
    let guest = GuestKey::from_seed(&[1; 32]);
    let delete = LoginAsk::Delete(GAME, EnterAs::Guest);
    game.client().ask_login(&guest, delete).unwrap();
    game.process.kill();
    drop(game);
    assert_eq!(deletions(&save)[0].passes, 0);
    assert!(holds(&save, saved(1)));

    let game = Coordinator::start(&args, save.clone());
    is_erased(&save);
    assert!(!holds(&save, saved(1)));
    drop(game);
}

/// Each host machine with a store of its own erases from it, the one that was away too.
#[test]
fn every_agents_own_store_is_erased() {
    let dir = folder("admin", "agents-erase");
    let coordinator = Coordinator::start(&["coordinator"], dir.join("coordinator"));
    let place = dir.join("place.rbxlx");
    std::fs::write(&place, super::support::PLACE).unwrap();
    let agent = |name: &str| {
        let save = dir.join(name);
        std::fs::create_dir_all(&save).unwrap();
        write_about(&save, 1);
        Process::start(
            server()
                .args(["agent", place.to_str().unwrap(), "--coordinator"])
                .arg(coordinator.url.to_string())
                .arg("--game-key")
                .arg(coordinator.save.join(placewright_http::PUBLIC_FILE))
                .arg("--agent-secret")
                .arg(coordinator.save.join("agent-secret"))
                .arg("--save")
                .arg(save),
        )
    };
    // They are somebody from here on, though nothing can host them yet.
    coordinator.join(1).unwrap_err();
    let _first = agent("first");
    coordinator.process.wait_for("agent 1 joined");
    let guest = GuestKey::from_seed(&[1; 32]);
    let delete = LoginAsk::Delete(GAME, EnterAs::Guest);
    coordinator.client().ask_login(&guest, delete).unwrap();
    let gone = |name: &str| {
        let save = dir.join(name);
        until("erased", || (!holds(&save, saved(1))).then_some(()));
    };
    gone("first");
    let _second = agent("second");
    gone("second");
}

/// Writes a key whose writer said it is about a user.
fn write_about(save: &Path, user: u64) {
    let mut store = SqliteDataStore::open_in(save).unwrap();
    let write = Write {
        value: b"{}".to_vec(),
        user_ids: vec![i64::try_from(user).unwrap()],
        ..Write::default()
    };
    let key = saved(user);
    ask_and_wait(&mut store, DataRequest::Set(key, write)).unwrap();
}

const ADA: &str = "ada@example.com";
const WORDS: &str = "correct horse battery";

/// What the page of the game's server asks, as a browser sends it.
struct Page(SocketAddr);

impl Page {
    fn of(game: &Coordinator) -> Page {
        let url = game.url.to_string();
        let (_, address) = url.split_once("://").unwrap();
        let address = address
            .trim_end_matches('/')
            .replace("localhost", "127.0.0.1");
        Page(address.parse().unwrap())
    }

    fn sends(&self, method: &str, path: &str, more: &[(&str, &str)], body: &str) -> Answer {
        let host = self.0.to_string();
        let headers = [&[("Host", host.as_str())], more].concat();
        ask(self.0, method, path, &headers, body).unwrap()
    }

    fn asks(&self, what: &str, body: &Value) -> Answer {
        let more = [
            ("Content-Type", "application/json"),
            ("Sec-Fetch-Site", "same-origin"),
        ];
        let path = format!("/v1/account/{what}");
        self.sends("POST", &path, &more, &body.to_string())
    }

    fn logs_in(&self, email: &str, password: &str) -> Answer {
        let body = json!({ "way": "email", "email": email, "password": password });
        self.asks("log-in", &body)
    }
}

fn register(client: &HttpsClient, key: &GuestKey) -> Result<LoginReply, String> {
    let sign_in = SignIn::Register {
        email: ADA.to_owned(),
        name: "Ada".to_owned(),
        password: Secret(WORDS.to_owned()),
    };
    client.ask_login(key, LoginAsk::SignIn(GAME, sign_in))
}

#[test]
fn an_account_is_deleted_on_the_page_and_by_nothing_less() {
    let dir = folder("admin", "page-deletes");
    let place = super::support::place(&dir);
    let args = ["run", &place, "--plain-http", "--login", "email"];
    let game = Coordinator::start(&args, dir.join("save"));
    let key = GuestKey::from_seed(&[1; 32]);
    let client = game.client();
    let Ok(LoginReply::SignedIn(playing)) = register(&client, &key) else {
        panic!("not registered");
    };
    let is_there = || {
        let mut records = SqliteUserRecords::open_in(&game.save).unwrap();
        records.person(playing.user.user).unwrap().is_some()
    };
    let page = Page::of(&game);

    let shown = page.sends("GET", "/delete-account", &[], "");
    assert_eq!(shown.status, 200);
    assert!(shown.body.contains("id=\"log-in\""));
    let policy = shown.header("content-security-policy");
    assert!(policy.contains("frame-ancestors 'none'"), "{policy}");

    // One that is not there and a wrong password read the same.
    let wrong = page.logs_in(ADA, "something else");
    let nobody = page.logs_in("bob@example.com", WORDS);
    assert_eq!((wrong.status, nobody.status), (403, 403));
    assert_eq!(wrong.json()["why"], nobody.json()["why"]);

    let logged_in = page.logs_in(ADA, WORDS);
    assert_eq!(logged_in.status, 200, "{}", logged_in.body);
    assert_eq!(logged_in.json()["name"], "Ada");
    let token = logged_in.json()["token"].as_str().unwrap().to_owned();
    let body = json!({ "token": token }).to_string();
    let delete = "/v1/account/delete";
    // A link, a form, another site and a made up login delete nothing.
    let link = format!("{delete}?token={token}");
    assert_eq!(page.sends("GET", &link, &[], "").status, 405);
    let form = [("Content-Type", "text/plain")];
    assert_eq!(page.sends("POST", delete, &form, &body).status, 403);
    for site in ["cross-site", "same-site", "none"] {
        let other = [
            ("Content-Type", "application/json"),
            ("Sec-Fetch-Site", site),
        ];
        assert_eq!(page.sends("POST", delete, &other, &body).status, 403);
    }
    let made_up = json!({ "token": "ab".repeat(32) });
    assert_eq!(page.asks("delete", &made_up).status, 403);
    assert!(page.asks("delete", &json!({ "user": 1 })).status >= 400);
    assert!(is_there());

    let done = page.asks("delete", &json!({ "token": token }));
    assert_eq!(done.status, 200, "{}", done.body);
    assert!(!is_there());
    // The login they played with is over too, and the same address makes a new account.
    let stays = EnterAs::Session(playing.token.clone());
    let no = client.join(&key, &stays, GAME, placewright_roles::PlaceId(0));
    assert!(no.unwrap_err().session_ended);
    assert_eq!(page.logs_in(ADA, WORDS).status, 403);
    let Ok(LoginReply::SignedIn(again)) = register(&client, &key) else {
        panic!("not registered again");
    };
    assert_ne!(again.user.user, playing.user.user);
    let said = game.process.said();
    for secret in [WORDS, ADA, &token] {
        assert!(!said.contains(secret), "{said}");
    }

    // Someone who tries passwords here meets the limit that logins have.
    let limit = until("too many tries", || {
        let answer = page.logs_in("bob@example.com", "guess guess guess");
        let why = answer.json()["why"].as_str().unwrap().to_owned();
        (why != nobody.json()["why"]).then_some(why)
    });
    assert!(
        limit.contains("too many") || limit.contains("Too many"),
        "{limit}"
    );
}

/// An admin deletes a player who plays: they are put out, what was written down has their number
/// alone, and a ban of theirs holds for whoever logs in as they did.
#[test]
fn an_admin_deletes_a_player_and_their_ban_stays() {
    let dir = folder("admin", "panel-deletes");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    let place = dir.join("saving.rbxlx");
    std::fs::write(&place, SAVING).unwrap();
    let hosted = Hosted::run(&dir, place.to_str().unwrap(), &[]);
    let host = Host {
        hosted: &hosted,
        cookie: hosted.sign_in(PASSWORD),
    };
    let (_, mut ada) = host.joined(1);
    let (_, mut bob) = host.joined(2);
    until("both saved", || {
        (holds(&save, saved(1)) && holds(&save, saved(2))).then_some(())
    });
    let wrong = json!({ "user": 1, "password": "something else" });
    host.refused("players/delete", &wrong);
    let nobody = json!({ "user": 9, "password": PASSWORD });
    assert!(host
        .refused("players/delete", &nobody)
        .contains("no player"));
    host.done(
        "players/delete",
        &json!({ "user": 1, "password": PASSWORD }),
    );
    assert_eq!(ada.closed().code, close::KICKED);
    assert_eq!(host.last_action(), "Deleted the account of user 1");
    let shown = until("erased", || {
        let list = host.read("players/deleted");
        (list["players"][0]["erased"] == true).then(|| list["players"][0].clone())
    });
    assert_eq!((&shown["id"], &shown["left"]), (&json!(1), &json!(0)));
    assert!(!holds(&save, saved(1)));
    // What nothing says it is about them, the admin erases by hand.
    write(&save, key("Notes", "About_1"));
    let at = json!({ "ordered": false, "store": "Notes", "scope": "global", "key": "About_1" });
    let erase = json!({ "password": PASSWORD, "at": at });
    host.done("data/erase", &erase);
    assert!(!holds(&save, key("Notes", "About_1")));
    assert!(host.refused("data/erase", &erase).contains("no such entry"));

    let ban = json!({ "user": 2, "hours": null, "told": "Be kind.", "note": "", "address": false });
    host.done("players/ban", &ban);
    bob.closed();
    host.done(
        "players/delete",
        &json!({ "user": 2, "password": PASSWORD }),
    );
    let record = host.read("access")["actions"].to_string();
    assert!(record.contains("Banned user 2 for good"), "{record}");
    assert!(!record.contains("Guest2"), "{record}");
    // The same guest again is somebody new, and as banned as before.
    let why = hosted.game.join(2).unwrap_err();
    assert!(why.contains("Be kind."), "{why}");
    let banned = host.read("players/banned");
    assert_eq!(banned["players"][0]["id"], 3, "{banned}");
}
