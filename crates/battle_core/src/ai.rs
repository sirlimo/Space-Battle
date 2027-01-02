//! Pilots for the ships without a human.

use crate::math::{Quat, Rng, Vec3, vec3};
use crate::groups::{self, Groups};
use crate::guns::{RELOAD_TICKS, SHELL_RANGE, SHELL_SPEED};
use crate::parts::parts;
use crate::rules::Skill;
use crate::sim::{AIM_CONE, Grid, Body, Class, Flight, Input, NO_TARGET, SHOT_SPEED, SQUAD, Ship, Shot, TICK_RATE, Task, Team, agile_turn, segment_gap};
use crate::state::{pack_dir, pack_place};
use crate::wrecks::Chunk;

#[derive(Default)]
pub struct Brain {
    /// Until this tick, fly away instead of ramming the target.
    evade_until: u32,
}

/// What a fighter pilot wants to do now.
pub struct Plan {
    pub dir: Vec3,
    pub throttle: u8,
    /// Fire once the nose points in this direction.
    pub attack: bool,
    pub boost: bool,
}

impl Plan {
    pub fn input(&self, me: &Body, target: u16) -> Input {
        let (pitch, yaw, roll, ahead) = bank(me.rot, self.dir);
        let fire = self.attack && ahead > 0.998;
        Input { pitch, yaw, roll, throttle: self.throttle, fire, boost: self.boost && ahead > 0.9, target, ..Input::default() }
    }
}

impl Brain {
    pub fn dogfight(&mut self, me: &Body, target: Vec3, target_vel: Vec3, tick: u32) -> Plan {
        let to = target - me.pos;
        let dist = to.length().max(1.0);
        let facing = me.forward().dot(to) / dist;
        // Too close to turn onto the target: draw away, then come back.
        if tick >= self.evade_until && dist < if facing > 0.9 { 90.0 } else { 220.0 } {
            self.evade_until = tick + TICK_RATE * 3 / 2 + tick * 7 % (TICK_RATE / 2);
        }
        if tick < self.evade_until {
            let away = me.rot.rotate(Vec3 { x: 0.25, y: 0.2, z: 1.0 }) - to * (0.5 / dist);
            return Plan { dir: away.normalized_or(Vec3::FORWARD), throttle: 255, attack: false, boost: false };
        }
        Plan {
            dir: lead(me.pos, target, target_vel, SHOT_SPEED),
            // Slower ships turn in a smaller circle.
            throttle: if facing < 0.5 { 130 } else { 255 },
            attack: dist < Class::Fighter.specs().range * 0.5,
            boost: dist > 1200.0,
        }
    }
}

/// Direction in which to shoot to hit a target that keeps its course.
pub fn lead(from: Vec3, target: Vec3, target_vel: Vec3, shot_speed: f32) -> Vec3 {
    let flight = (target - from).length() / shot_speed;
    (target + target_vel * flight - from).normalized_or(Vec3::FORWARD)
}

/// Stick position (pitch, yaw, roll) that turns a fighter towards a direction
/// as a plane does, and how well it is aligned already (1 = dead ahead).
fn bank(rot: Quat, dir: Vec3) -> (i8, i8, i8, f32) {
    let l = rot.conjugate().rotate(dir);
    let off = l.x.hypot(l.y);
    if l.z > 0.0 && off < 0.12 {
        // Nearly there: fine corrections, wings brought back level.
        let level = -rot.rotate(vec3(1.0, 0.0, 0.0)).y;
        return (quantize(-l.y * 9.0), quantize(l.x * 14.0), quantize(level * 0.5 - l.x * 3.0), l.z);
    }
    // Roll until the direction is above the canopy, then pull, though never
    // as hard as a good player could.
    let aside = l.x.atan2(l.y);
    let pull = aside.cos().max(0.0).powi(2) * if l.z > 0.0 { (off * 4.0).min(1.0) } else { 1.0 };
    (quantize(-pull * 0.7), quantize(l.x), quantize(-aside * 1.2), l.z)
}

/// How many fighters of the computer already hunt each ship.
pub(crate) struct Claims(Vec<u8>);

/// At most this many of them hunt the same fighter.
const HUNTERS: u8 = 3;

impl Claims {
    fn new(ships: &[Ship]) -> Claims {
        let mut all = Claims(vec![0; ships.len()]);
        for s in ships.iter().filter(|s| !s.human && s.class == Class::Fighter && s.hull > 0.0) {
            all.add(s.input.target, 1);
        }
        all
    }
    fn add(&mut self, target: u16, n: i8) {
        if let Some(c) = self.0.get_mut(target as usize) {
            *c = c.saturating_add_signed(n);
        }
    }
    /// Gives a ship another target.
    pub fn change(&mut self, target: &mut u16, new: u16) {
        self.add(*target, -1);
        self.add(new, 1);
        *target = new;
    }
}

/// Looks for an enemy fighter within `zone` of this ship and `leash` of
/// `centre`: one that nobody hunts if possible, and never one that enough
/// others do.
pub(crate) fn seek(ships: &mut [Ship], i: usize, tick: u32, claims: &mut Claims, zone: f32, leash: f32, centre: Vec3) {
    let me = &ships[i];
    let (pos, forward, current, team) = (me.body.pos, me.body.forward(), me.input.target, me.team);
    let lost = ships.get(current as usize).is_none_or(|t| !t.prey() || t.team == team);
    // Each ship looks around once a second, in turn.
    if !(tick + i as u32).is_multiple_of(if lost { 10 } else { TICK_RATE }) {
        return;
    }
    let best = ships
        .iter()
        .enumerate()
        .filter(|(_, s)| s.team != team && s.prey() && s.class == Class::Fighter && (s.body.pos - centre).length() < leash)
        .filter_map(|(j, s)| {
            let to = s.body.pos - pos;
            let dist = to.length();
            let mine = j == current as usize;
            let others = claims.0[j] - mine as u8;
            let cost = dist * 1.6 - to.dot(forward) * 0.6 + others as f32 * 3000.0 - if mine { 500.0 } else { 0.0 };
            (dist < zone && others < HUNTERS).then_some((cost, j as u16))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    claims.change(&mut ships[i].input.target, best.map_or(NO_TARGET, |b| b.1));
}

/// Something large to fly around: where, how fast it moves, how wide a berth to give.
pub(crate) type Hazard = (Vec3, Vec3, f32);

pub(crate) fn think(ships: &mut [Ship], shots: &[Shot], wrecks: &[Chunk], grid: &Grid, groups: &mut Groups, tick: u32) {
    groups.update(ships, tick);
    let mut claims = Claims::new(ships);
    // A mothership is as long as several of them in a row.
    let frigates = ships.iter().filter(|s| s.class.big() && s.hull > 0.0).flat_map(|s| {
        let (row, berth): (&[f32], f32) = if s.class == Class::Mothership { (&[-640.0, -320.0, 0.0, 320.0, 640.0], 340.0) } else { (&[0.0], 260.0) };
        row.iter().map(move |z| (s.body.pos + s.body.forward() * *z, s.body.vel, berth))
    });
    let pieces = wrecks.iter().filter(|c| c.class.big()).map(|c| (c.middle, Vec3::ZERO, c.piece.radius + 45.0));
    let hazards: Vec<Hazard> = frigates.chain(pieces).collect();
    for i in 0..ships.len() {
        let crew = ships[i].class.big() && ships[i].input.stand;
        if ships[i].human && !crew || ships[i].hull <= 0.0 {
            if ships[i].class.big() && ships[i].hull > 0.0 {
                // The captain only says what to shoot at.
                gunnery(ships, i, tick);
            }
            continue;
        }
        if ships[i].class == Class::Fighter {
            // Also flies around the fighters it is about to run into.
            let mut own = Vec::new();
            near_misses(ships, i, grid, &mut own);
            if !own.is_empty() {
                own.extend_from_slice(&hazards);
            }
            let hazards = if own.is_empty() { &hazards } else { &own };
            let before = ships[i].input.target;
            if follow_orders(ships, i, tick, hazards, shots, &claims) {
                claims.add(before, -1);
                claims.add(ships[i].input.target, 1);
            } else if !groups.fly(ships, i, tick, hazards, &mut claims) {
                // On its own, such as a wingman whose leader is destroyed.
                seek(ships, i, tick, &mut claims, f32::MAX, f32::MAX, Vec3::ZERO);
                if !attack(ships, i, tick, hazards) {
                    ships[i].input = groups::wander();
                }
            }
            continue;
        }
        command(ships, i, tick);
    }
}

/// Fighters that will soon come too close to this one if both keep their course:
/// where they will be then.
fn near_misses(ships: &[Ship], i: usize, grid: &Grid, out: &mut Vec<Hazard>) {
    const SOON: f32 = 1.1;
    const BERTH: f32 = 20.0;
    let me = &ships[i].body;
    grid.near(me.pos, 260.0, |j| {
        let Some(other) = ships.get(j).filter(|s| j != i && s.solid()) else { return };
        let (gap, closing) = (other.body.pos - me.pos, me.vel - other.body.vel);
        let when = gap.dot(closing) / closing.dot(closing).max(1.0);
        if (0.0..SOON).contains(&when) && (gap - closing * when).length() < BERTH {
            // Each keeps to its own right, so that they do not dodge the same way.
            let right = me.rot.rotate(vec3(1.0, 0.0, 0.0));
            out.push((other.body.pos + other.body.vel * when - right * 4.0, Vec3::ZERO, BERTH));
        }
    });
}

/// Small thrusters keep computer pilots who fly side by side from drifting into
/// each other, or into the player they follow. Returns a change of speed.
pub(crate) fn elbow_room(ships: &[Ship], i: usize, grid: &Grid) -> Vec3 {
    const ROOM: f32 = 22.0;
    let me = &ships[i];
    let mut push = Vec3::ZERO;
    grid.near(me.body.pos, 60.0, |j| {
        let Some(other) = ships.get(j).filter(|s| j != i && s.team == me.team && s.solid()) else { return };
        let gap = me.body.pos - other.body.pos;
        // Where they will be in a moment.
        let soon = gap + (me.body.vel - other.body.vel) * 0.4;
        let near = 1.0 - soon.length().min(gap.length()) / ROOM;
        if near > 0.0 {
            let side = me.body.rot.rotate(vec3(if i < j { 1.0 } else { -1.0 }, 0.0, 0.0));
            push += (gap + soon).normalized_or(side) * near;
        }
    });
    push * (1.0 / push.length().max(1.0)) * (240.0 / TICK_RATE as f32)
}

/// How a frigate gets out of the way of the others: a push, of 1 at most, to the
/// side and up or down. It looks far ahead, as they are slow to turn.
fn give_way(ships: &[Ship], i: usize) -> Vec3 {
    const SOON: f32 = 16.0;
    const BERTH: f32 = 330.0;
    let me = &ships[i];
    let huge = |s: &Ship| s.class == Class::Mothership;
    let mut push = Vec3::ZERO;
    // Motherships are too slow to give way to anyone but each other.
    for (j, s) in ships.iter().enumerate().filter(|(j, s)| *j != i && s.class.big() && s.solid() && (huge(s) || !huge(me))) {
        let berth = if huge(me) { 2100.0 } else if huge(s) { 620.0 } else { BERTH };
        let axis = if huge(s) && !huge(me) { s.body.forward() * s.class.specs().half_length } else { Vec3::ZERO };
        let (_, near) = segment_gap(s.body.pos - axis, s.body.pos + axis, me.body.pos, me.body.pos);
        let place = s.body.pos + axis * (2.0 * near - 1.0);
        let (gap, closing) = (me.body.pos - place, s.body.vel - me.body.vel);
        let when = (gap.dot(closing) / closing.dot(closing).max(1.0)).clamp(0.0, SOON);
        let miss = gap - closing * when;
        // They are longer than high: a smaller difference in height is enough.
        let miss = vec3(miss.x, miss.y * 1.6, miss.z);
        let near = 1.0 - miss.length() / berth;
        if near > 0.0 {
            let up = if miss.y.abs() > 4.0 { miss.y.signum() } else if i < j { 1.0 } else { -1.0 };
            let level = vec3(miss.x, 0.0, miss.z).normalized_or(Vec3::ZERO);
            push += (level + vec3(0.0, up * 2.0, 0.0)) * near;
        }
    }
    push
}

/// Flies a frigate and aims its artillery. The computer's frigates share out
/// the enemy ones, and stay level: they are what tells up from down.
fn command(ships: &mut [Ship], i: usize, tick: u32) {
    /// They come this close to their opponent, then show their side.
    const STAND_OFF: f32 = 2200.0;
    /// Farther than this, they fold space rather than cross it.
    const FAR: f32 = 3600.0;
    let me = &ships[i];
    let huge = me.class == Class::Mothership;
    let stand_off = if huge { 3200.0 } else { STAND_OFF };
    let (pos, team) = (me.body.pos, me.team);
    let far = |s: &Ship| (s.body.pos - pos).length();
    let rival = |s: &Ship| s.class.big() && s.team != team && s.hull > 0.0 && !s.god;
    let lost = !ships.get(me.input.target as usize).is_some_and(rival);
    if (tick + i as u32 * 7).is_multiple_of(if lost { 10 } else { 2 * TICK_RATE }) {
        let others = |j: usize| {
            let aims = |(k, s): (usize, &Ship)| k != i && s.team == team && s.class.big() && s.hull > 0.0 && s.input.target == j as u16;
            ships.iter().enumerate().filter(|s| aims(*s)).count() as f32
        };
        let cost = |j: usize, s: &Ship| far(s) + others(j) * 5000.0 - if j == me.input.target as usize { 1200.0 } else { 0.0 };
        let rivals = ships.iter().enumerate().filter(|(_, s)| rival(s)).map(|(j, s)| (cost(j, s), j as u16));
        ships[i].input.target = rivals.min_by(|a, b| a.0.total_cmp(&b.0)).map_or(NO_TARGET, |t| t.1);
    }
    let rival = ships.get(ships[i].input.target as usize).map(|t| t.body);
    let clear = give_way(ships, i);
    let me = &mut ships[i];
    let (dir, throttle) = match rival {
        Some(t) if (t.pos - pos).length() > stand_off => (t.pos - pos, 220),
        Some(t) => {
            // Whichever way needs the smaller turn.
            let to = t.pos - pos;
            let aside = vec3(to.z, 0.0, -to.x);
            let aside = if aside.dot(me.body.forward()) < 0.0 { -aside } else { aside };
            (aside + to * 0.25, 130)
        }
        // Nobody to fight: they do not leave the battlefield.
        None => (if pos.length() > 4000.0 { -pos } else { me.body.forward() }, 60),
    };
    let dir = dir.normalized_or(Vec3::FORWARD) + vec3(clear.x, 0.0, clear.z) * 2.0;
    (me.input.pitch, me.input.yaw, me.input.roll) = helm(me.body.rot, dir);
    me.input.throttle = throttle;
    me.input.fold = None;
    let far = rival.is_some_and(|t| (t.pos - pos).length() > FAR);
    // Badly hurt, they leave to let the shield come back.
    let hurt = me.shield <= 0.0 && me.hull < 0.4 * me.class.specs().hull;
    // With a player on board, that is for them to decide.
    if !me.human && !huge && me.fold.is_none() && tick >= me.fold_ready && (tick + i as u32 * 97).is_multiple_of(2 * TICK_RATE) {
        let place = if hurt { Some(way_out(&ships[i], tick)) } else { rival.filter(|_| far).map(|t| way_in(ships, i, t.pos, tick)) };
        ships[i].input.fold = place.map(pack_place);
    }
    let me = &mut ships[i];
    // Rises or sinks only as far as the guns need: frigates fight at all
    // heights, not on one plane.
    let steep = rival.map_or(0.0, |t| {
        let to = t.pos - pos;
        let slope = to.y / to.x.hypot(to.z).max(1.0);
        (slope.abs() - 0.32).max(0.0).copysign(slope) * 6.0
    });
    me.input.slide = [0, quantize(steep + clear.y * 3.0), 0];
    gunnery(ships, i, tick);
}

/// The crew turns the artillery to what the captain designated, or to the nearest
/// enemy frigate, and shoots.
fn gunnery(ships: &mut [Ship], i: usize, tick: u32) {
    let (pos, team) = (ships[i].body.pos, ships[i].team);
    let rival = |s: &Ship| s.class.big() && s.team != team && s.hull > 0.0 && !s.god;
    let wanted = ships[i].input.target;
    let chosen = ships.get(wanted as usize).filter(|s| rival(s)).map(|_| wanted as usize);
    let far = |s: &Ship| (s.body.pos - pos).length();
    let nearest = || ships.iter().enumerate().filter(|(_, s)| rival(s)).min_by(|a, b| far(a.1).total_cmp(&far(b.1))).map(|r| r.0);
    let target = chosen.or_else(nearest);
    if wanted == NO_TARGET {
        ships[i].input.target = target.map_or(NO_TARGET, |t| t as u16);
    }
    let prey = target.map(|t| &ships[t]);
    let there = prey.is_some_and(Ship::solid);
    // Gunners are only human: each salvo goes a little aside. They keep at the
    // same part for a while, then choose another.
    let salvo = (tick / RELOAD_TICKS) as u64;
    let spread = match ships[i].terms.skill {
        Skill::Rookie => 0.016,
        Skill::Regular => 0.006,
        Skill::Ace => 0.002,
    };
    let error = Rng::new(salvo * 1009 + i as u64 * 31).in_box(spread);
    let mut taste = Rng::new(salvo / 5 * 1013 + i as u64 * 37);
    let mark = prey.map(|t| weak_spot(t, |_| taste.unit()));
    let rival = prey.map(|t| t.body);
    let me = &mut ships[i];
    let gun = rival.filter(|t| there && (t.pos - pos).length() < SHELL_RANGE * 0.85).map(|t| lead(pos, mark.unwrap_or(t.pos), t.vel, SHELL_SPEED));
    me.input.fire = gun.is_some();
    me.input.gun = gun.map_or([0; 3], |dir| pack_dir(dir + error));
}

/// Where a damaged frigate goes: behind its own side, far from the fight.
fn way_out(me: &Ship, tick: u32) -> Vec3 {
    let mut rng = Rng::new(tick as u64 * 1019 + 7);
    let side = if me.team == Team::Blue { -1.0 } else { 1.0 };
    vec3(rng.range(-2600.0, 2600.0), rng.range(-1700.0, 1700.0), me.body.pos.z.abs().max(2500.0) * side + side * rng.range(2500.0, 3500.0))
}

/// Where to come out of folded space to fight a frigate: in range of it, on
/// the near side, at any height, and away from all the others.
fn way_in(ships: &[Ship], i: usize, rival: Vec3, tick: u32) -> Vec3 {
    let mut rng = Rng::new(tick as u64 * 1013 + i as u64);
    let back = ships[i].body.pos - rival;
    let level = vec3(back.x, 0.0, back.z).normalized_or(Vec3::FORWARD);
    let room = |p: Vec3| {
        let others = ships.iter().enumerate().filter(|(j, s)| *j != i && s.class.big());
        let places = others.filter_map(|(_, s)| s.fold.map(|f| f.0).or((s.hull > 0.0).then_some(s.body.pos)));
        places.map(|o| (o - p).length()).fold(1500.0, f32::min)
    };
    let mut place = || {
        let turn = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), rng.range(-1.0, 1.0));
        rival + turn.rotate(level) * rng.range(2300.0, 3100.0) + vec3(0.0, rng.range(-900.0, 900.0), 0.0)
    };
    (0..10).map(|_| place()).max_by(|a, b| room(*a).total_cmp(&room(*b))).unwrap_or(rival)
}

/// Stick position (pitch, yaw, roll) that turns a frigate towards a
/// direction while it stays level, or nearly so to climb.
fn helm(rot: Quat, dir: Vec3) -> (i8, i8, i8) {
    const CLIMB: f32 = 0.10;
    let (nose, dir) = (rot.rotate(Vec3::FORWARD), dir.normalized_or(Vec3::FORWARD));
    // The turn around the vertical, positive to the right.
    let turn = (nose.z * dir.x - nose.x * dir.z).atan2(nose.x * dir.x + nose.z * dir.z);
    let climb = (dir.y * 0.6).clamp(-CLIMB, CLIMB);
    let level = -rot.rotate(vec3(1.0, 0.0, 0.0)).y;
    (quantize((nose.y - climb) * 4.0), quantize(turn * 3.0), quantize(level * 4.0))
}

/// Where a part of a frigate that still works is, the one that costs least by its
/// number and place, or the middle of the ship if all are destroyed.
fn weak_spot(prey: &Ship, mut cost: impl FnMut((usize, Vec3)) -> f32) -> Vec3 {
    let place = |p: Vec3| prey.body.pos + prey.body.rot.rotate(p);
    parts(prey.class, prey.team)
        .iter()
        .enumerate()
        .filter(|(n, _)| prey.parts[*n] > 0.0)
        .map(|(n, p)| (cost((n, place(p.pos))), place(p.pos)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(prey.body.pos, |b| b.1)
}

/// Cosine of how far the best pilots turn their guns.
const ACE_CONE: f32 = 0.9982;

/// Fights the ship's current target. False if it has none.
pub(crate) fn attack(ships: &mut [Ship], i: usize, tick: u32, hazards: &[Hazard]) -> bool {
    let target = ships[i].input.target;
    let Some((mut pos, vel)) = ships.get(target as usize).map(|t| (t.body.pos, t.body.vel)) else { return false };
    if ships[target as usize].class.big() {
        // Each fighter has its own idea of which part to destroy, among those
        // on its side.
        let from = ships[i].body.pos;
        pos = weak_spot(&ships[target as usize], |p| {
            let taste = ((p.0 * 37 + i * 101) % 97) as f32;
            (p.1 - from).length() + taste
        });
    }
    let ship = &mut ships[i];
    let mut plan = ship.brain.dogfight(&ship.body, pos, vel, tick);
    let shot = plan.dir;
    plan.dir = around(ship.body.pos, plan.dir, hazards);
    ship.input = plan.input(&ship.body, target);
    // The best do not wait to have the enemy dead ahead: they turn their guns.
    if ship.terms.skill == Skill::Ace
        && plan.attack
        && ship.body.forward().dot(shot) > ACE_CONE
        && let Some(at) = aim(ship.body.rot, shot)
    {
        (ship.input.aim, ship.input.fire) = (at, true);
    }
    true
}

/// Where each wingman flies, seen from the leader: on both sides and a little
/// ahead, so that the player sees them without having them in their sights.
pub(crate) const PLACES: [Vec3; SQUAD] = [vec3(-24.0, 0.0, 20.0), vec3(24.0, 0.0, 20.0), vec3(-42.0, 3.0, 38.0), vec3(42.0, 3.0, 38.0)];
/// The same around a frigate, out of the way of its guns.
const ESCORT: [Vec3; SQUAD] = [vec3(-110.0, 10.0, 90.0), vec3(110.0, 10.0, 90.0), vec3(-130.0, 0.0, -40.0), vec3(130.0, 0.0, -40.0)];
/// `Task::Cover` is about enemies this close to the leader.
const COVER: f32 = 1000.0;
/// In formation, a wingman shoots at enemies this close, and turns its nose
/// this far from the leader's, in radians.
const REACH: f32 = 1100.0;
const LEAN: f32 = 0.26;

/// Does what the player leading this ship asks. False if nobody does.
fn follow_orders(ships: &mut [Ship], i: usize, tick: u32, hazards: &[Hazard], shots: &[Shot], claims: &Claims) -> bool {
    let Some(leader) = ships.get(ships[i].leader as usize).filter(|l| l.hull > 0.0) else { return false };
    let (mut body, squad, team, id) = (leader.body, leader.input.squad, ships[i].team, ships[i].leader);
    if let Some(from) = leader.away {
        // They wait where it left, and it takes them along in the end.
        body.pos = from;
    }
    let escort = leader.class.big();
    let mother = leader.class == Class::Mothership;
    let enemy = |ships: &[Ship], t: u16| ships.get(t as usize).is_some_and(|t| t.team != team && t.prey());
    // Beside the leader, the target may not be one to leave the formation for.
    let chasing = ships[i].input.flight == Flight::Plane && enemy(ships, ships[i].input.target);
    let look = (tick + i as u32).is_multiple_of(TICK_RATE / 2);
    match squad.tasks[ships[i].slot as usize] {
        Task::Attack(mark) if enemy(ships, mark) => {
            ships[i].input.target = mark;
            return attack(ships, i, tick, hazards);
        }
        Task::Engage => {
            if look && !chasing || !enemy(ships, ships[i].input.target) {
                ships[i].input.target = choose(ships, i, claims, |s| {
                    let locked = squad.locks.contains(&s.0);
                    Some((s.1.body.pos - body.pos).length() - if locked { 3000.0 } else { 0.0 })
                });
            }
            return attack(ships, i, tick, hazards);
        }
        Task::Cover => {
            if look {
                ships[i].input.target = choose(ships, i, claims, |(_, s)| {
                    let near = s.class == Class::Fighter && (s.body.pos - body.pos).length() < COVER;
                    near.then(|| if s.input.target == id { -COVER } else { 0.0 })
                });
            } else if !chasing {
                ships[i].input.target = NO_TARGET;
            }
            if attack(ships, i, tick, hazards) {
                return true;
            }
        }
        Task::Attack(_) | Task::Formation => {}
    }

    let slot = ships[i].slot as usize;
    let mut place = if mother { ESCORT[slot] * 3.2 } else if escort { ESCORT[slot] } else { PLACES[slot] };
    // They stay closer to their own frigate than `around` allows.
    let others: Vec<_> = hazards.iter().filter(|f| !escort || (f.0 - body.pos).length() > if mother { 700.0 } else { 1.0 }).copied().collect();
    let hazards = &others[..];
    if escort {
        let (me, axis) = (ships[i].body.pos, body.forward() * if mother { Class::Mothership } else { Class::Frigate }.specs().half_length);
        let (gap, _) = segment_gap(me, body.pos + body.rot.rotate(place), body.pos - axis, body.pos + axis);
        if gap < if mother { 260.0 } else { 65.0 } {
            // The hull is in the way: go over it first.
            place = vec3(place.x * 0.3, if mother { 430.0 } else { 170.0 }, place.z);
        }
    }
    if !squad.armed {
        let ship = &mut ships[i];
        ship.input = hold_place(&ship.body, &body, place, body.forward(), dodge(&ship.body, team, shots), hazards);
        return true;
    }
    if look || !enemy(ships, ships[i].input.target) {
        let (me, current, ahead) = (ships[i].body.pos, ships[i].input.target, body.forward());
        ships[i].input.target = choose(ships, i, claims, |(j, s)| {
            let angle = (s.body.pos - me).normalized_or(ahead).dot(ahead).clamp(-1.0, 1.0).acos();
            let seen = (s.body.pos - me).length() < REACH && angle < LEAN + AIM_CONE;
            let wanted = if squad.locks.contains(&j) { 20_000.0 } else { 0.0 } + if j == current { 150.0 } else { 0.0 };
            seen.then_some(angle * 1500.0 - wanted)
        });
    }
    let target = ships[i].input.target;
    let prey = ships.get(target as usize).map(|t| (t.body.pos, t.body.vel));
    let ship = &mut ships[i];
    let shot = prey.map(|(pos, vel)| lead(ship.body.pos, pos, vel, SHOT_SPEED));
    let nose = shot.map_or(body.forward(), |dir| towards(body.forward(), dir, LEAN));
    ship.input = Input { target, ..hold_place(&ship.body, &body, place, nose, Vec3::ZERO, hazards) };
    // Turns shooting with its neighbour, so that the squad is not one huge gun.
    let turn = (tick / 40 + ship.slot as u32).is_multiple_of(2);
    if let (Some((pos, _)), Some(aim)) = (prey, shot.and_then(|dir| aim(ship.body.rot, dir))) {
        (ship.input.aim, ship.input.fire) = (aim, turn && (pos - ship.body.pos).length() < REACH);
    }
    true
}

/// The living enemy with the lowest cost, counting its distance. Wingmen
/// share out the enemies: one that another already has costs more, and one
/// that other friends hunt a little more.
fn choose(ships: &[Ship], i: usize, claims: &Claims, cost: impl Fn((u16, &Ship)) -> Option<f32>) -> u16 {
    let me = &ships[i];
    let mates: Vec<u16> =
        ships.iter().enumerate().filter(|(j, s)| *j != i && s.leader == me.leader && s.hull > 0.0).map(|(_, s)| s.input.target).collect();
    ships
        .iter()
        .enumerate()
        .filter(|(_, s)| s.team != me.team && s.prey())
        .filter_map(|(j, s)| {
            let taken = mates.iter().filter(|&&t| t == j as u16).count() as f32;
            Some((j as u16, cost((j as u16, s))? + (s.body.pos - me.body.pos).length() + taken * 4000.0 + claims.0[j] as f32 * 300.0 - if me.input.target == j as u16 { 300.0 } else { 0.0 }))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(NO_TARGET, |(j, _)| j)
}

/// Turns a direction towards another, by this angle at most.
fn towards(from: Vec3, to: Vec3, most: f32) -> Vec3 {
    let along = from.dot(to).clamp(-1.0, 1.0);
    if along.acos() <= most {
        return to;
    }
    let side = (to - from * along).normalized_or(Vec3::ZERO);
    from * most.cos() + side * most.sin()
}

/// Speed to add to get out of the way of the shots about to hit.
fn dodge(me: &Body, team: Team, shots: &[Shot]) -> Vec3 {
    const CLEAR: f32 = 26.0;
    let mut push = Vec3::ZERO;
    for s in shots.iter().filter(|s| s.team != team) {
        let (to, closing) = (me.pos - s.pos, s.vel - me.vel);
        let when = to.dot(closing) / closing.dot(closing).max(1.0);
        if !(0.0..0.9).contains(&when) {
            continue;
        }
        let miss = to - closing * when;
        let gap = miss.length();
        if gap < CLEAR {
            // Dead on target, any side is as good: the ship's own right.
            let aside = if gap > 0.5 { miss * (1.0 / gap) } else { me.rot.rotate(vec3(1.0, 0.0, 0.0)) };
            push += aside * (1.0 - gap / CLEAR + 0.2);
        }
    }
    push.normalized_or(Vec3::ZERO) * (push.length() * 200.0).min(120.0)
}

/// Where to turn the guns to shoot in this direction, if they reach that far.
fn aim(rot: Quat, dir: Vec3) -> Option<[i8; 2]> {
    let l = rot.conjugate().rotate(dir);
    let (x, y) = (l.x / l.z / AIM_CONE, l.y / l.z / AIM_CONE);
    (l.z > 0.0 && x.hypot(y) <= 1.0).then(|| [x, y].map(quantize))
}

fn quantize(v: f32) -> i8 {
    (v.clamp(-1.0, 1.0) * 127.0) as i8
}

/// Flies to a place beside the leader and stays there, sliding sideways as
/// needed rather than turning away. Once there, it points its nose at `nose`;
/// `extra` is a speed to add for a moment.
fn hold_place(me: &Body, leader: &Body, place: Vec3, nose: Vec3, extra: Vec3, hazards: &[Hazard]) -> Input {
    let gap = leader.pos + leader.rot.rotate(place) - me.pos;
    let dist = gap.length();
    // Closes the gap in about half a second, or as fast as it can.
    let wanted = leader.vel + extra + gap * (2.0f32).min(250.0 / dist.max(1.0));
    let speed = wanted.length();
    let wanted = around(me.pos, wanted.normalized_or(leader.forward()), hazards) * speed;

    // Far away it points where it goes.
    let away = ((dist - 60.0) / 140.0).clamp(0.0, 1.0);
    let nose = (nose * (1.0 - away) + wanted.normalized_or(leader.forward()) * away).normalized_or(leader.forward());
    let l = me.rot.conjugate().rotate(nose);
    let off = l.x.hypot(l.y);
    let push = (off.atan2(l.z) * 4.6 / agile_turn(false)).min(1.0) / off.max(1e-5);
    let up = me.rot.conjugate().rotate(leader.rot.rotate(vec3(0.0, 1.0, 0.0)));

    let full = Class::Fighter.specs().speed;
    let along = wanted.dot(me.forward()) / full;
    let missing = me.rot.conjugate().rotate(wanted - me.vel) * (1.0 / 25.0);
    Input {
        pitch: quantize(-l.y * push),
        yaw: quantize(l.x * push),
        roll: quantize(-up.x.atan2(up.y) * 1.1),
        throttle: (along.clamp(0.0, 1.0) * 255.0) as u8,
        boost: along > 1.05,
        flight: Flight::Agile,
        slide: [missing.x, missing.y, missing.z].map(quantize),
        ..Input::default()
    }
}

/// Holds the place of a group's member beside its leader.
pub(crate) fn keep_place(me: &Body, leader: &Body, slot: usize, hazards: &[Hazard]) -> Input {
    hold_place(me, leader, PLACES[slot % SQUAD], leader.forward(), Vec3::ZERO, hazards)
}

/// In formation too, but shoots at its target when the guns bear on it.
pub(crate) fn close_in(ships: &mut [Ship], i: usize, leader: &Body, slot: usize, hazards: &[Hazard]) {
    let target = ships[i].input.target;
    let Some((pos, vel)) = ships.get(target as usize).map(|t| (t.body.pos, t.body.vel)) else { return };
    let ship = &mut ships[i];
    let dir = lead(ship.body.pos, pos, vel, SHOT_SPEED);
    let nose = towards(leader.forward(), dir, LEAN);
    ship.input = Input { target, ..hold_place(&ship.body, leader, PLACES[slot % SQUAD], nose, Vec3::ZERO, hazards) };
    if let Some(aim) = aim(ship.body.rot, dir) {
        (ship.input.aim, ship.input.fire) = (aim, (pos - ship.body.pos).length() < REACH);
    }
}

/// Leads a group: turns gently and stays level, so that the others can follow.
pub(crate) fn cruise(me: &Body, dir: Vec3, throttle: u8, hazards: &[Hazard]) -> Input {
    let l = me.rot.conjugate().rotate(around(me.pos, dir, hazards));
    let off = l.x.hypot(l.y);
    let push = (off.atan2(l.z) * 0.8).min(0.22) / off.max(1e-5);
    let level = -me.rot.rotate(vec3(1.0, 0.0, 0.0)).y;
    let up = me.rot.rotate(vec3(0.0, 1.0, 0.0)).y;
    let roll = if up < 0.0 { 0.4 } else { level * 0.6 - l.x * push * 0.5 };
    Input { pitch: quantize(-l.y * push), yaw: quantize(l.x * push), roll: quantize(roll), throttle, flight: Flight::Agile, ..Input::default() }
}

/// Flees at full power, weaving to be harder to hit.
pub(crate) fn run(me: &Body, dir: Vec3, i: usize, tick: u32, hazards: &[Hazard]) -> Input {
    let t = tick as f32 / TICK_RATE as f32 * 2.1 + i as f32;
    let dir = (dir + vec3(t.sin(), (t * 0.7).cos(), 0.0) * 0.28).normalized_or(dir);
    Plan { dir: around(me.pos, dir, hazards), throttle: 255, attack: false, boost: true }.input(me, NO_TARGET)
}

/// Bends a direction so as not to fly into a frigate, or what is left of one.
fn around(from: Vec3, dir: Vec3, hazards: &[Hazard]) -> Vec3 {
    let mut out = dir;
    for &(pos, vel, berth) in hazards {
        let to = pos + vel - from;
        let along = to.dot(dir);
        let aside = dir * along - to;
        let miss = aside.length();
        if (-berth..700.0).contains(&along) && miss < berth {
            let push = (1.0 - miss / berth) * 2.0 + 0.3;
            out += aside.normalized_or(Vec3 { x: 0.0, y: 1.0, z: 0.0 }) * push;
        }
    }
    out.normalized_or(dir)
}
