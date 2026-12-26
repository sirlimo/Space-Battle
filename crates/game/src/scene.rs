//! Turns the battle into things to draw.

use battle_core::guns::{FLAK_PIVOT, Guns, HEAVY_PIVOT, Mount, Turret, mounts};
use battle_core::math::{Quat, Rng, Vec3, vec3};
use battle_core::parts::{Kind, broken_guns, parts};
use battle_core::sim::{BOOST, Class, Team};

use crate::battle::{Battle, Gun, Journey, Mouth, Shown};
use crate::mesh::FIGHTER_CORE;
use crate::mesh::bridge::{self, Pose};
use crate::mesh::frigates::{facing, floor, frigate};
use crate::render::{Bubble, Camera, Fold, Frame, Glow, Hole, ShipInstance};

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
    /// Where the eyes of a player are who walks around on the bridge, from its
    /// floor.
    pub walk: Option<Vec3>,
    /// How far they have gone beyond this world, see `Fold::gone`.
    gone: f32,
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
            helm: false,
            look: Quat::IDENTITY,
            zoomed: false,
            walk: None,
            gone: 0.0,
            zoom: 1.0,
            shake: 0.0,
            dust: (0..DUST).map(|_| rng.in_box(DUST_BOX)).collect(),
            seconds: 0.0,
            steady: Quat::IDENTITY,
        }
    }

    /// Looks at a frigate alone, to judge its shape: how far around it and above
    /// it the camera is, in degrees, how far away, how far it is with a trip
    /// (or -1 to sit on its bridge, down to -4 for a trip as seen from there), and
    /// its team, or 2 for a fighter.
    pub fn show_frigate(&mut self, view: [f32; 6], dt: f32) -> Frame {
        self.seconds += dt;
        let [around, above, far, stage, team, broken] = view;
        let broken = broken as u32;
        let from = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), around.to_radians()) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), above.to_radians());
        self.camera = Camera { pos: Vec3::ZERO, rot: from, fov: 0.7 };
        let mut at = from.rotate(Vec3::FORWARD) * far;
        let mut frame = Frame { seconds: self.seconds, ..Frame::default() };
        if stage < 0.0 {
            // On board, looking there.
            let t = -stage - 1.0;
            let journey = match t {
                t if t <= 0.0 => Journey::NONE,
                t if t <= 1.0 => Journey::closing(t),
                t if t <= 2.0 => Journey::beyond((t - 1.0) * 3.0, (2.0 - t) * 3.0),
                t => Journey::opening((t - 2.0) * 1.5),
            };
            let forward = Vec3::FORWARD;
            self.travel(&mut frame, journey, journey.mouth, forward, dt);
            if journey.mouth > 0.02 {
                for (at, team) in [(vec3(-260.0, 60.0, 900.0), Team::Red), (vec3(500.0, -120.0, 700.0), Team::Blue)] {
                    let rot = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), 1.9);
                    add_ship(&mut frame, at, rot, Class::Frigate, team, 0.8, [0.0; 2], 0);
                    add_guns(&mut frame, &Guns::new(team), at, rot, team, 0.0, [0.0; 2], false);
                }
            }
            std::mem::swap(&mut frame.world, &mut frame.near);
            if team > 1.5 {
                self.camera.fov = 1.05;
                add_cockpit(&mut frame, Quat::IDENTITY, Team::Blue);
                std::mem::swap(&mut frame.world, &mut frame.near);
                return frame;
            }
            let team = if team > 0.5 { Team::Red } else { Team::Blue };
            self.camera.fov = 1.1;
            at = -frigate(team).bridge;
            add_ship(&mut frame, at, Quat::IDENTITY, Class::Frigate, team, 0.8, [0.0; 2], broken);
            add_guns(&mut frame, &Guns::new(team), at, Quat::IDENTITY, team, 0.0, [0.0; 2], true);
            hide_bridge(&mut frame, team);
            add_bridge(&mut frame, at, Quat::IDENTITY, team, if broken != 0 { 1.0 } else { 0.0 });
            std::mem::swap(&mut frame.world, &mut frame.near);
            return frame;
        }
        if team > 1.5 {
            add_ship(&mut frame, at, Quat::IDENTITY, Class::Fighter, Team::Blue, 0.8, [0.0; 2], broken);
            add_damage(&mut frame, at, Quat::IDENTITY, Class::Fighter, Team::Blue, broken, Vec3::FORWARD * 100.0);
            add_core(&mut frame, at, Quat::IDENTITY, Class::Fighter, Team::Blue, self.seconds, stage, [0.0; 2], broken);
            return frame;
        }
        let team = if team > 0.5 { Team::Red } else { Team::Blue };
        let trip = match stage {
            s if s <= 0.0 => None,
            s if s <= 1.0 => Some(Trip::Going(s, 4.0 * (1.0 - s))),
            s => Some(Trip::Out(s - 1.0)),
        };
        add_ship(&mut frame, at, Quat::IDENTITY, Class::Frigate, team, 0.8, [0.0; 2], broken);
        add_damage(&mut frame, at, Quat::IDENTITY, Class::Frigate, team, broken, Vec3::FORWARD * 30.0);
        add_core(&mut frame, at, Quat::IDENTITY, Class::Frigate, team, self.seconds * 0.3, work_of(trip), [0.0; 2], broken);
        let mut guns = Guns::new(team);
        guns.broken = broken_guns(|p| broken & 1 << p == 0);
        add_guns(&mut frame, &guns, at, Quat::IDENTITY, team, 0.0, [0.0; 2], false);
        if let Some(trip) = trip {
            add_trip(&mut frame, at, team, trip, false);
        }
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
            add_ship(&mut frame, inv(p), rot, class, team, 1.0, [0.0; 2], 0);
            add_core(&mut frame, inv(p), rot, class, team, self.seconds * 0.3, 0.0, [0.0; 2], 0);
            if class == Class::Frigate {
                add_guns(&mut frame, &Guns::new(team), inv(p), rot, team, 0.0, [0.0; 2], false);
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
            ..Frame::default()
        };
        let mine = battle.my_id();
        let journey = battle.journey();
        // From outside, a frigate is seen to draw space in, and itself with it.
        // The rest of the way, and always from inside, it is the world that folds.
        let folds_itself = self.helm && !self.cockpit && battle.me().is_some_and(|m| m.state.fold.is_some() && !m.away);
        let mouth = if folds_itself { 1.0 } else { journey.mouth };
        let bending = mouth < 0.999;
        let ahead = battle.me().map_or(Vec3::FORWARD, |m| m.rot.rotate(Vec3::FORWARD));
        self.travel(&mut frame, journey, mouth, ahead, dt);
        let gone = mouth < 0.02;
        let squad = battle.squad().map(|w| w.map(|w| w.0));
        let mut own_hole = Vec::new();
        for (id, s) in battle.living() {
            let own = Some(id) == mine;
            // Those who travel with the player stay as they are.
            let near = bending && (own || !self.helm && squad.contains(&Some(id)) && (s.pos - eye).length() < 400.0);
            if gone && !near {
                continue;
            }
            if !near {
                add_trail(&mut frame, s, eye);
            }
            if self.cockpit && own && !self.helm {
                std::mem::swap(&mut frame.world, &mut frame.near);
                add_cockpit(&mut frame, s.rot, s.state.team);
                std::mem::swap(&mut frame.world, &mut frame.near);
                continue;
            }
            if near {
                std::mem::swap(&mut frame.world, &mut frame.near);
            }
            let damage = 1.0 - s.state.hull as f32 / 15.0;
            let broken = s.broken();
            let power = (s.vel.length() / s.state.class.specs().speed).min(BOOST);
            let hit = (1.0 - s.since_hit * 6.0).max(0.0);
            let at = s.pos - eye;
            add_ship(&mut frame, at, s.rot, s.state.class, s.state.team, power, [damage, hit], broken);
            let aboard = own && self.helm && self.cockpit;
            if aboard {
                let lost = parts(s.state.class, s.state.team).iter().enumerate().any(|(i, p)| p.kind == Kind::Bridge && broken & 1 << i != 0);
                hide_bridge(&mut frame, s.state.team);
                if !near {
                    std::mem::swap(&mut frame.world, &mut frame.near);
                }
                add_bridge(&mut frame, at, s.rot, s.state.team, if lost { 1.0 } else { hit * 0.5 });
                if !near {
                    std::mem::swap(&mut frame.world, &mut frame.near);
                }
            }
            let holes = frame.holes.len();
            if at.length() < if s.state.class == Class::Frigate { 5000.0 } else { 900.0 } {
                add_damage(&mut frame, at, s.rot, s.state.class, s.state.team, broken, s.vel);
            }
            let rushing = ((s.vel.length() - 500.0) / 1500.0).clamp(0.0, 1.0);
            let squeeze = if own { battle.squeeze.max(battle.warp.clamp(0.0, 1.0) * 0.5) } else { rushing };
            if s.state.class == Class::Frigate {
                let trip = match s.state.fold {
                    Some(f) => {
                        let (t, left) = battle.drawn_in(&f);
                        Some(Trip::Going(t, left))
                    },
                    None => Some(Trip::Out(s.emerged)).filter(|_| s.emerged < 1.5),
                };
                add_core(&mut frame, at, s.rot, s.state.class, s.state.team, s.spin, work_of(trip), [damage, hit], broken);
                if let Some(trip) = trip.filter(|_| !near) {
                    add_trip(&mut frame, at, s.state.team, trip, own);
                }
            } else if at.length() < 150.0 + 1500.0 * rushing {
                add_core(&mut frame, at, s.rot, s.state.class, s.state.team, self.seconds, squeeze, [damage, hit], broken);
            }
            if own {
                own_hole = frame.holes[holes..].to_vec();
            }
            if rushing > 0.0 && !near {
                let light = team_light(s.state.team).map(|c| (c + 0.5) * 1.6 * rushing);
                frame.world.glows.push(Glow { from: arr(at - s.vel * 0.09, 1.3), to: arr(at, 0.0), color: [light[0], light[1], light[2], 0.0] });
            }
            // From the bridge, one would see nothing else.
            if !aboard && !near && (s.pos - eye).length() < 6000.0 {
                frame.shields[s.state.team as usize].extend(s.impacts.iter().map(|i| {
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
                add_guns(&mut frame, guns, at, s.rot, s.state.team, battle.ticks(), [damage, hit], aboard);
            }
            if near {
                std::mem::swap(&mut frame.world, &mut frame.near);
            }
        }
        if gone {
            frame.holes = if self.cockpit { Vec::new() } else { own_hole };
            return frame;
        }
        for s in battle.ships.iter().flatten() {
            if let Some(fold) = s.state.fold {
                add_arrival(&mut frame, fold.place() - eye, s.state.team, battle.opened(&fold));
            }
        }
        for m in &battle.mouths {
            add_mouth(&mut frame, m, m.pos - eye);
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
            frame.world.glows.push(Glow { from: arr(p - dir * length, width), to: arr(p, 0.0), color: [c[0], c[1], c[2], 0.0] });
        }
        for b in battle.blasts.iter().filter(|b| b.age > 0.0) {
            let t = b.age / b.life;
            let p = b.pos - eye;
            let heat = (1.0 - t).powi(2);
            let size = b.size * (0.35 + 0.9 * t.sqrt());
            let fire = [6.0 * heat + 0.3 * (1.0 - t), 2.6 * heat, 0.8 * heat * heat, p.x + b.size];
            frame.world.glows.push(Glow { from: arr(p, size), to: arr(p, 1.0), color: fire });
            if t < 0.35 {
                let flash = (1.0 - t / 0.35).powi(2) * 5.0;
                frame.world.glows.push(Glow { from: arr(p, b.size * 1.6), to: arr(p, 0.0), color: [flash, flash * 0.7, flash * 0.4, 0.0] });
            }
        }
        let velocity = battle.me().filter(|m| m.state.alive()).map_or(Vec3::ZERO, |m| m.vel);
        self.add_dust(&mut frame, velocity);
        if bending {
            // These are laid over the finished picture, where the rest no longer is.
            frame.holes = if self.cockpit { Vec::new() } else { own_hole };
            frame.bubbles.clear();
        }
        frame
    }

    /// Shows the world, or the other one, as a player on this journey sees them.
    fn travel(&mut self, frame: &mut Frame, journey: Journey, mouth: f32, to: Vec3, dt: f32) {
        self.gone = if journey.plane > 0.0 { self.gone + dt * 2.5 * (journey.since * 1.3).min(3.3).exp() } else { 0.0 };
        frame.fold = Fold { to, mouth, plane: journey.plane, gone: self.gone, pace: 1.0 - (-journey.since / 1.3).exp() };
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
            (true, false) => (vec3(0.0, 118.0, -345.0), 1.0),
            // On the bridge.
            (true, true) => (self.walk.map_or(frigate(me.state.team).bridge, |eye| floor(me.state.team) + eye), 1.0),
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
        let folding = me.state.fold.map_or(0.0, |f| battle.drawn_in(&f).0);
        let wanted = if self.helm { hit * 0.8 + folding * folding * 1.6 } else { (speed - 1.05).max(0.0) * 0.9 + squeeze * 2.0 + hit * 2.5 };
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
                frame.world.glows.push(Glow { from: arr(p, 0.07), to: arr(p + trail, 0.0), color: [fade * 0.8, fade * 0.9, fade, 0.0] });
            }
        }
    }
}

/// The black hole that a ship carries, and its rings. `turn` is how far those
/// have gone, in radians, and `work` how hard the hole bends space.
#[allow(clippy::too_many_arguments)]
fn add_core(frame: &mut Frame, at: Vec3, rot: Quat, class: Class, team: Team, turn: f32, work: f32, state: [f32; 2], broken: u32) {
    let dead = parts(class, team).iter().enumerate().any(|(i, p)| p.kind == Kind::Drive && broken & 1 << i != 0);
    // The rings stop, askew.
    let (turn, work) = if dead { (0.6, 0.0) } else { (turn, work) };
    let light = team_light(team);
    let big = class == Class::Frigate;
    let (at, radius) = if big { (at, frigate(team).core * (1.0 + 1.1 * work)) } else { (at + rot.rotate(FIGHTER_CORE.at), FIGHTER_CORE.radius * (1.0 + 0.5 * work)) };
    // Tilted, so that it is seldom seen edge on.
    let tilt = rot * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), if big { -0.12 } else { -0.5 });
    if !dead {
        frame.holes.push(Hole {
        at,
        radius,
        axis: tilt.rotate(vec3(0.0, 1.0, 0.0)),
        side: tilt.rotate(vec3(1.0, 0.0, 0.0)),
        disc: 0.4 + 0.5 * work,
        ring: 1.5 + 2.0 * work,
        reach: radius * (8.0 + 4.0 * work),
        color: light.map(|c| c * 0.9 + 0.1),
    });
    }
    let mut ring = |size: f32, turned: Quat| {
        let r = rot * turned;
        frame.world.rings.push(ShipInstance {
            place: arr(at, size),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, 0.12 + 0.9 * work],
            state: [state[0], state[1], 0.0, if dead { -1.0 } else { 0.0 }],
        });
    };
    if !big {
        ring(0.62, Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), turn * 1.3) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), 1.2));
        return;
    }
    for (i, (size, faces, around)) in frigate(team).rings.into_iter().enumerate() {
        let i = i as f32;
        ring(size, Quat::from_axis_angle(around, turn * (0.7 + 0.5 * i) + 0.9 * i) * facing(faces));
    }
    if dead {
        return;
    }
    let c = light.map(|c| (c + 0.1) * (0.08 + 0.35 * work));
    frame.world.glows.push(Glow { from: arr(at, 46.0), to: arr(at, 0.0), color: [c[0], c[1], c[2], 0.0] });
}

/// How far a frigate is with its trip.
#[derive(Clone, Copy)]
enum Trip {
    /// It folds space around itself: how far along, 0 to 1, and seconds left.
    Going(f32, f32),
    /// Seconds since it came out.
    Out(f32),
}

/// How hard its black hole works then, 0 to 1.
fn work_of(trip: Option<Trip>) -> f32 {
    match trip {
        Some(Trip::Going(t, _)) => t,
        Some(Trip::Out(e)) => (1.0 - e / 1.5).max(0.0),
        None => 0.0,
    }
}

/// The bubble around a frigate that travels. Its own black hole draws space in,
/// and the ship with it, until nothing is left; at the other end it all unfolds.
/// `mine` is for the frigate the player is on: they go through with it.
fn add_trip(frame: &mut Frame, at: Vec3, team: Team, trip: Trip, mine: bool) {
    let smooth = |t: f32| { let t = t.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    let (size, pinch, glow, over) = match trip {
        Trip::Going(t, left) => {
            let end = smooth(1.0 - left / 0.7);
            let tremble = (frame.seconds * (5.0 + 14.0 * t)).sin() * 0.035 * t;
            (smooth(t * 2.0), 0.26 * t * t + tremble + 0.70 * end, 0.04 + 0.4 * t * t + end, 1.0 - left / 0.4)
        }
        Trip::Out(e) => {
            let left = (1.0 - e / 1.0).max(0.0);
            if left <= 0.0 {
                return;
            }
            (1.0, 0.97 * left * left, 1.6 * left, 1.0 - e / 0.45)
        }
    };
    let over = if mine { smooth(over) } else { 0.0 };
    let radius = BUBBLE * size.max(0.05) + over * at.length() * 1.6;
    frame.bubbles.push(Bubble { at, radius, pinch: pinch.clamp(0.0, 0.97), glow, color: team_light(team), ripple: false });
}

/// Around a frigate.
const BUBBLE: f32 = 235.0;

/// The place where a frigate will come out: space stirs there, without any hole.
fn add_arrival(frame: &mut Frame, at: Vec3, team: Team, open: f32) {
    let tremble = (frame.seconds * 7.0).sin() * 0.05 * open;
    let color = team_light(team);
    frame.bubbles.push(Bubble { at, radius: BUBBLE * (0.25 + 0.75 * open), pinch: (0.45 * open + tremble).max(0.0), glow: 0.12 * open, color, ripple: false });
    let c = color.map(|c| (c + 0.1) * 0.12 * open);
    frame.world.glows.push(Glow { from: arr(at, 200.0 * open + 20.0), to: arr(at, 0.0), color: [c[0], c[1], c[2], 0.0] });
}

/// What is left where a ship has gone through.
fn add_mouth(frame: &mut Frame, m: &Mouth, at: Vec3) {
    let t = m.age / m.life;
    let color = team_light(m.team);
    let closing = 1.0 - t / 0.4;
    if m.left && closing > 0.0 {
        frame.bubbles.push(Bubble { at, radius: BUBBLE * m.size * closing * closing, pinch: 0.96, glow: 1.6 * closing, color, ripple: false });
    }
    let fade = (1.0 - t).powi(2);
    frame.bubbles.push(Bubble { at, radius: (120.0 + 1100.0 * t.sqrt()) * m.size, pinch: fade, glow: 0.16 * fade, color, ripple: true });
    let flash = (1.0 - m.age / 0.35).max(0.0).powi(2) * if m.size < 0.5 { 0.4 } else { 2.0 };
    if flash > 0.0 {
        let c = color.map(|c| (c * 0.5 + 0.5) * flash);
        frame.world.glows.push(Glow { from: arr(at, 300.0 * m.size), to: arr(at, 0.0), color: [c[0], c[1], c[2], 0.0] });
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
                frame.world.glows.push(Glow { from: arr(a.0[side] - eye, 0.16), to: arr(b.0[side] - eye, 0.0), color });
            }
        }
    }
}

/// The inside of a fighter, around the camera.
fn add_cockpit(frame: &mut Frame, rot: Quat, team: Team) {
    let light = team_light(team).map(|c| c * 0.8);
    frame.world.cockpits.push(ShipInstance {
        place: [0.0, 0.0, 0.0, 1.0],
        rot: [rot.x, rot.y, rot.z, rot.w],
        tint: [light[0], light[1], light[2], 0.08],
        state: [0.0; 4],
    });
}

/// The frigate added last leaves out what `add_bridge` replaces.
fn hide_bridge(frame: &mut Frame, team: Team) {
    if let Some(ship) = frame.world.frigates[team as usize].last_mut() {
        ship.place[3] = -1.0;
    }
}

/// The bridge around the player, for a frigate at `at`, and its crew at work.
/// `alarm` goes from 0 to 1.
fn add_bridge(frame: &mut Frame, at: Vec3, rot: Quat, team: Team, alarm: f32) {
    let light = team_light(team).map(|c| c * 0.8);
    let origin = at + rot.rotate(floor(team));
    let t = frame.seconds;
    let mut put = |mesh: usize, place: Vec3, turn: Quat| {
        let r = rot * turn;
        frame.world.bridge[mesh].push(ShipInstance {
            place: arr(origin + rot.rotate(place), 1.0),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0], light[1], light[2], -1.0 - alarm],
            state: arr(place, 0.0),
        });
    };
    put(0, Vec3::ZERO, Quat::IDENTITY);
    let (across, upright) = (vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0));
    for (i, s) in bridge::crew().into_iter().enumerate() {
        // Each has their own rhythm.
        let own = i as f32 * 2.399;
        let sway = |speed: f32| ((t * speed + own).sin() + (t * speed * 0.37 + own * 1.7).sin()) * 0.5;
        // Holds a pose for a while, then moves on to the next.
        let glance = {
            let beat = t * 0.23 + own;
            let at = |k: f32| (k * 12.9898 + own).sin();
            let k = beat.floor();
            at(k) + (at(k + 1.0) - at(k)) * ((beat - k - 0.85) / 0.15).clamp(0.0, 1.0)
        };
        let (mut place, mut turn, mut stride) = (s.at, s.turn, None);
        if let Pose::Walking(far) = s.pose {
            // Walks, stops for a moment, turns, and comes back.
            let lap = (t * 0.055 + own).fract() * 2.0;
            let (back, along) = (lap >= 1.0, (lap.fract() / 0.8).min(1.0));
            let going = if back { 1.0 - along } else { along };
            place.z += (going * 2.0 - 1.0) * far;
            let about = ((lap.fract() - 0.8) / 0.2).max(0.0);
            turn += std::f32::consts::PI * (about + if back { 1.0 } else { 0.0 });
            stride = Some(if along < 1.0 { (place.z * 4.2).sin() * 0.5 } else { 0.0 });
        }
        let facing = Quat::from_axis_angle(upright, turn);
        let seated = s.pose == Pose::Seated;
        let lean = Quat::from_axis_angle(across, if seated { 0.05 + 0.04 * sway(0.5) } else { 0.015 * sway(0.7) });
        let body = facing * lean;
        put(if seated { 1 } else if s.officer { 6 } else { 2 }, place, body);
        let high = usize::from(!seated);
        let head = body * Quat::from_axis_angle(upright, glance * if seated { 0.5 } else { 0.8 }) * Quat::from_axis_angle(across, if seated { 0.16 + 0.08 * sway(0.4) } else { 0.0 });
        put(3, place + body.rotate(vec3(0.0, bridge::NECK[high], 0.0)), head);
        if seated {
            let keys = body * Quat::from_axis_angle(upright, 0.10 * sway(1.9)) * Quat::from_axis_angle(across, 0.05 * sway(6.5));
            put(4, place + body.rotate(vec3(0.0, bridge::SHOULDER[high], 0.0)), keys);
        } else {
            for side in [-1.0, 1.0] {
                let swing = Quat::from_axis_angle(across, stride.unwrap_or(0.0) * side);
                put(5, place + facing.rotate(vec3(side * 0.10, bridge::HIP, 0.0)), facing * swing);
            }
        }
    }
}

/// The turrets of a frigate at `at`, seen from the camera, with their recoil
/// and the flames of the small ones. `aboard`: those on the roof of the bridge
/// are left out, they would hang into the room.
#[allow(clippy::too_many_arguments)]
fn add_guns(frame: &mut Frame, guns: &Guns, at: Vec3, rot: Quat, team: Team, tick: f32, state: [f32; 2], aboard: bool) {
    let light = team_light(team);
    let part = |pos: Vec3, turn: Quat, broken: bool| {
        let r = rot * turn;
        ShipInstance {
            place: arr(at + rot.rotate(pos), 1.0),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, 0.0],
            state: [state[0], state[1], 0.0, if broken { -1.0 } else { 0.0 }],
        }
    };
    // 1 when the gun shoots, back to 0 after that many ticks.
    let kick = |fired: Option<u32>, ticks: f32| fired.map_or(0.0, |f| (1.0 - (tick - f as f32).max(0.0) / ticks).max(0.0));
    let place = |m: &Mount, t: &Turret, pivot: f32, back: f32, broken: bool| {
        // The barrels of a destroyed one hang down.
        let [house, barrels] = if broken { Turret { raise: -0.16, ..*t } } else { *t }.rotations(m);
        let to = barrels.rotate(Vec3::FORWARD);
        (part(m.pos, house, broken), part(m.pos + house.rotate(vec3(0.0, pivot, 0.0)) - to * back, barrels, broken), to)
    };
    let far = at.length();
    if far < 9000.0 {
        for (i, (g, m)) in guns.heavy.iter().zip(&mounts(team).heavy).enumerate() {
            let (house, barrels, _) = place(m, &g.turret, HEAVY_PIVOT, kick(g.fired_at, 70.0).powi(2) * 4.0, guns.broken.0 & 1 << i != 0);
            frame.world.turrets[0].push(house);
            frame.world.turrets[1].push(barrels);
        }
    }
    if far < 3500.0 {
        for (i, (g, m)) in guns.flak.iter().zip(&mounts(team).flak).enumerate() {
            if aboard && m.pos.y > floor(team).y {
                continue;
            }
            let heat = kick(g.fired_at, 5.0);
            let (house, barrels, to) = place(m, &g.turret, FLAK_PIVOT, heat * 0.9, guns.broken.1 & 1 << i != 0);
            if heat > 0.0 {
                let end = vec3(barrels.place[0], barrels.place[1], barrels.place[2]) + rot.rotate(to) * 5.8;
                let c = [5.0, 3.2, 1.4].map(|c| c * heat);
                frame.world.glows.push(Glow { from: arr(end, 1.5), to: arr(end + rot.rotate(to) * (4.0 * heat), 0.0), color: [c[0], c[1], c[2], 0.0] });
            }
            frame.world.turrets[2].push(house);
            frame.world.turrets[3].push(barrels);
        }
    }
}

/// Fire and glowing smoke where parts are destroyed, left behind by the ship.
fn add_damage(frame: &mut Frame, at: Vec3, rot: Quat, class: Class, team: Team, broken: u32, vel: Vec3) {
    const PUFFS: usize = 5;
    let wind = -vel * (1.0 / vel.length().max(20.0));
    for (i, p) in parts(class, team).iter().enumerate().filter(|(i, _)| broken & 1 << i != 0) {
        // The place of a black hole is empty.
        let size = p.radius * if p.kind == Kind::Drive { 0.6 } else { 1.0 };
        let foot = at + rot.rotate(p.pos);
        for k in 0..PUFFS {
            let age = (frame.seconds * 0.7 + k as f32 / PUFFS as f32 + i as f32 * 0.37).fract();
            let sway = vec3((i * 7 + k * 3) as f32, (i * 5 + k * 11) as f32, (i * 3 + k * 5) as f32) * 1.7;
            let sway = vec3(sway.x.sin(), sway.y.sin(), sway.z.sin()) * (size * 0.5);
            let from = foot + sway + wind * (size * 6.0 * age);
            let heat = (1.0 - age).powi(2);
            let color = [2.2 * heat + 0.10 * (1.0 - age), 0.8 * heat + 0.09 * (1.0 - age), 0.2 * heat * heat + 0.09 * (1.0 - age), from.x + size];
            frame.world.glows.push(Glow { from: arr(from, size * (0.45 + 1.1 * age)), to: arr(from, 1.0), color });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_ship(frame: &mut Frame, at: Vec3, rot: Quat, class: Class, team: Team, power: f32, state: [f32; 2], broken: u32) {
    let light = team_light(team);
    let all = || parts(class, team).iter().enumerate();
    let works = |i: usize| broken & 1 << i == 0;
    let lit = class == Class::Frigate && all().any(|(i, p)| p.kind == Kind::Drive && works(i));
    let ship = ShipInstance {
        place: arr(at, 1.0),
        rot: [rot.x, rot.y, rot.z, rot.w],
        tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, power],
        state: [state[0], state[1], if lit { 0.12 } else { 0.0 }, broken as f32],
    };
    let engines: &[(Vec3, f32)] = match class {
        Class::Fighter => &[(vec3(-1.9, 0.15, -6.0), 1.0), (vec3(1.9, 0.15, -6.0), 1.0)],
        Class::Frigate => &frigate(team).engines,
    };
    match class {
        Class::Fighter => frame.world.fighters.push(ship),
        Class::Frigate => frame.world.frigates[team as usize].push(ship),
    }
    let back = rot.rotate(vec3(0.0, 0.0, -1.0));
    // In the same order as the parts.
    let running = all().filter(|(_, p)| p.kind == Kind::Engine).map(|(i, _)| works(i));
    for (&(p, size), _) in engines.iter().zip(running).filter(|e| e.1) {
        let from = at + rot.rotate(p);
        let c = light.map(|c| (c + 0.1) * (0.2 + 2.2 * power));
        frame.world.glows.push(Glow {
            from: arr(from, size * 0.9),
            to: arr(from + back * (size * (0.5 + 5.0 * power)), 0.0),
            color: [c[0], c[1], c[2], 0.0],
        });
    }
}
