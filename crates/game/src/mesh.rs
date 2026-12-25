//! Ship shapes, built from code. Units are metres; ships point towards +Z.

use battle_core::math::{Rng, Vec3, vec3};
use battle_core::guns::{FLAK_MOUNTS, FLAK_PIVOT, HEAVY_MOUNTS};
use bytemuck::{Pod, Zeroable};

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
}

/// A black hole that a ship carries.
pub struct Core {
    pub at: Vec3,
    /// Of its shadow: what looks black.
    pub radius: f32,
}
/// Drives a frigate, in place of engines. Also in `ship_vertex`.
pub const FRIGATE_CORE: Core = Core { at: vec3(0.0, 0.0, -128.0), radius: 10.0 };
/// On the back of a fighter, for its rushes.
pub const FIGHTER_CORE: Core = Core { at: vec3(0.0, 1.72, -3.3), radius: 0.19 };

const HULL: [f32; 3] = [0.42, 0.44, 0.48];
const DARK: [f32; 3] = [0.10, 0.11, 0.13];
const PALE: [f32; 3] = [0.62, 0.64, 0.67];
const GLASS: [f32; 3] = [0.03, 0.05, 0.08];

#[derive(Default)]
struct Builder {
    out: Vec<Vertex>,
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
            self.out.push(Vertex { pos: [v.x, v.y, v.z], normal: [n.x, n.y, n.z], color, kind: paint as i32 as f32 });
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
    /// Curved branches around `centre`, which hold a black hole. `path` gives,
    /// from their foot to their tip: distance along `axis`, distance from it,
    /// and half-width. `first` turns them all, in shares of the gap between two.
    fn branches(&mut self, centre: Vec3, axis: Vec3, (count, first): (usize, f32), path: &[(f32, f32, f32)]) {
        let across = axis.cross(vec3(0.0, 0.0, 1.0)).normalized_or(vec3(1.0, 0.0, 0.0));
        let up = axis.cross(across);
        for i in 0..count {
            let a = (i as f32 + first) / count as f32 * std::f32::consts::TAU;
            let (out, side) = (across * a.cos() + up * a.sin(), up * a.cos() - across * a.sin());
            let point = |k: usize| centre + axis * path[k].0 + out * path[k].1;
            let rings: Vec<Vec<Vec3>> = (0..path.len())
                .map(|k| {
                    let along = (point((k + 1).min(path.len() - 1)) - point(k.saturating_sub(1))).normalized_or(axis);
                    let (w, thick) = (side * path[k].2, along.cross(side) * (path[k].2 * 0.7));
                    let p = point(k);
                    vec![p - w - thick, p + w - thick, p + w * 0.6 + thick, p - w * 0.6 + thick]
                })
                .collect();
            let n = path.len();
            self.loft(&rings[..n - 1], HULL, Paint::Plain);
            self.loft(&rings[n - 2..], HULL, Paint::Team);
            // Emitters, turned to the hole.
            for k in 1..n - 1 {
                let (p, w) = (point(k), path[k].2);
                let inwards = (centre - p).normalized_or(axis);
                let face = |d: f32, s: f32| {
                    let c = p + inwards * d;
                    let fore = side.cross(inwards);
                    vec![c - side * s - fore * s, c + side * s - fore * s, c + side * s + fore * s, c - side * s + fore * s]
                };
                self.loft(&[face(w * 0.4, w * 0.55), face(w * 1.1, w * 0.35)], DARK, Paint::Engine);
            }
        }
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
    let mut heavy = Builder::default();
    heavy.loft(&[disc(Vec3::ZERO, 4.2), disc(vec3(0.0, 0.9, 0.0), 4.2)], DARK, Paint::Plain);
    // An armoured house: sloped front, overhanging back.
    let slab = |w: f32, front: f32, back: f32, y: f32| vec![vec3(-w, y, back), vec3(w, y, back), vec3(w * 0.8, y, front), vec3(-w * 0.8, y, front)];
    heavy.loft(&[slab(4.4, 5.2, -5.6, 0.9), slab(4.4, 5.0, -5.8, 2.6)], PALE, Paint::Plain);
    heavy.loft(&[slab(4.4, 5.0, -5.8, 2.6), slab(3.5, 2.6, -5.0, 4.6)], PALE, Paint::Plain);
    heavy.block(vec3(0.0, 4.7, -2.6), vec3(2.6, 0.2, 1.0), HULL, Paint::Team);
    heavy.both_sides(|b, s| b.block(vec3(s * 4.5, 3.4, -2.0), vec3(0.7, 0.5, 0.5), DARK, Paint::Plain));

    let mut barrels = Builder::default();
    barrels.both_sides(|b, s| {
        let x = s * 1.7;
        b.loft(&[ring(x, 0.0, 1.05, 1.05, 2.0, 8), ring(x, 0.0, 0.95, 0.95, 6.8, 8)], HULL, Paint::Plain);
        b.loft(&[ring(x, 0.0, 0.7, 0.7, 6.8, 8), ring(x, 0.0, 0.52, 0.52, 15.4, 8)], DARK, Paint::Plain);
        b.loft(&[ring(x, 0.0, 0.78, 0.78, 15.4, 8), ring(x, 0.0, 0.78, 0.78, 17.0, 8)], DARK, Paint::Plain);
    });

    let mut flak = Builder::default();
    flak.loft(&[disc(Vec3::ZERO, 1.6), disc(vec3(0.0, 0.5, 0.0), 1.5)], DARK, Paint::Plain);
    flak.both_sides(|b, s| b.block(vec3(s * 1.25, FLAK_PIVOT * 0.8, 0.0), vec3(0.3, 1.1, 0.9), PALE, Paint::Plain));
    flak.block(vec3(0.0, 1.0, -1.1), vec3(1.0, 0.7, 0.3), HULL, Paint::Team);

    let mut quick = Builder::default();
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
    [heavy.out, barrels.out, flak.out, quick.out]
}

pub fn fighter() -> Vec<Vertex> {
    let mut b = Builder::default();
    b.loft(
        &[
            ring(0.0, 0.0, 1.1, 0.9, -5.5, 8),
            ring(0.0, 0.1, 1.5, 1.15, -2.5, 8),
            ring(0.0, 0.0, 1.25, 1.0, 2.0, 8),
            ring(0.0, -0.2, 0.7, 0.5, 6.0, 8),
            ring(0.0, -0.3, 0.2, 0.15, 8.6, 8),
        ],
        PALE,
        Paint::Plain,
    );
    b.loft(
        &[
            ring(0.0, 0.8, 0.45, 0.2, -1.6, 6),
            ring(0.0, 0.95, 0.65, 0.62, 0.0, 6),
            ring(0.0, 0.75, 0.55, 0.45, 1.8, 6),
            ring(0.0, 0.4, 0.3, 0.12, 3.6, 6),
        ],
        GLASS,
        Paint::Plain,
    );
    let core = FIGHTER_CORE.at;
    b.loft(&[disc(core + vec3(0.0, -0.85, 0.0), 0.44), disc(core + vec3(0.0, -0.46, 0.0), 0.34)], DARK, Paint::Plain);
    b.branches(core, vec3(0.0, 1.0, 0.0), (4, 0.5), &[(-0.52, 0.28, 0.09), (-0.27, 0.52, 0.08), (0.02, 0.60, 0.07), (0.29, 0.47, 0.055), (0.44, 0.26, 0.03)]);
    b.both_sides(|b, s| {
        // Wing: a wide root, swept back to a thin tip, with a coloured band.
        let wing = |x: f32, back: f32, front: f32, t: f32, y: f32| {
            vec![vec3(s * x, y, back), vec3(s * x, y + t, back + (front - back) * 0.4), vec3(s * x, y, front), vec3(s * x, y - t, back + (front - back) * 0.4)]
        };
        b.loft(&[wing(1.0, -4.8, 2.4, 0.35, 0.0), wing(3.2, -4.8, 0.4, 0.24, -0.25)], HULL, Paint::Plain);
        b.loft(&[wing(3.2, -4.8, 0.4, 0.26, -0.25), wing(4.6, -4.8, -0.9, 0.2, -0.42)], HULL, Paint::Team);
        b.loft(&[wing(4.6, -4.8, -0.9, 0.18, -0.42), wing(6.6, -4.9, -2.7, 0.06, -0.65)], HULL, Paint::Plain);
        // Cannon.
        b.loft(&[ring(s * 4.2, -0.6, 0.2, 0.2, -2.6, 6), ring(s * 4.2, -0.6, 0.12, 0.12, 4.4, 6)], DARK, Paint::Plain);
        // Engine and its flame.
        b.loft(
            &[ring(s * 1.9, 0.15, 0.7, 0.7, -5.9, 8), ring(s * 1.9, 0.15, 0.95, 0.95, -4.0, 8), ring(s * 1.8, 0.1, 0.55, 0.5, 0.6, 8)],
            DARK,
            Paint::Plain,
        );
        b.loft(&[ring(s * 1.9, 0.15, 0.5, 0.5, -6.0, 8), ring(s * 1.9, 0.15, 0.5, 0.5, -5.8, 8)], DARK, Paint::Engine);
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
    b.out
}

/// What the pilot sees around them. The eye is at the origin.
pub fn cockpit() -> Vec<Vertex> {
    // Unlit by the sun in real life: the ship itself would be in the way.
    const DIM: [f32; 3] = [0.022, 0.025, 0.032];
    let mut b = Builder::default();
    // Dashboard, with a hood over the instruments.
    b.loft(&[rect(0.0, -0.98, 1.5, 0.30, 0.75), rect(0.0, -0.95, 1.15, 0.27, 1.55)], DIM, Paint::Plain);
    b.loft(&[rect(0.0, -0.70, 0.46, 0.05, 1.0), rect(0.0, -0.64, 0.40, 0.05, 1.5)], DIM.map(|c| c * 1.6), Paint::Plain);
    b.block(vec3(0.0, -0.592, 1.40), vec3(0.26, 0.006, 0.02), DARK, Paint::Engine);
    b.both_sides(|b, s| {
        for i in 0..4 {
            let lamp = if i == 2 { [1.0, 0.45, 0.1] } else { [0.15, 0.6, 0.9] };
            b.block(vec3(s * (0.62 + i as f32 * 0.09), -0.665, 1.42), vec3(0.022, 0.012, 0.03), lamp, Paint::Light);
        }
        // Canopy frame: a post on each side, meeting at the top.
        let post = |x: f32, y: f32, z: f32, w: f32| rect(s * x, y, w, w, z);
        b.loft(&[post(1.30, -0.80, 1.05, 0.055), post(1.16, 0.10, 1.25, 0.04)], DIM.map(|c| c * 1.8), Paint::Plain);
        b.loft(&[post(1.16, 0.10, 1.25, 0.04), post(0.72, 0.80, 1.35, 0.04)], DIM.map(|c| c * 1.8), Paint::Plain);
        b.loft(&[post(0.72, 0.80, 1.35, 0.04), post(0.0, 1.02, 1.40, 0.04)], DIM.map(|c| c * 1.8), Paint::Plain);
        // Side rail.
        b.loft(&[rect(s * 1.5, -0.82, 0.16, 0.14, 0.3), rect(s * 1.32, -0.84, 0.10, 0.10, 1.2)], DIM, Paint::Plain);
    });
    b.out
}

pub fn frigate() -> Vec<Vertex> {
    let mut b = Builder::default();
    let mut rng = Rng::new(77);
    // Main hull: six-sided, widest at the back third.
    let hull = |w: f32, h: f32, z: f32| {
        vec![vec3(-w, 0.0, z), vec3(-w * 0.55, -h, z), vec3(w * 0.55, -h, z), vec3(w, 0.0, z), vec3(w * 0.6, h, z), vec3(-w * 0.6, h, z)]
    };
    b.loft(
        &[hull(17.0, 12.0, -98.0), hull(25.0, 17.0, -90.0), hull(32.0, 19.0, -72.0), hull(30.0, 18.0, -20.0), hull(21.0, 14.0, 70.0), hull(12.0, 9.0, 130.0), hull(4.0, 4.0, 164.0)],
        HULL,
        Paint::Plain,
    );
    // The black hole's cage: a socket at the stern, and branches around it.
    b.loft(&[ring(0.0, 0.0, 15.0, 11.0, -97.0, 14), ring(0.0, 0.0, 19.0, 15.0, -103.0, 14)], DARK, Paint::Plain);
    b.loft(&[ring(0.0, 0.0, 9.0, 7.5, -103.0, 14), ring(0.0, 0.0, 8.0, 6.5, -104.2, 14)], DARK, Paint::Engine);
    b.branches(
        FRIGATE_CORE.at,
        vec3(0.0, 0.0, -1.0),
        (6, 0.0),
        &[(-42.0, 20.0, 5.6), (-24.0, 34.0, 5.2), (-4.0, 39.0, 4.4), (15.0, 34.0, 3.6), (29.0, 23.0, 2.6), (37.0, 13.0, 1.2)],
    );
    // Tower and bridge.
    b.loft(&[rect(0.0, 22.0, 12.0, 6.0, -86.0), rect(0.0, 22.0, 11.0, 6.0, -42.0), rect(0.0, 19.0, 7.0, 3.0, -20.0)], PALE, Paint::Plain);
    b.loft(&[rect(0.0, 31.0, 9.0, 4.0, -80.0), rect(0.0, 31.0, 8.0, 3.5, -56.0)], HULL, Paint::Plain);
    b.block(vec3(0.0, 31.5, -55.6), vec3(7.0, 1.0, 0.4), [1.0, 0.86, 0.6], Paint::Light);
    b.block(vec3(0.0, 40.0, -74.0), vec3(0.5, 6.0, 0.5), DARK, Paint::Plain);
    // Coloured bands across the top.
    for z in [-85.0, 20.0, 34.0] {
        b.block(vec3(0.0, if z < 0.0 { 15.5 } else { 15.0 }, z), vec3(13.0, 1.4, 4.0), HULL, Paint::Team);
    }
    b.both_sides(|b, s| {
        // Side pods, with a team stripe.
        b.loft(
            &[ring(s * 34.0, -2.0, 4.0, 5.0, -92.0, 8), ring(s * 37.0, -2.0, 8.0, 9.0, -74.0, 8), ring(s * 34.0, -2.0, 5.0, 6.0, -6.0, 8)],
            HULL,
            Paint::Plain,
        );
        b.block(vec3(s * 43.5, -2.0, -66.0), vec3(1.4, 2.4, 16.0), HULL, Paint::Team);
        // Rows of windows, following the hull inwards towards the bow.
        for row in 0..3 {
            for i in 0..34 {
                let z = -70.0 + i as f32 * 4.6;
                let w = if z < -20.0 { 30.0 + (-20.0 - z) * 0.027 } else { 30.0 - (z + 20.0) * 0.1 };
                let y = 2.5 + row as f32 * 3.6;
                let slope = y / 17.0 * 0.42;
                if (i * 7 + row * 5) % 4 != 0 {
                    b.block(vec3(s * w * (1.0 - slope), y, z), vec3(0.35, 0.5, 1.1), [1.0, 0.86, 0.6], Paint::Light);
                }
            }
        }
    });
    // What the turrets stand on. Each reaches down into the hull.
    for (mounts, r) in [(&HEAVY_MOUNTS[..], 5.6), (&FLAK_MOUNTS[..], 1.7)] {
        for m in mounts {
            let inwards = if m.below { 9.0 } else { -9.0 };
            b.loft(&[disc(m.pos, r), disc(m.pos + vec3(0.0, inwards, 0.0), r * 1.15)], HULL, Paint::Plain);
        }
    }
    // Machinery scattered over the hull breaks up the large flat faces.
    for _ in 0..130 {
        let z = rng.range(-84.0, 100.0);
        let w = if z < 0.0 { 15.0 } else { 15.0 - z * 0.08 };
        let top = rng.unit() < 0.5;
        let y = if z < -20.0 { 18.0 } else { 18.0 - (z + 20.0) * 0.05 };
        let half = vec3(rng.range(0.8, 3.5), rng.range(0.4, 1.3), rng.range(1.0, 6.0));
        let shade = rng.range(0.6, 1.15);
        b.block(vec3(rng.range(-w, w), if top { y } else { -y }, z), half, HULL.map(|c| c * shade), Paint::Plain);
    }
    b.out
}

const SLICES: usize = 56;
const SIDES: usize = 40;
const STERN: f32 = -166.0;
const BOW: f32 = 170.0;

/// A frigate's shield: a skin that follows its shape from close by.
pub struct Shield {
    /// Distance from the ship's axis, for each slice along it and each
    /// direction around it.
    reach: Vec<[f32; SIDES]>,
}

impl Shield {
    pub fn new() -> Shield {
        let mut reach = vec![[0.0f32; SIDES]; SLICES];
        let mut cover = |p: Vec3| {
            // The mast would only make a spike.
            if p.y < 37.0 {
                let (slice, side) = Self::cell(p);
                let r = &mut reach[slice.round() as usize][side.round() as usize % SIDES];
                *r = r.max(p.x.hypot(p.y));
            }
        };
        for t in frigate().chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| vec3(t[i].pos[0], t[i].pos[1], t[i].pos[2]));
            let steps = ((b - a).length().max((c - a).length()).max((c - b).length()) / 2.0).ceil().max(1.0) as usize;
            for i in 0..=steps {
                for j in 0..=steps - i {
                    cover(a + (b - a) * (i as f32 / steps as f32) + (c - a) * (j as f32 / steps as f32));
                }
            }
        }
        // Room for the turrets, wherever they turn.
        for (mounts, wide, high) in [(&HEAVY_MOUNTS[..], 9.0, 7.0), (&FLAK_MOUNTS[..], 3.0, 3.5)] {
            for m in mounts {
                let up = if m.below { -high } else { high };
                for k in 0..24 {
                    let a = k as f32 / 24.0 * std::f32::consts::TAU;
                    cover(m.pos + vec3(a.cos() * wide, up, a.sin() * wide));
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
        reach.iter_mut().flatten().for_each(|r| *r += 2.5);
        Shield { reach }
    }

    /// Slice and side of a point, not rounded.
    fn cell(p: Vec3) -> (f32, f32) {
        let slice = ((p.z - STERN) / (BOW - STERN)).clamp(0.0, 1.0) * (SLICES - 1) as f32;
        (slice, (p.y.atan2(p.x) / std::f32::consts::TAU).rem_euclid(1.0) * SIDES as f32)
    }

    fn point(&self, slice: usize, side: usize) -> Vec3 {
        let a = (side % SIDES) as f32 / SIDES as f32 * std::f32::consts::TAU;
        let r = self.reach[slice][side % SIDES];
        vec3(a.cos() * r, a.sin() * r, STERN + (BOW - STERN) * slice as f32 / (SLICES - 1) as f32)
    }

    /// The point of the shield nearest to an impact, both in the ship's axes.
    pub fn touch(&self, p: Vec3) -> Vec3 {
        let (slice, side) = Self::cell(p);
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
        for (i, z) in [(0, STERN - 3.0), (SLICES - 1, BOW + 6.0)] {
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
        let s = Shield::new();
        let r = |x: f32, y: f32, z: f32| { let p = s.touch(vec3(x, y, z)); p.x.hypot(p.y) };
        // Thin at the bow, wide over the pods, high over the tower.
        println!("bow {:.0}, side {:.0}, tower {:.0}, belly {:.0}", r(1.0, 0.0, 160.0), r(1.0, 0.0, -66.0), r(0.0, 1.0, -68.0), r(0.0, -1.0, -20.0));
        assert!(r(1.0, 0.0, 160.0) < 20.0 && r(1.0, 0.0, -66.0) > 44.0 && r(0.0, 1.0, -68.0) > 36.0 && r(0.0, -1.0, -20.0) < 32.0);
        // Hardly any of the hull sticks out.
        let hull = frigate();
        let out = hull.iter().filter(|v| v.pos[1] < 37.0 && v.pos[0].hypot(v.pos[1]) > r(v.pos[0], v.pos[1], v.pos[2]) + 1.0).count();
        assert!(out * 100 < hull.len(), "{out} of {}", hull.len());
    }

    #[test]
    fn shapes_fit_the_sizes_used_for_hits() {
        for (mesh, reach) in [(fighter(), 10.0), (frigate(), 175.0)] {
            assert!(mesh.len() > 300 && mesh.len().is_multiple_of(3));
            let far = mesh.iter().map(|v| vec3(v.pos[0], v.pos[1], v.pos[2]).length()).fold(0.0, f32::max);
            assert!(far > reach * 0.8 && far < reach, "{far}");
        }
    }
}
