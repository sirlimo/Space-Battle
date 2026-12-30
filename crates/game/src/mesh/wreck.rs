//! What is left of a part once it is destroyed.
//!
//! A ship's mesh holds both: each part as it is new, and as a wreck. The number
//! kept in `Vertex::kind` tells which part a triangle belongs to and in which state
//! to show it, and `ship_vertex` drops those that do not apply. It is the paint,
//! plus 8 times the number of the part (from 1), plus `WRECK` or `BRIDGE`.

use std::collections::BTreeMap;

use super::*;
use battle_core::parts::parts;

/// For what is a part of its own, like a turret.
pub(super) const ALL: u32 = 31 * 8;
pub(super) const WRECK: u32 = 256;
/// Not drawn for a player who stands on this bridge.
pub(super) const BRIDGE: u32 = 512;

/// The tag of the `n`th part of this kind.
pub(super) fn tag_of(class: Class, team: Team, kind: Kind, n: usize) -> u32 {
    let found = parts(class, team).iter().enumerate().filter(|(_, p)| p.kind == kind).nth(n);
    found.map_or(0, |(i, _)| (i as u32 + 1) * 8)
}

/// Adds a wreck for every part of this mesh.
pub(super) fn wrecks(mesh: &mut Vec<Vertex>) {
    let mut by_part: BTreeMap<u32, Vec<[Vertex; 3]>> = BTreeMap::new();
    for t in mesh.chunks_exact(3) {
        let tag = t[0].kind as u32 & !7;
        if tag != 0 {
            by_part.entry(tag).or_default().push([t[0], t[1], t[2]]);
        }
    }
    for (tag, part) in by_part {
        let mut b = Builder { tag: tag | WRECK, ..Builder::default() };
        tear(&mut b, &part, tag as u64 + part.len() as u64);
        mesh.extend(b.out);
    }
}

pub(super) fn at(v: &Vertex) -> Vec3 {
    vec3(v.pos[0], v.pos[1], v.pos[2])
}

/// Smooth noise around 0, from about -1 to 1.
pub(super) fn wave(p: Vec3, seed: f32) -> f32 {
    let a = (p.x * 1.7 + p.y * 2.3 + seed).sin() + (p.y * 1.9 - p.z * 2.6 + seed * 1.7).sin();
    let b = (p.z * 1.3 + p.x * 3.1 - seed * 0.6).sin() * (p.y * 3.7 + p.z * 2.1 + seed).cos();
    (a + b) / 2.4
}

/// Tears a large bite out of a part, along an uneven edge that still glows, bends
/// what is left near it, and shows ribs and machinery inside.
fn tear(b: &mut Builder, part: &[[Vertex; 3]], seed: u64) {
    let mut rng = Rng::new(seed);
    let all = || part.iter().flatten().map(at);
    let low = all().reduce(|a, p| vec3(a.x.min(p.x), a.y.min(p.y), a.z.min(p.z))).unwrap_or(Vec3::ZERO);
    let high = all().reduce(|a, p| vec3(a.x.max(p.x), a.y.max(p.y), a.z.max(p.z))).unwrap_or(Vec3::ZERO);
    let (centre, half) = ((low + high) * 0.5, (high - low) * 0.5);
    let shape = |p: Vec3| vec3((p.x - centre.x) / half.x.max(0.01), (p.y - centre.y) / half.y.max(0.01), (p.z - centre.z) / half.z.max(0.01));
    let size = half.x.max(half.y).max(half.z);
    // From the far end of what is long, from the top of the rest.
    let long = half.z > 2.2 * half.x.max(half.y);
    let bite = if long {
        let end = if centre.z < 0.0 { -1.0 } else { 1.0 };
        vec3(0.15, 0.3, end)
    } else {
        vec3(if rng.unit() < 0.5 { 0.75 } else { -0.75 }, 0.6, 0.55)
    };
    let phase = seed as f32 % 97.0;
    // Above 0, it is gone.
    let gone = |p: Vec3| {
        let q = shape(p);
        q.dot(bite) + 0.55 * wave(q * 1.6, phase) + 0.12 * wave(q * 5.5, phase + 3.0) - 0.12
    };
    // The same for all triangles that share a corner, so that no gap opens.
    let bend = |p: Vec3| {
        let near = (1.0 + gone(p) / 0.55).clamp(0.0, 1.0);
        let q = shape(p) * 3.2;
        let push = vec3(wave(q, 1.0 + phase), wave(q, 5.0 + phase) - 0.5, wave(q, 9.0 + phase));
        p + push * (0.09 * size * near * near)
    };
    let step = size * 0.12;
    for t in part {
        let paint = t[0].kind as u32 & 7;
        let color = t[0].color;
        let outwards = vec3(t[0].normal[0], t[0].normal[1], t[0].normal[2]);
        // Edges of the plates that are gone stay as ribs.
        let c = [at(&t[0]), at(&t[1]), at(&t[2])];
        for i in 0..3 {
            let (p, q) = (c[i], c[(i + 1) % 3]);
            let edge = q - p;
            if edge.length() > size * 0.3 && gone((p + q) * 0.5) > 0.0 && rng.unit() < 0.16 {
                let end = p + edge * rng.range(0.45, 0.95);
                rib(b, bend(p), bend(end) + rng.in_box(size * 0.09), size * 0.022);
            }
        }
        let mut pieces = vec![(c, 0)];
        while let Some((c, depth)) = pieces.pop() {
            let longest = (0..3).max_by(|&i, &j| (c[(i + 1) % 3] - c[i]).length().total_cmp(&(c[(j + 1) % 3] - c[j]).length())).unwrap_or(0);
            let (p, q, r) = (c[longest], c[(longest + 1) % 3], c[(longest + 2) % 3]);
            if (q - p).length() > step && depth < 10 {
                let m = (p + q) * 0.5;
                pieces.extend([([p, m, r], depth + 1), ([m, q, r], depth + 1)]);
                continue;
            }
            let middle = (p + q + r) * (1.0 / 3.0);
            let g = gone(middle);
            if g > 0.0 {
                continue;
            }
            let corners = [p, q, r].map(bend);
            let hot = g > -0.07;
            // Lamps and flames are out, plates near the edge are charred.
            let color = if paint >= 2 { DARK } else { color.map(|c| c * (0.30 + 0.55 * (-g * 1.1).clamp(0.0, 1.0))) };
            let kept = if hot { Paint::Hot } else if paint == Paint::Team as u32 && g < -0.4 { Paint::Team } else { Paint::Plain };
            b.tri(corners, (corners[0] + corners[1] + corners[2]) * (1.0 / 3.0) - outwards * size, color, kept);
        }
    }
    // Machinery laid bare, just under the skin: a ring is empty in its middle.
    let mut made = 0;
    for _ in 0..200 {
        let t = &part[((rng.unit() * part.len() as f32) as usize).min(part.len() - 1)];
        let (u, v) = (rng.unit(), rng.unit());
        let p = at(&t[0]) + (at(&t[1]) - at(&t[0])) * u + (at(&t[2]) - at(&t[0])) * (v * (1.0 - u));
        let p = p - vec3(t[0].normal[0], t[0].normal[1], t[0].normal[2]) * (size * 0.06);
        if made < 14 && (-0.55..0.12).contains(&gone(p)) {
            made += 1;
            let mut r = || rng.range(0.02, 0.075) * size;
            let r = vec3(r(), r(), r());
            b.block(p, r, DARK.map(|c| c * rng.range(0.6, 2.2)), if made % 5 == 0 { Paint::Hot } else { Paint::Plain });
        }
    }
}

/// A thin beam from one point to another.
pub(super) fn rib(b: &mut Builder, from: Vec3, to: Vec3, half: f32) {
    let along = (to - from).normalized_or(Vec3::FORWARD);
    let aside = along.cross(if along.y.abs() > 0.8 { vec3(1.0, 0.0, 0.0) } else { vec3(0.0, 1.0, 0.0) }).normalized_or(Vec3::FORWARD);
    let up = aside.cross(along);
    let cut = |p: Vec3, r: f32| vec![p + aside * r, p + up * r, p - aside * r, p - up * r];
    b.loft(&[cut(from, half), cut(to, half * 0.6)], DARK.map(|c| c * 1.5), Paint::Plain);
}
