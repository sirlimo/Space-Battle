//! Turns the mouse and keys into orders for the ship, in one of several styles.

use battle_core::math::{Quat, Vec3, vec3};
use battle_core::sim::{AIM_CONE, Class, agile_turn, Flight, Input};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// The mouse points somewhere; the ship turns there and banks by itself.
    Cursor,
    /// The mouse is a stick; the ship banks by itself.
    Assisted,
    /// The mouse is the stick of a plane.
    Plane,
    /// The mouse points somewhere, the keys push the ship in any direction.
    Weightless,
    /// The mouse points somewhere; the ship flies there, banks and slides.
    Mixed,
}

impl Style {
    pub const ALL: [Style; 5] = [Style::Cursor, Style::Assisted, Style::Plane, Style::Weightless, Style::Mixed];

    pub fn name(self) -> &'static str {
        match self {
            Style::Cursor => "Viseur libre",
            Style::Assisted => "Virage assisté",
            Style::Plane => "Avion",
            Style::Weightless => "Apesanteur",
            Style::Mixed => "Mixte",
        }
    }
    pub fn how(self) -> &'static str {
        match self {
            Style::Cursor => "Vise avec la souris : le vaisseau suit et s'incline tout seul.    Q / D : tonneaux",
            Style::Assisted => "La souris tient le manche.    Q / D : rouler    Clic droit : freiner et pivoter, puis relâche pour être propulsé",
            Style::Plane => "Penche avec Q / D ou la souris, puis tire la souris vers toi pour virer.",
            Style::Weightless => "Vise avec la souris.    Z Q S D : avancer, reculer, glisser    Espace / Ctrl : monter, descendre    A / E : rouler",
            Style::Mixed => "Vise avec la souris.    Q / D : glisser    A / E : rouler    Clic droit : freiner et pivoter, puis relâche pour être propulsé",
        }
    }
    /// The one key that changes the way of flying goes between the main one
    /// and its closest rival; the menu offers them all.
    pub fn other(self) -> Style {
        if self == Style::Assisted { Style::Mixed } else { Style::Assisted }
    }
    /// The mouse moves a point to fly to, rather than a stick.
    pub fn points(self) -> bool {
        matches!(self, Style::Cursor | Style::Weightless | Style::Mixed)
    }
    /// The right button brakes, then throws the ship forwards.
    pub fn brakes(self) -> bool {
        matches!(self, Style::Assisted | Style::Mixed)
    }
}

/// Keys held down, named after their place on a French keyboard.
#[derive(Clone, Copy, Default)]
pub struct Keys {
    pub z: bool,
    pub q: bool,
    pub s: bool,
    pub d: bool,
    pub a: bool,
    pub e: bool,
    pub nose_up: bool,
    pub nose_down: bool,
    pub rise: bool,
    pub sink: bool,
    pub boost: bool,
    pub fire: bool,
    /// Zoom and finer controls.
    pub precise: bool,
    pub brake: bool,
}

pub struct Pilot {
    pub style: Style,
    /// Sideways and forwards, each from -1 to 1.
    pub stick: [f32; 2],
    pub throttle: f32,
    /// Where the player looks, for all styles but the plane's.
    pub look: Quat,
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

impl Pilot {
    pub fn new(style: Style) -> Pilot {
        Pilot { style, stick: [0.0; 2], throttle: 0.8, look: Quat::IDENTITY, locked: false, started: false, last_target: None, drift: Vec3::ZERO }
    }

    /// After a change of style or ship, look straight ahead again.
    pub fn restart(&mut self) {
        self.stick = [0.0; 2];
        self.started = false;
    }

    /// `down` is positive when the nose must go down.
    pub fn mouse(&mut self, right: f32, down: f32, keys: &Keys) {
        if self.style.points() {
            let k = LOOK_PER_PIXEL * if keys.precise { 0.4 } else if keys.brake { 1.4 } else { 1.0 };
            self.look = (self.look * Quat::from_scaled_axis(vec3(down * k, right * k, 0.0))).normalized();
        } else {
            let s = &mut self.stick;
            *s = [s[0] + right * STICK_PER_PIXEL, s[1] + down * STICK_PER_PIXEL];
            let length = s[0].hypot(s[1]).max(1.0);
            *s = s.map(|v| v / length);
        }
    }

    /// `target` is the direction in which to shoot to hit the target, for a
    /// player who wants help with aiming.
    pub fn input(&mut self, dt: f32, ship: Quat, keys: &Keys, target: Option<Vec3>) -> Input {
        if !self.started {
            self.look = ship;
            self.started = true;
        }
        let follow = self.follow(dt, ship, target);
        let mut out = Input { fire: keys.fire, boost: keys.boost, ..Input::default() };
        if self.style != Style::Weightless {
            self.throttle = (self.throttle + between(keys.z, keys.s) * dt * 0.8).clamp(0.0, 1.0);
        }
        out.throttle = (self.throttle * 255.0) as u8;
        match self.style {
            Style::Cursor => {
                out.flight = Flight::Flat;
                if !keys.precise {
                    self.level(dt);
                }
                // Leans into the turn, the more so the farther it has to turn.
                let ahead = self.look.conjugate().rotate(ship.rotate(Vec3::FORWARD));
                self.turn_to_look(&mut out, ship, Class::Fighter.specs().turn_rate, 3.6, (-ahead.x * 2.2).clamp(-1.3, 1.3));
                if keys.q || keys.d {
                    out.roll = whole(between(keys.q, keys.d));
                }
            }
            Style::Assisted => {
                out.flight = Flight::Agile;
                self.look = (arc(self.look.rotate(Vec3::FORWARD), ship.rotate(Vec3::FORWARD)) * self.look).normalized();
                // Nothing brings the view back level: there is no up in space.
                let roll = between(keys.q, keys.d);
                self.look = (self.look * Quat::from_scaled_axis(vec3(0.0, 0.0, roll * 3.0 * dt))).normalized();
                let fine = if keys.precise { 0.6 } else { 1.0 };
                // As fine as before near the middle, but turns harder at the edge.
                let sharp = |v: f32| grade(v) * (0.64 + 0.36 * v * v);
                let x = sharp(self.stick[0]) * fine;
                let y = (sharp(self.stick[1]) + between(keys.nose_down, keys.nose_up)).clamp(-1.0, 1.0) * fine;
                self.ease_stick(dt, 1.2, 1.2);
                let turn = ship.conjugate().rotate(self.look.rotate(vec3(y, x, 0.0)));
                let rate = agile_turn(keys.brake);
                (out.pitch, out.yaw) = (whole(turn.x + follow.x / rate), whole(turn.y + follow.y / rate));
                out.roll = self.lean(ship, x * 1.2);
            }
            Style::Plane => {
                out.flight = Flight::Plane;
                let [x, y] = self.stick.map(grade);
                self.ease_stick(dt, 3.5, 0.7);
                let mut roll = between(keys.q, keys.d);
                let mut yaw = between(keys.e, keys.a);
                let mut pitch = y;
                if keys.precise {
                    // Small corrections are easier with the rudder.
                    yaw += x * 1.5;
                    pitch *= 0.45;
                } else {
                    roll -= x;
                }
                // How fast a plane answers, see `Body::fly_plane`.
                pitch += follow.x / if follow.x < 0.0 { 1.7 } else { 0.95 };
                yaw += follow.y / 0.45;
                out.pitch = whole(pitch + between(keys.nose_down, keys.nose_up));
                (out.yaw, out.roll) = (whole(yaw), whole(roll));
            }
            Style::Weightless => {
                out.flight = Flight::Weightless;
                let roll = between(keys.a, keys.e) * 2.0 * dt;
                self.look = (self.look * Quat::from_scaled_axis(vec3(0.0, 0.0, roll))).normalized();
                self.turn_to_look(&mut out, ship, Class::Fighter.specs().turn_rate, 3.6, 0.0);
                out.slide = [between(keys.d, keys.q), between(keys.rise, keys.sink), between(keys.z, keys.s)].map(whole);
            }
            Style::Mixed => {
                out.flight = Flight::Mixed;
                let roll = between(keys.a, keys.e) * 2.6 * dt;
                self.look = (self.look * Quat::from_scaled_axis(vec3(0.0, 0.0, roll))).normalized();
                let ahead = self.look.conjugate().rotate(ship.rotate(Vec3::FORWARD));
                let aside = between(keys.d, keys.q);
                let lean = (-ahead.x * 2.4 + aside * 0.35).clamp(-1.3, 1.3);
                self.turn_to_look(&mut out, ship, agile_turn(keys.brake), 4.6, lean);
                out.slide = [aside, between(keys.rise, keys.sink), 0.0].map(whole);
            }
        }
        out.brake = keys.brake && self.style.brakes();
        out.aim = self.aim(ship, keys.precise, target);
        out
    }

    /// Where the player wants to shoot.
    pub fn sight(&self, ship: Quat) -> Vec3 {
        if self.style.points() { self.look.rotate(Vec3::FORWARD) } else { ship.rotate(Vec3::FORWARD) }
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
        let share = ((0.32 - off) / 0.2).clamp(0.0, 1.0) * 0.85;
        ship.conjugate().rotate(self.drift * share)
    }

    /// The guns turn a little, towards the sight and then the target.
    fn aim(&mut self, ship: Quat, precise: bool, target: Option<Vec3>) -> [i8; 2] {
        let sight = self.sight(ship);
        let help: f32 = if self.style.points() { 0.035 } else { 0.06 } + if precise { 0.015 } else { 0.0 };
        let near = target.filter(|t| t.dot(sight) > help.cos() && t.dot(ship.rotate(Vec3::FORWARD)) > AIM_CONE.cos());
        self.locked = near.is_some();
        let local = ship.conjugate().rotate(near.unwrap_or(sight));
        if local.z < 0.1 {
            return [0, 0];
        }
        let (x, y) = (local.x / local.z / AIM_CONE, local.y / local.z / AIM_CONE);
        let length = x.hypot(y).max(1.0);
        [whole(x / length), whole(y / length)]
    }

    fn ease_stick(&mut self, dt: f32, sideways: f32, forwards: f32) {
        self.stick[0] *= (-sideways * dt).exp();
        self.stick[1] *= (-forwards * dt).exp();
    }

    /// Brings the view's horizon back slowly, except when looking up or down.
    fn level(&mut self, dt: f32) {
        let ahead = self.look.rotate(Vec3::FORWARD);
        let mut lean = -self.look.rotate(vec3(1.0, 0.0, 0.0)).y;
        if self.look.rotate(vec3(0.0, 1.0, 0.0)).y < 0.0 {
            lean = if lean < 0.0 { -1.0 } else { 1.0 };
        }
        let flat = ahead.x * ahead.x + ahead.z * ahead.z;
        self.look = (self.look * Quat::from_scaled_axis(vec3(0.0, 0.0, lean * flat * flat * 1.1 * dt))).normalized();
    }

    /// `rate` is the ship's fastest turn; `eager` is how fast it closes a gap.
    fn turn_to_look(&self, out: &mut Input, ship: Quat, rate: f32, eager: f32, lean: f32) {
        let l = ship.conjugate().rotate(self.look.rotate(Vec3::FORWARD));
        let off = l.x.hypot(l.y);
        // Straight behind, any way round is as good.
        let (x, y) = if off < 1e-5 { (if l.z < 0.0 { 1.0 } else { 0.0 }, 0.0) } else { (l.x / off, l.y / off) };
        let push = (off.atan2(l.z) * eager / rate).min(1.0);
        (out.pitch, out.yaw) = (whole(-y * push), whole(x * push));
        out.roll = self.lean(ship, lean);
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
    use battle_core::ai::lead;
    use battle_core::math::Rng;
    use battle_core::sim::{Body, DT, SHOT_SPEED};
    use std::collections::VecDeque;

    #[test]
    fn the_ship_goes_where_the_player_points_and_banks() {
        for style in [Style::Cursor, Style::Weightless, Style::Mixed] {
            let mut p = Pilot::new(style);
            let mut b = Body::default();
            p.input(DT, b.rot, &Keys::default(), None);
            p.mouse(600.0, -200.0, &Keys::default());
            let mut most_lean = 0.0f32;
            for _ in 0..180 {
                let i = p.input(DT, b.rot, &Keys::default(), None);
                b.fly(Class::Fighter, 1.0, &i);
                most_lean = most_lean.max(-b.rot.rotate(vec3(1.0, 0.0, 0.0)).y);
            }
            assert!(b.forward().dot(p.sight(b.rot)) > 0.9999, "{style:?}");
            assert!(b.forward().x > 0.7 && b.forward().y > 0.2);
            assert_eq!(most_lean > 0.4, style != Style::Weightless, "{most_lean}");
        }
    }

    #[test]
    fn weightless_ships_slide_while_they_look_elsewhere() {
        let mut p = Pilot::new(Style::Weightless);
        let mut b = Body::default();
        for _ in 0..120 {
            let i = p.input(DT, b.rot, &Keys { d: true, ..Keys::default() }, None);
            b.fly(Class::Fighter, 1.0, &i);
        }
        assert!(b.vel.x > 90.0 && b.vel.z.abs() < 1.0 && b.forward().z > 0.999);
        // With the key released, it keeps going for a long time.
        let before = b.vel.x;
        for _ in 0..120 {
            let i = p.input(DT, b.rot, &Keys::default(), None);
            b.fly(Class::Fighter, 1.0, &i);
        }
        assert!(b.vel.x > before * 0.8);
    }

    #[test]
    fn braking_turns_on_the_spot_then_throws_the_ship_forwards() {
        for style in [Style::Assisted, Style::Mixed] {
            let mut p = Pilot::new(style);
            let mut b = Body { vel: vec3(0.0, 0.0, 140.0), ..Body::default() };
            let fly = |b: &mut Body, p: &mut Pilot, keys: Keys, right: f32, ticks: u32| {
                for _ in 0..ticks {
                    p.mouse(right, 0.0, &keys);
                    let i = p.input(DT, b.rot, &keys, None);
                    b.fly(Class::Fighter, 1.0, &i);
                }
            };
            fly(&mut b, &mut p, Keys { brake: true, ..Keys::default() }, 22.0, 45);
            assert!(b.vel.length() < 30.0, "{style:?} {}", b.vel.length());
            assert!(b.forward().z < 0.2, "{style:?} {:?}", b.forward());
            p.stick = [0.0; 2];
            fly(&mut b, &mut p, Keys::default(), 0.0, 30);
            assert!(b.vel.length() > 270.0 && b.vel.normalized_or(Vec3::FORWARD).dot(b.forward()) > 0.95, "{style:?}");
        }
    }

    #[test]
    fn nothing_brings_the_horizon_back_in_free_styles() {
        for style in [Style::Assisted, Style::Weightless, Style::Mixed] {
            let mut p = Pilot::new(style);
            let mut b = Body { rot: Quat::from_axis_angle(vec3(0.0, 0.0, 1.0), 1.2), ..Body::default() };
            let up = b.rot.rotate(vec3(0.0, 1.0, 0.0));
            for _ in 0..600 {
                let i = p.input(DT, b.rot, &Keys::default(), None);
                b.fly(Class::Fighter, 1.0, &i);
            }
            assert!(b.rot.rotate(vec3(0.0, 1.0, 0.0)).dot(up) > 0.999, "{style:?}");
        }
    }

    /// Share of the time a simulated player would hit a weaving fighter. The
    /// player sees the error 0.2 s late and corrects it with an unsteady hand.
    fn accuracy(style: Style, help: bool, precise: bool) -> f32 {
        let (mut hits, mut count) = (0, 0);
        for seed in 0..12 {
            let mut rng = Rng::new(seed);
            let mut p = Pilot::new(style);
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
                prey.fly(Class::Fighter, 1.0, &Input { roll, pitch, throttle: 180, ..Input::default() });
                let dir = lead(me.pos, prey.pos, prey.vel, SHOT_SPEED);
                let dist = (prey.pos - me.pos).length();
                // Offset from the sight to the target, on the player's screen.
                let (l, s) = (p.look.conjugate().rotate(dir), p.look.conjugate().rotate(p.sight(me.rot)));
                seen.push_back(if l.z > 0.1 { [l.x / l.z - s.x, s.y - l.y / l.z] } else { [l.x.signum() * 1.5, 0.0] });
                let e = if seen.len() > 12 { seen.pop_front().unwrap() } else { [0.0; 2] };
                for (h, e) in habit.iter_mut().zip(e) {
                    *h = (*h + e.clamp(-0.2, 0.2) * 4.0 * DT) * 0.998;
                }
                let trust = if style.points() { 0.7 } else { 0.12 };
                let e = [e[0] + habit[0] * trust, e[1] + habit[1] * trust];
                let shaky = |v: f32, rng: &mut Rng| v * rng.range(0.6, 1.4);
                let keys = Keys { precise, z: dist > 380.0, s: dist < 250.0, ..Keys::default() };
                if style.points() {
                    let k = 3.5 * DT / LOOK_PER_PIXEL / if precise { 0.4 } else { 1.0 };
                    p.mouse(shaky(e[0] * k, &mut rng), shaky(e[1] * k, &mut rng), &keys);
                } else {
                    // Gently: the ship answers late, so a firm hand overshoots.
                    let wanted = e.map(|v| v.signum() * (v.abs() * 1.6).powf(0.72));
                    for (i, w) in wanted.into_iter().enumerate() {
                        let push = (w.clamp(-1.0, 1.0) - p.stick[i]) * 10.0 * DT / STICK_PER_PIXEL;
                        let push = shaky(push, &mut rng);
                        p.mouse(if i == 0 { push } else { 0.0 }, if i == 1 { push } else { 0.0 }, &keys);
                    }
                }
                let mut input = p.input(DT, me.rot, &keys, help.then_some(dir));
                input.fire = true;
                me.fly(Class::Fighter, 1.0, &input);
                if n > 180 {
                    count += 1;
                    hits += (me.shot_direction(&input).dot(dir).clamp(-1.0, 1.0).acos() < 8.0 / dist) as u32;
                }
            }
        }
        hits as f32 / count as f32
    }

    /// The plane is left out: this player is too simple to fly one.
    #[test]
    fn aiming_help_makes_shots_land() {
        let score = |style, precise| {
            let (alone, helped) = (accuracy(style, false, precise), accuracy(style, true, precise));
            println!("{:15} zoom {precise:5} {:3.0} % alone, {:3.0} % helped", style.name(), alone * 100.0, helped * 100.0);
            assert!(helped > alone, "{style:?}");
            helped
        };
        for style in [Style::Cursor, Style::Assisted, Style::Weightless, Style::Mixed] {
            assert!(score(style, false) > 0.5, "{style:?}");
        }
        score(Style::Cursor, true);
        score(Style::Assisted, true);
    }

    #[test]
    fn shots_only_bend_to_a_target_near_the_nose() {
        let b = Body::default();
        for style in Style::ALL {
            let mut p = Pilot::new(style);
            for (aside, near) in [(0.03, true), (0.2, false)] {
                let dir = vec3(aside, 0.0, 1.0).normalized_or(Vec3::FORWARD);
                let i = p.input(DT, b.rot, &Keys::default(), Some(dir));
                assert_eq!(p.locked, near);
                assert_eq!(b.shot_direction(&i).dot(dir) > 0.99999, near);
            }
        }
    }
}
