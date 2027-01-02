//! What lights the rooms of big ships, and which lamps cast shadows.
//!
//! Each room has its lamps on a grid under its ceiling, so a point of a room only
//! has to look at the four around it. The lamps closest to the player also have a
//! shadow map, drawn from above; `Keeper` decides which. Positions are in the axes
//! of the ship. See `lighting` in the shaders.

use std::sync::LazyLock;

use battle_core::math::{Quat, Vec3, vec3};
use battle_core::parts::Model;
use bytemuck::{Pod, Zeroable};

use crate::decks::{Deck, Kind, Room, Zone, deck};
use crate::mesh::frigates::floor;
use crate::mesh::rooms::accent;

/// Also in the shaders, like the three below.
pub const SHADOWS: usize = 12;
const ROOMS: usize = 80;
const GLOWS: usize = 16;
const LAMPS: usize = 1024;

/// For the graphics card. Number 0 is no room: the lift or the shuttle on its way.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Lit {
    /// Its corner, and how much its lamps climb along the ship.
    low: [f32; 4],
    /// The other corner, and how high its lamps hang.
    high: [f32; 4],
    /// Where its first lamp is, across and along, and how far apart they are.
    grid: [f32; 4],
    /// Their light, and how many there are: those across, then 32 times those along.
    lamp: [f32; 4],
    /// Light from everywhere, and the number of its first lamp.
    air: [f32; 4],
    /// Light from outside, and where from: 1 ahead, 2 left, 3 right.
    window: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Block {
    at: [f32; 4],
    rot: [f32; 4],
    /// Things that glow: where and how far, then their colour and room.
    glows: [[[f32; 4]; 2]; GLOWS],
    /// How much each shadow map counts.
    weights: [[f32; 4]; SHADOWS / 4],
    /// For each lamp, 1 more than its shadow map, in a byte.
    maps: [[u32; 4]; LAMPS / 16],
    rooms: [Lit; ROOMS],
}

/// The ship whose rooms are drawn.
#[derive(Clone, Copy)]
pub struct Aboard {
    pub model: Model,
    /// From the camera.
    pub at: Vec3,
    pub rot: Quat,
}

#[derive(Clone, Copy)]
pub struct Lamp {
    pub at: Vec3,
    /// See `Lit`.
    pub room: usize,
}

struct Glow {
    at: Vec3,
    far: f32,
    color: [f32; 3],
    room: usize,
}

pub struct Lights {
    rooms: Vec<Lit>,
    lamps: Vec<Lamp>,
    glows: Vec<Glow>,
}

/// The light of the lamps of a room, its strength, and how much of it is everywhere.
fn mood(room: Room) -> ([f32; 3], f32, f32) {
    const COLD: [f32; 3] = [0.72, 0.86, 1.0];
    const WHITE: [f32; 3] = [1.0, 0.95, 0.88];
    const WARM: [f32; 3] = [1.0, 0.72, 0.44];
    const SODIUM: [f32; 3] = [1.0, 0.80, 0.55];
    match room {
        Room::Engines => ([1.0, 0.62, 0.36], 0.55, 0.07),
        Room::Hangar => (SODIUM, 1.3, 0.08),
        Room::Hole => ([0.80, 0.76, 1.0], 0.60, 0.07),
        Room::Energy => ([1.0, 0.86, 0.52], 0.55, 0.07),
        Room::Shields => ([0.60, 0.76, 1.0], 0.70, 0.08),
        Room::Gravity => ([0.90, 0.62, 1.0], 0.60, 0.08),
        Room::Workshop => (WHITE, 1.5, 0.10),
        Room::Ammo => ([1.0, 0.48, 0.36], 0.85, 0.08),
        Room::Radar => ([0.45, 1.0, 0.85], 0.50, 0.07),
        Room::Comms => ([0.50, 0.72, 1.0], 0.60, 0.07),
        Room::Garden => ([1.0, 0.90, 0.68], 1.25, 0.09),
        Room::War => ([1.0, 0.60, 0.42], 0.65, 0.07),
        Room::Gunnery => ([1.0, 0.68, 0.45], 0.90, 0.08),
        Room::Mess => (WARM, 0.80, 0.07),
        Room::Quarters => (WARM, 0.85, 0.09),
        Room::Plaza => ([1.0, 0.80, 0.56], 1.15, 0.08),
        Room::Cargo => (SODIUM, 1.15, 0.08),
        Room::Station => ([0.70, 0.94, 1.0], 0.70, 0.08),
        Room::Observatory => ([0.50, 0.66, 1.0], 0.40, 0.06),
        Room::Door => (COLD, 0.9, 0.16),
        Room::Shaft | Room::Outside => (COLD, 0.0, 0.14),
        _ => (COLD, 1.0, 0.08),
    }
}

/// How high it is, and the light it gives: where, how far, how strong.
fn glow_of(kind: Kind) -> (f32, Option<(f32, f32, f32)>) {
    match kind {
        Kind::Reactor => (3.9, Some((2.3, 9.0, 1.1))),
        // Up to the ceiling.
        Kind::Column => (3.0, Some((3.2, 11.0, 1.5))),
        Kind::Emitter => (4.8, Some((3.1, 9.0, 1.2))),
        Kind::Rings => (4.6, Some((2.5, 8.0, 0.6))),
        Kind::Projector => (2.0, Some((1.5, 5.5, 0.7))),
        Kind::Mast => (4.3, Some((2.4, 5.0, 0.6))),
        Kind::Console => (1.2, Some((1.25, 2.6, 0.45))),
        Kind::Planter => (2.3, Some((2.1, 5.0, 0.55))),
        Kind::Drone => (1.4, Some((0.5, 2.0, 0.3))),
        Kind::Tree => (4.3, Some((0.9, 3.6, 1.0))),
        Kind::Fighter => (4.5, None),
        _ => (2.9, None),
    }
}

pub fn lights(model: Model) -> &'static Lights {
    static ALL: LazyLock<[Lights; 4]> = LazyLock::new(|| Model::ALL.map(Lights::new));
    &ALL[model as usize]
}

/// The number of a room of the deck for the shaders, and that of the bridge.
pub fn number(zone: usize) -> usize {
    zone + 1
}
pub fn bridge_number(d: &Deck) -> usize {
    d.zones.len() + 1
}

/// The room at this place, 0 if none.
pub fn room_at(d: &Deck, p: Vec3) -> usize {
    let holds = |k: &Zone| { let [low, high] = k.heights(p.z); k.holds(p.x, p.z) && (low - 0.6..high).contains(&p.y) };
    d.zones.iter().position(|k| k.walkable() && holds(k)).map_or(0, number)
}

impl Lights {
    fn new(model: Model) -> Lights {
        let d = deck(model);
        let mut all = Lights { rooms: vec![Lit { air: [0.10, 0.11, 0.13, 0.0], ..Default::default() }], lamps: Vec::new(), glows: Vec::new() };
        for (i, k) in d.zones.iter().enumerate() {
            let tall = d.props.iter().filter(|p| room_at(d, p.at) == number(i)).map(|p| glow_of(p.kind).0 * p.size).fold(0.0, f32::max);
            all.add(k, tall);
        }
        // The bridge, in the same axes.
        let f = floor(model);
        let (color, strength) = ([0.62, 0.80, 1.0], 0.48);
        all.room([vec3(-10.0, -1.6, -10.4) + f, vec3(10.0, 7.0, 10.7) + f], 0.0, [vec3(-5.6, 6.5, -7.2) + f, vec3(5.6, 0.0, 7.0)], [3, 2], (color, strength, 0.07), None);
        for p in &d.props {
            let (_, Some((up, far, power))) = glow_of(p.kind) else { continue };
            let room = room_at(d, p.at);
            let color = match p.kind {
                Kind::Planter => [0.80, 0.50, 1.0],
                Kind::Tree => [1.0, 0.80, 0.50],
                _ => accent(d.room_at(p.at.x, p.at.z, p.at.y)),
            };
            all.glows.push(Glow { at: p.at + vec3(0.0, up * p.size, 0.0), far: far * p.size.max(1.0), color: color.map(|c| c * power), room });
        }
        assert!(all.rooms.len() <= ROOMS && all.lamps.len() <= LAMPS);
        all
    }

    fn add(&mut self, k: &Zone, tall: f32) {
        let m = k.middle().z;
        let [low, high] = k.heights(m);
        let (height, mood) = (high - low, mood(k.room));
        // In the halls they hang from the ceiling, just above what stands there.
        let hang = if height < 9.0 { height - 0.14 } else { (tall + 2.0).max(9.0).max(height * 0.3).min(height - 0.6) };
        let (x, z) = ([k.x[0][0].min(k.x[1][0]), k.x[0][1].max(k.x[1][1])], k.z);
        let size = [x[1] - x[0], z[1] - z[0]];
        let apart = if height < 9.0 { hang * 1.6 } else { hang * 1.75 };
        let n = size.map(|s| (s / apart.max(4.4)).round().clamp(1.0, 12.0) as usize);
        let step = [size[0] / n[0] as f32, size[1] / n[1] as f32];
        let slope = (k.y[1][0] - k.y[0][0]) / (z[1] - z[0]);
        let corners = [vec3(x[0], k.y[0][0].min(k.y[1][0]), z[0]), vec3(x[1], k.y[0][1].max(k.y[1][1]), z[1])];
        let window = match k.room {
            Room::Hole => Some(([0.38, 0.44, 0.75], 1.0)),
            Room::Observatory => Some(([0.20, 0.24, 0.48], 1.0)),
            Room::Hangar => Some(([0.10, 0.26, 0.40], if k.middle().x < 0.0 { 2.0 } else { 3.0 })),
            Room::Outside if k.y[0][0] < 40.0 => Some(([0.25, 0.28, 0.45], 1.0)),
            _ => None,
        };
        let first = vec3(x[0] + step[0] * 0.5, k.y[0][0] + hang, z[0] + step[1] * 0.5);
        self.room(corners, slope, [first, vec3(step[0], 0.0, step[1])], n, mood, window);
    }

    fn room(&mut self, [low, high]: [Vec3; 2], slope: f32, [first, step]: [Vec3; 2], n: [usize; 2], (color, strength, air): ([f32; 3], f32, f32), window: Option<([f32; 3], f32)>) {
        let four = |c: [f32; 3], k: f32, w: f32| [c[0] * k, c[1] * k, c[2] * k, w];
        let number = self.rooms.len();
        self.rooms.push(Lit {
            low: [low.x, low.y, low.z, slope],
            high: [high.x, high.y, high.z, first.y],
            grid: [first.x, first.z, step.x, step.z],
            lamp: four(color, strength, if strength > 0.0 { (n[0] + 32 * n[1]) as f32 } else { 0.0 }),
            // What the walls send back has less colour than the lamps.
            air: four(color.map(|c| c * 0.6 + 0.4), air, self.lamps.len() as f32),
            window: window.map_or([0.0; 4], |(c, from)| four(c, 1.0, from)),
        });
        if strength <= 0.0 {
            return;
        }
        for j in 0..n[1] {
            for i in 0..n[0] {
                let z = first.z + step.z * j as f32;
                self.lamps.push(Lamp { at: vec3(first.x + step.x * i as f32, first.y + slope * (z - low.z), z), room: number });
            }
        }
    }

    /// The lamps of a room, and their light.
    pub fn of(&self, room: usize) -> (impl Iterator<Item = Vec3>, [f32; 3]) {
        let [r, g, b, _] = self.rooms[room].lamp;
        (self.lamps.iter().filter(move |l| l.room == room).map(|l| l.at), [r, g, b])
    }
}

#[derive(Clone, Copy)]
struct Map {
    lamp: usize,
    /// It fades in and out.
    weight: f32,
    drawn: bool,
}

/// A shadow map to draw.
pub struct Job {
    pub map: usize,
    pub lamp: Lamp,
    /// With those who move, or only what stands still.
    pub alive: bool,
}

/// Gives the shadow maps to the lamps around the player.
#[derive(Default)]
pub struct Keeper {
    model: Option<Model>,
    maps: [Option<Map>; SHADOWS],
    seconds: f32,
}

/// Maps of lamps this close, in rank, follow what moves.
const ALIVE: usize = 4;

impl Keeper {
    pub fn follow(&mut self, aboard: &Aboard, seconds: f32, shadows: bool) -> (Box<Block>, Vec<Job>) {
        let dt = (seconds - self.seconds).clamp(0.0, 0.1);
        self.seconds = seconds;
        if self.model != Some(aboard.model) {
            (self.model, self.maps) = (Some(aboard.model), [None; SHADOWS]);
        }
        let l = lights(aboard.model);
        let eye = aboard.rot.conjugate().rotate(-aboard.at);
        let inside = |room: usize| { let (a, b) = (l.rooms[room].low, l.rooms[room].high); (0..3).all(|i| { let e = [eye.x, eye.y, eye.z][i]; (a[i]..=b[i]).contains(&e) }) };
        let here: Vec<bool> = (0..l.rooms.len()).map(inside).collect();
        // Those of the room one is in come before those behind its walls.
        let away = |at: Vec3, room: usize| { let d = at - eye; vec3(d.x, d.y * 2.0, d.z).length() * if here[room] { 1.0 } else { 1.8 } };
        let mut order: Vec<(usize, f32)> = l.lamps.iter().enumerate().map(|(i, p)| (i, away(p.at, p.room))).collect();
        order.sort_by(|a, b| a.1.total_cmp(&b.1));
        order.truncate(if shadows { SHADOWS } else { 0 });
        let rank = |lamp: usize| order.iter().position(|o| o.0 == lamp);
        for m in &mut self.maps {
            if let Some(map) = m {
                let wanted = rank(map.lamp).is_some();
                map.weight = (map.weight + if wanted { dt } else { -dt } * 3.0).clamp(0.0, 1.0);
                if !wanted && map.weight <= 0.0 {
                    *m = None;
                }
            }
        }
        for &(lamp, _) in &order {
            if !self.maps.iter().flatten().any(|m| m.lamp == lamp) && let Some(free) = self.maps.iter_mut().find(|m| m.is_none()) {
                *free = Some(Map { lamp, weight: 0.0, drawn: false });
            }
        }
        let mut jobs = Vec::new();
        let (at, r) = (aboard.at, aboard.rot);
        let mut block = Box::new(Block { at: [at.x, at.y, at.z, 0.0], rot: [r.x, r.y, r.z, r.w], ..Zeroable::zeroed() });
        for (i, m) in self.maps.iter_mut().enumerate() {
            let Some(m) = m else { continue };
            let alive = rank(m.lamp).is_some_and(|n| n < ALIVE);
            if alive || !m.drawn {
                jobs.push(Job { map: i, lamp: l.lamps[m.lamp], alive });
                m.drawn = true;
            }
            block.weights[i / 4][i % 4] = m.weight;
            block.maps[m.lamp / 16][m.lamp % 16 / 4] |= (i as u32 + 1) << (m.lamp % 4 * 8);
        }
        block.rooms[..l.rooms.len()].copy_from_slice(&l.rooms);
        // The glows nearest to the player; the farthest of them fade out.
        let mut near: Vec<(f32, &Glow)> = l.glows.iter().map(|g| (away(g.at, g.room) / g.far, g)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let end = near.get(GLOWS).map_or(f32::MAX, |g| g.0);
        for (slot, (d, g)) in block.glows.iter_mut().zip(&near) {
            let k = ((end - d) / (end * 0.3)).clamp(0.0, 1.0);
            *slot = [[g.at.x, g.at.y, g.at.z, g.far], [g.color[0] * k, g.color[1] * k, g.color[2] * k, g.room as f32]];
        }
        (block, jobs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_room_has_lamps_inside_it() {
        for model in Model::ALL {
            let (d, l) = (deck(model), lights(model));
            println!("{model:?}: {} rooms, {} lamps, {} glows", l.rooms.len(), l.lamps.len(), l.glows.len());
            for (i, k) in d.zones.iter().enumerate().filter(|(_, k)| k.walkable()) {
                let mut n = 0;
                for p in l.of(number(i)).0 {
                    let [low, high] = k.heights(p.z);
                    assert!((low + 2.0..high).contains(&p.y), "{model:?} {:?}: {p:?}", k.room);
                    n += 1;
                }
                assert!(n > 0, "{model:?} {:?}", k.room);
            }
            assert!(l.glows.iter().all(|g| g.room > 0));
        }
    }

    #[test]
    fn shadows_follow_the_player_without_jumps() {
        let mut k = Keeper::default();
        let weights = |b: &Block| b.weights.as_flattened().to_vec();
        let mut before: Option<Vec<f32>> = None;
        for step in 0..1200 {
            let eye = vec3(0.0, -4.3, -450.0 + step as f32 * 0.17);
            let aboard = Aboard { model: Model::BlueMother, at: -eye, rot: Quat::IDENTITY };
            let (block, jobs) = k.follow(&aboard, step as f32 / 60.0, true);
            let w = weights(&block);
            assert!(before.is_none_or(|b| b.iter().zip(&w).all(|(a, c)| (a - c).abs() < 0.06)));
            assert!(step < 30 || w.iter().filter(|w| **w > 0.9).count() >= 8, "{step}: {w:?}");
            // At first all of them, then few.
            assert!(jobs.len() <= if step == 0 { SHADOWS } else { ALIVE + 4 }, "{}", jobs.len());
            before = Some(w);
        }
        let aboard = Aboard { model: Model::BlueMother, at: vec3(0.0, 4.3, 250.0), rot: Quat::IDENTITY };
        (0..40).for_each(|i| drop(k.follow(&aboard, 20.0 + i as f32 / 60.0, false)));
        assert!(k.maps.iter().all(|m| m.is_none()));
    }
}
