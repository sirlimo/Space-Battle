//! What the rooms of a frigate look like, see `decks` for where they are.

use super::*;
use crate::lamps::{self, lights, number};
use crate::decks::{DOOR_HIGH, Deck, Kind, Prop, Room, SHAFT, Zone, deck};

/// The rooms of each `Model`, then what moves in them: one of the two
/// leaves of a door, the cabin of the lift, a ring that turns.
pub const MESHES: usize = 11;
pub const LEAF: usize = 4;
pub const CABIN: usize = 5;
pub const RING: usize = 6;
/// Of each `Model`.
pub const VEIL: usize = 7;

pub fn meshes() -> [Vec<Vertex>; MESHES] {
    let [a, b, c, d] = Model::ALL.map(|m| rooms(deck(m)));
    let [e, f, g, h] = Model::ALL.map(veil);
    [a, b, c, d, leaf(), cabin(), turning(), e, f, g, h]
}

const Z: Vec3 = vec3(0.0, 0.0, 1.0);
const FLOOR: [f32; 3] = [0.13, 0.14, 0.17];
const TRIM: [f32; 3] = [0.20, 0.22, 0.26];
const STEEL: [f32; 3] = [0.34, 0.36, 0.40];
const BLACK: [f32; 3] = [0.05, 0.05, 0.06];
const LAMP: [f32; 3] = [0.75, 0.88, 1.0];
const FIELD: [f32; 3] = [0.25, 0.75, 1.0];

/// The colour of what works in a room, and of its signs.
pub fn accent(room: Room) -> [f32; 3] {
    match room {
        Room::Engines => [1.0, 0.45, 0.15],
        Room::Hangar => [1.0, 0.75, 0.25],
        Room::Hole => [0.65, 0.40, 1.0],
        Room::Energy => [1.0, 0.85, 0.25],
        Room::Shields => [0.25, 0.55, 1.0],
        Room::Gravity => [0.95, 0.40, 0.95],
        Room::Workshop => [0.45, 1.0, 0.35],
        Room::Ammo => [1.0, 0.30, 0.25],
        Room::Radar => [0.20, 1.0, 0.75],
        Room::Garden => [0.45, 1.0, 0.45],
        Room::War | Room::Gunnery => [1.0, 0.45, 0.25],
        Room::Mess | Room::Quarters | Room::Plaza => [1.0, 0.84, 0.62],
        Room::Cargo => [1.0, 0.75, 0.25],
        Room::Station => [0.35, 0.95, 1.0],
        Room::Observatory => [0.35, 0.55, 1.0],
        _ => LAMP,
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.06
}

/// Low and high end of an opening, among `floor` and `ceiling`.
fn opening(a: [f32; 2], b: [f32; 2], lift: bool) -> [f32; 2] {
    let low = a[0].max(b[0]);
    let high = a[1].min(b[1]);
    [low, if lift { high.min(low + DOOR_HIGH - 0.2) } else { high }]
}

/// Are these two zones open to each other there? The lift only opens ahead.
fn open(a: &Zone, b: &Zone, across: bool) -> bool {
    let shaft = |a: &Zone, b: &Zone| a.room != Room::Shaft || !across && b.z[0] > a.z[0];
    shaft(a, b) && shaft(b, a)
}

fn cuts(ends: [f32; 2], others: impl Iterator<Item = [f32; 2]>) -> Vec<f32> {
    let mut all = ends.to_vec();
    all.extend(others.flatten().filter(|v| *v > ends[0] + 0.01 && *v < ends[1] - 0.01));
    all.sort_by(f32::total_cmp);
    all.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    all
}

fn walls(b: &mut Builder, d: &Deck, k: &Zone) {
    let tint = accent(k.room);
    let wall = mix([0.19, 0.205, 0.235], tint, if tint == LAMP { 0.0 } else { 0.07 });
    let others = || d.zones.iter().filter(|o| !std::ptr::eq(*o, k));
    // Sides.
    for side in [0, 1] {
        let s = if side == 0 { -1.0 } else { 1.0 };
        let there = |o: &Zone, z: f32| (o.z[0]..=o.z[1]).contains(&z) && near(k.sides(z)[side], o.sides(z)[1 - side]) && open(k, o, true);
        let beside: Vec<&Zone> = others().filter(|o| o.z[0] < k.z[1] && o.z[1] > k.z[0]).collect();
        for w in cuts(k.z, beside.iter().map(|o| o.z)).windows(2) {
            let mut face = |low: [f32; 2], high: [f32; 2], color, paint| {
                let p = |i: usize, y: f32| vec3(k.sides(w[i])[side], y, w[i]);
                if high[0] - low[0] > 0.01 || high[1] - low[1] > 0.01 {
                    let behind = p(0, low[0]) + vec3(s * 5.0, 0.0, 0.0);
                    b.quad([p(0, low[0]), p(1, low[1]), p(1, high[1]), p(0, high[0])], behind, color, paint);
                }
            };
            let h = [k.heights(w[0]), k.heights(w[1])];
            let mid = (w[0] + w[1]) * 0.5;
            match beside.iter().find(|o| there(o, mid)) {
                None => face([h[0][0], h[1][0]], [h[0][1], h[1][1]], wall, Paint::Plain),
                Some(o) => {
                    let gap = [0, 1].map(|i| opening(h[i], o.heights(w[i]), false));
                    face([h[0][0], h[1][0]], [gap[0][0], gap[1][0]], wall, Paint::Plain);
                    face([gap[0][1], gap[1][1]], [h[0][1], h[1][1]], wall, Paint::Plain);
                    if k.room == Room::Hangar && o.room == Room::Outside {
                        face([gap[0][0], gap[1][0]], [gap[0][1], gap[1][1]], FIELD, Paint::Field);
                    }
                }
            }
        }
        // A line of the team's colour along the wall of corridors, and lamps.
        if k.room != Room::Door && k.walkable() {
            for w in cuts(k.z, beside.iter().map(|o| o.z)).windows(2) {
                if beside.iter().any(|o| there(o, (w[0] + w[1]) * 0.5)) {
                    continue;
                }
                let band = |b: &mut Builder, low: f32, high: f32, color, paint| {
                    let p = |i: usize, up: f32| vec3(k.sides(w[i])[side] - s * 0.02, k.heights(w[i])[0] + up, w[i]);
                    b.quad([p(0, low), p(1, low), p(1, high), p(0, high)], p(0, low) + vec3(s, 0.0, 0.0), color, paint);
                };
                // Painted below it, in the colour of the room.
                band(b, 0.09, 1.12, mix([0.10, 0.11, 0.13], tint, if tint == LAMP { 0.05 } else { 0.26 }), Paint::Plain);
                band(b, 1.12, 1.24, HULL, Paint::Team);
                band(b, 0.04, 0.09, tint.map(|c| c * 0.55), Paint::Light);
            }
        }
    }
    // Ends.
    for end in [0, 1] {
        let z = k.z[end];
        let s = if end == 0 { -1.0 } else { 1.0 };
        let next: Vec<&Zone> = others().filter(|o| near(o.z[1 - end], z) && open(k, o, false)).collect();
        let [low, high] = k.heights(z);
        for w in cuts(k.sides(z), next.iter().map(|o| o.sides(z))).windows(2) {
            let mid = (w[0] + w[1]) * 0.5;
            let mut face = |low: f32, high: f32| {
                if high - low > 0.01 {
                    b.quad([vec3(w[0], low, z), vec3(w[1], low, z), vec3(w[1], high, z), vec3(w[0], high, z)], vec3(mid, low, z + s * 5.0), wall, Paint::Plain);
                }
            };
            let sides = |o: &Zone| { let [a, c] = o.sides(z); (a..=c).contains(&mid) && o.heights(z)[0] < high && o.heights(z)[1] > low };
            match next.iter().find(|o| sides(o)) {
                None => face(low, high),
                Some(o) => {
                    let gap = opening([low, high], o.heights(z), k.room == Room::Shaft || o.room == Room::Shaft);
                    face(low, gap[0]);
                    face(gap[1], high);
                }
            }
        }
    }
    // Floor and ceiling.
    let flat = |b: &mut Builder, up: usize, off: f32, [a, c]: [f32; 2], z: [f32; 2], color, paint| {
        let p = |i: usize, t: f32| {
            let [l, r] = k.sides(z[i]);
            vec3(l + (r - l) * t, k.heights(z[i])[up] + off, z[i])
        };
        let behind = p(0, a) + vec3(0.0, if up == 0 { -5.0 } else { 5.0 }, 0.0);
        b.quad([p(0, a), p(1, a), p(1, c), p(0, c)], behind, color, paint);
    };
    if k.glass {
        // Only what holds the glass.
        let mut z = k.z[0];
        while z <= k.z[1] {
            flat(b, 0, 0.0, [0.0, 1.0], [z - 0.05, z + 0.05], TRIM, Paint::Plain);
            z += 2.0;
        }
        for t in [[0.0, 0.05], [0.95, 1.0]] {
            flat(b, 0, 0.0, t, k.z, TRIM, Paint::Plain);
        }
    } else {
        flat(b, 0, 0.0, [0.0, 1.0], k.z, mix(FLOOR, tint, if tint == LAMP { 0.0 } else { 0.07 }), Paint::Plain);
    }
    flat(b, 1, 0.0, [0.0, 1.0], k.z, wall.map(|c| c * 0.6), Paint::Plain);
    // Steps where the floor climbs.
    let [low, high] = [k.y[0][0], k.y[1][0]];
    if (high - low).abs() > 10.0 {
        let n = ((high - low).abs() / 0.5) as usize;
        for i in 0..n {
            let z = k.z[0] + (k.z[1] - k.z[0]) * (i as f32 + 0.5) / n as f32;
            flat(b, 0, 0.015, [0.05, 0.95], [z - 0.06, z + 0.06], LAMP.map(|c| c * 0.25), Paint::Light);
        }
    }
}

/// What its light comes from, see `lamps`.
fn lamps(b: &mut Builder, d: &Deck, k: &Zone, n: usize) {
    if matches!(k.room, Room::Door | Room::Shaft | Room::Outside) {
        return;
    }
    let (places, light) = lights(d.model).of(number(n));
    let most = light.into_iter().fold(0.01, f32::max);
    let color = light.map(|c| c / most * 1.5);
    for p in places {
        let [low, high] = k.heights(p.z);
        let drop = high - p.y;
        if drop < 0.5 {
            // Let into the ceiling.
            b.block(vec3(p.x, high - 0.03, p.z), vec3(0.24, 0.03, 0.86), TRIM, Paint::Plain);
            b.block(vec3(p.x, high - 0.05, p.z), vec3(0.16, 0.03, 0.76), color, Paint::Light);
            continue;
        }
        let r = (p.y - low) * 0.07;
        b.block(vec3(p.x, p.y + r * 0.5 + drop * 0.5, p.z), vec3(0.05, drop * 0.5 - r * 0.5, 0.05), BLACK, Paint::Plain);
        b.loft(&[round(p + vec3(0.0, 0.05, 0.0), r, 14), round(p + vec3(0.0, r * 0.35, 0.0), r * 0.8, 14), round(p + vec3(0.0, r * 0.7, 0.0), r * 0.2, 14)], TRIM, Paint::Plain);
        b.loft(&[round(p, r * 0.86, 14), round(p + vec3(0.0, 0.06, 0.0), r * 0.9, 14)], color, Paint::Light);
    }
}

/// Where the corners of each room are in a list of `rooms`, by its number.
pub fn ranges(all: &[Vertex]) -> Vec<std::ops::Range<u32>> {
    let room = |v: &Vertex| v.kind as u32 >> 10;
    let count = all.iter().map(room).max().unwrap_or(0) + 1;
    (0..count).map(|n| all.partition_point(|v| room(v) < n) as u32..all.partition_point(|v| room(v) <= n) as u32).collect()
}

fn frame(b: &mut Builder, k: &Zone) {
    // Around a doorway: a lintel and posts on both sides of it.
    let m = k.middle();
    let along_x = k.x[0][1] - k.x[0][0] < 1.5;
    let (high, color) = (DOOR_HIGH, TRIM);
    for s in [-1.0f32, 1.0] {
        if along_x {
            let x = m.x + s * (k.x[0][1] - k.x[0][0]) * 0.5;
            for t in [-1.0, 1.0] {
                b.block(vec3(x + s * 0.06, m.y + high * 0.5, m.z + t * 1.32), vec3(0.08, high * 0.5, 0.14), color, Paint::Plain);
            }
            b.block(vec3(x + s * 0.06, m.y + high + 0.1, m.z), vec3(0.08, 0.12, 1.46), color, Paint::Plain);
            b.block(vec3(x + s * 0.15, m.y + high + 0.1, m.z), vec3(0.01, 0.03, 0.9), LAMP, Paint::Light);
        } else {
            let z = k.z[usize::from(s > 0.0)];
            let [l, r] = k.sides(z);
            for x in [l - 0.12, r + 0.12] {
                b.block(vec3(x, m.y + high * 0.5, z + s * 0.06), vec3(0.14, high * 0.5, 0.08), color, Paint::Plain);
            }
            b.block(vec3((l + r) * 0.5, m.y + high + 0.1, z + s * 0.06), vec3((r - l) * 0.5 + 0.26, 0.12, 0.08), color, Paint::Plain);
            b.block(vec3((l + r) * 0.5, m.y + high + 0.1, z + s * 0.15), vec3((r - l) * 0.38, 0.03, 0.01), LAMP, Paint::Light);
        }
    }
}

fn round(c: Vec3, r: f32, n: usize) -> Vec<Vec3> {
    ring(0.0, 0.0, r, r, 0.0, n).into_iter().map(|p| c + vec3(p.x, 0.0, p.y)).collect()
}

/// Around the origin, for someone who faces the bow.
fn furniture(b: &mut Builder, kind: Kind, room: Room, n: usize) {
    let tint = accent(room);
    let up = |y: f32| vec3(0.0, y, 0.0);
    let tower = |b: &mut Builder, sizes: &[(f32, f32)], color, paint| b.loft(&sizes.iter().map(|&(y, r)| round(up(y), r, 16)).collect::<Vec<_>>(), color, paint);
    match kind {
        Kind::Console => {
            let other = [LAMP, [0.25, 1.0, 0.55], [0.2, 0.75, 1.0]][n % 3];
            bridge::console(b, 0.0, 0.0, 0.0, 0.98, [tint, other, tint]);
        }
        Kind::Reactor => {
            let tube = |b: &mut Builder, z: [f32; 2], r: f32, color, paint| b.loft(&z.map(|z| ring(0.0, 2.3, r, r, z, 16)), color, paint);
            tube(b, [-6.8, 6.8], 1.35, STEEL.map(|c| c * 0.6), Paint::Plain);
            for i in 0..5 {
                let z = -5.6 + i as f32 * 2.8;
                tube(b, [z - 0.45, z + 0.45], 1.62, TRIM, Paint::Plain);
                b.block(vec3(0.0, 0.45, z), vec3(1.2, 0.45, 0.3), TRIM, Paint::Plain);
                if i < 4 {
                    tube(b, [z + 0.95, z + 1.85], 1.42, tint.map(|c| c * 1.4), Paint::Light);
                }
            }
            tube(b, [6.8, 7.0], 0.8, tint, Paint::Light);
            for x in [-1.0, 1.0] {
                b.loft(&[ring(x * 1.75, 3.6, 0.16, 0.16, -6.9, 6), ring(x * 1.75, 3.6, 0.16, 0.16, 6.9, 6)], BLACK, Paint::Plain);
            }
        }
        Kind::Column => {
            tower(b, &[(0.0, 1.85), (0.5, 1.8), (0.9, 1.3)], TRIM, Paint::Plain);
            tower(b, &[(0.9, 0.8), (6.0, 0.8)], tint.map(|c| c * 1.5), Paint::Light);
            for i in 0..5 {
                let y = 1.5 + i as f32 * 1.0;
                tower(b, &[(y, 1.05), (y + 0.3, 1.05)], STEEL, Paint::Plain);
            }
            tower(b, &[(6.0, 1.3), (6.4, 1.8), (13.0, 1.8)], TRIM, Paint::Plain);
            for i in 0..4 {
                let a = i as f32 * std::f32::consts::FRAC_PI_2 + 0.785;
                b.block(vec3(a.cos() * 1.5, 3.4, a.sin() * 1.5), vec3(0.09, 3.2, 0.09), BLACK, Paint::Plain);
            }
        }
        Kind::Emitter => {
            tower(b, &[(0.0, 1.95), (0.6, 1.7), (1.1, 0.9), (1.6, 0.7)], TRIM, Paint::Plain);
            let ball: Vec<_> = (0..=8).map(|i| { let a = (i as f32 / 8.0 - 0.5) * 3.1; round(up(3.1 + a.sin() * 1.45), a.cos() * 1.45, 14) }).collect();
            b.loft(&ball, tint.map(|c| c * 0.9), Paint::Field);
            tower(b, &[(2.7, 0.35), (3.1, 0.55), (3.5, 0.35)], tint.map(|c| c * 1.6), Paint::Light);
            for y in [1.6, 4.5] {
                frigates::hoop(b, up(y), up(1.0), [0.75, 1.0, 0.12], STEEL, Paint::Plain, 20);
            }
            b.both_sides(|b, s| b.block(vec3(s * 1.75, 2.6, 0.0), vec3(0.12, 2.4, 0.3), STEEL, Paint::Plain));
        }
        Kind::Rings => {
            tower(b, &[(0.0, 1.95), (0.35, 1.9), (0.6, 1.2)], TRIM, Paint::Plain);
            tower(b, &[(0.6, 1.0), (0.65, 1.0)], tint, Paint::Light);
            tower(b, &[(2.35, 0.2), (2.55, 0.42), (2.75, 0.2)], tint.map(|c| c * 0.5), Paint::Light);
        }
        Kind::Bench => {
            b.block(up(0.88), vec3(1.5, 0.05, 0.45), STEEL, Paint::Plain);
            b.both_sides(|b, s| b.block(vec3(s * 1.35, 0.42, 0.0), vec3(0.06, 0.42, 0.4), TRIM, Paint::Plain));
            b.block(vec3(-0.7, 1.05, 0.05), vec3(0.32, 0.12, 0.22), BLACK, Paint::Plain);
            b.block(vec3(0.2, 0.99, -0.1), vec3(0.22, 0.06, 0.14), TRIM, Paint::Plain);
            b.block(vec3(0.85, 1.25, 0.25), vec3(0.42, 0.28, 0.02), tint, Paint::Screen);
            b.block(vec3(-0.7, 1.19, 0.05), vec3(0.1, 0.02, 0.1), tint, Paint::Light);
        }
        Kind::Drone => {
            tower(b, &[(0.0, 0.7), (0.12, 0.7)], TRIM, Paint::Plain);
            tower(b, &[(0.12, 0.55), (0.14, 0.55)], tint.map(|c| c * 0.6), Paint::Light);
            tower(b, &[(0.75, 0.2), (0.9, 0.5), (1.1, 0.5), (1.3, 0.2)], STEEL, Paint::Plain);
            b.block(vec3(0.0, 1.0, -0.5), vec3(0.16, 0.07, 0.03), tint, Paint::Light);
            for (x, z) in [(-0.6, -0.4), (0.6, -0.4), (-0.6, 0.4), (0.6, 0.4)] {
                b.block(vec3(x, 1.02, z), vec3(0.2, 0.05, 0.06), HULL, Paint::Team);
                b.block(vec3(x * 1.2, 0.6, z * 1.1), vec3(0.03, 0.46, 0.03), BLACK, Paint::Plain);
            }
        }
        Kind::Shells => {
            for z in [-2.8, 0.0, 2.8] {
                b.both_sides(|b, s| b.block(vec3(s * 0.92, 1.3, z), vec3(0.05, 1.3, 0.08), TRIM, Paint::Plain));
            }
            for row in 0..3 {
                let y = 0.35 + row as f32 * 0.85;
                b.block(up(y - 0.28), vec3(0.95, 0.04, 2.9), TRIM, Paint::Plain);
                for x in [-0.45, 0.45] {
                    for z in [-1.45, 1.45] {
                        let shell = |r: f32, dz: f32| ring(x, y + 0.05, r, r, z + dz, 10);
                        b.loft(&[shell(0.27, -1.1), shell(0.27, 0.6), shell(0.2, 0.95), shell(0.03, 1.25)], STEEL, Paint::Plain);
                        b.loft(&[shell(0.28, 0.1), shell(0.28, 0.25)], tint, Paint::Light);
                    }
                }
            }
        }
        Kind::Projector => {
            tower(b, &[(0.0, 1.25), (0.15, 1.1), (0.7, 0.9), (0.85, 1.25)], TRIM, Paint::Plain);
            tower(b, &[(0.86, 1.15), (0.87, 1.15)], tint.map(|c| c * 0.35), Paint::Light);
            tower(b, &[(0.88, 1.02), (0.89, 1.02)], FLOOR, Paint::Plain);
            // What it shows: circles around a point.
            for (y, r) in [(1.35, 0.95), (1.55, 0.7), (1.75, 0.42)] {
                frigates::hoop(b, up(y), up(1.0), [r - 0.012, r, 0.006], tint, Paint::Light, 28);
            }
            b.block(up(1.55), vec3(0.05, 0.05, 0.05), LAMP, Paint::Light);
        }
        Kind::Mast => {
            tower(b, &[(0.0, 0.75), (0.5, 0.7), (0.8, 0.3)], TRIM, Paint::Plain);
            tower(b, &[(0.8, 0.10), (4.2, 0.10)], STEEL, Paint::Plain);
            for i in 0..4 {
                let y = 1.3 + i as f32 * 0.7;
                frigates::hoop(b, up(y), up(1.0), [0.34, 0.42, 0.05], tint, if i % 2 == 0 { Paint::Light } else { Paint::Plain }, 14);
                b.block(up(y), vec3(0.4, 0.02, 0.02), STEEL, Paint::Plain);
            }
        }
        Kind::Crates => {
            for (x, y, z, s) in [(-0.7, 0.6, 0.4, 0.6), (0.65, 0.6, 0.5, 0.6), (0.0, 0.5, -0.7, 0.5), (-0.1, 1.65, 0.45, 0.45)] {
                b.block(vec3(x, y, z), vec3(s, s, s), mix(STEEL, tint, 0.15), Paint::Plain);
                b.block(vec3(x, y, z), vec3(s + 0.012, s * 0.12, s + 0.012), HULL, Paint::Team);
            }
        }
        Kind::Tree => {
            tower(b, &[(0.0, 1.6), (0.45, 1.6), (0.5, 1.5)], TRIM, Paint::Plain);
            tower(b, &[(0.46, 1.66), (0.52, 1.66)], tint.map(|c| c * 0.8), Paint::Light);
            tower(b, &[(0.4, 1.4), (0.56, 1.3)], [0.06, 0.05, 0.04], Paint::Plain);
            tower(b, &[(0.5, 0.17), (2.0, 0.11), (3.2, 0.07)], [0.13, 0.08, 0.05], Paint::Plain);
            let mut rng = Rng::new(n as u64 * 31 + 5);
            for i in 0..9 {
                let (a, far) = (i as f32 * 2.4, if i < 6 { 0.85 } else { 0.25 });
                let c = vec3(a.cos() * far, rng.range(2.1, 3.0) + if i < 6 { 0.0 } else { 0.7 }, a.sin() * far);
                let r = rng.range(0.55, 0.85);
                let green = [0.07, 0.24, 0.08].map(|v| v * rng.range(0.7, 1.5));
                let ball: Vec<_> = (0..=5).map(|k| { let t = (k as f32 / 5.0 - 0.5) * 3.0; round(c + up(t.sin() * r * 0.8), (t.cos() * r).max(0.03), 7) }).collect();
                b.loft(&ball, green, Paint::Plain);
            }
        }
        Kind::Seat => {
            b.block(up(0.44), vec3(1.45, 0.05, 0.38), STEEL, Paint::Plain);
            b.block(vec3(0.0, 0.75, -0.36), vec3(1.45, 0.24, 0.04), STEEL, Paint::Plain);
            b.both_sides(|b, s| b.block(vec3(s * 1.1, 0.2, 0.0), vec3(0.06, 0.2, 0.34), TRIM, Paint::Plain));
            b.block(up(0.37), vec3(1.3, 0.015, 0.3), tint.map(|c| c * 0.7), Paint::Light);
        }
        Kind::Table => {
            b.block(up(0.76), vec3(1.8, 0.04, 0.42), PALE, Paint::Plain);
            b.block(up(0.38), vec3(1.5, 0.36, 0.06), TRIM, Paint::Plain);
            for z in [-0.85, 0.85] {
                b.block(vec3(0.0, 0.45, z), vec3(1.8, 0.04, 0.2), STEEL, Paint::Plain);
                b.both_sides(|b, s| b.block(vec3(s * 1.3, 0.21, z), vec3(0.05, 0.21, 0.16), TRIM, Paint::Plain));
            }
            for i in 0..4 {
                let x = -1.35 + 0.9 * i as f32;
                for z in [-0.2f32, 0.2] {
                    if (i * 5 + n + usize::from(z > 0.0) * 2) % 3 != 0 {
                        b.block(vec3(x, 0.81, z), vec3(0.2, 0.012, 0.13), BLACK, Paint::Plain);
                        b.block(vec3(x + 0.1, 0.86, z), vec3(0.035, 0.05, 0.035), tint, Paint::Plain);
                    }
                }
            }
        }
        Kind::Bunks => {
            for y in [0.35, 1.35, 2.35] {
                b.block(up(y), vec3(1.05, 0.05, 0.5), TRIM, Paint::Plain);
                b.block(up(y + 0.11), vec3(1.0, 0.07, 0.44), [0.20, 0.24, 0.33], Paint::Plain);
                b.block(vec3(-0.78, y + 0.21, 0.0), vec3(0.18, 0.05, 0.3), PALE, Paint::Plain);
                b.block(vec3(-0.98, y + 0.55, 0.3), vec3(0.02, 0.03, 0.12), tint, Paint::Light);
            }
            b.both_sides(|b, s| b.block(vec3(s * 1.07, 1.5, 0.0), vec3(0.04, 1.5, 0.52), STEEL, Paint::Plain));
        }
        Kind::Planter => {
            b.block(up(0.4), vec3(3.9, 0.4, 0.75), TRIM, Paint::Plain);
            b.block(up(0.79), vec3(3.75, 0.02, 0.62), [0.06, 0.05, 0.04], Paint::Plain);
            b.block(up(0.55), vec3(3.92, 0.03, 0.77), tint.map(|c| c * 0.6), Paint::Light);
            let mut rng = Rng::new(n as u64 * 17 + 3);
            for i in 0..26 {
                let at = vec3(-3.6 + i as f32 * 0.288, 0.8, rng.range(-0.45, 0.45));
                let high = rng.range(0.35, 0.95);
                let green = [0.08, 0.27, 0.07].map(|v| v * rng.range(0.7, 1.6));
                for k in 0..3 {
                    let a = rng.range(0.0, std::f32::consts::TAU);
                    let tip = at + vec3(a.cos() * 0.3, high * (0.7 + 0.15 * k as f32), a.sin() * 0.3);
                    b.loft(&[round(at, 0.09, 4), round((at + tip) * 0.5, 0.13, 4), round(tip, 0.015, 4)], green, Paint::Plain);
                }
                if i % 5 == n % 5 {
                    b.block(at + up(high * 0.8), vec3(0.07, 0.07, 0.07), [[0.9, 0.15, 0.08], [0.95, 0.6, 0.1], [0.7, 0.3, 0.9]][n % 3], Paint::Plain);
                }
            }
            // A lamp over the plants.
            b.both_sides(|b, s| b.block(vec3(s * 3.7, 1.5, 0.0), vec3(0.04, 0.75, 0.04), STEEL, Paint::Plain));
            b.block(up(2.25), vec3(3.8, 0.04, 0.12), [0.9, 0.6, 1.0], Paint::Light);
        }
        // Drawn like those outside; here, only its place.
        Kind::Fighter => {
            for x in [-5.6f32, 5.6] {
                b.block(vec3(x, 0.01, 1.0), vec3(0.08, 0.012, 7.2), tint, Paint::Light);
            }
            for x in [-1.9, 1.9] {
                b.block(vec3(x, 0.8, -2.5), vec3(0.12, 0.8, 0.3), BLACK, Paint::Plain);
            }
            b.block(vec3(0.0, 0.7, 4.2), vec3(0.10, 0.7, 0.2), BLACK, Paint::Plain);
            // The steps to its cabin.
            for i in 0..5 {
                let i = i as f32;
                b.block(vec3(-2.4 + i * 0.27, 0.25 + i * 0.4, 0.4), vec3(0.14, 0.04, 0.4), TRIM, Paint::Plain);
            }
        }
    }
}

fn place(b: &mut Builder, p: &Prop, from: usize) {
    let (sin, cos) = [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][p.turn.rem_euclid(4) as usize];
    for v in &mut b.out[from..] {
        let turn = |[x, y, z]: [f32; 3]| [x * cos + z * sin, y, z * cos - x * sin];
        (v.pos, v.normal) = (turn(v.pos), turn(v.normal));
        v.pos = [v.pos[0] * p.size + p.at.x, v.pos[1] * p.size + p.at.y, v.pos[2] * p.size + p.at.z];
    }
}

fn rooms(d: &Deck) -> Vec<Vertex> {
    let mut b = Builder::default();
    // The corners built since the last call belong to this room.
    let mut done = 0;
    let mut belong = |b: &mut Builder, room: usize| {
        b.out[done..].iter_mut().for_each(|v| v.kind += (room * 1024) as f32);
        done = b.out.len();
    };
    let outside = |z: f32| d.zones.iter().position(|k| k.room == Room::Outside && (k.z[0] - 1.0..k.z[1] + 1.0).contains(&z)).map_or(0, number);
    for (n, k) in d.zones.iter().enumerate().filter(|(_, k)| k.room != Room::Outside) {
        walls(&mut b, d, k);
        lamps(&mut b, d, k, n);
        ribs(&mut b, d, k);
        grand(&mut b, d, k);
        if k.room == Room::Door {
            frame(&mut b, k);
        }
        belong(&mut b, number(n));
    }
    for (n, p) in d.props.iter().enumerate() {
        let from = b.out.len();
        furniture(&mut b, p.kind, d.room_at(p.at.x, p.at.z, p.at.y), n);
        place(&mut b, p, from);
        belong(&mut b, lamps::room_at(d, p.at));
    }
    // Frames of the windows and of the hangars' mouths.
    for (n, k) in d.zones.iter().enumerate().filter(|(_, k)| k.room == Room::Outside && k.y[0][0] < 40.0) {
        let [low, high] = k.y[0];
        let hangar = k.z[1] - k.z[0] > 30.0;
        let bars = if hangar { 1 } else if d.model.mother() { 10 } else { 4 };
        for i in 0..=bars {
            let t = i as f32 / bars as f32;
            if hangar {
                let z = k.z[0] + (k.z[1] - k.z[0]) * t;
                let [l, r] = k.sides(z);
                b.block(vec3((l + r) * 0.5, (low + high) * 0.5, z), vec3(0.7, (high - low) * 0.5, 0.25), TRIM, Paint::Plain);
                let x = if l > 0.0 { l - 0.25 } else { r + 0.25 };
                b.block(vec3(x, (low + high) * 0.5, z), vec3(0.05, (high - low) * 0.5, 0.08), FIELD, Paint::Light);
            } else {
                let x = k.x[0][0] + (k.x[0][1] - k.x[0][0]) * t;
                b.block(vec3(x, (low + high) * 0.5, k.z[0]), vec3(0.12, (high - low) * 0.5, 0.12), TRIM, Paint::Plain);
            }
        }
        if !hangar {
            let m = (k.x[0][0] + k.x[0][1]) * 0.5;
            for y in [low, high] {
                b.block(vec3(m, y, k.z[0]), vec3((k.x[0][1] - k.x[0][0]) * 0.5 + 0.12, 0.12, 0.12), TRIM, Paint::Plain);
            }
        }
        belong(&mut b, number(n));
    }
    for l in &d.ladders {
        let z = l.at.z;
        let ceiling = d.zones.iter().filter(|k| k.walkable() && k.holds(l.at.x, z)).map(|k| k.heights(z)[1]).fold(f32::MIN, f32::max);
        let ceiling = if ceiling < l.at.y { l.at.y + 7.0 } else { ceiling };
        let (c, sign) = (vec3(l.at.x, l.at.y, z), [1.0, 0.35, 0.3]);
        if l.up {
            let half = (ceiling - l.at.y) * 0.5;
            for x in [-0.28, 0.28] {
                b.block(c + vec3(x, half, 0.0), vec3(0.04, half, 0.04), STEEL, Paint::Plain);
            }
            for i in 0..(half * 2.0 / 0.35) as usize {
                b.block(c + vec3(0.0, 0.3 + i as f32 * 0.35, 0.0), vec3(0.28, 0.022, 0.022), STEEL, Paint::Plain);
            }
            b.loft(&[round(vec3(c.x, ceiling - 0.05, z), 0.62, 14), round(vec3(c.x, ceiling + 0.02, z), 0.7, 14)], sign, Paint::Light);
            b.loft(&[round(vec3(c.x, ceiling - 0.07, z), 0.5, 14), round(vec3(c.x, ceiling + 0.02, z), 0.5, 14)], BLACK, Paint::Plain);
        } else {
            b.loft(&[round(c + vec3(0.0, 0.0, 0.0), 0.7, 14), round(c + vec3(0.0, 0.03, 0.0), 0.66, 14)], sign, Paint::Light);
            b.loft(&[round(c, 0.58, 14), round(c + vec3(0.0, 0.05, 0.0), 0.55, 14)], STEEL, Paint::Plain);
            for x in [-0.4, 0.4] {
                b.block(c + vec3(x, 0.45, -0.6), vec3(0.03, 0.45, 0.03), STEEL, Paint::Plain);
            }
            b.block(c + vec3(0.0, 0.9, -0.6), vec3(0.43, 0.03, 0.03), STEEL, Paint::Plain);
        }
        belong(&mut b, lamps::room_at(d, l.at));
    }
    match d.model {
        Model::Slim => {
            throat(&mut b, 6.8, [-6.0, 9.0], [-28.0, -16.0]);
            belong(&mut b, outside(-22.0));
            glass(&mut b);
            belong(&mut b, 0);
        }
        Model::Fork => {}
        // Ahead of the gallery, then of the observatory.
        _ => {
            throat(&mut b, 29.0, [-5.2, 19.0], [-92.0, -86.0]);
            belong(&mut b, outside(-89.0));
            throat(&mut b, 19.0, [-5.2, 11.0], [596.0, 598.0]);
            belong(&mut b, outside(596.0));
        }
    }
    // Room by room, see `ranges`.
    let mut triangles: Vec<[Vertex; 3]> = b.out.as_chunks().0.to_vec();
    triangles.sort_by_key(|t| t[0].kind as u32 >> 10);
    triangles.into_flattened()
}

/// What hides the other rooms from the windows and from the floor of glass: it is
/// not seen itself, but nothing near shows behind it, see `near_fragment`.
fn veil(model: Model) -> Vec<Vertex> {
    let mut b = Builder::default();
    if model.mother() {
        // Across the ship, just beyond the black hole.
        let p = |x: f32, y: f32| vec3(x, y, 98.0);
        b.quad([p(-400.0, -300.0), p(400.0, -300.0), p(400.0, 300.0), p(-400.0, 300.0)], Z * 200.0, BLACK, Paint::Plain);
        return b.out;
    }
    if model == Model::Fork {
        b.both_sides(|b, s| {
            let p = |y: f32, z: f32| vec3(s * 26.5, y, z);
            b.quad([p(-20.0, -47.0), p(-20.0, 70.0), p(20.0, 70.0), p(20.0, -47.0)], Vec3::ZERO, BLACK, Paint::Plain);
        });
        return b.out;
    }
    const PARTS: usize = 48;
    let at = |i: usize, x: f32| {
        let a = i as f32 / PARTS as f32 * std::f32::consts::TAU;
        vec3(x, a.sin() * 18.0, a.cos() * 18.0)
    };
    for i in 0..PARTS {
        let (y, z) = ((at(i, 0.0).y + at(i + 1, 0.0).y) * 0.5, (at(i, 0.0).z + at(i + 1, 0.0).z) * 0.5);
        let window = z < 0.0 && (-6.5..9.5).contains(&y);
        for x in [[-40.0, -10.5], [-10.5, -7.0], [-7.0, 0.0], [0.0, 7.0], [7.0, 10.5], [10.5, 40.0]] {
            let m = (x[0] + x[1]) * 0.5f32;
            let glass = y > 0.0 && z.abs() < 11.0 && (7.0..10.5).contains(&m.abs());
            if !(glass || window && m.abs() < 7.0) {
                b.quad([at(i, x[0]), at(i + 1, x[0]), at(i + 1, x[1]), at(i, x[1])], Vec3::ZERO, BLACK, Paint::Plain);
            }
        }
    }
    b.out
}

/// Through the thickness of the hull, ahead of a window.
fn throat(b: &mut Builder, x: f32, y: [f32; 2], z: [f32; 2]) {
    let middle = (z[0] + z[1]) * 0.5;
    b.both_sides(|b, s| b.quad([vec3(s * x, y[0], z[0]), vec3(s * x, y[0], z[1]), vec3(s * x, y[1], z[1]), vec3(s * x, y[1], z[0])], vec3(s * x * 2.0, 0.0, middle), TRIM, Paint::Plain));
    for (y, out) in [(y[0], -20.0), (y[1], 40.0)] {
        b.quad([vec3(-x, y, z[0]), vec3(x, y, z[0]), vec3(x, y, z[1]), vec3(-x, y, z[1])], vec3(0.0, out, middle), TRIM, Paint::Plain);
    }
}

/// Around the glass over the tunnel of the blue frigate.
fn glass(b: &mut Builder) {
    b.both_sides(|b, s| {
        for (x, out) in [(6.9, 0.0), (9.7, 20.0)] {
            b.quad([vec3(s * x, 14.0, -10.0), vec3(s * x, 14.0, 10.0), vec3(s * x, 20.0, 10.0), vec3(s * x, 20.0, -10.0)], vec3(s * out, 17.0, 0.0), TRIM, Paint::Plain);
        }
        for t in [-1.0, 1.0] {
            let z = t * 10.0;
            b.quad([vec3(s * 6.9, 14.0, z), vec3(s * 9.7, 14.0, z), vec3(s * 9.7, 20.0, z), vec3(s * 6.9, 20.0, z)], vec3(s * 8.0, 17.0, t * 20.0), TRIM, Paint::Plain);
        }
    });
}

/// Ribs and pipes along the walls of a room, where nothing opens.
fn ribs(b: &mut Builder, d: &Deck, k: &Zone) {
    if !k.walkable() || matches!(k.room, Room::Door | Room::Shaft) || k.glass {
        return;
    }
    let (tint, slope) = (accent(k.room), (k.y[1][0] - k.y[0][0]).abs() > 0.5);
    let high = k.heights(k.middle().z)[1] - k.heights(k.middle().z)[0];
    if high >= 18.0 {
        return;
    }
    let tall = high > 3.5;
    let n = ((k.z[1] - k.z[0]) / if tall { 5.2 } else { 4.0 }).round().max(1.0);
    for side in [0, 1] {
        let s = if side == 0 { -1.0 } else { 1.0 };
        let shut = |z: f32| {
            let x = k.sides(z)[side] + s * 0.3;
            !d.zones.iter().any(|o| !std::ptr::eq(o, k) && [-1.7, 0.0, 1.7].iter().any(|t| o.holds(x, z + t)) && o.heights(z)[0] < k.heights(z)[1] && o.heights(z)[1] > k.heights(z)[0])
        };
        for i in 0..=n as usize {
            let z = (k.z[0] + (k.z[1] - k.z[0]) * i as f32 / n).clamp(k.z[0] + 0.16, k.z[1] - 0.16);
            let ([low, high], x) = (k.heights(z), k.sides(z)[side]);
            if !shut(z) {
                continue;
            }
            let half = (high - low) * 0.5;
            let wide = if tall { 0.24 } else { 0.10 };
            b.block(vec3(x - s * wide * 0.5, low + half, z), vec3(wide * 0.5, half, 0.15), TRIM, Paint::Plain);
            if tall {
                b.block(vec3(x - s * 0.7, high - 0.35, z), vec3(0.7, 0.35, 0.15), TRIM, Paint::Plain);
                b.block(vec3(x - s * 0.26, low + 2.3, z), vec3(0.02, 0.32, 0.05), mix(LAMP, tint, 0.7), Paint::Light);
            }
        }
        if slope {
            continue;
        }
        // Pipes, in pieces so that they stop at the doors.
        let step = 1.0;
        let mut z = k.z[0];
        while z < k.z[1] - 0.01 {
            let e = (z + step).min(k.z[1]);
            let (m, high) = ((z + e) * 0.5, k.heights(z)[1]);
            let (a, c) = (k.sides(z)[side], k.sides(e)[side]);
            if shut(m) {
                for (off, down, r, color) in [(0.18, 0.32, 0.09, STEEL), (0.13, 0.56, 0.055, tint.map(|c| c * 0.35)), (0.13, 0.72, 0.055, BLACK)] {
                    let ring = |x: f32, z: f32| -> Vec<Vec3> { (0..6).map(|i| { let a = i as f32 * std::f32::consts::FRAC_PI_3; vec3(x - s * off + a.cos() * r, high - down + a.sin() * r, z) }).collect() };
                    b.loft(&[ring(a, z), ring(c, e)], color, Paint::Plain);
                }
            }
            z = e;
        }
    }
}

/// Pillars, galleries with lit windows and beams in the halls of a mothership, whose
/// walls are as high as buildings.
fn grand(b: &mut Builder, d: &Deck, k: &Zone) {
    let [low, high] = k.y[0];
    if high - low < 18.0 || k.room == Room::Shaft {
        return;
    }
    let tint = mix(accent(k.room), LAMP, 0.25);
    let mut rng = Rng::new((k.z[0] * 7.0 + k.x[0][0] * 3.0) as i32 as u64);
    let ([x0, x1], [z0, z1]) = (k.x[0], k.z);
    // Where each wall starts, the way along it, its length, and the way into the room.
    let across = vec3(1.0, 0.0, 0.0);
    for (from, along, long, inwards) in [(vec3(x0, 0.0, z0), Z, z1 - z0, across), (vec3(x1, 0.0, z0), Z, z1 - z0, -across), (vec3(x0, 0.0, z0), across, x1 - x0, Z), (vec3(x0, 0.0, z1), across, x1 - x0, -Z)] {
        let shut = |t: f32, half: f32, y: [f32; 2]| {
            [-half, 0.0, half].iter().all(|a| {
                let p = from + along * (t + a) - inwards * 0.5;
                !d.zones.iter().any(|o| !std::ptr::eq(o, k) && o.holds(p.x, p.z) && o.y[0][0] < y[1] && o.y[0][1] > y[0])
            })
        };
        // A box against the wall: along it, up, and how far it stands out.
        let mut part = |t: f32, y: f32, half: [f32; 3], off: f32, color, paint| {
            let c = from + along * t + inwards * (off + half[2]) + vec3(0.0, y, 0.0);
            let size = if along.z > 0.5 { vec3(half[2], half[1], half[0]) } else { vec3(half[0], half[1], half[2]) };
            b.block(c, size, color, paint);
        };
        let n = (long / 13.0).round().max(1.0);
        let step = long / n;
        for i in 0..=n as usize {
            let t = (step * i as f32).clamp(0.9, long - 0.9);
            if shut(t, 1.6, [low, high]) {
                let (mid, half) = ((low + high) * 0.5, (high - low) * 0.5);
                part(t, mid, [0.9, half, 0.45], 0.0, TRIM, Paint::Plain);
                part(t, mid, [0.07, half - 1.5, 0.03], 0.9, tint.map(|c| c * 0.8), Paint::Light);
                part(t, low + 0.6, [1.2, 0.6, 0.6], 0.0, STEEL, Paint::Plain);
                part(t, high - 1.4, [1.1, 1.4, 1.5], 0.0, TRIM, Paint::Plain);
            }
        }
        // A gallery every seven metres.
        for floor in 0..((high - low - 4.0) / 7.0) as usize {
            let y = low + 7.0 * (floor + 1) as f32;
            for i in 0..n as usize {
                let t = step * (i as f32 + 0.5);
                if !shut(t, step * 0.5 - 0.1, [y - 0.5, y + 4.0]) {
                    continue;
                }
                let half = step * 0.5;
                part(t, y, [half, 0.16, 0.8], 0.0, STEEL, Paint::Plain);
                part(t, y + 1.05, [half, 0.04, 0.04], 1.5, STEEL, Paint::Plain);
                part(t, y + 0.55, [half, 0.03, 0.02], 1.52, TRIM, Paint::Plain);
                part(t, y - 0.19, [half * 0.86, 0.03, 0.12], 1.1, tint.map(|c| c * 0.75), Paint::Light);
                for w in 0..3 {
                    let t = t + (w as f32 - 1.0) * (half - 1.1) * 0.62;
                    let wide = (half - 1.1) * 0.25;
                    part(t, y + 1.9, [wide + 0.12, 1.42, 0.05], 0.0, TRIM, Paint::Plain);
                    let (color, paint) = if rng.unit() < 0.4 { (mix([1.0, 0.82, 0.55], LAMP, rng.unit() * 0.6).map(|c| c * 0.55), Paint::Light) } else { ([0.05, 0.07, 0.10], Paint::Plain) };
                    part(t, y + 1.9, [wide, 1.3, 0.03], 0.1, color, paint);
                }
            }
        }
    }
    // Beams under the ceiling.
    let n = ((z1 - z0) / 13.0).round().max(1.0);
    for i in 1..n as usize {
        let z = z0 + (z1 - z0) * i as f32 / n;
        b.block(vec3((x0 + x1) * 0.5, high - 0.9, z), vec3((x1 - x0) * 0.5, 0.9, 0.5), TRIM, Paint::Plain);
    }
}

/// Half a door, from its middle to the right.
fn leaf() -> Vec<Vertex> {
    let mut b = Builder::default();
    let h = DOOR_HIGH * 0.5;
    // A hair past the middle, so that nothing shows between two closed leaves.
    b.block(vec3(0.606, h, 0.0), vec3(0.609, h, 0.06), STEEL, Paint::Plain);
    b.block(vec3(0.61, h, 0.0), vec3(0.5, 0.05, 0.075), HULL, Paint::Team);
    b.block(vec3(0.04, h, 0.0), vec3(0.03, h * 0.9, 0.07), BLACK, Paint::Plain);
    for y in [0.7, 2.1] {
        b.block(vec3(0.62, y, 0.0), vec3(0.45, 0.42, 0.07), TRIM, Paint::Plain);
    }
    b.block(vec3(0.16, 1.4, 0.0), vec3(0.03, 0.12, 0.08), [0.3, 1.0, 0.6], Paint::Light);
    b.out
}

/// The cabin of the lift, on the origin, open ahead.
fn cabin() -> Vec<Vertex> {
    let mut b = Builder::default();
    let (w, h, z) = (SHAFT - 0.02, 2.55, 0.86);
    b.block(vec3(0.0, -0.06, 0.0), vec3(w, 0.06, z), TRIM, Paint::Plain);
    b.block(vec3(0.0, h + 0.05, 0.0), vec3(w, 0.05, z), TRIM, Paint::Plain);
    b.block(vec3(0.0, h - 0.01, 0.0), vec3(0.6, 0.02, 0.5), LAMP, Paint::Light);
    b.block(vec3(0.0, h * 0.5, -z), vec3(w, h * 0.5, 0.03), STEEL, Paint::Plain);
    b.block(vec3(0.0, 1.5, -z + 0.04), vec3(0.4, 0.28, 0.01), LAMP, Paint::Screen);
    b.both_sides(|b, s| {
        b.block(vec3(s * w, h * 0.5, 0.0), vec3(0.03, h * 0.5, z), STEEL, Paint::Plain);
        b.block(vec3(s * (w - 0.06), 1.0, 0.0), vec3(0.03, 0.03, z * 0.8), TRIM, Paint::Plain);
        b.block(vec3(s * (w - 0.04), 0.1, 0.0), vec3(0.015, 0.03, z * 0.9), HULL, Paint::Team);
    });
    b.out
}

/// Around the origin, upright.
fn turning() -> Vec<Vertex> {
    let mut b = Builder::default();
    let axis = vec3(0.0, 0.0, 1.0);
    frigates::hoop(&mut b, Vec3::ZERO, axis, [0.90, 1.0, 0.09], STEEL, Paint::Plain, 32);
    frigates::hoop(&mut b, Vec3::ZERO, axis, [0.885, 0.90, 0.03], accent(Room::Gravity), Paint::Light, 32);
    b.out
}
