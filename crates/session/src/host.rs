//! Runs the battle on its own thread, so that a slow or minimised window on
//! the host's screen does not disturb the other players.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use battle_core::protocol::{InputQueue, Own};
use battle_core::rules::Rules;
use battle_core::server::Replicator;
use battle_core::sim::{TICK_RATE, Team, World};

use crate::link::{HostEvent, HostLink, PeerId};

#[derive(Clone, Copy)]
pub struct Settings {
    pub rules: Rules,
    pub max_players: usize,
    /// Everyone on the same side, against the computer.
    pub cooperative: bool,
    /// Where the host's own player starts.
    pub side: Team,
    pub seed: u64,
}

struct Player {
    ship: usize,
    replicator: Replicator,
    inputs: InputQueue,
    ticks_per_send: u32,
    /// They have just changed sides, and may still ask for the frigate they had.
    moved: bool,
}

/// Dropping it ends the battle for everyone.
pub struct Host {
    stop: Arc<AtomicBool>,
    players: Arc<AtomicU32>,
    god: Arc<AtomicBool>,
    again: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Host {
    pub fn start(settings: Settings, links: Vec<Box<dyn HostLink>>) -> Host {
        let stop = Arc::new(AtomicBool::new(false));
        let players = Arc::new(AtomicU32::new(0));
        let god = Arc::new(AtomicBool::new(false));
        let again = Arc::new(AtomicBool::new(false));
        let shared = (stop.clone(), players.clone(), god.clone(), again.clone());
        let thread = thread::spawn(move || run(settings, links, &shared.0, &shared.1, &shared.2, &shared.3));
        Host { stop, players, god, again, thread: Some(thread) }
    }
    /// Whoever plays on this computer cannot be harmed, and the computer's ships
    /// leave them alone.
    pub fn set_god(&self, on: bool) {
        self.god.store(on, Ordering::Relaxed);
    }
    /// Starts another battle now, with the same rules and players.
    pub fn restart(&self) {
        self.again.store(true, Ordering::Relaxed);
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

fn run(settings: Settings, mut links: Vec<Box<dyn HostLink>>, stop: &AtomicBool, count: &AtomicU32, god: &AtomicBool, again: &AtomicBool) {
    let mut world = World::with_rules(settings.rules, settings.seed);
    world.fold_in();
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
                            .then(|| world.take_ship(team_for_newcomer(&world, &settings, host_team(&world, &players))))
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
                            moved: false,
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

        if again.swap(false, Ordering::Relaxed) || world.finished() {
            let teams: Vec<Team> = players.values().map(|p| world.ships[p.ship].team).collect();
            world.restart(settings.seed ^ world.tick as u64);
            world.fold_in();
            for (p, team) in players.values_mut().zip(teams) {
                // There were enough ships for them in the last one.
                p.ship = world.take_ship(team).expect("no ship left");
            }
        }

        world.ships.iter_mut().for_each(|s| s.god = false);
        let leader = host_team(&world, &players);
        for ((link, _), p) in &mut players {
            let mut input = p.inputs.take();
            p.moved &= input.helm;
            input.helm &= !p.moved;
            // Together, the others follow the host.
            let side = if settings.cooperative && *link != 0 { leader } else { input.side };
            world.order(p.ship, input);
            if let Some(team) = side {
                let old = p.ship;
                p.ship = world.change_side(old, team);
                p.moved |= p.ship != old;
            }
            p.ship = world.change_ship(p.ship);
            // The first link is the host's own.
            world.ships[p.ship].god = *link == 0 && god.load(Ordering::Relaxed);
        }
        world.step();
        world.net_states(&mut states);
        for ((l, peer), p) in &mut players {
            if (world.tick + peer).is_multiple_of(p.ticks_per_send) {
                let own = Own::of(&world, p.ship, p.inputs.done);
                links[*l].send(*peer, p.replicator.build(world.tick, &states, &world.wrecks, &own));
            }
        }
    }
}

/// The team of the host's own player, on the first link.
fn host_team(world: &World, players: &HashMap<(usize, PeerId), Player>) -> Option<Team> {
    players.iter().find(|((link, _), _)| *link == 0).map(|(_, p)| world.ships[p.ship].team)
}

/// The others can ask for the other team later, see `Input::side`.
fn team_for_newcomer(world: &World, settings: &Settings, host: Option<Team>) -> Team {
    let humans = |team| world.ships.iter().filter(|s| s.human && s.team == team).count();
    match host {
        None => settings.side,
        Some(team) if settings.cooperative => team,
        _ if humans(Team::Blue) <= humans(Team::Red) => Team::Blue,
        _ => Team::Red,
    }
}
