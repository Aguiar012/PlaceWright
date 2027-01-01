//! A store of the device's own, which a client buys through where the payment provider has
//! no page to pay on.

/// What the device's store is asked to sell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreSale {
    /// The store's own name for the product.
    pub product: String,
    /// The game's name for the player, which tells nothing of who they are.
    pub account: String,
    /// The game's name for the order. The store must keep both with the purchase, where the
    /// server finds them when it asks the store about it.
    pub order: String,
}

/// What a device's store has to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreSaid {
    /// What a product costs, as the player is to read it; `None` for one the store does not
    /// sell, or while there is no store.
    Price {
        product: String,
        price: Option<String>,
    },
    /// The player has bought something, or has agreed to and pays later. It is said of a
    /// purchase of now and of one of before that the game's server has not finished.
    Purchase {
        /// [`StoreSale::order`], as it was kept with the purchase.
        order: String,
        /// What the server asks the store after the purchase by.
        token: String,
    },
    /// The player closed the store's screen, and has bought nothing.
    Closed { order: String },
    /// The store could not sell it: why, for the log. If it did after all, it says so as a
    /// `Purchase` later.
    Failed { order: String, why: String },
}

/// The store of the device a client runs on. Nothing it says is believed by the server,
/// which asks the store itself. No call waits: the answers come from [`poll`](Self::poll).
pub trait DeviceStore {
    /// Asks what a product costs. Answered with [`StoreSaid::Price`].
    fn price(&mut self, product: &str);

    /// Opens the store's own screen. Answered with [`StoreSaid::Purchase`],
    /// [`StoreSaid::Closed`] or [`StoreSaid::Failed`].
    fn buy(&mut self, sale: &StoreSale);

    /// Asks for every purchase that is not finished, whenever it was made. Answered with a
    /// [`StoreSaid::Purchase`] for each. It is asked once by each client, as it joins.
    fn unfinished(&mut self);

    /// What the store has said since.
    fn poll(&mut self) -> Vec<StoreSaid>;
}
