//! Ship shapes, built from code. Units are metres; ships point towards +Z.

use battle_core::math::{Rng, Vec3, vec3};
use battle_core::guns::{FLAK_PIVOT, mounts};
use battle_core::parts::{Kind, MOTHER, Model, mouth};
use battle_core::sim::{Class, Team};
use bytemuck::{Pod, Zeroable};

pub mod bridge;
pub mod cockpit;
pub mod concepts;
pub mod displays;
pub mod frigates;
mod mothers;
pub mod pieces;
pub mod rooms;
mod wreck;

use wreck::{ALL, tag_of, wrecks};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    /// See `Paint`.
    kind: f32,
}

#[derive(Clone, Copy)]
enum Paint {
    Plain = 0,
    /// Takes the team's colour.
    Team = 1,
    Engine = 2,
    Light = 3,
    /// Torn metal, still glowing.
    Hot = 4,
    /// A screen at work.
    Screen = 5,
    /// Shows a part of the sheet drawn by `instruments`: the colour says where.
    Display = 6,
    /// A force field.
    Field = 7,
}

/// The black hole that a fighter carries.
pub struct Core {
    pub at: Vec3,
    /// Of its shadow: what looks black.
    pub radius: f32,
}
/// The hull of the slender frigate, from stern to bow: where, then half its width, half the
/// height of its walls, and half its full height. The black hole's tunnel goes
/// through the straight part in the middle.
const FRIGATE_HULL: [(f32, [f32; 3]); 9] = [
    (-142.0, [20.0, 7.0, 11.0]),
    (-118.0, [28.0, 10.0, 16.0]),
    (-70.0, [29.0, 12.0, 18.0]),
    (-34.0, [22.0, 11.0, 17.0]),
    (34.0, [22.0, 11.0, 17.0]),
    (72.0, [21.0, 9.0, 14.0]),
    (108.0, [15.0, 6.5, 10.0]),
    (140.0, [9.0, 4.0, 6.5]),
    (164.0, [3.5, 2.0, 3.0]),
];
/// Over and under the tunnel, the hull follows its curve: size of the arch for the
/// walls, then for the roof.
const FRIGATE_ARCH: [f32; 2] = [24.5, 28.5];
fn frigate_size(z: f32) -> [f32; 3] {
    let i = FRIGATE_HULL.iter().position(|k| k.0 >= z).unwrap_or(FRIGATE_HULL.len() - 1).max(1);
    let ((z0, a), (z1, b)) = (FRIGATE_HULL[i - 1], FRIGATE_HULL[i]);
    let t = ((z - z0) / (z1 - z0)).clamp(0.0, 1.0);
    let [w, tall, high] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
    let arch = |r: f32| (r * r - z * z).max(0.0).sqrt();
    [w, tall.max(arch(FRIGATE_ARCH[0])), high.max(arch(FRIGATE_ARCH[1]))]
}
/// On the back of a fighter, for its rushes.
pub const FIGHTER_CORE: Core = Core { at: vec3(0.0, 0.92, -2.95), radius: 0.2 };

const HULL: [f32; 3] = [0.42, 0.44, 0.48];
const DARK: [f32; 3] = [0.10, 0.11, 0.13];
const PALE: [f32; 3] = [0.62, 0.64, 0.67];
const GLASS: [f32; 3] = [0.03, 0.05, 0.08];

#[derive(Default)]
struct Builder {
    out: Vec<Vertex>,
    /// What is built next belongs to this part of the ship, see `wreck`.
    tag: u32,
}

/// Opens the hull in front of the hangars, and shows what is behind.
fn hangars(b: &mut Builder, model: Model) {
    for right in [false, true] {
        let (m, k) = (mouth(model, right), model.scale());
        let s = m.out.x;
        let cut = |points: Vec<Vertex>, side: &dyn Fn(&Vertex) -> f32| -> (Vec<Vertex>, Vec<Vertex>) {
            // What is on each side of a plane, the first where `side` is above 0.
            let (mut over, mut under) = (Vec::new(), Vec::new());
            for i in 0..points.len() {
                let (a, c) = (points[i], points[(i + 1) % points.len()]);
                let (da, dc) = (side(&a), side(&c));
                if da >= 0.0 { over.push(a) } else { under.push(a) }
                if (da >= 0.0) != (dc >= 0.0) {
                    let t = da / (da - dc);
                    let mut v = a;
                    v.pos = std::array::from_fn(|k| a.pos[k] + (c.pos[k] - a.pos[k]) * t);
                    over.push(v);
                    under.push(v);
                }
            }
            (over, under)
        };
        let mut out = Vec::with_capacity(b.out.len());
        for t in b.out.chunks_exact(3) {
            if t.iter().any(|v| v.pos[0] * s < 19.0 * k) || t.iter().all(|v| v.pos[2] < m.z[0]) || t.iter().all(|v| v.pos[2] > m.z[1]) {
                out.extend_from_slice(t);
                continue;
            }
            let mut left = t.to_vec();
            for plane in [
                &(|v: &Vertex| m.z[0] - v.pos[2]) as &dyn Fn(&Vertex) -> f32,
                &|v: &Vertex| v.pos[2] - m.z[1],
                &|v: &Vertex| m.y[0] - v.pos[1],
                &|v: &Vertex| v.pos[1] - m.y[1],
            ] {
                let (keep, rest) = cut(left, plane);
                for i in 2..keep.len() {
                    out.extend([keep[0], keep[i - 1], keep[i]]);
                }
                left = rest;
                if left.len() < 3 {
                    break;
                }
            }
        }
        b.out = out;
        // The hull there may slant.
        let wall = |z: f32| match model {
            Model::Slim => frigate_size(z)[0],
            Model::BlueMother | Model::RedMother => m.at.x.abs() + 0.2,
            Model::Fork => m.at.x.abs() + (z - m.at.z) * 0.10,
        };
        let ([z0, z1], [y0, y1]) = (m.z, m.y);
        let p = |deep: bool, y: f32, z: f32| vec3(s * if deep { 6.0 } else { wall(z) + 0.25 }, y, z);
        let middle = vec3(s * 18.0 * k, 0.0, (z0 + z1) * 0.5);
        let mut face = |q: [Vec3; 4], color| {
            // Seen from inside.
            let c = (q[0] + q[2]) * 0.5;
            b.quad(q, c + (c - middle), color, Paint::Plain);
        };
        const WALL: [f32; 3] = [0.42, 0.40, 0.36];
        face([p(true, y0, z0), p(true, y0, z1), p(true, y1, z1), p(true, y1, z0)], WALL);
        face([p(true, y0, z0), p(true, y0, z1), p(false, y0, z1), p(false, y0, z0)], DARK);
        face([p(true, y1, z0), p(true, y1, z1), p(false, y1, z1), p(false, y1, z0)], WALL);
        for z in [z0, z1] {
            face([p(true, y0, z), p(true, y1, z), p(false, y1, z), p(false, y0, z)], WALL);
        }
        // Lamps along its ceiling and its back.
        const WARM: [f32; 3] = [1.0, 0.86, 0.6];
        let n = if model.mother() { 16 } else { 4 };
        for i in 0..n {
            let z = z0 + (z1 - z0) * (i as f32 + 0.5) / n as f32;
            b.block(vec3(s * if model.mother() { 95.0 } else { 16.0 }, y1 - 0.1, z), vec3(if model.mother() { 80.0 } else { 7.0 }, 0.1, 0.45), WARM, Paint::Light);
            b.block(vec3(s * 6.2, 2.0, z), vec3(0.1, 0.35, 2.6), WARM, Paint::Light);
        }
        // The frame around the force field, and the field.
        let q = [p(false, y0, z0), p(false, y0, z1), p(false, y1, z1), p(false, y1, z0)];
        for i in 0..4 {
            let (a, c) = (q[i], q[(i + 1) % 4]);
            let (mid, half) = ((a + c) * 0.5, (c - a) * 0.5);
            b.block(mid, vec3(0.5 + half.x.abs(), half.y.abs() + 0.45, half.z.abs() + 0.45), DARK, Paint::Plain);
            b.block(mid + vec3(s * 0.55, 0.0, 0.0), vec3(0.12 + half.x.abs(), half.y.abs() + 0.12, half.z.abs() + 0.12), [0.3, 0.8, 1.0], Paint::Light);
        }
        b.quad(q, Vec3::ZERO, [0.25, 0.75, 1.0], Paint::Field);
    }
}

impl Builder {
    /// A flat triangle; `inside` is any point behind it.
    fn tri(&mut self, p: [Vec3; 3], inside: Vec3, color: [f32; 3], paint: Paint) {
        let mut n = (p[1] - p[0]).cross(p[2] - p[0]);
        if n.length() < 1e-6 {
            return;
        }
        n = n.normalized_or(Vec3::FORWARD);
        if n.dot(p[0] - inside) < 0.0 {
            n = -n;
        }
        for v in p {
            self.out.push(Vertex { pos: [v.x, v.y, v.z], normal: [n.x, n.y, n.z], color, kind: (paint as u32 + self.tag) as f32 });
        }
    }
    fn quad(&mut self, p: [Vec3; 4], inside: Vec3, color: [f32; 3], paint: Paint) {
        self.tri([p[0], p[1], p[2]], inside, color, paint);
        self.tri([p[0], p[2], p[3]], inside, color, paint);
    }
    /// A tube through rings of the same number of points, closed at both ends.
    fn loft(&mut self, rings: &[Vec<Vec3>], color: [f32; 3], paint: Paint) {
        let middle = |r: &Vec<Vec3>| r.iter().fold(Vec3::ZERO, |a, &b| a + b) * (1.0 / r.len() as f32);
        for w in rings.windows(2) {
            let inside = (middle(&w[0]) + middle(&w[1])) * 0.5;
            let n = w[0].len();
            for i in 0..n {
                let j = (i + 1) % n;
                self.quad([w[0][i], w[0][j], w[1][j], w[1][i]], inside, color, paint);
            }
        }
        let (first, last) = (&rings[0], &rings[rings.len() - 1]);
        let centre = (middle(first) + middle(last)) * 0.5;
        for ring in [first, last] {
            let m = middle(ring);
            for i in 0..ring.len() {
                self.tri([m, ring[i], ring[(i + 1) % ring.len()]], centre, color, paint);
            }
        }
    }
    fn block(&mut self, c: Vec3, half: Vec3, color: [f32; 3], paint: Paint) {
        self.loft(&[rect(c.x, c.y, half.x, half.y, c.z - half.z), rect(c.x, c.y, half.x, half.y, c.z + half.z)], color, paint);
    }
    fn both_sides(&mut self, make: impl Fn(&mut Builder, f32)) {
        make(self, 1.0);
        make(self, -1.0);
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32, z: f32) -> Vec<Vec3> {
    vec![vec3(x - w, y - h, z), vec3(x + w, y - h, z), vec3(x + w, y + h, z), vec3(x - w, y + h, z)]
}

/// An ellipse with `n` corners.
fn ring(x: f32, y: f32, w: f32, h: f32, z: f32, n: usize) -> Vec<Vec3> {
    (0..n)
        .map(|i| {
            let a = (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU;
            vec3(x + a.cos() * w, y + a.sin() * h, z)
        })
        .collect()
}

/// A flat circle, seen from above.
fn disc(c: Vec3, r: f32) -> Vec<Vec3> {
    ring(0.0, 0.0, r, r, 0.0, 12).into_iter().map(|p| c + vec3(p.x, 0.0, p.y)).collect()
}

/// Heavy turret, its barrels, anti-aircraft gun, its barrels. Turrets stand on
/// the origin; barrels turn around it.
pub fn turrets() -> [Vec<Vertex>; 4] {
    let mut heavy = Builder { tag: ALL, ..Builder::default() };
    heavy.loft(&[disc(Vec3::ZERO, 4.2), disc(vec3(0.0, 0.9, 0.0), 4.2)], DARK, Paint::Plain);
    // An armoured house: sloped front, overhanging back.
    let slab = |w: f32, front: f32, back: f32, y: f32| vec![vec3(-w, y, back), vec3(w, y, back), vec3(w * 0.8, y, front), vec3(-w * 0.8, y, front)];
    heavy.loft(&[slab(4.4, 5.2, -5.6, 0.9), slab(4.4, 5.0, -5.8, 2.6)], PALE, Paint::Plain);
    heavy.loft(&[slab(4.4, 5.0, -5.8, 2.6), slab(3.5, 2.6, -5.0, 4.6)], PALE, Paint::Plain);
    heavy.block(vec3(0.0, 4.7, -2.6), vec3(2.6, 0.2, 1.0), HULL, Paint::Team);
    heavy.both_sides(|b, s| b.block(vec3(s * 4.5, 3.4, -2.0), vec3(0.7, 0.5, 0.5), DARK, Paint::Plain));

    let mut barrels = Builder { tag: ALL, ..Builder::default() };
    barrels.both_sides(|b, s| {
        let x = s * 1.7;
        b.loft(&[ring(x, 0.0, 1.05, 1.05, 2.0, 8), ring(x, 0.0, 0.95, 0.95, 6.8, 8)], HULL, Paint::Plain);
        b.loft(&[ring(x, 0.0, 0.7, 0.7, 6.8, 8), ring(x, 0.0, 0.52, 0.52, 15.4, 8)], DARK, Paint::Plain);
        b.loft(&[ring(x, 0.0, 0.78, 0.78, 15.4, 8), ring(x, 0.0, 0.78, 0.78, 17.0, 8)], DARK, Paint::Plain);
    });

    let mut flak = Builder { tag: ALL, ..Builder::default() };
    flak.loft(&[disc(Vec3::ZERO, 1.6), disc(vec3(0.0, 0.5, 0.0), 1.5)], DARK, Paint::Plain);
    flak.both_sides(|b, s| b.block(vec3(s * 1.25, FLAK_PIVOT * 0.8, 0.0), vec3(0.3, 1.1, 0.9), PALE, Paint::Plain));
    flak.block(vec3(0.0, 1.0, -1.1), vec3(1.0, 0.7, 0.3), HULL, Paint::Team);

    let mut quick = Builder { tag: ALL, ..Builder::default() };
    quick.block(vec3(0.0, 0.0, -0.2), vec3(0.9, 0.5, 1.1), HULL, Paint::Plain);
    quick.both_sides(|b, s| {
        for y in [-0.28, 0.28] {
            b.loft(&[ring(s * 0.55, y, 0.17, 0.17, 0.8, 6), ring(s * 0.55, y, 0.13, 0.13, 5.5, 6)], DARK, Paint::Plain);
        }
    });
    // Drawn at a handy size, then made as big as they should look.
    for v in heavy.out.iter_mut().chain(&mut barrels.out) {
        v.pos = v.pos.map(|c| c * 1.3);
    }
    [heavy, barrels, flak, quick].map(|mut b| {
        wrecks(&mut b.out);
        b.out
    })
}

pub fn fighter() -> Vec<Vertex> {
    let mut b = Builder::default();
    // The black hole sits in a well through the hull, behind the pilot.
    let well = FIGHTER_CORE.at.z;
    let body = frigates::Body {
        keys: &[(-5.5, [1.1, 0.9, 0.9]), (-2.9, [1.5, 1.25, 1.05]), (2.0, [1.25, 1.0, 1.0]), (6.0, [0.7, 0.3, 0.7]), (8.6, [0.2, 0.1, 0.45])],
        edge: 2.2,
        tunnel: (well, 0.82),
        detail: [12, 5, 4],
        color: PALE,
    };
    body.add(&mut b);
    b.tag = tag_of(Class::Fighter, Team::Blue, Kind::Drive, 0);
    frigates::hoop(&mut b, vec3(0.0, 1.12, well), vec3(0.0, 1.0, 0.0), [0.74, 0.92, 0.09], DARK, Paint::Plain, 20);
    frigates::hoop(&mut b, vec3(0.0, 0.2, well), vec3(0.0, 1.0, 0.0), [0.76, 0.83, 0.5], DARK, Paint::Plain, 20);
    frigates::hoop(&mut b, vec3(0.0, 0.72, well), vec3(0.0, 1.0, 0.0), [0.70, 0.78, 0.05], DARK, Paint::Engine, 20);
    b.tag = 0;
    b.loft(
        &[
            ring(0.0, 0.8, 0.45, 0.25, -1.7, 6),
            ring(0.0, 0.95, 0.78, 0.80, -0.7, 6),
            ring(0.0, 0.95, 0.78, 0.74, 0.6, 6),
            ring(0.0, 0.85, 0.60, 0.40, 1.9, 6),
            ring(0.0, 0.6, 0.3, 0.12, 3.2, 6),
        ],
        GLASS,
        Paint::Plain,
    );
    b.both_sides(|b, s| {
        // Wing: a wide root, swept back to a thin tip, with a coloured band.
        let wing = |x: f32, back: f32, front: f32, t: f32, y: f32| {
            vec![vec3(s * x, y, back), vec3(s * x, y + t, back + (front - back) * 0.4), vec3(s * x, y, front), vec3(s * x, y - t, back + (front - back) * 0.4)]
        };
        b.loft(&[wing(1.0, -4.8, 2.4, 0.35, 0.0), wing(2.2, -4.8, 1.3, 0.29, -0.13)], HULL, Paint::Plain);
        b.loft(&[wing(2.2, -4.8, 1.3, 0.31, -0.13), wing(3.2, -4.8, 0.4, 0.26, -0.25)], HULL, Paint::Team);
        b.loft(&[wing(3.2, -4.8, 0.4, 0.26, -0.25), wing(4.6, -4.8, -0.9, 0.2, -0.42)], HULL, Paint::Team);
        b.loft(&[wing(4.6, -4.8, -0.9, 0.18, -0.42), wing(5.6, -4.85, -1.8, 0.12, -0.53)], PALE, Paint::Plain);
        b.loft(&[wing(5.6, -4.85, -1.8, 0.13, -0.53), wing(6.6, -4.9, -2.7, 0.06, -0.65)], HULL, Paint::Team);
        // Cannon.
        let side = if s < 0.0 { 0 } else { 1 };
        b.tag = tag_of(Class::Fighter, Team::Blue, Kind::Gun, side);
        b.loft(&[ring(s * 4.2, -0.6, 0.2, 0.2, -2.6, 6), ring(s * 4.2, -0.6, 0.12, 0.12, 4.4, 6)], DARK, Paint::Plain);
        // Engine and its flame.
        b.tag = tag_of(Class::Fighter, Team::Blue, Kind::Engine, side);
        b.loft(
            &[ring(s * 1.9, 0.15, 0.7, 0.7, -5.9, 8), ring(s * 1.9, 0.15, 0.95, 0.95, -4.0, 8), ring(s * 1.8, 0.1, 0.55, 0.5, 0.6, 8)],
            DARK,
            Paint::Plain,
        );
        b.loft(&[ring(s * 1.9, 0.15, 0.5, 0.5, -6.0, 8), ring(s * 1.9, 0.15, 0.5, 0.5, -5.8, 8)], DARK, Paint::Engine);
        b.tag = 0;
        // Tail fin.
        b.loft(
            &[
                vec![vec3(s * 1.4, 0.7, -5.4), vec3(s * 1.55, 0.7, -3.8), vec3(s * 1.4, 0.7, -2.4), vec3(s * 1.25, 0.7, -3.8)],
                vec![vec3(s * 2.3, 2.7, -6.2), vec3(s * 2.36, 2.7, -5.6), vec3(s * 2.3, 2.7, -5.0), vec3(s * 2.24, 2.7, -5.6)],
            ],
            HULL,
            Paint::Team,
        );
    });
    wrecks(&mut b.out);
    b.out
}

/// The cut of a hull with eight corners: half its width, half the height of its
/// walls, and half its full height.
fn octagon([w, s, h]: [f32; 3], z: f32) -> Vec<Vec3> {
    [(-1.0, -s), (-0.6, -h), (0.6, -h), (1.0, -s), (1.0, s), (0.6, h), (-0.6, h), (-1.0, s)].map(|(x, y)| vec3(x * w, y, z)).to_vec()
}

/// The middle of such a hull, up to `long` on both sides, which curves over and under
/// the tunnel of the black hole. `k` is how big it is.
fn arch(b: &mut Builder, size: &dyn Fn(f32) -> [f32; 3], long: f32, k: f32, drive: u32) {
    let hull = |z: f32| octagon(size(z), z);
    const PARTS: usize = 48;
    const MOUTH: f32 = 23.6;
    let wide = size(long)[0];
    let mouth = MOUTH * k;
    let angle = |i: usize| i as f32 / PARTS as f32 * std::f32::consts::TAU;
    let mut cuts: Vec<f32> = (0..=PARTS / 2).map(|i| -angle(i).cos() * mouth).collect();
    cuts.insert(0, -long);
    cuts.push(long);
    for (n, z) in cuts.windows(2).enumerate() {
        let (a, c) = (hull(z[0]), hull(z[1]));
        for i in (0..8).filter(|i| i % 4 != 3) {
            let (color, paint) = match n {
                4 | 5 | 20 | 21 => (HULL, Paint::Team),
                2..=23 => (PALE, Paint::Plain),
                _ => (HULL, Paint::Plain),
            };
            b.quad([a[i], a[i + 1], c[i + 1], c[i]], Vec3::ZERO, color, paint);
        }
        // The walls, around the opening.
        for (low, up) in [(0, 7), (3, 4)] {
            let open = |p: Vec3| vec3(p.x, p.y.signum() * (mouth * mouth - p.z * p.z).max(0.0).sqrt(), p.z);
            for i in [low, up] {
                b.quad([a[i], c[i], open(c[i]), open(a[i])], Vec3::ZERO, HULL, Paint::Plain);
            }
        }
    }
    b.both_sides(|b, s| {
        let round = |i: usize, x: f32, r: f32| vec3(s * x, angle(i).sin() * r, angle(i).cos() * r);
        // From the outside in: a collar, then a funnel, then the throat.
        let steps = [(wide, mouth, PALE), (wide + 1.2 * k, 23.2 * k, PALE), (wide + 1.2 * k, 21.8 * k, PALE), (wide - k, 21.2 * k, DARK), (12.0 * k, 19.0 * k, DARK), (10.5 * k, 18.0 * k, HULL), (0.0, 18.0 * k, DARK)];
        for i in 0..PARTS {
            for w in steps.windows(2) {
                let ((x0, r0, _), (x1, r1, color)) = (w[0], w[1]);
                let quad = [round(i, x0, r0), round(i + 1, x0, r0), round(i + 1, x1, r1), round(i, x1, r1)];
                let inside = if x1 > x0 { Vec3::ZERO } else { round(i, x1.min(x0) - 2.0 * k, 60.0 * k) };
                b.quad(quad, inside, color, Paint::Plain);
            }
            // Lamps in the throat, turned to the hole.
            if i % 6 == 2 {
                b.tag = drive;
                let lamp = |r: f32| [round(i, 9.0 * k, r), round(i + 1, 9.0 * k, r), round(i + 1, 3.5 * k, r), round(i, 3.5 * k, r)];
                b.quad(lamp(17.8 * k), round(i, 6.0 * k, 60.0 * k), DARK, Paint::Engine);
                b.tag = 0;
            }
        }
    });
}

fn slim_hull() -> Vec<Vertex> {
    let mut b = Builder::default();
    let mut rng = Rng::new(77);
    // One thick mass, which only the tunnel of the black hole goes through, from
    // one side to the other.
    let hull = |z: f32| octagon(frigate_size(z), z);
    let mid = FRIGATE_HULL.iter().position(|k| k.0 > 0.0).unwrap_or(1);
    let part = |r: &[(f32, [f32; 3])]| r.iter().map(|k| hull(k.0)).collect::<Vec<_>>();
    b.loft(&part(&FRIGATE_HULL[..mid]), HULL, Paint::Plain);
    b.loft(&part(&FRIGATE_HULL[mid..]), HULL, Paint::Plain);
    arch(&mut b, &frigate_size, FRIGATE_HULL[mid].0, 1.0, tag_of(Class::Frigate, Team::Blue, Kind::Drive, 0));
    frigates::tower(&mut b, Model::Slim, 14.0);
    // Coloured bands across the top.
    for z in [-128.0, 86.0] {
        b.block(vec3(0.0, frigate_size(z)[2], z), vec3(frigate_size(z)[0] * 0.55, 1.6, 3.0), HULL, Paint::Team);
    }
    b.both_sides(|b, s| {
        // Flanks, with an engine at the back of each.
        let flank = |x: f32, w: f32, h: f32, z: f32| ring(s * x, -1.0, w, h, z, 8);
        b.loft(&[flank(29.0, 5.0, 5.5, -128.0), flank(29.6, 6.2, 6.8, -116.0), flank(26.0, 3.6, 5.0, -106.5)], HULL, Paint::Plain);
        // Over the way into the hangar.
        b.block(vec3(s * 28.9, 8.6, -87.0), vec3(0.7, 0.9, 17.0), HULL, Paint::Team);
        // In the same order as the parts.
        let engine = |n: usize| tag_of(Class::Frigate, Team::Blue, Kind::Engine, if s > 0.0 { n } else { n + 1 });
        b.tag = engine(4);
        b.loft(&[ring(s * 29.0, -1.0, 5.2, 5.6, -131.5, 10), ring(s * 29.0, -1.0, 4.8, 5.2, -122.0, 10)], DARK, Paint::Plain);
        b.loft(&[ring(s * 29.0, -1.0, 4.0, 4.4, -132.0, 8), ring(s * 29.0, -1.0, 4.0, 4.4, -130.0, 8)], DARK, Paint::Engine);
        // Main engines.
        for (n, (x, y)) in [(9.0, 5.2), (9.0, -5.6)].into_iter().enumerate() {
            b.tag = engine(2 * n);
            b.loft(&[ring(s * x, y, 6.2, 5.0, -150.0, 10), ring(s * x, y, 5.6, 4.6, -138.0, 10)], DARK, Paint::Plain);
            b.loft(&[ring(s * x, y, 5.0, 4.0, -150.6, 10), ring(s * x, y, 5.0, 4.0, -149.0, 10)], DARK, Paint::Engine);
        }
        b.tag = 0;
        // Rows of windows along the walls.
        for row in 0..3 {
            for i in 0..42 {
                let z = -58.0 + i as f32 * 4.4;
                let [w, tall, _] = frigate_size(z);
                let y = [-0.6, 0.5, 0.8][row] * tall;
                if (z.abs() > 26.0) && (z > -34.0 || row > 0) && (i * 7 + row * 5) % 4 != 0 {
                    b.block(vec3(s * w, y, z), vec3(0.35, 0.5, 1.0), [1.0, 0.86, 0.6], Paint::Light);
                }
            }
        }
    });
    // What the turrets stand on. Each reaches down into the hull.
    for (mounts, r) in [(&mounts(Model::Slim).heavy[..], 5.6), (&mounts(Model::Slim).flak[..], 1.7)] {
        for m in mounts {
            // Those on the roof of the bridge must not show through its ceiling.
            let inwards = if m.below { 9.0 } else if m.pos.y > 50.0 { -0.2 } else { -9.0 };
            b.loft(&[disc(m.pos, r), disc(m.pos + vec3(0.0, inwards, 0.0), r * 1.15)], HULL, Paint::Plain);
        }
    }
    // Machinery scattered over the hull breaks up the large flat faces.
    for _ in 0..190 {
        let z = rng.range(-128.0, 112.0);
        let [w, tall, high] = frigate_size(z);
        let half = vec3(rng.range(0.8, 3.5), rng.range(0.4, 1.3), rng.range(1.0, 6.0));
        let shade = rng.range(0.6, 1.15);
        let side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let (at, half) = if rng.unit() < 0.65 {
            (vec3(rng.range(-0.5, 0.5) * w, side * (high - 0.3), z), half)
        } else {
            (vec3(side * (w - 0.3), rng.range(-0.85, 0.3) * tall, z), vec3(half.y, half.x * 0.6, half.z))
        };
        // Nothing hangs over the edge of the tunnel.
        if at.x.abs() < 0.9 * w || z.abs() - half.z > 26.0 {
            b.block(at, half, HULL.map(|c| c * shade), Paint::Plain);
        }
    }
    hangars(&mut b, Model::Slim);
    b.out
}

/// A ring around a frigate's black hole, 1 metre in radius, flat across the
/// ship's axis.
pub fn core_ring() -> Vec<Vertex> {
    const PARTS: usize = 48;
    let mut b = Builder { tag: ALL, ..Builder::default() };
    let place = |k: f32, r: f32, z: f32| {
        let a = k / PARTS as f32 * std::f32::consts::TAU;
        vec3(a.cos() * r, a.sin() * r, z)
    };
    let slice = |k: f32, inner: f32, outer: f32, half: f32| vec![place(k, inner, -half), place(k, outer, -half * 0.7), place(k, outer, half * 0.7), place(k, inner, half)];
    for i in 0..PARTS {
        let k = i as f32;
        // Plates with a groove between them, on a thinner hoop.
        let paint = if i % 12 < 2 { Paint::Team } else { Paint::Plain };
        let color = if i % 2 == 0 { PALE } else { HULL };
        b.loft(&[slice(k + 0.08, 0.93, 1.0, 0.055), slice(k + 0.92, 0.93, 1.0, 0.055)], color, paint);
        b.loft(&[slice(k, 0.945, 0.985, 0.035), slice(k + 1.0, 0.945, 0.985, 0.035)], DARK, Paint::Plain);
        // A bright thread on the inside.
        b.loft(&[slice(k, 0.92, 0.935, 0.012), slice(k + 1.0, 0.92, 0.935, 0.012)], DARK, Paint::Engine);
        if i % 12 == 6 {
            b.loft(&[slice(k - 0.6, 0.90, 1.035, 0.085), slice(k + 1.6, 0.90, 1.035, 0.085)], DARK, Paint::Plain);
        }
    }
    wrecks(&mut b.out);
    b.out
}

const SLICES: usize = 56;
const SIDES: usize = 40;

/// A frigate's shield: a skin that follows its shape from close by.
pub struct Shield {
    /// From stern to bow.
    ends: [f32; 2],
    /// Distance from the ship's axis, for each slice along it and each
    /// direction around it.
    reach: Vec<[f32; SIDES]>,
}

impl Shield {
    pub fn new(model: Model) -> Shield {
        let (ship, k) = (frigates::big_ship(model), model.scale());
        let ends = if model.mother() { [-806.0, 806.0] } else { [-174.0, 170.0] };
        let frigate_top = ship.bridge.y + 5.0;
        let mut reach = vec![[0.0f32; SIDES]; SLICES];
        let mut cover = |p: Vec3| {
            // The mast would only make a spike.
            if p.y < frigate_top {
                let (slice, side) = Self::cell(ends, p);
                let r = &mut reach[slice.round() as usize][side.round() as usize % SIDES];
                *r = r.max(p.x.hypot(p.y));
            }
        };
        for t in ship.hull.chunks(3).filter(|t| t[0].kind as u32 & wreck::WRECK == 0 && (t[0].kind as u32) < pieces::ZONE) {
            let [a, b, c] = [0, 1, 2].map(|i| vec3(t[i].pos[0], t[i].pos[1], t[i].pos[2]));
            let steps = ((b - a).length().max((c - a).length()).max((c - b).length()) / (2.0 * k)).ceil().max(1.0) as usize;
            for i in 0..=steps {
                for j in 0..=steps - i {
                    cover(a + (b - a) * (i as f32 / steps as f32) + (c - a) * (j as f32 / steps as f32));
                }
            }
        }
        // Room for the turrets, wherever they turn.
        for (mounts, wide, high) in [(&mounts(model).heavy[..], 9.0, 7.0), (&mounts(model).flak[..], 3.0, 3.5)] {
            for m in mounts {
                let up = if m.below { -high } else { high };
                for (spot, k) in m.spots().flat_map(|s| (0..24).map(move |k| (s, k))) {
                    let a = k as f32 / 24.0 * std::f32::consts::TAU;
                    cover(m.pos + spot + vec3(a.cos() * wide, up, a.sin() * wide) * m.size);
                }
            }
        }
        // Spread the bumps to their neighbours, then smooth them.
        let near = |r: &Vec<[f32; SIDES]>, i: usize, j: usize| -> [f32; 9] {
            std::array::from_fn(|k| {
                let slice = (i + k / 3).saturating_sub(1).min(SLICES - 1);
                r[slice][(j + SIDES + k % 3 - 1) % SIDES]
            })
        };
        for pass in 0..4 {
            let old = reach.clone();
            for (i, slice) in reach.iter_mut().enumerate() {
                for (j, r) in slice.iter_mut().enumerate() {
                    let n = near(&old, i, j);
                    *r = if pass == 0 { n.into_iter().fold(0.0, f32::max) } else { n.iter().sum::<f32>() / 9.0 };
                }
            }
        }
        reach.iter_mut().flatten().for_each(|r| *r += 2.5 * k);
        Shield { ends, reach }
    }

    /// Slice and side of a point, not rounded.
    fn cell([stern, bow]: [f32; 2], p: Vec3) -> (f32, f32) {
        let slice = ((p.z - stern) / (bow - stern)).clamp(0.0, 1.0) * (SLICES - 1) as f32;
        (slice, (p.y.atan2(p.x) / std::f32::consts::TAU).rem_euclid(1.0) * SIDES as f32)
    }

    fn point(&self, slice: usize, side: usize) -> Vec3 {
        let a = (side % SIDES) as f32 / SIDES as f32 * std::f32::consts::TAU;
        let r = self.reach[slice][side % SIDES];
        vec3(a.cos() * r, a.sin() * r, self.ends[0] + (self.ends[1] - self.ends[0]) * slice as f32 / (SLICES - 1) as f32)
    }

    /// The point of the shield nearest to an impact, both in the ship's axes.
    pub fn touch(&self, p: Vec3) -> Vec3 {
        let (slice, side) = Self::cell(self.ends, p);
        self.point(slice.round() as usize, side.round() as usize)
    }

    pub fn mesh(&self) -> Vec<Vertex> {
        let vertex = |i: usize, j: usize| {
            let along = self.point((i + 1).min(SLICES - 1), j) - self.point(i.saturating_sub(1), j);
            let around = self.point(i, j + 1) - self.point(i, j + SIDES - 1);
            let n = around.cross(along).normalized_or(Vec3::FORWARD);
            let p = self.point(i, j);
            Vertex { pos: [p.x, p.y, p.z], normal: [n.x, n.y, n.z], color: [1.0; 3], kind: Paint::Team as i32 as f32 }
        };
        let mut out = Vec::new();
        for i in 0..SLICES - 1 {
            for j in 0..SIDES {
                let [a, b, c, d] = [vertex(i, j), vertex(i, j + 1), vertex(i + 1, j + 1), vertex(i + 1, j)];
                out.extend([a, b, c, a, c, d]);
            }
        }
        for (i, z) in [(0, self.ends[0] - 3.0), (SLICES - 1, self.ends[1] + 6.0)] {
            let tip = Vertex { pos: [0.0, 0.0, z], normal: [0.0, 0.0, z.signum()], color: [1.0; 3], kind: Paint::Team as i32 as f32 };
            for j in 0..SIDES {
                out.extend([vertex(i, j), vertex(i, j + 1), tip]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shield_follows_the_ship() {
        for team in [Team::Blue, Team::Red] {
            let s = Shield::new(Model::of(Class::Frigate, team));
            let r = |x: f32, y: f32, z: f32| { let p = s.touch(vec3(x, y, z)); p.x.hypot(p.y) };
            let tower = frigates::big_ship(Model::of(Class::Frigate, team)).bridge.z;
            // Wide over the flanks, high over the tower, and thin under it.
            println!("side {:.0}, tower {:.0}, belly {:.0}", r(1.0, 0.0, -90.0), r(0.0, 1.0, tower), r(0.0, -1.0, tower));
            assert!(r(1.0, 0.0, -90.0) > 32.0 && r(0.0, 1.0, tower) > 48.0 && r(0.0, -1.0, tower) < 28.0);
            // Hardly any of the hull sticks out.
            let hull = &frigates::big_ship(Model::of(Class::Frigate, team)).hull;
            let out = hull.iter().filter(|v| v.pos[1] < frigates::big_ship(Model::of(Class::Frigate, team)).bridge.y + 5.0 && v.pos[0].hypot(v.pos[1]) > r(v.pos[0], v.pos[1], v.pos[2]) + 1.0).count();
            assert!(out * 100 < hull.len(), "{out} of {}", hull.len());
        }
    }

    #[test]
    fn shapes_fit_the_sizes_used_for_hits() {
        for (mesh, reach) in [(fighter(), 10.0), (frigates::big_ship(Model::Slim).hull.clone(), 176.0), (frigates::big_ship(Model::Fork).hull.clone(), 176.0), (frigates::big_ship(Model::BlueMother).hull.clone(), 860.0), (frigates::big_ship(Model::RedMother).hull.clone(), 860.0)] {
            assert!(mesh.len() > 300 && mesh.len().is_multiple_of(3));
            let far = mesh.iter().map(|v| vec3(v.pos[0], v.pos[1], v.pos[2]).length()).fold(0.0, f32::max);
            assert!(far > reach * 0.8 && far < reach, "{far}");
        }
    }
}
