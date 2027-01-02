//! What is left of destroyed ships.
//!
//! A ship that is destroyed burns for a while, with explosions that run along it
//! from the last hit, then breaks into pieces that stay on the battlefield. All of
//! that follows from how the ship was at that moment, so a wreck is sent once and
//! every machine works out by itself where its pieces are.

use std::sync::LazyLock;

use crate::bits::{BitReader, BitWriter};
use crate::math::{Quat, Rng, Vec3, vec3};
use crate::parts::{Block, Model, hull_blocks};
use crate::sim::{Class, DT, TICK_RATE, Team};
use crate::state::{ID_BITS, NetState};

/// Wrecks kept at the same time; the oldest leave first.
const FRIGATES: u16 = 10;
const FIGHTERS: u16 = 40;
const MOTHERSHIPS: u16 = 3;
/// Those of fighters do not stay longer than this.
const FIGHTER_TICKS: u32 = 60 * TICK_RATE;

/// How long a ship burns before it breaks up.
pub const fn burn_ticks(class: Class) -> u32 {
    match class {
        Class::Fighter => TICK_RATE,
        Class::Frigate => 6 * TICK_RATE,
        Class::Mothership => 14 * TICK_RATE,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wreck {
    /// Counts the wrecks of each class.
    pub serial: u16,
    pub ship: u16,
    pub born: u32,
    /// Where the last hit was, in the ship's axes, in steps of `hit_step`.
    hit: [i8; 3],
    /// It crashed: it breaks up at once.
    pub sudden: bool,
    /// The ship at that moment.
    pub state: NetState,
}

fn hit_step(class: Class) -> f32 {
    if class == Class::Mothership { 8.0 } else { 2.0 }
}

impl Wreck {
    pub fn new(state: NetState, hit: Vec3, sudden: bool, born: u32) -> Wreck {
        let hit = [hit.x, hit.y, hit.z].map(|c| (c / hit_step(state.class)).round() as i8);
        Wreck { serial: 0, ship: 0, born, hit, sudden, state }
    }

    pub fn hit(&self) -> Vec3 {
        vec3(self.hit[0] as f32, self.hit[1] as f32, self.hit[2] as f32) * hit_step(self.state.class)
    }

    /// Seconds between the last hit and the breakup.
    pub fn burns(&self) -> f32 {
        if self.sudden { 0.0 } else { burn_ticks(self.state.class) as f32 * DT }
    }

    /// Is it time to forget it, once the wreck `newest` of its class is known?
    pub fn over(&self, tick: u32, newest: u16) -> bool {
        let (most, old) = match self.state.class {
            Class::Fighter => (FIGHTERS, tick.saturating_sub(self.born) > FIGHTER_TICKS),
            Class::Frigate => (FRIGATES, false),
            Class::Mothership => (MOTHERSHIPS, false),
        };
        old || newest.wrapping_sub(self.serial) >= most
    }

    fn rng(&self, n: usize) -> Rng {
        Rng::new(self.serial as u64 * 64 + n as u64)
    }

    /// Where the ship is while it burns, and which way it leans by then.
    pub fn whole(&self, age: f32) -> (Vec3, Quat) {
        let big = self.state.class.big();
        let slows = if big { 7.0 } else { 2.2 };
        let pos = self.state.position() + self.state.velocity() * coast(age, slows);
        let t = age.clamp(0.0, self.burns());
        let heavy = if self.state.class == Class::Mothership { 0.12 } else { 1.0 };
        let mut rng = self.rng(63);
        let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let turn = if big { vec3(rng.range(-0.4, 0.4), 0.0, side) * (0.011 * heavy * t * t) } else { vec3(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), side * 5.0) * t };
        (pos, self.state.rotation() * Quat::from_scaled_axis(turn))
    }

    /// Where a piece is: a point `p` of the ship's mesh is at `.0 + .1.rotate(p)`.
    fn piece(&self, n: usize, piece: &Piece, age: f32) -> (Vec3, Quat) {
        let (at, rot) = self.whole(age);
        let t = age - self.burns();
        if t <= 0.0 {
            return (at, rot);
        }
        let mut rng = self.rng(n);
        let big = self.state.class.big();
        let (speed, slows, fast, slow) = if self.state.class == Class::Mothership { (rng.range(16.0, 34.0), 11.0, 0.05, 0.008) } else if big { (rng.range(9.0, 19.0), 7.0, 0.22, 0.03) } else { (rng.range(12.0, 26.0), 1.6, 4.0, 0.4) };
        let out = (rot.rotate(piece.middle).normalized_or(Vec3::FORWARD) + rng.in_box(0.45)).normalized_or(Vec3::FORWARD);
        let axis = rng.in_box(1.0).normalized_or(Vec3::FORWARD);
        let turned = rot * Quat::from_scaled_axis(axis * (fast * coast(t, slows) + slow * t));
        let middle = at + rot.rotate(piece.middle) + out * (speed * coast(t, slows));
        (middle - turned.rotate(piece.middle), turned)
    }

    pub fn write(&self, w: &mut BitWriter) {
        w.write(self.serial as u32, 16);
        w.write(self.ship as u32, ID_BITS);
        w.write(self.born, 32);
        self.hit.iter().for_each(|&c| w.write(c as u8 as u32, 8));
        w.flag(self.sudden);
        self.state.write(w, None);
    }
    pub fn read(r: &mut BitReader) -> Option<Wreck> {
        let (serial, ship, born) = (r.read(16)? as u16, r.read(ID_BITS)? as u16, r.read(32)?);
        let hit = [r.read(8)? as u8 as i8, r.read(8)? as u8 as i8, r.read(8)? as u8 as i8];
        Some(Wreck { serial, ship, born, hit, sudden: r.flag()?, state: NetState::read(r, None)? })
    }
}

/// How far something goes in a time at a first speed of 1, if it slows down.
fn coast(t: f32, slows: f32) -> f32 {
    slows * (1.0 - (-t.max(0.0) / slows).exp())
}

/// A piece of a ship that has broken up, in the ship's axes.
pub struct Piece {
    pub middle: Vec3,
    pub radius: f32,
    pub blocks: Vec<Block>,
}

/// Which piece a point of a ship belongs to.
pub fn piece_of(class: Class, team: Team, p: Vec3) -> usize {
    if class == Class::Mothership {
        // Engines, tower, body, both sides of the black hole, then the bow.
        return match p.z {
            z if p.y > 92.0 && z < -110.0 => 1,
            z if z < -470.0 => 0,
            z if z < -100.0 => 2,
            z if z < 100.0 => 3 + usize::from(if team == Team::Blue { p.y < 0.0 } else { p.x > 0.0 }),
            z if z < 400.0 => 5,
            _ => 6,
        };
    }
    match (class, team) {
        // Two wings, the nose, the tail.
        (Class::Fighter, _) if p.x.abs() > 2.4 => usize::from(p.x > 0.0),
        (Class::Fighter, _) => if p.z > 1.0 { 2 } else { 3 },
        // Engines, tower, body, over and under the black hole, then the bow.
        (_, Team::Blue) => match p.z {
            z if p.y > 19.0 && z < -62.0 => 1,
            z if z < -104.0 => 0,
            z if z < -37.0 => 2,
            z if z < 37.0 => if p.y >= 0.0 { 3 } else { 4 },
            z if z < 98.0 => 5,
            _ => 6,
        },
        // Engines, tower, body, then each prong in two.
        (_, Team::Red) => match p.z {
            z if p.y > 19.0 && z < -90.0 => 1,
            z if z < -131.0 => 0,
            z if z < -42.0 => 2,
            z => 3 + usize::from(z > 40.0) + if p.x > 0.0 { 2 } else { 0 },
        },
    }
}

pub fn pieces(class: Class, team: Team) -> &'static [Piece] {
    static ALL: LazyLock<[Vec<Piece>; 5]> = LazyLock::new(|| {
        let fighter = vec![
            Block { low: vec3(-6.6, -1.0, -5.0), high: vec3(-2.4, 0.2, 1.5) },
            Block { low: vec3(2.4, -1.0, -5.0), high: vec3(6.6, 0.2, 1.5) },
            Block { low: vec3(-1.0, -1.0, 1.0), high: vec3(1.0, 1.0, 8.0) },
            Block { low: vec3(-2.4, -0.8, -6.0), high: vec3(2.4, 1.4, 1.0) },
        ];
        [
            break_up(Class::Frigate, Team::Blue, hull_blocks(Model::Slim), [&[], &[0.0, 19.0], &[-104.0, -62.0, -37.0, 37.0, 98.0]]),
            break_up(Class::Frigate, Team::Red, hull_blocks(Model::Fork), [&[0.0], &[19.0], &[-131.0, -90.0, -42.0, 40.0]]),
            break_up(Class::Mothership, Team::Blue, hull_blocks(Model::BlueMother), [&[], &[0.0, 92.0], &[-470.0, -110.0, -100.0, 100.0, 400.0]]),
            break_up(Class::Mothership, Team::Red, hull_blocks(Model::RedMother), [&[0.0], &[92.0], &[-470.0, -110.0, -100.0, 100.0, 400.0]]),
            break_up(Class::Fighter, Team::Blue, &fighter, [&[]; 3]),
        ]
    });
    &ALL[if class == Class::Fighter { 4 } else { Model::of(class, team) as usize }]
}

/// Cuts the hull at these places along each axis, then sorts the bits by piece.
fn break_up(class: Class, team: Team, hull: &[Block], cuts: [&[f32]; 3]) -> Vec<Piece> {
    let mut sorted: Vec<Vec<Block>> = Vec::new();
    let spans = |low: f32, high: f32, cuts: &[f32]| -> Vec<(f32, f32)> {
        let ends: Vec<f32> = [low].into_iter().chain(cuts.iter().copied().filter(|c| *c > low && *c < high)).chain([high]).collect();
        ends.windows(2).map(|w| (w[0], w[1])).collect()
    };
    for b in hull {
        for &x in &spans(b.low.x, b.high.x, cuts[0]) {
            for &y in &spans(b.low.y, b.high.y, cuts[1]) {
                for &z in &spans(b.low.z, b.high.z, cuts[2]) {
                    let bit = Block { low: vec3(x.0, y.0, z.0), high: vec3(x.1, y.1, z.1) };
                    let n = piece_of(class, team, (bit.low + bit.high) * 0.5);
                    if sorted.len() <= n {
                        sorted.resize_with(n + 1, Vec::new);
                    }
                    sorted[n].push(bit);
                }
            }
        }
    }
    let piece = |blocks: Vec<Block>| {
        let low = blocks.iter().map(|b| b.low).reduce(|a, b| vec3(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z))).unwrap_or(Vec3::ZERO);
        let high = blocks.iter().map(|b| b.high).reduce(|a, b| vec3(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z))).unwrap_or(Vec3::ZERO);
        Piece { middle: (low + high) * 0.5, radius: (high - low).length() * 0.5, blocks }
    };
    sorted.into_iter().map(piece).collect()
}

/// A piece where it is now.
pub struct Chunk {
    /// Its wreck, in the list it was made from, and its number in that wreck.
    pub wreck: usize,
    pub number: usize,
    /// See `Wreck::piece`.
    pub at: Vec3,
    pub rot: Quat,
    pub middle: Vec3,
    pub class: Class,
    pub piece: &'static Piece,
}

/// Every piece of these wrecks, `tick` ticks into the battle.
pub fn chunks(wrecks: &[Wreck], tick: f32, out: &mut Vec<Chunk>) {
    out.clear();
    for (wreck, w) in wrecks.iter().enumerate() {
        let age = (tick - w.born as f32) * DT;
        for (number, piece) in pieces(w.state.class, w.state.team).iter().enumerate() {
            let (at, rot) = w.piece(number, piece, age);
            out.push(Chunk { wreck, number, at, rot, middle: at + rot.rotate(piece.middle), class: w.state.class, piece });
        }
    }
}

impl Chunk {
    /// How far along this segment something is stopped, from 0 to 1. Those of
    /// fighters are too small for that.
    pub fn stops(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let reach = self.piece.radius + (to - from).length();
        let gap = self.middle - from;
        if self.class == Class::Fighter || gap.dot(gap) > reach * reach {
            return None;
        }
        let back = self.rot.conjugate();
        let (from, to) = (back.rotate(from - self.at), back.rotate(to - self.at));
        self.piece.blocks.iter().filter_map(|b| b.enter(from, to)).min_by(f32::total_cmp)
    }

    /// If a ball touches this piece: how deep, and the way out.
    pub fn touches(&self, ball: Vec3, radius: f32) -> Option<(f32, Vec3)> {
        let (reach, gap) = (self.piece.radius + radius, self.middle - ball);
        if gap.dot(gap) > reach * reach {
            return None;
        }
        let p = self.rot.conjugate().rotate(ball - self.at);
        let deepest = self.piece.blocks.iter().filter_map(|b| {
            let near = vec3(p.x.clamp(b.low.x, b.high.x), p.y.clamp(b.low.y, b.high.y), p.z.clamp(b.low.z, b.high.z));
            let off = p - near;
            let dist = off.length();
            (dist < radius).then(|| (radius - dist, if dist > 0.01 { off } else { p - self.piece.middle }))
        });
        let (deep, out) = deepest.max_by(|a, b| a.0.total_cmp(&b.0))?;
        Some((deep, self.rot.rotate(out.normalized_or(vec3(0.0, 1.0, 0.0)))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::{PARTS, parts};
    use crate::sim::{Body, NO_TARGET};
    use crate::state::Pilot;

    fn wreck(class: Class, team: Team) -> Wreck {
        let body = Body { pos: vec3(100.0, 50.0, -30.0), vel: vec3(0.0, 0.0, 40.0), ..Body::default() };
        let state = NetState::new(&body, 0, [0; PARTS], 1, 0, NO_TARGET, class, team, Pilot::Computer);
        Wreck::new(state, vec3(0.0, 10.0, 90.0), false, 1000)
    }

    #[test]
    fn a_ship_breaks_into_pieces_that_spread_then_nearly_stop() {
        for (class, team) in [(Class::Frigate, Team::Blue), (Class::Frigate, Team::Red), (Class::Mothership, Team::Blue), (Class::Mothership, Team::Red), (Class::Fighter, Team::Red)] {
            let w = [wreck(class, team)];
            let mut now = Vec::new();
            let mut spread = |age: f32| {
                chunks(&w, 1000.0 + age * TICK_RATE as f32, &mut now);
                let near = |a: &Chunk| now.iter().filter(|b| b.number != a.number).map(|b| (a.middle - b.middle).length()).fold(f32::MAX, f32::min);
                (now.iter().map(near).sum::<f32>() / now.len() as f32, now[0].middle)
            };
            let end = w[0].burns();
            let (start, _) = spread(0.0);
            assert!((spread(end * 0.9).0 - start).abs() < 0.1, "still whole");
            let (after, _) = spread(end + 20.0);
            let (a, b) = (spread(end + 60.0).1, spread(end + 61.0).1);
            println!("{class:?} {team:?}: {} pieces, {start:.0} m apart, then {after:.0} m", pieces(class, team).len());
            let least = if class == Class::Mothership { 1.2 } else { 1.5 };
            assert!(after > start * least && (b - a).length() < 0.5);
        }
    }

    #[test]
    fn every_part_belongs_to_a_piece_that_can_be_hit() {
        for team in [Team::Blue, Team::Red] {
            let all = pieces(Class::Frigate, team);
            assert_eq!(all.len(), 7);
            assert!(all.iter().all(|p| !p.blocks.is_empty() && p.radius > 15.0));
            for p in parts(Class::Frigate, team) {
                let n = piece_of(Class::Frigate, team, p.pos);
                assert!((p.pos - all[n].middle).length() < all[n].radius + 16.0, "{team:?} {:?} {n}", p.kind);
            }
            let w = [wreck(Class::Frigate, team)];
            let mut now = Vec::new();
            chunks(&w, 1000.0 + 30.0 * TICK_RATE as f32, &mut now);
            for c in &now {
                let inside = c.at + c.rot.rotate((c.piece.blocks[0].low + c.piece.blocks[0].high) * 0.5);
                let out = vec3(c.piece.radius * 2.0, 0.0, 0.0);
                assert!(c.stops(inside - out, inside + out).is_some_and(|t| t > 0.0 && t < 0.5));
                assert!(c.touches(inside, 5.0).is_some() && c.touches(inside + out * 1.2, 5.0).is_none());
            }
        }
    }

    #[test]
    fn a_wreck_survives_packing() {
        for class in [Class::Fighter, Class::Frigate] {
            let w = Wreck { serial: 513, ship: 77, ..wreck(class, Team::Red) };
            let mut bits = BitWriter::default();
            w.write(&mut bits);
            let bytes = bits.finish();
            assert_eq!(Wreck::read(&mut BitReader::new(&bytes)), Some(w));
            println!("{class:?}: {} bytes", bytes.len());
        }
    }
}
