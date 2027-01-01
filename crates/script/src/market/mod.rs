//! `MarketplaceService`: what a game sells to its players, for real money.
//!
//! The server decides everything. A prompt, wherever a script asks for it, is the
//! server's: it says to the player's client what is sold and for how much, and the client
//! says back that the player wants it or does not. What the client says starts a payment
//! and never ends one: an order is written in the game's data store, and is marked paid only
//! once the payment provider, asked by the server, says that it has the money. The server then
//! gives the pass, or has `ProcessReceipt` give the product.
//!
//! Each player pays through the provider that serves the platform they play on. One that
//! serves it by a store of the player's device has no page: the client has the store sell,
//! and hands the server what the store gave it, which the server asks the provider about.
//!
//! The design is in `.claude/docs/design/purchases.md`.

mod client;
mod receipts;
mod server;

use std::rc::Rc;

use mlua::{Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::word::{Details, Word};
use placewright_core::{InstanceId, Value};
use placewright_roles::{Goods, Platform};

pub use self::client::{ShopPrompt, ShopState};
pub(crate) use self::receipts::callback_set;
use crate::assets::insert::asset_arg;
use crate::remote::decides;
use crate::remote::session::{is_here, local_player};
use crate::runtime::call::{fail, Args};
use crate::runtime::services::{nothing, settle, Does, ServiceMethod};
use crate::runtime::signal::fire;
use crate::runtime::{OutputLevel, Runtime, Shared};

pub(crate) const SERVICE: &str = "MarketplaceService";
pub(crate) const PROCESS_RECEIPT: &str = "ProcessReceipt";

/// The callback a script sets, for the list of them.
pub(crate) const CALLBACK: (&str, &str) = (SERVICE, PROCESS_RECEIPT);

pub(crate) const METHODS: &[ServiceMethod] = &[
    (
        SERVICE,
        "PromptProductPurchase",
        Does::Answers(prompt_product),
    ),
    (
        SERVICE,
        "PromptGamePassPurchase",
        Does::Answers(prompt_pass),
    ),
    (SERVICE, "PromptPurchase", Does::Answers(prompt_asset)),
    (
        SERVICE,
        "PromptBundlePurchase",
        Does::Answers(prompt_bundle),
    ),
    (SERVICE, "UserOwnsGamePassAsync", Does::Waits(owns_pass)),
    // What Roblox sells, and nobody can have bought here.
    (SERVICE, "PlayerOwnsAsset", Does::Waits(owns_nothing)),
    (SERVICE, "PlayerOwnsAssetAsync", Does::Waits(owns_nothing)),
    (SERVICE, "PlayerOwnsBundle", Does::Waits(owns_nothing)),
    (SERVICE, "PlayerOwnsBundleAsync", Does::Waits(owns_nothing)),
];

/// The signals fired here.
pub(crate) const SIGNALS: [(&str, &[&str]); 1] = [(
    SERVICE,
    &[
        "PromptProductPurchaseFinished",
        "PromptGamePassPurchaseFinished",
        "PromptPurchaseFinished",
        "PromptBundlePurchaseFinished",
    ],
)];

/// The kinds of [`Word`] said between the sides.
mod words {
    use placewright_core::word::SHOP;

    /// A client's: a script there prompts its player.
    pub const PROMPT: u8 = SHOP;
    pub const BUY: u8 = SHOP + 1;
    pub const CLOSE: u8 = SHOP + 2;
    pub const OWNS: u8 = SHOP + 3;
    /// What the store of the player's device gave for an order.
    pub const HANDS: u8 = SHOP + 4;
    /// The player left the store of their device with nothing.
    pub const LEFT: u8 = SHOP + 5;
    /// The store of the player's device has finished a purchase.
    pub const FINISHED: u8 = SHOP + 6;
    /// The server's.
    pub const SHOW: u8 = SHOP + 16;
    pub const PAY: u8 = SHOP + 17;
    pub const DONE: u8 = SHOP + 18;
    pub const OWNED: u8 = SHOP + 19;
    /// The payment could not begin.
    pub const FAILED: u8 = SHOP + 20;
    /// The player is to pay in the store of their device.
    pub const STORE: u8 = SHOP + 21;
    /// The store of the player's device is to finish a purchase.
    pub const FINISH: u8 = SHOP + 22;

    pub fn is_ours(what: u8) -> bool {
        (SHOP..SHOP + 32).contains(&what)
    }
}

/// What a prompt is for. Assets and bundles are Roblox's to sell: a game that prompts for
/// one is told that it was not bought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Product,
    Pass,
    Asset,
    Bundle,
}

impl Kind {
    const ALL: [(Kind, &'static str); 4] = [
        (Kind::Product, "product"),
        (Kind::Pass, "pass"),
        (Kind::Asset, "asset"),
        (Kind::Bundle, "bundle"),
    ];

    fn text(self) -> &'static str {
        Kind::ALL
            .iter()
            .find(|(kind, _)| *kind == self)
            .map_or("", |(_, text)| text)
    }

    fn read(text: &str) -> Option<Kind> {
        let found = Kind::ALL.iter().find(|(_, known)| *known == text);
        found.map(|(kind, _)| *kind)
    }

    fn goods(self) -> Option<Goods> {
        match self {
            Kind::Product => Some(Goods::Product),
            Kind::Pass => Some(Goods::Pass),
            _ => None,
        }
    }
}

/// The state of purchases in one runtime.
#[derive(Default)]
pub(crate) struct MarketState {
    server: server::ServerState,
    client: client::ClientState,
}

fn word<const N: usize>(what: u8, texts: [String; N], numbers: Vec<f32>) -> Word {
    let texts = texts.to_vec();
    Word {
        what,
        about: None,
        details: Details { numbers, texts },
    }
}

/// Says something to the other side of a player.
fn say(shared: &Shared, player: InstanceId, word: Word) {
    placewright_core::word::say(&shared.model.borrow(), player, word);
}

/// Says what the client of a player who is joining runs on.
pub(crate) fn set_platform(shared: &Shared, player: InstanceId, platform: Platform) {
    shared.market.server.set_platform(player, platform);
}

/// Tells the scripts here how a prompt ended.
fn finished(shared: &Shared, player: InstanceId, kind: Kind, id: i64, bought: bool) {
    let Ok(service) = shared.model.borrow_mut().create_service(SERVICE) else {
        return;
    };
    let user = shared.model.borrow().read(player).whole("UserId", 0);
    let (signal, who) = match kind {
        Kind::Product => ("PromptProductPurchaseFinished", Value::Int(user)),
        Kind::Pass => (
            "PromptGamePassPurchaseFinished",
            Value::Instance(Some(player)),
        ),
        Kind::Asset => ("PromptPurchaseFinished", Value::Instance(Some(player))),
        Kind::Bundle => (
            "PromptBundlePurchaseFinished",
            Value::Instance(Some(player)),
        ),
    };
    fire(
        shared,
        service,
        signal,
        &[who, Value::Int(id), Value::Bool(bought)],
    );
}

// ----- Methods -----

fn prompt(shared: &Rc<Shared>, args: &Args, kind: Kind) -> mlua::Result<MultiValue> {
    let player = args.optional_instance(1)?.filter(|player| {
        let model = shared.model.borrow();
        model.is_a(*player, "Player") == Ok(true)
    });
    let Some(player) = player else {
        return args.bad(1, "Player");
    };
    let id = asset_arg(args, 2)?;
    if !is_here(shared, player) {
        return nothing();
    }
    if decides(shared) {
        server::prompt(shared, player, kind, id);
    } else if local_player(shared) == Some(player) {
        let texts = [kind.text().to_owned(), id.to_string()];
        say(shared, player, word(words::PROMPT, texts, Vec::new()));
    } else {
        let why = "a client may prompt its own player alone to buy something";
        shared.emit(OutputLevel::Warn, why);
    }
    nothing()
}

fn prompt_product(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Product)
}

fn prompt_pass(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Pass)
}

fn prompt_asset(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Asset)
}

fn prompt_bundle(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Bundle)
}

fn owns_nothing(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    settle(shared, lua, thread, Ok(vec![LuaValue::Boolean(false)]));
    Ok(())
}

fn owns_pass(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let user = asset_arg(args, 1)?;
    let pass = asset_arg(args, 2)?;
    if !decides(shared) {
        return client::ask_owns(shared, user, pass, thread);
    }
    let then = move |shared: &Rc<Shared>, lua: &Lua, owns: Result<bool, String>| {
        let answer = owns.or_else(fail).map(|owns| vec![LuaValue::Boolean(owns)]);
        settle(shared, lua, thread, answer);
    };
    server::owns(shared, lua, user, pass, then);
    Ok(())
}

/// What a step does: hears the other side, looks at the orders and gives what was paid.
pub(crate) fn step(shared: &Rc<Shared>, lua: &Lua) {
    let heard = {
        let model = shared.model.borrow();
        placewright_core::word::take_heard(&model, words::is_ours)
    };
    if decides(shared) {
        for (from, word) in heard {
            if let Some(player) = from {
                server::hear(shared, lua, player, &word);
            }
        }
        server::step(shared, lua);
    } else {
        for (_, word) in heard {
            client::hear(shared, lua, &word);
        }
        client::step(shared);
    }
}

impl Runtime {
    /// Gives a game server's runtime its way to the payment providers the game chose. A
    /// runtime given none, or no [stores](Self::set_stores), sells nothing, and says so to a
    /// player who is prompted.
    pub fn set_checkout(&self, checkout: Box<dyn placewright_roles::Checkout>) {
        self.shared.market.server.set_checkout(checkout);
    }
}
