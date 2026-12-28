//! What stands for a relay in tests of the game: it answers as `relay.mjs` does, and a test
//! plays the player who pays or does not, and whoever is between the two and lies.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};

use super::Relay;
use crate::asks::{Asks, Reply, Request};

const ADDRESS: &str = "https://game-ab12cd.made-up.workers.dev";

struct Kept {
    order: String,
    item: String,
    amount: String,
    state: &'static str,
}

struct State {
    key: SigningKey,
    orders: BTreeMap<String, Kept>,
    asked: usize,
    prices: BTreeMap<String, String>,
    /// How many payments it took the money of.
    taken: usize,
    /// What it answers in place of a receipt, if anything.
    receipt: Option<String>,
    down: bool,
}

#[derive(Clone)]
pub struct StandIn(Arc<Mutex<State>>);

impl StandIn {
    /// A relay that sells these for these dollars, each item as `product/71`.
    pub fn new(prices: &[(&str, &str)]) -> StandIn {
        let prices = prices.iter();
        StandIn(Arc::new(Mutex::new(State {
            key: SigningKey::from_bytes(&[7; 32]),
            orders: BTreeMap::new(),
            asked: 0,
            prices: prices
                .map(|(item, price)| ((*item).to_owned(), (*price).to_owned()))
                .collect(),
            taken: 0,
            receipt: None,
            down: false,
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the game's pack says of it.
    pub fn relay(&self) -> Relay {
        let key = self.state().key.verifying_key();
        let key = BASE64_URL_SAFE_NO_PAD.encode(key.as_bytes());
        Relay::new(ADDRESS, &key).expect("a relay")
    }

    fn change(&self, payment: &str, state: &'static str) {
        if let Some(kept) = self.state().orders.get_mut(payment) {
            kept.state = state;
        }
    }

    /// The player agrees to pay.
    pub fn approve(&self, payment: &str) {
        self.change(payment, "approved");
    }

    /// The player's money is refused.
    pub fn decline(&self, payment: &str) {
        self.change(payment, "over");
    }

    /// Signs what a payment's receipt says as someone else would, or after `change`.
    pub fn forge(&self, payment: &str, by: [u8; 32], change: impl FnOnce(&mut Value)) -> String {
        let state = self.state();
        let mut said = said(payment, &state.orders[payment]);
        change(&mut said);
        sign(&SigningKey::from_bytes(&by), &said)
    }

    /// Answers with this in place of every receipt from now on.
    pub fn answer_receipts(&self, receipt: Option<String>) {
        self.state().receipt = receipt;
    }

    /// The true receipt of a payment.
    pub fn receipt(&self, payment: &str) -> String {
        self.forge(payment, [7; 32], |_| {})
    }

    pub fn break_down(&self, down: bool) {
        self.state().down = down;
    }

    pub fn reprice(&self, item: &str, price: &str) {
        self.state()
            .prices
            .insert(item.to_owned(), price.to_owned());
    }

    pub fn asked(&self) -> usize {
        self.state().asked
    }

    pub fn taken(&self) -> usize {
        self.state().taken
    }
}

fn said(payment: &str, kept: &Kept) -> Value {
    let mut parts = kept.order.split('/');
    json!({
        "game": parts.next(), "player": parts.next(), "order": kept.order, "item": kept.item,
        "payment": payment, "taken": format!("TAKEN-{payment}"),
        "amount": kept.amount, "currency": "USD",
    })
}

fn sign(key: &SigningKey, said: &Value) -> String {
    let body = BASE64_URL_SAFE_NO_PAD.encode(said.to_string());
    let signature = key.sign(format!("placewright-receipt-1.{body}").as_bytes());
    let signature = BASE64_URL_SAFE_NO_PAD.encode(signature.to_bytes());
    format!("{body}.{signature}")
}

impl Asks for StandIn {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        let mut state = self.state();
        state.asked += 1;
        if state.down {
            return Err("the connection was closed".to_owned());
        }
        let reply = |status, body: Value| {
            let body = body.to_string();
            Ok(Reply { status, body })
        };
        let wants: Value = serde_json::from_str(&request.body).unwrap_or_default();
        let text = |name: &str| wants[name].as_str().unwrap_or_default().to_owned();
        match request.address.strip_prefix(ADDRESS) {
            Some("/orders") => {
                let Some(amount) = state.prices.get(&text("item")).cloned() else {
                    return reply(404, json!({ "error": "not for sale" }));
                };
                let payment = format!("PAY{}", state.orders.len() + 1);
                let page = format!("https://www.sandbox.paypal.com/checkoutnow?token={payment}");
                let answer = json!({
                    "payment": payment, "page": page, "amount": amount, "currency": "USD",
                });
                let kept = Kept {
                    order: text("order"),
                    item: text("item"),
                    amount,
                    state: "waiting",
                };
                state.orders.insert(payment, kept);
                reply(200, answer)
            }
            Some("/look") => {
                let payment = text("payment");
                let State {
                    key,
                    orders,
                    taken,
                    receipt,
                    ..
                } = &mut *state;
                let ours =
                    |kept: &&mut Kept| kept.order == text("order") && kept.item == text("item");
                let Some(kept) = orders.get_mut(&payment).filter(ours) else {
                    return reply(
                        200,
                        json!({ "state": "over", "why": "there is no such order" }),
                    );
                };
                if kept.state == "approved" {
                    kept.state = "paid";
                    *taken += 1;
                }
                let mut answer = json!({ "state": kept.state });
                match kept.state {
                    "paid" => {
                        let own = || sign(key, &said(&payment, kept));
                        answer["receipt"] = json!(receipt.clone().unwrap_or_else(own));
                    }
                    "over" => answer["why"] = json!("PayPal says the capture is DECLINED"),
                    _ => {}
                }
                reply(200, answer)
            }
            _ => reply(404, json!({ "error": "nothing is here" })),
        }
    }
}
