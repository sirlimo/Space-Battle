//! Walking around on the bridge of a frigate.

use battle_core::math::{Quat, Vec3, vec3};

use crate::mesh::bridge::{self, Pose};
use crate::pilot::Keys;

/// Metres per second, and at a run.
const PACE: f32 = 2.6;
const RUN: f32 = 4.6;
/// Height of the eyes of someone who stands.
const TALL: f32 = 1.68;
/// Room that they take.
const WIDE: f32 = 0.25;
/// The highest step they climb.
const STEP: f32 = 0.4;
const LOOK_PER_PIXEL: f32 = 0.0016;

/// Where the player is, in the ship's axes from the floor of the bridge.
pub struct Walker {
    /// To the right and forwards.
    at: [f32; 2],
    /// Of the floor under them, smoothed.
    height: f32,
    /// To the right, and down.
    turn: [f32; 2],
    stride: f32,
}

/// What they can do from where they stand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Near {
    Seat,
    Door,
    Nothing,
}

impl Walker {
    /// Someone who gets up from the admiral's seat, looking there.
    pub fn new(look: Quat) -> Walker {
        let ahead = look.rotate(Vec3::FORWARD);
        let [x, z] = bridge::RISE;
        Walker {
            at: [x, z],
            height: bridge::floor_at(x, z).unwrap_or(0.0),
            turn: [ahead.x.atan2(ahead.z), -ahead.y.clamp(-0.98, 0.98).asin()],
            stride: 0.0,
        }
    }

    pub fn mouse(&mut self, right: f32, down: f32) {
        self.turn = [self.turn[0] + right * LOOK_PER_PIXEL, (self.turn[1] + down * LOOK_PER_PIXEL).clamp(-1.4, 1.4)];
    }

    /// In the ship's axes.
    pub fn look(&self) -> Quat {
        let axis = |v: Vec3, angle: f32| Quat::from_axis_angle(v, angle);
        axis(vec3(0.0, 1.0, 0.0), self.turn[0]) * axis(vec3(1.0, 0.0, 0.0), self.turn[1])
    }

    pub fn eye(&self) -> Vec3 {
        vec3(self.at[0], self.height + TALL + self.stride.sin() * 0.022, self.at[1])
    }

    pub fn near(&self) -> Near {
        let far = |to: [f32; 2]| (self.at[0] - to[0]).hypot(self.at[1] - to[1]);
        if far(bridge::SEAT) < 1.7 {
            Near::Seat
        } else if far(bridge::DOOR) < 2.0 {
            Near::Door
        } else {
            Near::Nothing
        }
    }

    pub fn step(&mut self, dt: f32, keys: &Keys) {
        let push = |more: bool, less: bool| more as i32 as f32 - less as i32 as f32;
        let (ahead, right) = (push(keys.z, keys.s), push(keys.d, keys.q));
        let length = ahead.hypot(right);
        if length > 0.0 {
            let far = if keys.boost { RUN } else { PACE } * dt.min(0.1) / length;
            let (sin, cos) = self.turn[0].sin_cos();
            let (x, z) = ((ahead * sin + right * cos) * far, (ahead * cos - right * sin) * far);
            // In small steps, so that nobody runs through a console; along the
            // obstacle when it cannot be straight.
            const PARTS: usize = 4;
            for _ in 0..PARTS {
                let (x, z) = (x / PARTS as f32, z / PARTS as f32);
                let [ahead, across, along] = [[x, z], [x, 0.0], [0.0, z]].map(|d| [self.at[0] + d[0], self.at[1] + d[1]]);
                let moved = [ahead, bridge::around_table(ahead, WIDE), across, along].into_iter().find(|&p| p != self.at && self.free(p));
                match moved {
                    Some(p) => self.at = p,
                    None => break,
                }
            }
            self.stride += far * length * 4.4;
        }
        let floor = bridge::floor_at(self.at[0], self.at[1]).unwrap_or(self.height);
        self.height += (floor - self.height) * (1.0 - (-14.0 * dt).exp());
    }

    fn free(&self, [x, z]: [f32; 2]) -> bool {
        let Some(from) = bridge::floor_at(self.at[0], self.at[1]) else { return false };
        let level = |x: f32, z: f32| bridge::floor_at(x, z).is_some_and(|to| (to - from).abs() <= STEP);
        let around = [(WIDE, 0.0), (-WIDE, 0.0), (0.0, WIDE), (0.0, -WIDE), (0.0, 0.0)];
        if !around.iter().all(|(a, b)| level(x + a, z + b)) || bridge::desk_at(x, z, WIDE, from) {
            return false;
        }
        // Nobody walks through others, but whoever is too close can leave.
        let clear = |to: [f32; 2], room: f32| {
            let far = (x - to[0]).hypot(z - to[1]);
            far > room || far > (self.at[0] - to[0]).hypot(self.at[1] - to[1])
        };
        clear(bridge::SEAT, 0.62)
            && bridge::crew().iter().filter(|s| !matches!(s.pose, Pose::Walking(_)) && (s.at.y - from).abs() < 1.0).all(|s| clear([s.at.x, s.at.z], 0.55))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(w: &mut Walker, turn: f32, seconds: f32) {
        w.turn = [turn, 0.0];
        for _ in 0..(seconds * 60.0) as usize {
            w.step(1.0 / 60.0, &Keys { z: true, ..Keys::default() });
            assert!(bridge::floor_at(w.at[0], w.at[1]).is_some());
        }
    }

    #[test]
    fn one_walks_everywhere_on_the_bridge() {
        use std::f32::consts::{FRAC_PI_2, PI};
        let mut w = Walker::new(Quat::IDENTITY);
        assert_eq!(w.near(), Near::Seat);
        // To the windows, and not through them.
        walk(&mut w, 0.0, 8.0);
        assert!((9.0..10.4).contains(&w.at[1]) && w.near() == Near::Nothing, "{:?}", w.at);
        // Back, around the projector and the seat, to the door.
        walk(&mut w, PI, 3.2);
        assert!(w.at[0].abs() < 0.9 && w.at[1] < 2.5, "{:?}", w.at);
        w.at = [0.0, -5.5];
        walk(&mut w, PI, 4.0);
        assert!(w.near() == Near::Door, "{:?}", w.at);
        // Down the steps into a pit, but never off the edge.
        w.at = [6.9, -5.4];
        walk(&mut w, 0.0, 1.5);
        assert!(w.height < -1.4, "{:?} {}", w.at, w.height);
        w.at = [0.0, 4.0];
        walk(&mut w, FRAC_PI_2, 3.0);
        assert!(w.at[0] < 1.7, "{:?}", w.at);
    }

    #[test]
    fn the_way_around_the_seat_is_open() {
        let mut w = Walker::new(Quat::IDENTITY);
        w.at = [0.9, 0.5];
        walk(&mut w, std::f32::consts::PI, 3.0);
        assert!(w.at[1] < -5.0, "{:?}", w.at);
    }
}
