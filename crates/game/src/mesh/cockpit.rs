//! A fighter as its pilot sees it, in the ship's own axes: its real hull around
//! them, open where they sit, and all they have at hand.

use super::displays::Display;
use super::*;

/// The eyes of the pilot.
pub const EYE: Vec3 = vec3(0.0, 1.3, -0.1);
/// What the stick and the throttle turn around.
pub const STICK: Vec3 = vec3(0.46, 0.80, 0.56);
pub const THROTTLE: Vec3 = vec3(-0.46, 0.80, 0.56);
/// A model of the black hole at work, and the target as a hologram.
pub const ORB: Vec3 = vec3(-0.36, 1.155, 0.80);
pub const PROJECTOR: Vec3 = vec3(0.36, 1.19, 0.80);
/// Warnings: aimed at, flak, hull, engine, gun, black hole.
pub const LAMPS: [Vec3; 6] = [
    vec3(-0.225, 1.112, 0.775),
    vec3(-0.18, 1.112, 0.775),
    vec3(-0.135, 1.112, 0.775),
    vec3(0.135, 1.112, 0.775),
    vec3(0.18, 1.112, 0.775),
    vec3(0.225, 1.112, 0.775),
];

const PANEL: [f32; 3] = [0.075, 0.082, 0.095];
const EDGE: [f32; 3] = [0.15, 0.16, 0.18];
const LEATHER: [f32; 3] = [0.045, 0.042, 0.04];
const GLOVE: [f32; 3] = [0.070, 0.066, 0.064];
const SLEEVE: [f32; 3] = [0.15, 0.17, 0.14];
const CYAN: [f32; 3] = [0.10, 0.45, 0.65];
const AMBER: [f32; 3] = [0.75, 0.36, 0.06];

/// The hull seen from inside, the cabin, the stick and the throttle with the hands
/// that hold them, each around its pivot.
pub fn meshes() -> [Vec<Vertex>; 4] {
    [shell(), cabin(), stick(), throttle()]
}

/// The fighter without its canopy, and with a hole for the cabin.
fn shell() -> Vec<Vertex> {
    let hull = fighter().into_iter().collect::<Vec<_>>();
    let open: Vec<Vertex> = hull.chunks_exact(3).filter(|t| t[0].color != GLASS).flatten().copied().collect();
    carve(&open, vec3(-0.66, 0.15, -1.15), vec3(0.66, 3.0, 1.08))
}

/// Cuts a box out of a mesh.
fn carve(mesh: &[Vertex], low: Vec3, high: Vec3) -> Vec<Vertex> {
    let axis = |p: Vec3, k: usize| [p.x, p.y, p.z][k];
    let mut out = Vec::new();
    for t in mesh.chunks_exact(3) {
        let mut inside: Vec<Vec3> = t.iter().map(|v| vec3(v.pos[0], v.pos[1], v.pos[2])).collect();
        let clear = (0..3).any(|k| inside.iter().all(|p| axis(*p, k) <= axis(low, k)) || inside.iter().all(|p| axis(*p, k) >= axis(high, k)));
        if clear {
            out.extend_from_slice(t);
            continue;
        }
        let mut keep = |poly: &[Vec3]| {
            for i in 2..poly.len() {
                out.extend([poly[0], poly[i - 1], poly[i]].map(|p| Vertex { pos: [p.x, p.y, p.z], ..t[0] }));
            }
        };
        for k in 0..3 {
            for (wall, side) in [(axis(low, k), 1.0), (axis(high, k), -1.0)] {
                // Above 0 on the side of the box.
                let depth = |p: Vec3| (axis(p, k) - wall) * side;
                let (mut left, mut right) = (Vec::new(), Vec::new());
                for i in 0..inside.len() {
                    let (a, b) = (inside[i], inside[(i + 1) % inside.len()]);
                    let (da, db) = (depth(a), depth(b));
                    if da >= 0.0 { left.push(a) } else { right.push(a) }
                    if (da >= 0.0) != (db >= 0.0) {
                        let cut = a + (b - a) * (da / (da - db));
                        left.push(cut);
                        right.push(cut);
                    }
                }
                keep(&right);
                inside = left;
            }
        }
    }
    out
}

/// A bar from one point to another.
fn bar(b: &mut Builder, from: Vec3, to: Vec3, thick: [f32; 2], color: [f32; 3]) {
    round(b, &[(from, thick[0]), (to, thick[1])], 6, color);
}

/// A tube through these points, each with its radius.
fn round(b: &mut Builder, path: &[(Vec3, f32)], sides: usize, color: [f32; 3]) {
    let rings: Vec<Vec<Vec3>> = (0..path.len())
        .map(|i| {
            let along = (path[(i + 1).min(path.len() - 1)].0 - path[i.saturating_sub(1)].0).normalized_or(Vec3::FORWARD);
            let u = along.cross(if along.y.abs() > 0.8 { vec3(1.0, 0.0, 0.0) } else { vec3(0.0, 1.0, 0.0) }).normalized_or(Vec3::FORWARD);
            let v = along.cross(u);
            (0..sides)
                .map(|k| {
                    let (sin, cos) = (k as f32 / sides as f32 * std::f32::consts::TAU).sin_cos();
                    path[i].0 + (u * cos + v * sin) * path[i].1
                })
                .collect()
        })
        .collect();
    b.loft(&rings, color, Paint::Plain);
}

fn cabin() -> Vec<Vertex> {
    let mut b = Builder::default();
    // The tub.
    b.block(vec3(0.0, 0.18, 0.0), vec3(0.68, 0.04, 1.2), LEATHER, Paint::Plain);
    b.block(vec3(0.0, 0.75, -1.15), vec3(0.68, 0.6, 0.05), PANEL, Paint::Plain);
    b.block(vec3(0.0, 0.62, 1.08), vec3(0.68, 0.45, 0.05), LEATHER, Paint::Plain);
    // The seat, behind the eyes.
    b.block(vec3(0.0, 0.45, -0.30), vec3(0.27, 0.07, 0.30), LEATHER, Paint::Plain);
    b.block(vec3(0.0, 0.95, -0.62), vec3(0.27, 0.50, 0.07), LEATHER, Paint::Plain);
    b.block(vec3(0.0, 1.38, -0.56), vec3(0.15, 0.11, 0.05), PANEL, Paint::Plain);

    // The dashboard: a hood that casts a shadow over three screens.
    let hood = |y: f32, half: f32, near: f32, far: f32| {
        vec![vec3(-half, y, far), vec3(-half, y, near - 0.07), vec3(-0.17, y, near), vec3(0.17, y, near), vec3(half, y, near - 0.07), vec3(half, y, far)]
    };
    b.loft(&[hood(1.085, 0.63, 0.79, 1.12), hood(1.105, 0.60, 0.80, 1.12)], EDGE, Paint::Plain);
    b.loft(&[hood(0.42, 0.63, 0.80, 1.12), hood(1.085, 0.63, 0.90, 1.12)], PANEL, Paint::Plain);
    let (top, low) = (1.076, 0.845);
    let mut screen = |x0: f32, x1: f32, back: [f32; 2], what| {
        let at = |x: f32, y: f32, back: f32| vec3(x, y, 0.735 + (y - low) * 0.36 - back);
        let p = [at(x0, top, back[0]), at(x1, top, back[1]), at(x1, low, back[1]), at(x0, low, back[0])];
        b.display(p, what);
        // Its frame, a little larger and behind.
        let m = 0.012;
        let q = [(x0 - m, top + m, back[0]), (x1 + m, top + m, back[1]), (x1 + m, low - m, back[1]), (x0 - m, low - m, back[0])].map(|(x, y, k)| at(x, y, k));
        let (front, rear) = (q.map(|p| p + vec3(0.0, 0.0, 0.004)).to_vec(), q.map(|p| p + vec3(0.0, 0.0, 0.06)).to_vec());
        b.loft(&[front, rear], EDGE, Paint::Plain);
        // Keys under it.
        for k in 0..5 {
            let t = (k as f32 + 0.5) / 5.0;
            let p = at(x0 + (x1 - x0) * t, low - 0.032, back[0] + (back[1] - back[0]) * t);
            b.block(p, vec3(0.016, 0.008, 0.008), if k == 3 { AMBER } else { CYAN }, Paint::Light);
        }
    };
    screen(-0.115, 0.115, [0.0, 0.0], Display::Radar);
    screen(-0.385, -0.145, [0.075, 0.005], Display::Squad);
    screen(0.145, 0.385, [0.005, 0.075], Display::Own);

    // Warning lamps, dark until `scene` lights them.
    for p in LAMPS {
        b.block(p, vec3(0.017, 0.007, 0.010), LEATHER, Paint::Plain);
    }
    // The glass on which the sight is projected.
    b.both_sides(|b, s| {
        bar(b, vec3(s * 0.125, 1.10, 0.86), vec3(s * 0.135, 1.205, 0.92), [0.006, 0.004], EDGE);
        b.block(vec3(s * 0.10, 1.115, 0.86), vec3(0.03, 0.012, 0.03), PANEL, Paint::Plain);
    });
    b.block(vec3(0.0, 1.112, 0.86), vec3(0.06, 0.010, 0.05), PANEL, Paint::Plain);
    // The globe of the black hole stands left, the projector right.
    round(&mut b, &[(vec3(ORB.x, 1.09, ORB.z), 0.040), (vec3(ORB.x, 1.115, ORB.z), 0.028)], 12, EDGE);
    round(&mut b, &[(vec3(PROJECTOR.x, 1.09, PROJECTOR.z), 0.046), (vec3(PROJECTOR.x, 1.112, PROJECTOR.z), 0.040)], 12, EDGE);
    b.block(vec3(PROJECTOR.x, 1.114, PROJECTOR.z), vec3(0.020, 0.003, 0.020), CYAN, Paint::Light);

    b.both_sides(|b, s| {
        // Walls, and the sill on which the canopy closes.
        b.loft(&[rect(s * 0.69, 0.60, 0.05, 0.42, -1.15), rect(s * 0.69, 0.60, 0.05, 0.42, 1.12)], PANEL, Paint::Plain);
        b.loft(&[rect(s * 0.68, 1.035, 0.055, 0.03, -1.2), rect(s * 0.68, 1.035, 0.055, 0.03, 1.14)], EDGE, Paint::Plain);
        // Consoles along the sides, with switches and lit keys.
        b.loft(&[rect(s * 0.53, 0.60, 0.12, 0.16, -0.5), rect(s * 0.53, 0.62, 0.12, 0.16, 0.80)], PANEL, Paint::Plain);
        for k in 0..7 {
            let z = -0.30 + k as f32 * 0.10;
            b.block(vec3(s * 0.46, 0.772, z), vec3(0.018, 0.010, 0.018), if k % 3 == 1 { AMBER } else { CYAN }, Paint::Light);
            bar(b, vec3(s * 0.58, 0.77, z), vec3(s * 0.58, 0.80, z + if k % 2 == 0 { 0.012 } else { -0.012 }), [0.006, 0.004], EDGE);
        }
        // Switches on the wall, in sight.
        for k in 0..4 {
            let at = vec3(s * 0.635, 0.92, 0.42 + k as f32 * 0.07);
            b.block(at, vec3(0.006, 0.03, 0.022), EDGE, Paint::Plain);
            b.block(at + vec3(-s * 0.008, 0.012, 0.0), vec3(0.004, 0.007, 0.007), if k == 1 { AMBER } else { CYAN }, Paint::Light);
        }
        // Hoses.
        round(b, &[(vec3(s * 0.62, 0.70, 0.95), 0.018), (vec3(s * 0.60, 0.84, 0.86), 0.018), (vec3(s * 0.57, 0.80, 0.70), 0.018), (vec3(s * 0.60, 0.70, 0.55), 0.018)], 8, LEATHER);
        // The canopy: a bow in front of the pilot, one behind, a rail between them.
        let bow = |z: f32, wide: f32, high: f32| {
            [(1.0, 0.0), (0.98, 0.35), (0.80, 0.72), (0.45, 0.95), (0.0, 1.0)].map(|(x, y)| vec3(s * wide * x, 1.05 + high * y, z - 0.10 * y))
        };
        for (z, wide, high, thick) in [(0.80, 0.665, 0.60, 0.021), (-0.75, 0.665, 0.68, 0.035)] {
            let path = bow(z, wide, high);
            for w in path.windows(2) {
                bar(b, w[0], w[1], [thick, thick], EDGE);
            }
        }
        let (front, back) = (bow(0.80, 0.665, 0.60)[2], bow(-0.75, 0.665, 0.68)[2]);
        bar(b, front, back, [0.016, 0.022], EDGE);
        // From the bow down to the nose.
        bar(b, vec3(s * 0.66, 1.05, 0.80), vec3(s * 0.42, 1.03, 1.55), [0.020, 0.014], EDGE);
    });
    b.out
}

/// A gloved hand closed around a grip that stands at `at`, and the arm behind.
/// `s` is 1 for the right hand.
fn hand(b: &mut Builder, at: Vec3, s: f32) {
    let mut skin = |path: &[[f32; 4]], sides: usize, color: [f32; 3]| {
        let path: Vec<(Vec3, f32)> = path.iter().map(|[x, y, z, r]| (at + vec3(s * x, *y, *z), *r)).collect();
        round(b, &path, sides, color);
    };
    // The back of the hand, then four fingers around the front and the thumb on top.
    skin(&[[0.022, 0.0, 0.020, 0.024], [0.032, 0.002, 0.004, 0.036], [0.036, -0.002, -0.030, 0.039], [0.040, -0.014, -0.070, 0.031], [0.042, -0.020, -0.090, 0.027]], 12, GLOVE);
    for k in 0..4 {
        let (y, r) = (0.031 - k as f32 * 0.0195, 0.0112 - k as f32 * 0.0006);
        skin(&[[0.036, y, 0.004, r], [0.031, y, 0.022, r * 1.08], [0.018, y, 0.034, r], [0.0, y - 0.001, 0.037, r * 1.02], [-0.016, y - 0.002, 0.030, r * 0.94], [-0.025, y - 0.002, 0.016, r * 0.75]], 8, GLOVE.map(|c| c * 1.25));
    }
    skin(&[[0.026, 0.026, -0.036, 0.016], [0.010, 0.046, -0.026, 0.0145], [-0.008, 0.058, -0.008, 0.0125], [-0.014, 0.061, 0.012, 0.0115], [-0.014, 0.060, 0.022, 0.007]], 8, GLOVE.map(|c| c * 1.25));
    // Cuff and sleeve.
    skin(&[[0.041, -0.018, -0.080, 0.034], [0.044, -0.026, -0.110, 0.039], [0.046, -0.032, -0.130, 0.037]], 12, LEATHER);
    skin(&[[0.045, -0.028, -0.115, 0.033], [0.052, -0.055, -0.220, 0.040], [0.066, -0.10, -0.36, 0.046], [0.09, -0.20, -0.60, 0.056]], 12, SLEEVE);
}

fn stick() -> Vec<Vertex> {
    let mut b = Builder::default();
    // A rubber boot, the shaft, the grip with its buttons and trigger.
    for (k, r) in [0.055, 0.045, 0.036].into_iter().enumerate() {
        let y = k as f32 * 0.018;
        round(&mut b, &[(vec3(0.0, y, 0.0), r), (vec3(0.0, y + 0.014, 0.0), r * 0.92)], 10, LEATHER);
    }
    bar(&mut b, vec3(0.0, 0.04, 0.0), vec3(0.0, 0.12, 0.0), [0.012, 0.012], EDGE);
    round(&mut b, &[(vec3(0.0, 0.10, -0.004), 0.017), (vec3(0.0, 0.15, 0.0), 0.020), (vec3(0.0, 0.215, 0.004), 0.019), (vec3(0.0, 0.245, 0.010), 0.027), (vec3(0.0, 0.265, 0.012), 0.022)], 8, PANEL);
    b.block(vec3(-0.012, 0.270, 0.006), vec3(0.007, 0.005, 0.007), [0.9, 0.10, 0.06], Paint::Light);
    b.block(vec3(0.010, 0.270, 0.014), vec3(0.006, 0.005, 0.006), CYAN, Paint::Light);
    hand(&mut b, vec3(0.0, 0.18, 0.0), 1.0);
    b.out
}

fn throttle() -> Vec<Vertex> {
    let mut b = Builder::default();
    // Two levers side by side, one for each engine, under a single grip.
    for x in [-0.022, 0.022] {
        bar(&mut b, vec3(x, -0.02, 0.0), vec3(x, 0.15, 0.0), [0.009, 0.008], EDGE);
    }
    round(&mut b, &[(vec3(0.0, 0.13, 0.0), 0.020), (vec3(0.0, 0.18, 0.0), 0.024), (vec3(0.0, 0.225, 0.004), 0.022), (vec3(0.0, 0.245, 0.006), 0.014)], 8, PANEL);
    b.block(vec3(0.016, 0.236, 0.012), vec3(0.006, 0.006, 0.006), AMBER, Paint::Light);
    hand(&mut b, vec3(0.0, 0.18, 0.0), -1.0);
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_of_the_hull_hides_the_view() {
        // Straight ahead, and as far as the sight and the target bracket go.
        let hull = shell();
        for (x, y) in [(0.0, 0.0), (0.2, 0.05), (-0.2, 0.05), (0.0, -0.05), (0.0, 0.4)] {
            let to = vec3(x, y, 1.0);
            for t in hull.chunks_exact(3) {
                let p = [0, 1, 2].map(|i| vec3(t[i].pos[0], t[i].pos[1], t[i].pos[2]) - EYE);
                let side = |a: Vec3, b: Vec3| a.cross(b).dot(to);
                let sides = [side(p[0], p[1]), side(p[1], p[2]), side(p[2], p[0])];
                let through = sides.iter().all(|s| *s > 0.0) || sides.iter().all(|s| *s < 0.0);
                assert!(!through || p[0].z < 0.0, "{x} {y} {p:?}");
            }
        }
    }
}
