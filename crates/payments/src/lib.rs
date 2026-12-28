//! How players pay for what a game sells.
//!
//! A [`Provider`] is a service that takes players' money: its name in the project file,
//! the settings it needs of the developer, the page a player pays on, and how its word
//! that the money came is checked. Everything about one provider is in its own module;
//! nothing outside it names one, but for the list in [`providers`]. The project file, the
//! wizard, the game server and the coordinator all go through that list.
//!
//! A new provider is a new module with an implementation of [`Provider`], and a line in
//! [`providers`].
//!
//! - [`Sales`] is what a game sells and what a Robux is worth in it.
//! - [`Till`] is the provider a game chose with its settings, as a running game has it.
//! - [`settle`] takes a provider's notification and marks the order paid, if it is true.
//!
//! The design is in `.claude/docs/design/purchases.md`.

pub mod fake;
mod paypal;
mod provider;
mod sales;
mod settle;
mod till;

pub use provider::{
    provider, providers, Asks, Confirmed, Field, Provider, Settings, Unsure, DEFAULT_PROVIDER,
};
pub use sales::{Item, Sales};
pub use settle::{settle, Settled};
pub use till::{notify_path, Practice, Till, NOTIFY};
