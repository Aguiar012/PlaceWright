//! The server's side: the prompts that are open, the orders players have made, and giving
//! what was paid for.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use mlua::Lua;
use placewright_core::word::Word;
use placewright_core::InstanceId;
use placewright_roles::{
    orders_of, pass_key, Begun, Bill, Checkout, DataReply, DataRequest, DataResult, Goods, Heard,
    ListKeys, Looked, Order, OrderId, Version, Write, LEDGER, UNPAID_MS,
};

use super::{finished, receipts, say, word, words, Kind};
use crate::assets::details::{sold, when_known, Sold};
use crate::remote::session::is_here;
use crate::runtime::{OutputLevel, Shared};
use crate::stores::{ask_data, has_data};

/// Seconds between questions about an order that a player waits for, and about any other:
/// a twentieth of how long it has been watched, within these. The provider is not asked
/// more often than that, and never twice at once.
const WAITED: [f64; 2] = [3.0, 15.0];
const UNWAITED: [f64; 2] = [15.0, 600.0];

/// Seconds until something is tried again that the data store could not do.
const AGAIN: f64 = 20.0;

/// Seconds a prompt waits for its player to pay.
const PATIENCE: f64 = 20.0 * 60.0;

/// The longest address a client may name for its player to come back to.
const LONGEST_BACK: usize = 300;

/// The most orders a player may have that are not paid. More are refused until some are
/// paid or are as old as [`UNPAID_MS`].
const MOST_UNPAID: usize = 20;

/// The most questions of one client that are answered at once.
const MOST_ASKED: usize = 16;

/// A prompt a player has before it.
struct Prompt {
    number: u64,
    kind: Kind,
    id: i64,
    /// What is sold, for one that can be bought.
    sold: Option<Sold>,
    /// The order made for it, once the player wants it.
    order: Option<OrderId>,
}

/// An order of a player who is here.
pub(super) struct Open {
    pub(super) id: OrderId,
    pub(super) order: Order,
    player: InstanceId,
    /// Whether a request or `ProcessReceipt` is under way for it.
    pub(super) busy: bool,
    /// Whether it has been given, and is only to be removed.
    pub(super) given: bool,
    /// The version it was last read or written at.
    version: Version,
    /// Whether the player has paid and the money is on its way.
    coming: bool,
    since: f64,
    look_at: f64,
}

/// An order whose payment the provider was asked to begin.
struct Beginning {
    order: Order,
    player: InstanceId,
    number: u64,
    version: Version,
}

#[derive(Default)]
pub(super) struct ServerState {
    checkout: RefCell<Option<Box<dyn Checkout>>>,
    prompts: RefCell<HashMap<InstanceId, Prompt>>,
    pub(super) orders: RefCell<Vec<Open>>,
    beginning: RefCell<HashMap<OrderId, Beginning>>,
    /// When each player's orders of before are to be asked for: never again, once they are.
    known: RefCell<HashMap<InstanceId, f64>>,
    asked: RefCell<HashMap<InstanceId, usize>>,
    last: Cell<u64>,
}

impl ServerState {
    pub(super) fn set_checkout(&self, checkout: Box<dyn Checkout>) {
        *self.checkout.borrow_mut() = Some(checkout);
    }
}

pub(super) fn now(shared: &Shared) -> f64 {
    shared.scheduler.borrow().time()
}

fn user_of(shared: &Shared, player: InstanceId) -> i64 {
    shared.model.borrow().read(player).whole("UserId", 0)
}

fn warn(shared: &Shared, what: &str, why: impl std::fmt::Display) {
    shared.emit(OutputLevel::Warn, &format!("{what}: {why}"));
}

// ----- What is owned -----

/// Finds whether a user owns a pass.
pub(super) fn owns(
    shared: &Rc<Shared>,
    lua: &Lua,
    user: i64,
    pass: i64,
    then: impl FnOnce(&Rc<Shared>, &Lua, Result<bool, String>) + 'static,
) {
    // A game with nowhere to keep it has sold nothing.
    if !has_data(shared) {
        return then(shared, lua, Ok(false));
    }
    let key = pass_key(shared.stores.game(), user, pass);
    ask_data(
        shared,
        lua,
        DataRequest::Get(key),
        move |shared, lua, reply| {
            let owns = match reply {
                Ok(DataReply::Got(found)) => Ok(found.is_some()),
                Ok(_) => Ok(false),
                Err(error) => Err(error.to_string()),
            };
            then(shared, lua, owns);
        },
    );
}

/// Answers a client that asks for a script of its own.
fn answer_owns(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, said: &Word) {
    let call = said.details.text(0).to_owned();
    let reply = move |shared: &Shared, call: String, owns: Result<bool, String>| {
        let number = f32::from(u8::from(owns == Ok(true)));
        let why = owns.err().unwrap_or_default();
        say(
            shared,
            player,
            word(words::OWNED, [call, why], vec![number]),
        );
    };
    let ids = [1, 2].map(|at| said.details.text(at).parse::<i64>().ok());
    let [Some(user), Some(pass)] = ids else {
        return;
    };
    let state = &shared.market.server;
    let count = state.asked.borrow().get(&player).copied().unwrap_or(0);
    if count >= MOST_ASKED {
        let why = "too many calls of UserOwnsGamePassAsync at once";
        return reply(shared, call, Err(why.to_owned()));
    }
    state.asked.borrow_mut().insert(player, count + 1);
    owns(shared, lua, user, pass, move |shared, _, owns| {
        if let Some(count) = shared.market.server.asked.borrow_mut().get_mut(&player) {
            *count = count.saturating_sub(1);
        }
        reply(shared, call, owns);
    });
}

// ----- Prompts -----

/// Prompts a player to buy something.
pub(super) fn prompt(shared: &Rc<Shared>, player: InstanceId, kind: Kind, id: i64) {
    let state = &shared.market.server;
    let number = state.last.get() + 1;
    state.last.set(number);
    // One at a time, as on Roblox. In a runtime with no client there is nobody to ask.
    let alone = crate::remote::session::local_player(shared).is_some();
    if alone || state.prompts.borrow().contains_key(&player) {
        return end(shared, player, kind, id, false);
    }
    let prompt = Prompt {
        number,
        kind,
        id,
        sold: None,
        order: None,
    };
    state.prompts.borrow_mut().insert(player, prompt);
    let Some(lua) = shared.lua.try_upgrade() else {
        return;
    };
    when_known(shared, &lua, move |shared, lua| {
        let Some(goods) = kind.goods() else {
            return show(shared, player, number, None, "This item is not for sale.");
        };
        let found = sold(shared, lua, goods, id);
        if goods == Goods::Product {
            return offer(shared, player, number, found);
        }
        let user = user_of(shared, player);
        owns(shared, lua, user, id, move |shared, _, owns| match owns {
            Ok(false) => offer(shared, player, number, found),
            Ok(true) => show(shared, player, number, found, "You already own this item."),
            Err(why) => {
                warn(shared, "a player could not be asked to buy a pass", why);
                show(shared, player, number, found, SORRY);
            }
        });
    });
}

const SORRY: &str = "Something went wrong. You have not been charged.";
const NOT_PAID: &str = "The payment did not go through. You have not been charged.";
const TOO_LATE: &str = "You have not paid yet. If you still do, what you pay for is yours.";
const COMING: &str = "Your payment is on its way. What you bought is given to you when it arrives.";

/// Offers what is sold, if it can be bought.
fn offer(shared: &Shared, player: InstanceId, number: u64, found: Option<Sold>) {
    let has_checkout = shared.market.server.checkout.borrow().is_some() && has_data(shared);
    let has_price = found.as_ref().is_some_and(|found| found.price.is_some());
    let message = match (has_price, has_checkout) {
        (false, _) => "This item is not for sale.",
        (_, false) => "Nothing can be bought in this game.",
        _ => "",
    };
    show(shared, player, number, found, message);
}

/// Shows a prompt to its player: to be bought, or with why it cannot be.
fn show(shared: &Shared, player: InstanceId, number: u64, found: Option<Sold>, message: &str) {
    let mut prompts = shared.market.server.prompts.borrow_mut();
    let prompt = prompts.get_mut(&player).filter(|one| one.number == number);
    let Some(prompt) = prompt else {
        return;
    };
    let name = found.as_ref().map_or("", |found| &found.name);
    let price = found.as_ref().and_then(|found| found.price);
    let price = price.map_or_else(String::new, |(_, money)| money.to_string());
    let checkout = shared.market.server.checkout.borrow();
    let is_test = checkout.as_ref().is_some_and(|one| one.is_test());
    let texts = [
        number.to_string(),
        prompt.kind.text().to_owned(),
        prompt.id.to_string(),
        name.to_owned(),
        price,
        message.to_owned(),
    ];
    // With no message it can be bought.
    prompt.sold = found.filter(|_| message.is_empty());
    drop(prompts);
    let numbers = vec![f32::from(u8::from(is_test))];
    say(shared, player, word(words::SHOW, texts, numbers));
}

/// Tells the scripts of both sides how a prompt ended.
fn end(shared: &Shared, player: InstanceId, kind: Kind, id: i64, bought: bool) {
    end_as(shared, player, (0, kind, id), bought, "");
}

/// The same, with what its player is told of a prompt that did not end well.
fn end_as(shared: &Shared, player: InstanceId, of: (u64, Kind, i64), bought: bool, why: &str) {
    let (number, kind, id) = of;
    let texts = [
        number.to_string(),
        kind.text().to_owned(),
        id.to_string(),
        why.to_owned(),
    ];
    let numbers = vec![f32::from(u8::from(bought))];
    say(shared, player, word(words::DONE, texts, numbers));
    finished(shared, player, kind, id, bought);
}

/// Ends the prompt an order was made for, if it is still open.
fn end_of(shared: &Shared, player: InstanceId, id: &OrderId, bought: bool, why: &str) {
    let prompt = {
        let mut prompts = shared.market.server.prompts.borrow_mut();
        match prompts.get(&player) {
            Some(prompt) if prompt.order.as_ref() == Some(id) => prompts.remove(&player),
            _ => None,
        }
    };
    if let Some(prompt) = prompt {
        let of = (prompt.number, prompt.kind, prompt.id);
        end_as(shared, player, of, bought, why);
    }
}

/// Hears a player's client.
pub(super) fn hear(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, said: &Word) {
    if !is_here(shared, player) {
        return;
    }
    let number: u64 = said.details.text(0).parse().unwrap_or(0);
    let state = &shared.market.server;
    let is_open = || {
        let prompts = state.prompts.borrow();
        prompts.get(&player).is_some_and(|one| one.number == number)
    };
    match said.what {
        words::PROMPT => {
            let id = said.details.text(1).parse();
            if let (Some(kind), Ok(id)) = (Kind::read(said.details.text(0)), id) {
                prompt(shared, player, kind, id);
            }
        }
        words::BUY if is_open() => buy(shared, lua, player, number, said.details.text(1)),
        words::CLOSE if is_open() => {
            // An order that was made stays, and is given if it is paid after all.
            if let Some(closed) = state.prompts.borrow_mut().remove(&player) {
                finished(shared, player, closed.kind, closed.id, false);
            }
        }
        words::OWNS => answer_owns(shared, lua, player, said),
        _ => {}
    }
}

// ----- Orders -----

/// Tells a player that what it wanted could not be begun.
fn refuse(shared: &Shared, player: InstanceId, number: u64, why: &str) {
    let texts = [number.to_string(), why.to_owned()];
    say(shared, player, word(words::FAILED, texts, Vec::new()));
}

/// The player wants what it was offered: writes the order, then begins its payment.
/// `back` is where the player's browser goes once they are done on the provider's page.
fn buy(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, number: u64, back: &str) {
    let state = &shared.market.server;
    // It is only ever opened by the player's own browser: a page of the game's, or a port
    // of their own machine.
    let ours = back.starts_with("https://") || back.starts_with("http://127.0.0.1:");
    let plain = back.len() <= LONGEST_BACK && back.bytes().all(|byte| byte.is_ascii_graphic());
    let back = (ours && plain).then(|| back.to_owned());
    let unpaid = {
        let orders = state.orders.borrow();
        let own = orders.iter().filter(|open| open.player == player);
        own.filter(|open| open.order.paid.is_none()).count()
    };
    let bill = {
        let mut prompts = state.prompts.borrow_mut();
        let mut checkout = state.checkout.borrow_mut();
        let prompt = prompts.get_mut(&player).filter(|one| one.order.is_none());
        let (Some(prompt), Some(checkout)) = (prompt, checkout.as_mut()) else {
            return;
        };
        let sold = prompt.sold.as_ref();
        let sold = sold.and_then(|sold| Some((sold.name.clone(), sold.price?)));
        let (Some((name, (robux, amount))), Some(goods)) = (sold, prompt.kind.goods()) else {
            return;
        };
        if unpaid >= MOST_UNPAID {
            let why = "You have too many purchases that are not paid. Try again later.";
            return refuse(shared, player, number, why);
        }
        let id = OrderId {
            game: shared.stores.game(),
            user: user_of(shared, player),
            unique: checkout.unique(),
        };
        prompt.order = Some(id.clone());
        let place = {
            let model = shared.model.borrow();
            model.read(model.root()).whole("PlaceId", 0)
        };
        let order = Order {
            goods,
            item: prompt.id,
            robux,
            amount,
            place: u64::try_from(place).unwrap_or(0),
            made_ms: shared.stores.unix_ms(),
            begun: None,
            paid: None,
        };
        let bill = Bill {
            order: id,
            goods,
            item: prompt.id,
            name,
            amount,
            back,
        };
        (bill, order)
    };
    let (bill, order) = bill;
    let write = write_order(shared, &bill.order, &order, None);
    ask_data(shared, lua, write, move |shared, _, reply| {
        let version = match reply {
            Ok(DataReply::Stored(version, _)) => version,
            other => {
                let why = failure(other);
                warn(shared, "a player's order could not be written", why);
                return refuse(shared, player, number, SORRY);
            }
        };
        let state = &shared.market.server;
        let begins = Beginning {
            order,
            player,
            number,
            version,
        };
        let mut beginning = state.beginning.borrow_mut();
        beginning.insert(bill.order.clone(), begins);
        if let Some(checkout) = state.checkout.borrow_mut().as_mut() {
            checkout.begin(&bill);
        }
    });
}

/// The provider has begun a payment, or not. Its name for the payment is written down
/// before the player is shown where to pay, so a payment that can be made is always found
/// again.
fn begun(shared: &Rc<Shared>, lua: &Lua, id: OrderId, said: Result<Begun, String>) {
    let state = &shared.market.server;
    let Some(begins) = state.beginning.borrow_mut().remove(&id) else {
        return;
    };
    let Beginning {
        mut order,
        player,
        number,
        version,
    } = begins;
    // Closed meanwhile: the player was never shown where to pay.
    let is_wanted = {
        let prompts = state.prompts.borrow();
        prompts.get(&player).is_some_and(|one| one.number == number)
    };
    let page = match said {
        Ok(_) if !is_wanted => return remove(shared, lua, &id),
        Ok(Begun::Page { address, payment }) => {
            order.begun = Some(payment);
            Some(address)
        }
        Ok(Begun::Paid) => {
            order.paid = Some("test".to_owned());
            None
        }
        Err(why) => {
            warn(shared, "a player's payment could not begin", why);
            remove(shared, lua, &id);
            return refuse(shared, player, number, SORRY);
        }
    };
    let write = write_order(shared, &id, &order, Some(version));
    ask_data(shared, lua, write, move |shared, lua, reply| {
        let version = match reply {
            Ok(DataReply::Stored(version, _)) => version,
            // It stays as it was written, and is of no harm: nobody was shown where to pay.
            other => {
                let why = failure(other);
                warn(shared, "a player's order could not be written", why);
                return refuse(shared, player, number, SORRY);
            }
        };
        watch(shared, player, &id, order, version);
        match page {
            Some(page) => {
                let texts = [number.to_string(), page];
                say(shared, player, word(words::PAY, texts, Vec::new()));
            }
            None => paid(shared, lua, &id),
        }
    });
}

fn failure(reply: DataResult) -> String {
    match reply {
        Err(error) => error.to_string(),
        Ok(_) => "the data store gave another answer".to_owned(),
    }
}

/// The write of an order at the version it was read at, or of a new one.
fn write_order(
    shared: &Shared,
    id: &OrderId,
    order: &Order,
    expected: Option<Version>,
) -> DataRequest {
    DataRequest::WriteIf {
        key: id.key(),
        expected,
        write: Write {
            user_ids: vec![id.user],
            ..Write::new(order.write(), shared.stores.unix_ms())
        },
    }
}

/// Keeps an order of a player who is here as it was last read or written, to look at it
/// from now on.
fn watch(shared: &Shared, player: InstanceId, id: &OrderId, order: Order, version: Version) {
    let mut orders = shared.market.server.orders.borrow_mut();
    if let Some(open) = orders.iter_mut().find(|open| open.id == *id) {
        open.order = order;
        open.version = version;
        return;
    }
    let now = now(shared);
    orders.push(Open {
        id: id.clone(),
        order,
        player,
        busy: false,
        given: false,
        version,
        coming: false,
        since: now,
        look_at: now + WAITED[0],
    });
}

/// Changes an order that is watched.
pub(super) fn with_order(shared: &Shared, id: &OrderId, change: impl FnOnce(&mut Open)) {
    let mut orders = shared.market.server.orders.borrow_mut();
    if let Some(open) = orders.iter_mut().find(|open| open.id == *id) {
        change(open);
    }
}

fn remove(shared: &Rc<Shared>, lua: &Lua, id: &OrderId) {
    let request = DataRequest::Remove {
        key: id.key(),
        now_ms: shared.stores.unix_ms(),
    };
    let id = id.clone();
    ask_data(shared, lua, request, move |shared, _, reply| match reply {
        Ok(_) => {
            let mut orders = shared.market.server.orders.borrow_mut();
            orders.retain(|open| open.id != id);
        }
        // Tried again when it is next looked at.
        Err(error) => {
            warn(
                shared,
                "an order that is done with could not be removed",
                error,
            );
            with_order(shared, &id, |open| open.busy = false);
        }
    });
}

/// What an order is for has been given: it is no longer kept.
pub(super) fn given(shared: &Rc<Shared>, lua: &Lua, id: &OrderId) {
    with_order(shared, id, |open| {
        open.given = true;
        open.busy = true;
    });
    remove(shared, lua, id);
}

/// An order is found to be paid: gives what it is for.
fn paid(shared: &Rc<Shared>, lua: &Lua, id: &OrderId) {
    let found = {
        let orders = shared.market.server.orders.borrow();
        let open = orders.iter().find(|open| open.id == *id);
        open.map(|open| (open.player, open.order.goods, open.order.item))
    };
    let Some((player, goods, item)) = found else {
        return;
    };
    match goods {
        Goods::Product => {
            end_of(shared, player, id, true, "");
            // Those that were not taken before are offered again with it.
            receipts::give(shared, lua, id.user);
        }
        Goods::Pass => {
            with_order(shared, id, |open| open.busy = true);
            let key = pass_key(id.game, id.user, item);
            let write = Write {
                user_ids: vec![id.user],
                ..Write::new(id.unique.clone(), shared.stores.unix_ms())
            };
            let id = id.clone();
            let request = DataRequest::Set(key, write);
            ask_data(
                shared,
                lua,
                request,
                move |shared, lua, reply| match reply {
                    Ok(_) => {
                        end_of(shared, player, &id, true, "");
                        given(shared, lua, &id);
                    }
                    Err(error) => {
                        warn(shared, "a pass that is paid could not be given yet", error);
                        with_order(shared, &id, |open| open.busy = false);
                    }
                },
            );
        }
    }
}

/// Asks for what players who have come ordered before, and looks at the orders of those
/// who are here.
pub(super) fn step(shared: &Rc<Shared>, lua: &Lua) {
    let state = &shared.market.server;
    if state.checkout.borrow().is_none() || !has_data(shared) {
        // The prompts of players who left are forgotten all the same.
        let mut prompts = state.prompts.borrow_mut();
        prompts.retain(|player, _| is_here(shared, *player));
        return;
    }
    let players = shared.players.borrow().players().to_vec();
    let here = |player: &InstanceId| players.contains(player);
    state.known.borrow_mut().retain(|player, _| here(player));
    state.prompts.borrow_mut().retain(|player, _| here(player));
    state.asked.borrow_mut().retain(|player, _| here(player));
    state.orders.borrow_mut().retain(|open| here(&open.player));
    // Taken out first: what is heard may ask again.
    let heard = {
        let mut checkout = state.checkout.borrow_mut();
        checkout.as_mut().map(|checkout| checkout.poll())
    };
    for one in heard.unwrap_or_default() {
        match one {
            Heard::Begun(id, said) => begun(shared, lua, id, said),
            Heard::Looked(id, said) => looked(shared, lua, id, said),
        }
    }
    let now = now(shared);
    for player in &players {
        let asked = state.known.borrow().get(player).copied();
        if asked.is_none_or(|at| at <= now) {
            state.known.borrow_mut().insert(*player, f64::INFINITY);
            ask_orders(shared, lua, *player);
        }
    }
    let due: Vec<_> = {
        let waited: HashSet<_> = {
            let prompts = state.prompts.borrow();
            prompts
                .values()
                .filter_map(|one| one.order.clone())
                .collect()
        };
        let mut orders = state.orders.borrow_mut();
        let due = orders.iter_mut().filter(|open| {
            // One paid waits for its receipt to be taken, which is not tried by the clock.
            let waits = open.order.paid.is_none() || open.given || is_pass(open);
            !open.busy && waits && open.look_at <= now
        });
        due.map(|open| {
            let [least, most] = match waited.contains(&open.id) && !open.coming {
                true => WAITED,
                false => UNWAITED,
            };
            open.look_at = now + ((now - open.since) / 20.0).clamp(least, most);
            open.busy = true;
            (open.id.clone(), open.player, open.given)
        })
        .collect()
    };
    let late: Vec<_> = {
        let orders = state.orders.borrow();
        let late = orders.iter().filter(|open| {
            open.order.paid.is_none() && !open.coming && now - open.since > PATIENCE
        });
        late.map(|open| (open.player, open.id.clone())).collect()
    };
    for (player, id) in late {
        end_of(shared, player, &id, false, TOO_LATE);
    }
    for (id, player, is_given) in due {
        if is_given {
            remove(shared, lua, &id);
        } else {
            look(shared, lua, player, id);
        }
    }
}

fn is_pass(open: &Open) -> bool {
    open.order.goods == Goods::Pass
}

/// Asks for the orders a player who has just come made before.
fn ask_orders(shared: &Rc<Shared>, lua: &Lua, player: InstanceId) {
    let user = user_of(shared, player);
    let (scope, prefix) = orders_of(user);
    let list = DataRequest::ListKeys(ListKeys {
        game: shared.stores.game(),
        store: LEDGER.to_owned(),
        scope: Some(scope.to_owned()),
        prefix,
        after: None,
        limit: 100,
        exclude_deleted: true,
        now_ms: shared.stores.unix_ms(),
    });
    ask_data(shared, lua, list, move |shared, lua, reply| match reply {
        Ok(DataReply::Keys(keys)) => {
            let game = shared.stores.game();
            for id in keys.iter().filter_map(|key| OrderId::of_key(game, key)) {
                look(shared, lua, player, id);
            }
        }
        other => {
            let why = failure(other);
            warn(shared, "a player's orders could not be read", why);
            let again = now(shared) + AGAIN;
            let mut known = shared.market.server.known.borrow_mut();
            known.insert(player, again);
        }
    });
}

/// Reads an order, gives what it is for if it is paid, and otherwise asks the provider how
/// its payment stands.
fn look(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, id: OrderId) {
    ask_data(
        shared,
        lua,
        DataRequest::Get(id.key()),
        move |shared, lua, reply| {
            with_order(shared, &id, |open| open.busy = false);
            let entry = match reply {
                Ok(DataReply::Got(Some(entry))) => entry,
                Ok(_) => {
                    // Given by the server the player was on before.
                    let mut orders = shared.market.server.orders.borrow_mut();
                    return orders.retain(|open| open.id != id);
                }
                Err(error) => return warn(shared, "a player's order could not be read", error),
            };
            let Some(order) = Order::read(&entry.value).filter(|_| is_here(shared, player)) else {
                return;
            };
            watch(shared, player, &id, order.clone(), entry.version);
            if order.paid.is_some() {
                return paid(shared, lua, &id);
            }
            with_order(shared, &id, |open| open.busy = true);
            if order.begun.is_none() {
                // Its server stopped before the player was shown where to pay.
                return remove(shared, lua, &id);
            }
            let mut checkout = shared.market.server.checkout.borrow_mut();
            if let Some(checkout) = checkout.as_mut() {
                checkout.look(&id, &order);
            }
        },
    );
}

/// The provider has said how an order's payment stands. One whose player has left is read
/// again, and asked after again, when they next join.
fn looked(shared: &Rc<Shared>, lua: &Lua, id: OrderId, said: Looked) {
    let found = {
        let orders = shared.market.server.orders.borrow();
        let open = orders.iter().find(|open| open.id == id);
        open.map(|open| (open.player, open.order.clone(), open.version))
    };
    let Some((player, mut order, version)) = found else {
        return;
    };
    let rest = || with_order(shared, &id, |open| open.busy = false);
    let over = |why: &str| {
        warn(shared, &format!("the order {id} is not paid"), why);
        remove(shared, lua, &id);
        end_of(shared, player, &id, false, NOT_PAID);
    };
    match said {
        Looked::Waiting => {
            let age = shared.stores.unix_ms().saturating_sub(order.made_ms);
            if age > UNPAID_MS {
                return over("nobody paid it in time");
            }
            rest();
        }
        Looked::Coming => {
            with_order(shared, &id, |open| {
                open.busy = false;
                open.coming = true;
            });
            end_of(shared, player, &id, false, COMING);
        }
        Looked::Unknown(why) => {
            warn(
                shared,
                &format!("the order {id} cannot be asked after"),
                why,
            );
            rest();
        }
        Looked::Over(why) => over(&why),
        Looked::Paid { amount, receipt } => {
            let owed = order.amount;
            if amount.currency() != owed.currency() || amount.parts < owed.parts {
                return over(&format!("{amount} was paid of {owed}"));
            }
            order.paid = Some(receipt);
            let write = write_order(shared, &id, &order, Some(version));
            ask_data(shared, lua, write, move |shared, lua, reply| match reply {
                Ok(DataReply::Stored(version, _)) => {
                    watch(shared, player, &id, order, version);
                    with_order(shared, &id, |open| open.busy = false);
                    paid(shared, lua, &id);
                }
                // The provider says the same when it is asked again.
                other => {
                    let why = failure(other);
                    warn(shared, "an order that is paid could not be marked so", why);
                    with_order(shared, &id, |open| open.busy = false);
                }
            });
        }
    }
}
