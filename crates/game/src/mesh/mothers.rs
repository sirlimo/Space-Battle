//! What the motherships look like, five times as long as frigates.
//!
//! Their blocks for hits are in `battle_core::parts::mother`: these shapes follow
//! them. What tells their size is what stays small: windows, lamps, pipes.

use super::*;
use super::frigates::{Body, Frigate, eye, hoop, tower};
use battle_core::parts::{MOTHER_BRIDGE, MOTHER_ENGINES};

const X: Vec3 = vec3(1.0, 0.0, 0.0);
const Y: Vec3 = vec3(0.0, 1.0, 0.0);
const Z: Vec3 = vec3(0.0, 0.0, 1.0);
const WARM: [f32; 3] = [1.0, 0.86, 0.6];
const COLD: [f32; 3] = [0.55, 0.80, 1.0];

/// The blue hull, as `FRIGATE_HULL`.
const BLUE: [(f32, [f32; 3]); 14] = [
    (-760.0, [112.0, 46.0, 62.0]),
    (-640.0, [165.0, 64.0, 91.0]),
    (-440.0, [184.6, 72.0, 92.0]),
    (-215.0, [184.6, 72.0, 92.0]),
    (-196.0, [172.0, 72.0, 90.0]),
    (-172.0, [152.0, 70.0, 84.0]),
    (172.0, [152.0, 70.0, 84.0]),
    (190.0, [146.0, 64.0, 82.0]),
    (300.0, [138.0, 56.0, 76.0]),
    (400.0, [122.0, 46.0, 63.0]),
    (500.0, [104.0, 42.0, 58.0]),
    (690.0, [62.0, 26.0, 38.0]),
    (780.0, [28.0, 13.0, 18.0]),
    (800.0, [16.0, 7.0, 10.0]),
];
/// Where its straight middle ends.
const MIDDLE: usize = 6;

fn blue_size(z: f32) -> [f32; 3] {
    let i = BLUE.iter().position(|k| k.0 >= z).unwrap_or(BLUE.len() - 1).max(1);
    let ((z0, a), (z1, b)) = (BLUE[i - 1], BLUE[i]);
    let t = ((z - z0) / (z1 - z0)).clamp(0.0, 1.0);
    let [w, tall, high] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
    let arch = |r: f32| (r * r - z * z).max(0.0).sqrt();
    [w, tall.max(arch(FRIGATE_ARCH[0] * MOTHER)), high.max(arch(FRIGATE_ARCH[1] * MOTHER))]
}

const RED: Body = Body {
    keys: &[
        (-760.0, [142.0, 58.0, 58.0]),
        (-640.0, [172.0, 88.0, 88.0]),
        (-440.0, [184.6, 92.0, 88.0]),
        (-215.0, [184.6, 92.0, 88.0]),
        (-100.0, [178.0, 86.0, 86.0]),
        (110.0, [176.0, 78.0, 78.0]),
        (210.0, [170.0, 74.0, 74.0]),
        (290.0, [136.0, 66.0, 66.0]),
        (330.0, [90.0, 56.0, 56.0]),
        (480.0, [72.0, 44.0, 44.0]),
        (600.0, [52.0, 28.0, 28.0]),
        (625.0, [40.0, 20.0, 20.0]),
    ],
    edge: 5.0,
    tunnel: (0.0, 90.0),
    detail: [24, 26, 9],
    color: HULL,
};

/// A flat light on a wall that faces `out`, `wide` along `along` and `high`.
fn pane(b: &mut Builder, at: Vec3, out: Vec3, along: Vec3, wide: f32, high: f32, color: [f32; 3]) {
    let up = out.cross(along).normalized_or(Y);
    let (at, a, u) = (at + out * 0.25, along * wide, up * high);
    b.quad([at - a - u, at + a - u, at + a + u, at - a + u], at - out, color, Paint::Light);
}

/// Rows of windows on a wall that goes from one point to another, `high` metres up.
/// Some are dark, and some parts of the ship sleep.
pub(super) fn storeys(b: &mut Builder, rng: &mut Rng, from: Vec3, to: Vec3, out: Vec3, high: f32) {
    let (along, long) = ((to - from).normalized_or(Z), (to - from).length());
    let up = {
        let u = out.cross(along).normalized_or(Y);
        if u.y < 0.0 { -u } else { u }
    };
    for row in 0..(high / 7.5) as usize {
        let mut x = rng.range(2.0, 9.0);
        while x < long - 4.0 {
            // A few together, then a gap.
            let n = 2 + (rng.unit() * 9.0) as usize;
            let lit = rng.unit() < 0.62;
            let color = if rng.unit() < 0.85 { WARM } else { COLD };
            for _ in 0..n {
                if x > long - 4.0 {
                    break;
                }
                if lit && rng.unit() < 0.88 {
                    pane(b, from + along * x + up * (3.0 + row as f32 * 7.5), out, along, 0.9, 0.55, color);
                }
                x += 3.4;
            }
            x += rng.range(4.0, 16.0);
        }
    }
}

/// A terrace around the axis of the ship: half its width, its ends, its heights.
fn terrace(b: &mut Builder, rng: &mut Rng, w: f32, [back, front]: [f32; 2], [low, high]: [f32; 2]) {
    let cut = |grow: f32, y: f32| {
        let (w, c) = (w + grow, 16.0);
        let (z0, z1) = (back - grow, front + grow);
        [(-w, z0 + c), (-w + c, z0), (w - c, z0), (w, z0 + c), (w, z1 - c * 2.0), (w - c * 1.6, z1), (-w + c * 1.6, z1), (-w, z1 - c * 2.0)].map(|(x, z)| vec3(x, y, z)).to_vec()
    };
    b.loft(&[cut(3.0, low - 6.0), cut(0.0, high - 7.0)], PALE, Paint::Plain);
    b.loft(&[cut(1.2, high - 7.0), cut(1.2, high - 4.5)], DARK, Paint::Plain);
    b.loft(&[cut(0.0, high - 4.5), cut(-4.0, high)], HULL, Paint::Plain);
    // Its walls lean a little: the windows lean with them.
    let lean = 3.0 / (high - low);
    b.both_sides(|b, s| {
        let mut rng = Rng::new((w * 3.0 + s) as u64);
        let x = s * (w + 2.0);
        let out = vec3(s, lean, 0.0).normalized_or(X);
        storeys(b, &mut rng, vec3(x, low, back + 20.0), vec3(x, low, front - 36.0), out, high - low - 10.0);
    });
    let out = vec3(0.0, lean, 1.0).normalized_or(Z);
    storeys(b, rng, vec3(-w + 28.0, low, front + 2.0), vec3(w - 28.0, low, front + 2.0), out, high - low - 10.0);
    let out = vec3(0.0, lean, -1.0).normalized_or(Z);
    storeys(b, rng, vec3(-w + 18.0, low, back - 2.0), vec3(w - 18.0, low, back - 2.0), out, high - low - 10.0);
}

pub(super) fn nozzle(b: &mut Builder, at: Vec3, r: f32) {
    // A bell with ribs, and the fire deep inside.
    let round = |k: f32, z: f32| ring(at.x, at.y, r * k, r * k, at.z + z, 28);
    b.loft(&[round(1.0, 0.0), round(1.04, 6.0), round(0.94, 20.0), round(0.84, 44.0), round(0.88, 70.0)], DARK, Paint::Plain);
    for (k, z) in [(1.09, 3.0), (1.02, 16.0), (0.95, 32.0)] {
        hoop(b, at + Z * z, Z, [r * (k - 0.10), r * k, 1.8], HULL, Paint::Plain, 28);
    }
    for i in 0..14 {
        let a = i as f32 / 14.0 * std::f32::consts::TAU;
        b.block(at + vec3(a.cos() * r * 1.0, a.sin() * r * 1.0, 14.0), vec3(1.6, 1.6, 17.0), PALE, Paint::Plain);
    }
    hoop(b, at - Z * 0.5, Z, [r * 0.84, r * 1.0, 0.8], HULL, Paint::Plain, 28);
    b.loft(&[round(0.82, -0.8), round(0.82, 1.0)], DARK, Paint::Engine);
}

/// The tower of the blue one, moved there.
pub(super) fn tower_at(b: &mut Builder, bridge: Vec3, foot: f32) {
    let by = bridge - MOTHER_BRIDGE;
    let mut t = Builder::default();
    tower(&mut t, Model::BlueMother, foot - by.y);
    for v in &mut t.out {
        v.pos = [v.pos[0] + by.x, v.pos[1] + by.y, v.pos[2] + by.z];
        v.kind = ((v.kind as u32) & 7) as f32;
    }
    b.out.extend(t.out);
}

pub(super) fn mother(model: Model) -> Frigate {
    if let Some(n) = super::concepts::wanted() {
        return super::concepts::concept(n);
    }
    let mut b = Builder::default();
    let mut rng = Rng::new(501 + model as u64);
    let blue = model == Model::BlueMother;
    let engines = MOTHER_ENGINES[model.team() as usize];
    let drive = tag_of(Class::Mothership, model.team(), Kind::Drive, 0);
    if blue { blue_hull(&mut b, &mut rng, drive) } else { red_hull(&mut b, &mut rng, drive) }
    // What the turrets stand on.
    let m = mounts(model);
    for (list, r, deep) in [(&m.heavy[..], 5.8, 9.0), (&m.flak[..], 1.9, 6.0)] {
        for m in list {
            let foot = |p: Vec3| [disc(p, r * m.size), disc(p + Y * if m.below { deep } else { -deep } * m.size, r * m.size * 1.15)];
            for spot in m.spots() {
                b.loft(&foot(m.pos + spot), HULL, Paint::Plain);
            }
            // A deck that joins them, with its edge lit.
            let (mut low, mut high) = (Vec3::ZERO, Vec3::ZERO);
            m.spots().for_each(|s| (low.z, high.z) = (low.z.min(s.z), high.z.max(s.z)));
            let half = vec3(r * m.size * 0.9, 1.6, (high.z - low.z) * 0.5 + r * m.size * 0.6);
            let at = m.pos - Y * if m.below { -2.2 } else { 2.2 };
            b.block(at, half, DARK, Paint::Plain);
            b.block(at, half + vec3(0.5, -1.0, 0.5), HULL, Paint::Team);
        }
    }
    for (n, (at, r)) in engines.into_iter().enumerate() {
        b.tag = tag_of(Class::Mothership, model.team(), Kind::Engine, n);
        nozzle(&mut b, at - Z * 24.0, r);
    }
    b.tag = 0;
    // Pods that hold the outer engines.
    b.both_sides(|b, s| {
        let (at, r) = engines[if blue { 4 } else { 3 }];
        let (x, y, z) = (at.x.abs(), at.y, at.z);
        let pod = |k: f32, z: f32, dx: f32| ring(s * (x + dx), y, r * k, r * k, z, 10);
        b.loft(&[pod(0.92, z + 14.0, 0.0), pod(1.06, z + 40.0, 0.0), pod(1.06, z + 130.0, 0.0), pod(0.62, z + 172.0, -5.0), pod(0.2, z + 196.0, -10.0)], HULL, Paint::Plain);
        hoop(b, vec3(s * x, y, z + 62.0), Z, [r * 1.0, r * 1.09, 6.0], HULL, Paint::Team, 20);
        b.block(vec3(s * (x - r * 1.1), y, z + 90.0), vec3(r * 0.9, r * 0.45, 42.0), DARK, Paint::Plain);
        let mut rng = Rng::new(71);
        storeys(b, &mut rng, vec3(s * (x + r * 1.05), y - 7.0, z + 46.0), vec3(s * (x + r * 1.05), y - 7.0, z + 126.0), X * s, 15.0);
    });
    // The superstructure.
    let top = if blue { 86.0 } else { 88.0 };
    terrace(&mut b, &mut rng, 90.0, [-520.0, -180.0], [top, 136.0]);
    terrace(&mut b, &mut rng, 56.0, [-460.0, -230.0], [136.0, 184.0]);
    terrace(&mut b, &mut rng, 30.0, [-410.0, -270.0], [184.0, 226.0]);
    tower(&mut b, model, MOTHER_BRIDGE.y - 36.0);
    // Masts and dishes behind the tower.
    for (x, z, high) in [(-17.0, -388.0, 46.0), (15.0, -396.0, 34.0), (-38.0, -440.0, 38.0), (40.0, -436.0, 52.0)] {
        let low = if f32::abs(x) < 25.0 { 226.0 } else { 184.0 };
        b.loft(&[rect(x, 0.0, 1.5, 1.5, 0.0), rect(x, 0.0, 0.4, 0.4, 1.0)].map(|r| r.into_iter().map(|p| vec3(p.x, low - 2.0 + p.z * high, z + p.y)).collect::<Vec<_>>()), DARK, Paint::Plain);
        for i in 1..4 {
            b.block(vec3(x, low + high * i as f32 * 0.25, z), vec3(5.0 - i as f32, 0.25, 0.25), DARK, Paint::Plain);
        }
        b.block(vec3(x, low + high - 1.5, z), vec3(0.5, 0.5, 0.5), [1.0, 0.2, 0.15], Paint::Light);
    }
    b.both_sides(|b, s| {
        let at = vec3(s * 72.0, 140.0, -478.0);
        b.loft(&[disc(at, 11.0), disc(at + Y * 5.0, 9.0), disc(at + Y * 6.0, 4.0)], PALE, Paint::Plain);
        let dish = |r: f32, d: f32| ring(at.x, at.y + 15.0, r, r, at.z + d, 18);
        b.loft(&[dish(2.0, -2.0), dish(12.0, 4.0), dish(11.6, 4.4), dish(1.0, 0.0)], PALE, Paint::Plain);
    });
    hangars(&mut b, model);
    Frigate {
        hull: b.out,
        core: 25.0,
        rings: if blue { [(84.0, X, X), (63.0, Z, vec3(0.0, 0.97, 0.243))] } else { [(84.0, Y, Y), (62.0, Y, X)] },
        engines: engines.map(|(at, r)| (at - Z * 26.0, r * 1.5)).to_vec(),
        bridge: eye(model),
    }
}

/// Long, with the black hole in a tunnel from side to side.
fn blue_hull(b: &mut Builder, rng: &mut Rng, drive: u32) {
    let part = |r: &[(f32, [f32; 3])]| r.iter().map(|k| octagon(blue_size(k.0), k.0)).collect::<Vec<_>>();
    b.loft(&part(&BLUE[..MIDDLE]), HULL, Paint::Plain);
    b.loft(&part(&BLUE[MIDDLE..]), HULL, Paint::Plain);
    arch(b, &blue_size, BLUE[MIDDLE].0, MOTHER, drive);
    // Clear of the tunnel and of the mouths of the hangars.
    let wall = |z: f32| z.abs() > 126.0;
    b.both_sides(|b, s| {
        let mut rng = Rng::new(900 + s as u64);
        for w in BLUE.windows(2) {
            let ((z0, a), (z1, c)) = (w[0], w[1]);
            if z1 - z0 < 60.0 {
                continue;
            }
            for (z0, z1, a, c) in if z0 < -150.0 && z1 > 150.0 { vec![(z0, -128.0, a, a), (128.0, z1, c, c)] } else { vec![(z0, z1, a, c)] } {
                let (from, to) = (vec3(s * a[0], 0.0, z0 + 4.0), vec3(s * c[0], 0.0, z1 - 4.0));
                let out = Y.cross(to - from).normalized_or(X);
                let out = if out.x * s < 0.0 { -out } else { out };
                let tall = a[1].min(c[1]);
                let holds = z0 < -260.0 && z1 > -400.0;
                if holds {
                    storeys(b, &mut rng, from + Y * 42.0, to + Y * 42.0, out, tall - 44.0);
                } else {
                    storeys(b, &mut rng, from + Y * 4.0, to + Y * 4.0, out, tall - 8.0);
                }
                storeys(b, &mut rng, from - Y * (tall - 4.0), to - Y * (tall - 4.0), out, tall - 16.0);
            }
        }
        // A long groove full of pipes along the bow.
        for i in 0..44 {
            let z = 196.0 + i as f32 * 11.0;
            let [w, ..] = blue_size(z);
            b.block(vec3(s * w, 0.0, z), vec3(1.6, 1.8 + 1.4 * rng.unit(), 4.8), DARK, Paint::Plain);
        }
        // Armour over the shoulders, in steps.
        for (z, long, grow) in [(-560.0, 62.0, 3.0), (-470.0, 20.0, 2.0), (-205.0, 9.0, 1.0), (250.0, 46.0, 2.4), (380.0, 40.0, 2.0), (520.0, 50.0, 1.6)] {
            let plate = |z: f32| {
                let [w, t, h] = blue_size(z);
                vec![vec3(s * (w + grow), t - 6.0, z), vec3(s * (w * 0.62 + grow), h + grow, z), vec3(s * (w * 0.60), h - 3.0, z), vec3(s * (w - 4.0), t - 10.0, z)]
            };
            b.loft(&[plate(z - long), plate(z + long)], PALE, Paint::Plain);
        }
    });
    b.block(vec3(0.0, blue_size(600.0)[2] - 2.0, 590.0), vec3(12.0, 5.0, 70.0), PALE, Paint::Plain);
    // The observatory looks out under the prow.
    prow(b, vec3(0.0, 0.0, 600.0), &|z| blue_size(z)[0]);
    clutter(b, rng, 620, &|z| blue_size(z)[2], &|z| blue_size(z)[0] * 0.55, &|z, share, s| { let [w, t, _] = blue_size(z); (vec3(s * w, share * t, z), wall(z)) });
}

/// Broad, with the black hole in a well from top to bottom, and two horns.
fn red_hull(b: &mut Builder, rng: &mut Rng, drive: u32) {
    RED.add(b);
    b.tag = drive;
    for s in [-1.0, 1.0] {
        hoop(b, Y * (s * 82.0), Y, [88.0, 106.0, 9.0], DARK, Paint::Plain, 60);
        hoop(b, Y * (s * 88.5), Y, [90.0, 96.0, 3.0], DARK, Paint::Engine, 60);
        hoop(b, Y * (s * 40.0), Y, [87.5, 90.5, 4.0], DARK, Paint::Engine, 60);
    }
    b.tag = 0;
    b.both_sides(|b, s| {
        let mut rng = Rng::new(930 + s as u64);
        // Horns: where, how far to the side, half their width and height.
        let path = [(200.0, 134.0, 34.0, 56.0), (300.0, 141.0, 31.0, 43.0), (480.0, 141.0, 30.0, 41.0), (560.0, 136.0, 27.0, 36.0), (660.0, 128.0, 22.0, 28.0), (740.0, 117.0, 14.0, 17.0), (792.0, 108.0, 3.0, 5.0)];
        let cuts: Vec<_> = path.iter().map(|&(z, x, w, h)| [(-1.0, -0.4), (-0.4, -1.0), (0.5, -1.0), (1.0, -0.5), (1.0, 0.5), (0.5, 1.0), (-0.4, 1.0), (-1.0, 0.4)].map(|(a, c)| vec3(s * (x + a * w), c * h, z)).to_vec()).collect();
        b.loft(&cuts, HULL, Paint::Plain);
        for w in path.windows(2).skip(1) {
            let (a, c) = (w[0], w[1]);
            for (side, high) in [(1.0, 0.5), (-1.0, 0.4)] {
                let p = |k: (f32, f32, f32, f32), z: f32| vec3(s * (k.1 + side * k.2), -high * k.3 + 2.0, z);
                let (from, to) = (p(a, a.0), p(c, c.0));
                let out = Y.cross(to - from).normalized_or(X);
                let out = if out.x * s * side < 0.0 { -out } else { out };
                storeys(b, &mut rng, from, to, out, high * 2.0 * a.3.min(c.3) - 2.0);
            }
        }
        // Emitters along the inside.
        for i in 0..14 {
            let z = 330.0 + i as f32 * 27.0;
            let k = path.iter().position(|p| p.0 >= z).unwrap_or(1).max(1);
            let t = (z - path[k - 1].0) / (path[k].0 - path[k - 1].0);
            let x = path[k - 1].1 - path[k - 1].2 + (path[k].1 - path[k].2 - path[k - 1].1 + path[k - 1].2) * t;
            b.block(vec3(s * x, 0.0, z), vec3(2.2, 5.0, 8.0), DARK, Paint::Engine);
        }
        // Armour.
        b.loft(&[rect(s * 141.0, 42.0, 22.0, 4.0, 300.0), rect(s * 140.0, 40.0, 20.0, 4.0, 470.0), rect(s * 128.0, 27.0, 12.0, 3.0, 640.0)], PALE, Paint::Plain);
        for (z0, z1) in [(-740.0, -650.0), (-630.0, -450.0), (-430.0, -230.0), (-220.0, -110.0), (-100.0, 100.0), (110.0, 205.0), (340.0, 470.0), (485.0, 595.0)] {
            let high = RED.size((z0 + z1) * 0.5)[1];
            let share = 0.5 * high;
            let low = if z0 == -430.0 { 42.0 } else { -share };
            let p = |z: f32| RED.side(z, 0.2, s) * X.x;
            let (from, to) = (p(z0), p(z1));
            let (from, to) = (vec3(from.x, low, z0), vec3(to.x, low, z1));
            let out = Y.cross(to - from).normalized_or(X);
            let out = if out.x * s < 0.0 { -out } else { out };
            storeys(b, &mut rng, from + out * 0.6, to + out * 0.6, out, share - low);
        }
    });
    b.loft(&[rect(0.0, 52.0, 26.0, 8.0, 320.0), rect(0.0, 42.0, 20.0, 7.0, 470.0), rect(0.0, 24.0, 12.0, 6.0, 600.0)], PALE, Paint::Plain);
    prow(b, vec3(0.0, 0.0, 600.0), &|z| RED.size(z)[0]);
    clutter(b, rng, 620, &|z| RED.top(z, 0.3).y, &|z| RED.size(z)[0] * 0.8, &|z, share, s| (RED.side(z, share, s), z.abs() > 20.0));
}

/// A belt of glass around the nose, where the observatory is.
fn prow(b: &mut Builder, at: Vec3, wide: &dyn Fn(f32) -> f32) {
    b.both_sides(|b, s| {
        for i in 0..9 {
            let z = at.z - 46.0 + i as f32 * 8.0;
            b.block(vec3(s * wide(z), -1.0, z), vec3(0.9, 4.0, 3.5), GLASS, Paint::Plain);
            b.block(vec3(s * wide(z), 3.6, z), vec3(1.1, 0.3, 3.8), COLD, Paint::Light);
        }
    });
}

/// Machinery scattered over a hull. `top` is how high it is there, `broad` how far to
/// the side its top goes, and `side` a point on its wall and whether it is clear.
pub(super) fn clutter(b: &mut Builder, rng: &mut Rng, count: usize, top: &dyn Fn(f32) -> f32, broad: &dyn Fn(f32) -> f32, side: &dyn Fn(f32, f32, f32) -> (Vec3, bool)) {
    for _ in 0..count {
        let z = rng.range(-735.0, 585.0);
        let half = vec3(rng.range(1.5, 9.0), rng.range(0.8, 3.4), rng.range(2.0, 17.0));
        let color = HULL.map(|c| c * rng.range(0.6, 1.15));
        let s = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        if rng.unit() < 0.6 {
            let x = rng.range(-1.0, 1.0) * broad(z);
            // Nothing over the edge of the black hole's well.
            if x.hypot(z) < 125.0 || z.abs() < 125.0 && half.z > 12.0 {
                continue;
            }
            b.block(vec3(x, s * (top(z) - 0.6), z), half, color, Paint::Plain);
        } else {
            let (at, clear) = side(z, rng.range(-0.7, 0.5), s);
            if clear && !(-430.0..-230.0).contains(&z) {
                b.block(at, vec3(half.y * 0.7, half.x * 0.6, half.z), color, Paint::Plain);
            }
        }
    }
}
