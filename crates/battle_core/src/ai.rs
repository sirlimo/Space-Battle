//! Pilots for the ships without a human.

use crate::math::{Quat, Vec3, vec3};
use crate::sim::{Body, Class, Input, NO_TARGET, SHOT_SPEED, Ship, TICK_RATE};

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
    let q = |v: f32| (v.clamp(-1.0, 1.0) * 127.0) as i8;
    let off = l.x.hypot(l.y);
    if l.z > 0.0 && off < 0.12 {
        // Nearly there: fine corrections, wings brought back level.
        let level = -rot.rotate(vec3(1.0, 0.0, 0.0)).y;
        return (q(-l.y * 9.0), q(l.x * 14.0), q(level * 0.5 - l.x * 3.0), l.z);
    }
    // Roll until the direction is above the canopy, then pull, though never
    // as hard as a good player could.
    let aside = l.x.atan2(l.y);
    let pull = aside.cos().max(0.0).powi(2) * if l.z > 0.0 { (off * 4.0).min(1.0) } else { 1.0 };
    (q(-pull * 0.7), q(l.x), q(-aside * 1.2), l.z)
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
    let q = |v: f32| (v.clamp(-1.0, 1.0) * 127.0) as i8;
    (q(pitch), q(yaw), l.z)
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
        let current = ships[i].input.target;
        let lost = ships.get(current as usize).is_none_or(|t| t.hull <= 0.0);
        // Each ship looks around once a second, in turn.
        if (tick + i as u32).is_multiple_of(TICK_RATE) || lost && (tick + i as u32).is_multiple_of(10) {
            ships[i].input.target = nearest_enemy(ships, i);
        }
        let Some((pos, vel)) = ships.get(ships[i].input.target as usize).map(|t| (t.body.pos, t.body.vel)) else {
            ships[i].input = Input { throttle: 128, ..Input::default() };
            continue;
        };
        let ship = &mut ships[i];
        match ship.class {
            Class::Fighter => {
                let mut plan = ship.brain.dogfight(&ship.body, pos, vel, tick);
                plan.dir = around(ship.body.pos, plan.dir, &frigates);
                ship.input = plan.input(&ship.body, ship.input.target);
            }
            Class::Frigate => {
                let to = pos - ship.body.pos;
                let (pitch, yaw, _) = steer(ship.body.rot, to.normalized_or(Vec3::FORWARD));
                ship.input.pitch = pitch;
                ship.input.yaw = yaw;
                ship.input.throttle = if to.length() > 1500.0 { 255 } else { 60 };
                ship.input.fire = true;
            }
        }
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
