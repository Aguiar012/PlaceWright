//! Payments: what a provider tells the coordinator, by the fake provider, and the servers
//! that are told how players pay.

mod support;

use std::time::Duration;

use placewright_http::{CoordinatorUrl, HttpsClient};
use placewright_payments::fake::{notification, Fake, FakeServer};
use placewright_payments::{provider, Settings, Till};
use placewright_roles::{
    DataReply, DataRequest, DataStore, GameId, Goods, Money, Order, OrderId, Write,
};
use placewright_server::face::Face;
use placewright_server::payments::Payments;
use support::{folder, place, Coordinator};

#[test]
fn a_notification_to_the_coordinator_marks_its_order_paid() {
    let id = OrderId {
        game: GameId(0),
        user: 42,
        unique: "ab".to_owned(),
    };
    let order = Order {
        goods: Goods::Product,
        item: 7,
        robux: 300,
        amount: Money::new(300, "USD").unwrap(),
        place: 0,
        made_ms: 0,
        paid: None,
    };
    let folder = support::folder("payments", "settled");
    let open = |folder: &std::path::Path| -> Box<dyn DataStore> {
        Box::new(placewright_store::SqliteDataStore::open_in(folder).unwrap())
    };
    let ask = |store: &mut dyn DataStore, request| {
        store.request(request);
        loop {
            if let Some((_, reply)) = store.poll().pop() {
                return reply.unwrap();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    // The game server's own handle on the same data.
    let mut server = open(&folder);
    ask(
        &mut *server,
        DataRequest::Set(id.key(), Write::new(order.write(), 1)),
    );

    let own = folder.clone();
    let payments = Payments::start(
        &Fake,
        Settings::new(),
        Box::new(FakeServer),
        || 5,
        move || Ok(open(&own)),
    )
    .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (asks, _held) = std::sync::mpsc::channel();
    let _face = Face::serve(listener, None, asks, None, Vec::new(), None, Some(payments)).unwrap();
    let client = HttpsClient::new(CoordinatorUrl::parse(&url).unwrap(), None).unwrap();
    let post = |path: &str, body: &str| {
        let sent = client.request("POST", path, Some(body.as_bytes()));
        sent.unwrap().0
    };
    let mut paid = || match ask(&mut *server, DataRequest::Get(id.key())) {
        DataReply::Got(Some(entry)) => Order::read(&entry.value).unwrap().paid,
        other => panic!("{other:?}"),
    };
    let good = notification("0/42/ab", "3.00", "USD");
    // What is not the provider's word is taken in and changes nothing.
    let forged = good.replace("signed=fake", "signed=me");
    assert_eq!(post("/v1/payments/fake", &forged), 200);
    assert_eq!(post("/v1/payments/other", &good), 404);
    assert_eq!(paid(), None);
    assert_eq!(post("/v1/payments/fake", &good), 200);
    assert_eq!(paid().as_deref(), Some("fake"));
}

#[test]
fn a_server_takes_payments_where_its_game_servers_and_coordinator_share_the_data() {
    let dir = folder("payments", "told");
    let place = place(&dir);
    let email = ("email".to_owned(), "shop@example.com".to_owned());
    let address = "https://play.example.com";
    let till = Till::new(
        provider("paypal").unwrap(),
        Settings::from([email]),
        address,
    );
    let file = dir.join("payments.toml");
    std::fs::write(&file, till.write()).unwrap();
    let file = file.to_str().unwrap();
    let post = |of: &Coordinator| {
        // It names no order, so nobody is asked about it.
        let body = Some(&b"nonsense"[..]);
        let sent = of.client().request("POST", "/v1/payments/paypal", body);
        sent.unwrap().0
    };

    let run = Coordinator::start(&["run", &place, "--payments", file], dir.join("run"));
    assert_eq!(post(&run), 200);
    // The certificate is the game key's own, which no provider trusts.
    run.process.wait_for("--certificate");
    // Its game servers read the file too, or they would not start.
    run.join(1).unwrap();
    run.process.stop();

    // A coordinator alone keeps its own data, which no game server sees.
    let alone = Coordinator::start(&["coordinator", "--payments", file], dir.join("alone"));
    alone.process.wait_for("payments are off");
    assert_eq!(post(&alone), 404);
    alone.process.stop();

    std::fs::write(file, "provider = \"pigeon\"\n").unwrap();
    let refused = support::server()
        .args(["run", &place, "--payments", file, "--save"])
        .arg(dir.join("refused"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("no payment provider `pigeon`"), "{said}");
}
