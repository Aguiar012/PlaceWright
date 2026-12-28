//! The place in `fixtures/places/18-purchases`, played by a player who buys what it sells:
//! with the fake provider, whose notification comes as a coordinator takes it, and as a
//! place played from its file has it, where nothing is charged.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_pack::image::Effort;
use placewright_pack::{ids, Kind, Loader, Location, MemoryFetch, Sides};
use placewright_payments::fake::{notification, Fake, FakeServer};
use placewright_payments::{settle, Practice, Sales, Settings, Settled, Till};
use placewright_roles::{Checkout, DataRequest, DataResult, DataStore, RequestId};
use placewright_simulation::details::DetailFeed;

use super::*;
use crate::client::{ContentFeed, FontFeed};

const PLACE_FILE: &str = "18-purchases/Purchases.rbxlx";
const SCREEN: &str = "Players.Ada.PlayerGui.Purchases";
const PANEL: &str = "CoreGui.Purchase.Panel";

/// One data store with a handle for each who uses it, as the game server and the
/// coordinator each have.
#[derive(Clone)]
struct Shared {
    store: Rc<RefCell<MemoryDataStore>>,
    replies: Vec<(RequestId, DataResult)>,
}

impl Shared {
    fn new() -> Shared {
        Shared {
            store: Rc::new(RefCell::new(MemoryDataStore::new())),
            replies: Vec::new(),
        }
    }
}

impl DataStore for Shared {
    fn request(&mut self, request: DataRequest) -> RequestId {
        let mut store = self.store.borrow_mut();
        let id = store.request(request);
        self.replies.extend(store.poll());
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        std::mem::take(&mut self.replies)
    }
}

/// What the place's project file says it sells, as a pack holds it.
fn pack() -> MemoryFetch {
    let file = places::path(PLACE_FILE).with_file_name("placewright.toml");
    let document: toml_edit::DocumentMut = std::fs::read_to_string(file).unwrap().parse().unwrap();
    let sales = Sales::read(document["purchases"].as_table_like().unwrap());
    let details: serde_json::Map<_, _> = sales
        .details()
        .into_iter()
        .map(|(part, said)| (part.to_owned(), said))
        .collect();
    let mut pack = placewright_assets::content::engine_with(Effort::Quick).unwrap();
    let details = serde_json::to_vec(&details).unwrap();
    pack.add(ids::DETAILS, Kind::Details, details);
    let pack = pack.build("test", Sides::BOTH).unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    fetch
}

/// A server on the place whose data are in `store`, with a player in it.
fn playing(pack: &MemoryFetch, store: &Shared, checkout: Box<dyn Checkout>) -> Pair {
    let loader = || Loader::new(Box::new(pack.clone()), Location::Folder("pack".into()));
    let mut pair = Pair::on(places::load(PLACE_FILE));
    pair.server.runtime().set_stores(Stores {
        data: Box::new(store.clone()),
        ..stores()
    });
    pair.server.runtime().set_checkout(checkout);
    pair.server.set_details(DetailFeed::new(loader()));
    pair.client.set_details(DetailFeed::new(loader()));
    pair.client.set_fonts(FontFeed::new(loader()));
    pair.client.set_content(ContentFeed::new(loader()));
    pair.join();
    pair.client.runtime.set_viewport_size([1280.0, 720.0]);
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.fed_frames(30);
    pair
}

fn text(pair: &Pair, path: &str) -> String {
    let model = pair.client.runtime.model().borrow();
    let id = find(&model, path).unwrap_or_else(|| panic!("there is no {path}"));
    model.read(id).text("Text").unwrap_or_default().to_string()
}

fn label(pair: &Pair, name: &str) -> String {
    text(pair, &format!("{SCREEN}.{name}"))
}

fn is_open(pair: &Pair) -> bool {
    find(&pair.client.runtime.model().borrow(), PANEL).is_some()
}

/// Presses one of the place's buttons, and gives what the panel then says.
fn prompt(pair: &mut Pair, button: &str) -> [String; 3] {
    pair.click(&format!("{SCREEN}.List.{button}"));
    pair.fed_frames(20);
    ["Item", "Price", "Message"].map(|name| text(pair, &format!("{PANEL}.{name}")))
}

fn press(pair: &mut Pair, button: &str) {
    pair.click(&format!("{PANEL}.{button}"));
    pair.fed_frames(20);
}

/// The order a page the player is sent to is for.
fn order_of(page: &str) -> String {
    let (_, order) = page.split_once("order=").expect("the page names an order");
    let order = order.split('&').next().unwrap();
    order.replace("%2F", "/")
}

fn till() -> Box<dyn Checkout> {
    let address = "https://play.example.com";
    Box::new(Till::new(&Fake, Settings::new(), address))
}

/// What the coordinator does with a notification.
fn notify(store: &Shared, body: &str) -> Settled {
    let mut own = store.clone();
    settle(&Fake, &Settings::new(), body, &FakeServer, &mut own, NOW)
}

/// Long enough for the server to look at its orders again.
const A_WHILE: usize = 200;

#[test]
fn a_product_is_given_once_the_provider_says_it_is_paid() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, till());
    assert_eq!(label(&pair, "Coins"), "Coins: 0");

    let [item, price, message] = prompt(&mut pair, "BuyCoins");
    assert_eq!((&*item, &*price), ("100 coins", "$3.00"));
    assert!(!message.contains("test purchase"), "{message}");
    assert!(
        pair.client.take_shop_page().is_none(),
        "nothing is bought yet"
    );

    // Closed without buying.
    press(&mut pair, "Close");
    assert!(!is_open(&pair));
    let finished = "client: PromptProductPurchaseFinished 42 1810000001";
    assert_eq!(
        lines_of(&pair.printed(), &["client:"]),
        [format!("{finished} false")]
    );
    pair.output.borrow_mut().clear();

    prompt(&mut pair, "BuyCoins");
    press(&mut pair, "Buy");
    let page = pair.client.take_shop_page().expect("a page to pay on");
    assert!(page.starts_with("https://fake.invalid/pay?"), "{page}");
    assert!(page.contains("amount=3.00"), "{page}");
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0", "nobody has paid");

    // Too little, and what the provider does not own to, give nothing.
    let order = order_of(&page);
    let good = notification(&order, "3.00", "USD");
    for wrong in [
        notification(&order, "0.01", "USD"),
        good.replace("signed=fake", "signed=me"),
    ] {
        assert!(matches!(notify(&store, &wrong), Settled::Ignored(_)));
    }
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");

    assert_eq!(notify(&store, &good), Settled::Paid);
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
    press(&mut pair, "Close");
    assert_eq!(
        lines_of(&pair.printed(), &["client:"]),
        [format!("{finished} true")]
    );
    // The same notification again gives nothing more.
    notify(&store, &good);
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
}

#[test]
fn a_receipt_put_off_comes_again() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, till());
    assert_eq!(prompt(&mut pair, "BuyChest")[1], "$1.50");
    press(&mut pair, "Buy");
    let page = pair.client.take_shop_page().unwrap();
    // Closed while the payment is on its way: it is still theirs.
    press(&mut pair, "Close");
    let paid = notification(&order_of(&page), "1.50", "USD");
    assert_eq!(notify(&store, &paid), Settled::Paid);
    pair.fed_frames(20 * 60 + A_WHILE);
    let chest = label(&pair, "Chest");
    assert!(chest.contains("not given yet"), "{chest}");
    assert_eq!(label(&pair, "Coins"), "Coins: 0");

    // The player joins again, in another server of the game. That one has not put the
    // receipt off yet, and does; the one after gives it at the next purchase.
    drop(pair);
    let mut pair = playing(&pack, &store, till());
    pair.fed_frames(A_WHILE);
    assert!(label(&pair, "Chest").contains("not given yet"));
    prompt(&mut pair, "BuyCoins");
    press(&mut pair, "Buy");
    let page = pair.client.take_shop_page().unwrap();
    notify(&store, &notification(&order_of(&page), "3.00", "USD"));
    pair.fed_frames(A_WHILE);
    assert!(label(&pair, "Chest").contains("second try"));
    assert_eq!(label(&pair, "Coins"), "Coins: 125");
}

#[test]
fn a_pass_is_owned_from_then_on() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, till());
    assert_eq!(label(&pair, "Passes"), "Gold: not owned, Vip: not owned");
    let [item, price, _] = prompt(&mut pair, "BuyVip");
    assert_eq!((&*item, &*price), ("VIP", "$12.50"));
    press(&mut pair, "Buy");
    let page = pair.client.take_shop_page().unwrap();
    notify(&store, &notification(&order_of(&page), "12.50", "USD"));
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Passes"), "Gold: not owned, Vip: owned");
    drop(pair);

    let mut pair = playing(&pack, &store, till());
    assert_eq!(label(&pair, "Passes"), "Gold: not owned, Vip: owned");
    let [_, _, message] = prompt(&mut pair, "BuyVip");
    assert!(message.contains("already own"), "{message}");
}

#[test]
fn a_client_cannot_give_itself_anything() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, till());
    // The most a client's scripts can do is to say it is bought.
    pair.on_client(
        "local Market = game:GetService('MarketplaceService')\n\
         local me = game.Players.LocalPlayer\n\
         pcall(function() Market:SignalPromptProductPurchaseFinished(me.UserId, 1810000001, true) end)\n\
         pcall(function() Market:SignalPromptGamePassPurchaseFinished(me, 1820000001, true) end)",
    );
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");
    assert_eq!(label(&pair, "Passes"), "Gold: not owned, Vip: not owned");
    let finished = lines_of(&pair.server_printed(), &["server:"]);
    assert_eq!(finished, Vec::<String>::new());
}

#[test]
fn what_it_costs_is_told_and_what_has_no_price_is_not_sold() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, till());
    pair.click(&format!("{SCREEN}.List.Cost"));
    pair.fed_frames(20);
    assert_eq!(
        label(&pair, "Info"),
        "100 coins: PriceInRobux 300. A pouch of 100 coins.\nGold: PriceInRobux 499. It shines."
    );
    let [_, price, message] = prompt(&mut pair, "BuyRetired");
    assert_eq!(price, "");
    assert!(message.contains("not for sale"), "{message}");
}

#[test]
fn a_place_played_from_its_file_charges_nobody() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, Box::new(Practice));
    let [_, price, message] = prompt(&mut pair, "BuyCoins");
    assert_eq!(price, "$3.00");
    assert!(message.contains("You will not be charged"), "{message}");
    press(&mut pair, "Buy");
    pair.fed_frames(A_WHILE);
    assert!(pair.client.take_shop_page().is_none());
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
}
