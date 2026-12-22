//! Free connections over the internet, with iroh: players share a code, and
//! their computers connect straight to each other. When a router prevents it,
//! packets go through iroh's public relays, encrypted. No account needed.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use battle_core::protocol::VERSION;
use bytes::Bytes;
use iroh::endpoint::{Connection, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId};
use tokio::runtime::Runtime;

use crate::link::{GuestLink, HostEvent, HostLink, Pace, PeerId, Status};

const FULL: u32 = 1;

/// Where a host can be found: its code, and an address when it is known.
#[derive(Clone, Debug)]
pub struct Code(EndpointAddr);

impl Code {
    /// Reads `code` or `code@address:port`.
    pub fn parse(text: &str) -> Option<Code> {
        let (id, address) = match text.trim().split_once('@') {
            Some((id, address)) => (id, Some(address)),
            None => (text.trim(), None),
        };
        let mut addr = EndpointAddr::new(id.parse::<EndpointId>().ok()?);
        if let Some(a) = address {
            addr = addr.with_ip_addr(a.parse::<SocketAddr>().ok()?);
        }
        Some(Code(addr))
    }
}

fn runtime() -> Result<Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
}

type Connections = Arc<Mutex<HashMap<PeerId, Connection>>>;

pub struct InternetHost {
    events: Receiver<HostEvent>,
    connections: Connections,
    endpoint: Endpoint,
    runtime: Option<Runtime>,
}

impl InternetHost {
    pub fn open() -> Result<InternetHost, String> {
        let runtime = runtime()?;
        let endpoint = runtime
            .block_on(Endpoint::builder(presets::N0).alpns(vec![VERSION.to_vec()]).bind())
            .map_err(|e| e.to_string())?;
        let (tx, events) = channel();
        let connections = Connections::default();
        runtime.spawn(accept(endpoint.clone(), tx, connections.clone()));
        Ok(InternetHost { events, connections, endpoint, runtime: Some(runtime) })
    }

    /// The code to give to friends.
    pub fn code(&self) -> String {
        self.endpoint.id().to_string()
    }

    /// Code with this computer's own address, for a game without internet.
    pub fn local_code(&self) -> Option<String> {
        let port = self.endpoint.bound_sockets().iter().find(|a| a.is_ipv4())?.port();
        Some(format!("{}@127.0.0.1:{port}", self.code()))
    }
}

async fn accept(endpoint: Endpoint, events: Sender<HostEvent>, connections: Connections) {
    let mut next: PeerId = 0;
    while let Some(incoming) = endpoint.accept().await {
        let peer = next;
        next += 1;
        let (events, connections) = (events.clone(), connections.clone());
        tokio::spawn(async move {
            // A failure here is a player who gave up or has another version.
            let Ok(connection) = incoming.await else { return };
            connections.lock().unwrap().insert(peer, connection.clone());
            // Sending fails only when the game is closing.
            let _ = events.send(HostEvent::Joined(peer));
            while let Ok(packet) = connection.read_datagram().await {
                let _ = events.send(HostEvent::Packet(peer, packet.to_vec()));
            }
            connections.lock().unwrap().remove(&peer);
            let _ = events.send(HostEvent::Left(peer));
        });
    }
}

impl HostLink for InternetHost {
    fn poll(&mut self) -> Vec<HostEvent> {
        self.events.try_iter().collect()
    }
    fn send(&mut self, to: PeerId, packet: Vec<u8>) {
        if let Some(c) = self.connections.lock().unwrap().get(&to) {
            // A packet that cannot leave is a lost packet, like any other.
            let _ = c.send_datagram(Bytes::from(packet));
        }
    }
    fn refuse(&mut self, peer: PeerId) {
        if let Some(c) = self.connections.lock().unwrap().remove(&peer) {
            c.close(FULL.into(), b"full");
        }
    }
    fn pace(&self) -> Pace {
        // Fits in the smallest packet that every internet path carries whole.
        Pace { max_bytes: 1080, ticks_per_send: 2 }
    }
}

impl Drop for InternetHost {
    fn drop(&mut self) {
        close(&self.endpoint, self.runtime.take());
    }
}

/// Tells the other side, without holding the game for long.
fn close(endpoint: &Endpoint, runtime: Option<Runtime>) {
    if let Some(rt) = runtime {
        let _ = rt.block_on(async { tokio::time::timeout(Duration::from_secs(1), endpoint.close()).await });
        rt.shutdown_background();
    }
}

enum Stage {
    Connecting,
    Connected(Connection),
    Lost(String),
}

pub struct InternetGuest {
    packets: Receiver<Vec<u8>>,
    stage: Arc<Mutex<Stage>>,
    endpoint: Arc<Mutex<Option<Endpoint>>>,
    runtime: Option<Runtime>,
}

impl InternetGuest {
    /// Starts connecting; `status` tells how it goes.
    pub fn join(code: Code) -> Result<InternetGuest, String> {
        let runtime = runtime()?;
        let (tx, packets) = channel();
        let stage = Arc::new(Mutex::new(Stage::Connecting));
        let endpoint = Arc::new(Mutex::new(None));
        let (s, e) = (stage.clone(), endpoint.clone());
        runtime.spawn(async move {
            let reason = play(code, tx, &s, &e).await;
            *s.lock().unwrap() = Stage::Lost(reason);
        });
        Ok(InternetGuest { packets, stage, endpoint, runtime: Some(runtime) })
    }
}

/// Runs until the connection ends, and returns why.
async fn play(code: Code, tx: Sender<Vec<u8>>, stage: &Mutex<Stage>, slot: &Mutex<Option<Endpoint>>) -> String {
    let endpoint = match Endpoint::bind(presets::N0).await {
        Ok(e) => e,
        Err(e) => return format!("Impossible d'ouvrir une connexion : {e}"),
    };
    *slot.lock().unwrap() = Some(endpoint.clone());
    let connecting = tokio::time::timeout(Duration::from_secs(25), endpoint.connect(code.0, VERSION)).await;
    let connection = match connecting {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            return format!("Partie introuvable. Vérifiez le code, et que vous avez tous la même version du jeu.\n({e})");
        }
        Err(_) => return "L'hôte ne répond pas.".into(),
    };
    *stage.lock().unwrap() = Stage::Connected(connection.clone());
    while let Ok(packet) = connection.read_datagram().await {
        if tx.send(packet.to_vec()).is_err() {
            break;
        }
    }
    match connection.close_reason() {
        Some(iroh::endpoint::ConnectionError::ApplicationClosed(c)) if c.error_code == FULL.into() => {
            "La partie est complète.".into()
        }
        Some(iroh::endpoint::ConnectionError::ApplicationClosed(_)) => "L'hôte a quitté la partie.".into(),
        _ => "La connexion avec l'hôte est perdue.".into(),
    }
}

impl GuestLink for InternetGuest {
    fn poll(&mut self) -> Vec<Vec<u8>> {
        self.packets.try_iter().collect()
    }
    fn send(&mut self, packet: Vec<u8>) {
        if let Stage::Connected(c) = &*self.stage.lock().unwrap() {
            let _ = c.send_datagram(Bytes::from(packet));
        }
    }
    fn status(&self) -> Status {
        match &*self.stage.lock().unwrap() {
            Stage::Connecting => Status::Connecting,
            Stage::Lost(why) => Status::Lost(why.clone()),
            Stage::Connected(c) => {
                let paths = c.paths();
                let used = paths.iter().find(|p| p.is_selected());
                Status::Connected {
                    ping_ms: used.as_ref().map(|p| p.rtt().as_millis() as u32),
                    relayed: used.is_some_and(|p| p.is_relay()),
                }
            }
        }
    }
}

impl Drop for InternetGuest {
    fn drop(&mut self) {
        let endpoint = self.endpoint.lock().unwrap().take();
        if let Some(e) = endpoint {
            close(&e, self.runtime.take());
        } else if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}
