//! The transport over a WebSocket, for where QUIC does not get through: a proxy that
//! carries HTTPS alone, or a network that blocks UDP.
//!
//! The socket goes to the coordinator, on its own HTTPS port, and the coordinator
//! carries what crosses it to the game server over QUIC. So a game server knows of no
//! WebSocket, and needs no port or certificate for one.
//!
//! - [`WebSocketConnector`] is the native client's end. The browser client's is the
//!   browser's own WebSocket, in `placewright_transport::web_socket`.
//! - [`carry`] is the coordinator's: it moves both channels between a socket that has
//!   opened and a [`RelayEnd`](placewright_quic::RelayEnd).
//!
//! What the socket's messages hold, and how an end that falls behind is spared what is
//! old, is [`placewright_transport::mux`]; this crate gives it a socket and a clock.
//!
//! This crate is native only: it uses threads and sockets. The design is in
//! `.claude/docs/design/websocket.md`.

mod client;
mod relay;
mod socket;

pub use client::WebSocketConnector;
pub use relay::{carry, FIRST_MESSAGE};
pub use socket::socket_config;
