//! Turns the battle into things to draw.

use std::sync::LazyLock;

use battle_core::guns::{FLAK_PIVOT, Guns, HEAVY, HEAVY_PIVOT, Mount, Turret, mounts};
use battle_core::math::{Quat, Rng, Vec3, vec3};
use battle_core::parts::{Kind, Model, PARTS, SLICES, ZONES, broken_guns, hull_blocks, parts, stern};
use battle_core::wrecks::{Chunk, Wreck, chunks, piece_of};
use battle_core::sim::{BOOST, Body, Class, TICK_RATE, NO_TARGET, Team};
use battle_core::state::{NetState, PART_LEVELS, Pilot};


use crate::battle::{Battle, SALVO_STEP, Gun, Hulk, Journey, Mouth, Shown};
use crate::mesh::FIGHTER_CORE;
use crate::decks::{self, MAIN, Room, deck};
use crate::mesh::bridge::{self, Pose, Sailor};
use crate::mesh::rooms;
use crate::lamps::{self, Aboard};
use crate::walk::Inside;
use crate::mesh::cockpit::{self, EYE};
use crate::mesh::displays::Display;
use crate::mesh::frigates::{big_ship, facing, floor};
use crate::mesh::pieces::{PLATE, mesh_of};
use crate::render::{Bubble, MODELS, Camera, Fold, Frame, Glow, Hole, ShipInstance};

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
    /// Where a player is who walks around aboard.
    pub walk: Option<Inside>,
    /// The gun that they work.
    pub gun: Option<usize>,
    /// A camera of its own, for films: it belongs to nobody in the battle.
    pub film: Option<Camera>,
    /// What the pilot does with their hands, and their target.
    pub hands: Hands,
    pub target: u16,
    /// Width of the picture for a height of 1.
    pub aspect: f32,
    /// Where the stick, the throttle and the pilot's head have come to.
    held: [f32; 4],
    head: Vec3,
    /// How far they have gone beyond this world, see `Fold::gone`.
    gone: f32,
    zoom: f32,
    /// How strongly the view trembles.
    shake: f32,
    dust: Vec<Vec3>,
    seconds: f32,
    /// The view before it trembles.
    steady: Quat,
    /// Watching their own ship go down: from where, and how far.
    farewell: Option<(Vec3, f32)>,
}

pub fn team_light(team: Team) -> [f32; 3] {
    [[0.18, 0.55, 1.0], [1.0, 0.22, 0.10]][team as usize]
}

fn arr(v: Vec3, w: f32) -> [f32; 4] {
    [v.x, v.y, v.z, w]
}

/// A hull without a scratch.
const WHOLE: [u8; ZONES] = [PART_LEVELS; ZONES];

/// See `Ship::hull` in the shaders. Fighters have one of three patterns of
/// colours there, see `livery`.
fn hull_state(class: Class, team: Team, zones: &[u8; ZONES], kind: f32) -> [f32; 4] {
    if class == Class::Fighter {
        return [1.0, 0.0, if kind > 1.0 { 3.0 } else { 0.0 }, 0.0];
    }
    let pack = |side: &[u8]| side.iter().enumerate().fold(0, |all, (i, z)| all | (*z as u32) << (3 * i)) as f32;
    let (port, starboard) = zones.split_at(ZONES / 2);
    let model = Model::of(class, team);
    // The red mothership is told from the blue one by a metre that nobody sees.
    [pack(port), pack(starboard), kind, stern(model) - if model == Model::RedMother { 1.0 } else { 0.0 }]
}

/// The pattern of a fighter: those who fly together mostly have the same.
fn pattern(id: usize) -> f32 {
    1.0 + (id / 10 % 3) as f32
}

/// The big ship with this number in `Scene::show_frigate`.
fn model_shown(n: f32) -> Model {
    Model::ALL[if n > 7.5 { 2 + usize::from(n > 8.5) } else { usize::from(n > 0.5) }]
}

/// What the pilot does.
#[derive(Clone, Copy, Default)]
pub struct Hands {
    /// To the right, and down.
    pub stick: [f32; 2],
    pub roll: f32,
    pub throttle: f32,
    pub boost: bool,
    pub brake: bool,
    pub fire: bool,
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
            gun: None,
            film: None,
            hands: Hands::default(),
            target: NO_TARGET,
            aspect: 16.0 / 9.0,
            held: [0.0; 4],
            head: Vec3::ZERO,
            gone: 0.0,
            zoom: 1.0,
            shake: 0.0,
            dust: (0..DUST).map(|_| rng.in_box(DUST_BOX)).collect(),
            seconds: 0.0,
            steady: Quat::IDENTITY,
            farewell: None,
        }
    }

    /// Looks at a frigate alone, to judge its shape: how far around it and above
    /// it the camera is, in degrees, how far away, how far it is with a trip
    /// (or -1 to sit on its bridge, down to -4 for a trip as seen from there), and
    /// its team, or 2 to 7 for a fighter, and 8 and 9 for the motherships; -8 and -9 are in its rooms. From 5 to 6, its hull is more and more open;
    /// from 10, it was destroyed that many seconds ago.
    pub fn show_frigate(&mut self, view: [f32; 6], dt: f32) -> Frame {
        self.seconds += dt;
        let [around, above, far, stage, team, broken] = view;
        let broken = broken as u32;
        let from = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), around.to_radians()) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), above.to_radians());
        self.camera = Camera { pos: Vec3::ZERO, rot: from, fov: 0.7 };
        let mut at = from.rotate(Vec3::FORWARD) * far;
        let mut frame = Frame { seconds: self.seconds, ..Frame::default() };
        if stage < -7.0 {
            // In its rooms: `far` to the side and `broken` along the ship, on the lowest
            // floor there (-9) or on the highest (-8).
            let (model, z) = (model_shown(team), view[5]);
            let (class, team) = (model.class(), model.team());
            let floors = deck(model).zones.iter().filter(|k| k.walkable() && k.holds(far, z)).map(|k| k.heights(z)[0]);
            let ground = if stage < -8.5 { floors.fold(f32::MAX, f32::min) } else { floors.fold(f32::MIN, f32::max) };
            let eye = vec3(far, ground + 1.68, z);
            self.camera.fov = 1.1;
            let foe = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), 1.9);
            add_ship(&mut frame, vec3(700.0, 40.0, 100.0), foe, Class::Frigate, Team::Red, 0.8, [0.0; 2], 0, &WHOLE);
            let glows = frame.world.glows.len();
            add_ship(&mut frame, -eye, Quat::IDENTITY, class, team, 0.8, [0.0; 2], 0, &WHOLE);
            from_inside(&mut frame, model, glows);
            add_core(&mut frame, -eye, Quat::IDENTITY, class, team, self.seconds, 0.0, [0.0; 2], 0);
            std::mem::swap(&mut frame.world, &mut frame.near);
            add_rooms(&mut frame, -eye, Quat::IDENTITY, model, Some(Inside::shown(model, eye, ground)), 0.0);
            add_parked(&mut frame, -eye, Quat::IDENTITY, model, true);
            std::mem::swap(&mut frame.world, &mut frame.near);
            return frame;
        }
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
                    add_ship(&mut frame, at, rot, Class::Frigate, team, 0.8, [0.0; 2], 0, &WHOLE);
                    add_guns(&mut frame, &Guns::new(Model::of(Class::Frigate, team)), at, rot, 0.0, [0.0; 2], &|_| false);
                }
            }
            std::mem::swap(&mut frame.world, &mut frame.near);
            if team > 1.5 && team < 7.5 {
                self.camera.fov = 1.05;
                self.add_cockpit(&mut frame, -EYE, Quat::IDENTITY, Team::Blue, [0.0; 2], broken, 0.0);
                std::mem::swap(&mut frame.world, &mut frame.near);
                return frame;
            }
            let model = model_shown(team);
            self.camera.fov = 1.1;
            at = -big_ship(model).bridge;
            add_ship(&mut frame, at, Quat::IDENTITY, model.class(), model.team(), 0.8, [0.0; 2], broken, &WHOLE);
            add_guns(&mut frame, &Guns::new(model), at, Quat::IDENTITY, 0.0, [0.0; 2], &|p| p.y > floor(model).y);
            hide_bridge(&mut frame, model);
            add_bridge(&mut frame, at, Quat::IDENTITY, model, if broken != 0 { 1.0 } else { 0.0 });
            std::mem::swap(&mut frame.world, &mut frame.near);
            return frame;
        }
        if stage >= 10.0 {
            let mother = team > 7.5;
            let class = if mother { Class::Mothership } else if team > 1.5 { Class::Fighter } else { Class::Frigate };
            let team = if team == 1.0 || team == 9.0 { Team::Red } else { Team::Blue };
            let state = NetState::new(&Body::default(), 0, [PART_LEVELS; PARTS], 0, 0, NO_TARGET, class, team, Pilot::Computer);
            let wreck = [Wreck::new(state, vec3(0.0, 0.0, 80.0), false, 0)];
            let mut pieces = Vec::new();
            chunks(&wreck, (stage - 10.0) * TICK_RATE as f32, &mut pieces);
            add_wreck(&mut frame, &Hulk::new(wreck[0], stage - 10.0), &pieces, None, 0.0, -at);
            return frame;
        }
        let zones = if stage >= 5.0 { std::array::from_fn(|i| ((i % SLICES) as f32 - (stage - 5.0) * 8.0).clamp(0.0, 7.0) as u8) } else { WHOLE };
        let stage = if stage >= 5.0 { 0.0 } else { stage };
        if team > 1.5 && team < 7.5 {
            // 2 to 4 for the patterns in blue, 5 to 7 in red.
            let own = if team > 4.5 { Team::Red } else { Team::Blue };
            add_ship(&mut frame, at, Quat::IDENTITY, Class::Fighter, own, 0.8, [0.0; 2], broken, &WHOLE);
            if let Some(ship) = frame.world.fighters.last_mut() {
                ship.hull[0] = 1.0 + (team - 2.0) % 3.0;
            }
            add_damage(&mut frame, at, Quat::IDENTITY, Class::Fighter, Team::Blue, broken, Vec3::FORWARD * 100.0);
            add_core(&mut frame, at, Quat::IDENTITY, Class::Fighter, Team::Blue, self.seconds, stage, [0.0; 2], broken);
            return frame;
        }
        let model = model_shown(team);
        let (class, team) = (model.class(), model.team());
        let trip = match stage {
            s if s <= 0.0 => None,
            s if s <= 1.0 => Some(Trip::Going(s, 4.0 * (1.0 - s))),
            s => Some(Trip::Out(s - 1.0)),
        };
        add_ship(&mut frame, at, Quat::IDENTITY, class, team, 0.8, [0.0; 2], broken, &zones);
        add_breaches(&mut frame, at, Quat::IDENTITY, model, &zones, Vec3::FORWARD * 30.0);
        add_damage(&mut frame, at, Quat::IDENTITY, class, team, broken, Vec3::FORWARD * 30.0);
        add_core(&mut frame, at, Quat::IDENTITY, class, team, self.seconds * 0.3, work_of(trip), [0.0; 2], broken);
        let mut guns = Guns::new(model);
        guns.broken = broken_guns(|p| broken & 1 << p == 0);
        if crate::mesh::concepts::wanted().is_none() {
            add_guns(&mut frame, &guns, at, Quat::IDENTITY, 0.0, [0.0; 2], &|_| false);
        }
        if let Some(trip) = trip {
            add_trip(&mut frame, at, model, trip, false);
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
            add_ship(&mut frame, inv(p), rot, class, team, 1.0, [0.0; 2], 0, &WHOLE);
            add_core(&mut frame, inv(p), rot, class, team, self.seconds * 0.3, 0.0, [0.0; 2], 0);
            if class.big() {
                add_guns(&mut frame, &Guns::new(Model::of(class, team)), inv(p), rot, 0.0, [0.0; 2], &|_| false);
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
        match self.film {
            Some(camera) => self.camera = camera,
            None => self.follow(battle, dt),
        }
        let filmed = self.film.is_some();
        let eye = self.camera.pos;
        let mut frame = Frame {
            hurt: if filmed { 0.0 } else { (1.0 - battle.since_im_hit * 2.5).clamp(0.0, 1.0) },
            seconds: self.seconds,
            ..Frame::default()
        };
        let mine = battle.my_id().filter(|_| !filmed);
        let journey = if filmed { Journey::NONE } else { battle.journey() };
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
                let hull = s.state.hull as f32 / 15.0;
                let hit = (1.0 - s.since_hit * 4.0).max(0.0);
                let alarm = hit.max(if hull < 0.34 { 0.6 } else { 0.0 });
                self.add_cockpit(&mut frame, s.pos - eye, s.rot, s.state.team, [1.0 - hull, hit], s.broken(), alarm);
                self.add_lamps(&mut frame, battle, s, s.pos - eye);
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
            let aboard = own && self.helm && self.cockpit;
            // From its rooms, nothing of the hull is seen: only what is outside.
            let below = aboard && self.walk.is_some_and(|w| w.below(s.state.model()));
            let glows = frame.world.glows.len();
            add_ship(&mut frame, at, s.rot, s.state.class, s.state.team, power, [damage, hit], broken, &s.state.zones);
            if below {
                from_inside(&mut frame, s.state.model(), glows);
            }
            if s.state.class.big() && !below && at.length() < 2500.0 * s.state.model().scale() {
                add_parked(&mut frame, at, s.rot, s.state.model(), false);
            }
            if let (Class::Fighter, Some(ship)) = (s.state.class, frame.world.fighters.last_mut()) {
                ship.hull[0] = pattern(id);
            }
            if aboard {
                let lost = parts(s.state.class, s.state.team).iter().enumerate().any(|(i, p)| p.kind == Kind::Bridge && broken & 1 << i != 0);
                if !below {
                    hide_bridge(&mut frame, s.state.model());
                }
                if !near {
                    std::mem::swap(&mut frame.world, &mut frame.near);
                }
                let alarm = if lost { 1.0 } else { hit * 0.5 };
                if self.walk.is_none_or(|w| w.eye.y > floor(s.state.model()).y - 5.0) {
                    add_bridge(&mut frame, at, s.rot, s.state.model(), alarm);
                }
                add_rooms(&mut frame, at, s.rot, s.state.model(), self.walk, hit * 0.5);
                if below {
                    add_parked(&mut frame, at, s.rot, s.state.model(), true);
                }
                if !near {
                    std::mem::swap(&mut frame.world, &mut frame.near);
                }
            }
            let holes = frame.holes.len();
            if !below && at.length() < if s.state.class.big() { 5000.0 * s.state.model().scale() } else { 900.0 } {
                add_damage(&mut frame, at, s.rot, s.state.class, s.state.team, broken, s.vel);
            }
            if s.state.class.big() && !below && at.length() < 6000.0 * s.state.model().scale() {
                add_breaches(&mut frame, at, s.rot, s.state.model(), &s.state.zones, s.vel);
            }
            let rushing = ((s.vel.length() - 500.0) / 1500.0).clamp(0.0, 1.0);
            let squeeze = if own { battle.squeeze.max(battle.warp.clamp(0.0, 1.0) * 0.5) } else { rushing };
            if s.state.class.big() {
                let trip = match s.state.fold {
                    Some(f) => {
                        let (t, left) = battle.drawn_in(&f);
                        Some(Trip::Going(t, left))
                    },
                    None => Some(Trip::Out(s.emerged)).filter(|_| s.emerged < 1.5),
                };
                add_core(&mut frame, at, s.rot, s.state.class, s.state.team, s.spin, work_of(trip), [damage, hit], broken);
                if let Some(trip) = trip.filter(|_| !near) {
                    add_trip(&mut frame, at, s.state.model(), trip, own);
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
            if !aboard && !near && (s.pos - eye).length() < 6000.0 * s.state.model().scale() {
                frame.shields[s.state.model() as usize].extend(s.impacts.iter().map(|i| {
                    let light = team_light(s.state.team);
                    ShipInstance {
                        place: arr(s.pos - eye, 1.0),
                        rot: [s.rot.x, s.rot.y, s.rot.z, s.rot.w],
                        tint: [light[0], light[1], light[2], 1.0 - i.age / i.life],
                        state: arr(i.at, i.size),
                        // Tells its size to the shader.
                        hull: [0.0, 0.0, 0.0, stern(s.state.model())],
                        ..Default::default()
                    }
                }));
            }
            if let Some(guns) = s.guns.as_ref().filter(|_| !below) {
                let roof = if aboard { floor(s.state.model()).y } else { f32::MAX };
                add_guns(&mut frame, guns, at, s.rot, battle.ticks(), [damage, hit], &|p| p.y > roof);
            }
            if near {
                std::mem::swap(&mut frame.world, &mut frame.near);
            }
        }
        if !filmed {
            self.add_displays(&mut frame, battle);
        }
        if gone {
            frame.holes = if self.cockpit { Vec::new() } else { own_hole };
            return frame;
        }
        for s in battle.ships.iter().flatten() {
            if let Some(fold) = s.state.fold {
                add_arrival(&mut frame, fold.place() - eye, s.state.model(), battle.opened(&fold));
            }
        }
        for (n, h) in battle.hulks.iter().enumerate() {
            let first = battle.chunks.partition_point(|c| c.wreck < n);
            let last = battle.chunks.partition_point(|c| c.wreck <= n);
            // Its guns stay as they were until its place is taken.
            let old = battle.ships.get(h.wreck.ship as usize).and_then(|s| s.as_ref()).filter(|s| s.state.life == h.wreck.state.life && !s.state.alive());
            add_wreck(&mut frame, h, &battle.chunks[first..last], old.and_then(|s| s.guns.as_deref()), battle.ticks(), eye);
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
        let velocity = battle.me().filter(|m| m.state.alive() && !filmed).map_or(Vec3::ZERO, |m| m.vel);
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

    /// The hands follow the controls, and the head the turns of the ship.
    fn move_body(&mut self, me: &Shown, dt: f32) {
        let h = &self.hands;
        let kick = if h.fire && me.works(Kind::Gun) { (self.seconds * 75.0).sin() * 0.05 } else { 0.0 };
        let push = if h.brake { -0.25 } else { h.throttle + if h.boost { 0.35 } else { 0.0 } };
        let wanted = [h.stick[0].clamp(-1.0, 1.0) + h.roll * 0.7, h.stick[1].clamp(-1.0, 1.0) + kick, push, h.roll];
        for (now, to) in self.held.iter_mut().zip(wanted) {
            *now += (to - *now) * (1.0 - (-16.0 * dt).exp());
        }
        let speed = (me.vel.length() / me.state.class.specs().speed).min(2.0);
        let lean = vec3(-self.held[0] * 0.018, -self.held[1].abs() * 0.008, if h.brake { 0.03 } else { -0.022 * (speed - 1.0).max(0.0) });
        self.head = self.head + (lean - self.head) * (1.0 - (-5.0 * dt).exp());
    }

    /// The player's fighter around them. The origin of the ship is at `at`.
    #[allow(clippy::too_many_arguments)]
    fn add_cockpit(&self, frame: &mut Frame, at: Vec3, rot: Quat, team: Team, state: [f32; 2], broken: u32, alarm: f32) {
        let light = team_light(team).map(|c| c * 0.8);
        let layer = &mut frame.world;
        layer.cockpit[0].push(ShipInstance {
            place: arr(at, 1.0),
            rot: [rot.x, rot.y, rot.z, rot.w],
            tint: [light[0], light[1], light[2], 0.8],
            state: [state[0], state[1], 0.0, broken as f32],
            ..Default::default()
        });
        let mut piece = |mesh: usize, place: Vec3, turn: Quat| {
            let r = rot * turn;
            layer.cockpit[mesh].push(ShipInstance {
                place: arr(at + rot.rotate(place), 1.0),
                rot: [r.x, r.y, r.z, r.w],
                tint: [light[0], light[1], light[2], -4.0 - alarm],
                state: arr(place, 0.0),
                ..Default::default()
            });
        };
        let (across, along) = (vec3(1.0, 0.0, 0.0), Vec3::FORWARD);
        piece(1, Vec3::ZERO, Quat::IDENTITY);
        piece(2, cockpit::STICK, Quat::from_axis_angle(along, -self.held[0] * 0.28) * Quat::from_axis_angle(across, self.held[1] * 0.26));
        piece(3, cockpit::THROTTLE, Quat::from_axis_angle(across, -0.30 + self.held[2] * 0.52));
        // The globe: rings that turn faster and faster when the hole works.
        let dead = parts(Class::Fighter, team).iter().enumerate().any(|(i, p)| p.kind == Kind::Drive && broken & 1 << i != 0);
        let work = if dead { 0.0 } else { 1.0 - frame.fold.mouth.min(1.0) };
        let turn = if dead { 0.4 } else { self.seconds * 0.9 + self.gone * 0.6 };
        let globe = at + rot.rotate(cockpit::ORB);
        for (size, axis) in [(0.036, vec3(0.0, 1.0, 0.0)), (0.026, vec3(1.0, 0.0, 0.0))] {
            let r = rot * Quat::from_axis_angle(axis, turn * (0.05 / size)) * Quat::from_axis_angle(vec3(0.6, 0.0, 0.8), 0.7);
            frame.world.rings.push(ShipInstance { place: arr(globe, size), rot: [r.x, r.y, r.z, r.w], tint: [light[0], light[1], light[2], 0.3 + work], state: [0.0, 0.0, 0.0, if dead { -1.0 } else { 0.0 }], ..Default::default() });
        }
        if !dead {
            let c = team_light(team).map(|c| (c + 0.15) * (0.7 + 2.5 * work));
            frame.world.glows.push(Glow { from: arr(globe, 0.022 + 0.02 * work), to: arr(globe, 0.0), color: [c[0], c[1], c[2], 0.0] });
        }
    }

    /// Warning lamps on the dashboard.
    fn add_lamps(&self, frame: &mut Frame, battle: &Battle, me: &Shown, at: Vec3) {
        let hunters = battle.hunters();
        let weak = |kind: Kind| me.parts_of(kind).fold(1.0, f32::min);
        let blink = |fast: bool| if (self.seconds * if fast { 9.0 } else { 3.0 }).sin() > 0.0 { 1.0 } else { 0.15 };
        // How pressing each is, 0 to 1.
        let state = |left: f32| if left < 0.34 { 1.0 } else if left < 0.67 { 0.5 } else { 0.0 };
        let levels = [
            if hunters.iter().any(|h| h.1) { 1.0 } else if hunters.is_empty() { 0.0 } else { 0.5 },
            if me.exposure > 0.6 { 1.0 } else if me.exposure > 0.1 { 0.5 } else { 0.0 },
            state(me.state.hull as f32 / 15.0),
            state(weak(Kind::Engine)),
            state(weak(Kind::Gun)),
            state(weak(Kind::Drive)),
        ];
        for (place, level) in cockpit::LAMPS.into_iter().zip(levels).filter(|(_, l)| *l > 0.0) {
            let p = at + me.rot.rotate(place + vec3(0.0, 0.008, -0.006));
            let c = if level > 0.75 { [5.0, 0.35, 0.15] } else { [3.6, 1.7, 0.2] }.map(|c| c * blink(level > 0.75));
            frame.world.glows.push(Glow { from: arr(p, 0.026), to: arr(p, 0.0), color: [c[0], c[1], c[2], 0.0] });
        }
    }

    /// The holograms: displays in the air around the player's seat, or beside their
    /// ship when they look at it from outside, then models of ships.
    fn add_displays(&self, frame: &mut Frame, battle: &Battle) {
        let Some(me) = battle.me().filter(|m| m.state.alive()) else { return };
        let target = battle.alive_target(self.target);
        let share = |s: &Shown| s.state.parts.map(|p| p as f32 / PART_LEVELS as f32);
        frame.systems = [share(me), target.map_or([1.0; PARTS], share)];
        let at = me.pos - self.camera.pos;
        // A pane in front of someone whose eyes are at `eye`.
        let mut hang = |what: Display, eye: Vec3, rot: Quat, [yaw, down, far, high]: [f32; 4], light: f32| {
            let turn = |k: f32| rot * Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), yaw * k) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), down * k);
            // Turned only partly towards the eyes, its lines stay level on the screen.
            let (to, r) = (turn(1.0), turn(0.12));
            let which = MODELS + Display::ALL.iter().position(|d| *d == what).unwrap_or(0);
            frame.holos[which].push(ShipInstance { place: arr(eye + to.rotate(Vec3::FORWARD * far), high), rot: [r.x, r.y, r.z, r.w], tint: [1.0, 1.0, 1.0, light], state: [0.0; 4], ..Default::default() });
        };
        let big = target.is_some_and(|t| t.state.class.big());
        if !self.cockpit {
            // Beside the ship, a little turned towards it.
            let far = 10.0;
            let half = (self.camera.fov * 0.5).tan() * far;
            let mut beside = |what: Display, x: f32, y: f32, high: f32| {
                let high = high * half;
                let wide = high * what.aspect();
                let place = vec3(x * (half * self.aspect - wide * 0.56 - 0.08 * half), y * (half - high * 0.5 - 0.05 * half), far);
                let turn = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), x * 0.22);
                let r = self.camera.rot * turn;
                let which = MODELS + Display::ALL.iter().position(|d| *d == what).unwrap_or(0);
                let place = self.camera.rot.rotate(place);
                frame.holos[which].push(ShipInstance { place: arr(place, high), rot: [r.x, r.y, r.z, r.w], tint: [1.0, 1.0, 1.0, 0.85], state: [0.0; 4], ..Default::default() });
            };
            beside(if self.helm { Display::Systems } else { Display::Own }, -1.0, -1.0, 0.56);
            beside(Display::Radar, 1.0, -1.0, 0.56);
            beside(Display::Squad, -1.0, 1.0, 0.52);
            if big {
                beside(Display::Target, 1.0, 1.0, 0.52);
            }
            beside(Display::Strip, 0.0, -1.0, 0.12);
            beside(Display::Banner, 0.0, 0.92, 0.20);
            return;
        }
        if !self.helm {
            let eye = at + me.rot.rotate(EYE);
            hang(Display::Banner, eye, me.rot, [0.0, -0.27, 0.95, 0.085], 1.0);
            hang(Display::Strip, eye, me.rot, [0.0, 0.088, 0.95, 0.066], 1.0);
            if big {
                hang(Display::Target, eye, me.rot, [0.41, -0.09, 0.95, 0.24], 0.8);
            }
            if let Some(t) = target {
                let size = if big { 0.075 / 165.0 / t.state.model().scale() } else { 0.055 / 8.6 };
                add_model(frame, t, 1, at + me.rot.rotate(cockpit::PROJECTOR + vec3(0.0, if big { 0.03 } else { 0.0 }, 0.0)), t.rot, size, 1.4);
            }
            return;
        }
        if self.walk.is_some_and(|w| w.below(me.state.model())) {
            return;
        }
        let ground = at + me.rot.rotate(floor(me.state.model()));
        let eye = ground + me.rot.rotate(bridge::EYE);
        hang(Display::Systems, eye, me.rot, [-0.54, 0.215, 2.2, 0.76], 0.9);
        hang(Display::Radar, eye, me.rot, [0.345, 0.225, 2.1, 0.62], 0.9);
        hang(Display::Squad, eye, me.rot, [0.655, 0.205, 2.4, 0.72], 0.9);
        hang(Display::Banner, eye, me.rot, [0.0, -0.36, 3.0, 0.32], 1.0);
        hang(Display::Strip, eye, me.rot, [0.0, 0.425, 2.2, 0.13], 0.9);
        if target.is_some() {
            hang(Display::Target, eye, me.rot, [0.52, -0.13, 2.1, 0.60], 0.8);
        }
        // Over the projector, the ship turns slowly, with the light that carries it.
        let table = ground + me.rot.rotate(vec3(0.0, bridge::FLOATS, bridge::TABLE));
        let turn = me.rot * Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), self.seconds * 0.22 + 1.1);
        add_model(frame, me, 0, table, turn, 0.72 / 165.0 / me.state.model().scale(), 1.0);
        let low = table - me.rot.rotate(vec3(0.0, 0.58, 0.0));
        frame.near.glows.push(Glow { from: arr(low, 0.55), to: arr(table, 0.0), color: [0.03, 0.11, 0.17, 0.0] });
    }

    fn follow(&mut self, battle: &Battle, dt: f32) {
        let Some(me) = battle.me() else { return };
        self.move_body(me, dt);
        if !me.state.alive() {
            self.watch_wreck(battle, dt);
            return;
        }
        self.farewell = None;
        let speed = (me.vel.length() / me.state.class.specs().speed).min(2.2);
        let squeeze = battle.squeeze;
        let (offset, k) = match (self.helm, self.cockpit) {
            (true, false) => (vec3(0.0, 118.0, -345.0) * me.state.model().scale(), 1.0),
            // On the bridge.
            (true, true) => (self.walk.map_or(big_ship(me.state.model()).bridge, |w| w.eye), 1.0),
            (false, true) => (EYE + self.head, 1.0),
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
        if let Some(gun) = self.gun {
            // Just behind the barrels and above them, or below under the hull.
            let m = mounts(me.state.model());
            let big = gun < HEAVY;
            let mount = if big { &m.heavy[gun] } else { &m.flak[gun - HEAVY] };
            let (pivot, up, back) = if big { (HEAVY_PIVOT, 10.0, 19.0) } else { (FLAK_PIVOT, 2.3, 5.0) };
            let (pivot, up) = (pivot * mount.size, up * mount.size);
            // Behind the last turret of a battery.
            let back = back * mount.size + if mount.row > 1 { 6.0 } else { 0.0 };
            let s = if mount.below { -1.0 } else { 1.0 };
            self.camera.pos = me.pos + me.rot.rotate(mount.pos + vec3(0.0, s * (pivot + up), 0.0)) - self.look.rotate(Vec3::FORWARD) * back;
        }
        let hit = (1.0 - battle.since_im_hit * 3.0).max(0.0) * if self.walk.is_some() { 0.5 } else { 1.0 };
        let folding = me.state.fold.map_or(0.0, |f| battle.drawn_in(&f).0);
        let wanted = if self.helm { hit * 0.8 + folding * folding * 1.6 } else { (speed - 1.05).max(0.0) * 0.9 + squeeze * 2.0 + hit * 2.5 };
        self.shake += (wanted - self.shake) * (1.0 - (-10.0 * dt).exp());
        let wave = |a: f32, b: f32| ((self.seconds * a).sin() + (self.seconds * b).sin()) * 0.0016 * self.shake;
        self.camera.rot = steady * Quat::from_scaled_axis(vec3(wave(61.0, 97.0), wave(53.0, 83.0), wave(41.0, 71.0)));
        // Heavy guns shoot far: their zoom is a real spyglass.
        self.camera.fov = if self.helm { 1.1 * (1.0 - (1.0 - self.zoom) * 1.8) } else { (1.05 + 0.12 * speed + 0.3 * squeeze) * self.zoom };
    }

    /// The player's ship is lost: the camera backs off and turns slowly around it.
    fn watch_wreck(&mut self, battle: &Battle, dt: f32) {
        let mine = battle.my_id();
        let Some(h) = battle.hulks.iter().rev().find(|h| Some(h.wreck.ship as usize) == mine) else { return };
        let big = h.wreck.state.class.big();
        let k = h.wreck.state.model().scale();
        let centre = h.wreck.whole(h.age).0;
        let (from, far) = self.farewell.unwrap_or_else(|| {
            let back = self.camera.pos - centre;
            let inside = back.length() < if big { 200.0 * k } else { 6.0 };
            let ahead = h.wreck.state.rotation().rotate(vec3(0.55, 0.38, -0.75));
            (if inside { ahead } else { back }.normalized_or(ahead), if inside && big { 420.0 * k } else { back.length() })
        });
        let goal = if big { 640.0 * k } else { 75.0 };
        let far = far + (goal - far) * (1.0 - (-0.9 * dt).exp());
        let from = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), 0.06 * dt).rotate(from);
        self.farewell = Some((from, far));
        let to = -from;
        let (yaw, pitch) = (to.x.atan2(to.z), -to.y.clamp(-1.0, 1.0).asin());
        self.camera.rot = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), yaw) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), pitch);
        self.camera.pos = centre + from * far;
        self.camera.fov = 1.05;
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
    let (big, model) = (class.big(), Model::of(class, team));
    let (at, radius) = if big { (at, big_ship(model).core * (1.0 + 1.1 * work)) } else { (at + rot.rotate(FIGHTER_CORE.at), FIGHTER_CORE.radius * (1.0 + 0.5 * work)) };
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
            ..Default::default()
        });
    };
    if !big {
        ring(0.62, Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), turn * 1.3) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), 1.2));
        return;
    }
    for (i, (size, faces, around)) in big_ship(model).rings.into_iter().enumerate() {
        let i = i as f32;
        ring(size, Quat::from_axis_angle(around, turn * (0.7 + 0.5 * i) + 0.9 * i) * facing(faces));
    }
    if dead {
        return;
    }
    let c = light.map(|c| (c + 0.1) * (0.08 + 0.35 * work));
    frame.world.glows.push(Glow { from: arr(at, 46.0 * model.scale()), to: arr(at, 0.0), color: [c[0], c[1], c[2], 0.0] });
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
fn add_trip(frame: &mut Frame, at: Vec3, model: Model, trip: Trip, mine: bool) {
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
    let radius = BUBBLE * model.scale() * size.max(0.05) + over * at.length() * 1.6;
    frame.bubbles.push(Bubble { at, radius, pinch: pinch.clamp(0.0, 0.97), glow, color: team_light(model.team()), ripple: false });
}

/// Around a frigate.
const BUBBLE: f32 = 235.0;

/// The place where a frigate will come out: space stirs there, without any hole.
fn add_arrival(frame: &mut Frame, at: Vec3, model: Model, open: f32) {
    let tremble = (frame.seconds * 7.0).sin() * 0.05 * open;
    let (color, big) = (team_light(model.team()), model.scale());
    frame.bubbles.push(Bubble { at, radius: BUBBLE * big * (0.25 + 0.75 * open), pinch: (0.45 * open + tremble).max(0.0), glow: 0.12 * open, color, ripple: false });
    let c = color.map(|c| (c + 0.1) * 0.12 * open);
    frame.world.glows.push(Glow { from: arr(at, (200.0 * open + 20.0) * big), to: arr(at, 0.0), color: [c[0], c[1], c[2], 0.0] });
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

/// A ship as a hologram, its parts lit by how they are. `which` is its place in
/// `Frame::systems`.
fn add_model(frame: &mut Frame, s: &Shown, which: usize, at: Vec3, rot: Quat, size: f32, light: f32) {
    let list = if s.state.class.big() { s.state.model() as usize } else { Model::ALL.len() };
    frame.holos[list].push(ShipInstance { place: arr(at, size), rot: [rot.x, rot.y, rot.z, rot.w], tint: [1.0, 1.0, 1.0, light], state: [which as f32, s.state.hull as f32 / 15.0, 0.0, 0.0], hull: hull_state(s.state.class, s.state.team, &s.state.zones, 1.0) });
    // Guns are too small to see: each is a spark.
    let blink = if (frame.seconds * 7.0).sin() > 0.0 { 1.0 } else { 0.2 };
    for (part, left) in parts(s.state.class, s.state.team).iter().zip(frame.systems[which]) {
        let wide = match part.kind {
            Kind::Heavy => 7.0,
            Kind::Flak => 3.6,
            _ => continue,
        } * size * s.state.model().scale();
        let c = if left <= 0.0 { [1.0 * blink, 0.06, 0.03] } else if left < 0.67 { [1.0, 0.5, 0.06] } else { [0.15, 0.7, 1.0] };
        let p = at + rot.rotate(part.pos * size);
        frame.near.glows.push(Glow { from: arr(p, wide * 1.6), to: arr(p, 0.0), color: [c[0] * light, c[1] * light, c[2] * light, 0.0] });
    }
}

/// The frigate added last leaves out what `add_bridge` replaces.
fn hide_bridge(frame: &mut Frame, model: Model) {
    if let Some(ship) = frame.world.frigates[model as usize].last_mut() {
        ship.place[3] = -1.0;
    }
}

/// The bridge around the player, for a frigate at `at`, and its crew at work.
/// `alarm` goes from 0 to 1.
fn add_bridge(frame: &mut Frame, at: Vec3, rot: Quat, model: Model, alarm: f32) {
    let light = team_light(model.team()).map(|c| c * 0.8);
    let origin = at + rot.rotate(floor(model));
    let t = frame.seconds;
    let mut put = |mesh: usize, place: Vec3, turn: Quat| {
        let r = rot * turn;
        frame.world.bridge[mesh].push(ShipInstance {
            place: arr(origin + rot.rotate(place), 1.0),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0], light[1], light[2], -1.0 - alarm],
            state: arr(place, 0.0),
            hull: [lamps::bridge_number(deck(model)) as f32, 0.0, 0.0, 0.0],
        });
    };
    frame.aboard = Some(Aboard { model, at, rot });
    put(0, Vec3::ZERO, Quat::IDENTITY);
    add_crew(&bridge::crew(), t, &mut put);
}

/// Sailors at work. `put` draws one of the meshes of the bridge, somewhere.
fn add_crew(crew: &[Sailor], t: f32, put: &mut dyn FnMut(usize, Vec3, Quat)) {
    let (across, upright) = (vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0));
    for (i, s) in crew.iter().enumerate() {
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

/// The last hull added is that of a player who is in its rooms.
fn from_inside(frame: &mut Frame, model: Model, glows: usize) {
    // Those of its engines, which are behind walls.
    frame.world.glows.truncate(glows);
    if let Some(hull) = frame.world.frigates[model as usize].last_mut() {
        hull.hull[2] = 1.2;
    }
}

/// The rooms of a frigate at `at`, for a player who is aboard, or only the doors of
/// the lift for one who sits on the bridge.
fn add_rooms(frame: &mut Frame, at: Vec3, rot: Quat, model: Model, walk: Option<Inside>, alarm: f32) {
    let light = team_light(model.team()).map(|c| c * 0.8);
    let (t, d) = (frame.seconds, deck(model));
    frame.aboard = Some(Aboard { model, at, rot });
    // The shadow of the player, who does not see their own body.
    let shade = std::cell::Cell::new(false);
    let put = |frame: &mut Frame, mesh: usize, place: Vec3, turn: Quat, size: f32| {
        let r = rot * turn;
        frame.world.bridge[mesh].push(ShipInstance {
            place: arr(at + rot.rotate(place), size),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0], light[1], light[2], -1.0 - alarm],
            // The last one tells it from the bridge, see `indoors`.
            state: arr(place, if mesh >= bridge::MESHES + rooms::VEIL { 2.0 } else { 1.0 }),
            // The corners of the rooms themselves say which one they belong to.
            hull: [if mesh == bridge::MESHES + model as usize { -1.0 } else { lamps::room_at(d, place) as f32 }, if shade.get() { 1.0 } else { 0.0 }, 0.0, 0.0],
        });
    };
    let mut put = |mesh: usize, place: Vec3, turn: Quat, size: f32| put(frame, mesh, place, turn, size);
    let upright = |a: f32| Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), a);
    use std::f32::consts::{FRAC_PI_2, PI};
    let mut doors = |place: Vec3, turn: f32, open: f32| {
        let along = upright(turn).rotate(vec3(1.0, 0.0, 0.0)) * (open * 1.16);
        put(bridge::MESHES + rooms::LEAF, place + along, upright(turn), 1.0);
        put(bridge::MESHES + rooms::LEAF, place - along, upright(turn + PI), 1.0);
    };
    let feet = walk.map(|w| w.eye - vec3(0.0, 1.68, 0.0));
    let near = |p: Vec3, from: f32| feet.map_or(0.0, |f| if (f.y - p.y).abs() < 1.5 { ((from - (f - p).length()) / 1.4).clamp(0.0, 1.0) } else { 0.0 });
    let lift = walk.map_or(MAIN, |w| w.lift);
    for stop in d.stops {
        let place = vec3(0.0, stop, d.shaft[1] + 0.12);
        // Only onto the lift, never into the empty shaft.
        let there = (1.0 - ((lift - stop).abs() - 0.02) / 0.25).clamp(0.0, 1.0);
        doors(place, 0.0, if walk.is_some_and(|w| w.still) { near(place, 4.4).min(there) } else { 0.0 });
    }
    // From the bridge, one must not see them through the windows.
    let Some(eye) = walk.filter(|w| w.below(model)).map(|w| w.eye) else {
        put(bridge::MESHES + rooms::CABIN, vec3(0.0, lift, (d.shaft[0] + d.shaft[1]) * 0.5), Quat::IDENTITY, 1.0);
        return;
    };
    if let Some(w) = walk.filter(|_| !d.stations.is_empty()) {
        for s in &d.stations {
            let place = s.at + vec3(0.0, 0.0, decks::CABIN + 0.12);
            let there = (1.0 - ((w.shuttle - s.at).length() - 0.02) / 0.25).clamp(0.0, 1.0);
            doors(place, 0.0, if w.waits { near(place, 4.4).min(there) } else { 0.0 });
        }
        // Its own doors, which travel with it.
        let place = w.shuttle + vec3(0.0, 0.0, decks::CABIN - 0.02);
        doors(place, 0.0, if w.waits { near(place, 4.4) } else { 0.0 });
    }
    for k in d.zones.iter().filter(|k| k.room == Room::Door) {
        let m = k.middle();
        let turn = if k.x[0][1] - k.x[0][0] < 1.5 { FRAC_PI_2 } else { 0.0 };
        doors(m, turn, near(m, 4.6));
    }
    put(bridge::MESHES + rooms::CABIN, vec3(0.0, lift, (d.shaft[0] + d.shaft[1]) * 0.5), Quat::IDENTITY, 1.0);
    if let Some(w) = walk.filter(|_| !d.stations.is_empty()) {
        put(bridge::MESHES + rooms::CABIN, w.shuttle, Quat::IDENTITY, 1.0);
    }
    put(bridge::MESHES + model as usize, Vec3::ZERO, Quat::IDENTITY, 1.0);
    put(bridge::MESHES + rooms::VEIL + model as usize, Vec3::ZERO, Quat::IDENTITY, 1.0);
    for p in d.props.iter().filter(|p| p.kind == decks::Kind::Rings) {
        let c = p.at + vec3(0.0, 2.55 * p.size, 0.0);
        put(bridge::MESHES + rooms::RING, c, upright(t * 0.7 / p.size.sqrt()), 1.75 * p.size);
        put(bridge::MESHES + rooms::RING, c, upright(-t * 1.1) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), t * 0.9 / p.size.sqrt()), 1.4 * p.size);
        put(bridge::MESHES + rooms::RING, c, Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), t * 1.6 / p.size.sqrt()), 1.05 * p.size);
    }
    let around = d.crew.iter().filter(|s| (s.at - eye).length() < 70.0 && (s.at.y - eye.y).abs() < 9.0);
    let around: Vec<Sailor> = around.copied().collect();
    add_crew(&around, t, &mut |mesh, place, turn| put(mesh, place, turn, 1.0));
    if let Some(w) = walk {
        shade.set(true);
        let (at, facing) = (w.eye - vec3(0.0, 1.68, 0.0), upright(w.turn));
        put(2, at, facing, 1.0);
        put(3, at + vec3(0.0, bridge::NECK[1], 0.0), facing, 1.0);
        for side in [-1.0, 1.0] {
            let swing = Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), (w.stride * 0.5).sin() * 0.5 * side);
            put(5, at + facing.rotate(vec3(side * 0.10, bridge::HIP, 0.0)), facing * swing, 1.0);
        }
    }
}

/// The fighters that wait in the hangars.
/// `inside` for a player who is in the rooms too.
fn add_parked(frame: &mut Frame, at: Vec3, rot: Quat, model: Model, inside: bool) {
    let light = team_light(model.team()).map(|c| c * 0.8);
    for (n, p) in deck(model).props.iter().filter(|p| p.kind == decks::Kind::Fighter).enumerate() {
        let r = rot * Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), p.turn as f32 * std::f32::consts::FRAC_PI_2);
        frame.world.fighters.push(ShipInstance {
            place: arr(at + rot.rotate(p.at + vec3(0.0, 2.0, 0.0)), 1.0),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0], light[1], light[2], 0.0],
            hull: [1.0 + (n % 3) as f32, if inside { lamps::room_at(deck(model), p.at) as f32 } else { 0.0 }, 0.0, 0.0],
            ..Default::default()
        });
    }
}

/// The turrets of a frigate at `at`, seen from the camera, with their recoil
/// and the flames of the small ones, `without` those at some places: the ones on
/// the roof of the bridge would hang into the room.
#[allow(clippy::too_many_arguments)]
fn add_guns(frame: &mut Frame, guns: &Guns, at: Vec3, rot: Quat, tick: f32, state: [f32; 2], without: &dyn Fn(Vec3) -> bool) {
    let light = team_light(guns.model.team());
    let part = |pos: Vec3, turn: Quat, broken: bool, size: f32| {
        let r = rot * turn;
        ShipInstance {
            place: arr(at + rot.rotate(pos), size),
            rot: [r.x, r.y, r.z, r.w],
            tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, 0.0],
            state: [state[0], state[1], 0.0, if broken { -1.0 } else { 0.0 }],
            ..Default::default()
        }
    };
    // 1 when the gun shoots, back to 0 after that many ticks.
    let kick = |fired: Option<u32>, ticks: f32| fired.map_or(0.0, |f| (1.0 - (tick - f as f32).max(0.0) / ticks).max(0.0));
    let place = |m: &Mount, spot: Vec3, t: &Turret, pivot: f32, back: f32, broken: bool| {
        // The barrels of a destroyed one hang down.
        let [house, barrels] = if broken { Turret { raise: -0.16, ..*t } } else { *t }.rotations(m);
        let to = barrels.rotate(Vec3::FORWARD);
        let foot = m.pos + spot;
        (part(foot, house, broken, m.size), part(foot + (house.rotate(vec3(0.0, pivot, 0.0)) - to * back) * m.size, barrels, broken, m.size), to)
    };
    let (far, k) = (at.length(), guns.model.scale());
    if far < 9000.0 * k.sqrt() {
        for (i, (g, m)) in guns.heavy.iter().zip(&mounts(guns.model).heavy).enumerate() {
            if without(m.pos) {
                continue;
            }
            for (n, spot) in m.spots().enumerate() {
                // One after the other.
                let back = kick(g.fired_at.map(|f| f + n as u32 * SALVO_STEP), 70.0).powi(2) * 4.0;
                let back = if g.fired_at.is_some_and(|f| tick < (f + n as u32 * SALVO_STEP) as f32) { 0.0 } else { back };
                let (house, barrels, _) = place(m, spot, &g.turret, HEAVY_PIVOT, back, guns.broken.0 & 1 << i != 0);
                frame.world.turrets[0].push(house);
                frame.world.turrets[1].push(barrels);
            }
        }
    }
    if far < 3500.0 * k.sqrt() {
        for (i, (g, m)) in guns.flak.iter().zip(&mounts(guns.model).flak).enumerate() {
            if without(m.pos) {
                continue;
            }
            for (n, spot) in m.spots().enumerate() {
                let heat = if m.row == 1 || g.last_spot(m) == n { kick(g.fired_at, 5.0) } else { 0.0 };
                let (house, barrels, to) = place(m, spot, &g.turret, FLAK_PIVOT, heat * 0.9, guns.broken.1 & 1 << i != 0);
                if heat > 0.0 {
                    let end = vec3(barrels.place[0], barrels.place[1], barrels.place[2]) + rot.rotate(to) * (5.8 * m.size);
                    let c = [5.0, 3.2, 1.4].map(|c| c * heat);
                    frame.world.glows.push(Glow { from: arr(end, 1.5 * m.size), to: arr(end + rot.rotate(to) * (4.0 * heat * m.size), 0.0), color: [c[0], c[1], c[2], 0.0] });
                }
                frame.world.turrets[2].push(house);
                frame.world.turrets[3].push(barrels);
            }
        }
    }
}

/// Flames out of the zones of a hull that are open.
fn add_breaches(frame: &mut Frame, at: Vec3, rot: Quat, model: Model, zones: &[u8; ZONES], vel: Vec3) {
    let wind = -vel * (1.0 / vel.length().max(30.0));
    let big = if model.mother() { 3.2 } else { 1.0 };
    for (i, &spot) in breaches(model).iter().enumerate().filter(|(i, _)| zones[*i] == 0) {
        let foot = at + rot.rotate(spot);
        for k in 0..4 {
            let age = (frame.seconds * 0.55 + k as f32 * 0.25 + i as f32 * 0.37).fract();
            let sway = vec3((i * 7 + k * 3) as f32, (i * 5 + k * 11) as f32, (i * 3 + k * 5) as f32);
            let from = foot + rot.rotate(vec3(sway.x.sin() * 2.0, sway.y.sin() * 3.0, sway.z.sin() * 12.0) * big) + wind * (34.0 * big * age);
            let heat = (1.0 - age).powi(2);
            let color = [1.9 * heat + 0.07 * (1.0 - age), 0.65 * heat + 0.06 * (1.0 - age), 0.15 * heat * heat + 0.06 * (1.0 - age), i as f32 * 3.0 + k as f32];
            frame.world.glows.push(Glow { from: arr(from, (3.5 + 8.0 * age) * big), to: arr(from, 1.0), color });
        }
    }
}

/// A point on the side of the hull in the middle of each zone.
fn breaches(model: Model) -> &'static [Vec3; ZONES] {
    static ALL: LazyLock<[[Vec3; ZONES]; 4]> = LazyLock::new(|| {
        Model::ALL.map(|model| {
            std::array::from_fn(|i| {
                let side = if i < SLICES { -1.0 } else { 1.0 };
                let z = stern(model) + ((i % SLICES) as f32 + 0.5) * model.length() / SLICES as f32;
                let from = vec3(side * model.span(), 3.0, z);
                let to = vec3(side * 0.5, 3.0, z);
                let hit = hull_blocks(model).iter().filter_map(|b| b.enter(from, to)).min_by(f32::total_cmp);
                from + (to - from) * hit.unwrap_or(0.93)
            })
        })
    });
    &ALL[model as usize]
}

/// A destroyed ship, still in one piece or not: `chunks` are its pieces, and `guns`
/// how its guns were.
fn add_wreck(frame: &mut Frame, h: &Hulk, chunks: &[Chunk], guns: Option<&Guns>, tick: f32, eye: Vec3) {
    let state = &h.wreck.state;
    let (class, team) = (state.class, state.team);
    let big = class.big();
    let broken = (0..parts(class, team).len()).filter(|i| state.parts[*i] == 0).fold(0, |all, i| all | 1 << i);
    let zones = h.zones();
    let model = Model::of(class, team);
    let k = if big { model.scale() } else { 1.0 };
    let spare = (big && guns.is_none()).then(|| Guns::new(model));
    let guns = guns.or(spare.as_ref());
    if !h.apart {
        let (at, rot) = h.wreck.whole(h.age);
        let at = at - eye;
        let left = 1.0 - h.age / h.wreck.burns().max(0.01);
        let flicker = if (frame.seconds * 23.0).sin() + (frame.seconds * 37.0).sin() > -0.2 { 0.9 } else { 0.1 };
        add_ship(frame, at, rot, class, team, flicker * left, [0.6 + 0.4 * (1.0 - left), 0.0], broken, &zones);
        add_damage(frame, at, rot, class, team, broken, state.velocity());
        add_core(frame, at, rot, class, team, h.age, if big { 1.0 - left } else { 0.0 }, [1.0, 0.0], broken);
        if let Some(guns) = guns.filter(|_| big) {
            add_guns(frame, guns, at, rot, tick, [0.5, 0.0], &|_| false);
        }
        if !big {
            // It trails fire.
            let back = state.velocity() * -0.10;
            frame.world.glows.push(Glow { from: arr(at, 2.4), to: arr(at + back, 0.0), color: [2.6 * flicker, 0.9 * flicker, 0.2, 0.0] });
        }
        return;
    }
    let since = (h.age - h.wreck.burns()).max(0.0);
    let reach = if big { 14_000.0 * k } else { 2500.0 };
    // Fires go out, and the metal cools down.
    let heat = 0.22 + 0.78 * (-since / if big { 25.0 } else { 6.0 }).exp();
    let light = team_light(team).map(|c| c * 0.8);
    for c in chunks {
        let (at, middle) = (c.at - eye, c.middle - eye);
        if middle.length() > reach {
            continue;
        }
        let piece = ShipInstance {
            place: arr(at, 1.0),
            rot: [c.rot.x, c.rot.y, c.rot.z, c.rot.w],
            tint: [light[0], light[1], light[2], heat],
            state: [0.8, 0.0, 0.0, broken as f32],
            hull: hull_state(class, team, &zones, 2.0),
        };
        frame.world.pieces.0[mesh_of(class, team, c.number)].push(piece);
        if let Some(guns) = guns.filter(|_| big) {
            add_guns(frame, guns, at, c.rot, tick, [0.8, 0.0], &|p| piece_of(class, team, p) != c.number);
        }
        // Flames where it was torn off, for a while.
        let burning = 1.0 - since / if big { 28.0 } else { 5.0 };
        if burning <= 0.0 || middle.length() > 6000.0 * k {
            continue;
        }
        let size = c.piece.radius * 0.22;
        for k in 0..6 {
            let own = k as f32 * 2.4 + c.number as f32;
            let age = (frame.seconds * 0.35 + own * 0.37).fract();
            let foot = vec3(own.sin() * 0.3, (own * 1.7).cos() * 0.2, if k % 2 == 0 { 0.55 } else { -0.55 }) * c.piece.radius;
            let from = c.rot.rotate(c.piece.middle + foot) + at + c.rot.rotate(foot * 0.5) * age;
            let fire = (1.0 - age).powi(2) * burning;
            let color = [2.4 * fire + 0.08 * burning, 0.85 * fire + 0.07 * burning, 0.2 * fire * fire + 0.07 * burning, own * 9.0];
            frame.world.glows.push(Glow { from: arr(from, size * (0.4 + 1.0 * age) * burning.sqrt()), to: arr(from, 1.0), color });
        }
    }
    // Plates that fly off in all directions.
    let centre = h.wreck.whole(h.age).0 - eye;
    let (count, spread, sizes) = if big { (46, 210.0 * k, (2.5 * k, 8.0 * k)) } else { (9, 34.0, (0.5, 1.4)) };
    if centre.length() > if big { 5000.0 * k } else { 900.0 } {
        return;
    }
    let mut rng = Rng::new(h.wreck.serial as u64 * 977 + class as u64);
    for _ in 0..count {
        let start = state.rotation().rotate(vec3(0.0, 0.0, rng.range(-1.0, 1.0) * class.specs().half_length));
        let way = rng.in_box(1.0) * rng.range(0.4, 1.0);
        let axis = rng.in_box(1.0).normalized_or(Vec3::FORWARD);
        let turn = Quat::from_scaled_axis(axis * (rng.range(0.2, 1.1) * since + rng.range(0.0, 6.0)));
        let at = centre + start + way * (spread * (1.0 - (-since / 3.5).exp()) + since * 0.15);
        let size = rng.range(sizes.0, sizes.1);
        let tint = [light[0], light[1], light[2], heat];
        frame.world.pieces.0[PLATE].push(ShipInstance { place: arr(at, size), rot: [turn.x, turn.y, turn.z, turn.w], tint, state: [0.5, 0.0, 0.0, 0.0], ..Default::default() });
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
fn add_ship(frame: &mut Frame, at: Vec3, rot: Quat, class: Class, team: Team, power: f32, state: [f32; 2], broken: u32, zones: &[u8; ZONES]) {
    let light = team_light(team);
    let all = || parts(class, team).iter().enumerate();
    let works = |i: usize| broken & 1 << i == 0;
    let lit = class.big() && all().any(|(i, p)| p.kind == Kind::Drive && works(i));
    let ship = ShipInstance {
        place: arr(at, 1.0),
        rot: [rot.x, rot.y, rot.z, rot.w],
        tint: [light[0] * 0.8, light[1] * 0.8, light[2] * 0.8, power],
        state: [state[0], state[1], if lit { 0.12 } else { 0.0 }, broken as f32],
        hull: hull_state(class, team, zones, 1.0),
    };
    let engines: &[(Vec3, f32)] = match class {
        Class::Fighter => &[(vec3(-1.9, 0.15, -6.0), 1.0), (vec3(1.9, 0.15, -6.0), 1.0)],
        _ => &big_ship(Model::of(class, team)).engines,
    };
    match class {
        Class::Fighter => frame.world.fighters.push(ship),
        _ => frame.world.frigates[Model::of(class, team) as usize].push(ship),
    }
    let back = rot.rotate(vec3(0.0, 0.0, -1.0));
    // In the same order as the parts.
    let running = all().filter(|(_, p)| p.kind == Kind::Engine).map(|(i, _)| works(i));
    for (&(p, size), _) in engines.iter().zip(running).filter(|e| e.1) {
        let from = at + rot.rotate(p);
        let c = light.map(|c| (c + 0.1) * (0.2 + 2.2 * power));
        frame.world.glows.push(Glow {
            from: arr(from, size * 0.9),
            to: arr(from + back * (size * (0.5 + 5.0 * power * if class == Class::Mothership { 0.55 } else { 1.0 })), 0.0),
            color: [c[0], c[1], c[2], 0.0],
        });
    }
}
