//! Sketches of other frigates, to choose from. Only `--model` shows them; the
//! ones not chosen are to be deleted.

use super::*;
use battle_core::math::Quat;

pub struct Concept {
    pub hull: Vec<Vertex>,
    pub core: Core,
    /// Size, which way it faces, and what it turns around.
    pub rings: Vec<(f32, Vec3, Vec3)>,
    pub engines: Vec<(Vec3, f32)>,
    pub heavy: Vec<Vec3>,
    pub flak: Vec<Vec3>,
}

const X: Vec3 = vec3(1.0, 0.0, 0.0);
const Y: Vec3 = vec3(0.0, 1.0, 0.0);
const Z: Vec3 = vec3(0.0, 0.0, 1.0);

/// A hull with one round tunnel through it. Its cuts are rounded boxes, the
/// squarer the higher `edge` is.
struct Body<'a> {
    /// Where along the ship, half the width, then the height above and below.
    keys: &'a [(f32, [f32; 3])],
    edge: f32,
    tunnel: f32,
    /// The tunnel goes from top to bottom instead of from side to side.
    upright: bool,
    color: [f32; 3],
}

impl Body<'_> {
    fn size(&self, z: f32) -> [f32; 3] {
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
            v.max(0.5)
        })
    }
    /// The other half-size of a cut, `share` of the way along the first one.
    fn at(&self, share: f32) -> f32 {
        (1.0 - share.abs().min(1.0).powf(self.edge)).max(0.0).powf(1.0 / self.edge)
    }
    /// A point on the wall, at a share of the height above (or below) the middle.
    fn side(&self, z: f32, share: f32, s: f32) -> Vec3 {
        let [w, up, down] = self.size(z);
        vec3(s * w * self.at(share), if share > 0.0 { share * up } else { share * down }, z)
    }
    fn top(&self, z: f32, share: f32) -> Vec3 {
        let [w, up, _] = self.size(z);
        vec3(share * w, up * self.at(share), z)
    }
    fn add(&self, b: &mut Builder) {
        const STEPS: usize = 9;
        let (first, last) = (self.keys[0].0, self.keys[self.keys.len() - 1].0);
        let r = self.tunnel;
        // One half of a cut, from the tunnel outwards.
        let half = |z: f32, sign: f32| -> Vec<Vec3> {
            let from = (r * r - z * z).max(0.0).sqrt();
            let [w, up, down] = self.size(z);
            let mut out = Vec::new();
            let end = if self.upright { w } else if sign > 0.0 { up } else { down };
            for flip in [1.0, -1.0] {
                for i in 0..=STEPS {
                    let i = if flip > 0.0 { i } else { STEPS - i };
                    let share = (i as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2).sin();
                    let a = from + (end - from) * share;
                    let other = self.at(a / end) * flip;
                    out.push(if self.upright {
                        vec3(sign * a, other * if other > 0.0 { up } else { down }, z)
                    } else {
                        vec3(other * w, sign * a, z)
                    });
                }
            }
            out
        };
        let mut cuts: Vec<f32> = (0..=36).map(|i| -(i as f32 / 36.0 * std::f32::consts::PI).cos() * r).collect();
        for i in 1..=26 {
            let t = i as f32 / 26.0;
            cuts.push(r + (last - r) * t);
            cuts.push(-r + (first + r) * t);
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

/// A hoop of armour, or the lip of a tunnel, around `axis`.
fn hoop(b: &mut Builder, at: Vec3, axis: Vec3, [inner, outer, half]: [f32; 3], color: [f32; 3], paint: Paint) {
    let u = if axis.y.abs() > 0.5 { X } else { Y };
    let v = axis.cross(u);
    let cut = |i: usize| {
        let a = i as f32 / 48.0 * std::f32::consts::TAU;
        let out = u * a.cos() + v * a.sin();
        vec![at + out * inner - axis * half, at + out * outer - axis * half, at + out * outer + axis * half, at + out * inner + axis * half]
    };
    for i in 0..48 {
        b.loft(&[cut(i), cut(i + 1)], color, paint);
    }
}
/// The dark lining of a tunnel, and its lamps.
fn lamps(b: &mut Builder, axis: Vec3, r: f32, along: f32, depth: f32) {
    hoop(b, Vec3::ZERO, axis, [r - 0.4, r + 0.2, depth], DARK, Paint::Plain);
    let r = r - 0.4;
    let u = if axis.y.abs() > 0.5 { X } else { Y };
    let v = axis.cross(u);
    for i in 0..8 {
        let a = (i as f32 + 0.5) / 8.0 * std::f32::consts::TAU;
        let (out, side) = (u * a.cos() + v * a.sin(), v * a.cos() - u * a.sin());
        for s in [-1.0, 1.0] {
            let c = out * r + axis * (along * s);
            let p = |d: f32| vec![c + side * 1.6 + axis * 2.2 - out * d, c - side * 1.6 + axis * 2.2 - out * d, c - side * 1.6 - axis * 2.2 - out * d, c + side * 1.6 - axis * 2.2 - out * d];
            b.loft(&[p(0.0), p(0.5)], DARK, Paint::Engine);
        }
    }
}
fn nozzle(b: &mut Builder, engines: &mut Vec<(Vec3, f32)>, at: Vec3, r: f32) {
    b.loft(&[ring(at.x, at.y, r * 1.2, r * 1.2, at.z, 12), ring(at.x, at.y, r * 0.95, r * 0.95, at.z + 14.0, 12)], DARK, Paint::Plain);
    b.loft(&[ring(at.x, at.y, r, r, at.z - 0.6, 12), ring(at.x, at.y, r, r, at.z + 1.0, 12)], DARK, Paint::Engine);
    engines.push((at - Z, r * 1.7));
}
fn tower(b: &mut Builder, y: f32, z: f32, k: f32) {
    b.loft(&[rect(0.0, y, 10.0 * k, 7.0 * k, z - 20.0 * k), rect(0.0, y, 9.0 * k, 7.0 * k, z + 14.0 * k), rect(0.0, y - 3.0 * k, 6.0 * k, 3.0 * k, z + 30.0 * k)], PALE, Paint::Plain);
    b.loft(&[rect(0.0, y + 9.5 * k, 7.0 * k, 3.5 * k, z - 15.0 * k), rect(0.0, y + 9.5 * k, 6.5 * k, 3.0 * k, z + 6.0 * k)], HULL, Paint::Plain);
    b.block(vec3(0.0, y + 10.0 * k, z + 6.2 * k), vec3(5.6 * k, 0.9, 0.4), [1.0, 0.86, 0.6], Paint::Light);
    b.block(vec3(0.0, y + 16.0 * k, z - 8.0 * k), vec3(0.4, 5.0 * k, 0.4), DARK, Paint::Plain);
}

pub fn concept(which: usize) -> Option<Concept> {
    let mut b = Builder::default();
    let mut engines = Vec::new();
    let (heavy, flak);
    let (core, rings);
    let hole = |z: f32, radius: f32| Core { at: vec3(0.0, 0.0, z), radius };
    match which {
        // A long curve, with the tunnel melted into it.
        1 => {
            let body = Body {
                keys: &[(-138.0, [13.0, 11.0, 10.0]), (-100.0, [21.0, 18.0, 16.0]), (-45.0, [23.0, 25.0, 23.0]), (0.0, [19.0, 28.5, 26.5]), (45.0, [19.0, 23.0, 21.0]), (100.0, [13.0, 13.0, 12.0]), (140.0, [7.0, 6.5, 6.0]), (166.0, [1.5, 1.5, 1.5])],
                edge: 2.3,
                tunnel: 20.0,
                upright: false,
                color: PALE,
            };
            body.add(&mut b);
            body.windows(&mut b, (-95.0, 118.0), &[0.32, 0.5], 27.0);
            lamps(&mut b, X, 20.0, 6.0, 15.0);
            // Swept fins.
            b.both_sides(|b, s| {
                let fin = |x: f32, y: f32, long: f32, z: f32| vec![vec3(s * x, y - 0.9, z - long), vec3(s * x, y + 0.9, z - long), vec3(s * x, y + 0.5, z + long), vec3(s * x, y - 0.5, z + long)];
                b.loft(&[fin(17.0, 0.0, 34.0, -86.0), fin(38.0, -5.0, 17.0, -112.0)], HULL, Paint::Plain);
                b.loft(&[fin(38.0, -5.0, 17.0, -112.0), fin(48.0, -7.5, 9.0, -124.0)], HULL, Paint::Team);
            });
            let sail = |y: f32, long: f32, w: f32, z: f32| vec![vec3(-w, y, z - long), vec3(w, y, z - long), vec3(0.4, y, z + long), vec3(-0.4, y, z + long)];
            b.loft(&[sail(15.0, 30.0, 4.0, -80.0), sail(37.0, 13.0, 2.4, -98.0)], HULL, Paint::Plain);
            b.loft(&[sail(37.0, 13.0, 2.4, -98.0), sail(40.0, 10.0, 2.0, -101.0)], HULL, Paint::Team);
            b.block(vec3(0.0, 23.0, -46.5), vec3(4.0, 1.0, 2.0), [1.0, 0.86, 0.6], Paint::Light);
            for (x, y) in [(0.0, 5.5), (-6.5, -4.0), (6.5, -4.0)] {
                nozzle(&mut b, &mut engines, vec3(x, y, -144.0), 5.0);
            }
            heavy = [(-6.5, 84.0), (6.5, 84.0), (-8.0, 55.0), (8.0, 55.0)].map(|(x, z)| body.top(z, x / body.size(z)[0]) + Y * 0.6).to_vec();
            flak = [(-9.0, -60.0), (9.0, -60.0), (-7.0, 32.0), (7.0, 32.0)].map(|(x, z)| body.top(z, x / body.size(z)[0])).to_vec();
            core = hole(0.0, 5.5);
            rings = vec![(18.6, X, X), (13.5, X, Y)];
        }
        // A warship from a shipyard: blocks, pipes and radiators.
        2 => {
            let body = Body {
                keys: &[(-140.0, [25.0, 17.0, 17.0]), (-60.0, [25.0, 18.0, 18.0]), (0.0, [25.0, 18.0, 18.0]), (90.0, [22.0, 15.0, 15.0]), (128.0, [18.0, 11.0, 11.0]), (150.0, [14.0, 7.0, 8.0])],
                edge: 9.0,
                tunnel: 0.0,
                upright: false,
                color: HULL,
            };
            // The body, cut in two around a square block that has the tunnel.
            for (from, to) in [(-140.0, -33.0), (33.0, 150.0)] {
                let mut keys: Vec<_> = body.keys.iter().copied().filter(|k| k.0 > from && k.0 < to).collect();
                keys.insert(0, (from, body.size(from)));
                keys.push((to, body.size(to)));
                let cut: Vec<Vec<Vec3>> = keys.iter().map(|&(z, [w, h, _])| vec![vec3(-w, -h * 0.75, z), vec3(-w * 0.8, -h, z), vec3(w * 0.8, -h, z), vec3(w, -h * 0.75, z), vec3(w, h * 0.75, z), vec3(w * 0.8, h, z), vec3(-w * 0.8, h, z), vec3(-w, h * 0.75, z)]).collect();
                b.loft(&cut, HULL, Paint::Plain);
            }
            let block = Body { keys: &[(-35.0, [27.0, 28.0, 26.0]), (-34.0, [27.0, 29.0, 27.0]), (34.0, [27.0, 29.0, 27.0]), (35.0, [27.0, 28.0, 26.0])], edge: 14.0, tunnel: 21.0, upright: false, color: PALE };
            block.add(&mut b);
            lamps(&mut b, X, 21.0, 9.0, 24.0);
            b.both_sides(|b, s| {
                hoop(b, X * (s * 26.0), X, [21.0, 24.0, 2.6], DARK, Paint::Plain);
                // Bolts and corner armour.
                for i in 0..12 {
                    let a = i as f32 / 12.0 * std::f32::consts::TAU;
                    b.block(vec3(s * 28.8, a.sin() * 22.5, a.cos() * 22.5), vec3(0.6, 1.1, 1.1), HULL, if i % 3 == 0 { Paint::Team } else { Paint::Plain });
                }
                for (y, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                    b.block(vec3(s * 27.5, y * 23.0, z * 28.0), vec3(1.6, 4.0, 5.0), DARK, Paint::Plain);
                }
                // Pipes along the sides.
                for (y, r) in [(-9.0, 1.7), (-5.0, 1.2), (8.0, 1.4)] {
                    b.loft(&[ring(s * 26.2, y, r, r, -128.0, 8), ring(s * 26.2, y, r, r, -35.0, 8)], DARK, Paint::Plain);
                    b.loft(&[ring(s * 24.6, y, r, r, 35.0, 8), ring(s * 22.8, y, r, r, 92.0, 8)], DARK, Paint::Plain);
                }
                for z in [-120.0, -100.0, -80.0, -60.0] {
                    b.block(vec3(s * 26.4, -1.0, z), vec3(1.8, 13.0, 1.5), PALE, Paint::Plain);
                }
                // Radiators.
                for i in 0..5 {
                    let z = -122.0 + i as f32 * 15.0;
                    b.block(vec3(s * 34.0, 14.0, z), vec3(9.0, 0.4, 6.0), DARK, Paint::Plain);
                    b.block(vec3(s * 42.0, 14.0, z), vec3(1.0, 0.7, 6.4), HULL, Paint::Team);
                }
                // Crates.
                for i in 0..5 {
                    b.block(vec3(s * 24.5, -3.0 + (i % 2) as f32 * 4.0, 46.0 + i as f32 * 10.0), vec3(3.2, 3.4, 4.0), HULL.map(|c| c * (0.7 + 0.12 * i as f32)), Paint::Plain);
                }
            });
            body.machinery(&mut b, 170, 36.0, 5);
            body.windows(&mut b, (-126.0, 120.0), &[0.62], 38.0);
            tower(&mut b, 24.0, -92.0, 1.25);
            for (x, y) in [(-15.0, 8.0), (0.0, 8.0), (15.0, 8.0), (-15.0, -8.0), (0.0, -8.0), (15.0, -8.0)] {
                nozzle(&mut b, &mut engines, vec3(x, y, -146.0), 5.4);
            }
            heavy = vec![vec3(-9.5, 14.2, 100.0), vec3(9.5, 14.2, 100.0), vec3(-11.0, 20.5, 62.0), vec3(11.0, 20.5, 62.0)];
            flak = vec![vec3(-20.0, 29.0, 0.0), vec3(20.0, 29.0, 0.0), vec3(-19.0, 18.5, -60.0), vec3(19.0, 18.5, -60.0)];
            for p in &heavy {
                b.loft(&[disc(*p, 5.6), disc(*p - Y * 8.0, 6.2)], DARK, Paint::Plain);
            }
            core = hole(0.0, 5.5);
            rings = vec![(19.6, X, X), (14.0, X, Y)];
        }
        // Flat and wide. The tunnel is upright: it is seen from above and below.
        3 => {
            let body = Body {
                keys: &[(-112.0, [58.0, 5.0, 4.0]), (-80.0, [72.0, 10.0, 8.0]), (-40.0, [62.0, 13.0, 10.0]), (0.0, [47.0, 14.0, 11.0]), (45.0, [31.0, 12.0, 10.0]), (100.0, [16.0, 8.0, 7.0]), (140.0, [6.0, 4.0, 4.0]), (160.0, [1.5, 1.5, 1.5])],
                edge: 1.7,
                tunnel: 25.0,
                upright: true,
                color: HULL,
            };
            body.add(&mut b);
            for (s, h) in [(1.0, 11.6), (-1.0, 9.0)] {
                hoop(&mut b, Y * (s * (h - 1.0)), Y, [24.0, 29.0, 2.4], PALE, Paint::Plain);
                hoop(&mut b, Y * (s * (h + 1.5)), Y, [26.0, 27.0, 0.3], HULL, Paint::Team);
            }
            lamps(&mut b, Y, 25.0, 3.5, 7.5);
            body.machinery(&mut b, 150, 32.0, 8);
            b.both_sides(|b, s| {
                let tip = |x: f32, y: f32, long: f32, z: f32| vec![vec3(s * x, y - 1.2, z - long), vec3(s * x, y + 1.2, z - long), vec3(s * x, y + 0.5, z + long), vec3(s * x, y - 0.5, z + long)];
                b.loft(&[tip(62.0, 0.0, 26.0, -80.0), tip(88.0, -9.0, 11.0, -106.0)], HULL, Paint::Plain);
                b.loft(&[tip(88.0, -9.0, 11.0, -106.0), tip(96.0, -13.0, 6.0, -114.0)], HULL, Paint::Team);
                for i in 0..22 {
                    let z = -70.0 + i as f32 * 8.0;
                    let w = body.size(z)[0];
                    if i % 4 != 0 {
                        b.block(vec3(s * w * 0.985, 0.0, z), vec3(0.8, 0.5, 1.6), [1.0, 0.86, 0.6], Paint::Light);
                    }
                }
            });
            tower(&mut b, 13.0, -66.0, 0.9);
            for x in [-44.0, -28.0, -10.0, 10.0, 28.0, 44.0] {
                nozzle(&mut b, &mut engines, vec3(x, 0.0, -118.0), 4.2);
            }
            heavy = vec![vec3(-8.0, 11.0, 76.0), vec3(8.0, 11.0, 76.0), vec3(-36.0, 13.5, -14.0), vec3(36.0, 13.5, -14.0)];
            for p in &heavy {
                b.loft(&[disc(*p, 5.6), disc(*p - Y * 8.0, 6.4)], PALE, Paint::Plain);
            }
            flak = vec![vec3(-20.0, 13.0, -45.0), vec3(20.0, 13.0, -45.0)];
            core = hole(0.0, 7.0);
            rings = vec![(23.0, Y, Y), (16.5, Y, X)];
        }
        // Two prongs hold the space in front, open to the bow.
        4 => {
            let body = Body {
                keys: &[(-140.0, [22.0, 10.0, 9.0]), (-105.0, [33.0, 17.0, 14.0]), (-60.0, [38.0, 19.0, 15.0]), (-24.0, [36.0, 15.0, 13.0]), (-20.0, [35.0, 14.0, 12.0])],
                edge: 3.2,
                tunnel: 0.0,
                upright: false,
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
            hoop(&mut b, vec3(0.0, 0.0, -20.0), Z, [8.0, 11.0, 2.0], DARK, Paint::Plain);
            hoop(&mut b, vec3(0.0, 0.0, -20.0), Z, [0.5, 7.5, 1.0], DARK, Paint::Engine);
            body.windows(&mut b, (-116.0, -28.0), &[0.3, 0.5], 0.0);
            tower(&mut b, 21.0, -84.0, 1.05);
            for (x, y) in [(-11.0, 0.0), (11.0, 0.0), (0.0, 0.0), (-26.0, 0.0), (26.0, 0.0)] {
                nozzle(&mut b, &mut engines, vec3(x, y, if x.abs() > 20.0 { -122.0 } else { -146.0 }), 4.8);
            }
            heavy = vec![vec3(-38.0, 13.4, 34.0), vec3(38.0, 13.4, 34.0), vec3(-16.0, 19.5, -44.0), vec3(16.0, 19.5, -44.0)];
            for p in &heavy {
                b.loft(&[disc(*p, 5.6), disc(*p - Y * 7.0, 6.2)], PALE, Paint::Plain);
            }
            flak = vec![vec3(-31.0, 9.5, 82.0), vec3(31.0, 9.5, 82.0), vec3(-24.0, 16.5, -100.0), vec3(24.0, 16.5, -100.0)];
            core = hole(26.0, 7.5);
            rings = vec![(24.0, Y, Y), (17.0, Y, X)];
        }
        // A great ring that faces the way the ship goes.
        5 => {
            let wide = |inner: f32, outer: f32, half: f32| [inner, outer, half];
            hoop(&mut b, Vec3::ZERO, Z, wide(33.0, 45.0, 13.0), HULL, Paint::Plain);
            hoop(&mut b, Vec3::ZERO, Z, wide(32.0, 41.0, 17.0), PALE, Paint::Plain);
            for z in [-1.0, 1.0] {
                hoop(&mut b, Z * (z * 9.0), Z, wide(44.0, 46.0, 1.2), HULL, Paint::Team);
            }
            for i in 0..32 {
                let a = (i as f32 + 0.5) / 32.0 * std::f32::consts::TAU;
                if a.cos().abs() > 0.2 && i % 4 != 0 {
                    b.block(vec3(a.cos() * 45.0, a.sin() * 45.0, 0.0), vec3(0.6, 0.6, 1.8), [1.0, 0.86, 0.6], Paint::Light);
                }
            }
            lamps(&mut b, Z, 32.0, 9.0, 16.0);
            // Above and below, two long hulls that meet at the stern.
            let mut lobe = |s: f32, path: &[(f32, f32, f32, f32)]| {
                let cuts: Vec<_> = path.iter().map(|&(z, y, w, h)| [(-1.0, -0.5), (-0.55, -1.0), (0.55, -1.0), (1.0, -0.5), (1.0, 0.5), (0.55, 1.0), (-0.55, 1.0), (-1.0, 0.5)].map(|(a, c)| vec3(a * w, s * y + c * h, z)).to_vec()).collect();
                b.loft(&cuts, HULL, Paint::Plain);
            };
            lobe(1.0, &[(-120.0, 10.0, 21.0, 10.0), (-80.0, 20.0, 23.0, 12.0), (-40.0, 38.0, 19.0, 9.0), (0.0, 44.0, 15.0, 7.0), (40.0, 43.0, 10.0, 5.0), (75.0, 40.0, 3.0, 2.0)]);
            lobe(-1.0, &[(-120.0, 10.0, 21.0, 10.0), (-80.0, 20.0, 25.0, 13.0), (-40.0, 38.0, 23.0, 10.0), (0.0, 45.0, 21.0, 9.0), (60.0, 42.0, 17.0, 9.0), (115.0, 37.0, 10.0, 6.0), (160.0, 33.0, 2.0, 2.0)]);
            let rear = Body { keys: &[(-142.0, [20.0, 15.0, 15.0]), (-118.0, [28.0, 21.0, 21.0]), (-84.0, [27.0, 23.0, 23.0]), (-62.0, [14.0, 14.0, 14.0])], edge: 3.0, tunnel: 0.0, upright: false, color: HULL };
            rear.add(&mut b);
            rear.windows(&mut b, (-128.0, -76.0), &[-0.3, 0.2, 0.45], 0.0);
            b.both_sides(|b, s| {
                for i in 0..30 {
                    if i % 4 != 2 {
                        let z = 18.0 + i as f32 * 3.6;
                        b.block(vec3(s * (21.0 - (z / 60.0).min(1.0) * 4.0 - (z - 60.0).max(0.0) * 0.127), -43.0 + (z - 20.0).max(0.0) * 0.055, z), vec3(0.4, 0.5, 1.0), [1.0, 0.86, 0.6], Paint::Light);
                    }
                }
            });
            tower(&mut b, 52.0, -14.0, 0.9);
            for (x, y) in [(-10.0, 8.0), (10.0, 8.0), (-10.0, -8.0), (10.0, -8.0)] {
                nozzle(&mut b, &mut engines, vec3(x, y, -148.0), 6.0);
            }
            heavy = vec![vec3(-8.5, -30.5, 78.0), vec3(8.5, -30.5, 78.0), vec3(-9.5, -31.5, 44.0), vec3(9.5, -31.5, 44.0)];
            for p in &heavy {
                b.loft(&[disc(*p, 5.4), disc(*p - Y * 6.0, 5.8)], PALE, Paint::Plain);
            }
            flak = vec![vec3(0.0, 48.0, 40.0), vec3(-12.0, 33.0, -84.0), vec3(12.0, 33.0, -84.0)];
            core = hole(0.0, 9.0);
            rings = vec![(29.5, Z, Z), (21.0, Z, Y)];
        }
        // Tall and thin, like a blade standing on its edge.
        6 => {
            let body = Body {
                keys: &[(-118.0, [9.0, 20.0, 18.0]), (-85.0, [15.0, 38.0, 34.0]), (-40.0, [17.0, 41.0, 48.0]), (0.0, [15.5, 36.0, 58.0]), (30.0, [14.0, 31.0, 52.0]), (70.0, [11.0, 22.0, 30.0]), (115.0, [7.0, 12.0, 14.0]), (150.0, [2.0, 3.0, 4.0])],
                edge: 2.6,
                tunnel: 24.0,
                upright: false,
                color: HULL,
            };
            body.add(&mut b);
            lamps(&mut b, X, 24.0, 5.0, 11.0);
            b.both_sides(|b, s| {
                hoop(b, X * (s * 12.0), X, [23.0, 28.0, 3.4], PALE, Paint::Plain);
                hoop(b, X * (s * 15.4), X, [25.0, 26.0, 0.4], HULL, Paint::Team);
            });
            body.windows(&mut b, (-100.0, 100.0), &[-0.84, -0.74, -0.64, 0.6, 0.75], 0.0);
            body.machinery(&mut b, 160, 31.0, 4);
            // Spires below.
            for (z, y, long) in [(-52.0, -44.0, 34.0), (-20.0, -52.0, 40.0), (8.0, -55.0, 24.0)] {
                b.loft(&[vec![vec3(-3.0, y, z - 7.0), vec3(3.0, y, z - 7.0), vec3(3.0, y, z + 7.0), vec3(-3.0, y, z + 7.0)], vec![vec3(-0.6, y - long, z - 2.0), vec3(0.6, y - long, z - 2.0), vec3(0.6, y - long, z + 1.0), vec3(-0.6, y - long, z + 1.0)]], PALE, Paint::Plain);
            }
            tower(&mut b, 44.0, -66.0, 0.85);
            for y in [-13.0, 0.0, 13.0] {
                nozzle(&mut b, &mut engines, vec3(0.0, y, -124.0), 5.6);
            }
            heavy = [92.0, 62.0, 34.0].map(|z| body.top(z, 0.0) + Y * 1.0).to_vec();
            for p in &heavy {
                b.loft(&[disc(*p, 5.4), disc(*p - Y * 6.0, 6.0)], PALE, Paint::Plain);
            }
            flak = vec![vec3(-10.0, 34.0, -20.0), vec3(10.0, 34.0, -20.0)];
            core = hole(0.0, 6.5);
            rings = vec![(22.4, X, X), (16.0, X, Y)];
        }
        _ => return None,
    }
    Some(Concept { hull: b.out, core, rings, engines, heavy, flak })
}

/// Turns a ring, made to face the bow, to face another way.
pub fn facing(axis: Vec3) -> Quat {
    let quarter = std::f32::consts::FRAC_PI_2;
    if axis.x > 0.5 { Quat::from_axis_angle(Y, quarter) } else if axis.y > 0.5 { Quat::from_axis_angle(X, quarter) } else { Quat::IDENTITY }
}
