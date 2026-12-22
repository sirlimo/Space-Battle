//! Playing together: the host's battle, and the connections to it.
//!
//! `HostLink` and `GuestLink` hide how packets travel. `memory` joins the
//! host's own window to their battle, `internet` joins friends; Steam or
//! another service can be added beside them without touching the game.

pub mod host;
pub mod internet;
pub mod link;
