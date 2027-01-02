//! The guns of a frigate: heavy turrets that its captain aims, and small
//! anti-aircraft guns that defend it by themselves.
//!
//! The host uses this to shoot. Every client runs the same code to show the
//! turrets turning and the anti-aircraft fire, so that none of it is sent.

use crate::ai::lead;
use crate::math::{Quat, Rng, Vec3, vec3};
use crate::state::unpack_dir;
use crate::parts::Model;
use crate::sim::{Body, DT, NO_TARGET, SHOT_SPEED, TICK_RATE};

pub const HEAVY: usize = 4;
pub const FLAK: usize = 12;

/// Heavy shells are slow but reach far beyond the anti-aircraft guns.
pub const SHELL_SPEED: f32 = 900.0;
pub const SHELL_RANGE: f32 = 5000.0;
pub const RELOAD_TICKS: u32 = 4 * TICK_RATE;
/// Turrets ready within this time of each other shoot together.
const SALVO_TICKS: u32 = TICK_RATE / 4;

pub const FLAK_RANGE: f32 = 900.0;
pub const FLAK_TICKS: u32 = 6;
/// Guns on the same fighter, or on the one that the captain aims at.
const GUNNERS: usize = 3;
const GUNNERS_WANTED: usize = 6;
/// Rounds a gun empties before it has to reload.
const MAGAZINE: u8 = 26;

/// Where a turret stands on the hull.
pub struct Mount {
    pub pos: Vec3,
    /// Under the hull, upside down.
    pub below: bool,
    /// How far it turns to the left and to the right of straight ahead.
    arc: (f32, f32),
    /// On a mothership, a battery: so many turrets one behind the other, this far
    /// apart, and how big they are. `pos` is the middle of the row.
    pub row: u8,
    gap: f32,
    pub size: f32,
}

const fn mount(x: f32, y: f32, z: f32, arc: (f32, f32)) -> Mount {
    Mount { pos: vec3(x, y, z), below: y < 0.0, arc, row: 1, gap: 0.0, size: 1.0 }
}
const fn battery(x: f32, y: f32, z: f32, arc: (f32, f32)) -> Mount {
    Mount { row: 3, gap: 42.0, size: 2.2, ..mount(x, y, z, arc) }
}
const fn nest(x: f32, y: f32, z: f32) -> Mount {
    Mount { row: 4, gap: 11.0, size: 1.6, ..mount(x, y, z, ROUND) }
}

/// The turrets of each model, whose hulls differ. Of the heavy ones,
/// each row stands higher than the one ahead, to shoot over it, and those side
/// by side do not turn towards each other.
pub struct Mounts {
    pub heavy: [Mount; HEAVY],
    pub flak: [Mount; FLAK],
}

pub fn mounts(model: Model) -> &'static Mounts {
    &MOUNTS[model as usize]
}

const HALF_TURN: f32 = std::f32::consts::PI;
const ROUND: (f32, f32) = (-HALF_TURN, HALF_TURN);
const LEFT: (f32, f32) = (-2.4, 0.35);
const RIGHT: (f32, f32) = (-0.35, 2.4);
static MOUNTS: [Mounts; 4] = [
    Mounts {
        heavy: [mount(-7.5, 12.8, 102.0, LEFT), mount(7.5, 12.8, 102.0, RIGHT), mount(-9.0, 19.2, 68.0, LEFT), mount(9.0, 19.2, 68.0, RIGHT)],
        flak: [
            mount(-15.0, 17.0, -120.0, ROUND),
            mount(15.0, 17.0, -120.0, ROUND),
            mount(-8.5, 56.4, -90.0, ROUND),
            mount(8.5, 56.4, -90.0, ROUND),
            mount(-11.0, 18.0, 36.0, ROUND),
            mount(11.0, 18.0, 36.0, ROUND),
            mount(-13.0, -17.4, -108.0, ROUND),
            mount(13.0, -17.4, -108.0, ROUND),
            mount(-13.0, -18.4, -50.0, ROUND),
            mount(13.0, -18.4, -50.0, ROUND),
            mount(-9.0, -15.5, 66.0, ROUND),
            mount(9.0, -15.5, 66.0, ROUND),
        ],
    },
    // Two on each prong, the others on the body.
    Mounts {
        heavy: [mount(-38.0, 13.4, 8.0, LEFT), mount(38.0, 13.4, 8.0, RIGHT), mount(-16.0, 19.5, -70.0, LEFT), mount(16.0, 19.5, -70.0, RIGHT)],
        flak: [
            mount(-24.0, 16.5, -126.0, ROUND),
            mount(24.0, 16.5, -126.0, ROUND),
            mount(-8.5, 50.4, -120.0, ROUND),
            mount(8.5, 50.4, -120.0, ROUND),
            mount(-31.0, 9.5, 56.0, ROUND),
            mount(31.0, 9.5, 56.0, ROUND),
            mount(-22.0, -13.0, -126.0, ROUND),
            mount(22.0, -13.0, -126.0, ROUND),
            mount(-14.0, -15.0, -76.0, ROUND),
            mount(14.0, -15.0, -76.0, ROUND),
            mount(-31.0, -9.5, 56.0, ROUND),
            mount(31.0, -9.5, 56.0, ROUND),
        ],
    },
    // Motherships: the heavy batteries ahead of the terraces and on the shoulders.
    Mounts {
        heavy: [battery(-62.0, 84.0, 220.0, LEFT), battery(62.0, 84.0, 220.0, RIGHT), battery(-132.0, 95.0, -300.0, LEFT), battery(132.0, 95.0, -300.0, RIGHT)],
        flak: [
            nest(-120.0, 91.0, -560.0),
            nest(120.0, 91.0, -560.0),
            nest(-44.0, 187.0, -330.0),
            nest(44.0, 187.0, -330.0),
            nest(-50.0, 64.0, 430.0),
            nest(50.0, 64.0, 430.0),
            nest(-90.0, -91.0, -560.0),
            nest(90.0, -91.0, -560.0),
            nest(-90.0, -91.0, -200.0),
            nest(90.0, -91.0, -200.0),
            nest(-50.0, -64.0, 400.0),
            nest(50.0, -64.0, 400.0),
        ],
    },
    Mounts {
        heavy: [battery(-100.0, 76.0, 200.0, LEFT), battery(100.0, 76.0, 200.0, RIGHT), battery(-132.0, 95.0, -300.0, LEFT), battery(132.0, 95.0, -300.0, RIGHT)],
        flak: [
            nest(-120.0, 91.0, -560.0),
            nest(120.0, 91.0, -560.0),
            nest(-44.0, 187.0, -330.0),
            nest(44.0, 187.0, -330.0),
            nest(-136.0, 44.0, 400.0),
            nest(136.0, 44.0, 400.0),
            nest(-90.0, -91.0, -560.0),
            nest(90.0, -91.0, -560.0),
            nest(-90.0, -91.0, -200.0),
            nest(90.0, -91.0, -200.0),
            nest(-136.0, -44.0, 400.0),
            nest(136.0, -44.0, 400.0),
        ],
    },
];

impl Mount {
    /// The turrets of the battery, from its middle, in the ship's axes.
    pub fn spots(&self) -> impl Iterator<Item = Vec3> + use<> {
        let (row, gap) = (self.row, self.gap);
        (0..row).map(move |i| vec3(0.0, 0.0, (i as f32 - (row - 1) as f32 * 0.5) * gap))
    }
    pub(crate) fn half_row(&self) -> f32 {
        (self.row - 1) as f32 * 0.5 * self.gap
    }
    /// From the turret's own axes to the ship's.
    fn frame(&self) -> Quat {
        if self.below { Quat { x: 0.0, y: 0.0, z: 1.0, w: 0.0 } } else { Quat::IDENTITY }
    }
}

/// Turn rates and the limits of the barrels, in radians.
struct Drive {
    turn: f32,
    raise: f32,
    /// Straight ahead, and how much lower on the sides, where the deck ends.
    lowest: f32,
    dip: f32,
    highest: f32,
    /// Where the barrels end, from the foot of the turret.
    height: f32,
    barrel: f32,
    /// How far off the barrels may point and still shoot.
    slack: f32,
}

impl Drive {
    fn lowest(&self, turn: f32) -> f32 {
        self.lowest - self.dip * turn.sin().abs()
    }
}

/// How high the barrels pivot above the foot of the turret.
pub const HEAVY_PIVOT: f32 = 3.6;
pub const FLAK_PIVOT: f32 = 1.6;

const HEAVY_DRIVE: Drive = Drive { turn: 0.75, raise: 0.45, lowest: -0.10, dip: 0.45, highest: 1.35, height: HEAVY_PIVOT, barrel: 22.0, slack: 0.01 };
const FLAK_DRIVE: Drive = Drive { turn: 2.2, raise: 1.6, lowest: -0.14, dip: 0.0, highest: 1.5, height: FLAK_PIVOT, barrel: 5.5, slack: 0.05 };

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turret {
    /// To the right from straight ahead, seen from the turret's own up.
    pub turn: f32,
    pub raise: f32,
}

impl Turret {
    /// One tick towards a direction given in the ship's axes, or back to rest.
    /// True once the barrels point there; never, if they cannot reach it.
    fn aim(&mut self, mount: &Mount, drive: &Drive, dir: Option<Vec3>) -> bool {
        let (turn, raise) = dir.map_or((0.0, 0.0), |d| angles(mount, d));
        let round = mount.arc == ROUND;
        let (to, up) = (turn.clamp(mount.arc.0, mount.arc.1), raise.clamp(drive.lowest(self.turn), drive.highest));
        let mut gap = to - self.turn;
        if round {
            gap = wrap(gap);
        }
        self.turn += gap.clamp(-drive.turn * DT, drive.turn * DT);
        if round {
            self.turn = wrap(self.turn);
        }
        self.raise += (up - self.raise).clamp(-drive.raise * DT, drive.raise * DT);
        let off = |a: f32| wrap(a).abs() * raise.cos();
        dir.is_some() && off(turn - self.turn) < drive.slack && (raise - self.raise).abs() < drive.slack
    }

    /// How the house and the barrels are turned, in the ship's axes.
    pub fn rotations(&self, mount: &Mount) -> [Quat; 2] {
        let house = mount.frame() * Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), self.turn);
        [house, house * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), -self.raise)]
    }

    /// Where shots leave the barrels, and where to, in world axes.
    fn muzzle(&self, mount: &Mount, drive: &Drive, body: &Body) -> (Vec3, Vec3) {
        let [house, barrels] = self.rotations(mount);
        let dir = barrels.rotate(Vec3::FORWARD);
        let at = mount.pos + (house.rotate(vec3(0.0, drive.height, 0.0)) + dir * drive.barrel) * mount.size;
        (body.pos + body.rot.rotate(at), body.rot.rotate(dir))
    }
}

/// The turn and raise of a direction given in the ship's axes.
fn angles(mount: &Mount, dir: Vec3) -> (f32, f32) {
    let d = mount.frame().conjugate().rotate(dir);
    (d.x.atan2(d.z), d.y.clamp(-1.0, 1.0).asin())
}

fn wrap(a: f32) -> f32 {
    (a + HALF_TURN).rem_euclid(2.0 * HALF_TURN) - HALF_TURN
}

/// The way from a heavy turret to a point, in the ship's axes: they all shoot at
/// the same place, though they stand far apart.
fn from_mount(mount: &Mount, at: Vec3) -> Vec3 {
    (at - mount.pos - vec3(0.0, HEAVY_PIVOT * mount.size, 0.0)).normalized_or(Vec3::FORWARD)
}

/// How far the captain of a frigate aims in this direction: as far as the enemy
/// there, frigates first. `enemies` gives the way to each, and whether it is one.
pub fn focus(dir: Option<Vec3>, enemies: impl Iterator<Item = (Vec3, bool)>) -> f32 {
    let Some(dir) = dir else { return 2500.0 };
    let off = |to: Vec3, big: bool| {
        let angle = (to.dot(dir) / to.length().max(1.0)).clamp(-1.0, 1.0).acos();
        (angle < 0.12).then_some((angle - if big { 0.08 } else { 0.0 }, to.length()))
    };
    let best = enemies.filter_map(|(to, big)| off(to, big)).min_by(|a, b| a.0.total_cmp(&b.0));
    best.map_or(2500.0, |b| b.1.clamp(400.0, SHELL_RANGE))
}

/// Can this mount point its barrels there?
fn reaches(mount: &Mount, drive: &Drive, dir: Vec3) -> bool {
    let (turn, raise) = angles(mount, dir);
    (mount.arc.0..=mount.arc.1).contains(&turn) && (drive.lowest(turn)..=drive.highest).contains(&raise)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heavy {
    pub turret: Turret,
    /// Points where the captain aims.
    pub aligned: bool,
    ready_at: u32,
    pub fired_at: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Flak {
    pub turret: Turret,
    /// The ship it shoots at, or `NO_TARGET`.
    pub target: u16,
    rounds: u8,
    ready_at: u32,
    pub fired_at: Option<u32>,
}

impl Flak {
    /// One round less; after the last, so many seconds to reload.
    fn spend(&mut self, tick: u32, reload: f32) {
        self.rounds -= 1;
        (self.ready_at, self.fired_at) = (tick + FLAK_TICKS, Some(tick));
        if self.rounds == 0 {
            self.rounds = MAGAZINE;
            self.ready_at = tick + (reload * TICK_RATE as f32) as u32;
        }
    }
}

/// A fighter that anti-aircraft guns could shoot.
#[derive(Clone, Copy)]
pub struct Prey {
    pub id: u16,
    pub pos: Vec3,
    pub vel: Vec3,
    /// See `exposure`.
    pub exposure: f32,
}

/// A round leaving an anti-aircraft gun.
pub struct Round {
    pub from: Vec3,
    pub dir: Vec3,
    /// How far the target is.
    pub distance: f32,
}

/// A gun that a player on board works by hand. The crew has the others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    /// The heavy ones first.
    pub gun: u8,
    /// Where they aim, see `pack_dir`.
    pub dir: [i16; 3],
    pub fire: bool,
}

#[derive(Clone, Debug)]
pub struct Guns {
    pub model: Model,
    pub heavy: [Heavy; HEAVY],
    pub flak: [Flak; FLAK],
    /// Those destroyed, one bit each: heavy, then anti-aircraft.
    pub broken: (u32, u32),
    /// The one that a player works.
    pub hand: Option<Hand>,
    salvo_at: u32,
}

impl Default for Guns {
    fn default() -> Self {
        Guns::new(Model::Slim)
    }
}

impl Guns {
    pub fn new(model: Model) -> Guns {
        Guns {
            model,
            heavy: [Heavy { turret: Turret::default(), aligned: false, ready_at: 0, fired_at: None }; HEAVY],
            flak: [Flak { turret: Turret::default(), target: NO_TARGET, rounds: MAGAZINE, ready_at: 0, fired_at: None }; FLAK],
            broken: (0, 0),
            hand: None,
            salvo_at: 0,
        }
    }

    /// No heavy gun shoots before this tick.
    pub fn hold(&mut self, until: u32) {
        self.heavy.iter_mut().for_each(|g| g.ready_at = g.ready_at.max(until));
    }

    /// Turns the heavy turrets for one tick towards what is this far from the
    /// middle of the ship, in a direction of the world.
    pub fn aim(&mut self, body: &Body, dir: Option<Vec3>, far: f32) {
        let local = dir.map(|d| body.rot.conjugate().rotate(d) * far);
        for (i, (g, m)) in self.heavy.iter_mut().zip(&mounts(self.model).heavy).enumerate() {
            // A destroyed one stays as it was, and a player turns their own.
            if self.hand.is_some_and(|h| h.gun as usize == i) {
                g.aligned = false;
                continue;
            }
            g.aligned = self.broken.0 & 1 << i == 0 && g.turret.aim(m, &HEAVY_DRIVE, local.map(|at| from_mount(m, at)));
        }
    }

    /// One tick of the gun that a player works. `far` is how far they aim. Shoots
    /// wherever it points: returns the salvo of a heavy one, and what leaves a
    /// small one.
    pub fn work(&mut self, body: &Body, tick: u32, far: f32) -> (u8, Option<Round>) {
        let Some(hand) = self.hand else { return (0, None) };
        let i = hand.gun as usize;
        let dir = unpack_dir(hand.dir).map(|d| body.rot.conjugate().rotate(d));
        if i < HEAVY {
            if self.broken.0 & 1 << i != 0 {
                return (0, None);
            }
            let m = &mounts(self.model).heavy[i];
            let g = &mut self.heavy[i];
            g.aligned = g.turret.aim(m, &HEAVY_DRIVE, dir.map(|d| from_mount(m, d * far)));
            if !hand.fire || tick < g.ready_at {
                return (0, None);
            }
            (g.ready_at, g.fired_at) = (tick + RELOAD_TICKS, Some(tick));
            return (1 << i, None);
        }
        let i = i - HEAVY;
        if i >= FLAK || self.broken.1 & 1 << i != 0 {
            return (0, None);
        }
        let m = &mounts(self.model).flak[i];
        let g = &mut self.flak[i];
        g.target = NO_TARGET;
        g.turret.aim(m, &FLAK_DRIVE, dir);
        if !hand.fire || tick < g.ready_at {
            return (0, None);
        }
        let spot = body.rot.rotate(next_spot(m, g.rounds));
        g.spend(tick, 2.0);
        let (from, dir) = g.turret.muzzle(m, &FLAK_DRIVE, body);
        let from = from + spot;
        (0, Some(Round { from, dir, distance: FLAK_RANGE }))
    }

    /// Where the barrels of a gun point, in world axes.
    pub fn points(&self, gun: usize, body: &Body) -> Vec3 {
        let m = mounts(self.model);
        if gun < HEAVY { self.heavy_muzzle(gun, body).1 } else { self.flak[gun - HEAVY].turret.muzzle(&m.flak[gun - HEAVY], &FLAK_DRIVE, body).1 }
    }

    /// How ready a gun is, 0 to 1: with reloading, or how full its magazine is.
    pub fn ready(&self, gun: usize, tick: u32) -> f32 {
        if gun < HEAVY {
            return self.loaded(gun, tick);
        }
        let g = &self.flak[gun - HEAVY];
        if tick + FLAK_TICKS < g.ready_at { 0.0 } else { g.rounds as f32 / MAGAZINE as f32 }
    }

    /// Where a heavy turret points once it is turned that way, in world axes.
    pub fn bearing(&self, i: usize, body: &Body, dir: Vec3, far: f32) -> Vec3 {
        let at = body.rot.conjugate().rotate(dir) * far;
        body.rot.rotate(from_mount(&mounts(self.model).heavy[i], at))
    }

    /// Shoots every heavy turret that is loaded and points the right way.
    /// Returns which ones did, one bit each.
    pub fn shoot(&mut self, tick: u32) -> u8 {
        if tick < self.salvo_at {
            return 0;
        }
        let ready = |g: &Heavy| g.aligned && tick >= g.ready_at;
        let which = (0..HEAVY).filter(|&i| ready(&self.heavy[i])).fold(0, |all, i| all | 1 << i);
        self.fired(which, tick);
        which
    }

    pub fn fired(&mut self, which: u8, tick: u32) {
        if which == 0 {
            return;
        }
        self.salvo_at = tick + SALVO_TICKS;
        for (_, g) in self.heavy.iter_mut().enumerate().filter(|(i, _)| which & 1 << i != 0) {
            (g.ready_at, g.fired_at) = (tick + RELOAD_TICKS, Some(tick));
        }
    }

    /// Where the shells of a heavy turret leave, and where to.
    pub fn heavy_muzzle(&self, i: usize, body: &Body) -> (Vec3, Vec3) {
        self.heavy[i].turret.muzzle(&mounts(self.model).heavy[i], &HEAVY_DRIVE, body)
    }

    /// How far a heavy gun is with reloading, 0 to 1.
    pub fn loaded(&self, i: usize, tick: u32) -> f32 {
        1.0 - self.heavy[i].ready_at.saturating_sub(tick) as f32 / RELOAD_TICKS as f32
    }

    /// One tick of anti-aircraft defence. `wanted` is the captain's target.
    pub fn defend(&mut self, body: &Body, tick: u32, wanted: u16, prey: &[Prey], rng: &mut Rng, mut fire: impl FnMut(Round)) {
        let back = body.rot.conjugate();
        for i in 0..FLAK {
            if self.broken.1 & 1 << i != 0 {
                self.flak[i].target = NO_TARGET;
                continue;
            }
            if self.hand.is_some_and(|h| h.gun as usize == HEAVY + i) {
                continue;
            }
            let mount = &mounts(self.model).flak[i];
            let foot = body.pos + body.rot.rotate(mount.pos);
            let aim_at = |p: &Prey| lead(foot, p.pos, p.vel, SHOT_SPEED);
            let current = prey.iter().find(|p| p.id == self.flak[i].target);
            // Each gun looks around three times a second, in turn.
            if current.is_none() || (tick + i as u32 * 7).is_multiple_of(TICK_RATE / 3) {
                let mut best = (f32::MAX, NO_TARGET);
                for p in prey {
                    if !reaches(mount, &FLAK_DRIVE, back.rotate(aim_at(p))) {
                        continue;
                    }
                    // The guns share out the fighters around them.
                    let others = (0..FLAK).filter(|&j| j != i && self.flak[j].target == p.id).count();
                    if others >= if p.id == wanted { GUNNERS_WANTED } else { GUNNERS } {
                        continue;
                    }
                    // Motherships are longer than their guns reach.
                    if (p.pos - foot).length() > FLAK_RANGE * 1.2 {
                        continue;
                    }
                    let mut cost = (p.pos - foot).length() + others as f32 * 1500.0;
                    if p.id == wanted {
                        cost -= 1000.0;
                    } else if p.id == self.flak[i].target {
                        cost -= 250.0;
                    }
                    if cost < best.0 {
                        best = (cost, p.id);
                    }
                }
                self.flak[i].target = best.1;
            }
            let g = &mut self.flak[i];
            let target = prey.iter().find(|p| p.id == g.target);
            let dir = target.map(|p| back.rotate(aim_at(p)));
            let aligned = g.turret.aim(mount, &FLAK_DRIVE, dir);
            let Some(p) = target.filter(|_| aligned && tick >= g.ready_at) else { continue };
            let spot = body.rot.rotate(next_spot(mount, g.rounds));
            g.spend(tick, rng.range(1.8, 3.2));
            let (from, dir) = g.turret.muzzle(mount, &FLAK_DRIVE, body);
            let from = from + spot;
            let dir = (dir + rng.in_box(spread(p.exposure))).normalized_or(dir);
            fire(Round { from, dir, distance: (p.pos - from).length() });
        }
    }
}

impl Flak {
    /// Which gun of its battery has just shot.
    pub fn last_spot(&self, mount: &Mount) -> usize {
        (if self.rounds >= MAGAZINE { 1 } else { self.rounds + 1 } % mount.row) as usize
    }
}

/// The guns of a battery shoot in turn.
fn next_spot(mount: &Mount, rounds: u8) -> Vec3 {
    mount.spots().nth((rounds % mount.row) as usize).unwrap_or(Vec3::ZERO)
}

/// How well the anti-aircraft gunners know a fighter's moves, 0 to 1: it
/// grows as long as it stays around an enemy frigate.
pub fn exposure(now: f32, near: bool) -> f32 {
    (now + if near { DT / 22.0 } else { -DT / 7.0 }).clamp(0.0, 1.0)
}

/// Half the width of the cone in which rounds go, in radians.
fn spread(exposure: f32) -> f32 {
    0.14 * 0.12f32.powf(exposure)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(team: Model, dir: Vec3) -> Guns {
        let mut g = Guns::new(team);
        (0..60 * 8).for_each(|_| g.aim(&Body::default(), Some(dir), 1e6));
        g
    }

    #[test]
    fn heavy_turrets_turn_before_they_shoot() {
        for team in [Model::Slim, Model::Fork] {
            let right = vec3(1.0, 0.05, 0.0).normalized_or(Vec3::FORWARD);
            let mut g = Guns::new(team);
            g.aim(&Body::default(), Some(right), 1e6);
            assert_eq!(g.shoot(1), 0);
            let mut g = settle(team, right);
            for i in [1, 3] {
                assert!(g.heavy_muzzle(i, &Body::default()).1.dot(right) > 0.9999, "{i}");
            }
            assert_eq!(g.shoot(500), 0b1010, "not over the turrets next to them");
            assert_eq!(g.shoot(500 + RELOAD_TICKS - 1), 0);
            assert_eq!(g.shoot(500 + RELOAD_TICKS), 0b1010);
        }
    }

    #[test]
    fn heavy_turrets_do_not_shoot_through_their_ship() {
        for team in [Model::Slim, Model::Fork] {
            assert_eq!(settle(team, vec3(0.0, 0.8, 0.6)).shoot(1), 0b1111);
            assert_eq!(settle(team, vec3(0.0, -0.8, 0.6)).shoot(1), 0);
            // Over the side, they reach lower.
            assert_eq!(settle(team, vec3(0.0, -0.3, 1.0).normalized_or(Vec3::FORWARD)).shoot(1), 0);
            assert_eq!(settle(team, vec3(1.0, -0.4, 0.0).normalized_or(Vec3::FORWARD)).shoot(1), 0b1010);
            assert_eq!(settle(team, vec3(0.0, 0.0, -1.0)).shoot(1), 0);
            assert_eq!(settle(team, Vec3::FORWARD).shoot(1), 0b1111);
        }
    }

    #[test]
    fn small_guns_share_out_the_fighters() {
        for team in [Model::Slim, Model::Fork] {
            let around = |n: u16| -> Vec<Prey> {
                let place = |i: u16| { let a = i as f32 * 1.3; vec3(a.cos() * 600.0, 200.0 * (i as f32 % 3.0 - 1.0), a.sin() * 600.0) };
                (0..n).map(|id| Prey { id, pos: place(id), vel: Vec3::ZERO, exposure: 0.0 }).collect()
            };
            for (n, most) in [(1, GUNNERS), (6, 2)] {
                let (mut g, mut rng) = (Guns::new(team), Rng::new(1));
                (0..200).for_each(|t| g.defend(&Body::default(), t, NO_TARGET, &around(n), &mut rng, |_| {}));
                let on: Vec<usize> = (0..n).map(|id| g.flak.iter().filter(|f| f.target == id).count()).collect();
                println!("{n} fighters: {on:?} guns each");
                assert!(on.iter().all(|&c| (1..=most).contains(&c)));
            }
        }
    }

    #[test]
    fn the_longer_a_fighter_stays_the_better_they_aim() {
        let mut e = 0.0;
        (0..60 * 8).for_each(|_| e = exposure(e, true));
        assert!((0.3..0.5).contains(&e));
        assert!(spread(0.0) > 6.0 * spread(0.95));
        (0..60 * 8).for_each(|_| e = exposure(e, false));
        assert_eq!(e, 0.0);
    }
}
