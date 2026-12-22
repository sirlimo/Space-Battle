//! A simulated player. It flies using only what it received, like a real one.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use battle_core::ai::{lead, steer};
use battle_core::client::ClientView;
use battle_core::math::{Rng, Vec3};
use battle_core::sim::{Input, NO_TARGET, TICK_RATE};

use crate::Truth;
use crate::stats::ViewStats;

/// Applied in each direction.
#[derive(Clone, Copy)]
pub struct Network {
    pub loss: f32,
    pub delay_ms: f32,
    pub jitter_ms: f32,
}

/// Holds packets back, and loses some, like an internet connection.
struct Wire {
    held: Vec<(Instant, Vec<u8>)>,
    network: Network,
}

impl Wire {
    fn push(&mut self, packet: Vec<u8>, now: Instant, rng: &mut Rng) {
        if rng.unit() >= self.network.loss {
            let ms = self.network.delay_ms + rng.range(-1.0, 1.0) * self.network.jitter_ms;
            self.held.push((now + Duration::from_secs_f32(ms.max(0.0) / 1000.0), packet));
        }
    }
    fn due(&mut self, now: Instant) -> Vec<Vec<u8>> {
        let mut out: Vec<_> = self.held.extract_if(.., |p| p.0 <= now).collect();
        out.sort_by_key(|p| p.0);
        out.into_iter().map(|p| p.1).collect()
    }
}

const INPUT_PERIOD: Duration = Duration::from_millis(33);

pub struct Bot {
    socket: UdpSocket,
    host: SocketAddr,
    incoming: Wire,
    outgoing: Wire,
    view: ClientView,
    rng: Rng,
    next_input: Instant,
    evade_until: u32,
    pub packets: u64,
    pub refused: u64,
}

impl Bot {
    pub fn new(i: usize, host: SocketAddr, network: Network) -> Bot {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        Bot {
            socket,
            host,
            incoming: Wire { held: Vec::new(), network },
            outgoing: Wire { held: Vec::new(), network },
            view: ClientView::default(),
            rng: Rng::new(1000 + i as u64),
            next_input: Instant::now() + INPUT_PERIOD * i as u32 / 40,
            evade_until: 0,
            packets: 0,
            refused: 0,
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.socket.local_addr().unwrap()
    }

    pub fn update(&mut self, truth: &Truth, stats: &mut ViewStats, measure_from: u32) {
        let now = Instant::now();
        let mut buf = [0u8; 2048];
        while let Ok(len) = self.socket.recv(&mut buf) {
            self.incoming.push(buf[..len].to_vec(), now, &mut self.rng);
        }
        for packet in self.incoming.due(now) {
            self.packets += 1;
            let before = self.view.tick;
            if self.view.receive(&packet).is_none() {
                self.refused += 1;
            } else if self.view.tick > before && self.view.tick > measure_from {
                self.compare(truth, stats);
            }
        }
        if now >= self.next_input {
            self.next_input += INPUT_PERIOD;
            let input = self.fly();
            let packet = self.view.build(input);
            self.outgoing.push(packet, now, &mut self.rng);
        }
        for packet in self.outgoing.due(now) {
            let _ = self.socket.send_to(&packet, self.host);
        }
    }

    fn compare(&self, truth: &Truth, stats: &mut ViewStats) {
        let tick = self.view.tick;
        let Some(real) = truth.get(tick) else { return };
        let me = self.view.ship as usize;
        let eye = real[me].position();
        for (i, r) in real.iter().enumerate().filter(|(i, _)| *i != me) {
            let (Some(seen), Some((t, _))) = (self.view.estimate(i, tick), self.view.known(i)) else {
                stats.unknown();
                continue;
            };
            if (seen.life, seen.alive()) != (r.life, r.alive()) {
                stats.wrong_status();
            } else if r.alive() {
                let distance = (r.position() - eye).length();
                let error = (r.position() - seen.position()).length();
                stats.compare(distance, error, (tick - t) as f32 * 1000.0 / TICK_RATE as f32);
            }
        }
    }

    fn fly(&mut self) -> Input {
        let tick = self.view.tick;
        let idle = Input { throttle: 255, ..Input::default() };
        let Some((_, me)) = self.view.known(self.view.ship as usize) else { return idle };
        let mut best = (f32::MAX, NO_TARGET);
        for i in 0..self.view.ship_slots() {
            if let Some(s) = self.view.estimate(i, tick).filter(|s| s.team != me.team && s.alive()) {
                let d = (s.position() - me.position()).length();
                if d < best.0 {
                    best = (d, i as u16);
                }
            }
        }
        let Some(target) = self.view.estimate(best.1 as usize, tick) else { return idle };
        if best.0 < 120.0 {
            self.evade_until = tick + TICK_RATE;
        }
        let evading = tick < self.evade_until;
        let dir = if evading {
            me.rotation().rotate(Vec3 { x: 0.5, y: 0.6, z: 0.6 })
        } else {
            lead(me.position(), target.position(), target.velocity(), 1200.0)
        };
        let (pitch, yaw, ahead) = steer(me.rotation(), dir);
        Input { pitch, yaw, roll: 0, throttle: 255, fire: !evading && ahead > 0.99 && best.0 < 1200.0, target: best.1 }
    }
}
