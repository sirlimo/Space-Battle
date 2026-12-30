//! Turns the mouse and keys into orders for the ship.
//!
//! In a fighter, the mouse is a stick and the ship banks by itself. At the helm
//! of a frigate, the mouse aims the heavy guns and the keys steer.

use battle_core::math::{Quat, Vec3, vec3};
use battle_core::sim::{AIM_CONE, Flight, Input, agile_turn};

/// Keys held down, named after their place on a French keyboard.
#[derive(Clone, Copy, Default)]
pub struct Keys {
    pub z: bool,
    pub q: bool,
    pub s: bool,
    pub d: bool,
    pub nose_up: bool,
    pub nose_down: bool,
    pub boost: bool,
    pub fire: bool,
    /// Zoom and finer controls.
    pub precise: bool,
    pub brake: bool,
}

pub struct Pilot {
    /// At the helm of a frigate.
    pub helm: bool,
    /// Sideways and forwards, each from -1 to 1.
    pub stick: [f32; 2],
    pub throttle: f32,
    /// Where the player looks.
    pub look: Quat,
    /// At the helm, the same as two angles: to the right, and down.
    turn: [f32; 2],
    /// The shots are being bent towards the target.
    pub locked: bool,
    started: bool,
    /// Direction of the target at the last frame, and how fast it turns
    /// around the player, in radians per second.
    last_target: Option<Vec3>,
    drift: Vec3,
}

/// Mouse movement, in radians or share of the stick's travel per pixel.
const LOOK_PER_PIXEL: f32 = 0.0016;
const STICK_PER_PIXEL: f32 = 0.0022;

/// How much the game helps with aiming. Shots bend to a target this close to
/// the sight, in radians, a little more when zoomed in.
const BEND: f32 = 0.05;
const BEND_ZOOMED: f32 = 0.065;
/// The ship turns along with a target closer to the nose than `FOLLOW_FROM`,
/// for up to this share of the target's movement.
const FOLLOW: f32 = 0.75;
const FOLLOW_FROM: f32 = 0.28;

impl Pilot {
    pub fn new() -> Pilot {
        Pilot {
            helm: false,
            stick: [0.0; 2],
            throttle: 0.8,
            look: Quat::IDENTITY,
            turn: [0.0; 2],
            locked: false,
            started: false,
            last_target: None,
            drift: Vec3::ZERO,
        }
    }

    /// The next target is another one, however near the last.
    pub fn forget_target(&mut self) {
        self.last_target = None;
    }

    /// Back at the helm: looks where the ship goes, at the same speed.
    pub fn sit(&mut self) {
        self.started = false;
    }

    /// Working a gun: turns to look that way.
    pub fn look_at(&mut self, dir: Vec3) {
        self.turn = [dir.x.atan2(dir.z), -dir.y.clamp(-0.98, 0.98).asin()];
        self.look_around();
        // The ship's own direction comes back when they sit down at the helm.
        self.started = true;
    }
    pub fn look_around(&mut self) {
        let axis = |v: Vec3, angle: f32| Quat::from_axis_angle(v, angle);
        self.look = axis(vec3(0.0, 1.0, 0.0), self.turn[0]) * axis(vec3(1.0, 0.0, 0.0), self.turn[1]);
    }

    /// In a new ship, look straight ahead again.
    pub fn restart(&mut self, helm: bool) {
        self.stick = [0.0; 2];
        self.started = false;
        self.locked = false;
        self.throttle = if helm { 0.6 } else { 0.8 };
        self.helm = helm;
    }

    fn start(&mut self, ship: Quat) {
        if !self.started {
            let ahead = ship.rotate(Vec3::FORWARD);
            self.look = ship;
            self.turn = [ahead.x.atan2(ahead.z), -ahead.y.clamp(-1.0, 1.0).asin()];
            self.started = true;
        }
    }

    /// `down` is positive when the nose must go down.
    pub fn mouse(&mut self, right: f32, down: f32, keys: &Keys) {
        if self.helm {
            let k = LOOK_PER_PIXEL * if keys.precise { 0.25 } else { 1.0 };
            self.turn = [self.turn[0] + right * k, (self.turn[1] + down * k).clamp(-1.4, 1.4)];
            return;
        }
        let s = &mut self.stick;
        *s = [s[0] + right * STICK_PER_PIXEL, s[1] + down * STICK_PER_PIXEL];
        let length = s[0].hypot(s[1]).max(1.0);
        *s = s.map(|v| v / length);
    }

    fn accelerate(&mut self, dt: f32, keys: &Keys) -> u8 {
        self.throttle = (self.throttle + between(keys.z, keys.s) * dt * 0.8).clamp(0.0, 1.0);
        (self.throttle * 255.0) as u8
    }

    /// At the helm. The ship keeps itself level and never climbs or dives
    /// steeply: the crew would not thank anyone for a loop.
    pub fn steer(&mut self, dt: f32, ship: Quat, keys: &Keys) -> Input {
        self.start(ship);
        self.look_around();
        const STEEPEST: f32 = 0.6;
        let climb = ship.rotate(Vec3::FORWARD).y;
        let up = between(keys.nose_up, keys.nose_down);
        // Left alone, it comes back to the horizontal.
        let up = if up == 0.0 { -climb * 2.5 } else if climb * up > STEEPEST { 0.0 } else { up };
        let level = -ship.rotate(vec3(1.0, 0.0, 0.0)).y;
        Input {
            pitch: whole(-up),
            yaw: whole(between(keys.d, keys.q)),
            roll: whole(level * 3.0),
            throttle: self.accelerate(dt, keys),
            boost: keys.boost,
            helm: true,
            ..Input::default()
        }
    }

    /// In a fighter. `target` is the direction in which to shoot to hit the
    /// target, for a player who wants help with aiming.
    pub fn fly(&mut self, dt: f32, ship: Quat, keys: &Keys, target: Option<Vec3>) -> Input {
        self.start(ship);
        let follow = self.follow(dt, ship, target);
        self.look = (arc(self.look.rotate(Vec3::FORWARD), ship.rotate(Vec3::FORWARD)) * self.look).normalized();
        // Nothing brings the view back level: there is no up in space.
        let roll = between(keys.q, keys.d);
        self.look = (self.look * Quat::from_scaled_axis(vec3(0.0, 0.0, roll * 3.0 * dt))).normalized();
        let fine = if keys.precise { 0.6 } else { 1.0 };
        // Fine near the middle, but turns harder at the edge.
        let sharp = |v: f32| grade(v) * (0.64 + 0.36 * v * v);
        let x = sharp(self.stick[0]) * fine;
        let y = (sharp(self.stick[1]) + between(keys.nose_down, keys.nose_up)).clamp(-1.0, 1.0) * fine;
        self.stick = self.stick.map(|v| v * (-1.2 * dt).exp());
        let turn = ship.conjugate().rotate(self.look.rotate(vec3(y, x, 0.0)));
        let rate = agile_turn(keys.brake);
        Input {
            pitch: whole(turn.x + follow.x / rate),
            yaw: whole(turn.y + follow.y / rate),
            roll: self.lean(ship, x * 1.2),
            throttle: self.accelerate(dt, keys),
            fire: keys.fire,
            boost: keys.boost,
            brake: keys.brake,
            flight: Flight::Agile,
            aim: self.aim(ship, keys.precise, target),
            ..Input::default()
        }
    }

    /// Where the player wants to shoot.
    pub fn sight(&self, ship: Quat) -> Vec3 {
        if self.helm { self.look } else { ship }.rotate(Vec3::FORWARD)
    }

    /// With a stick, holding a moving target takes constant corrections. Once
    /// it is close to the sight, the ship turns along with it, and the player
    /// only has to correct the rest. Returns this turn, around the ship's axes.
    fn follow(&mut self, dt: f32, ship: Quat, target: Option<Vec3>) -> Vec3 {
        let last = std::mem::replace(&mut self.last_target, target);
        let (Some(new), Some(old)) = (target, last) else {
            self.drift = Vec3::ZERO;
            return Vec3::ZERO;
        };
        // A jump means another target.
        if old.dot(new) < 0.995 || dt <= 0.0 {
            self.drift = Vec3::ZERO;
            return Vec3::ZERO;
        }
        self.drift += (old.cross(new) * (1.0 / dt) - self.drift) * (1.0 - (-12.0 * dt).exp());
        let off = new.dot(ship.rotate(Vec3::FORWARD)).clamp(-1.0, 1.0).acos();
        let share = ((FOLLOW_FROM - off) / 0.2).clamp(0.0, 1.0) * FOLLOW;
        ship.conjugate().rotate(self.drift * share)
    }

    /// The guns turn a little, towards the target.
    fn aim(&mut self, ship: Quat, precise: bool, target: Option<Vec3>) -> [i8; 2] {
        let help = if precise { BEND_ZOOMED } else { BEND };
        let near = target.filter(|t| t.dot(ship.rotate(Vec3::FORWARD)) > help.cos());
        self.locked = near.is_some();
        near.map_or([0, 0], |t| {
            let local = ship.conjugate().rotate(t);
            [local.x, local.y].map(|v| whole(v / local.z / AIM_CONE))
        })
    }

    /// Roll that tilts the ship by this much from the player's view.
    fn lean(&self, ship: Quat, right: f32) -> i8 {
        let up = ship.conjugate().rotate(self.look.rotate(vec3(right, 1.0, 0.0)));
        whole(-up.x.atan2(up.y) * 1.1)
    }
}

fn between(more: bool, less: bool) -> f32 {
    more as i32 as f32 - less as i32 as f32
}

fn whole(v: f32) -> i8 {
    (v.clamp(-1.0, 1.0) * 127.0).round() as i8
}

/// Small movements around the centre are ignored, then finely graded.
fn grade(v: f32) -> f32 {
    let past = (v.abs() - 0.03).max(0.0) / 0.97;
    v.signum() * past.powf(1.4)
}

/// The shortest turn from one direction to another.
fn arc(from: Vec3, to: Vec3) -> Quat {
    let axis = from.cross(to);
    let w = 1.0 + from.dot(to);
    if w < 1e-4 { Quat::IDENTITY } else { Quat { x: axis.x, y: axis.y, z: axis.z, w }.normalized() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use battle_core::parts::ABLE;
    use battle_core::ai::lead;
    use battle_core::math::Rng;
    use battle_core::sim::{Body, Class, DT, SHOT_SPEED};
    use std::collections::VecDeque;

    #[test]
    fn at_the_helm_the_keys_steer_and_the_mouse_aims() {
        let mut p = Pilot::new();
        p.restart(true);
        let mut b = Body::default();
        let mut sail = |keys: Keys, seconds: u32| {
            let mut last = Input::default();
            for _ in 0..seconds * 60 {
                last = p.steer(DT, b.rot, &keys);
                b.fly(Class::Frigate, ABLE, &last);
            }
            p.mouse(0.0, 0.0, &keys);
            (b, last)
        };
        let (b, _) = sail(Keys { d: true, z: true, ..Keys::default() }, 6);
        assert!(b.forward().x > 0.5 && b.vel.length() > 40.0, "{:?}", b.forward());
        // It climbs, but not for ever, and stays level.
        let (b, _) = sail(Keys { nose_up: true, d: true, ..Keys::default() }, 40);
        assert!(b.forward().y > 0.4 && b.forward().y < 0.75, "{:?}", b.forward());
        let (b, _) = sail(Keys::default(), 25);
        assert!(b.rot.rotate(vec3(1.0, 0.0, 0.0)).y.abs() < 0.05);
        p.mouse(500.0, 0.0, &Keys::default());
        p.steer(DT, b.rot, &Keys::default());
        assert!(p.sight(b.rot).x > 0.6);
    }

    #[test]
    fn braking_turns_on_the_spot_then_throws_the_ship_forwards() {
        {
            let mut p = Pilot::new();
            let mut b = Body { vel: vec3(0.0, 0.0, 140.0), ..Body::default() };
            let fly = |b: &mut Body, p: &mut Pilot, keys: Keys, right: f32, ticks: u32| {
                for _ in 0..ticks {
                    p.mouse(right, 0.0, &keys);
                    let i = p.fly(DT, b.rot, &keys, None);
                    b.fly(Class::Fighter, ABLE, &i);
                }
            };
            fly(&mut b, &mut p, Keys { brake: true, ..Keys::default() }, 22.0, 45);
            assert!(b.vel.length() < 30.0, "{}", b.vel.length());
            assert!(b.forward().z < 0.2, "{:?}", b.forward());
            p.stick = [0.0; 2];
            fly(&mut b, &mut p, Keys::default(), 0.0, 30);
            assert!(b.vel.length() > 270.0 && b.vel.normalized_or(Vec3::FORWARD).dot(b.forward()) > 0.95);
        }
    }

    #[test]
    fn nothing_brings_the_horizon_back() {
        let mut p = Pilot::new();
        let mut b = Body { rot: Quat::from_axis_angle(vec3(0.0, 0.0, 1.0), 1.2), ..Body::default() };
        let up = b.rot.rotate(vec3(0.0, 1.0, 0.0));
        for _ in 0..600 {
            let i = p.fly(DT, b.rot, &Keys::default(), None);
            b.fly(Class::Fighter, ABLE, &i);
        }
        assert!(b.rot.rotate(vec3(0.0, 1.0, 0.0)).dot(up) > 0.999);
    }

    /// Share of the time a simulated player would hit a weaving fighter. The
    /// player sees the error 0.2 s late and corrects it with an unsteady hand.
    fn accuracy(help: bool, precise: bool) -> f32 {
        let (mut hits, mut count) = (0, 0);
        for seed in 0..12 {
            let mut rng = Rng::new(seed);
            let mut p = Pilot::new();
            let mut me = Body { vel: vec3(0.0, 0.0, 140.0), ..Body::default() };
            let mut prey = Body { pos: vec3(rng.range(-60.0, 60.0), rng.range(-60.0, 60.0), 350.0), vel: vec3(0.0, 0.0, 140.0), ..Body::default() };
            let mut seen: VecDeque<[f32; 2]> = VecDeque::new();
            let (mut roll, mut pitch) = (0, 0);
            // The player gets used to how fast the target crosses the screen.
            let mut habit = [0.0f32; 2];
            for n in 0..60 * 25 {
                if n % 90 == 0 {
                    (roll, pitch) = (rng.range(-50.0, 50.0) as i8, rng.range(-55.0, 10.0) as i8);
                }
                prey.fly(Class::Fighter, ABLE, &Input { roll, pitch, throttle: 180, ..Input::default() });
                let dir = lead(me.pos, prey.pos, prey.vel, SHOT_SPEED);
                let dist = (prey.pos - me.pos).length();
                // Offset from the sight to the target, on the player's screen.
                let (l, s) = (p.look.conjugate().rotate(dir), p.look.conjugate().rotate(p.sight(me.rot)));
                seen.push_back(if l.z > 0.1 { [l.x / l.z - s.x, s.y - l.y / l.z] } else { [l.x.signum() * 1.5, 0.0] });
                let e = if seen.len() > 12 { seen.pop_front().unwrap() } else { [0.0; 2] };
                for (h, e) in habit.iter_mut().zip(e) {
                    *h = (*h + e.clamp(-0.2, 0.2) * 4.0 * DT) * 0.998;
                }
                let e = [e[0] + habit[0] * 0.12, e[1] + habit[1] * 0.12];
                let shaky = |v: f32, rng: &mut Rng| v * rng.range(0.6, 1.4);
                let keys = Keys { precise, z: dist > 380.0, s: dist < 250.0, ..Keys::default() };
                // Gently: the ship answers late, so a firm hand overshoots.
                let wanted = e.map(|v| v.signum() * (v.abs() * 1.6).powf(0.72));
                for (i, w) in wanted.into_iter().enumerate() {
                    let push = (w.clamp(-1.0, 1.0) - p.stick[i]) * 10.0 * DT / STICK_PER_PIXEL;
                    let push = shaky(push, &mut rng);
                    p.mouse(if i == 0 { push } else { 0.0 }, if i == 1 { push } else { 0.0 }, &keys);
                }
                let mut input = p.fly(DT, me.rot, &keys, help.then_some(dir));
                input.fire = true;
                me.fly(Class::Fighter, ABLE, &input);
                if n > 180 {
                    count += 1;
                    hits += (me.shot_direction(&input).dot(dir).clamp(-1.0, 1.0).acos() < 8.0 / dist) as u32;
                }
            }
        }
        hits as f32 / count as f32
    }

    #[test]
    fn aiming_help_makes_shots_land() {
        for precise in [false, true] {
            let (alone, helped) = (accuracy(false, precise), accuracy(true, precise));
            println!("zoom {precise:5} {:3.0} % alone, {:3.0} % helped", alone * 100.0, helped * 100.0);
            // Some help, but the player still does most of the work.
            assert!(helped > alone + 0.05);
        }
    }

    #[test]
    fn shots_only_bend_to_a_target_near_the_nose() {
        let b = Body::default();
        {
            let mut p = Pilot::new();
            for (aside, near) in [(0.03, true), (0.2, false)] {
                let dir = vec3(aside, 0.0, 1.0).normalized_or(Vec3::FORWARD);
                let i = p.fly(DT, b.rot, &Keys::default(), Some(dir));
                assert_eq!(p.locked, near);
                assert_eq!(b.shot_direction(&i).dot(dir) > 0.99999, near);
            }
        }
    }
}
