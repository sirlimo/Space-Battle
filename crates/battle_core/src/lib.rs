//! Heart of the engine: battle simulation and network replication.
//!
//! Nothing here opens a socket or draws anything. `server::Replicator` and
//! `client::ClientView` turn state into byte packets and back, so the same
//! code can run over plain UDP (load test) or Steam (the game).

pub mod ai;
pub mod bits;
pub mod client;
pub mod groups;
pub mod guns;
pub mod math;
pub mod parts;
pub mod protocol;
pub mod rules;
pub mod server;
pub mod sim;
pub mod state;
pub mod wrecks;
