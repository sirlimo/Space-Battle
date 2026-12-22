//! Turns the battle into things to draw.

use battle_core::math::{Quat, Rng, Vec3, vec3};
use battle_core::sim::{BOOST, Class, Team};

use crate::battle::{Battle, Shown};
use crate::pilot::Style;
use crate::render::{Camera, Frame, Glow, ShipInstance};

const DUST: usize = 260;
const DUST_BOX: f32 = 260.0;

pub struct Scene {
    pub camera: Camera,
    pub cockpit: bool,
    pub style: Style,
    /// Where the player looks, when it is not simply ahead of the ship.
    pub look: Quat,
    pub zoomed: bool,
    zoom: f32,
    /// How strongly the view trembles.
    shake: f32,
    dust: Vec<Vec3>,
    seconds: f32,
    /// The view before it trembles.
    steady: Quat,
}

pub fn team_light(team: Team) -> [f32; 3] {
    match team {
        Team::Blue => [0.18, 0.55, 1.0],
        Team::Red => [1.0, 0.22, 0.10],
    }
}

fn arr(v: Vec3, w: f32) -> [f32; 4] {
    [v.x, v.y, v.z, w]
}

impl Scene {
    pub fn new() -> Scene {
        let mut rng = Rng::new(3);
        Scene {
            camera: Camera { pos: vec3(-300.0, 150.0, -2600.0), rot: Quat::IDENTITY, fov: 1.1 },
            cockpit: false,
            style: Style::Cursor,
            look: Quat::IDENTITY,
            zoomed: false,
            zoom: 1.0,
            shake: 0.0,
            dust: (0..DUST).map(|_| rng.in_box(DUST_BOX)).collect(),
            seconds: 0.0,
            steady: Quat::IDENTITY,
        }
    }

    /// With no battle, looks slowly around: the background of the menu.
    pub fn drift(&mut self, dt: f32) -> Frame {
        self.seconds += dt;
        let turn = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), self.seconds * 0.02 - 0.5);
        self.camera = Camera { pos: Vec3::ZERO, rot: turn, fov: 1.1 };
        let mut frame = Frame { seconds: self.seconds, ..Frame::default() };
        let inv = |p: Vec3| turn.rotate(p);
        let mut show = |p: Vec3, class, team| {
            let rot = turn * Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), 2.3);
            add_ship(&mut frame, inv(p), rot, class, team, 1.0, 0.0, 0.0);
        };
        show(vec3(150.0, -30.0, 420.0), Class::Frigate, Team::Blue);
        for i in 0..5 {
            let k = i as f32 - 2.0;
            show(vec3(20.0 + k * 22.0, 8.0 - k.abs() * 5.0, 90.0 + k.abs() * 14.0), Class::Fighter, Team::Blue);
        }
        frame
    }

    pub fn build(&mut self, battle: &Battle, dt: f32) -> Frame {
        self.seconds += dt;
        self.follow(battle, dt);
        let eye = self.camera.pos;
        let mut frame = Frame {
            hurt: (1.0 - battle.since_im_hit * 2.5).clamp(0.0, 1.0),
            seconds: self.seconds,
            ..Frame::default()
        };
        let mine = battle.my_id();
        for (id, s) in battle.living() {
            let own = Some(id) == mine;
            add_trail(&mut frame, s, eye);
            if self.cockpit && own {
                let light = team_light(s.state.team).map(|c| c * 0.8);
                frame.cockpits.push(ShipInstance {
                    place: [0.0, 0.0, 0.0, 1.0],
                    rot: [s.rot.x, s.rot.y, s.rot.z, s.rot.w],
                    tint: [light[0], light[1], light[2], 0.08],
                    state: [0.0; 4],
                });
                continue;
            }
            let damage = 1.0 - s.state.hp[0] as f32 / 15.0;
            let engines = s.state.hp[1] as f32 / 15.0;
            let power = (s.vel.length() / s.state.class.specs().speed).min(BOOST) * (0.25 + 0.75 * engines);
            let hit = (1.0 - s.since_hit * 6.0).max(0.0);
            add_ship(&mut frame, s.pos - eye, s.rot, s.state.class, s.state.team, power, damage, hit);
        }
        for t in &battle.tracers {
            let dir = t.vel.normalized_or(Vec3::FORWARD);
            let (length, width) = if t.big { (55.0, 1.5) } else { (18.0, 0.35) };
            let c = team_light(t.team).map(|c| (c + 0.08) * 6.0);
            let p = t.pos - eye;
            frame.glows.push(Glow { from: arr(p - dir * length, width), to: arr(p, 0.0), color: [c[0], c[1], c[2], 0.0] });
        }
        for b in battle.blasts.iter().filter(|b| b.age > 0.0) {
            let t = b.age / b.life;
            let p = b.pos - eye;
            let heat = (1.0 - t).powi(2);
            let size = b.size * (0.35 + 0.9 * t.sqrt());
            let fire = [6.0 * heat + 0.3 * (1.0 - t), 2.6 * heat, 0.8 * heat * heat, p.x + b.size];
            frame.glows.push(Glow { from: arr(p, size), to: arr(p, 1.0), color: fire });
            if t < 0.35 {
                let flash = (1.0 - t / 0.35).powi(2) * 5.0;
                frame.glows.push(Glow { from: arr(p, b.size * 1.6), to: arr(p, 0.0), color: [flash, flash * 0.7, flash * 0.4, 0.0] });
            }
        }
        let velocity = battle.me().filter(|m| m.state.alive()).map_or(Vec3::ZERO, |m| m.vel);
        self.add_dust(&mut frame, velocity);
        frame
    }

    fn follow(&mut self, battle: &Battle, dt: f32) {
        let Some(me) = battle.me() else { return };
        if !me.state.alive() {
            // Stay and watch the explosion.
            return;
        }
        let speed = me.vel.length() / me.state.class.specs().speed;
        // Like a plane, the ship tilts before the view follows it.
        let ease = if self.style == Style::Plane { 6.0 } else { 14.0 };
        let ease_roll = if self.style == Style::Plane { 2.6 } else { 14.0 };
        let (offset, k, k_roll) = if self.cockpit {
            (vec3(0.0, 1.7, 2.0), 1.0, 1.0)
        } else {
            (vec3(0.0, 6.0, -18.0 - 6.0 * speed), 1.0 - (-ease * dt).exp(), 1.0 - (-ease_roll * dt).exp())
        };
        // After a respawn, jump there at once.
        let far = (self.camera.pos - me.pos).length() > 200.0;
        // In the cockpit of a ship flown with a stick, the head stays still.
        let ahead = self.style == Style::Plane || self.cockpit && !self.style.points();
        let view = if ahead { me.rot } else { self.look };
        let steady = if far || self.style.points() {
            view
        } else {
            let mut gap = self.steady.conjugate() * view;
            if gap.w < 0.0 {
                gap = Quat { x: -gap.x, y: -gap.y, z: -gap.z, w: -gap.w };
            }
            (self.steady * Quat::from_scaled_axis(vec3(gap.x * k, gap.y * k, gap.z * k_roll) * 2.0)).normalized()
        };
        self.steady = steady;
        self.zoom += (if self.zoomed { 0.55 } else { 1.0 } - self.zoom) * (1.0 - (-12.0 * dt).exp());
        // The eye stays in the seat while the head turns.
        let from = if self.cockpit { me.rot } else { steady };
        self.camera.pos = me.pos + from.rotate(offset);
        let hit = (1.0 - battle.since_im_hit * 3.0).max(0.0);
        let wanted = (speed - 1.05).max(0.0) * 0.9 + if self.style == Style::Plane { me.strain() * 0.35 } else { 0.0 } + hit * 2.5;
        self.shake += (wanted - self.shake) * (1.0 - (-10.0 * dt).exp());
        let wave = |a: f32, b: f32| ((self.seconds * a).sin() + (self.seconds * b).sin()) * 0.0016 * self.shake;
        self.camera.rot = steady * Quat::from_scaled_axis(vec3(wave(61.0, 97.0), wave(53.0, 83.0), wave(41.0, 71.0)));
        self.camera.fov = (1.05 + 0.12 * speed) * self.zoom;
    }

    /// Specks around the camera that show how fast it moves.
    fn add_dust(&mut self, frame: &mut Frame, velocity: Vec3) {
        let eye = self.camera.pos;
        let wrap = |v: f32| (v + DUST_BOX).rem_euclid(2.0 * DUST_BOX) - DUST_BOX;
        for d in &self.dust {
            let p = vec3(wrap(d.x - eye.x), wrap(d.y - eye.y), wrap(d.z - eye.z));
            let fade = (1.0 - p.length() / DUST_BOX).max(0.0) * 0.5;
            if fade > 0.0 && p.length() > 8.0 {
                let trail = velocity * 0.018;
                frame.glows.push(Glow { from: arr(p, 0.07), to: arr(p + trail, 0.0), color: [fade * 0.8, fade * 0.9, fade, 0.0] });
            }
        }
    }
}

/// Thin streaks behind the wing tips of a ship that turns hard.
fn add_trail(frame: &mut Frame, s: &Shown, eye: Vec3) {
    let now = (s.wing_tips(), s.strain());
    let points = s.trail.iter().chain(std::iter::once(&now));
    let count = s.trail.len() as f32;
    for (i, (a, b)) in points.clone().zip(points.skip(1)).enumerate() {
        // Fades next to the camera, where it would cross the whole screen.
        let clear = (((b.0[0] - eye).length() - 16.0) / 30.0).clamp(0.0, 1.0);
        let light = (i as f32 + 1.0) / count * a.1.min(b.1) * 0.5 * clear;
        if light > 0.01 {
            for side in 0..2 {
                let color = [light * 0.75, light * 0.88, light, 0.0];
                frame.glows.push(Glow { from: arr(a.0[side] - eye, 0.16), to: arr(b.0[side] - eye, 0.0), color });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_ship(frame: &mut Frame, at: Vec3, rot: Quat, class: Class, team: Team, power: f32, damage: f32, hit: f32) {
    let light = team_light(team);
    let ship = ShipInstance {
        place: arr(at, 1.0),
        rot: [rot.x, rot.y, rot.z, rot.w],
        tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, power],
        state: [damage, hit, 0.0, 0.0],
    };
    let engines: &[(Vec3, f32)] = match class {
        Class::Fighter => &[(vec3(1.9, 0.15, -6.0), 1.0), (vec3(-1.9, 0.15, -6.0), 1.0)],
        Class::Frigate => &[
            (vec3(10.0, 5.0, -149.0), 9.0),
            (vec3(-10.0, 5.0, -149.0), 9.0),
            (vec3(10.0, -7.0, -149.0), 9.0),
            (vec3(-10.0, -7.0, -149.0), 9.0),
            (vec3(36.0, -2.0, -122.0), 8.0),
            (vec3(-36.0, -2.0, -122.0), 8.0),
        ],
    };
    match class {
        Class::Fighter => frame.fighters.push(ship),
        Class::Frigate => frame.frigates.push(ship),
    }
    let back = rot.rotate(vec3(0.0, 0.0, -1.0));
    for &(p, size) in engines {
        let from = at + rot.rotate(p);
        let c = light.map(|c| (c + 0.1) * (0.2 + 2.2 * power));
        frame.glows.push(Glow {
            from: arr(from, size * 0.9),
            to: arr(from + back * (size * (0.5 + 5.0 * power)), 0.0),
            color: [c[0], c[1], c[2], 0.0],
        });
    }
}
