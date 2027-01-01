//! The screens of saved data and of purchases, over HTTP against a server process whose data
//! store this test writes to as a game server would, and in headless Chrome.

use std::time::{SystemTime, UNIX_EPOCH};

use placewright_native::worker::ask_and_wait;
use placewright_netstore::PostgresDataStore;
use placewright_roles::{
    Credential, DataKey, DataReply, DataRequest, GameId, Goods, Money, Order, OrderId, Outcome,
    Sale, UserAsk, UserRecords, Version, Write, LEDGER, SALES,
};
use placewright_store::{SqliteDataStore, SqliteUserRecords};

use super::*;

const MARKUP: &str = "<img src=x onerror=\"document.title='taken'\">";
const GAME: GameId = GameId(0);
const HOUR: u64 = 60 * 60 * 1000;

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap().as_millis() as u64
}

fn key(store: &str, key: &str) -> DataKey {
    DataKey::new(GAME, store, "global", key)
}

/// The game's own hand on its data, as one more of its servers.
struct Hand {
    store: SqliteDataStore,
}

impl Hand {
    fn on(hosted: &Hosted) -> Hand {
        let store = SqliteDataStore::open_in(&hosted.game.save).unwrap();
        Hand { store }
    }

    fn ask(&mut self, request: DataRequest) -> DataReply {
        ask_and_wait(&mut self.store, request).unwrap()
    }

    fn write(&mut self, key: &DataKey, write: Write) -> Version {
        match self.ask(DataRequest::Set(key.clone(), write)) {
            DataReply::Stored(version, _) => version,
            other => panic!("{other:?}"),
        }
    }

    fn set(&mut self, key: &DataKey, value: &str) -> Version {
        self.write(key, Write::new(value, now()))
    }

    fn value(&mut self, key: &DataKey) -> Option<String> {
        match self.ask(DataRequest::Get(key.clone())) {
            DataReply::Got(entry) => entry.map(|entry| String::from_utf8(entry.value).unwrap()),
            other => panic!("{other:?}"),
        }
    }

    fn sell(&mut self, sale: &Sale) {
        self.ask(sale.request(None));
    }
}

fn order(made_ms: u64, begun: Option<&str>, paid: Option<&str>) -> Order {
    Order {
        goods: Goods::Product,
        item: 71,
        robux: 300,
        through: "paypal".to_owned(),
        amount: Money::new(300, "USD"),
        place: 0,
        made_ms,
        begun: begun.map(str::to_owned),
        token: None,
        paid: paid.map(str::to_owned),
    }
}

fn order_id(user: i64, unique: &str) -> OrderId {
    OrderId {
        game: GAME,
        user,
        unique: unique.to_owned(),
    }
}

fn at(key: &DataKey) -> Value {
    json!({ "ordered": key.ordered, "store": key.store, "scope": key.scope, "key": key.key })
}

/// The part of an address that names an entry.
fn named(key: &DataKey) -> String {
    let plain = |text: &str| text.replace(' ', "%20");
    format!(
        "ordered={}&store={}&scope={}&key={}",
        key.ordered,
        plain(&key.store),
        key.scope,
        key.key
    )
}

fn read(hosted: &Hosted, path: &str, cookie: &str) -> Value {
    let answer = hosted.get(&format!("/v1/admin/{path}"), cookie);
    assert_eq!(answer.status, 200, "{path}: {}", answer.body);
    answer.json()
}

fn done_last(hosted: &Hosted, cookie: &str) -> String {
    let access = read(hosted, "access", cookie);
    access["actions"][0]["action"].as_str().unwrap().to_owned()
}

#[test]
fn an_edit_is_never_written_over_a_newer_save() {
    let hosted = Hosted::start("edit", &[]);
    let cookie = hosted.sign_in(PASSWORD);
    let mut hand = Hand::on(&hosted);
    let save = key("PlayerSave", "Player_1042");
    let written = Write {
        user_ids: vec![1042],
        metadata: Some(b"{\"v\":2}".to_vec()),
        ..Write::new("{\"coins\":1}", now())
    };
    hand.write(&save, written);
    let entry = || read(&hosted, &format!("data/entry?{}", named(&save)), &cookie);
    let shown = entry();
    assert_eq!(shown["latest"]["value"], "{\n  \"coins\": 1\n}");
    let send = |version: &Value, value: &str, password: &str| {
        let body = json!({
            "password": password, "at": at(&save), "version": version, "value": value,
        });
        hosted.send("/v1/admin/data/save", &cookie, &body)
    };
    // The game saves while the admin types.
    hand.set(&save, "{\"coins\":2}");
    let refused = send(&shown["latest"]["version"], "{\"coins\": 100}", PASSWORD);
    assert_eq!(refused.status, 409, "{}", refused.body);
    let newer = refused.json()["now"].clone();
    assert_eq!(newer["latest"]["value"], "{\n  \"coins\": 2\n}");
    assert_eq!(hand.value(&save).unwrap(), "{\"coins\":2}");

    // Not without the password, nor with what no script could have saved.
    let version = &newer["latest"]["version"];
    assert_eq!(send(version, "{\"coins\": 100}", "x").status, 403);
    let body = json!({ "at": at(&save), "version": version, "value": "1" });
    let answer = hosted.send("/v1/admin/data/save", &cookie, &body);
    assert_eq!(answer.status, 422);
    assert_eq!(hosted.send("/v1/admin/data/save", "", &body).status, 401);
    let wrong = send(version, "{\"coins\": }", PASSWORD);
    assert_eq!(wrong.status, 400);
    assert!(wrong.error().contains("Line 1"), "{}", wrong.error());
    assert_eq!(hand.value(&save).unwrap(), "{\"coins\":2}");

    // Over the newer one, which stays as an older version, with its users and notes.
    let answer = send(version, "{\n  \"coins\": 100\n}", PASSWORD);
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(hand.value(&save).unwrap(), "{\"coins\":100}");
    assert_eq!(
        done_last(&hosted, &cookie),
        "Changed PlayerSave, Player_1042"
    );
    let edited = entry();
    assert_eq!(edited["versions"]["older"][0]["version"], *version);
    assert_eq!(edited["versions"]["older"][0]["here"], false);

    // And put back, which leaves the admin's own as a version that says so.
    let put = |version: &Value, put: &Value, password: &str| {
        let body = json!({ "password": password, "at": at(&save), "version": version, "put": put });
        hosted.send("/v1/admin/data/put-back", &cookie, &body)
    };
    assert_eq!(put(&json!("1"), version, PASSWORD).status, 409);
    let latest = &edited["latest"]["version"];
    assert_eq!(put(latest, version, "x").status, 403);
    assert_eq!(put(latest, version, PASSWORD).status, 200);
    assert_eq!(hand.value(&save).unwrap(), "{\"coins\":2}");
    assert_eq!(entry()["versions"]["older"][0]["here"], true);

    // One that was removed comes back too.
    hand.ask(DataRequest::Remove {
        key: save.clone(),
        now_ms: now(),
    });
    let gone = entry();
    assert_eq!(gone["latest"], Value::Null);
    assert_eq!(put(&Value::Null, latest, PASSWORD).status, 200);
    assert_eq!(hand.value(&save).unwrap(), "{\"coins\":100}");

    // An ordered store keeps no versions, so the record has what was there.
    let best = key("BestLaps", "1042").ordered();
    hand.write(&best, Write::ranked("48217", 48217, now()));
    let shown = read(&hosted, &format!("data/entry?{}", named(&best)), &cookie);
    let send = |value: &str| {
        let version = &shown["latest"]["version"];
        let body = json!({
            "password": PASSWORD, "at": at(&best), "version": version, "value": value,
        });
        hosted.send("/v1/admin/data/save", &cookie, &body)
    };
    assert_eq!(send("\"fast\"").status, 400);
    assert_eq!(send("47000").status, 200);
    assert_eq!(
        done_last(&hosted, &cookie),
        "Changed BestLaps (ordered), 1042, from 48217 to 47000"
    );
    let ranks = read(&hosted, "data/ranks?store=BestLaps", &cookie);
    assert_eq!(ranks["ranks"], json!([{ "key": "1042", "value": 47000 }]));
}

#[test]
fn a_value_of_4_mb_is_saved_and_one_over_it_is_refused() {
    let hosted = Hosted::start("large", &[]);
    let cookie = hosted.sign_in(PASSWORD);
    let mut hand = Hand::on(&hosted);
    let save = key("PlayerSave", "1");
    let version = hand.set(&save, "1").0.to_string();
    // Each quote is two bytes in the value, and four on the way.
    let most = 4_194_304;
    let send = |len: usize| {
        let value = format!("\"{}\"", "\\\"".repeat(len / 2 - 1));
        assert_eq!(value.len(), len);
        let body = json!({
            "password": PASSWORD, "at": at(&save), "version": version, "value": value,
        });
        hosted.send("/v1/admin/data/save", &cookie, &body)
    };
    let over = send(most + 2);
    assert_eq!(over.status, 400, "{}", over.body);
    assert!(over.error().contains("4 MB"));
    assert_eq!(send(most).status, 200);
    assert_eq!(hand.value(&save).unwrap().len(), most);
}

#[test]
fn a_players_entries_are_found_and_the_engines_stores_are_refused() {
    let hosted = Hosted::start("find", &[]);
    let cookie = hosted.sign_in(PASSWORD);
    let mut hand = Hand::on(&hosted);
    let mut users = SqliteUserRecords::open_in(&hosted.game.save).unwrap();
    users
        .ask(UserAsk::Register {
            email: "ada@example.com".to_owned(),
            hash: "hash".to_owned(),
            name: "ada_l".to_owned(),
        })
        .unwrap();
    hand.set(&key("PlayerSave", "Player_1"), "1");
    hand.set(&DataKey::new(GAME, "PlayerSave", "team/red", "k/1"), "2");
    hand.set(&key("Other", "Player_11"), "1");
    let best = key("BestLaps", "1").ordered();
    hand.write(&best, Write::ranked("5", 5, now()));
    let orders = order(now(), Some("5O1"), Some("9AB"));
    let owed = order_id(1, "a1").key();
    hand.write(&owed, Write::new(orders.write(), now()));

    let people = hosted.get("/v1/admin/data/people?text=ADA", &cookie);
    assert!(!people.body.contains("example.com"), "{}", people.body);
    assert_eq!(people.json()["people"][0]["name"], "ada_l");
    let found = read(&hosted, "data/of?user=1", &cookie);
    let found = found["entries"].as_array().unwrap();
    let found: Vec<_> = found.iter().map(|found| &found["at"]).collect();
    let red = DataKey::new(GAME, "PlayerSave", "team/red", "k/1");
    let all = [key("PlayerSave", "Player_1"), red.clone(), best].map(|key| at(&key));
    assert_eq!(found, all.iter().collect::<Vec<_>>());
    // By its path, wherever the slashes are.
    let path = "data/entry?ordered=false&store=PlayerSave&path=team/red/k/1";
    assert_eq!(read(&hosted, path, &cookie)["at"], at(&red));

    let stores = read(&hosted, "data/stores?ordered=false", &cookie);
    let names = stores["stores"].as_array().unwrap().iter();
    let names: Vec<_> = names.map(|store| store["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Other", "PlayerSave"]);
    let engines = read(&hosted, "data/stores?ordered=true", &cookie);
    assert_eq!(engines["stores"].as_array().unwrap().len(), 1);

    // By requests made by hand, neither read nor written.
    let sales = DataKey::new(GAME, SALES, "sales", "1/a").ordered();
    for key in [&owed, &sales] {
        let of = named(key);
        for path in [
            format!("entry?{of}"),
            format!("entry?{of}&path=orders/1/a1"),
            format!("keys?{of}"),
            format!("ranks?{of}"),
            format!("versions?{of}&before=9"),
            format!("version?{of}&version=1"),
            format!("of?user=1&{of}"),
        ] {
            let answer = hosted.get(&format!("/v1/admin/data/{path}"), &cookie);
            assert_eq!(answer.status, 403, "{path}: {}", answer.body);
        }
        for (path, body) in [
            ("save", json!({ "value": "1", "version": "1" })),
            ("put-back", json!({ "put": "1", "version": null })),
        ] {
            let mut body = body;
            body["at"] = at(key);
            body["password"] = json!(PASSWORD);
            let answer = hosted.send(&format!("/v1/admin/data/{path}"), &cookie, &body);
            assert_eq!(answer.status, 403, "{path}: {}", answer.body);
        }
    }
    assert_eq!(hand.value(&owed), String::from_utf8(orders.write()).ok());
    assert_eq!(owed.store, LEDGER);

    // A player who is there is said to be, by the entries that are about them.
    let (_, guest) = hosted.game.join_as(1).unwrap();
    let user = guest.user.0;
    hand.set(&key("PlayerSave", &format!("Player_{user}")), "1");
    let path = format!(
        "data/entry?{}",
        named(&key("PlayerSave", &format!("Player_{user}")))
    );
    let playing = read(&hosted, &path, &cookie)["playing"].clone();
    assert_eq!(playing[0]["user"], user);
    assert_eq!(playing[0]["name"], format!("Guest{user}"));
    // Nothing kicks yet, and an edit that asks for it is not made without.
    assert_eq!(read(&hosted, "data", &cookie)["can_kick"], false);
}

#[test]
fn what_was_sold_is_in_the_history_with_what_it_comes_to() {
    let hosted = Hosted::start("sales", &[]);
    let cookie = hosted.sign_in(PASSWORD);
    let mut hand = Hand::on(&hosted);
    let mut users = SqliteUserRecords::open_in(&hosted.game.save).unwrap();
    let mut user = |id: &str, name: &str| {
        let credential = Credential::Steam(id.to_owned());
        users.user_named(&credential, Some(name)).unwrap().user.0
    };
    let (ada, bob) = (user("1", "ada_l"), user("2", "bob"));
    let today = now();
    let sale = |user: i64, unique: &str, outcome: Outcome, done: u64| {
        let order = order(done - 5, Some("5O1"), Some("9AB"));
        let name = Some("500 coins".to_owned());
        Sale::of(&order_id(user, unique), &order, name, outcome, done)
    };
    hand.sell(&sale(ada, "a1", Outcome::Given, today - 1000));
    let why = "the card was refused";
    hand.sell(&sale(
        bob,
        "b1",
        Outcome::Declined(why.to_owned()),
        today - 900,
    ));
    for n in 0..60 {
        hand.sell(&sale(
            bob,
            &format!("old{n}"),
            Outcome::Given,
            today - 48 * HOUR - n,
        ));
    }
    for (unique, order) in [
        ("o1", order(today - 800, Some("7K2"), Some("8AB"))),
        ("o2", order(today - 700, Some("5LM"), None)),
    ] {
        let key = order_id(ada, unique).key();
        hand.write(&key, Write::new(order.write(), today));
    }

    let first = read(&hosted, "purchases", &cookie);
    let sales = first["sales"].as_array().unwrap();
    assert_eq!(sales.len(), 50);
    assert_eq!(sales[0]["why"], why);
    let given = &sales[1];
    assert_eq!(
        (&given["state"], &given["name"]),
        (&json!("given"), &json!("ada_l"))
    );
    assert_eq!(
        (&given["item"], &given["amount"]),
        (&json!("500 coins"), &json!("$3.00"))
    );
    assert_eq!(
        (&given["through"], &given["payment"]),
        (&json!("PayPal"), &json!("5O1"))
    );
    let next = format!("purchases?after={}", first["next"].as_str().unwrap());
    let second = read(&hosted, &next, &cookie);
    assert_eq!(second["sales"].as_array().unwrap().len(), 12);
    assert_eq!(second["next"], Value::Null);

    let count = |path: &str| {
        let found = read(&hosted, &format!("purchases?{path}"), &cookie);
        found["sales"].as_array().unwrap().len()
    };
    assert_eq!(count("text=ada_l"), 1);
    assert_eq!(count(&format!("text={ada}")), 1);
    assert_eq!(count("text=COINS&declined=true"), 1);
    assert_eq!(count("text=nobody"), 0);
    assert_eq!(count(&format!("from={}", today - 24 * HOUR)), 2);
    assert_eq!(count(&format!("until={}", today - 48 * HOUR)), 50);

    let orders = read(&hosted, "purchases/orders", &cookie);
    let orders = orders["orders"].as_array().unwrap();
    let states: Vec<_> = orders.iter().map(|order| &order["state"]).collect();
    assert_eq!(states, ["paid", "waiting"]);
    assert_eq!(orders[0]["receipt"], "8AB");

    let day = today - 24 * HOUR;
    let day = read(&hosted, &format!("purchases/totals?from={day}"), &cookie);
    assert_eq!((&day["given"], &day["declined"]), (&json!(1), &json!(1)));
    assert_eq!(day["money"], json!(["$3.00"]));
    let all = read(&hosted, "purchases/totals", &cookie);
    assert_eq!(all["money"], json!(["$183.00"]));
    assert_eq!(all["average"], "$3.00");
}

#[test]
fn a_coordinator_with_no_database_says_that_each_host_has_its_own() {
    let dir = folder("admin", "hosts");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    let start = |more: &[&str]| {
        let args = [
            "coordinator",
            "--plain-http",
            "--admin-listen",
            "127.0.0.1:0",
        ];
        let game = Coordinator::start(&[&args[..], more].concat(), save.clone());
        let panel = panel_of(&game.process);
        Hosted { game, panel }
    };
    let hosted = start(&[]);
    let cookie = hosted.sign_in(PASSWORD);
    assert_eq!(read(&hosted, "data", &cookie)["shared"], false);
    assert_eq!(read(&hosted, "purchases", &cookie)["shared"], false);
    assert_eq!(hosted.get("/v1/admin/data/of?user=1", &cookie).status, 404);
    assert!(!save.join("data.sqlite").exists());
    drop(hosted);

    // With one that does not answer the rest goes on, and the page is not told where it is.
    let url = "postgres://someone:hidden@127.0.0.1:1/game";
    let hosted = start(&["--data-url", url]);
    let cookie = hosted.sign_in(PASSWORD);
    std::thread::scope(|scope| {
        let slow = scope.spawn(|| hosted.get("/v1/admin/data/of?user=1", &cookie));
        let began = Instant::now();
        assert_eq!(hosted.get("/v1/admin/game", &cookie).status, 200);
        assert_eq!(hosted.get("/v1/admin/data/people", &cookie).status, 200);
        assert!(began.elapsed() < Duration::from_secs(1));
        let answer = slow.join().unwrap();
        assert_eq!(answer.status, 500);
        assert!(!answer.body.contains("127.0.0.1"), "{}", answer.body);
    });
    assert!(!hosted.game.process.said().contains("hidden"));
}

/// A coordinator with the database its hosts share, which a game server of any of them
/// writes to. Needs `PLACEWRIGHT_TEST_POSTGRES`, which `scripts/db-check.sh` gives; skipped
/// without it.
#[test]
fn a_coordinator_edits_what_its_hosts_share_through_postgres() {
    let url = std::env::var("PLACEWRIGHT_TEST_POSTGRES").unwrap_or_default();
    if url.is_empty() {
        println!("SKIPPED: no PLACEWRIGHT_TEST_POSTGRES");
        return;
    }
    let mut store = PostgresDataStore::connect(&url).unwrap();
    let mut ask = |request| ask_and_wait(&mut store, request).unwrap();
    let save = key("PlayerSave", "Player_1042");
    ask(DataRequest::Set(save.clone(), Write::new("1", now())));
    let order = order(now() - 5, Some("5O1"), Some("9AB"));
    let id = order_id(1042, "a1");
    ask(Sale::of(&id, &order, None, Outcome::Given, now()).request(None));

    let dir = folder("admin", "shared").join("save");
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, NAME, PASSWORD);
    let args = [
        "coordinator",
        "--plain-http",
        "--admin-listen",
        "127.0.0.1:0",
        "--data-url",
        &url,
    ];
    let game = Coordinator::start(&args, dir);
    let panel = panel_of(&game.process);
    let hosted = Hosted { game, panel };
    let cookie = hosted.sign_in(PASSWORD);
    let found = read(&hosted, "data/of?user=1042", &cookie);
    assert_eq!(found["entries"][0]["at"], at(&save));
    let shown = read(&hosted, &format!("data/entry?{}", named(&save)), &cookie);
    let body = json!({
        "password": PASSWORD, "at": at(&save), "version": shown["latest"]["version"], "value": "2",
    });
    let send = || hosted.send("/v1/admin/data/save", &cookie, &body).status;
    assert_eq!((send(), send()), (200, 409));
    match ask(DataRequest::Get(save)) {
        DataReply::Got(Some(entry)) => assert_eq!(entry.value, b"2"),
        other => panic!("{other:?}"),
    }
    let sales = read(&hosted, "purchases", &cookie);
    assert_eq!(sales["sales"][0]["payment"], "5O1");
}

/// The two screens in headless Chrome at 1360 and 390 pixels wide, as
/// `tests/browser/admin-data.mjs` drives them, with a name, a key and a value that are
/// markup. Its pictures are in `target/tmp/admin/data/page`.
#[test]
#[ignore = "needs Chrome and Node: scripts/browser-check.sh"]
fn the_page_edits_saved_data_and_lists_purchases() {
    let hosted = Hosted::start("data", &[]);
    let mut hand = Hand::on(&hosted);
    let mut users = SqliteUserRecords::open_in(&hosted.game.save).unwrap();
    let steam = Credential::Steam("1".to_owned());
    let user = users.user_named(&steam, Some(MARKUP)).unwrap().user.0;
    let other = Credential::Steam("2".to_owned());
    let other = users.user_named(&other, Some("quillon")).unwrap().user.0;
    let at = |store: &str, hours: u64, value: &str| {
        let write = Write {
            user_ids: vec![user],
            ..Write::new(value, now() - hours * HOUR)
        };
        (key(store, &format!("Player_{user}")), write)
    };
    for (hours, coins) in [(160, 1200), (20, 1900), (2, 2300), (1, 2450)] {
        let value = json!({
            "coins": coins, "level": 17, "cars": ["Hatch", "Roadster", "Rally"],
            "equipped": "Rally", "paint": { "Rally": "Neon green" }, "about": MARKUP,
        });
        let (key, write) = at("PlayerSave", hours, &value.to_string());
        hand.write(&key, write);
    }
    let (settings, write) = at("Settings", 30, "{\"music\":false}");
    hand.write(&settings, write);
    for (user, laps) in [(user, 48217), (other, 51002)] {
        let best = key("BestLaps", &user.to_string()).ordered();
        hand.write(&best, Write::ranked(laps.to_string(), laps, now() - HOUR));
    }
    hand.set(&key("Notes", MARKUP), &json!(MARKUP).to_string());
    for n in 0..8u64 {
        let (who, name) = if n % 2 == 0 {
            (user, MARKUP)
        } else {
            (other, "Turbo pack")
        };
        let outcome = match n {
            3 => Outcome::Declined("The card was refused".to_owned()),
            _ => Outcome::Given,
        };
        let done = now() - n * 5 * HOUR - 60_000;
        let order = order(done - 9000, Some("5O190312XR"), Some("8AB41277KD"));
        let id = order_id(who, &format!("s{n}"));
        hand.sell(&Sale::of(&id, &order, Some(name.to_owned()), outcome, done));
    }
    for (who, unique, paid) in [(other, "o1", Some("9WD20418HN")), (user, "o2", None)] {
        let order = order(now() - HOUR, Some("5LM90312XR"), paid);
        hand.write(
            &order_id(who, unique).key(),
            Write::new(order.write(), now()),
        );
    }

    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/browser/admin-data.mjs");
    let work: PathBuf = hosted.game.save.with_file_name("page");
    let output = Command::new("node")
        .arg(script)
        .arg(format!("http://{}", hosted.panel))
        .arg(chrome())
        .arg(&work)
        .args([NAME, PASSWORD, MARKUP])
        .output()
        .expect("node runs");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    println!("{said}");
    let done = said
        .lines()
        .find_map(|line| line.strip_prefix("ADMIN-DATA-DONE "));
    let done: Value = serde_json::from_str(done.expect("the script ends")).unwrap();
    assert_eq!(done["ok"], true, "{said}");
}
