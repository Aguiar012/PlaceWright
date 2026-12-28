//! What becomes of a provider's notification: the order it is about is marked paid, once
//! the provider has owned to it and the amount is the order's.

use std::time::{Duration, Instant};

use placewright_roles::{DataError, DataReply, DataRequest, DataResult, DataStore, Order, Write};

use crate::{Asks, Confirmed, Provider, Settings};

/// How long the data store has to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// What a notification came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// The order is paid, now or since an earlier notification.
    Paid,
    /// It is not to be believed, or is of nothing that matters here: why, for the log.
    Ignored(String),
    /// It could not be looked into now. The provider is to send it again.
    Later(String),
}

fn ask(store: &mut dyn DataStore, request: DataRequest) -> DataResult {
    let id = store.request(request);
    let started = Instant::now();
    loop {
        if let Some((_, reply)) = store.poll().into_iter().find(|(known, _)| *known == id) {
            return reply;
        }
        if started.elapsed() > PATIENCE {
            return Err(DataError::Failed("it does not answer".to_owned()));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Takes a notification. It waits for the provider and for the data store, on a thread
/// that may.
pub fn settle(
    provider: &dyn Provider,
    settings: &Settings,
    body: &str,
    asks: &dyn Asks,
    store: &mut dyn DataStore,
    now_ms: u64,
) -> Settled {
    let ignored = |why: &str| Settled::Ignored(why.to_owned());
    // Anyone may send anything here: what names no order that waits for its money costs
    // one look in the store, and the provider is not asked.
    let Some(named) = provider.names(body) else {
        return ignored("it names no order");
    };
    let entry = match ask(store, DataRequest::Get(named.key())) {
        Ok(DataReply::Got(Some(entry))) => entry,
        Ok(_) => return ignored("there is no such order, or it was given already"),
        Err(error) => return Settled::Later(error.to_string()),
    };
    let Some(mut order) = Order::read(&entry.value) else {
        return ignored("the order cannot be read");
    };
    if order.paid.is_some() {
        return Settled::Paid;
    }
    let (amount, payment) = match provider.confirm(settings, body, asks) {
        Ok(Confirmed::Paid {
            order,
            amount,
            payment,
        }) if order == named => (amount, payment),
        Ok(Confirmed::Paid { .. }) => return ignored("it is of another order"),
        Ok(Confirmed::Nothing(why)) => return Settled::Ignored(why),
        Err(why) => return Settled::Later(why.0),
    };
    let owed = order.amount;
    if amount.currency() != owed.currency() || amount.parts < owed.parts {
        return Settled::Ignored(format!("{amount} was paid for an order of {owed}"));
    }
    order.paid = Some(payment);
    let write = DataRequest::WriteIf {
        key: named.key(),
        expected: Some(entry.version),
        write: Write {
            user_ids: vec![named.user],
            ..Write::new(order.write(), now_ms)
        },
    };
    match ask(store, write) {
        Ok(_) => Settled::Paid,
        // Another notification of the same payment came first, or the order is old and was
        // removed: it is looked at again when this one is sent again.
        Err(error) => Settled::Later(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use placewright_roles::{GameId, Goods, MemoryDataStore, Money, OrderId};

    use super::*;
    use crate::fake::{notification, Fake, FakeServer};

    struct Away;

    impl Asks for Away {
        fn post(&self, _: &str, _: &str) -> Result<String, String> {
            Err("away".to_owned())
        }
    }

    #[test]
    fn an_order_is_paid_only_by_enough_of_the_right_money_from_the_provider() {
        let mut store = MemoryDataStore::new();
        let id = OrderId {
            game: GameId(9),
            user: 42,
            unique: "ab".to_owned(),
        };
        let order = Order {
            goods: Goods::Product,
            item: 7,
            robux: 300,
            amount: Money::new(300, "USD").unwrap(),
            place: 1,
            made_ms: 0,
            paid: None,
        };
        let none = Settings::new();
        let take = |body: &str, asks: &dyn Asks, store: &mut MemoryDataStore| {
            settle(&Fake, &none, body, asks, store, 5)
        };
        let good = notification("9/42/ab", "3.00", "USD");
        let ignored = |settled| matches!(settled, Settled::Ignored(_));
        assert!(ignored(take(&good, &FakeServer, &mut store)));
        let set = DataRequest::Set(id.key(), Write::new(order.write(), 1));
        ask(&mut store, set).unwrap();
        let paid = |store: &mut MemoryDataStore| match ask(store, DataRequest::Get(id.key())) {
            Ok(DataReply::Got(Some(entry))) => Order::read(&entry.value).unwrap().paid,
            other => panic!("{other:?}"),
        };
        for wrong in [
            notification("9/42/ab", "2.99", "USD"),
            notification("9/42/ab", "300", "JPY"),
            notification("9/42/other", "3.00", "USD"),
            good.replace("signed=fake", "signed=me"),
            "nonsense".to_owned(),
        ] {
            assert!(ignored(take(&wrong, &FakeServer, &mut store)), "{wrong}");
        }
        assert!(matches!(take(&good, &Away, &mut store), Settled::Later(_)));
        assert_eq!(paid(&mut store), None);
        assert_eq!(take(&good, &FakeServer, &mut store), Settled::Paid);
        assert_eq!(paid(&mut store).as_deref(), Some("fake"));
        // The same notification again, as providers send it.
        assert_eq!(take(&good, &Away, &mut store), Settled::Paid);
    }
}
