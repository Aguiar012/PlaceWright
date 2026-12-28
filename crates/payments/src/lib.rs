//! How players pay for what a game sells.
//!
//! A [`Provider`] is a service that takes players' money: its name in the project file,
//! what it needs of the developer for each way a game is played, and how a payment is
//! begun and then asked after. Everything about one provider is in its own module;
//! nothing outside it names one, but for the list in [`providers`]. The project file, the
//! wizard and the game server all go through that list.
//!
//! A new provider is a new module with an implementation of [`Provider`], and a line in
//! [`providers`].
//!
//! - [`Sales`] is what a game sells and what a Robux is worth in it.
//! - [`Till`] is the provider a game chose with its settings, as a hosted game has it, and
//!   [`Cashier`] is one at work.
//!
//! The design is in `.claude/docs/design/purchases.md`.

mod asks;
pub mod fake;
mod paypal;
mod provider;
mod sales;
pub mod stand_in;
mod till;

pub use asks::{Asks, Internet, Method, Reply, Request};
pub use provider::{
    env_var, provider, providers, Field, Provider, Settings, Teller, Use, DEFAULT_PROVIDER,
};
pub use sales::{Item, Sales};
pub use till::{Cashier, Practice, Till};
