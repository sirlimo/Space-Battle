//! Turns the battle into things to draw.

use battle_core::math::{Quat, Rng, Vec3, vec3};
use battle_core::sim::{Class, Team};

use crate::battle::{Battle, Shown, blend};
use crate::render::{Camera, Frame, Glow, ShipInstance};

const DUST: usize = 260;
const DUST_BOX: f32 = 260.0;

pub struct Scene {
    pub camera: Camera,
    pub cockpit: bool,
    dust: Vec<Vec3>,
    seconds: f32,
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
            dust: (0..DUST).map(|_| rng.in_box(DUST_BOX)).collect(),
            seconds: 0.0,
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
        self.follow(battle.me(), dt);
        let eye = self.camera.pos;
        let mut frame = Frame {
            hurt: (1.0 - battle.since_im_hit * 2.5).clamp(0.0, 1.0),
            seconds: self.seconds,
            ..Frame::default()
        };
        let mine = battle.my_id();
        for (id, s) in battle.living() {
            if self.cockpit && Some(id) == mine {
                continue;
            }
            let damage = 1.0 - s.state.hp[0] as f32 / 15.0;
            let engines = s.state.hp[1] as f32 / 15.0;
            let power = (s.vel.length() / s.state.class.specs().speed).min(1.0) * (0.25 + 0.75 * engines);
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

    fn follow(&mut self, me: Option<&Shown>, dt: f32) {
        let Some(me) = me else { return };
        if !me.state.alive() {
            // Stay and watch the explosion.
            return;
        }
        let (offset, k) = if self.cockpit { (vec3(0.0, 1.7, 2.0), 1.0) } else { (vec3(0.0, 6.5, -25.0), 1.0 - (-9.0 * dt).exp()) };
        // After a respawn, jump there at once.
        let far = (self.camera.pos - me.pos).length() > 200.0;
        self.camera.rot = if far { me.rot } else { blend(self.camera.rot, me.rot, k) };
        self.camera.pos = me.pos + self.camera.rot.rotate(offset);
        let speed = me.vel.length() / me.state.class.specs().speed;
        self.camera.fov = 1.05 + 0.12 * speed;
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
