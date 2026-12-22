//! Pilots for the ships without a human.

use crate::math::{Quat, Vec3};
use crate::sim::{Class, Input, NO_TARGET, Ship, TICK_RATE};

#[derive(Default)]
pub struct Brain {
    /// Until this tick, fly away instead of ramming the target.
    evade_until: u32,
}

/// Direction in which to shoot to hit a target that keeps its course.
pub fn lead(from: Vec3, target: Vec3, target_vel: Vec3, shot_speed: f32) -> Vec3 {
    let flight = (target - from).length() / shot_speed;
    (target + target_vel * flight - from).normalized_or(Vec3::FORWARD)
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
        let Some((pos, vel)) = ships.get(ships[i].input.target as usize).map(|t| (t.pos, t.vel)) else {
            ships[i].input = Input { throttle: 128, ..Input::default() };
            continue;
        };
        let ship = &mut ships[i];
        let sp = ship.class.specs();
        let to = pos - ship.pos;
        let dist = to.length();
        match ship.class {
            Class::Fighter => {
                if dist < 120.0 {
                    ship.brain.evade_until = tick + TICK_RATE * 3 / 2;
                }
                let evading = tick < ship.brain.evade_until;
                let dir = if evading {
                    (ship.rot.rotate(Vec3 { x: 0.6, y: 0.5, z: 1.0 }) - to * (0.5 / dist.max(1.0))).normalized_or(Vec3::FORWARD)
                } else {
                    lead(ship.pos, pos, vel, 1200.0)
                };
                let (pitch, yaw, ahead) = steer(ship.rot, dir);
                ship.input.pitch = pitch;
                ship.input.yaw = yaw;
                ship.input.throttle = 255;
                ship.input.fire = !evading && ahead > 0.995 && dist < sp.range * 0.7;
            }
            Class::Frigate => {
                let (pitch, yaw, _) = steer(ship.rot, to.normalized_or(Vec3::FORWARD));
                ship.input.pitch = pitch;
                ship.input.yaw = yaw;
                ship.input.throttle = if dist > 1500.0 { 255 } else { 60 };
                ship.input.fire = true;
            }
        }
    }
}

fn nearest_enemy(ships: &[Ship], i: usize) -> u16 {
    let me = &ships[i];
    let mut best = (f32::MAX, NO_TARGET);
    for (j, s) in ships.iter().enumerate() {
        if s.team != me.team && s.hull > 0.0 {
            let d = s.pos - me.pos;
            let d2 = d.dot(d);
            if d2 < best.0 {
                best = (d2, j as u16);
            }
        }
    }
    best.1
}
