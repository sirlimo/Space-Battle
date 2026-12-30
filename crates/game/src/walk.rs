//! Walking around aboard a frigate, and riding its lift.

use battle_core::math::{Quat, Vec3, vec3};
use battle_core::sim::Team;

use crate::decks::{Deck, Kind, MAIN, deck};
#[cfg(test)]
use crate::decks::Room;
use crate::mesh::bridge;
use crate::mesh::frigates::floor;
use crate::pilot::Keys;

/// Metres per second, and at a run.
const PACE: f32 = 3.0;
const RUN: f32 = 6.4;
/// Height of the eyes of someone who stands.
const TALL: f32 = 1.68;
const LOOK_PER_PIXEL: f32 = 0.0016;
/// Speed of the lift.
const LIFT: f32 = 9.0;

pub const STOPS: [&str; 4] = ["Pont principal", "Radar", "Communications", "Passerelle"];

/// Where the player is, in the ship's axes.
pub struct Walker {
    deck: &'static Deck,
    /// To the right and forwards.
    at: [f32; 2],
    /// Height of the floor under them, and the same smoothed.
    ground: f32,
    height: f32,
    /// To the right, and down.
    turn: [f32; 2],
    stride: f32,
    /// Height of the lift, and the floor it goes to.
    lift: f32,
    stop: usize,
}

/// What they can do from where they stand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Near {
    Seat,
    /// A fighter ready to leave, in the hangar on the right or not.
    Fighter(bool),
    /// The way to this gun.
    Gun(usize),
    /// In the lift, which is at this floor or on its way there.
    Lift(usize),
    Nothing,
}

/// What the scene needs to draw where the player is.
#[derive(Clone, Copy)]
pub struct Inside {
    pub eye: Vec3,
    pub lift: f32,
    /// The lift has stopped at a floor.
    pub still: bool,
}

impl Inside {
    /// In the rooms of the hull or of the tower, from where the bridge is not seen.
    pub fn below(&self, team: Team) -> bool {
        self.eye.y < floor(team).y - 2.5
    }
}

impl Walker {
    fn start(team: Team, at: [f32; 2], ground: f32, turn: [f32; 2], stop: usize) -> Walker {
        let deck = deck(team);
        Walker { deck, at, ground, height: ground, turn, stride: 0.0, lift: deck.stops[stop], stop }
    }

    /// Someone who gets up from the admiral's seat, looking there.
    pub fn new(team: Team, look: Quat) -> Walker {
        let ahead = look.rotate(Vec3::FORWARD);
        let ([x, z], up) = (bridge::RISE, floor(team));
        let ground = up.y + bridge::floor_at(x, z).unwrap_or(0.0);
        Walker::start(team, [x, z + up.z], ground, [ahead.x.atan2(ahead.z), -ahead.y.clamp(-0.98, 0.98).asin()], 3)
    }

    /// Someone who gets out of their fighter in a hangar.
    pub fn landed(team: Team, right: bool) -> Walker {
        // Looks towards the ship.
        let turn = if right { -std::f32::consts::FRAC_PI_2 } else { std::f32::consts::FRAC_PI_2 };
        Walker::start(team, deck(team).landing(right), MAIN, [turn, 0.0], 0)
    }

    pub fn mouse(&mut self, right: f32, down: f32) {
        self.turn = [self.turn[0] + right * LOOK_PER_PIXEL, (self.turn[1] + down * LOOK_PER_PIXEL).clamp(-1.4, 1.4)];
    }

    /// In the ship's axes.
    pub fn look(&self) -> Quat {
        let axis = |v: Vec3, angle: f32| Quat::from_axis_angle(v, angle);
        axis(vec3(0.0, 1.0, 0.0), self.turn[0]) * axis(vec3(1.0, 0.0, 0.0), self.turn[1])
    }

    pub fn inside(&self) -> Inside {
        Inside { eye: vec3(self.at[0], self.height + TALL + self.stride.sin() * 0.022, self.at[1]), lift: self.lift, still: self.still() }
    }

    fn still(&self) -> bool {
        (self.deck.stops[self.stop] - self.lift).abs() < 0.02
    }

    /// The name of the room, if it has one.
    pub fn room(&self) -> &'static str {
        if self.ground > floor(self.deck.team).y - 2.5 && !self.deck.in_lift(self.at) { "PASSERELLE" } else { self.deck.room_at(self.at[0], self.at[1], self.ground).name() }
    }

    pub fn near(&self) -> Near {
        if self.deck.in_lift(self.at) {
            return Near::Lift(self.stop);
        }
        let far = |to: Vec3| if (to.y - self.ground).abs() < 1.5 { (self.at[0] - to.x).hypot(self.at[1] - to.z) } else { f32::MAX };
        let up = floor(self.deck.team);
        if far(up + vec3(bridge::SEAT[0], 0.5, bridge::SEAT[1])) < 1.7 {
            return Near::Seat;
        }
        let ladder = self.deck.ladders.iter().map(|l| (far(l.at), l.gun)).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, gun)) = ladder.filter(|l| l.0 < 1.4) {
            return Near::Gun(gun);
        }
        let docked = |p: &&crate::decks::Prop| p.kind == Kind::Fighter && far(p.at) < 9.0;
        self.deck.props.iter().find(docked).map_or(Near::Nothing, |p| Near::Fighter(p.at.x > 0.0))
    }

    /// Sends the lift to a floor, or to the next one up. False when not in it.
    pub fn ride(&mut self, stop: Option<usize>) -> bool {
        if !self.deck.in_lift(self.at) {
            return false;
        }
        self.stop = stop.unwrap_or((self.stop + 1) % self.deck.stops.len());
        true
    }

    pub fn step(&mut self, dt: f32, keys: &Keys) {
        let dt = dt.min(0.1);
        self.move_lift(dt);
        let push = |more: bool, less: bool| more as i32 as f32 - less as i32 as f32;
        let (ahead, right) = (push(keys.z, keys.s), push(keys.d, keys.q));
        let length = ahead.hypot(right);
        if length > 0.0 {
            let far = if keys.boost { RUN } else { PACE } * dt / length;
            let (sin, cos) = self.turn[0].sin_cos();
            let (x, z) = ((ahead * sin + right * cos) * far, (ahead * cos - right * sin) * far);
            // In small steps, so that nobody runs through a console; along the
            // obstacle when it cannot be straight.
            const PARTS: usize = 6;
            let up = floor(self.deck.team);
            for _ in 0..PARTS {
                let (x, z) = (x / PARTS as f32, z / PARTS as f32);
                let [ahead, across, along] = [[x, z], [x, 0.0], [0.0, z]].map(|d| [self.at[0] + d[0], self.at[1] + d[1]]);
                let on_bridge = self.ground > up.y - 2.5;
                let around = bridge::around_table([ahead[0], ahead[1] - up.z], crate::decks::WIDE);
                let around = if on_bridge { [around[0], around[1] + up.z] } else { ahead };
                let moved = [ahead, around, across, along].into_iter().filter(|p| *p != self.at).find_map(|p| {
                    // Its doors stay shut while the lift moves.
                    let shut = !self.still() && self.deck.in_lift(self.at) != self.deck.in_lift(p);
                    Some((p, self.deck.free(self.at, self.ground, p, self.lift).filter(|_| !shut)?))
                });
                match moved {
                    Some((p, ground)) => (self.at, self.ground) = (p, ground),
                    None => break,
                }
            }
            self.stride += far * length * 4.0;
        }
        if self.deck.in_lift(self.at) {
            (self.ground, self.height) = (self.lift, self.lift);
        }
        self.height += (self.ground - self.height) * (1.0 - (-16.0 * dt).exp());
    }

    fn move_lift(&mut self, dt: f32) {
        let ahead = self.at[1] - self.deck.shaft[1];
        if !self.deck.in_lift(self.at) && self.at[0].abs() < 2.5 && (0.0..5.0).contains(&ahead) {
            // It comes for whoever stands at its door.
            let here = self.deck.stops.iter().position(|s| (s - self.ground).abs() < 0.5);
            self.stop = here.unwrap_or(self.stop);
        }
        let gap = self.deck.stops[self.stop] - self.lift;
        // Slows down as it arrives.
        let speed = LIFT.min(1.0 + gap.abs() * 2.5);
        self.lift += gap.clamp(-speed * dt, speed * dt);
    }

    /// For tests and pictures.
    pub fn put(&mut self, at: [f32; 2], ground: f32) {
        (self.at, self.ground, self.height) = (at, ground, ground);
    }
    #[cfg(test)]
    fn is_in(&self, room: Room) -> bool {
        self.deck.room_at(self.at[0], self.at[1], self.ground) == room
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn walk(w: &mut Walker, turn: f32, seconds: f32) {
        w.turn = [turn, 0.0];
        for _ in 0..(seconds * 60.0) as usize {
            w.step(1.0 / 60.0, &Keys { z: true, ..Keys::default() });
        }
    }

    #[test]
    fn one_walks_everywhere_on_the_bridge() {
        for team in [Team::Blue, Team::Red] {
            let up = floor(team);
            let mut w = Walker::new(team, Quat::IDENTITY);
            assert_eq!(w.near(), Near::Seat);
            // To the windows, and not through them.
            walk(&mut w, 0.0, 8.0);
            assert!((9.0..10.4).contains(&(w.at[1] - up.z)) && w.near() == Near::Nothing, "{:?}", w.at);
            // Back, around the projector and the seat, into the lift.
            walk(&mut w, PI, 2.6);
            assert!(w.at[0].abs() < 0.9 && w.at[1] - up.z < 3.0, "{:?}", w.at);
            w.put([0.9, 0.5 + up.z], up.y);
            walk(&mut w, PI, 1.9);
            assert!(w.at[1] - up.z < -4.5, "{:?}", w.at);
            w.put([0.0, up.z - 5.5], up.y);
            walk(&mut w, PI, 3.0);
            assert_eq!(w.near(), Near::Lift(3), "{:?}", w.at);
            // Down the steps into a pit, but never off the edge.
            w.put([6.9, up.z - 5.4], up.y);
            walk(&mut w, 0.0, 1.5);
            assert!(w.height < up.y - 1.4, "{:?} {}", w.at, w.height);
            w.put([0.0, up.z + 4.0], up.y);
            walk(&mut w, FRAC_PI_2, 3.0);
            assert!(w.at[0] < 1.7, "{:?}", w.at);
        }
    }

    #[test]
    fn the_lift_goes_to_every_floor() {
        for team in [Team::Blue, Team::Red] {
            let mut w = Walker::new(team, Quat::IDENTITY);
            w.put([0.0, floor(team).z - 6.0], floor(team).y);
            for (stop, room) in [(0, Room::Corridor), (1, Room::Radar), (2, Room::Comms)] {
                walk(&mut w, PI, 3.0);
                assert!(w.ride(Some(stop)), "{:?}", w.at);
                // The doors are closed on the way.
                walk(&mut w, 0.0, 0.3);
                assert!(w.deck.in_lift(w.at));
                (0..60 * 12).for_each(|_| w.step(1.0 / 60.0, &Keys::default()));
                walk(&mut w, 0.0, 1.0);
                assert!(w.is_in(room) && (w.ground - w.deck.stops[stop]).abs() < 0.1, "{team:?} {stop}: {:?} {}", w.at, w.ground);
            }
        }
    }

    #[test]
    fn whoever_lands_can_leave_again() {
        for (team, right) in [(Team::Blue, true), (Team::Blue, false), (Team::Red, true), (Team::Red, false)] {
            let w = Walker::landed(team, right);
            assert!(w.is_in(Room::Hangar) && w.near() == Near::Fighter(right), "{:?}", w.near());
        }
    }
}
