//! Sketches of other motherships, to choose from. Shown with `CONCEPT=1..5` and
//! `--model`, never in a battle.

use super::frigates::{Frigate, hoop};
use super::mothers::{nozzle, storeys, tower_at};
use super::*;

const X: Vec3 = vec3(1.0, 0.0, 0.0);
const Y: Vec3 = vec3(0.0, 1.0, 0.0);
const Z: Vec3 = vec3(0.0, 0.0, 1.0);
const WARM: [f32; 3] = [1.0, 0.86, 0.6];

pub fn wanted() -> Option<u32> {
    std::env::var("CONCEPT").ok()?.parse().ok()
}

/// A cut of a hull: where along the ship, its middle, half its width and height.
type Cut = (f32, f32, f32, f32, f32);

fn between(path: &[Cut], z: f32) -> Cut {
    let i = path.iter().position(|k| k.0 >= z).unwrap_or(path.len() - 1).max(1);
    let (a, c) = (path[i - 1], path[i]);
    let t = ((z - a.0) / (c.0 - a.0)).clamp(0.0, 1.0);
    let m = |a: f32, c: f32| a + (c - a) * t;
    (z, m(a.1, c.1), m(a.2, c.2), m(a.3, c.3), m(a.4, c.4))
}

/// A long hull with slanted edges, windows along its sides and machines on top.
fn hull(b: &mut Builder, rng: &mut Rng, path: &[Cut], bevel: f32, count: usize, color: [f32; 3]) {
    let cuts: Vec<_> = path.iter().map(|&(z, x, y, w, h)| {
        [(-1.0, -bevel), (-0.62, -1.0), (0.62, -1.0), (1.0, -bevel), (1.0, bevel), (0.62, 1.0), (-0.62, 1.0), (-1.0, bevel)].map(|(a, c)| vec3(x + a * w, y + c * h, z)).to_vec()
    }).collect();
    b.loft(&cuts, color, Paint::Plain);
    for p in path.windows(2) {
        let (a, c) = (p[0], p[1]);
        if c.0 - a.0 < 45.0 {
            continue;
        }
        for s in [-1.0f32, 1.0] {
            let tall = bevel * a.4.min(c.4);
            let (from, to) = (vec3(a.1 + s * a.3, a.2 - tall, a.0 + 5.0), vec3(c.1 + s * c.3, c.2 - tall, c.0 - 5.0));
            let out = Y.cross(to - from).normalized_or(X);
            let out = if out.x * s < 0.0 { -out } else { out };
            storeys(b, rng, from + Y * 5.0, to + Y * 5.0, out, tall * 2.0 - 10.0);
        }
    }
    let (first, last) = (path[0].0, path[path.len() - 1].0);
    for _ in 0..count {
        let z = rng.range(first + 20.0, last - 60.0);
        let (_, x, y, w, h) = between(path, z);
        let half = vec3(rng.range(2.0, 9.0).min(w * 0.3), rng.range(0.8, 3.6), rng.range(3.0, 17.0));
        let s = if rng.unit() < 0.7 { 1.0 } else { -1.0 };
        let shade = rng.range(0.6, 1.15);
        b.block(vec3(x + rng.range(-0.5, 0.5) * w, y + s * (h - 0.5), z), half, color.map(|c| c * shade), Paint::Plain);
    }
}

/// A tier of a city of steel: half its width, its ends, its heights.
fn tier(b: &mut Builder, rng: &mut Rng, x: f32, w: f32, [back, front]: [f32; 2], [low, high]: [f32; 2]) {
    let cut = |g: f32, y: f32| {
        let (w, c) = (w + g, 16.0f32.min(w * 0.4));
        let (z0, z1) = (back - g, front + g);
        [(-w, z0 + c), (-w + c, z0), (w - c, z0), (w, z0 + c), (w, z1 - c * 2.0), (w - c * 1.6, z1), (-w + c * 1.6, z1), (-w, z1 - c * 2.0)].map(|(a, z)| vec3(x + a, y, z)).to_vec()
    };
    let up = (high - low).signum();
    b.loft(&[cut(2.0, low), cut(0.0, high - 7.0 * up)], PALE, Paint::Plain);
    b.loft(&[cut(1.4, high - 7.0 * up), cut(1.4, high - 4.5 * up)], DARK, Paint::Plain);
    b.loft(&[cut(0.0, high - 4.5 * up), cut(-5.0, high)], HULL, Paint::Plain);
    let (y0, tall) = (low.min(high) + 5.0, (high - low).abs() - 14.0);
    for s in [-1.0f32, 1.0] {
        let at = x + s * (w + 1.6);
        storeys(b, rng, vec3(at, y0, back + 18.0), vec3(at, y0, front - 34.0), X * s, tall);
    }
    storeys(b, rng, vec3(x - w + 28.0, y0, front + 1.6), vec3(x + w - 28.0, y0, front + 1.6), Z, tall);
}

/// A row of heavy turrets, and what they stand on.
fn battery(b: &mut Builder, guns: &[Vec<Vertex>; 4], at: Vec3, n: usize, below: bool) {
    let k = 2.9;
    let flip = if below { -1.0 } else { 1.0 };
    let long = (n as f32 - 1.0) * 27.0;
    b.block(at - Y * (flip * 2.0), vec3(17.0, 5.0, long + 22.0), DARK, Paint::Plain);
    b.block(at - Y * (flip * 2.0), vec3(17.6, 1.4, long + 22.6), HULL, Paint::Team);
    for i in 0..n {
        let foot = at + Z * (i as f32 * 54.0 - long);
        for (mesh, up) in [(&guns[0], 0.0), (&guns[1], 3.6)] {
            for v in mesh.iter().filter(|v| (v.kind as u32) & 256 == 0) {
                let mut v = *v;
                v.pos = [foot.x + v.pos[0] * k, foot.y + flip * (v.pos[1] + up) * k, foot.z + v.pos[2] * k];
                v.normal[1] *= flip;
                v.kind = ((v.kind as u32) & 7) as f32;
                b.out.push(v);
            }
        }
    }
}

/// The mouth of a hangar on a side: its middle, half its length and height.
fn bay(b: &mut Builder, at: Vec3, s: f32, long: f32, high: f32) {
    b.block(at, vec3(3.0, high + 3.5, long + 4.0), PALE, Paint::Plain);
    b.block(at + X * s, vec3(3.0, high + 1.0, long + 1.4), HULL, Paint::Team);
    b.block(at + X * (s * 1.6), vec3(3.0, high, long), [0.02, 0.05, 0.09], Paint::Plain);
    for i in 0..8 {
        let z = at.z - long + (i as f32 + 0.5) * long * 0.25;
        b.block(vec3(at.x + s * 4.7, at.y + high * 0.72, z), vec3(0.3, 0.7, long * 0.09), [0.55, 0.80, 1.0], Paint::Light);
        b.block(vec3(at.x + s * 4.7, at.y - high * 0.86, z), vec3(0.3, 0.5, long * 0.05), WARM, Paint::Light);
    }
}

/// Lamps on the inside of a well or ring, turned to the hole.
fn lamps(b: &mut Builder, axis: Vec3, r: f32, half: f32, n: usize) {
    let u = if axis.y.abs() > 0.5 { X } else { Y };
    let v = axis.cross(u);
    for i in 0..n {
        let a = (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU;
        let out = u * a.cos() + v * a.sin();
        let along = axis.cross(out);
        let at = out * (r - 0.6);
        b.quad([at - along * 5.0 - axis * half, at + along * 5.0 - axis * half, at + along * 5.0 + axis * half, at - along * 5.0 + axis * half], out * (r + 20.0), DARK, Paint::Engine);
    }
}

pub(super) fn concept(n: u32) -> Frigate {
    let mut b = Builder::default();
    let mut rng = Rng::new(7100 + n as u64);
    let guns = turrets();
    let (r, core, rings, engines, bridge);
    let b = &mut b;
    let rng = &mut rng;
    match n {
        // L'Anneau: a great ring that faces forward, a spine above, a keel below.
        1 => {
            r = 168.0;
            hoop(b, Vec3::ZERO, Z, [r, 232.0, 62.0], HULL, Paint::Plain, 64);
            hoop(b, Vec3::ZERO, Z, [r - 5.0, 212.0, 78.0], PALE, Paint::Plain, 64);
            for z in [-44.0, 44.0] {
                hoop(b, Z * z, Z, [228.0, 236.0, 5.0], HULL, Paint::Team, 64);
            }
            for i in 0..64 {
                let a = (i as f32 + 0.5) / 64.0 * std::f32::consts::TAU;
                let out = vec3(a.cos(), a.sin(), 0.0);
                if a.sin().abs() > 0.95 { continue; }
                for k in -3i32..=3 {
                    if (i * 5 + k * k * 3) % 4 != 1 {
                        b.block(out * 232.2 + Z * (k as f32 * 9.0), vec3(1.2, 1.2, 1.8), WARM, Paint::Light);
                    }
                }
            }
            lamps(b, Z, r - 5.0, 46.0, 20);
            hull(b, rng, &[(-700.0, 0.0, 60.0, 92.0, 50.0), (-520.0, 0.0, 92.0, 118.0, 62.0), (-300.0, 0.0, 176.0, 102.0, 52.0), (-90.0, 0.0, 232.0, 84.0, 46.0), (120.0, 0.0, 236.0, 72.0, 38.0), (300.0, 0.0, 228.0, 48.0, 25.0), (430.0, 0.0, 218.0, 14.0, 9.0)], 0.5, 170, HULL);
            hull(b, rng, &[(-700.0, 0.0, -60.0, 92.0, 50.0), (-520.0, 0.0, -96.0, 128.0, 66.0), (-300.0, 0.0, -182.0, 122.0, 58.0), (-90.0, 0.0, -236.0, 116.0, 52.0), (140.0, 0.0, -240.0, 110.0, 52.0), (420.0, 0.0, -222.0, 84.0, 46.0), (660.0, 0.0, -196.0, 44.0, 26.0), (800.0, 0.0, -180.0, 8.0, 6.0)], 0.5, 240, HULL);
            hull(b, rng, &[(-740.0, 0.0, 0.0, 104.0, 84.0), (-620.0, 0.0, 0.0, 142.0, 112.0), (-440.0, 0.0, 0.0, 138.0, 108.0), (-320.0, 0.0, 0.0, 70.0, 66.0), (-250.0, 0.0, 0.0, 40.0, 40.0)], 0.55, 90, HULL);
            b.both_sides(|b, s| {
                let mut rng = Rng::new(33);
                hull(b, &mut rng, &[(-520.0, s * 118.0, 0.0, 34.0, 30.0), (-260.0, s * 184.0, 0.0, 26.0, 26.0), (-60.0, s * 205.0, 0.0, 24.0, 26.0)], 0.5, 12, PALE);
            });
            tier(b, rng, 0.0, 66.0, [-300.0, -40.0], [262.0, 306.0]);
            tier(b, rng, 0.0, 40.0, [-250.0, -90.0], [306.0, 344.0]);
            bridge = vec3(0.0, 378.0, -160.0);
            tower_at(b, bridge, 340.0);
            for (x, z) in [(-50.0, 250.0), (50.0, 250.0)] {
                battery(b, &guns, vec3(x, -186.0, z), 3, false);
            }
            battery(b, &guns, vec3(0.0, -176.0, 420.0), 3, false);
            battery(b, &guns, vec3(0.0, 268.0, 120.0), 3, false);
            b.both_sides(|b, s| bay(b, vec3(s * 140.0, 0.0, -530.0), s, 76.0, 24.0));
            engines = vec![(vec3(54.0, 40.0, -752.0), 38.0), (vec3(-54.0, 40.0, -752.0), 38.0), (vec3(54.0, -40.0, -752.0), 38.0), (vec3(-54.0, -40.0, -752.0), 38.0)];
            core = 42.0;
            rings = [(146.0, Z, Z), (108.0, Z, Y)];
        }
        // Les Jumelles: two hulls that are not alike, the hole between them.
        2 => {
            r = 112.0;
            // The long one carries the fleet, the short one the guns.
            hull(b, rng, &[(-740.0, -190.0, 0.0, 84.0, 76.0), (-600.0, -196.0, 0.0, 108.0, 100.0), (-200.0, -206.0, 0.0, 98.0, 106.0), (200.0, -206.0, 0.0, 98.0, 100.0), (480.0, -192.0, -4.0, 92.0, 78.0), (700.0, -172.0, -10.0, 66.0, 48.0), (800.0, -160.0, -14.0, 30.0, 18.0)], 0.6, 330, HULL);
            hull(b, rng, &[(-640.0, 168.0, 6.0, 50.0, 46.0), (-520.0, 176.0, 6.0, 66.0, 66.0), (-120.0, 182.0, 8.0, 62.0, 70.0), (160.0, 180.0, 8.0, 58.0, 58.0), (380.0, 160.0, 8.0, 34.0, 30.0), (520.0, 144.0, 8.0, 6.0, 6.0)], 0.5, 150, HULL);
            for (z, w, h) in [(-430.0, 74.0, 50.0), (-190.0, 42.0, 34.0), (176.0, 34.0, 28.0)] {
                b.loft(&[rect(-10.0, 2.0, 130.0, h, z - w), rect(-10.0, 2.0, 130.0, h, z + w)], PALE, Paint::Plain);
                b.block(vec3(-10.0, h + 2.0, z), vec3(120.0, 1.2, w * 0.18), HULL, Paint::Team);
                for s in [-1.0, 1.0] {
                    storeys(b, rng, vec3(-100.0, -h + 8.0, z + s * (w + 0.3)), vec3(112.0, -h + 8.0, z + s * (w + 0.3)), Z * s, h * 2.0 - 14.0);
                }
            }
            for s in [-1.0f32, 1.0] {
                let at = vec3(if s < 0.0 { -109.0 } else { 120.0 }, 0.0, 0.0);
                hoop(b, at, X, [62.0, 86.0, 10.0], DARK, Paint::Plain, 48);
                hoop(b, at - X * (s * 10.5), X, [66.0, 74.0, 1.5], DARK, Paint::Engine, 48);
            }
            // The flight deck, with its lights.
            // It overhangs to port, on struts.
            b.block(vec3(-226.0, 109.0, -60.0), vec3(86.0, 5.0, 440.0), DARK, Paint::Plain);
            b.loft(&[rect(-226.0, 103.0, 84.0, 3.0, 380.0), rect(-226.0, 104.0, 70.0, 2.0, 470.0)], DARK, Paint::Plain);
            for i in 0..11 {
                let z = -460.0 + i as f32 * 80.0;
                b.loft(&[vec![vec3(-300.0, 60.0, z - 5.0), vec3(-292.0, 60.0, z - 5.0), vec3(-292.0, 60.0, z + 5.0), vec3(-300.0, 60.0, z + 5.0)], vec![vec3(-310.0, 105.0, z - 7.0), vec3(-250.0, 105.0, z - 7.0), vec3(-250.0, 105.0, z + 7.0), vec3(-310.0, 105.0, z + 7.0)]], PALE, Paint::Plain);
            }
            for i in 0..28 {
                for x in [-304.0, -226.0, -148.0] {
                    b.block(vec3(x, 114.6, -480.0 + i as f32 * 30.0), vec3(0.9, 0.5, if x == -226.0 { 7.0 } else { 2.0 }), if x == -226.0 { WARM } else { [0.55, 0.80, 1.0] }, Paint::Light);
                }
            }
            for (z, long) in [(-470.0, 70.0), (-40.0, 110.0), (290.0, 80.0)] {
                bay(b, vec3(-302.0, -6.0, z), -1.0, long, 26.0);
            }
            tier(b, rng, 180.0, 50.0, [-470.0, -200.0], [66.0, 124.0]);
            tier(b, rng, 184.0, 34.0, [-420.0, -250.0], [124.0, 178.0]);
            bridge = vec3(184.0, 214.0, -320.0);
            tower_at(b, bridge, 172.0);
            battery(b, &guns, vec3(180.0, 76.0, -70.0), 3, false);
            battery(b, &guns, vec3(176.0, 62.0, 130.0), 3, false);
            battery(b, &guns, vec3(180.0, -62.0, -60.0), 3, true);
            battery(b, &guns, vec3(-188.0, 80.0, 540.0), 3, false);
            engines = vec![(vec3(-236.0, 24.0, -752.0), 34.0), (vec3(-150.0, 24.0, -752.0), 34.0), (vec3(-193.0, -40.0, -752.0), 32.0), (vec3(170.0, 6.0, -652.0), 42.0)];
            core = 34.0;
            rings = [(96.0, X, X), (72.0, Z, vec3(0.0, 0.97, 0.243))];
        }
        // La Citadelle: a city built upwards and downwards around its hole.
        3 => {
            r = 104.0;
            hull(b, rng, &[(-700.0, 0.0, 0.0, 104.0, 58.0), (-560.0, 0.0, 0.0, 170.0, 78.0), (-300.0, 0.0, 0.0, 196.0, 84.0), (-116.0, 0.0, 0.0, 190.0, 84.0)], 0.5, 230, HULL);
            hull(b, rng, &[(116.0, 0.0, 0.0, 176.0, 80.0), (300.0, 0.0, 0.0, 142.0, 64.0), (560.0, 0.0, 0.0, 84.0, 42.0), (760.0, 0.0, 0.0, 22.0, 14.0)], 0.5, 170, HULL);
            // The hole shows on both sides, with floors over and under it.
            b.block(vec3(0.0, 128.0, 0.0), vec3(158.0, 26.0, 150.0), PALE, Paint::Plain);
            b.block(vec3(0.0, -128.0, 0.0), vec3(150.0, 26.0, 150.0), PALE, Paint::Plain);
            for s in [-1.0f32, 1.0] {
                storeys(b, rng, vec3(s * 158.4, 106.0, -140.0), vec3(s * 158.4, 106.0, 140.0), X * s, 42.0);
                storeys(b, rng, vec3(s * 150.4, -150.0, -140.0), vec3(s * 150.4, -150.0, 140.0), X * s, 42.0);
                hoop(b, X * (s * 148.0), X, [r - 4.0, 126.0, 8.0], DARK, Paint::Plain, 56);
                hoop(b, X * (s * 156.5), X, [r, r + 7.0, 1.4], DARK, Paint::Engine, 56);
            }
            tier(b, rng, 0.0, 140.0, [-500.0, 150.0], [82.0, 190.0]);
            tier(b, rng, 0.0, 104.0, [-420.0, 70.0], [190.0, 262.0]);
            tier(b, rng, 0.0, 70.0, [-330.0, -20.0], [262.0, 340.0]);
            tier(b, rng, 0.0, 40.0, [-260.0, -90.0], [340.0, 412.0]);
            tier(b, rng, 0.0, 130.0, [-430.0, 150.0], [-82.0, -184.0]);
            tier(b, rng, 0.0, 88.0, [-330.0, 50.0], [-184.0, -254.0]);
            tier(b, rng, 0.0, 48.0, [-230.0, -40.0], [-254.0, -336.0]);
            b.loft(&[rect(0.0, 0.0, 14.0, 14.0, 0.0), rect(0.0, 0.0, 2.0, 2.0, 1.0)].map(|r| r.into_iter().map(|p| vec3(p.x, -336.0 - p.z * 130.0, -140.0 + p.y)).collect::<Vec<_>>()), PALE, Paint::Plain);
            bridge = vec3(0.0, 450.0, -170.0);
            tower_at(b, bridge, 406.0);
            for s in [-1.0, 1.0] {
                battery(b, &guns, vec3(s * 84.0, 82.0, 250.0), 3, false);
                battery(b, &guns, vec3(s * 122.0, 196.0, 20.0), 3, false);
                bay(b, vec3(s * 196.0, -4.0, -330.0), s, 80.0, 26.0);
            }
            battery(b, &guns, vec3(0.0, 48.0, 470.0), 3, false);
            engines = vec![(vec3(70.0, 0.0, -712.0), 42.0), (vec3(-70.0, 0.0, -712.0), 42.0), (vec3(0.0, 126.0, -516.0), 34.0), (vec3(0.0, -124.0, -446.0), 34.0), (vec3(86.0, 130.0, -516.0), 24.0), (vec3(-86.0, 130.0, -516.0), 24.0)];
            core = 30.0;
            rings = [(88.0, X, X), (66.0, Z, vec3(0.0, 0.97, 0.243))];
        }
        // Le Marteau: all the guns ahead on a broad head, a neck around the hole.
        4 => {
            r = 100.0;
            hull(b, rng, &[(-760.0, 0.0, 0.0, 130.0, 62.0), (-620.0, 0.0, 0.0, 190.0, 92.0), (-360.0, 0.0, 0.0, 196.0, 96.0), (-170.0, 0.0, 0.0, 140.0, 78.0), (-104.0, 0.0, 0.0, 124.0, 70.0)], 0.5, 260, HULL);
            b.both_sides(|b, s| {
                let mut rng = Rng::new(61);
                hull(b, &mut rng, &[(-150.0, s * 110.0, 0.0, 28.0, 58.0), (0.0, s * 138.0, 0.0, 30.0, 52.0), (150.0, s * 120.0, 0.0, 30.0, 50.0), (400.0, s * 84.0, 0.0, 34.0, 46.0)], 0.6, 20, HULL);
            });
            hoop(b, Y * 50.0, Y, [r, 122.0, 9.0], DARK, Paint::Plain, 60);
            hoop(b, Y * -50.0, Y, [r, 122.0, 9.0], DARK, Paint::Plain, 60);
            hoop(b, Y * 60.0, Y, [104.0, 110.0, 2.0], DARK, Paint::Engine, 60);
            hoop(b, Y * -60.0, Y, [104.0, 110.0, 2.0], DARK, Paint::Engine, 60);
            hull(b, rng, &[(116.0, 0.0, 0.0, 84.0, 46.0), (420.0, 0.0, 0.0, 92.0, 52.0)], 0.6, 70, HULL);
            // The head, swept back.
            b.both_sides(|b, s| {
                let wing = |x: f32, z0: f32, z1: f32, h: f32| vec![vec3(s * x, -h * 0.4, z0), vec3(s * x, -h, z0 + 30.0), vec3(s * x, -h, z1 - 70.0), vec3(s * x, -h * 0.25, z1), vec3(s * x, h * 0.25, z1), vec3(s * x, h, z1 - 70.0), vec3(s * x, h, z0 + 30.0), vec3(s * x, h * 0.4, z0)];
                b.loft(&[wing(0.0, 400.0, 790.0, 64.0), wing(150.0, 400.0, 760.0, 58.0), wing(290.0, 410.0, 690.0, 44.0), wing(350.0, 430.0, 640.0, 24.0)], HULL, Paint::Plain);
                b.loft(&[wing(286.0, 380.0, 720.0, 50.0), wing(304.0, 380.0, 712.0, 50.0)], PALE, Paint::Plain);
                let mut rng = Rng::new(62);
                storeys(b, &mut rng, vec3(s * 20.0, -12.0, 788.0), vec3(s * 145.0, -12.0, 762.0), vec3(s * 0.2, 0.0, 1.0).normalized_or(Z), 26.0);
                storeys(b, &mut rng, vec3(s * 304.6, -18.0, 420.0), vec3(s * 304.6, -18.0, 660.0), X * s, 36.0);
                for i in 0..26 {
                    let (x, z) = (rng.range(20.0, 270.0), rng.range(450.0, 640.0));
                    b.block(vec3(s * x, 62.0 - x * 0.052, z), vec3(rng.range(3.0, 11.0), 2.0 + 0.1 * i as f32, rng.range(3.0, 16.0)), HULL, Paint::Plain);
                }
            });
            for x in [-225.0, -130.0, 130.0, 225.0] {
                battery(b, &guns, vec3(x, 67.0 - f32::abs(x) * 0.05, 560.0), 3, false);
                battery(b, &guns, vec3(x, -67.0 + f32::abs(x) * 0.05, 560.0), 3, true);
            }
            tier(b, rng, 0.0, 100.0, [-560.0, -210.0], [90.0, 140.0]);
            tier(b, rng, 0.0, 62.0, [-500.0, -270.0], [140.0, 190.0]);
            bridge = vec3(0.0, 226.0, -370.0);
            tower_at(b, bridge, 186.0);
            b.both_sides(|b, s| bay(b, vec3(s * 194.0, -4.0, -470.0), s, 86.0, 26.0));
            engines = vec![(vec3(0.0, 0.0, -772.0), 46.0), (vec3(92.0, 0.0, -772.0), 36.0), (vec3(-92.0, 0.0, -772.0), 36.0), (vec3(176.0, 0.0, -690.0), 26.0), (vec3(-176.0, 0.0, -690.0), 26.0)];
            core = 30.0;
            rings = [(86.0, Y, Y), (64.0, Y, X)];
        }
        // La Mâchoire: two jaws, one above the other, the hole in the open throat.
        _ => {
            r = 120.0;
            hull(b, rng, &[(-760.0, 0.0, 0.0, 116.0, 84.0), (-640.0, 0.0, 0.0, 168.0, 130.0), (-420.0, 0.0, 0.0, 182.0, 176.0), (-240.0, 0.0, 0.0, 168.0, 190.0), (-150.0, 0.0, 0.0, 128.0, 176.0)], 0.5, 260, HULL);
            hull(b, rng, &[(-420.0, 0.0, 112.0, 150.0, 70.0), (-200.0, 0.0, 170.0, 146.0, 56.0), (0.0, 0.0, 190.0, 134.0, 50.0), (200.0, 0.0, 176.0, 112.0, 46.0), (420.0, 0.0, 136.0, 78.0, 36.0), (590.0, 0.0, 92.0, 34.0, 18.0), (640.0, 0.0, 78.0, 8.0, 6.0)], 0.4, 190, HULL);
            hull(b, rng, &[(-420.0, 0.0, -112.0, 156.0, 74.0), (-200.0, 0.0, -174.0, 160.0, 64.0), (0.0, 0.0, -196.0, 154.0, 62.0), (240.0, 0.0, -184.0, 134.0, 60.0), (520.0, 0.0, -140.0, 96.0, 48.0), (730.0, 0.0, -88.0, 38.0, 22.0), (800.0, 0.0, -64.0, 7.0, 6.0)], 0.4, 210, HULL);
            // Ribs that hold the jaws apart, for people to cross by.
            b.both_sides(|b, s| {
                for (z, lean) in [(-120.0, 0.0), (150.0, 24.0)] {
                    let cut = |y: f32, z: f32, k: f32| [(-9.0, -15.0), (9.0, -15.0), (9.0, 15.0), (-9.0, 15.0)].map(|(a, c)| vec3(s * 126.0 + a * k, y, z + c * k)).to_vec();
                    b.loft(&[cut(-176.0, z - lean, 1.5), cut(-60.0, z, 1.0), cut(60.0, z, 1.0), cut(176.0, z - lean, 1.5)], PALE, Paint::Plain);
                    b.block(vec3(s * 135.5, 0.0, z), vec3(1.0, 70.0, 3.0), [1.0, 0.45, 0.2], Paint::Light);
                }
                // Teeth, which are emitters.
                for i in 0..9 {
                    let z = 190.0 + i as f32 * 42.0;
                    for (path, up) in [(-1.0, 1.0), (1.0, -1.0)] {
                        let c = if path > 0.0 { between(&[(200.0, 0.0, 130.0, 92.0, 0.0), (420.0, 0.0, 100.0, 62.0, 0.0), (590.0, 0.0, 74.0, 24.0, 0.0)], z) } else { between(&[(240.0, 0.0, -124.0, 112.0, 0.0), (520.0, 0.0, -92.0, 78.0, 0.0), (730.0, 0.0, -66.0, 26.0, 0.0)], z) };
                        let (x, y) = (s * c.3 * 0.55, c.2);
                        let tooth = |d: f32, k: f32| vec![vec3(x - 5.0 * k, y + up * d, z - 9.0 * k), vec3(x + 5.0 * k, y + up * d, z - 9.0 * k), vec3(x + 5.0 * k, y + up * d, z + 9.0 * k), vec3(x - 5.0 * k, y + up * d, z + 9.0 * k)];
                        b.loft(&[tooth(-4.0, 1.0), tooth(12.0, 0.7)], DARK, Paint::Plain);
                        b.loft(&[tooth(12.0, 0.7), tooth(20.0, 0.15)], DARK, Paint::Engine);
                    }
                }
            });
            for y in [-132.0, 138.0] {
                hoop(b, Y * y, Y, [44.0, 78.0, 7.0], DARK, Paint::Plain, 48);
                hoop(b, Y * (y - 8.0 * f32::signum(y)), Y, [50.0, 60.0, 1.5], DARK, Paint::Engine, 48);
            }
            tier(b, rng, 0.0, 92.0, [-430.0, -130.0], [190.0, 262.0]);
            tier(b, rng, 0.0, 52.0, [-370.0, -200.0], [262.0, 312.0]);
            bridge = vec3(0.0, 348.0, -285.0);
            tower_at(b, bridge, 306.0);
            b.both_sides(|b, s| {
                battery(b, &guns, vec3(s * 52.0, 236.0, 90.0), 3, false);
                battery(b, &guns, vec3(s * 62.0, -252.0, 130.0), 3, true);
                bay(b, vec3(s * 176.0, 0.0, -420.0), s, 84.0, 28.0);
            });
            battery(b, &guns, vec3(0.0, 182.0, 360.0), 3, false);
            engines = vec![(vec3(56.0, 42.0, -772.0), 38.0), (vec3(-56.0, 42.0, -772.0), 38.0), (vec3(56.0, -42.0, -772.0), 38.0), (vec3(-56.0, -42.0, -772.0), 38.0)];
            core = 36.0;
            rings = [(104.0, Y, Y), (78.0, Y, X)];
        }
    }
    let _ = (r, 0);
    for &(at, r) in &engines {
        nozzle(b, at - Z * 24.0, r);
    }
    Frigate { hull: std::mem::take(&mut b.out), core, rings, engines: engines.iter().map(|&(at, r)| (at - Z * 26.0, r * 1.5)).collect(), bridge }
}
