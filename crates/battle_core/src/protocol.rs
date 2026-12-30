//! Packet contents shared by both ends, other than ship states.

use std::collections::VecDeque;

use crate::bits::{BitReader, BitWriter};
use crate::math::{Quat, Vec3, vec3};
use crate::parts::Able;
use crate::rules::Brief;
use crate::sim::{Body, Flight, Input, NO_TARGET, SQUAD, Squad, TICK_RATE, Task, Team, World};
use crate::state::{ID_BITS, read_hand, read_place, write_hand, write_place};

/// Two games can only play together if this is the same. Change it whenever
/// packets change.
pub const VERSION: &[u8] = b"space-battle/19";

/// States sent more than this many packets ago can no longer be a reference.
pub const HISTORY: u32 = 128;
pub const AGE_BITS: u32 = 7;

/// Packets per second sent by a player: one for every two inputs.
pub const TICKS_PER_CLIENT_PACKET: u32 = 2;
/// Inputs in each packet. Each is sent twice, so one lost packet costs nothing.
pub const INPUT_COPIES: usize = 4;

/// Restores a full sequence number from its low 16 bits and a nearby value.
pub fn widen(low: u32, near: u32) -> u32 {
    near.wrapping_add((low as u16).wrapping_sub(near as u16) as i16 as i32 as u32)
}

/// What a client sends: which packets it received, and its latest inputs.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientPacket {
    pub ack: u16,
    /// Bit n set: packet `ack - n` was received.
    pub ack_bits: u32,
    /// Number of the first input below; each one after it is one older.
    pub newest_input: u16,
    pub inputs: [Input; INPUT_COPIES],
}

impl ClientPacket {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::default();
        w.write(self.ack as u32, 16);
        w.write(self.ack_bits, 32);
        w.write(self.newest_input as u32, 16);
        let mut squad = None;
        for i in &self.inputs {
            w.write(i.pitch as u8 as u32, 8);
            w.write(i.yaw as u8 as u32, 8);
            w.write(i.roll as u8 as u32, 8);
            w.write(i.throttle as u32, 8);
            w.flag(i.fire);
            w.flag(i.boost);
            w.flag(i.flight == Flight::Agile);
            w.flag(i.brake);
            for v in i.aim {
                w.write(v as u8 as u32, 8);
            }
            w.flag(i.warp);
            w.flag(i.side.is_some());
            i.side.into_iter().for_each(|t| w.flag(t == Team::Red));
            w.flag(i.helm);
            w.flag(i.exit.is_some());
            i.exit.into_iter().for_each(|right| w.flag(right));
            if i.helm {
                w.flag(i.stand);
                write_hand(&mut w, i.hand);
                w.flag(i.fold.is_some());
                i.fold.into_iter().for_each(|p| write_place(&mut w, p));
            }
            w.write(i.target as u32, ID_BITS);
            // Orders rarely change from one input to the next.
            w.flag(squad == Some(i.squad));
            if squad != Some(i.squad) {
                write_squad(&mut w, &i.squad);
                squad = Some(i.squad);
            }
        }
        w.finish()
    }
    pub fn decode(bytes: &[u8]) -> Option<ClientPacket> {
        let r = &mut BitReader::new(bytes);
        let (ack, ack_bits, newest_input) = (r.read(16)? as u16, r.read(32)?, r.read(16)? as u16);
        let mut inputs = [Input::default(); INPUT_COPIES];
        let mut squad = None;
        for i in &mut inputs {
            let mut input = Input {
                pitch: r.read(8)? as u8 as i8,
                yaw: r.read(8)? as u8 as i8,
                roll: r.read(8)? as u8 as i8,
                throttle: r.read(8)? as u8,
                fire: r.flag()?,
                boost: r.flag()?,
                flight: if r.flag()? { Flight::Agile } else { Flight::Plane },
                brake: r.flag()?,
                aim: [r.read(8)? as u8 as i8, r.read(8)? as u8 as i8],
                ..Input::default()
            };
            input.warp = r.flag()?;
            input.side = if r.flag()? { Some(if r.flag()? { Team::Red } else { Team::Blue }) } else { None };
            input.helm = r.flag()?;
            input.exit = if r.flag()? { Some(r.flag()?) } else { None };
            if input.helm {
                input.stand = r.flag()?;
                input.hand = read_hand(r)?;
                input.fold = if r.flag()? { Some(read_place(r)?) } else { None };
            }
            input.target = r.read(ID_BITS)? as u16;
            input.squad = if r.flag()? { squad? } else { read_squad(r)? };
            squad = Some(input.squad);
            *i = input;
        }
        Some(ClientPacket { ack, ack_bits, newest_input, inputs })
    }
}

fn write_squad(w: &mut BitWriter, s: &Squad) {
    w.flag(s.armed);
    for t in s.tasks {
        let kind = match t {
            Task::Formation => 0,
            Task::Attack(_) => 1,
            Task::Cover => 2,
            Task::Engage => 3,
        };
        w.write(kind, 2);
        if let Task::Attack(id) = t {
            w.write(id as u32, ID_BITS);
        }
    }
    for id in s.locks {
        w.flag(id != NO_TARGET);
        if id != NO_TARGET {
            w.write(id as u32, ID_BITS);
        }
    }
}

fn read_squad(r: &mut BitReader) -> Option<Squad> {
    let mut s = Squad { armed: r.flag()?, ..Squad::default() };
    for t in &mut s.tasks {
        *t = match r.read(2)? {
            0 => Task::Formation,
            1 => Task::Attack(r.read(ID_BITS)? as u16),
            2 => Task::Cover,
            _ => Task::Engage,
        };
    }
    for id in &mut s.locks {
        if r.flag()? {
            *id = r.read(ID_BITS)? as u16;
        }
    }
    Some(s)
}

/// Inputs received from a player, waiting for the tick that will use them.
#[derive(Default)]
pub struct InputQueue {
    waiting: VecDeque<(u32, Input)>,
    current: Input,
    /// Number of the last input used.
    pub done: u32,
}

impl InputQueue {
    /// Beyond this many, the player's controls would feel late.
    const LONGEST: usize = 8;

    pub fn push(&mut self, number: u32, input: Input) {
        self.waiting.push_back((number, input));
        if self.waiting.len() > Self::LONGEST {
            self.waiting.drain(..Self::LONGEST / 2);
        }
    }

    /// The input for this tick. Repeats the last one if nothing arrived.
    pub fn take(&mut self) -> Input {
        if let Some((number, input)) = self.waiting.pop_front() {
            self.done = number;
            self.current = input;
        }
        self.current
    }
}

/// What a player is told about the battle and their own ship. Their machine
/// needs the ship's exact movement to predict it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Own {
    pub ship: u16,
    /// Last of the player's inputs used in this state.
    pub input_done: u32,
    pub body: Body,
    pub able: Able,
    pub kills: u32,
    pub score: [u32; 2],
    /// The player's wingmen; `NO_TARGET` marks an empty place.
    pub squad: [u16; SQUAD],
    /// At the helm of a frigate: seconds before it can fold space again.
    pub fold_rest: u8,
    /// Not in every packet.
    pub brief: Brief,
}

impl Own {
    pub fn of(world: &World, ship: usize, input_done: u32) -> Own {
        let s = &world.ships[ship];
        Own {
            ship: ship as u16,
            input_done,
            body: s.body,
            able: s.able(),
            kills: s.kills,
            score: world.score,
            squad: world.squad(ship),
            fold_rest: s.fold_ready.saturating_sub(world.tick).div_ceil(TICK_RATE).min(255) as u8,
            brief: world.brief(),
        }
    }

    /// With or without the brief, which hardly changes.
    pub fn write(&self, w: &mut BitWriter, whole: bool) {
        w.write(self.ship as u32, ID_BITS);
        w.write(self.input_done, 32);
        let b = &self.body;
        for v in [b.pos, b.vel, b.spin, vec3(b.rot.x, b.rot.y, b.rot.z), vec3(b.rot.w, self.able.engines, b.charge)] {
            for c in [v.x, v.y, v.z] {
                w.write(c.to_bits(), 32);
            }
        }
        w.flag(b.warp != 0.0);
        if b.warp != 0.0 {
            [b.warp, b.rush.x, b.rush.y, b.rush.z].iter().for_each(|c| w.write(c.to_bits(), 32));
        }
        w.flag(self.able.steers);
        w.flag(self.able.drive);
        for n in [self.kills, self.score[0], self.score[1]] {
            w.write(n.min(0xFFFF), 16);
        }
        for id in self.squad {
            w.write(id as u32, ID_BITS);
        }
        w.write(self.fold_rest as u32, 8);
        w.flag(whole);
        if whole {
            self.brief.write(w);
        }
    }
    /// `brief` is the last one received.
    pub fn read(r: &mut BitReader, brief: Brief) -> Option<Own> {
        let ship = r.read(ID_BITS)? as u16;
        let input_done = r.read(32)?;
        let mut v = [Vec3::ZERO; 5];
        for v in &mut v {
            for c in [&mut v.x, &mut v.y, &mut v.z] {
                *c = f32::from_bits(r.read(32)?);
                if !c.is_finite() {
                    return None;
                }
            }
        }
        let mut rush = [0.0; 4];
        if r.flag()? {
            for c in &mut rush {
                *c = f32::from_bits(r.read(32)?);
                if !c.is_finite() {
                    return None;
                }
            }
        }
        let rot = Quat { x: v[3].x, y: v[3].y, z: v[3].z, w: v[4].x };
        Some(Own {
            ship,
            input_done,
            body: Body { pos: v[0], vel: v[1], rot, spin: v[2], charge: v[4].z, warp: rush[0], rush: vec3(rush[1], rush[2], rush[3]) },
            able: Able { engines: v[4].y, steers: r.flag()?, drive: r.flag()? },
            kills: r.read(16)?,
            score: [r.read(16)?, r.read(16)?],
            squad: {
                let mut squad = [NO_TARGET; SQUAD];
                for id in &mut squad {
                    *id = r.read(ID_BITS)? as u16;
                }
                squad
            },
            fold_rest: r.read(8)? as u8,
            brief: if r.flag()? { Brief::read(r)? } else { brief },
        })
    }
}
