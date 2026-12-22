use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

pub type PeerId = u32;

pub enum HostEvent {
    Joined(PeerId),
    Packet(PeerId, Vec<u8>),
    Left(PeerId),
}

/// The host's end of the connections. Packets may be lost or arrive in
/// another order.
pub trait HostLink: Send {
    fn poll(&mut self) -> Vec<HostEvent>;
    fn send(&mut self, to: PeerId, packet: Vec<u8>);
    fn refuse(&mut self, peer: PeerId);
    /// How the packets for these players should be sized and spaced.
    fn pace(&self) -> Pace;
}

#[derive(Clone, Copy)]
pub struct Pace {
    pub max_bytes: usize,
    pub ticks_per_send: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Connecting,
    Connected {
        /// Time for a round trip, if the link measures it.
        ping_ms: Option<u32>,
        /// Packets go through a relay instead of straight to the host.
        relayed: bool,
    },
    Lost(String),
}

/// A player's end of the connection.
pub trait GuestLink: Send {
    fn poll(&mut self) -> Vec<Vec<u8>>;
    fn send(&mut self, packet: Vec<u8>);
    fn status(&self) -> Status;
}

/// Joins the host's own window to the battle, in the same program.
pub fn memory() -> (impl HostLink, impl GuestLink) {
    let (to_host, from_guest) = channel();
    let (to_guest, from_host) = channel();
    let open = Arc::new(AtomicBool::new(true));
    (
        MemoryHost { tx: to_guest, rx: from_guest, joined: false, left: false, open: open.clone() },
        MemoryGuest { tx: to_host, rx: from_host, open },
    )
}

struct MemoryHost {
    tx: Sender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
    joined: bool,
    left: bool,
    open: Arc<AtomicBool>,
}

impl HostLink for MemoryHost {
    fn poll(&mut self) -> Vec<HostEvent> {
        let mut events = Vec::new();
        if !self.joined {
            self.joined = true;
            events.push(HostEvent::Joined(0));
        }
        events.extend(self.rx.try_iter().map(|p| HostEvent::Packet(0, p)));
        if !self.left && !self.open.load(Ordering::Relaxed) {
            self.left = true;
            events.push(HostEvent::Left(0));
        }
        events
    }
    fn send(&mut self, _: PeerId, packet: Vec<u8>) {
        // Fails only once the window is gone, which `poll` reports.
        let _ = self.tx.send(packet);
    }
    fn refuse(&mut self, _: PeerId) {}
    fn pace(&self) -> Pace {
        Pace { max_bytes: 1 << 16, ticks_per_send: 1 }
    }
}

struct MemoryGuest {
    tx: Sender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
    open: Arc<AtomicBool>,
}

impl GuestLink for MemoryGuest {
    fn poll(&mut self) -> Vec<Vec<u8>> {
        self.rx.try_iter().collect()
    }
    fn send(&mut self, packet: Vec<u8>) {
        let _ = self.tx.send(packet);
    }
    fn status(&self) -> Status {
        Status::Connected { ping_ms: None, relayed: false }
    }
}

impl Drop for MemoryGuest {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Relaxed);
    }
}
