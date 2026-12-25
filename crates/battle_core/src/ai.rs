//! Pilots for the ships without a human.

use crate::math::{Quat, Vec3, vec3};
use crate::groups::{self, Groups};
use crate::guns::{SHELL_RANGE, SHELL_SPEED};
use crate::sim::{AIM_CONE, Body, Class, Flight, Input, NO_TARGET, SHOT_SPEED, SQUAD, Ship, Shot, TICK_RATE, Task, Team, agile_turn, segment_gap};
use crate::state::pack_dir;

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
            self.evade_until = tick + TICK_RATE * 5 / 2 + tick * 7 % TICK_RATE;
        }
        if tick < self.evade_until {
            let away = me.rot.rotate(Vec3 { x: 0.25, y: 0.2, z: 1.0 }) - to * (0.5 / dist);
            return Plan { dir: away.normalized_or(Vec3::FORWARD), throttle: 255, attack: false, boost: true };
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

/// Stick position that turns a ship towards a direction, and how well it is
/// aligned already (1 = dead ahead).
pub fn steer(rot: Quat, dir: Vec3) -> (i8, i8, f32) {
    let l = rot.conjugate().rotate(dir);
    let (mut pitch, mut yaw) = (-l.y * 4.0, l.x * 4.0);
    if l.z < 0.0 {
        yaw = if l.x < 0.0 { -1.0 } else { 1.0 };
        pitch = pitch.clamp(-0.5, 0.5);
    }
    (quantize(pitch), quantize(yaw), l.z)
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

/// Looks for an enemy fighter within `zone` of this ship and not far from
/// `centre`: one that nobody hunts if possible, and never one that enough
/// others do.
pub(crate) fn seek(ships: &mut [Ship], i: usize, tick: u32, claims: &mut Claims, zone: f32, centre: Vec3) {
    let me = &ships[i];
    let (pos, forward, current, team) = (me.body.pos, me.body.forward(), me.input.target, me.team);
    let lost = ships.get(current as usize).is_none_or(|t| t.hull <= 0.0 || t.team == team);
    // Each ship looks around once a second, in turn.
    if !(tick + i as u32).is_multiple_of(if lost { 10 } else { TICK_RATE }) {
        return;
    }
    let best = ships
        .iter()
        .enumerate()
        .filter(|(_, s)| s.team != team && s.hull > 0.0 && s.class == Class::Fighter && (s.body.pos - centre).length() < zone * 1.5)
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

pub(crate) fn think(ships: &mut [Ship], shots: &[Shot], groups: &mut Groups, tick: u32) {
    groups.update(ships, tick);
    let mut claims = Claims::new(ships);
    let frigates: Vec<(Vec3, Vec3)> = ships
        .iter()
        .filter(|s| s.class == Class::Frigate && s.hull > 0.0)
        .map(|s| (s.body.pos, s.body.vel))
        .collect();
    for i in 0..ships.len() {
        if ships[i].human || ships[i].hull <= 0.0 {
            continue;
        }
        if ships[i].class == Class::Fighter {
            let before = ships[i].input.target;
            if follow_orders(ships, i, tick, &frigates, shots, &claims) {
                claims.add(before, -1);
                claims.add(ships[i].input.target, 1);
            } else if !groups.fly(ships, i, tick, &frigates, &mut claims) {
                // On its own, such as a wingman whose leader is destroyed.
                seek(ships, i, tick, &mut claims, f32::MAX, Vec3::ZERO);
                if !attack(ships, i, tick, &frigates) {
                    ships[i].input = groups::wander();
                }
            }
            continue;
        }
        let current = ships[i].input.target;
        let lost = ships.get(current as usize).is_none_or(|t| t.hull <= 0.0);
        // Each ship looks around once a second, in turn.
        if (tick + i as u32).is_multiple_of(TICK_RATE) || lost && (tick + i as u32).is_multiple_of(10) {
            ships[i].input.target = nearest_enemy(ships, i);
        }
        let Some(pos) = ships.get(ships[i].input.target as usize).map(|t| t.body.pos) else {
            ships[i].input = groups::wander();
            continue;
        };
        let gun = heavy_target(ships, i);
        let ship = &mut ships[i];
        let to = pos - ship.body.pos;
        let (pitch, yaw, _) = steer(ship.body.rot, to.normalized_or(Vec3::FORWARD));
        ship.input.pitch = pitch;
        ship.input.yaw = yaw;
        ship.input.throttle = if to.length() > 1500.0 { 255 } else { 60 };
        ship.input.fire = gun.is_some();
        ship.input.gun = gun.map_or([0; 3], pack_dir);
    }
}

/// Where a frigate's heavy guns should shoot: at the nearest enemy frigate.
fn heavy_target(ships: &[Ship], i: usize) -> Option<Vec3> {
    let me = &ships[i];
    let distance = |s: &Ship| (s.body.pos - me.body.pos).length();
    ships
        .iter()
        .filter(|s| s.class == Class::Frigate && s.team != me.team && s.hull > 0.0 && distance(s) < SHELL_RANGE * 0.85)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .map(|t| lead(me.body.pos, t.body.pos, t.body.vel, SHELL_SPEED))
}

/// Fights the ship's current target. False if it has none.
pub(crate) fn attack(ships: &mut [Ship], i: usize, tick: u32, frigates: &[(Vec3, Vec3)]) -> bool {
    let target = ships[i].input.target;
    let Some((pos, vel)) = ships.get(target as usize).map(|t| (t.body.pos, t.body.vel)) else { return false };
    let ship = &mut ships[i];
    let mut plan = ship.brain.dogfight(&ship.body, pos, vel, tick);
    plan.dir = around(ship.body.pos, plan.dir, frigates);
    ship.input = plan.input(&ship.body, target);
    true
}

/// Where each wingman flies, seen from the leader: on both sides and a little
/// ahead, so that the player sees them without having them in their sights.
const PLACES: [Vec3; SQUAD] = [vec3(-24.0, 0.0, 20.0), vec3(24.0, 0.0, 20.0), vec3(-42.0, 3.0, 38.0), vec3(42.0, 3.0, 38.0)];
/// The same around a frigate, out of the way of its guns.
const ESCORT: [Vec3; SQUAD] = [vec3(-110.0, 10.0, 90.0), vec3(110.0, 10.0, 90.0), vec3(-130.0, 0.0, -40.0), vec3(130.0, 0.0, -40.0)];
/// `Task::Cover` is about enemies this close to the leader.
const COVER: f32 = 1000.0;
/// In formation, a wingman shoots at enemies this close, and turns its nose
/// this far from the leader's, in radians.
const REACH: f32 = 1100.0;
const LEAN: f32 = 0.26;

/// Does what the player leading this ship asks. False if nobody does.
fn follow_orders(ships: &mut [Ship], i: usize, tick: u32, frigates: &[(Vec3, Vec3)], shots: &[Shot], claims: &Claims) -> bool {
    let Some(leader) = ships.get(ships[i].leader as usize).filter(|l| l.hull > 0.0) else { return false };
    let (body, squad, team, id) = (leader.body, leader.input.squad, ships[i].team, ships[i].leader);
    let escort = leader.class == Class::Frigate;
    let enemy = |ships: &[Ship], t: u16| ships.get(t as usize).is_some_and(|t| t.team != team && t.hull > 0.0);
    // Beside the leader, the target may not be one to leave the formation for.
    let chasing = ships[i].input.flight == Flight::Plane && enemy(ships, ships[i].input.target);
    let look = (tick + i as u32).is_multiple_of(TICK_RATE / 2);
    match squad.tasks[ships[i].slot as usize] {
        Task::Attack(mark) if enemy(ships, mark) => {
            ships[i].input.target = mark;
            return attack(ships, i, tick, frigates);
        }
        Task::Engage => {
            if look && !chasing || !enemy(ships, ships[i].input.target) {
                ships[i].input.target = choose(ships, i, claims, |s| {
                    let locked = squad.locks.contains(&s.0);
                    Some((s.1.body.pos - body.pos).length() - if locked { 3000.0 } else { 0.0 })
                });
            }
            return attack(ships, i, tick, frigates);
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
            if attack(ships, i, tick, frigates) {
                return true;
            }
        }
        Task::Attack(_) | Task::Formation => {}
    }

    let slot = ships[i].slot as usize;
    let mut place = if escort { ESCORT[slot] } else { PLACES[slot] };
    // They stay closer to their own frigate than `around` allows.
    let others: Vec<_> = frigates.iter().filter(|f| !escort || f.0 != body.pos).copied().collect();
    let frigates = &others[..];
    if escort {
        let (me, axis) = (ships[i].body.pos, body.forward() * Class::Frigate.specs().half_length);
        let (gap, _) = segment_gap(me, body.pos + body.rot.rotate(place), body.pos - axis, body.pos + axis);
        if gap < 65.0 {
            // The hull is in the way: go over it first.
            place = vec3(place.x * 0.3, 170.0, place.z);
        }
    }
    if !squad.armed {
        let ship = &mut ships[i];
        ship.input = hold_place(&ship.body, &body, place, body.forward(), dodge(&ship.body, team, shots), frigates);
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
    ship.input = Input { target, ..hold_place(&ship.body, &body, place, nose, Vec3::ZERO, frigates) };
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
        .filter(|(_, s)| s.team != me.team && s.hull > 0.0)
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
fn hold_place(me: &Body, leader: &Body, place: Vec3, nose: Vec3, extra: Vec3, frigates: &[(Vec3, Vec3)]) -> Input {
    let gap = leader.pos + leader.rot.rotate(place) - me.pos;
    let dist = gap.length();
    // Closes the gap in about half a second, or as fast as it can.
    let wanted = leader.vel + extra + gap * (2.0f32).min(250.0 / dist.max(1.0));
    let speed = wanted.length();
    let wanted = around(me.pos, wanted.normalized_or(leader.forward()), frigates) * speed;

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
pub(crate) fn keep_place(me: &Body, leader: &Body, slot: usize, frigates: &[(Vec3, Vec3)]) -> Input {
    hold_place(me, leader, PLACES[slot % SQUAD], leader.forward(), Vec3::ZERO, frigates)
}

/// Leads a group: turns gently and stays level, so that the others can follow.
pub(crate) fn cruise(me: &Body, dir: Vec3, throttle: u8, frigates: &[(Vec3, Vec3)]) -> Input {
    let l = me.rot.conjugate().rotate(around(me.pos, dir, frigates));
    let off = l.x.hypot(l.y);
    let push = (off.atan2(l.z) * 0.8).min(0.22) / off.max(1e-5);
    let level = -me.rot.rotate(vec3(1.0, 0.0, 0.0)).y;
    let up = me.rot.rotate(vec3(0.0, 1.0, 0.0)).y;
    let roll = if up < 0.0 { 0.4 } else { level * 0.6 - l.x * push * 0.5 };
    Input { pitch: quantize(-l.y * push), yaw: quantize(l.x * push), roll: quantize(roll), throttle, flight: Flight::Agile, ..Input::default() }
}

/// Flees at full power, weaving to be harder to hit.
pub(crate) fn run(me: &Body, dir: Vec3, i: usize, tick: u32, frigates: &[(Vec3, Vec3)]) -> Input {
    let t = tick as f32 / TICK_RATE as f32 * 2.1 + i as f32;
    let dir = (dir + vec3(t.sin(), (t * 0.7).cos(), 0.0) * 0.28).normalized_or(dir);
    Plan { dir: around(me.pos, dir, frigates), throttle: 255, attack: false, boost: true }.input(me, NO_TARGET)
}

/// Bends a direction so as not to fly into a frigate.
fn around(from: Vec3, dir: Vec3, frigates: &[(Vec3, Vec3)]) -> Vec3 {
    const CLEARANCE: f32 = 260.0;
    let mut out = dir;
    for &(pos, vel) in frigates {
        let to = pos + vel - from;
        let along = to.dot(dir);
        let aside = dir * along - to;
        let miss = aside.length();
        if (-CLEARANCE..700.0).contains(&along) && miss < CLEARANCE {
            let push = (1.0 - miss / CLEARANCE) * 2.0 + 0.3;
            out += aside.normalized_or(Vec3 { x: 0.0, y: 1.0, z: 0.0 }) * push;
        }
    }
    out.normalized_or(dir)
}

/// The nearest enemy, with a preference for those already ahead.
fn nearest_enemy(ships: &[Ship], i: usize) -> u16 {
    let me = &ships[i];
    let forward = me.body.forward();
    let mut best = (f32::MAX, NO_TARGET);
    for (j, s) in ships.iter().enumerate() {
        if s.team != me.team && s.hull > 0.0 {
            let d = s.body.pos - me.body.pos;
            let dist = d.length();
            let cost = dist * 1.6 - d.dot(forward) * 0.6;
            if cost < best.0 {
                best = (cost, j as u16);
            }
        }
    }
    best.1
}
