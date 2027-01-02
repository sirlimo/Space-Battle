//! The parts of a ship that can be destroyed one by one, and what a shot that
//! crosses the ship meets first.

use std::sync::LazyLock;

use crate::guns::{FLAK, HEAVY, mounts};
use crate::math::{Quat, Vec3, vec3};
use crate::sim::{Class, Team};

/// At most, on one ship.
pub const PARTS: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A gun of a fighter.
    Gun,
    Heavy,
    Flak,
    Engine,
    /// Without it, a frigate cannot turn.
    Bridge,
    /// What holds the black hole. Without it, no fold and no rush.
    Drive,
}

pub struct Part {
    pub kind: Kind,
    /// Its place on the ship, and the size of the ball that shots must hit.
    pub pos: Vec3,
    pub radius: f32,
    pub health: f32,
}

/// A box of hull, along the ship's axes. Shots do not go through.
pub struct Block {
    pub low: Vec3,
    pub high: Vec3,
}

struct Plan {
    parts: Vec<Part>,
    blocks: Vec<Block>,
}

/// The shapes of big ships: each team has its own frigate and its own mothership.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Slim = 0,
    Fork = 1,
    BlueMother = 2,
    RedMother = 3,
}

impl Model {
    pub const ALL: [Model; 4] = [Model::Slim, Model::Fork, Model::BlueMother, Model::RedMother];
    /// Of a big ship. A fighter has none: it gets that of its team's frigates.
    pub fn of(class: Class, team: Team) -> Model {
        Model::ALL[team as usize + if class == Class::Mothership { 2 } else { 0 }]
    }
    pub fn team(self) -> Team {
        if matches!(self, Model::Slim | Model::BlueMother) { Team::Blue } else { Team::Red }
    }
    pub fn mother(self) -> bool {
        matches!(self, Model::BlueMother | Model::RedMother)
    }
    pub fn class(self) -> Class {
        if self.mother() { Class::Mothership } else { Class::Frigate }
    }
    /// How many times longer than a frigate it is.
    pub fn scale(self) -> f32 {
        if self.mother() { MOTHER } else { 1.0 }
    }
    /// From stern to bow.
    pub fn length(self) -> f32 {
        320.0 * self.scale()
    }
    /// Nothing of it is farther than this from its middle.
    pub fn span(self) -> f32 {
        if self.mother() { 870.0 } else { 190.0 }
    }
    /// Nor than this from its axis.
    pub fn reach(self) -> f32 {
        if self.mother() { 320.0 } else { 68.0 }
    }
}

/// A frigate is a fifth of a mothership.
pub const MOTHER: f32 = 5.0;

/// On a frigate, the heavy guns come first, in the same order as `Mounts`, then
/// the anti-aircraft ones.
pub fn parts(class: Class, team: Team) -> &'static [Part] {
    &plan(class, team).parts
}

/// The hull of a big ship.
pub fn hull_blocks(model: Model) -> &'static [Block] {
    &big_plan(model).blocks
}

/// The hull of a frigate is damaged where it is hit: it is divided in slices of the
/// same length from stern to bow, each with a port and a starboard side.
pub const SLICES: usize = 8;
pub const ZONES: usize = 2 * SLICES;
pub fn stern(model: Model) -> f32 {
    match model {
        Model::Slim => -153.0,
        Model::Fork => -176.0,
        Model::BlueMother | Model::RedMother => -800.0,
    }
}
/// The slices to port come first.
pub fn zone_at(model: Model, p: Vec3) -> usize {
    let slice = (p.z - stern(model)) / model.length() * SLICES as f32;
    (slice.max(0.0) as usize).min(SLICES - 1) + if p.x > 0.0 { SLICES } else { 0 }
}

fn plan(class: Class, team: Team) -> &'static Plan {
    static FIGHTER: LazyLock<Plan> = LazyLock::new(fighter);
    if class == Class::Fighter { &FIGHTER } else { big_plan(Model::of(class, team)) }
}

fn big_plan(model: Model) -> &'static Plan {
    static ALL: LazyLock<[Plan; 4]> = LazyLock::new(|| [slim(), fork(), mother(Model::BlueMother), mother(Model::RedMother)]);
    &ALL[model as usize]
}

fn part(kind: Kind, pos: Vec3, radius: f32, health: f32) -> Part {
    Part { kind, pos, radius, health }
}

/// From one end to the other along the ship, then the sides, then the heights.
fn block(z: (f32, f32), x: (f32, f32), y: (f32, f32)) -> Block {
    Block { low: vec3(x.0, y.0, z.0), high: vec3(x.1, y.1, z.1) }
}

fn fighter() -> Plan {
    let mut parts = Vec::new();
    for side in [-1.0, 1.0] {
        parts.push(part(Kind::Gun, vec3(side * 4.2, -0.6, 1.0), 1.8, 30.0));
    }
    for side in [-1.0, 1.0] {
        parts.push(part(Kind::Engine, vec3(side * 1.9, 0.15, -5.0), 1.8, 35.0));
    }
    parts.push(part(Kind::Drive, vec3(0.0, 0.92, -2.95), 1.0, 20.0));
    Plan { parts, blocks: Vec::new() }
}

fn guns(model: Model) -> Vec<Part> {
    let m = mounts(model);
    if model.mother() {
        // Each is a battery: one hits it all along.
        let battery = |kind, m: &crate::guns::Mount, health| part(kind, m.pos + vec3(0.0, if m.below { -4.0 } else { 4.0 }, 0.0), m.half_row() + 5.0 * m.size, health);
        return m.heavy.iter().map(|m| battery(Kind::Heavy, m, 2400.0)).chain(m.flak.iter().map(|m| battery(Kind::Flak, m, 600.0))).collect();
    }
    let heavy = m.heavy.iter().map(|m| part(Kind::Heavy, m.pos + vec3(0.0, 3.5, 0.0), 7.0, 400.0));
    let flak = m.flak.iter().map(|m| part(Kind::Flak, m.pos + vec3(0.0, if m.below { -1.5 } else { 1.5 }, 0.0), 3.4, 100.0));
    heavy.chain(flak).collect()
}

/// The blue frigate; see `slim_hull` for its shape.
fn slim() -> Plan {
    let mut parts = guns(Model::Slim);
    for (x, y) in [(9.0, 5.2), (-9.0, 5.2), (9.0, -5.6), (-9.0, -5.6)] {
        parts.push(part(Kind::Engine, vec3(x, y, -147.0), 6.0, 300.0));
    }
    for x in [29.0, -29.0] {
        parts.push(part(Kind::Engine, vec3(x, -1.0, -129.0), 6.0, 300.0));
    }
    parts.push(part(Kind::Bridge, vec3(0.0, 52.5, -78.0), 11.0, 600.0));
    parts.push(part(Kind::Drive, Vec3::ZERO, 16.0, 600.0));
    let blocks = vec![
        block((-142.0, -118.0), (-23.0, 23.0), (-13.0, 13.0)),
        block((-118.0, -34.0), (-27.0, 27.0), (-17.0, 17.0)),
        block((-126.0, -108.0), (-36.0, 36.0), (-8.0, 7.0)),
        // Around the tunnel, which goes from side to side.
        block((-34.0, -18.0), (-22.0, 22.0), (-17.0, 17.0)),
        block((18.0, 34.0), (-22.0, 22.0), (-17.0, 17.0)),
        block((-21.0, 21.0), (-22.0, 22.0), (17.0, 24.0)),
        block((-21.0, 21.0), (-22.0, 22.0), (-24.0, -17.0)),
        block((34.0, 72.0), (-21.0, 21.0), (-15.0, 15.0)),
        block((72.0, 108.0), (-18.0, 18.0), (-12.0, 12.0)),
        block((108.0, 140.0), (-12.0, 12.0), (-8.0, 8.0)),
        block((140.0, 164.0), (-6.0, 6.0), (-5.0, 5.0)),
        // Tower.
        block((-106.0, -64.0), (-10.0, 10.0), (13.0, 30.0)),
        block((-94.0, -72.0), (-7.0, 7.0), (30.0, 45.0)),
    ];
    Plan { parts, blocks }
}

/// The red frigate; see `fork` in the game's meshes for its shape.
fn fork() -> Plan {
    let mut parts = guns(Model::Fork);
    for x in [-11.0, 11.0, 0.0] {
        parts.push(part(Kind::Engine, vec3(x, 0.0, -170.0), 6.0, 300.0));
    }
    for x in [-26.0, 26.0] {
        parts.push(part(Kind::Engine, vec3(x, 0.0, -146.0), 7.0, 300.0));
    }
    parts.push(part(Kind::Bridge, vec3(0.0, 46.5, -108.0), 11.0, 600.0));
    parts.push(part(Kind::Drive, Vec3::ZERO, 18.0, 600.0));
    let mut blocks = vec![
        block((-166.0, -148.0), (-21.0, 21.0), (-9.0, 11.0)),
        block((-148.0, -131.0), (-25.0, 25.0), (-12.0, 15.0)),
        block((-131.0, -46.0), (-36.0, 36.0), (-14.0, 18.0)),
        // Tower.
        block((-136.0, -94.0), (-10.0, 10.0), (14.0, 26.0)),
        block((-124.0, -102.0), (-7.0, 7.0), (26.0, 39.0)),
    ];
    // The prongs, from the body to their tips.
    for (z, x, high) in [
        ((-46.0, -26.0), (20.0, 43.0), 13.0),
        ((-26.0, -6.0), (26.0, 46.0), 13.0),
        ((-6.0, 20.0), (29.0, 47.0), 12.0),
        ((20.0, 49.0), (26.0, 45.0), 11.0),
        ((49.0, 84.0), (21.0, 37.0), 8.7),
        ((84.0, 119.0), (17.0, 29.0), 6.0),
        ((119.0, 142.0), (15.5, 22.0), 3.5),
    ] {
        blocks.push(block(z, x, (-high, high)));
        blocks.push(block(z, (-x.1, -x.0), (-high, high)));
    }
    Plan { parts, blocks }
}

/// Where the engines of a mothership are, and how wide.
pub const MOTHER_ENGINES: [[(Vec3, f32); 6]; 2] = [
    [
        (vec3(62.0, 34.0, -772.0), 34.0),
        (vec3(-62.0, 34.0, -772.0), 34.0),
        (vec3(62.0, -36.0, -772.0), 34.0),
        (vec3(-62.0, -36.0, -772.0), 34.0),
        (vec3(206.0, -6.0, -640.0), 27.0),
        (vec3(-206.0, -6.0, -640.0), 27.0),
    ],
    [
        (vec3(0.0, 0.0, -772.0), 42.0),
        (vec3(96.0, 0.0, -772.0), 36.0),
        (vec3(-96.0, 0.0, -772.0), 36.0),
        (vec3(194.0, 0.0, -690.0), 29.0),
        (vec3(-194.0, 0.0, -690.0), 29.0),
        (vec3(0.0, 66.0, -742.0), 24.0),
    ],
];
/// Where the middle of the bridge of a mothership is.
pub const MOTHER_BRIDGE: Vec3 = vec3(0.0, 262.0, -330.0);

/// The motherships. Their rooms are the same: both hulls are thick around those.
/// See `mesh::mothers` in the game for the shapes.
fn mother(model: Model) -> Plan {
    let mut parts = guns(model);
    for (at, size) in MOTHER_ENGINES[model.team() as usize] {
        parts.push(part(Kind::Engine, at, size, 2400.0));
    }
    parts.push(part(Kind::Bridge, MOTHER_BRIDGE + vec3(0.0, 2.5, 2.0), 15.0, 3000.0));
    parts.push(part(Kind::Drive, Vec3::ZERO, 80.0, 4000.0));
    let mut blocks = vec![
        block((-740.0, -640.0), (-135.0, 135.0), (-72.0, 72.0)),
        block((-640.0, -440.0), (-172.0, 172.0), (-88.0, 88.0)),
        block((-440.0, -220.0), (-184.0, 184.0), (-88.0, 92.0)),
        block((-220.0, -100.0), (-172.0, 172.0), (-88.0, 88.0)),
        // Terraces, then the tower.
        block((-520.0, -180.0), (-92.0, 92.0), (88.0, 136.0)),
        block((-460.0, -230.0), (-58.0, 58.0), (136.0, 184.0)),
        block((-410.0, -270.0), (-32.0, 32.0), (184.0, 226.0)),
        block((-356.0, -314.0), (-10.0, 10.0), (226.0, 242.0)),
        block((-346.0, -322.0), (-7.0, 7.0), (242.0, 257.0)),
    ];
    match model.team() {
        Team::Blue => blocks.extend([
            // The tunnel goes from side to side.
            block((-100.0, 100.0), (-150.0, 150.0), (88.0, 122.0)),
            block((-100.0, 100.0), (-150.0, 150.0), (-122.0, -88.0)),
            block((100.0, 300.0), (-138.0, 138.0), (-80.0, 80.0)),
            block((300.0, 500.0), (-108.0, 108.0), (-62.0, 62.0)),
            block((500.0, 690.0), (-68.0, 68.0), (-40.0, 40.0)),
            block((690.0, 790.0), (-30.0, 30.0), (-20.0, 20.0)),
            // Pods on its sides.
            block((-630.0, -470.0), (172.0, 228.0), (-34.0, 22.0)),
            block((-630.0, -470.0), (-228.0, -172.0), (-34.0, 22.0)),
        ]),
        Team::Red => {
            // The well goes from top to bottom; then a prow between two horns.
            blocks.extend([
                block((100.0, 300.0), (-165.0, 165.0), (-72.0, 72.0)),
                block((300.0, 480.0), (-84.0, 84.0), (-52.0, 52.0)),
                block((480.0, 625.0), (-64.0, 64.0), (-36.0, 36.0)),
            ]);
            for s in [-1.0f32, 1.0] {
                let mut side = |z, a: f32, b: f32, high: f32| blocks.push(block(z, if s > 0.0 { (a, b) } else { (-b, -a) }, (-high, high)));
                side((-100.0, 100.0), 96.0, 178.0, 82.0);
                side((300.0, 480.0), 110.0, 172.0, 42.0);
                side((480.0, 660.0), 104.0, 152.0, 30.0);
                side((660.0, 790.0), 98.0, 124.0, 16.0);
                side((-690.0, -520.0), 168.0, 222.0, 28.0);
            }
        }
    }
    Plan { parts, blocks }
}

/// The way into a hangar, through its force field: along the ship, then heights.
pub struct Mouth {
    pub z: [f32; 2],
    pub y: [f32; 2],
    /// In the middle of it, and the way out.
    pub at: Vec3,
    pub out: Vec3,
}

/// The hangar on the left or on the right of a frigate.
pub fn mouth(model: Model, right: bool) -> Mouth {
    let (z, x, high) = match model {
        Model::Slim => ([-104.0, -70.0], 28.6, 6.0),
        Model::Fork => ([-129.0, -94.0], 35.2, 6.0),
        Model::BlueMother | Model::RedMother => ([-410.0, -250.0], 184.6, 34.0),
    };
    let s = if right { 1.0 } else { -1.0 };
    Mouth { z, y: [-5.6, high], at: vec3(s * x, (high - 5.6) * 0.5, (z[0] + z[1]) * 0.5), out: vec3(s, 0.0, 0.0) }
}

/// Is this place, in the ship's axes, in a hangar or just outside it?
pub fn in_hangar(model: Model, at: Vec3) -> bool {
    let m = mouth(model, at.x > 0.0);
    let near = |v: f32, [low, high]: [f32; 2]| (low - 1.0..=high + 1.0).contains(&v);
    near(at.z, m.z) && near(at.y, m.y) && (8.0..m.at.x.abs() + FIGHTER_REACH).contains(&at.x.abs())
}

/// The hull starts to be dangerous this close.
const FIGHTER_REACH: f32 = 12.0;

/// Where a segment enters a ball, from 0 to 1.
fn enter_ball(from: Vec3, to: Vec3, centre: Vec3, radius: f32) -> Option<f32> {
    let (d, m) = (to - from, from - centre);
    let c = m.dot(m) - radius * radius;
    if c <= 0.0 {
        return Some(0.0);
    }
    let (a, b) = (d.dot(d), m.dot(d));
    let root = b * b - a * c;
    if a < 1e-9 || b >= 0.0 || root < 0.0 {
        return None;
    }
    Some((-b - root.sqrt()) / a).filter(|t| *t <= 1.0)
}

impl Block {
    /// Where a segment enters it, from 0 to 1.
    pub fn enter(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let (d, b) = (to - from, self);
        let (mut first, mut last) = (0.0f32, 1.0f32);
        for (p, d, low, high) in [(from.x, d.x, b.low.x, b.high.x), (from.y, d.y, b.low.y, b.high.y), (from.z, d.z, b.low.z, b.high.z)] {
            if d.abs() < 1e-9 {
                if p < low || p > high {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low - p) / d, (high - p) / d);
            first = first.max(a.min(b));
            last = last.min(a.max(b));
        }
        (first <= last).then_some(first)
    }
}

/// What a segment in a frigate's own axes meets first: how far along it, from 0
/// to 1, and which part, or None for the bare hull.
pub fn strike(model: Model, from: Vec3, to: Vec3) -> Option<(f32, Option<usize>)> {
    let plan = big_plan(model);
    let hull = plan.blocks.iter().filter_map(|b| b.enter(from, to)).min_by(f32::total_cmp);
    let part = first_part(plan, from, to);
    match (hull, part) {
        (Some(h), Some((t, _))) if h < t => Some((h, None)),
        (_, Some((t, i))) => Some((t, Some(i))),
        (h, None) => h.map(|h| (h, None)),
    }
}

/// The part of a fighter in the way of a shot that hits it at `at`, in the
/// ship's axes. A fighter is so small that most shots only hit its hull.
pub fn fighter_part(at: Vec3, dir: Vec3) -> Option<usize> {
    first_part(plan(Class::Fighter, Team::Blue), at, at + dir * 24.0).map(|(_, i)| i)
}

/// Where something `margin` wide that moves along a segment, in a frigate's own
/// axes, first touches it, from 0 to 1.
pub fn touch(model: Model, from: Vec3, to: Vec3, margin: f32) -> Option<f32> {
    let plan = big_plan(model);
    let m = vec3(margin, margin, margin);
    let hull = plan.blocks.iter().filter_map(|b| Block { low: b.low - m, high: b.high + m }.enter(from, to));
    let parts = plan.parts.iter().filter_map(|p| enter_ball(from, to, p.pos, p.radius + margin));
    hull.chain(parts).min_by(f32::total_cmp)
}

/// Points all through the hull of a frigate, close enough together that nothing
/// as big as another one passes between them.
fn hull_points(model: Model) -> &'static [Vec3] {
    static ALL: LazyLock<[Vec<Vec3>; 4]> = LazyLock::new(|| {
        Model::ALL.map(|model| {
            let mut out = Vec::new();
            for b in hull_blocks(model) {
                let size = b.high - b.low;
                let n = [size.x, size.y, size.z].map(|s| (s / (9.0 * model.scale())).ceil() as usize);
                for (x, y, z) in (0..=n[0]).flat_map(|x| (0..=n[1]).flat_map(move |y| (0..=n[2]).map(move |z| (x, y, z)))) {
                    let k = [x as f32 / n[0] as f32, y as f32 / n[1] as f32, z as f32 / n[2] as f32];
                    out.push(b.low + vec3(size.x * k[0], size.y * k[1], size.z * k[2]));
                }
            }
            let bridge = big_plan(model).parts.iter().filter(|p| p.kind == Kind::Bridge);
            out.extend(bridge.flat_map(|p| [-9.0, 0.0, 9.0].map(|x| p.pos + vec3(x, 0.0, 0.0))));
            out
        })
    });
    &ALL[model as usize]
}

/// Where two big ships touch, if they do. Each is a model, a place and a direction.
pub fn contact(a: (Model, Vec3, Quat), b: (Model, Vec3, Quat)) -> Option<Vec3> {
    if (a.1 - b.1).length() > a.0.span() + b.0.span() - 20.0 {
        return None;
    }
    // The points of the smaller one are closer together.
    let (a, b) = if a.0.scale() > b.0.scale() { (b, a) } else { (a, b) };
    let back = b.2.conjugate();
    let bridge = big_plan(b.0).parts.iter().find(|p| p.kind == Kind::Bridge)?;
    let inside = |p: Vec3| {
        let near = |v: f32, low: f32, high: f32| (low - 1.5..=high + 1.5).contains(&v);
        let hull = hull_blocks(b.0).iter().any(|k| near(p.x, k.low.x, k.high.x) && near(p.y, k.low.y, k.high.y) && near(p.z, k.low.z, k.high.z));
        hull || (p - bridge.pos).length() < bridge.radius
    };
    hull_points(a.0).iter().map(|&p| a.1 + a.2.rotate(p)).find(|&p| inside(back.rotate(p - b.1)))
}

fn first_part(plan: &Plan, from: Vec3, to: Vec3) -> Option<(f32, usize)> {
    let hits = plan.parts.iter().enumerate().filter_map(|(i, p)| Some((enter_ball(from, to, p.pos, p.radius)?, i)));
    hits.min_by(|a, b| a.0.total_cmp(&b.0))
}

/// How much of a ship still works.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Able {
    /// Share of its engines.
    pub engines: f32,
    pub steers: bool,
    /// Its black hole can still be used.
    pub drive: bool,
}

pub const ABLE: Able = Able { engines: 1.0, steers: true, drive: true };

/// From whether each part still works.
pub fn able(class: Class, team: Team, works: impl Fn(usize) -> bool) -> Able {
    let all = parts(class, team);
    let share = |kind: Kind| {
        let of = || all.iter().enumerate().filter(|(_, p)| p.kind == kind);
        let count = of().count();
        if count == 0 { 1.0 } else { of().filter(|(i, _)| works(*i)).count() as f32 / count as f32 }
    };
    Able { engines: share(Kind::Engine), steers: share(Kind::Bridge) > 0.0, drive: share(Kind::Drive) > 0.0 }
}

/// Which guns of a frigate are destroyed, one bit each: the heavy ones, and the
/// anti-aircraft ones.
pub fn broken_guns(works: impl Fn(usize) -> bool) -> (u32, u32) {
    let bits = |from: usize, count: usize| (0..count).filter(|i| !works(from + i)).fold(0, |all, i| all | 1 << i);
    (bits(0, HEAVY), bits(HEAVY, FLAK))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Rng;

    #[test]
    fn every_part_can_be_hit_from_somewhere() {
        for team in Model::ALL {
            let all = parts(team.class(), team.team());
            assert!(all.len() <= PARTS);
            let mut rng = Rng::new(5);
            for (i, p) in all.iter().enumerate() {
                let open = (0..400)
                    .filter(|_| {
                        let from = p.pos + rng.in_box(1.0).normalized_or(Vec3::FORWARD) * 600.0 * team.scale();
                        strike(team, from, p.pos).is_some_and(|s| s.1 == Some(i))
                    })
                    .count();
                println!("{team:?} {:?} {i}: open from {} % of all sides", p.kind, open / 4);
                assert!(open > 40, "{team:?} {:?} {i}", p.kind);
            }
        }
    }

    #[test]
    fn the_hull_protects_what_is_behind_it() {
        let hit = |team: Model, from, to| strike(team, from, to).map(|s| s.1.map(|i| parts(team.class(), team.team())[i].kind));
        // The black hole of the blue frigate is only open to the sides.
        assert_eq!(hit(Model::Slim, vec3(300.0, 0.0, 0.0), Vec3::ZERO), Some(Some(Kind::Drive)));
        assert_eq!(hit(Model::Slim, vec3(0.0, 300.0, 0.0), Vec3::ZERO), Some(None));
        assert_eq!(hit(Model::Fork, vec3(0.0, 300.0, 0.0), Vec3::ZERO), Some(Some(Kind::Drive)));
        // From behind, the engines; from the front, never.
        assert_eq!(hit(Model::Slim, vec3(9.0, 5.0, -400.0), vec3(9.0, 5.0, 400.0)), Some(Some(Kind::Engine)));
        assert_eq!(hit(Model::Slim, vec3(2.0, 0.0, 400.0), vec3(2.0, 0.0, -400.0)), Some(None));
        // Over the bow, it misses.
        assert_eq!(hit(Model::Slim, vec3(300.0, 60.0, 140.0), vec3(-300.0, 60.0, 140.0)), None);
        assert_eq!(fighter_part(vec3(1.9, 0.0, -8.0), Vec3::FORWARD), Some(3));
        assert_eq!(fighter_part(vec3(0.0, -7.0, 4.0), vec3(0.0, 1.0, 0.0)), None);
    }
}
