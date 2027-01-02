//! What the frigates of each team look like.

use std::sync::LazyLock;

use super::*;
use super::pieces::open_zones;
use battle_core::math::Quat;
use battle_core::parts::MOTHER_BRIDGE;
use battle_core::sim::{Class, Team};

pub struct Frigate {
    pub hull: Vec<Vertex>,
    /// Size of its black hole at rest. It is in the middle of the ship.
    pub core: f32,
    /// The rings around it: size, which way they face, and what they turn around.
    pub rings: [(f32, Vec3, Vec3); 2],
    pub engines: Vec<(Vec3, f32)>,
    /// Where one stands on the bridge.
    pub bridge: Vec3,
}

const X: Vec3 = vec3(1.0, 0.0, 0.0);
const Y: Vec3 = vec3(0.0, 1.0, 0.0);
const Z: Vec3 = vec3(0.0, 0.0, 1.0);

pub fn big_ship(model: Model) -> &'static Frigate {
    static ALL: LazyLock<[Frigate; 4]> = LazyLock::new(|| {
        Model::ALL.map(|model| {
            let mut f = match model {
                Model::Slim => slim(),
                Model::Fork => fork(),
                _ => mothers::mother(model),
            };
            wrecks(&mut f.hull);
            if concepts::wanted().is_none() || !model.mother() {
                open_zones(&mut f.hull, model);
            }
            f
        })
    });
    &ALL[model as usize]
}

/// Slender, with the black hole in a tunnel from side to side.
fn slim() -> Frigate {
    let engine = |x: f32, y: f32, z: f32, size: f32| (vec3(x, y, z), size);
    Frigate {
        hull: slim_hull(),
        core: 5.0,
        rings: [(16.8, X, X), (12.6, Z, vec3(0.0, 0.97, 0.243))],
        engines: vec![
            engine(9.0, 5.2, -151.0, 9.0),
            engine(-9.0, 5.2, -151.0, 9.0),
            engine(9.0, -5.6, -151.0, 9.0),
            engine(-9.0, -5.6, -151.0, 9.0),
            engine(29.0, -1.0, -130.0, 7.0),
            engine(-29.0, -1.0, -130.0, 7.0),
        ],
        bridge: eye(Model::Slim),
    }
}

/// Two long prongs, with the black hole in the open between them.
fn fork() -> Frigate {
    // Drawn with the black hole ahead of the middle, then moved back.
    const AHEAD: f32 = 26.0;
    let mut b = Builder::default();
    let mut engines = Vec::new();
    let body = Body {
        keys: &[(-140.0, [22.0, 10.0, 9.0]), (-105.0, [33.0, 17.0, 14.0]), (-60.0, [38.0, 19.0, 15.0]), (-24.0, [36.0, 15.0, 13.0]), (-20.0, [35.0, 14.0, 12.0])],
        edge: 3.2,
        tunnel: (-80.0, 0.0),
        detail: [2, 14, 9],
        color: HULL,
    };
    body.add(&mut b);
    body.machinery(&mut b, 200, 0.0, 12);
    b.both_sides(|b, s| {
        let path = [(-50.0, 27.0, 11.0, 14.0), (-20.0, 31.0, 11.0, 14.0), (0.0, 36.0, 9.5, 13.5), (20.0, 39.0, 9.0, 13.0), (45.0, 38.0, 8.6, 12.0), (75.0, 33.0, 8.0, 10.0), (110.0, 26.0, 6.5, 7.5), (145.0, 20.0, 4.0, 4.5), (168.0, 17.0, 1.0, 1.4)];
        let cuts: Vec<_> = path.iter().map(|&(z, x, w, h)| [(-1.0, -0.4), (-0.4, -1.0), (0.5, -1.0), (1.0, -0.5), (1.0, 0.5), (0.5, 1.0), (-0.4, 1.0), (-1.0, 0.4)].map(|(a, c)| vec3(s * (x + a * w), c * h, z)).to_vec()).collect();
        b.loft(&cuts, HULL, Paint::Plain);
        // Emitters along the inside, and light on the outside.
        for &(z, x, w, _) in &path[2..7] {
            b.block(vec3(s * (x - w), 0.0, z), vec3(0.8, 2.6, 4.0), DARK, Paint::Engine);
        }
        for i in 0..26 {
            let z = 4.0 + i as f32 * 4.2;
            let k = path.iter().position(|p| p.0 >= z).unwrap_or(1).max(1);
            let t = (z - path[k - 1].0) / (path[k].0 - path[k - 1].0);
            let x = |p: (f32, f32, f32, f32)| p.1 + p.2;
            if i % 4 != 1 {
                b.block(vec3(s * (x(path[k - 1]) + (x(path[k]) - x(path[k - 1])) * t), 2.5, z), vec3(0.4, 0.5, 1.0), [1.0, 0.86, 0.6], Paint::Light);
            }
        }
        b.loft(&[rect(s * 26.0, 7.2, 5.0, 1.2, 100.0), rect(s * 24.0, 5.8, 4.0, 1.2, 114.0)], HULL, Paint::Team);
    });
    b.tag = tag_of(Class::Frigate, Team::Red, Kind::Drive, 0);
    hoop(&mut b, vec3(0.0, 0.0, -20.0), Z, [8.0, 11.0, 2.0], DARK, Paint::Plain, 48);
    hoop(&mut b, vec3(0.0, 0.0, -20.0), Z, [0.5, 7.5, 1.0], DARK, Paint::Engine, 48);
    b.tag = 0;
    body.windows(&mut b, (-116.0, -28.0), &[0.3, 0.5], 0.0);
    for (n, (x, y)) in [(-11.0, 0.0), (11.0, 0.0), (0.0, 0.0), (-26.0, 0.0), (26.0, 0.0)].into_iter().enumerate() {
        b.tag = tag_of(Class::Frigate, Team::Red, Kind::Engine, n);
        nozzle(&mut b, &mut engines, vec3(x, y, if x.abs() > 20.0 { -122.0 } else { -146.0 }), 4.8);
    }
    b.tag = 0;
    let mounts = mounts(Model::Fork);
    for (list, r, deep) in [(&mounts.heavy[..], 5.6, 7.0), (&mounts.flak[..], 1.7, 6.0)] {
        for m in list {
            let foot = m.pos + Z * AHEAD;
            // Those on the roof of the bridge must not show through its ceiling.
            let inwards = if m.below { deep } else if m.pos.y > 44.0 { -0.2 } else { -deep };
            b.loft(&[disc(foot, r), disc(foot + Y * inwards, r * 1.12)], PALE, Paint::Plain);
        }
    }
    b.out.iter_mut().for_each(|v| v.pos[2] -= AHEAD);
    hangars(&mut b, Model::Fork);
    tower(&mut b, Model::Fork, 13.0);
    engines.iter_mut().for_each(|e| e.0.z -= AHEAD);
    Frigate { hull: b.out, core: 7.0, rings: [(24.0, Y, Y), (17.0, Y, X)], engines, bridge: eye(Model::Fork) }
}

/// A hull, with a round tunnel through it from top to bottom if wanted. Its cuts
/// are rounded boxes, the squarer the higher `edge` is.
pub(super) struct Body<'a> {
    /// Where along the ship, half the width, then the height above and below.
    pub(super) keys: &'a [(f32, [f32; 3])],
    pub(super) edge: f32,
    /// How far along the ship the tunnel is, and its size.
    pub(super) tunnel: (f32, f32),
    /// How many cuts: along the tunnel, along each end, and points in a corner.
    pub(super) detail: [usize; 3],
    pub(super) color: [f32; 3],
}

impl Body<'_> {
    pub(super) fn size(&self, z: f32) -> [f32; 3] {
        let k = self.keys;
        let i = k.iter().position(|k| k.0 >= z).unwrap_or(k.len() - 1).max(1);
        let t = ((z - k[i - 1].0) / (k[i].0 - k[i - 1].0)).clamp(0.0, 1.0);
        // Smooth curves through the keys.
        let slope = |i: usize, c: usize| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(k.len() - 1));
            (k[b].1[c] - k[a].1[c]) / (k[b].0 - k[a].0)
        };
        std::array::from_fn(|c| {
            let (a, b, d) = (k[i - 1].1[c], k[i].1[c], k[i].0 - k[i - 1].0);
            let (t2, t3) = (t * t, t * t * t);
            let v = a * (2.0 * t3 - 3.0 * t2 + 1.0) + slope(i - 1, c) * d * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) + slope(i, c) * d * (t3 - t2);
            v.max(0.05)
        })
    }
    /// The other half-size of a cut, `share` of the way along the first one.
    fn at(&self, share: f32) -> f32 {
        (1.0 - share.abs().min(1.0).powf(self.edge)).max(0.0).powf(1.0 / self.edge)
    }
    /// A point on the wall, at a share of the height above (or below) the middle.
    pub(super) fn side(&self, z: f32, share: f32, s: f32) -> Vec3 {
        let [w, up, down] = self.size(z);
        vec3(s * w * self.at(share), if share > 0.0 { share * up } else { share * down }, z)
    }
    pub(super) fn top(&self, z: f32, share: f32) -> Vec3 {
        let [w, up, _] = self.size(z);
        vec3(share * w, up * self.at(share), z)
    }
    pub(super) fn add(&self, b: &mut Builder) {
        let [round, long, steps] = self.detail;
        let (first, last) = (self.keys[0].0, self.keys[self.keys.len() - 1].0);
        let (middle, r) = self.tunnel;
        // One half of a cut, from the tunnel outwards.
        let half = |z: f32, sign: f32| -> Vec<Vec3> {
            let from = (r * r - (z - middle).powi(2)).max(0.0).sqrt();
            let [w, up, down] = self.size(z);
            let mut out = Vec::new();
            for flip in [1.0, -1.0] {
                for i in 0..=steps {
                    let i = if flip > 0.0 { i } else { steps - i };
                    let share = (i as f32 / steps as f32 * std::f32::consts::FRAC_PI_2).sin();
                    let a = from + (w - from) * share;
                    let other = self.at(a / w) * flip;
                    out.push(vec3(sign * a, other * if other > 0.0 { up } else { down }, z));
                }
            }
            out
        };
        let mut cuts: Vec<f32> = (0..=round).map(|i| middle - (i as f32 / round as f32 * std::f32::consts::PI).cos() * r).collect();
        for i in 1..=long {
            let t = i as f32 / long as f32;
            cuts.push(middle + r + (last - middle - r) * t);
            cuts.push(middle - r + (first - middle + r) * t);
        }
        cuts.sort_by(f32::total_cmp);
        for sign in [1.0, -1.0] {
            let rings: Vec<_> = cuts.iter().map(|&z| half(z, sign)).collect();
            b.loft(&rings, self.color, Paint::Plain);
        }
    }
    fn windows(&self, b: &mut Builder, (from, to): (f32, f32), shares: &[f32], clear: f32) {
        for (row, &share) in shares.iter().enumerate() {
            for i in 0..((to - from) / 4.2) as usize {
                let z = from + i as f32 * 4.2;
                if z.abs() > clear && (i * 7 + row * 5) % 4 != 0 {
                    b.both_sides(|b, s| b.block(self.side(z, share, s), vec3(0.4, 0.45, 0.9), [1.0, 0.86, 0.6], Paint::Light));
                }
            }
        }
    }
    fn machinery(&self, b: &mut Builder, count: usize, clear: f32, seed: u64) {
        let mut rng = Rng::new(seed);
        for _ in 0..count {
            let z = rng.range(self.keys[0].0 + 12.0, self.keys[self.keys.len() - 1].0 - 45.0);
            let (long, wide) = (rng.range(1.0, 5.5), rng.range(0.8, 2.6));
            let shade = rng.range(0.55, 1.15);
            if z.abs() - long < clear {
                continue;
            }
            let color = self.color.map(|c| c * shade);
            if rng.unit() < 0.6 {
                let p = self.top(z, rng.range(-0.6, 0.6));
                b.block(p, vec3(wide, 0.8, long), color, Paint::Plain);
            } else {
                let p = self.side(z, rng.range(-0.6, 0.6), if rng.unit() < 0.5 { 1.0 } else { -1.0 });
                b.block(p, vec3(0.7, wide * 0.6, long), color, Paint::Plain);
            }
        }
    }
}

/// A hoop around `axis`: its inside, its outside, and half its length.
pub(super) fn hoop(b: &mut Builder, at: Vec3, axis: Vec3, [inner, outer, half]: [f32; 3], color: [f32; 3], paint: Paint, parts: usize) {
    let u = if axis.y.abs() > 0.5 { X } else { Y };
    let v = axis.cross(u);
    let cut = |i: usize| {
        let a = i as f32 / parts as f32 * std::f32::consts::TAU;
        let out = u * a.cos() + v * a.sin();
        vec![at + out * inner - axis * half, at + out * outer - axis * half, at + out * outer + axis * half, at + out * inner + axis * half]
    };
    for i in 0..parts {
        b.loft(&[cut(i), cut(i + 1)], color, paint);
    }
}
fn nozzle(b: &mut Builder, engines: &mut Vec<(Vec3, f32)>, at: Vec3, r: f32) {
    b.loft(&[ring(at.x, at.y, r * 1.2, r * 1.2, at.z, 12), ring(at.x, at.y, r * 0.95, r * 0.95, at.z + 14.0, 12)], DARK, Paint::Plain);
    b.loft(&[ring(at.x, at.y, r, r, at.z - 0.6, 12), ring(at.x, at.y, r, r, at.z + 1.0, 12)], DARK, Paint::Engine);
    engines.push((at - Z, r * 1.7));
}
/// Where one stands on the bridge: high enough to see over the whole ship.
pub(super) fn eye(model: Model) -> Vec3 {
    floor(model) + bridge::EYE
}
/// The floor of the bridge, below that.
pub fn floor(model: Model) -> Vec3 {
    match model {
        Model::BlueMother | Model::RedMother => MOTHER_BRIDGE,
        Model::Slim => vec3(0.0, 50.0, -80.0),
        Model::Fork => vec3(0.0, 44.0, -110.0),
    }
}

/// A tower with the bridge across its top. `foot` is a height inside the hull.
pub(super) fn tower(b: &mut Builder, model: Model, foot: f32) {
    let Vec3 { y, z, .. } = floor(model);
    let slab = |up: f32, w: f32, back: f32, front: f32| vec![vec3(-w, up, z + back), vec3(w, up, z + back), vec3(w * 0.92, up, z + front), vec3(-w * 0.92, up, z + front)];
    let step = foot + (y - foot) * 0.42;
    b.loft(&[slab(foot, 12.0, -30.0, 22.0), slab(step, 9.0, -22.0, 13.0)], PALE, Paint::Plain);
    b.loft(&[slab(step, 7.6, -18.0, 10.5), slab(y - 3.0, 6.0, -12.0, 7.0)], HULL, Paint::Plain);
    b.both_sides(|b, s| {
        for i in 0..4 {
            let up = step + 2.0 + i as f32 * (y - step - 6.0) / 4.0;
            for k in 0..4 {
                if (i * 3 + k) % 4 != 1 {
                    b.block(vec3(s * (7.45 - i as f32 * 0.34), up, z - 9.0 + k as f32 * 3.6), vec3(0.3, 0.35, 0.8), [1.0, 0.86, 0.6], Paint::Light);
                }
            }
        }
        b.block(vec3(s * 9.6, foot + (step - foot) * 0.6, z - 6.0), vec3(1.2, 1.4, 8.0), HULL, Paint::Team);
    });
    b.tag = wreck::BRIDGE + tag_of(model.class(), model.team(), Kind::Bridge, 0);
    b.loft(&[slab(y - 3.0, 6.4, -13.0, 7.2), slab(y - 2.0, 8.6, -14.0, 7.8)], PALE, Paint::Plain);
    // Glass all around, from under the floor to the roof, behind a thin frame.
    b.loft(&[slab(y - 2.0, 8.4, -5.0, 7.6), slab(y - 0.1, 11.9, -5.0, 11.2)], GLASS, Paint::Plain);
    b.loft(&[slab(y - 0.1, 12.1, -5.0, 11.5), slab(y + 0.15, 12.1, -5.0, 11.5)], HULL, Paint::Team);
    b.loft(&[slab(y + 0.15, 11.9, -5.0, 11.2), slab(y + 4.4, 11.2, -5.0, 9.4)], GLASS, Paint::Plain);
    // The back is closed.
    b.loft(&[slab(y - 2.0, 9.0, -14.0, -4.6), slab(y - 0.4, 12.4, -14.0, -4.6), slab(y + 4.4, 12.2, -14.0, -4.6)], PALE, Paint::Plain);
    b.loft(&[slab(y + 4.4, 12.6, -14.0, 10.8), slab(y + 5.2, 12.4, -14.0, 10.2), slab(y + 6.4, 9.0, -12.0, 5.0)], PALE, Paint::Plain);
    for i in 0..5 {
        let x = (i as f32 - 2.0) * 4.4;
        b.loft(&[rect(x, y + 1.5, 1.25, 0.35, z + 11.1), rect(x, y + 1.5, 1.25, 0.35, z + 11.25)], [1.0, 0.86, 0.6], Paint::Light);
        b.loft(&[rect(x + 2.2, y + 2.3, 0.12, 2.1, z + 9.6), rect(x + 2.2, y + 2.3, 0.12, 2.1, z + 11.1)], HULL, Paint::Plain);
    }
    b.both_sides(|b, s| {
        for i in 0..3 {
            b.block(vec3(s * 11.75, y + 1.5, z - 2.0 + i as f32 * 3.6), vec3(0.25, 0.35, 1.2), [1.0, 0.86, 0.6], Paint::Light);
        }
        b.block(vec3(s * 12.35, y + 2.0, z - 9.3), vec3(0.3, 1.2, 4.0), HULL, Paint::Team);
        // Sensors on the roof.
        b.loft(&[disc(vec3(s * 3.4, y + 6.2, z - 8.0), 1.5), disc(vec3(s * 3.4, y + 7.4, z - 8.0), 1.1), disc(vec3(s * 3.4, y + 8.0, z - 8.0), 0.3)], PALE, Paint::Plain);
    });
    b.block(vec3(0.0, y + 9.0, z - 8.0), vec3(0.25, 3.4, 0.25), DARK, Paint::Plain);
    b.block(vec3(0.0, y + 10.4, z - 8.0), vec3(1.6, 0.15, 0.15), DARK, Paint::Plain);
    b.tag = 0;
}

/// Turns a ring, made to face the bow, to face another way.
pub fn facing(axis: Vec3) -> Quat {
    let quarter = std::f32::consts::FRAC_PI_2;
    if axis.x > 0.5 { Quat::from_axis_angle(Y, quarter) } else if axis.y > 0.5 { Quat::from_axis_angle(X, quarter) } else { Quat::IDENTITY }
}
