//! Host side: decides what each player receives, and when.
//!
//! The host knows what each player was last sent, so it can work out how wrong
//! that player's picture of every ship is now, in pixels on their screen. This
//! error builds up as a "debt". Each packet pays the largest debts first and
//! stops at the size limit, so a player's bandwidth is capped however large the
//! battle is, and a ship flying straight costs almost nothing.

use std::collections::VecDeque;

use crate::bits::BitWriter;
use crate::math::Vec3;
use crate::protocol::{AGE_BITS, ClientPacket, HISTORY, Own, widen};
use crate::sim::{Class, Input, TICK_RATE};
use crate::state::{ID_BITS, NetState};
use crate::wrecks::Wreck;

/// Every ship is refreshed this many times a second at least, in case the
/// packet that carried its last change was lost.
const MIN_RATE: f32 = 1.0;
/// A ship is due as soon as its error reaches this many pixels, on a
/// 1920-pixel screen; smaller errors take longer to become due.
const VISIBLE_PIXELS: f32 = 2.0;
/// Pixels covered by one metre seen from one metre away, on that screen.
const PIXELS: f32 = 960.0;
/// Wrecks are sent again after this long until the player has them, and only so
/// many in one packet.
const WRECK_TICKS: u32 = TICK_RATE / 3;
const WRECKS_PER_PACKET: usize = 4;
/// One packet in this many tells how the battle goes.
const BRIEF_EVERY: u32 = 8;

#[derive(Clone, Copy)]
struct Baseline {
    seq: u32,
    tick: u32,
    state: NetState,
}

#[derive(Clone, Copy, Default)]
struct Tracked {
    base: Option<Baseline>,
    debt: f32,
    sent: Option<(u32, NetState)>,
}

struct Sent {
    seq: u32,
    tick: u32,
    ships: Vec<(u16, NetState)>,
    wrecks: Vec<WreckId>,
}

type WreckId = (Class, u16);

#[derive(Clone, Copy)]
struct WreckSent {
    id: WreckId,
    tick: u32,
    known: bool,
}

/// Everything the host remembers about one player's connection.
pub struct Replicator {
    pub max_bytes: usize,
    /// A packet is built every this many ticks.
    pub ticks_per_send: u32,
    seq: u32,
    newest_input: u32,
    tracked: Vec<Tracked>,
    sent: VecDeque<Sent>,
    wrecks: Vec<WreckSent>,
    order: Vec<(f32, u16)>,
}

impl Replicator {
    pub fn new(max_bytes: usize, ticks_per_send: u32) -> Replicator {
        Replicator {
            max_bytes,
            ticks_per_send,
            seq: 0,
            newest_input: 0,
            tracked: Vec::new(),
            sent: VecDeque::new(),
            wrecks: Vec::new(),
            order: Vec::new(),
        }
    }

    /// Handles a packet from the player. Returns the inputs not seen before,
    /// numbered, oldest first; None if the packet is malformed.
    pub fn receive(&mut self, bytes: &[u8]) -> Option<Vec<(u32, Input)>> {
        let p = ClientPacket::decode(bytes)?;
        let ack = widen(p.ack as u32, self.seq);
        for s in &self.sent {
            let behind = ack.wrapping_sub(s.seq);
            if behind < 32 && p.ack_bits & (1 << behind) != 0 {
                self.wrecks.iter_mut().filter(|w| s.wrecks.contains(&w.id)).for_each(|w| w.known = true);
                for &(id, state) in &s.ships {
                    let t = &mut self.tracked[id as usize];
                    if t.base.is_none_or(|b| b.seq < s.seq) {
                        t.base = Some(Baseline { seq: s.seq, tick: s.tick, state });
                    }
                }
            }
        }
        let newest = widen(p.newest_input as u32, self.newest_input);
        let mut fresh = Vec::new();
        for (age, input) in p.inputs.iter().enumerate().rev() {
            let number = newest.wrapping_sub(age as u32);
            if number.wrapping_sub(self.newest_input) as i32 > 0 {
                self.newest_input = number;
                fresh.push((number, *input));
            }
        }
        Some(fresh)
    }

    pub fn build(&mut self, tick: u32, ships: &[NetState], wrecks: &[Wreck], own: &Own) -> Vec<u8> {
        self.seq += 1;
        self.tracked.resize(ships.len(), Tracked::default());
        self.prioritize(tick, ships, own.ship);

        let mut w = BitWriter::default();
        w.write(self.seq & 0xFFFF, 16);
        w.write(tick, 32);
        own.write(&mut w, self.seq % BRIEF_EVERY == 1);
        let wrecks = self.write_wrecks(&mut w, tick, wrecks);
        let mut included = Vec::with_capacity(64);
        for &(_, id) in &self.order {
            let state = ships[id as usize];
            let base = self.tracked[id as usize].base.filter(|b| self.seq - b.seq < HISTORY);
            let mark = w.mark();
            w.flag(true);
            w.write(id as u32, ID_BITS);
            w.flag(base.is_some());
            if let Some(b) = base {
                w.write(self.seq - b.seq, AGE_BITS);
                state.write(&mut w, Some(&b.state.extrapolated(tick - b.tick)));
            } else {
                state.write(&mut w, None);
            }
            // Room is kept for the end marker.
            if w.bytes() + 1 > self.max_bytes {
                w.rollback(mark);
                break;
            }
            included.push((id, state));
        }
        w.flag(false);

        for (id, s) in &included {
            let t = &mut self.tracked[*id as usize];
            t.debt = 0.0;
            t.sent = Some((tick, *s));
        }
        self.sent.push_back(Sent { seq: self.seq, tick, ships: included, wrecks });
        if self.sent.len() > HISTORY as usize {
            self.sent.pop_front();
        }
        w.finish()
    }

    /// Sends the wrecks that the player may not have, and returns which.
    fn write_wrecks(&mut self, w: &mut BitWriter, tick: u32, wrecks: &[Wreck]) -> Vec<WreckId> {
        let id = |w: &Wreck| (w.state.class, w.serial);
        self.wrecks.retain(|s| wrecks.iter().any(|w| id(w) == s.id));
        let mut out = Vec::new();
        for wreck in wrecks.iter().rev() {
            if out.len() == WRECKS_PER_PACKET {
                break;
            }
            let sent = self.wrecks.iter_mut().find(|s| s.id == id(wreck));
            if sent.as_ref().is_some_and(|s| s.known || tick < s.tick + WRECK_TICKS) {
                continue;
            }
            let mark = w.mark();
            w.flag(true);
            wreck.write(w);
            // Some room is left for the ships.
            if w.bytes() > self.max_bytes * 3 / 4 {
                w.rollback(mark);
                break;
            }
            match sent {
                Some(s) => s.tick = tick,
                None => self.wrecks.push(WreckSent { id: id(wreck), tick, known: false }),
            }
            out.push(id(wreck));
        }
        w.flag(false);
        out
    }

    fn prioritize(&mut self, tick: u32, ships: &[NetState], own: u16) {
        let me = &ships[own as usize];
        let (eye, forward) = (me.position(), me.rotation().rotate(Vec3::FORWARD));
        self.order.clear();
        for (i, s) in ships.iter().enumerate() {
            let t = &mut self.tracked[i];
            let id = i as u16;
            if id == own {
                self.order.push((f32::MAX, id));
                continue;
            }
            t.debt += MIN_RATE * self.ticks_per_send as f32 / TICK_RATE as f32;
            match t.sent {
                Some((at, seen)) if (seen.life, seen.alive()) == (s.life, s.alive()) => {
                    // A wreck does not move.
                    if s.alive() {
                        let to = s.position() - eye;
                        let dist = to.length().max(20.0);
                        let pixels = error_metres(&seen.extrapolated(tick - at), s) / dist * PIXELS;
                        let mut notice = pixels / VISIBLE_PIXELS;
                        if dist > 300.0 && to.dot(forward) < 0.3 * dist {
                            notice *= 0.3; // off screen
                        }
                        if s.target == own || me.target == id {
                            notice *= 3.0;
                        }
                        t.debt += notice;
                        // A missed salvo would leave shells nobody sees.
                        if s.volleys != seen.volleys {
                            t.debt += 5.0;
                        }
                        // Players are shown who aims at them.
                        if (s.target == own) != (seen.target == own) {
                            t.debt += 5.0;
                        }
                    }
                }
                // Never seen, destroyed or respawned: tell the player soon.
                _ => t.debt += 5.0,
            }
            // Everyone must see a fold open in time.
            if t.sent.is_some_and(|(_, seen)| seen.fold != s.fold) {
                t.debt += 5.0;
            }
            if t.debt >= 1.0 {
                self.order.push((t.debt, id));
            }
        }
        self.order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    }
}

/// How far the most displaced part of a ship is from where a player sees it.
fn error_metres(seen: &NetState, real: &NetState) -> f32 {
    let sp = real.class.specs();
    let nose = if seen.rot == real.rot {
        0.0
    } else {
        let turn = seen.rotation().rotate(Vec3::FORWARD) - real.rotation().rotate(Vec3::FORWARD);
        turn.length() * (sp.half_length + sp.radius)
    };
    (seen.position() - real.position()).length() + nose
}
