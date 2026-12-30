//! The inside of a frigate's bridge, and those who work there.
//!
//! The origin is on the floor of the walkway, amidships. That walkway leads to the
//! windows, between two pits where the crew sit at their consoles.

use super::*;

/// The eyes of the admiral, seated on the dais at the head of the walkway.
pub const EYE: Vec3 = vec3(0.0, DAIS + 1.32, -2.52);
/// To the right and forwards: that seat, and where one stands after getting up.
pub const SEAT: [f32; 2] = [0.0, -2.7];
pub const RISE: [f32; 2] = [0.0, -1.85];
/// Top of the dais, and its steps from the top down: half their width, where
/// they start and end, and their height.
const DAIS: f32 = 0.9;
const TIERS: [(f32, f32, f32, f32); 3] = [(0.95, -3.7, -1.5, DAIS), (1.3, -4.05, -1.15, 0.6), (1.6, -4.4, -0.8, 0.3)];
/// The projector in front of the admiral: where on the walkway, and how high its
/// hologram floats.
pub const TABLE: f32 = 0.75;
pub const FLOATS: f32 = 1.34;
/// Depth of the pits.
const PIT: f32 = -1.6;

const WALL: [f32; 3] = [0.30, 0.32, 0.36];
const FLOOR: [f32; 3] = [0.13, 0.14, 0.17];
const TRIM: [f32; 3] = [0.20, 0.22, 0.26];
const CYAN: [f32; 3] = [0.20, 0.75, 1.0];
const AMBER: [f32; 3] = [1.0, 0.55, 0.15];
const GREEN: [f32; 3] = [0.25, 1.0, 0.55];
const LAMP: [f32; 3] = [0.75, 0.88, 1.0];

const CLOTH: [f32; 3] = [0.15, 0.17, 0.21];
const OFFICER: [f32; 3] = [0.34, 0.36, 0.38];
const BOOT: [f32; 3] = [0.03, 0.03, 0.035];
const SKIN: [f32; 3] = [0.55, 0.38, 0.28];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pose {
    /// At a console, hands on the keys.
    Seated,
    Standing,
    /// To and fro along the ship, this far each way.
    Walking(f32),
}

#[derive(Clone, Copy)]
pub struct Sailor {
    pub at: Vec3,
    /// Which way they face: 0 to the bow, positive to the right.
    pub turn: f32,
    pub pose: Pose,
    pub officer: bool,
}

/// Where the rows of consoles are in the pits.
const ROWS: [f32; 4] = [-3.1, -0.4, 2.3, 5.0];

/// Along the ship, the desks beside the side windows.
const SIDE_DESKS: [f32; 2] = [-1.6, 3.4];

/// Can one see out in this direction from there, or is there a wall or the floor?
/// The floor is glass near the windows.
pub fn seen_from(eye: Vec3, dir: Vec3) -> bool {
    let reach = |at: f32, d: f32, low: f32, high: f32| if d.abs() < 1e-6 { f32::MAX } else { ((if d > 0.0 { high } else { low }) - at) / d };
    let (side, height, along) = (reach(eye.x, dir.x, -10.0, 10.0), reach(eye.y, dir.y, PIT, 7.0), reach(eye.z, dir.z, -10.4, 10.7));
    let out = eye + dir * side.min(height).min(along);
    if along <= side && along <= height {
        return dir.z > 0.0;
    }
    if height < side && dir.y < 0.0 {
        return out.z > 7.2;
    }
    // Between the windows and the glass of the pits, the gallery is solid.
    let crossing = |x: f32| eye.y + dir.y * (x * dir.x.signum() - eye.x) / dir.x;
    out.z > -4.4 && (out.z > 7.2 || !(crossing(7.5) > 0.0 && crossing(8.9) < 0.0))
}

/// Height of the floor there, None outside the room.
pub fn floor_at(x: f32, z: f32) -> Option<f32> {
    let side = x.abs();
    // The lift is behind the back wall.
    if side > 9.2 || !(-10.1..=10.2).contains(&z) && !(side <= 1.1 && (-10.41..-10.0).contains(&z)) {
        return None;
    }
    if let Some(t) = TIERS.iter().find(|t| side <= t.0 && (t.1..=t.2).contains(&z)) {
        return Some(t.3);
    }
    let pit = (1.72..7.47).contains(&side) && (-4.9..7.0).contains(&z);
    if !pit {
        return Some(0.0);
    }
    // Steps down from the back.
    let step = if side > 6.4 && z < -3.3 { ((-3.3 - z) / 0.3).ceil() } else { 0.0 };
    Some((PIT + 0.27 * step).min(0.0))
}

/// The nearest place beside the projector for someone who would walk into it.
pub fn around_table([x, z]: [f32; 2], room: f32) -> [f32; 2] {
    // Whoever walks straight at it goes round by the right.
    let x = if x.abs() < 0.01 { 0.01 } else { x };
    let far = x.hypot(z - TABLE);
    let out = (0.551 + room).max(far) / far;
    [x * out, TABLE + (z - TABLE) * out]
}

/// Is a console within `room` of there, for someone on a floor this high?
pub fn desk_at(x: f32, z: f32, room: f32, floor: f32) -> bool {
    let table = floor > -0.1 && floor < 0.1 && x.hypot(z - TABLE) < 0.55 + room;
    table || floor < -1.0 && ROWS.iter().any(|row| (row + 0.5 - room..row + 1.15 + room).contains(&z) && [3.3, 5.6].iter().any(|c| (x.abs() - c).abs() < 0.98 + room))
}

pub fn crew() -> Vec<Sailor> {
    let mut all = Vec::new();
    let sailor = |x: f32, y: f32, z: f32, turn: f32, pose, officer| Sailor { at: vec3(x, y, z), turn, pose, officer };
    for s in [-1.0, 1.0] {
        for (i, z) in ROWS.into_iter().enumerate() {
            all.push(sailor(s * 3.3, PIT, z, 0.0, Pose::Seated, false));
            // One seat is empty: its sailor is up, see below.
            if i != 1 || s > 0.0 {
                all.push(sailor(s * 5.6, PIT, z, 0.0, Pose::Seated, false));
            }
        }
        // At the consoles along the sides.
        for z in SIDE_DESKS {
            all.push(sailor(s * 8.55, 0.0, z, s * 1.57, Pose::Standing, false));
        }
        // On guard at the lift.
        all.push(sailor(s * 2.2, 0.0, -9.0, 0.0, Pose::Standing, false));
    }
    all.push(sailor(-3.9, 0.0, 8.3, 0.25, Pose::Standing, true));
    all.push(sailor(4.8, 0.0, 8.5, -0.3, Pose::Standing, true));
    all.push(sailor(5.7, 0.0, 8.0, -1.9, Pose::Standing, false));
    all.push(sailor(-7.0, PIT, 0.5, 1.2, Pose::Standing, false));
    all.push(sailor(8.0, 0.0, 1.0, 0.0, Pose::Walking(3.2), true));
    all
}

/// The room, then what a sailor is made of: body seated, body standing, head,
/// both arms held out to a console, one leg of a walker, and an officer standing
/// with their hands behind their back. Bodies stand on the origin; the others
/// turn around it.
pub const MESHES: usize = 7;
pub fn meshes() -> [Vec<Vertex>; MESHES] {
    [room(), seated(), torso(CLOTH, true), head(), arms(), leg(), torso(OFFICER, false)]
}

/// How high the head, the arms and the hips are.
pub const NECK: [f32; 2] = [1.17, 1.52];
pub const SHOULDER: [f32; 2] = [1.02, 1.37];
pub const HIP: f32 = 0.88;

fn slab(x: f32, z: f32, y: f32, w: f32, d: f32) -> Vec<Vec3> {
    // Corners cut off, so that people do not look like boxes.
    let c = w.min(d) * 0.45;
    [(-w, -d + c), (-w + c, -d), (w - c, -d), (w, -d + c), (w, d - c), (w - c, d), (-w + c, d), (-w, d - c)].map(|(a, b)| vec3(x + a, y, z + b)).to_vec()
}

fn seated() -> Vec<Vertex> {
    let mut b = Builder::default();
    // The seat.
    b.block(vec3(0.0, 0.22, -0.05), vec3(0.07, 0.22, 0.07), TRIM, Paint::Plain);
    b.block(vec3(0.0, 0.46, 0.0), vec3(0.26, 0.05, 0.27), BOOT, Paint::Plain);
    b.block(vec3(0.0, 0.86, -0.30), vec3(0.23, 0.32, 0.04), TRIM, Paint::Plain);
    b.loft(&[slab(0.0, -0.08, 0.50, 0.19, 0.14), slab(0.0, -0.06, 0.78, 0.18, 0.12), slab(0.0, -0.03, 1.02, 0.25, 0.13), slab(0.0, -0.02, 1.13, 0.10, 0.08)], CLOTH, Paint::Plain);
    b.both_sides(|b, s| {
        b.loft(&[rect(s * 0.11, 0.58, 0.085, 0.08, -0.05), rect(s * 0.13, 0.56, 0.07, 0.07, 0.42)], CLOTH, Paint::Plain);
        b.loft(&[slab(s * 0.13, 0.42, 0.0, 0.055, 0.07), slab(s * 0.13, 0.40, 0.55, 0.06, 0.065)], BOOT, Paint::Plain);
        b.block(vec3(s * 0.20, 1.055, -0.03), vec3(0.05, 0.012, 0.07), HULL, Paint::Team);
    });
    b.out
}

/// Standing. Arms along the body, or behind the back for an officer.
fn torso(cloth: [f32; 3], sailor: bool) -> Vec<Vertex> {
    let mut b = Builder::default();
    b.loft(&[slab(0.0, 0.0, HIP - 0.06, 0.17, 0.12), slab(0.0, 0.0, 1.10, 0.16, 0.11), slab(0.0, 0.0, 1.36, 0.23, 0.13), slab(0.0, 0.0, 1.48, 0.09, 0.08)], cloth, Paint::Plain);
    b.loft(&[slab(0.0, 0.0, 0.92, 0.175, 0.125), slab(0.0, 0.0, 0.98, 0.17, 0.12)], BOOT, Paint::Plain);
    b.both_sides(|b, s| {
        b.block(vec3(s * 0.17, 1.395, 0.0), vec3(0.055, 0.012, 0.07), HULL, Paint::Team);
        if sailor {
            b.loft(&[slab(s * 0.27, 0.0, 1.38, 0.055, 0.065), slab(s * 0.29, 0.02, 1.08, 0.05, 0.055), slab(s * 0.28, 0.08, 0.82, 0.04, 0.045)], cloth, Paint::Plain);
            b.loft(&[slab(s * 0.28, 0.08, 0.72, 0.03, 0.04), slab(s * 0.28, 0.08, 0.82, 0.035, 0.045)], SKIN, Paint::Plain);
        } else {
            b.loft(&[slab(s * 0.27, 0.0, 1.38, 0.055, 0.065), slab(s * 0.29, -0.06, 1.10, 0.05, 0.055)], cloth, Paint::Plain);
            b.loft(&[slab(s * 0.29, -0.06, 1.12, 0.05, 0.055), slab(s * 0.08, -0.17, 0.94, 0.05, 0.04)], cloth, Paint::Plain);
        }
    });
    if !sailor {
        // Medals.
        b.block(vec3(0.09, 1.27, 0.125), vec3(0.045, 0.02, 0.006), AMBER, Paint::Light);
    }
    b.out
}

/// Around the neck.
fn head() -> Vec<Vertex> {
    let mut b = Builder::default();
    b.loft(&[slab(0.0, 0.0, -0.06, 0.05, 0.05), slab(0.0, 0.0, 0.04, 0.055, 0.06)], SKIN, Paint::Plain);
    b.loft(&[slab(0.0, 0.02, 0.02, 0.055, 0.07), slab(0.0, 0.01, 0.10, 0.08, 0.10), slab(0.0, 0.0, 0.20, 0.08, 0.10)], SKIN, Paint::Plain);
    // Cap, with its peak.
    b.loft(&[slab(0.0, -0.01, 0.18, 0.092, 0.115), slab(0.0, -0.01, 0.225, 0.095, 0.118)], HULL, Paint::Team);
    b.loft(&[slab(0.0, -0.01, 0.225, 0.10, 0.125), slab(0.0, -0.02, 0.28, 0.085, 0.10)], CLOTH, Paint::Plain);
    b.block(vec3(0.0, 0.185, 0.13), vec3(0.07, 0.008, 0.04), BOOT, Paint::Plain);
    b.out
}

/// Around the shoulders.
fn arms() -> Vec<Vertex> {
    let mut b = Builder::default();
    b.both_sides(|b, s| {
        b.loft(&[slab(s * 0.27, 0.0, 0.03, 0.055, 0.06), slab(s * 0.29, 0.10, -0.24, 0.05, 0.055)], CLOTH, Paint::Plain);
        b.loft(&[rect(s * 0.285, -0.23, 0.045, 0.045, 0.08), rect(s * 0.20, -0.17, 0.035, 0.035, 0.40)], CLOTH, Paint::Plain);
        b.loft(&[rect(s * 0.20, -0.17, 0.035, 0.022, 0.40), rect(s * 0.18, -0.18, 0.035, 0.015, 0.51)], SKIN, Paint::Plain);
    });
    b.out
}

/// Around the hip.
fn leg() -> Vec<Vertex> {
    let mut b = Builder::default();
    b.loft(&[slab(0.0, 0.0, 0.0, 0.075, 0.09), slab(0.0, 0.01, -0.42, 0.06, 0.07)], CLOTH, Paint::Plain);
    b.loft(&[slab(0.0, 0.01, -0.40, 0.068, 0.078), slab(0.0, 0.0, -0.80, 0.055, 0.06)], BOOT, Paint::Plain);
    b.block(vec3(0.0, -0.84, 0.05), vec3(0.055, 0.04, 0.13), BOOT, Paint::Plain);
    b.out
}

/// A desk with sloping screens, for someone who faces the bow.
pub(super) fn console(b: &mut Builder, x: f32, y: f32, z: f32, wide: f32, colors: [[f32; 3]; 3]) {
    let side = |d: f32| [(0.50, 0.0), (0.62, 0.62), (0.52, 0.74), (0.95, 0.98), (1.15, 0.98), (1.15, 0.0)].map(|(a, h)| vec3(x + d, y + h, z + a)).to_vec();
    b.loft(&[side(-wide), side(wide)], TRIM, Paint::Plain);
    // Screens on the slope, and keys below them.
    let n = (wide / 0.36).round().max(1.0);
    for i in 0..n as usize {
        let cx = x + (i as f32 - (n - 1.0) / 2.0) * 2.0 * wide / n;
        let w = wide / n * 0.84;
        let on = |dx: f32, t: f32| vec3(cx + dx, y + 0.755 + 0.24 * t, z + 0.525 + 0.43 * t);
        let q = [on(-w, 0.08), on(w, 0.08), on(w, 0.92), on(-w, 0.92)];
        b.quad(q, vec3(cx, y, z + 1.0), colors[i % 3], Paint::Screen);
        for k in 0..3 {
            b.block(vec3(cx + (k as f32 - 1.0) * w * 0.55, y + 0.70, z + 0.52), vec3(0.03, 0.02, 0.02), colors[(i + k) % 3], Paint::Light);
        }
    }
}

fn room() -> Vec<Vertex> {
    let mut b = Builder::default();
    let mut slab = |low: Vec3, high: Vec3, color, paint| b.block((low + high) * 0.5, (high - low) * 0.5, color, paint);
    // Floors: the walkway, the platforms at both ends, the sides, the pits.
    slab(vec3(-1.7, PIT, -5.0), vec3(1.7, 0.0, 7.2), FLOOR, Paint::Plain);
    slab(vec3(-10.0, PIT, -10.5), vec3(10.0, 0.0, -4.9), FLOOR, Paint::Plain);
    slab(vec3(-7.6, PIT - 0.3, -5.0), vec3(7.6, PIT, 7.2), FLOOR.map(|c| c * 0.7), Paint::Plain);
    // Ahead of the pits the floor is glass, held by a frame, and so is the wall
    // below it: one stands above the battle.
    for z in [7.2, 9.0, 10.75] {
        slab(vec3(-10.1, -0.10, z - 0.05), vec3(10.1, 0.0, z + 0.05), TRIM, Paint::Plain);
    }
    for i in [-6, -4, -2, -1, 1, 2, 4, 6] {
        let x = i as f32 * 1.68;
        slab(vec3(x - 0.035, -0.09, 7.2), vec3(x + 0.035, -0.005, 10.75), TRIM, Paint::Plain);
    }
    for x in [-1.72, 1.68] {
        slab(vec3(x, -0.02, 7.2), vec3(x + 0.04, 0.012, 10.7), LAMP.map(|c| c * 0.35), Paint::Light);
    }
    // Light let into the walkway.
    for z in [0.2, 2.2, 4.2] {
        slab(vec3(-0.5, 0.0, z), vec3(0.5, 0.012, z + 1.6), TRIM, Paint::Plain);
        for x in [-0.56, 0.52] {
            slab(vec3(x, 0.0, z), vec3(x + 0.04, 0.015, z + 1.6), LAMP.map(|c| c * 0.4), Paint::Light);
        }
    }
    // The captain's dais.
    for (i, (wide, back, front, high)) in TIERS.into_iter().enumerate() {
        slab(vec3(-wide, 0.0, back), vec3(wide, high, front), if i == 0 { FLOOR } else { TRIM }, Paint::Plain);
        slab(vec3(-wide, high - 0.07, front - 0.01), vec3(wide, high - 0.04, front + 0.015), LAMP.map(|c| c * 0.6), Paint::Light);
    }
    // The admiral's seat.
    let z = SEAT[1];
    slab(vec3(-0.12, DAIS, z - 0.15), vec3(0.12, DAIS + 0.36, z + 0.1), TRIM, Paint::Plain);
    slab(vec3(-0.34, DAIS + 0.36, z - 0.32), vec3(0.34, DAIS + 0.50, z + 0.34), BOOT, Paint::Plain);
    slab(vec3(-0.36, DAIS + 0.40, z - 0.48), vec3(0.36, DAIS + 1.42, z - 0.32), BOOT.map(|c| c * 1.8), Paint::Plain);
    slab(vec3(-0.40, DAIS + 0.36, z - 0.54), vec3(0.40, DAIS + 1.50, z - 0.46), TRIM, Paint::Plain);
    slab(vec3(-0.22, DAIS + 1.42, z - 0.47), vec3(0.22, DAIS + 1.47, z - 0.44), HULL, Paint::Team);
    // Ceiling at the back; further ahead it is glass between beams.
    slab(vec3(-10.4, 7.0, -10.8), vec3(10.4, 7.3, -4.4), WALL.map(|c| c * 0.7), Paint::Plain);
    for z in [-4.4, 0.2, 4.8] {
        slab(vec3(-10.3, 6.9, z - 0.09), vec3(10.3, 7.15, z + 0.09), WALL, Paint::Plain);
    }
    // Back wall and the door of the lift.
    slab(vec3(-10.4, 0.0, -10.8), vec3(-1.12, 7.0, -10.4), WALL, Paint::Plain);
    slab(vec3(1.12, 0.0, -10.8), vec3(10.4, 7.0, -10.4), WALL, Paint::Plain);
    slab(vec3(-1.12, 2.6, -10.8), vec3(1.12, 7.0, -10.4), WALL, Paint::Plain);
    slab(vec3(-1.5, 0.0, -10.4), vec3(-1.14, 3.1, -10.2), TRIM, Paint::Plain);
    slab(vec3(1.14, 0.0, -10.4), vec3(1.5, 3.1, -10.2), TRIM, Paint::Plain);
    slab(vec3(-1.14, 2.6, -10.4), vec3(1.14, 3.1, -10.2), TRIM, Paint::Plain);
    slab(vec3(-1.2, 2.88, -10.2), vec3(1.2, 2.98, -10.1), AMBER, Paint::Light);
    // Edge of the walkway, seen from the captain's place.
    for s in [-1.0f32, 1.0] {
        let span = |a: f32, b: f32| if s > 0.0 { (a, b) } else { (-b, -a) };
        let mut side = |x: (f32, f32), y: (f32, f32), z: (f32, f32), color, paint| {
            let (a, c) = span(x.0, x.1);
            slab(vec3(a, y.0, z.0), vec3(c, y.1, z.1), color, paint);
        };
        side((1.62, 1.74), (-0.10, 0.02), (-4.9, 7.2), TRIM, Paint::Plain);
        side((1.70, 1.76), (-0.16, -0.11), (-4.9, 7.0), LAMP, Paint::Light);
        side((7.5, 8.9), (-0.22, 0.0), (-5.0, 7.2), FLOOR, Paint::Plain);
        // Under it, the sides of the pits are glass between a few struts.
        side((7.5, 7.62), (PIT, PIT + 0.12), (-5.0, 7.2), TRIM, Paint::Plain);
        for z in [-1.6, 1.3, 4.2, 7.1] {
            side((7.5, 7.6), (PIT, -0.2), (z - 0.05, z + 0.05), TRIM, Paint::Plain);
        }
        // Along the windows, that floor is glass too.
        side((10.0, 10.1), (-0.12, 0.0), (-5.0, 10.8), TRIM, Paint::Plain);
        for k in 0..8 {
            let z = -4.3 + k as f32 * 1.6;
            side((8.9, 10.0), (-0.09, 0.0), (z - 0.035, z + 0.035), TRIM, Paint::Plain);
        }
        side((7.44, 7.50), (-0.16, -0.11), (-4.8, 7.0), LAMP, Paint::Light);
        // Rail at the far edge of each pit, and steps down into it.
        side((1.9, 7.4), (0.87, 0.90), (7.13, 7.16), TRIM, Paint::Plain);
        for k in 0..3 {
            let x = 1.95 + k as f32 * 2.7;
            side((x, x + 0.03), (0.0, 0.88), (7.13, 7.16), TRIM, Paint::Plain);
        }
        for k in 0..5 {
            let k = k as f32;
            side((6.4, 7.4), (PIT, PIT + 0.27 * (k + 1.0)), (-3.6 - k * 0.3, -3.3 - k * 0.3), TRIM, Paint::Plain);
        }
        // Side walls: full at the back, then windows from the floor up.
        side((10.0, 10.4), (0.0, 7.0), (-10.6, -4.4), WALL, Paint::Plain);
        side((10.0, 10.2), (6.9, 7.1), (-4.4, 9.2), WALL, Paint::Plain);
        for z in [-4.4, 0.2, 4.8] {
            side((10.0, 10.16), (-0.1, 6.95), (z - 0.08, z + 0.08), WALL, Paint::Plain);
        }
        // Ribs across the ceiling and lamps between them.
        for k in 0..2 {
            let z = -9.6 + k as f32 * 2.9;
            side((1.9, 10.0), (6.72, 7.0), (z - 0.22, z + 0.22), WALL, Paint::Plain);
            side((4.2, 4.5), (6.93, 6.99), (z + 0.5, z + 2.4), LAMP, Paint::Light);
        }
        side((4.13, 4.27), (6.95, 7.12), (-4.4, 9.1), TRIM, Paint::Plain);
        // Large screens on the back wall.
        side((2.4, 5.6), (1.3, 4.0), (-10.4, -10.3), CYAN, Paint::Screen);
        side((6.1, 9.3), (1.3, 4.0), (-10.4, -10.3), if s > 0.0 { GREEN } else { AMBER }, Paint::Screen);
        // Desks in front of those who watch the sides, low enough to see over.
        for (k, z) in SIDE_DESKS.into_iter().enumerate() {
            side((9.42, 9.52), (0.0, 0.84), (z - 0.08, z + 0.08), TRIM, Paint::Plain);
            side((9.25, 9.75), (0.84, 0.92), (z - 0.75, z + 0.75), TRIM, Paint::Plain);
            side((9.29, 9.71), (0.92, 0.93), (z - 0.70, z - 0.03), [CYAN, GREEN][k], Paint::Screen);
            side((9.29, 9.71), (0.92, 0.93), (z + 0.03, z + 0.70), [AMBER, CYAN][k], Paint::Screen);
        }
        // The arms of the seat, each with its screen.
        side((0.36, 0.52), (DAIS + 0.44, DAIS + 0.76), (SEAT[1] - 0.44, SEAT[1] + 0.34), TRIM, Paint::Plain);
        side((0.37, 0.60), (DAIS + 0.76, DAIS + 0.79), (SEAT[1] - 0.02, SEAT[1] + 0.42), CYAN, Paint::Screen);
    }
    // Front: tall panes that lean inwards, and others below the floor that come
    // back under it.
    slab(vec3(-10.2, 6.9, 8.98), vec3(10.2, 7.15, 9.2), WALL, Paint::Plain);
    for x in [-10.1, -4.2, 4.2, 10.1] {
        let post = |y: f32, z: f32| vec![vec3(x - 0.07, y, z - 0.09), vec3(x + 0.07, y, z - 0.09), vec3(x + 0.07, y, z + 0.09), vec3(x - 0.07, y, z + 0.09)];
        b.loft(&[post(-0.05, 10.75), post(7.0, 9.1)], WALL, Paint::Plain);
        b.loft(&[post(PIT - 0.2, 7.3), post(-0.02, 10.75)], WALL, Paint::Plain);
    }
    // The projector.
    let ring = |y: f32, r: f32| disc(vec3(0.0, y, TABLE), r);
    b.loft(&[ring(0.0, 0.50), ring(0.10, 0.42), ring(0.52, 0.30), ring(0.66, 0.52)], TRIM, Paint::Plain);
    b.loft(&[ring(0.66, 0.55), ring(0.74, 0.55)], FLOOR, Paint::Plain);
    b.loft(&[ring(0.735, 0.50), ring(0.745, 0.50)], CYAN.map(|c| c * 0.35), Paint::Light);
    b.loft(&[ring(0.74, 0.44), ring(0.75, 0.44)], FLOOR, Paint::Plain);
    // Consoles in the pits, one long desk for each row.
    b.both_sides(|b, s| {
        for (i, z) in ROWS.into_iter().enumerate() {
            for x in [3.3, 5.6] {
                let c = [[CYAN, GREEN, CYAN], [AMBER, CYAN, GREEN], [CYAN, CYAN, AMBER], [GREEN, CYAN, CYAN]][(i + x as usize) % 4];
                console(b, s * x, PIT, z, 0.98, c);
            }
        }
    });
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_sees_out_through_the_glass_only() {
        let see = |eye: Vec3, dir: Vec3| seen_from(eye, dir.normalized_or(Vec3::FORWARD));
        assert!(see(EYE, vec3(0.0, 0.0, 1.0)) && see(EYE, vec3(0.3, -0.28, 1.0)) && see(EYE, vec3(1.0, 0.1, 0.3)));
        // The back wall, the floor of the pits, and the gallery.
        assert!(!see(EYE, vec3(0.0, 0.0, -1.0)) && !see(EYE, vec3(0.1, -1.0, 0.2)) && !see(EYE, vec3(1.0, -0.27, 0.0)));
        // Straight down through the glass floor.
        assert!(see(vec3(3.0, 1.6, 9.0), vec3(0.0, -1.0, 0.1)));
    }
}
