//! Runs the battle on its own thread, so that a slow or minimised window on
//! the host's screen does not disturb the other players.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use battle_core::protocol::{InputQueue, Own};
use battle_core::server::Replicator;
use battle_core::sim::{TICK_RATE, Team, World};

use crate::link::{HostEvent, HostLink, PeerId};

#[derive(Clone, Copy)]
pub struct Settings {
    pub frigates: usize,
    pub fighters: usize,
    pub max_players: usize,
    /// Everyone on the same side, against the computer.
    pub cooperative: bool,
    pub seed: u64,
}

struct Player {
    ship: usize,
    replicator: Replicator,
    inputs: InputQueue,
    ticks_per_send: u32,
}

/// Dropping it ends the battle for everyone.
pub struct Host {
    stop: Arc<AtomicBool>,
    players: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl Host {
    pub fn start(settings: Settings, links: Vec<Box<dyn HostLink>>) -> Host {
        let stop = Arc::new(AtomicBool::new(false));
        let players = Arc::new(AtomicU32::new(0));
        let shared = (stop.clone(), players.clone());
        let thread = thread::spawn(move || run(settings, links, &shared.0, &shared.1));
        Host { stop, players, thread: Some(thread) }
    }
    pub fn players(&self) -> u32 {
        self.players.load(Ordering::Relaxed)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            // A panic there has already been printed.
            let _ = t.join();
        }
    }
}

fn run(settings: Settings, mut links: Vec<Box<dyn HostLink>>, stop: &AtomicBool, count: &AtomicU32) {
    let mut world = World::new(0, settings.frigates, settings.fighters, settings.seed);
    let mut players: HashMap<(usize, PeerId), Player> = HashMap::new();
    let mut states = Vec::new();
    let tick = Duration::from_secs(1) / TICK_RATE;
    let mut due = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        due += tick;
        let now = Instant::now();
        if now > due + Duration::from_millis(250) {
            due = now; // the computer was asleep or far too busy: do not rush to catch up
        }
        thread::sleep(due.saturating_duration_since(now));

        for (l, link) in links.iter_mut().enumerate() {
            for event in link.poll() {
                match event {
                    HostEvent::Joined(peer) => {
                        let ship = (players.len() < settings.max_players)
                            .then(|| world.take_ship(team_for_newcomer(&world, settings.cooperative)))
                            .flatten();
                        let Some(ship) = ship else {
                            link.refuse(peer);
                            continue;
                        };
                        let pace = link.pace();
                        players.insert((l, peer), Player {
                            ship,
                            replicator: Replicator::new(pace.max_bytes, pace.ticks_per_send),
                            inputs: InputQueue::default(),
                            ticks_per_send: pace.ticks_per_send,
                        });
                    }
                    HostEvent::Packet(peer, bytes) => {
                        if let Some(p) = players.get_mut(&(l, peer)) {
                            for (number, input) in p.replicator.receive(&bytes).into_iter().flatten() {
                                p.inputs.push(number, input);
                            }
                        }
                    }
                    HostEvent::Left(peer) => {
                        if let Some(p) = players.remove(&(l, peer)) {
                            world.release_ship(p.ship);
                        }
                    }
                }
            }
        }
        count.store(players.len() as u32, Ordering::Relaxed);

        for p in players.values_mut() {
            world.ships[p.ship].input = p.inputs.next();
        }
        world.step();
        world.net_states(&mut states);
        for ((l, peer), p) in &mut players {
            if (world.tick + peer).is_multiple_of(p.ticks_per_send) {
                let s = &world.ships[p.ship];
                let own = Own {
                    ship: p.ship as u16,
                    input_done: p.inputs.done,
                    body: s.body,
                    engine_share: s.engine_share(),
                    kills: s.kills,
                    score: world.score,
                };
                links[*l].send(*peer, p.replicator.build(world.tick, &states, &own));
            }
        }
    }
}

fn team_for_newcomer(world: &World, cooperative: bool) -> Team {
    let humans = |team| world.ships.iter().filter(|s| s.human && s.team == team).count();
    if cooperative || humans(Team::Blue) <= humans(Team::Red) { Team::Blue } else { Team::Red }
}
