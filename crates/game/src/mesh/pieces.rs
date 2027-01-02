//! What a hull looks like once it is open, and the pieces of a ship that has broken
//! up. Where those are is worked out by `battle_core::wrecks`.

use super::*;
use super::wreck::{WRECK, at, rib, wave};
use battle_core::parts::{ZONES, parts, zone_at};
use battle_core::wrecks::{piece_of, pieces};

/// Added to `Vertex::kind` for what sticks out of a zone of the hull once it is
/// open: this many times its number, from 1.
pub(super) const ZONE: u32 = 1024;

/// Meshes of the pieces of blue frigates, red ones, and fighters, then a torn plate.
pub const MESHES: usize = 7 * 4 + 4 + 1;
pub const PLATE: usize = MESHES - 1;
/// The place of a piece among those.
pub fn mesh_of(class: Class, team: Team, number: usize) -> usize {
    number + match (class, team) {
        (Class::Fighter, _) => 28,
        _ => 7 * Model::of(class, team) as usize,
    }
}

fn normal(v: &Vertex) -> Vec3 {
    vec3(v.normal[0], v.normal[1], v.normal[2])
}

/// Bent plates and beams around the holes of each zone.
pub(super) fn open_zones(mesh: &mut Vec<Vertex>, model: Model) {
    let mut by_zone: [Vec<[Vertex; 3]>; ZONES] = std::array::from_fn(|_| Vec::new());
    let mut rng = Rng::new(41);
    let k = model.scale();
    // How much bigger what sticks out is, and how many.
    let (big, many) = if model.mother() { (2.6, 70) } else { (1.0, 26) };
    let mut b = Builder::default();
    // Large triangles cross several zones: points are picked all over them.
    for t in mesh.chunks_exact(3).filter(|t| (t[0].kind as u32) < 2) {
        let area = (at(&t[1]) - at(&t[0])).cross(at(&t[2]) - at(&t[0])).length() * 0.5;
        for _ in 0..(area / (22.0 * k * k) + rng.unit()) as usize {
            let (u, v) = (rng.unit(), rng.unit());
            let (u, v) = if u + v > 1.0 { (1.0 - u, 1.0 - v) } else { (u, v) };
            let p = at(&t[0]) + (at(&t[1]) - at(&t[0])) * u + (at(&t[2]) - at(&t[0])) * v;
            let mut spot = [t[0], t[1], t[2]];
            spot[0].pos = [p.x, p.y, p.z];
            by_zone[zone_at(model, p)].push(spot);
        }
    }
    for (zone, spots) in by_zone.iter().enumerate().filter(|z| !z.1.is_empty()) {
        b.tag = (zone as u32 + 1) * ZONE;
        for k in 0..many {
            let t = &spots[(rng.unit() * spots.len() as f32) as usize % spots.len()];
            let (p, n) = (at(&t[0]), normal(&t[0]));
            let along = (at(&t[2]) - at(&t[1])).normalized_or(Vec3::FORWARD);
            let across = n.cross(along);
            if k % 2 == 0 {
                let lean = (n * rng.range(0.5, 1.3) + along * rng.range(-0.8, 0.8) + across * rng.range(-0.8, 0.8)).normalized_or(n);
                rib(&mut b, p - n * (1.5 * big), p + lean * (rng.range(2.0, 5.5) * big), rng.range(0.12, 0.3) * big);
                continue;
            }
            // Peeled off, held by one side.
            let (wide, long) = (rng.range(1.0, 2.6) * big, rng.range(1.8, 4.6) * big);
            let up = n * rng.range(0.45, 1.1) + across * 0.8;
            let tip = p + up * long;
            let (a, c) = (p - along * wide, p + along * wide);
            let (d, e) = (tip + along * (wide * rng.range(0.2, 1.0)), tip - along * (wide * rng.range(0.2, 1.0)));
            let burnt = t[1].color.map(|c| c * rng.range(0.18, 0.5));
            b.quad([a, c, d, e], p - n * 9.0, burnt, Paint::Plain);
            b.quad([d, e, e + up * (0.22 * big), d + up * (0.22 * big)], p - n * 9.0, burnt, Paint::Hot);
        }
    }
    mesh.extend(b.out);
}

/// Every mesh of `MESHES`.
pub fn all() -> [Vec<Vertex>; MESHES] {
    let cut = |class, team, mesh: &[Vertex]| break_up(class, team, mesh);
    let mut out: Vec<Vec<Vertex>> = Vec::with_capacity(MESHES);
    for model in Model::ALL {
        out.extend(cut(model.class(), model.team(), &frigates::big_ship(model).hull));
    }
    out.extend(cut(Class::Fighter, Team::Blue, &fighter()));
    out.push(plate());
    out.try_into().unwrap_or_else(|_| unreachable!("as many as pieces"))
}

/// Cuts a ship along uneven edges.
fn break_up(class: Class, team: Team, mesh: &[Vertex]) -> Vec<Vec<Vertex>> {
    let (big, s) = (class.big(), if class.big() { Model::of(class, team).scale() } else { 1.0 });
    let all = parts(class, team);
    // How far the edges wander, how small the bits are there, and how far the
    // metal is hot, then charred.
    let (amp, scale, small, hot, char) = if big { (4.5 * s, 0.16 / s, 2.2 * s, 0.8 * s, 7.0 * s) } else { (0.35, 2.2, 0.28, 0.10, 0.7) };
    let owner = |p: Vec3| {
        let q = p * scale;
        piece_of(class, team, p + vec3(wave(q, 1.0), wave(q, 4.0), wave(q, 8.0)) * amp)
    };
    let near_cut = |p: Vec3, r: f32| {
        let n = owner(p);
        [vec3(r, 0.0, 0.0), vec3(0.0, r, 0.0), vec3(0.0, 0.0, r)].into_iter().any(|d| owner(p + d) != n || owner(p - d) != n)
    };
    let mut out: Vec<Vec<Vertex>> = pieces(class, team).iter().map(|_| Vec::new()).collect();
    for t in mesh.chunks_exact(3) {
        let code = t[0].kind as u32;
        if code >= ZONE {
            continue;
        }
        let part = (code >> 3) & 31;
        if part > 0 {
            // Whole, or already in ruins. Nothing runs any more.
            let n = piece_of(class, team, all[part as usize - 1].pos);
            let off = code & WRECK == 0 && (2..=3).contains(&(code & 7));
            out[n].extend(t.iter().map(|v| if off { Vertex { color: DARK, kind: (code & !7) as f32, ..*v } } else { *v }));
            continue;
        }
        let paint = if (2..=3).contains(&code) { 0 } else { code };
        let color = if paint == code { t[0].color } else { DARK };
        let mut todo = vec![[at(&t[0]), at(&t[1]), at(&t[2])]];
        while let Some(c) = todo.pop() {
            let side = |i: usize| (c[(i + 1) % 3] - c[i]).length();
            let longest = (0..3).max_by(|&i, &j| side(i).total_cmp(&side(j))).unwrap_or(0);
            let long = side(longest);
            let middle = (c[0] + c[1] + c[2]) * (1.0 / 3.0);
            let n = owner(middle);
            if long > small && (c.iter().any(|p| owner(*p) != n) || near_cut(middle, (long * 0.6).max(char))) {
                let (p, q, r) = (c[longest], c[(longest + 1) % 3], c[(longest + 2) % 3]);
                let m = (p + q) * 0.5;
                todo.extend([[p, m, r], [m, q, r]]);
                continue;
            }
            let (color, paint) = if long <= small && near_cut(middle, hot) {
                (color, Paint::Hot as u32)
            } else if long <= small && near_cut(middle, char * (0.5 + 0.5 * wave(middle * scale, 2.0).abs())) {
                (color.map(|c| c * 0.25), 0)
            } else {
                (color, paint)
            };
            out[n].extend([0, 1, 2].map(|i| Vertex { pos: [c[i].x, c[i].y, c[i].z], normal: t[0].normal, color, kind: paint as f32 }));
        }
    }
    for (n, piece) in out.iter_mut().enumerate() {
        let mut b = Builder::default();
        inside(&mut b, class, team, n, &owner);
        piece.extend(b.out);
    }
    out
}

/// The decks, walls and beams of a piece, laid bare where it was torn off.
fn inside(b: &mut Builder, class: Class, team: Team, n: usize, owner: &dyn Fn(Vec3) -> usize) {
    let big = class.big();
    let k = if big { Model::of(class, team).scale() } else { 0.1 };
    let mut rng = Rng::new(n as u64 + 7);
    for block in &pieces(class, team)[n].blocks {
        let (low, high) = (block.low, block.high);
        let half = (high - low) * 0.5;
        let skin = (half.x.min(half.y) * 0.3).min(4.0 * k);
        let middle = (low + high) * 0.5;
        // Is the ship cut at this end?
        let cut = |z: f32| owner(vec3(middle.x, middle.y, z)) != n;
        let end = |rng: &mut Rng, to: f32, sign: f32| to + sign * if cut(to + sign * 7.0 * k) { rng.range(-3.0, 6.0) * k } else { -2.5 * k };
        const STRIPS: usize = 5;
        let decks = ((high.y - low.y) / (5.0 * k)) as usize;
        for deck in 1..decks.max(2) {
            let y = low.y + (high.y - low.y) * deck as f32 / decks.max(2) as f32;
            for s in 0..STRIPS {
                let wide = (half.x - skin) / STRIPS as f32;
                let x = low.x + skin + wide * (2.0 * s as f32 + 1.0);
                let (back, front) = (end(&mut rng, low.z, -1.0), end(&mut rng, high.z, 1.0));
                if front - back > 1.0 * k {
                    let grey = rng.range(0.7, 1.6);
                    b.block(vec3(x, y, (back + front) * 0.5), vec3(wide * 0.98, 0.22 * k, (front - back) * 0.5), DARK.map(|c| c * grey), Paint::Plain);
                }
            }
        }
        for (z, sign) in [(low.z, -1.0), (high.z, 1.0)] {
            if !cut(z + sign * 7.0 * k) {
                continue;
            }
            b.block(vec3(middle.x, middle.y, z - sign * 5.0 * k), vec3(half.x - skin, half.y - skin, 0.3 * k), DARK, Paint::Plain);
            // Beams of the frame, bent by the blast.
            for _ in 0..14 {
                let around = rng.range(0.0, std::f32::consts::TAU);
                let edge = vec3(middle.x + half.x * 0.9 * around.cos(), middle.y + half.y * 0.9 * around.sin(), z - sign * 4.0 * k);
                let tip = edge + vec3(around.cos() * rng.range(-2.0, 3.5), around.sin() * rng.range(-2.0, 3.5), sign * rng.range(5.0, 13.0)) * k;
                rib(b, edge, tip, rng.range(0.2, 0.45) * k);
            }
        }
    }
}

/// A torn piece of armour, about 1 metre across.
fn plate() -> Vec<Vertex> {
    let mut b = Builder::default();
    let mut rng = Rng::new(12);
    let edge: Vec<Vec3> = (0..9)
        .map(|i| {
            let a = i as f32 / 9.0 * std::f32::consts::TAU;
            let r = rng.range(0.25, 0.6);
            vec3(a.cos() * r, 0.16 * wave(vec3(a.cos(), 0.0, a.sin()) * 1.4, 1.0), a.sin() * r * 1.5)
        })
        .collect();
    let under: Vec<Vec3> = edge.iter().map(|p| *p * 0.94 - vec3(0.0, 0.05, 0.0)).collect();
    b.loft(&[edge.clone(), under], HULL.map(|c| c * 0.5), Paint::Plain);
    for i in (0..9).step_by(3) {
        rib(&mut b, edge[i] * 0.7, edge[i] * 1.5 + vec3(0.0, 0.1, 0.0), 0.02);
    }
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_make_up_the_whole_ship() {
        let all = all();
        for (class, team) in [(Class::Frigate, Team::Blue), (Class::Frigate, Team::Red), (Class::Mothership, Team::Blue), (Class::Mothership, Team::Red), (Class::Fighter, Team::Blue)] {
            for (n, p) in pieces(class, team).iter().enumerate() {
                let mesh = &all[mesh_of(class, team, n)];
                let far = mesh.iter().map(|v| (at(v) - p.middle).length()).fold(0.0, f32::max);
                println!("{class:?} {team:?} {n}: {} triangles, {far:.0} m for {:.0}", mesh.len() / 3, p.radius);
                assert!(mesh.len() > 300 && far < p.radius * 1.5 + 14.0 * if class == Class::Mothership { 6.0 } else { 1.0 });
            }
        }
        assert!(all.iter().map(|m| m.len()).sum::<usize>() < 6_000_000);
    }
}
