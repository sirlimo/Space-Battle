//! Turns the battle into things to draw.

use battle_core::guns::{FLAK_MOUNTS, FLAK_PIVOT, Guns, HEAVY_MOUNTS, HEAVY_PIVOT, Mount, Turret};
use battle_core::math::{Quat, Rng, Vec3, vec3};
use battle_core::sim::{BOOST, Class, Team};

use crate::battle::{Battle, Gun, Shown};
use crate::mesh::concepts::{Concept, facing};
use crate::mesh::{Core, FIGHTER_CORE, FRIGATE_CORE, FRIGATE_RINGS};
use crate::render::{Camera, Frame, Glow, Hole, ShipInstance};

const DUST: usize = 260;
const DUST_BOX: f32 = 260.0;

pub struct Scene {
    pub camera: Camera,
    pub cockpit: bool,
    /// At the helm of a frigate.
    pub helm: bool,
    /// Where the player looks.
    pub look: Quat,
    pub zoomed: bool,
    zoom: f32,
    /// How strongly the view trembles.
    shake: f32,
    dust: Vec<Vec3>,
    seconds: f32,
    /// The view before it trembles.
    steady: Quat,
    /// Shown by `show_frigate` in place of the real frigate.
    pub sketch: Option<Concept>,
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
            helm: false,
            look: Quat::IDENTITY,
            zoomed: false,
            zoom: 1.0,
            shake: 0.0,
            dust: (0..DUST).map(|_| rng.in_box(DUST_BOX)).collect(),
            seconds: 0.0,
            steady: Quat::IDENTITY,
            sketch: None,
        }
    }

    /// Looks at a frigate alone, to judge its shape: how far around it and above
    /// it the camera is, in degrees, how far away, and how hard the black hole
    /// works.
    pub fn show_frigate(&mut self, view: [f32; 5], dt: f32) -> Frame {
        self.seconds += dt;
        let [around, above, far, work, _] = view;
        let from = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), around.to_radians()) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), above.to_radians());
        self.camera = Camera { pos: Vec3::ZERO, rot: from, fov: 0.7 };
        let at = from.rotate(Vec3::FORWARD) * far;
        let mut frame = Frame { seconds: self.seconds, ..Frame::default() };
        let rot = Quat::IDENTITY;
        if let Some(sketch) = &self.sketch {
            add_sketch(&mut frame, sketch, at, self.seconds * 0.3);
            return frame;
        }
        add_ship(&mut frame, at, rot, Class::Frigate, Team::Blue, 0.8, [0.0; 2], WHOLE);
        add_core(&mut frame, at, rot, Class::Frigate, Team::Blue, 0.8, work);
        add_rings(&mut frame, at, rot, Team::Blue, self.seconds * (0.3 + 2.0 * work), work, [0.0; 2], WHOLE);
        add_guns(&mut frame, &Guns::default(), at, rot, Team::Blue, 0.0, [0.0; 2], WHOLE);
        frame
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
            add_ship(&mut frame, inv(p), rot, class, team, 1.0, [0.0; 2], WHOLE);
            add_core(&mut frame, inv(p), rot, class, team, 1.0, 0.0);
            if class == Class::Frigate {
                add_rings(&mut frame, inv(p), rot, team, self.seconds * 0.3, 0.0, [0.0; 2], WHOLE);
                add_guns(&mut frame, &Guns::default(), inv(p), rot, team, 0.0, [0.0; 2], WHOLE);
            }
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
            rush: (battle.me().map_or(Vec3::FORWARD, |m| m.rot.rotate(Vec3::FORWARD)), battle.squeeze * 0.93),
            ..Frame::default()
        };
        let mine = battle.my_id();
        for (id, s) in battle.living() {
            let own = Some(id) == mine;
            add_trail(&mut frame, s, eye);
            if self.cockpit && own && !self.helm {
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
            let (pull, at) = self.pull(battle, s, eye);
            add_ship(&mut frame, at, s.rot, s.state.class, s.state.team, power, [damage, hit], pull);
            let rushing = ((s.vel.length() - 500.0) / 1500.0).clamp(0.0, 1.0);
            let squeeze = if own { battle.squeeze.max(battle.warp.clamp(0.0, 1.0) * 0.5) } else { rushing };
            if pull.size > 0.9 && (s.state.class == Class::Frigate || at.length() < 150.0 + 1500.0 * rushing) {
                let folding = s.state.fold.map_or(0.0, |f| battle.opened(&f));
                add_core(&mut frame, at, s.rot, s.state.class, s.state.team, power, squeeze.max(folding));
            }
            if s.state.class == Class::Frigate {
                add_rings(&mut frame, at, s.rot, s.state.team, s.spin, s.state.fold.map_or(0.0, |f| battle.opened(&f)), [damage, hit], pull);
            }
            if rushing > 0.0 {
                let light = team_light(s.state.team).map(|c| (c + 0.5) * 1.6 * rushing);
                frame.glows.push(Glow { from: arr(at - s.vel * 0.09, 1.3), to: arr(at, 0.0), color: [light[0], light[1], light[2], 0.0] });
            }
            if (s.pos - eye).length() < 6000.0 {
                frame.shields.extend(s.impacts.iter().map(|i| {
                    let light = team_light(s.state.team);
                    ShipInstance {
                        place: arr(s.pos - eye, 1.0),
                        rot: [s.rot.x, s.rot.y, s.rot.z, s.rot.w],
                        tint: [light[0], light[1], light[2], 1.0 - i.age / i.life],
                        state: arr(i.at, i.size),
                    }
                }));
            }
            if let Some(guns) = &s.guns {
                add_guns(&mut frame, guns, at, s.rot, s.state.team, battle.ticks(), [damage, hit], pull);
            }
        }
        // Folds: a hole that grows where a frigate is about to come out, and
        // another before its bow, which it goes into.
        for s in battle.ships.iter().flatten() {
            let Some(fold) = s.state.fold else { continue };
            let open = battle.opened(&fold);
            add_mouth(&mut frame, fold.place() - eye, s.state.team, open, 1.0);
            if s.state.alive() {
                add_mouth(&mut frame, s.pos + s.rot.rotate(MOUTH_AHEAD) - eye, s.state.team, open, 1.0);
            }
        }
        for m in &battle.mouths {
            let left = 1.0 - m.age / m.life;
            add_mouth(&mut frame, m.pos - eye, m.team, left, m.size);
            let flash = (1.0 - m.age / 0.35).max(0.0).powi(2) * if m.size < 0.5 { 0.4 } else { 2.0 };
            if flash > 0.0 {
                let c = team_light(m.team).map(|c| (c * 0.5 + 0.5) * flash);
                frame.glows.push(Glow { from: arr(m.pos - eye, 420.0 * m.size), to: arr(m.pos - eye, 0.0), color: [c[0], c[1], c[2], 0.0] });
            }
        }
        for t in &battle.tracers {
            let dir = t.vel.normalized_or(Vec3::FORWARD);
            let (length, width) = match t.kind {
                Gun::Fighter => (18.0, 0.35),
                Gun::Flak => (26.0, 0.7),
                Gun::Heavy => (110.0, 2.6),
            };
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

    /// How a frigate looks while it goes into a fold or comes out: drawn out
    /// along its length, small in the distance of the hole; and where.
    fn pull(&self, battle: &Battle, s: &Shown, eye: Vec3) -> (Pull, Vec3) {
        const SECONDS: f32 = 0.6;
        let at = s.pos - eye;
        if s.state.class != Class::Frigate {
            return (WHOLE, at);
        }
        let out = (s.emerged / SECONDS).min(1.0);
        let into = s.state.fold.filter(|_| s.state.alive()).map_or(0.0, |f| (1.0 - battle.fold_left(&f) / SECONDS).clamp(0.0, 1.0));
        let near = (1.0 - out).max(into);
        let near = near * near;
        // It must not stick out on the far side of the hole.
        (Pull { size: (1.0 - near).max(0.02), stretch: near * 1.5 }, at + s.rot.rotate(MOUTH_AHEAD) * into * into)
    }

    fn follow(&mut self, battle: &Battle, dt: f32) {
        let Some(me) = battle.me() else { return };
        if !me.state.alive() {
            // Stay and watch the explosion.
            return;
        }
        let speed = (me.vel.length() / me.state.class.specs().speed).min(2.2);
        let squeeze = battle.squeeze;
        let (offset, k) = match (self.helm, self.cockpit) {
            (true, false) => (vec3(0.0, 85.0, -330.0), 1.0),
            // On the bridge.
            (true, true) => (vec3(0.0, 37.0, -76.0), 1.0),
            (false, true) => (vec3(0.0, 1.7, 2.0), 1.0),
            (false, false) => (vec3(0.0, 6.0, -18.0 - 6.0 * speed), 1.0 - (-14.0 * dt).exp()),
        };
        // After a respawn, jump there at once.
        let far = (self.camera.pos - me.pos).length() > 200.0 + me.vel.length() * dt * 2.0;
        // In a cockpit, the head stays still.
        let view = if self.cockpit && !self.helm { me.rot } else { self.look };
        let steady = if far || self.helm {
            view
        } else {
            let mut gap = self.steady.conjugate() * view;
            if gap.w < 0.0 {
                gap = Quat { x: -gap.x, y: -gap.y, z: -gap.z, w: -gap.w };
            }
            (self.steady * Quat::from_scaled_axis(vec3(gap.x, gap.y, gap.z) * (2.0 * k))).normalized()
        };
        self.steady = steady;
        self.zoom += (if self.zoomed { 0.55 } else { 1.0 } - self.zoom) * (1.0 - (-12.0 * dt).exp());
        // The eye stays in the seat while the head turns.
        let from = if self.cockpit { me.rot } else { steady };
        self.camera.pos = me.pos + from.rotate(offset);
        let hit = (1.0 - battle.since_im_hit * 3.0).max(0.0);
        let wanted = if self.helm { hit * 0.8 } else { (speed - 1.05).max(0.0) * 0.9 + squeeze * 2.0 + hit * 2.5 };
        self.shake += (wanted - self.shake) * (1.0 - (-10.0 * dt).exp());
        let wave = |a: f32, b: f32| ((self.seconds * a).sin() + (self.seconds * b).sin()) * 0.0016 * self.shake;
        self.camera.rot = steady * Quat::from_scaled_axis(vec3(wave(61.0, 97.0), wave(53.0, 83.0), wave(41.0, 71.0)));
        // Heavy guns shoot far: their zoom is a real spyglass.
        self.camera.fov = if self.helm { 1.1 * (1.0 - (1.0 - self.zoom) * 1.8) } else { (1.05 + 0.12 * speed + 0.3 * squeeze) * self.zoom };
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

/// The hole a frigate goes into opens this far ahead of its middle.
const MOUTH_AHEAD: Vec3 = vec3(0.0, 0.0, 250.0);

/// How much a black hole pulls on a ship that goes through.
#[derive(Clone, Copy)]
struct Pull {
    size: f32,
    stretch: f32,
}
const WHOLE: Pull = Pull { size: 1.0, stretch: 0.0 };

/// The black hole that a ship carries; `work` is how hard it bends space.
fn add_core(frame: &mut Frame, at: Vec3, rot: Quat, class: Class, team: Team, power: f32, work: f32) {
    let Core { at: place, radius } = if class == Class::Frigate { FRIGATE_CORE } else { FIGHTER_CORE };
    // A frigate's sleeps until it is needed.
    let radius = radius * (1.0 + if class == Class::Frigate { 1.1 } else { 0.5 } * work);
    let at = at + rot.rotate(place);
    let light = team_light(team);
    // Tilted, so that it is seldom seen edge on.
    let tilt = rot * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), if class == Class::Frigate { -0.12 } else { -0.5 });
    frame.holes.push(Hole {
        at,
        radius,
        axis: tilt.rotate(vec3(0.0, 1.0, 0.0)),
        side: tilt.rotate(vec3(1.0, 0.0, 0.0)),
        disc: if class == Class::Frigate { 0.4 + 0.5 * work } else { 0.28 + 0.2 * power.min(1.5) + 0.6 * work },
        ring: 1.5 + 2.0 * work,
        reach: radius * (8.0 + 4.0 * work),
        color: light.map(|c| c * 0.9 + 0.1),
    });
    if class == Class::Frigate {
        let c = light.map(|c| (c + 0.1) * (0.08 + 0.35 * work));
        frame.glows.push(Glow { from: arr(at, 46.0), to: arr(at, 0.0), color: [c[0], c[1], c[2], 0.0] });
    }
}

/// The rings that hold a frigate's black hole, each turning its own way. `turn`
/// is how far they have gone, in radians.
fn add_rings(frame: &mut Frame, at: Vec3, rot: Quat, team: Team, turn: f32, work: f32, state: [f32; 2], pull: Pull) {
    let light = team_light(team);
    let axis = |x: f32, y: f32, z: f32| vec3(x, y, z).normalized_or(Vec3::FORWARD);
    // The large one spins flat in the tunnel, the small one tumbles inside it.
    let turns = [
        Quat::from_axis_angle(axis(1.0, 0.0, 0.0), turn * 0.7) * Quat::from_axis_angle(axis(0.0, 1.0, 0.0), std::f32::consts::FRAC_PI_2),
        Quat::from_axis_angle(axis(0.0, 1.0, 0.25), turn + 0.9),
    ];
    for (size, t) in FRIGATE_RINGS.into_iter().zip(turns) {
        let r = rot * t;
        frame.rings.push(ShipInstance {
            place: arr(at + rot.rotate(FRIGATE_CORE.at) * pull.size, size * pull.size),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, 0.12 + 0.9 * work],
            state: [state[0], state[1], 0.0, 0.0],
        });
    }
}

/// One end of a fold, from closed (0) to open (1). Space bends well before the
/// hole itself is seen.
fn add_mouth(frame: &mut Frame, at: Vec3, team: Team, open: f32, size: f32) {
    let light = team_light(team);
    let radius = 75.0 * size * open.clamp(0.0, 1.0).powf(1.7);
    if radius < 0.02 {
        return;
    }
    let axis = vec3(0.0, 1.0, 0.0);
    let reach = radius * 9.0 + 260.0 * size * open.min(0.5);
    frame.holes.push(Hole { at, radius, axis, side: vec3(1.0, 0.0, 0.0), disc: 0.0, ring: 3.0, reach, color: light });
    let c = light.map(|c| (c + 0.15) * 0.35 * open);
    frame.glows.push(Glow { from: arr(at, radius * 2.6 + 30.0 * size * open), to: arr(at, 0.0), color: [c[0], c[1], c[2], 0.0] });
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

/// The turrets of a frigate at `at`, seen from the camera, with their recoil
/// and the flames of the small ones.
#[allow(clippy::too_many_arguments)]
/// A frigate that is only a sketch, see `mesh::concepts`.
fn add_sketch(frame: &mut Frame, sketch: &Concept, at: Vec3, turn: f32) {
    let light = team_light(Team::Blue);
    let part = |pos: Vec3, r: Quat, size: f32| ShipInstance {
        place: arr(at + pos, size),
        rot: [r.x, r.y, r.z, r.w],
        tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, 0.12],
        state: [0.0; 4],
    };
    let mut hull = part(Vec3::ZERO, Quat::IDENTITY, 1.0);
    hull.tint[3] = 0.8;
    hull.state[2] = 0.12;
    frame.frigates.push(hull);
    let Core { at: place, radius } = sketch.core;
    let tilt = Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), -0.12);
    frame.holes.push(Hole {
        at: at + place,
        radius,
        axis: tilt.rotate(vec3(0.0, 1.0, 0.0)),
        side: tilt.rotate(vec3(1.0, 0.0, 0.0)),
        disc: 0.45,
        ring: 1.5,
        reach: radius * 8.0,
        color: light.map(|c| c * 0.9 + 0.1),
    });
    for (i, &(size, faces, around)) in sketch.rings.iter().enumerate() {
        let spin = Quat::from_axis_angle(around, turn * (0.7 + 0.5 * i as f32) + 0.9 * i as f32);
        frame.rings.push(part(place, spin * facing(faces), size));
    }
    for &(from, size) in &sketch.engines {
        let c = light.map(|c| (c + 0.1) * 1.8);
        frame.glows.push(Glow { from: arr(at + from, size * 0.9), to: arr(at + from - Vec3::FORWARD * (size * 4.0), 0.0), color: [c[0], c[1], c[2], 0.0] });
    }
    for (list, first, pivot) in [(&sketch.heavy, 0, HEAVY_PIVOT), (&sketch.flak, 2, FLAK_PIVOT)] {
        for &p in list {
            frame.turrets[first].push(part(p, Quat::IDENTITY, 1.0));
            frame.turrets[first + 1].push(part(p + vec3(0.0, pivot, 0.0), Quat::IDENTITY, 1.0));
        }
    }
}

fn add_guns(frame: &mut Frame, guns: &Guns, at: Vec3, rot: Quat, team: Team, tick: f32, state: [f32; 2], pull: Pull) {
    let light = team_light(team);
    let part = |pos: Vec3, turn: Quat| {
        let r = rot * turn;
        ShipInstance {
            place: arr(at + rot.rotate(vec3(pos.x, pos.y, pos.z * (1.0 + pull.stretch)) * pull.size), pull.size),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, 0.0],
            state: [state[0], state[1], 0.0, 0.0],
        }
    };
    // 1 when the gun shoots, back to 0 after that many ticks.
    let kick = |fired: Option<u32>, ticks: f32| fired.map_or(0.0, |f| (1.0 - (tick - f as f32).max(0.0) / ticks).max(0.0));
    let place = |m: &Mount, t: &Turret, pivot: f32, back: f32| {
        let [house, barrels] = t.rotations(m);
        let to = barrels.rotate(Vec3::FORWARD);
        (part(m.pos, house), part(m.pos + house.rotate(vec3(0.0, pivot, 0.0)) - to * back, barrels), to)
    };
    let far = at.length();
    if far < 9000.0 {
        for (g, m) in guns.heavy.iter().zip(&HEAVY_MOUNTS) {
            let (house, barrels, _) = place(m, &g.turret, HEAVY_PIVOT, kick(g.fired_at, 70.0).powi(2) * 4.0);
            frame.turrets[0].push(house);
            frame.turrets[1].push(barrels);
        }
    }
    if far < 3500.0 {
        for (g, m) in guns.flak.iter().zip(&FLAK_MOUNTS) {
            let heat = kick(g.fired_at, 5.0);
            let (house, barrels, to) = place(m, &g.turret, FLAK_PIVOT, heat * 0.9);
            if heat > 0.0 {
                let end = vec3(barrels.place[0], barrels.place[1], barrels.place[2]) + rot.rotate(to) * 5.8;
                let c = [5.0, 3.2, 1.4].map(|c| c * heat);
                frame.glows.push(Glow { from: arr(end, 1.5), to: arr(end + rot.rotate(to) * (4.0 * heat), 0.0), color: [c[0], c[1], c[2], 0.0] });
            }
            frame.turrets[2].push(house);
            frame.turrets[3].push(barrels);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_ship(frame: &mut Frame, at: Vec3, rot: Quat, class: Class, team: Team, power: f32, state: [f32; 2], pull: Pull) {
    let light = team_light(team);
    let ship = ShipInstance {
        place: arr(at, pull.size),
        rot: [rot.x, rot.y, rot.z, rot.w],
        tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, power],
        state: [state[0], state[1], if class == Class::Frigate { 0.12 } else { 0.0 }, pull.stretch],
    };
    let engines: &[(Vec3, f32)] = match class {
        Class::Fighter => &[(vec3(1.9, 0.15, -6.0), 1.0), (vec3(-1.9, 0.15, -6.0), 1.0)],
        Class::Frigate => &[
            (vec3(9.0, 5.2, -151.0), 9.0),
            (vec3(-9.0, 5.2, -151.0), 9.0),
            (vec3(9.0, -5.6, -151.0), 9.0),
            (vec3(-9.0, -5.6, -151.0), 9.0),
            (vec3(29.0, -1.0, -130.0), 7.0),
            (vec3(-29.0, -1.0, -130.0), 7.0),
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
