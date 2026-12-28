//! The client's side: what the player is shown of a prompt, and what the player does.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Lua, Thread, Value as LuaValue};
use placewright_core::word::Word;

use super::{finished, say, word, words, Kind};
use crate::remote::session::local_player;
use crate::runtime::call::fail;
use crate::runtime::services::settle;
use crate::runtime::{Runtime, Shared};

/// How far a prompt has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShopState {
    /// It can be bought.
    Offered,
    /// There is only something to read.
    Told(String),
    /// The server is asked to begin the payment.
    Asked,
    /// The player pays, on a page of the provider's; the server says when it is done.
    Paying,
    Bought,
    /// It is over and was not bought: why.
    Ended(String),
}

/// What a player is asked to buy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShopPrompt {
    /// Tells one prompt from the next.
    pub number: u64,
    pub name: String,
    /// The price in real money, as `$3.00`; empty for what is not for sale.
    pub price: String,
    /// Whether nobody is charged.
    pub is_test: bool,
    pub state: ShopState,
}

struct Shown {
    prompt: ShopPrompt,
    /// The page to pay on, once the server has said it.
    page: Option<String>,
    kind: Kind,
    id: i64,
}

#[derive(Default)]
pub(super) struct ClientState {
    shown: RefCell<Option<Shown>>,
    /// Whether the host is to open the page.
    opens: Cell<bool>,
    last_call: Cell<u64>,
    asking: RefCell<HashMap<u64, Thread>>,
    /// Where the player's browser goes once they are done on the provider's page.
    back: RefCell<Option<String>>,
}

/// Asks the server whether a user owns a pass.
pub(super) fn ask_owns(shared: &Shared, user: i64, pass: i64, thread: Thread) -> mlua::Result<()> {
    let Some(player) = local_player(shared) else {
        return fail("there is no player here to ask for");
    };
    let state = &shared.market.client;
    let call = state.last_call.get() + 1;
    state.last_call.set(call);
    state.asking.borrow_mut().insert(call, thread);
    let texts = [call, user as u64, pass as u64].map(|n| (n as i64).to_string());
    say(shared, player, word(words::OWNS, texts, Vec::new()));
    Ok(())
}

/// Hears the server.
pub(super) fn hear(shared: &Rc<Shared>, lua: &Lua, said: &Word) {
    let Some(player) = local_player(shared) else {
        return;
    };
    let (text, number) = (|at| said.details.text(at), |at| said.details.number(at));
    let first: u64 = text(0).parse().unwrap_or(0);
    let state = &shared.market.client;
    let mut shown = state.shown.borrow_mut();
    let ours = shown.as_mut().filter(|shown| shown.prompt.number == first);
    match said.what {
        words::SHOW => {
            let (Some(kind), Ok(id)) = (Kind::read(text(1)), text(2).parse()) else {
                return;
            };
            let message = text(5);
            *shown = Some(Shown {
                prompt: ShopPrompt {
                    number: first,
                    name: text(3).to_owned(),
                    price: text(4).to_owned(),
                    is_test: number(0) == 1.0,
                    state: match message {
                        "" => ShopState::Offered,
                        message => ShopState::Told(message.to_owned()),
                    },
                },
                page: None,
                kind,
                id,
            });
        }
        words::PAY => {
            let page = text(1);
            // The server is not trusted to open just anything on the player's machine, nor
            // anything that the player did not ask for.
            let plain = page.bytes().all(|byte| byte.is_ascii_graphic());
            let opens = plain && page.starts_with("https://");
            let asked = ours.filter(|shown| shown.prompt.state == ShopState::Asked);
            if let Some(shown) = asked.filter(|_| opens) {
                shown.prompt.state = ShopState::Paying;
                shown.page = Some(page.to_owned());
                state.opens.set(true);
            }
        }
        words::FAILED => {
            if let Some(shown) = ours {
                shown.prompt.state = ShopState::Told(text(1).to_owned());
            }
        }
        words::DONE => {
            let (Some(kind), Ok(id)) = (Kind::read(text(1)), text(2).parse()) else {
                return;
            };
            let bought = number(0) == 1.0;
            if let Some(shown) = ours {
                shown.prompt.state = match bought {
                    true => ShopState::Bought,
                    false => ShopState::Ended(text(3).to_owned()),
                };
            }
            drop(shown);
            finished(shared, player, kind, id, bought);
        }
        words::OWNED => {
            drop(shown);
            let Some(thread) = state.asking.borrow_mut().remove(&first) else {
                return;
            };
            let answer = match text(1) {
                "" => Ok(vec![LuaValue::Boolean(number(0) == 1.0)]),
                why => fail(why),
            };
            settle(shared, lua, thread, answer);
        }
        _ => {}
    }
}

impl Runtime {
    /// What the local player is asked to buy now, for the client to show.
    pub fn shop_prompt(&self) -> Option<ShopPrompt> {
        let shown = self.shared.market.client.shown.borrow();
        shown.as_ref().map(|shown| shown.prompt.clone())
    }

    /// The local player wants what is offered.
    pub fn shop_buy(&self) {
        let mut shown = self.shared.market.client.shown.borrow_mut();
        let offered = shown
            .as_mut()
            .filter(|shown| shown.prompt.state == ShopState::Offered);
        if let (Some(shown), Some(player)) = (offered, local_player(&self.shared)) {
            shown.prompt.state = ShopState::Asked;
            let back = self.shared.market.client.back.borrow().clone();
            let texts = [shown.prompt.number.to_string(), back.unwrap_or_default()];
            say(&self.shared, player, word(words::BUY, texts, Vec::new()));
        }
    }

    /// Where the local player's browser is to go once they are done on the page they pay on:
    /// a page of the game's, or a port of this machine that the host listens on.
    pub fn set_shop_back(&self, back: Option<String>) {
        *self.shared.market.client.back.borrow_mut() = back;
    }

    /// The local player closes what is shown. A payment that is under way may still be
    /// made, and is then given all the same.
    pub fn shop_close(&self) {
        let shown = self.shared.market.client.shown.take();
        let player = local_player(&self.shared);
        if let (Some(shown), Some(player)) = (shown, player) {
            if !matches!(shown.prompt.state, ShopState::Bought | ShopState::Ended(_)) {
                let texts = [shown.prompt.number.to_string()];
                say(&self.shared, player, word(words::CLOSE, texts, Vec::new()));
                finished(&self.shared, player, shown.kind, shown.id, false);
            }
        }
    }

    /// The page the local player is to pay on, once, for the host to open in a browser.
    pub fn take_shop_page(&self) -> Option<String> {
        let state = &self.shared.market.client;
        if !state.opens.take() {
            return None;
        }
        let shown = state.shown.borrow();
        shown.as_ref().and_then(|shown| shown.page.clone())
    }

    /// Has the page to pay on opened once more.
    pub fn shop_open_again(&self) {
        self.shared.market.client.opens.set(true);
    }
}
