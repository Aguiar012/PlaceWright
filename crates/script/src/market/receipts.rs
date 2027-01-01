//! `ProcessReceipt`: the function of the game's own that gives a player a product, asked
//! until it says that it has.

use std::cell::Cell;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::Value;
use placewright_roles::{Goods, Order, OrderId};

use super::server::{given, with_order};
use super::{PROCESS_RECEIPT, SERVICE};
use crate::remote::callback::{callback, outcome, run_function};
use crate::remote::decides;
use crate::runtime::{OutputLevel, Shared};
use crate::values::from_lua;

/// The item of `ProductPurchaseDecision` that says the product was given.
const GRANTED: u32 = 1;

/// The items of `CurrencyType` and `ProductPurchaseChannel` a receipt has.
const ROBUX: u32 = 1;
const IN_EXPERIENCE: u32 = 1;

/// A script set the function: it is asked of everything that waits for it.
pub(crate) fn callback_set(shared: &Rc<Shared>) {
    if !decides(shared) {
        return;
    }
    let users: Vec<_> = {
        let orders = shared.market.server.orders.borrow();
        orders.iter().map(|open| open.id.user).collect()
    };
    let Some(lua) = shared.lua.try_upgrade() else {
        return;
    };
    for user in users {
        give(shared, &lua, user);
    }
}

/// Asks the function to give a user each product that is paid and not given. One it does
/// not say it gave waits until the user joins again or buys something more, or the
/// function is set again, as on Roblox.
pub(super) fn give(shared: &Rc<Shared>, lua: &Lua, user: i64) {
    let due: Vec<_> = {
        let mut orders = shared.market.server.orders.borrow_mut();
        let due = orders.iter_mut().filter(|open| {
            let is_product = open.order.goods == Goods::Product;
            let waits = open.order.paid.is_some() && !open.given && !open.busy;
            open.id.user == user && is_product && waits
        });
        due.map(|open| (open.id.clone(), open.order.clone()))
            .collect()
    };
    for (id, order) in due {
        let function = {
            let service = shared.model.borrow().service(SERVICE);
            service.and_then(|service| callback(shared, service, PROCESS_RECEIPT))
        };
        // Until a script sets one, it waits.
        let Some(function) = function else {
            return;
        };
        with_order(shared, &id, |open| open.busy = true);
        let done = Rc::new(Cell::new(false));
        let (weak, finished) = (Rc::downgrade(shared), done.clone());
        let of = (id.clone(), order.clone());
        let finish = move |lua: &Lua, values: MultiValue| {
            if let Some(shared) = weak.upgrade().filter(|_| !finished.replace(true)) {
                decided(
                    &shared,
                    lua,
                    (&of.0, &of.1),
                    outcome(PROCESS_RECEIPT, values),
                );
            }
            Ok(())
        };
        let failed = run_function(shared, PROCESS_RECEIPT, function, finish, |lua| {
            let receipt = lua.create_table()?;
            receipt.raw_set("PlayerId", id.user as f64)?;
            receipt.raw_set("PlaceIdWherePurchased", order.place as f64)?;
            receipt.raw_set("PurchaseId", id.unique.as_str())?;
            receipt.raw_set("ProductId", order.item as f64)?;
            receipt.raw_set("CurrencySpent", order.robux as f64)?;
            for (field, name, item) in [
                ("CurrencyType", "CurrencyType", ROBUX),
                (
                    "ProductPurchaseChannel",
                    "ProductPurchaseChannel",
                    IN_EXPERIENCE,
                ),
            ] {
                let item = shared.to_lua(lua, &Value::enum_item(name, item))?;
                receipt.raw_set(field, item)?;
            }
            Ok(vec![LuaValue::Table(receipt)])
        });
        if let Some(message) = failed.filter(|_| !done.replace(true)) {
            decided(shared, lua, (&id, &order), Err(message));
        }
    }
}

/// Hears what the function said of one receipt.
fn decided(
    shared: &Rc<Shared>,
    lua: &Lua,
    (id, order): (&OrderId, &Order),
    said: Result<Vec<LuaValue>, String>,
) {
    let decision = match said {
        Ok(values) => values.into_iter().next().unwrap_or(LuaValue::Nil),
        Err(why) => {
            shared.emit(OutputLevel::Error, &why);
            LuaValue::Nil
        }
    };
    let granted = match from_lua(&decision) {
        Ok(Value::Enum(item)) => {
            &*item.enum_name == "ProductPurchaseDecision" && item.value == GRANTED
        }
        _ => false,
    };
    if granted {
        given(shared, lua, id, order);
    } else {
        with_order(shared, id, |open| open.busy = false);
    }
}
