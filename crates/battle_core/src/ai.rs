//! Pilots for the ships without a human.

use crate::math::{Quat, Vec3, vec3};
use crate::sim::{AIM_CONE, Body, Class, Flight, Input, NO_TARGET, Order, SHOT_SPEED, SQUAD, Ship, TICK_RATE, agile_turn};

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

pub fn think(ships: &mut [Ship], tick: u32) {
    let frigates: Vec<(Vec3, Vec3)> = ships
        .iter()
        .filter(|s| s.class == Class::Frigate && s.hull > 0.0)
        .map(|s| (s.body.pos, s.body.vel))
        .collect();
    for i in 0..ships.len() {
        if ships[i].human || ships[i].hull <= 0.0 {
            continue;
        }
        if follow_orders(ships, i, tick, &frigates) {
            continue;
        }
        let current = ships[i].input.target;
        let lost = ships.get(current as usize).is_none_or(|t| t.hull <= 0.0);
        // Each ship looks around once a second, in turn.
        if (tick + i as u32).is_multiple_of(TICK_RATE) || lost && (tick + i as u32).is_multiple_of(10) {
            ships[i].input.target = nearest_enemy(ships, i);
        }
        if ships[i].class == Class::Fighter && attack(ships, i, tick, &frigates) {
            continue;
        }
        let Some(pos) = ships.get(ships[i].input.target as usize).map(|t| t.body.pos) else {
            ships[i].input = Input { throttle: 128, ..Input::default() };
            continue;
        };
        let ship = &mut ships[i];
        let to = pos - ship.body.pos;
        let (pitch, yaw, _) = steer(ship.body.rot, to.normalized_or(Vec3::FORWARD));
        ship.input.pitch = pitch;
        ship.input.yaw = yaw;
        ship.input.throttle = if to.length() > 1500.0 { 255 } else { 60 };
        ship.input.fire = true;
    }
}

/// Fights the ship's current target. False if it has none.
fn attack(ships: &mut [Ship], i: usize, tick: u32, frigates: &[(Vec3, Vec3)]) -> bool {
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
/// `Order::Cover` is about enemies this close to the leader.
const COVER: f32 = 1000.0;

/// Does what the player leading this ship asks. False if nobody does, or if
/// they leave it free.
fn follow_orders(ships: &mut [Ship], i: usize, tick: u32, frigates: &[(Vec3, Vec3)]) -> bool {
    let Some(leader) = ships.get(ships[i].leader as usize).filter(|l| l.hull > 0.0) else { return false };
    let (body, asked, team, id) = (leader.body, leader.input, ships[i].team, ships[i].leader);
    let enemy = |ships: &[Ship], t: u16| ships.get(t as usize).is_some_and(|t| t.team != team && t.hull > 0.0);
    match asked.order {
        Order::Free => return false,
        Order::Attack if enemy(ships, asked.mark) => {
            ships[i].input.target = asked.mark;
            return attack(ships, i, tick, frigates);
        }
        Order::Cover => {
            // Beside the leader, the target may only be the one the leader shoots at.
            let chasing = ships[i].input.flight == Flight::Plane;
            if (tick + i as u32).is_multiple_of(TICK_RATE / 2) {
                ships[i].input.target = threat(ships, i, body.pos, id);
            } else if !chasing || !enemy(ships, ships[i].input.target) {
                ships[i].input.target = NO_TARGET;
            }
            if attack(ships, i, tick, frigates) {
                return true;
            }
        }
        Order::Attack | Order::Formation => {}
    }
    let prey = ships.get(asked.target as usize).filter(|_| enemy(ships, asked.target)).map(|t| (t.body.pos, t.body.vel));
    let ship = &mut ships[i];
    ship.input = hold_place(&ship.body, &body, PLACES[ship.slot as usize], frigates);
    // Turns shooting with its neighbour, so that the squad is not one huge gun.
    let turn = (tick / 40 + ship.slot as u32).is_multiple_of(2);
    if let Some((pos, vel)) = prey.filter(|_| asked.fire && turn)
        && (pos - ship.body.pos).length() < ship.class.specs().range
        && let Some(aim) = aim(ship.body.rot, lead(ship.body.pos, pos, vel, SHOT_SPEED))
    {
        (ship.input.aim, ship.input.fire, ship.input.target) = (aim, true, asked.target);
    }
    true
}

/// The enemy fighter that most endangers the leader, seen from ship `i`.
fn threat(ships: &[Ship], i: usize, leader: Vec3, id: u16) -> u16 {
    let me = &ships[i];
    let near = |s: &Ship| (s.body.pos - leader).length() < COVER;
    ships
        .iter()
        .enumerate()
        .filter(|(_, s)| s.team != me.team && s.hull > 0.0 && s.class == Class::Fighter && near(s))
        .map(|(j, s)| (j, (s.body.pos - me.body.pos).length() - if s.input.target == id { COVER } else { 0.0 }))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(NO_TARGET, |(j, _)| j as u16)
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
/// needed rather than turning away.
fn hold_place(me: &Body, leader: &Body, place: Vec3, frigates: &[(Vec3, Vec3)]) -> Input {
    let gap = leader.pos + leader.rot.rotate(place) - me.pos;
    let dist = gap.length();
    // Closes the gap in about half a second, or as fast as it can.
    let wanted = leader.vel + gap * (2.0f32).min(250.0 / dist.max(1.0));
    let speed = wanted.length();
    let wanted = around(me.pos, wanted.normalized_or(leader.forward()), frigates) * speed;

    // Far away it points where it goes; once there, where the leader points.
    let away = ((dist - 60.0) / 140.0).clamp(0.0, 1.0);
    let nose = (leader.forward() * (1.0 - away) + wanted.normalized_or(leader.forward()) * away).normalized_or(leader.forward());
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
