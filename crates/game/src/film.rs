//! Films scenes for a trailer, one picture after the other and as slowly as the
//! computer needs. Each scene is a real battle, with the ships put where the camera
//! wants them. Built only with `--features film`:
//!
//! `FILM=scene,first second,last second,frames per second OUT=file.mp4 space-battle`
//!
//! `STILLS=1` saves pictures instead: one per second, as `file-N.png`. Next to the
//! film, `file.mp4.txt` tells which sounds are heard and when.

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Child, Command, Stdio};

use battle_core::protocol::{InputQueue, Own};
use battle_core::server::Replicator;
use battle_core::sim::{FOLD_TICKS, Flight as Style, Ship, Team, World};
use battle_core::state::pack_dir;
use session::link::HostEvent;

use super::*;
use battle_core::math::{Quat, vec3};
use mesh::bridge;
use render::Camera;
use sound::heard;

const UP: Vec3 = vec3(0.0, 1.0, 0.0);
/// Where the planet is in the sky, more or less.
const PLANET: Vec3 = vec3(-0.62, -0.30, 0.72);

pub fn wanted() -> bool {
    std::env::var("FILM").is_ok()
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    /// A camera that belongs to nobody.
    Free,
    Cockpit,
    /// Seated on the bridge.
    Seat,
    /// Walking there.
    Walk,
}

struct Scenery {
    name: String,
    world: World,
    /// The player's ship.
    me: usize,
    replicator: Replicator,
    inputs: InputQueue,
    link: Box<dyn HostLink>,
    battle: Battle,
    /// Seconds since the scene starts; negative while it gets ready.
    t: f32,
    /// What the camera follows, smoothed.
    held: Option<(Vec3, Quat)>,
    /// The fighter to follow, chosen when the scene starts.
    hero: Option<usize>,
    /// The wingmen have been put beside the player.
    gathered: bool,
}

/// Turns something to face this way, its top as high as possible.
fn towards(dir: Vec3) -> Quat {
    let d = dir.normalized_or(Vec3::FORWARD);
    Quat::from_axis_angle(UP, d.x.atan2(d.z)) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), -d.y.clamp(-1.0, 1.0).asin())
}

fn look(from: Vec3, at: Vec3, fov: f32) -> Camera {
    Camera { pos: from, rot: towards(at - from), fov }
}

fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// Starts and ends slowly.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn put(s: &mut Ship, pos: Vec3, dir: Vec3) {
    let rot = towards(dir);
    s.body = Body { pos, rot, vel: rot.rotate(Vec3::FORWARD) * s.class.specs().speed * 0.8, ..Body::default() };
}

/// Fills a box with the fighters of both teams, some already on others' tails.
fn crowd(ships: &mut [Ship], but: usize, at: Vec3, half: Vec3, seed: u64) {
    let mut rng = battle_core::math::Rng::new(seed);
    for (_, s) in ships.iter_mut().enumerate().filter(|(i, s)| *i != but && s.class == Class::Fighter) {
        let side = if s.team == Team::Blue { -0.35 } else { 0.35 };
        let mut within = |h: f32| rng.range(-h, h);
        let place = vec3(within(half.x) + side * half.x, within(half.y), within(half.z));
        let dir = vec3(-side * 2.0 + within(0.6), within(0.25), within(1.0));
        put(s, at + place, dir);
    }
}

impl Scenery {
    fn new(name: &str) -> Scenery {
        // Frigates, fighters, seconds before the camera turns, and which battle.
        let (frigates, fighters, before, seed) = match name {
            "calme" => (2, 10, 1.0, 4),
            "pont" | "siege" => (4, 130, 5.0, 7),
            "bataille" => (6, 190, 6.0, 7),
            "escadron" => (2, 24, 4.0, 4),
            "cockpit" => (2, 60, 3.5, 11),
            "melee" => (4, 120, 13.0, 21),
            "dca" => (2, 60, 4.0, 5),
            "artillerie" | "bouclier" => (2, 40, 5.0, 9),
            "saut" => (2, 14, 1.0, 4),
            "traversee" => (4, 130, 4.0, 7),
            "arrivee" => (4, 120, 6.0, 31),
            "titre" => (2, 10, 0.5, 4),
            "fin" => (4, 90, 5.0, 13),
            _ => panic!("no scene {name}"),
        };
        let mut world = World::new(0, frigates, fighters, seed);
        let me = world.take_ship(Team::Blue).expect("no ship");
        // Nobody leaves the scene by surprise.
        world.ships.iter_mut().filter(|s| s.class == Class::Frigate).for_each(|s| s.fold_ready = u32::MAX);
        let (mut host, own) = memory();
        host.poll();
        let mut s = Scenery {
            name: name.into(),
            world,
            me,
            replicator: Replicator::new(60_000, 1),
            inputs: InputQueue::default(),
            link: Box::new(host),
            battle: Battle::new(Box::new(own)),
            t: -before,
            held: None,
            hero: None,
            gathered: false,
        };
        s.prepare();
        s
    }

    fn frigate(&self, team: Team, n: usize) -> usize {
        (0..self.world.ships.len()).filter(|&i| self.world.ships[i].class == Class::Frigate && self.world.ships[i].team == team).nth(n).expect("no frigate")
    }

    fn prepare(&mut self) {
        let (blue, red) = (self.frigate(Team::Blue, 0), self.frigate(Team::Red, 0));
        let me = self.me;
        let ships = &mut self.world.ships;
        match self.name.as_str() {
            "calme" | "saut" => {
                put(&mut ships[red], vec3(9000.0, 3000.0, -12000.0), Vec3::FORWARD);
                let course = vec3(0.76, 0.0, 0.65);
                put(&mut ships[blue], Vec3::ZERO, course);
                let start = if self.name == "calme" { course * -900.0 + vec3(60.0, 105.0, -120.0) } else { course * -160.0 + vec3(-160.0, 40.0, 190.0) };
                put(&mut ships[me], start, course);
                // The enemy is somewhere else.
                for (k, s) in ships.iter_mut().enumerate().filter(|(_, s)| s.class == Class::Fighter && s.team == Team::Red) {
                    put(s, vec3(9000.0 + k as f32 * 60.0, 3000.0, -12000.0), Vec3::FORWARD);
                }
            }
            "escadron" => {
                put(&mut ships[red], vec3(9000.0, 3000.0, -12000.0), Vec3::FORWARD);
                put(&mut ships[blue], vec3(-700.0, -220.0, 900.0), vec3(0.8, 0.0, 0.6));
                put(&mut ships[me], Vec3::ZERO, vec3(0.45, 0.02, 0.9));
                for (k, s) in ships.iter_mut().enumerate().filter(|(_, s)| s.class == Class::Fighter && s.team == Team::Red) {
                    put(s, vec3(9000.0 + k as f32 * 60.0, 3000.0, -12000.0), Vec3::FORWARD);
                }
            }
            "arrivee" => {
                let course = towards(vec3(0.76, 0.0, 0.65));
                put(&mut ships[red], course.rotate(vec3(-900.0, -60.0, 900.0)), course.rotate(vec3(0.6, 0.0, -0.7)));
                crowd(ships, me, course.rotate(vec3(-420.0, 60.0, 420.0)), vec3(520.0, 200.0, 260.0), 3);
            }
            "pont" | "siege" | "traversee" => {
                let ahead = towards(vec3(-0.25, 0.0, 0.97));
                put(&mut ships[blue], Vec3::ZERO, ahead.rotate(Vec3::FORWARD));
                put(&mut ships[me], vec3(0.0, 200.0, 0.0), ahead.rotate(Vec3::FORWARD));
                put(&mut ships[red], ahead.rotate(vec3(-420.0, 150.0, 1500.0)), ahead.rotate(vec3(0.95, 0.0, -0.3)));
                crowd(ships, me, ahead.rotate(vec3(60.0, 160.0, 900.0)), vec3(620.0, 170.0, 420.0), 3);
            }
            "bataille" => {
                let ahead = towards(vec3(PLANET.x, 0.0, PLANET.z));
                let mut n = [0.0f32; 2];
                for s in ships.iter_mut().filter(|s| s.class == Class::Frigate) {
                    let k = &mut n[s.team as usize];
                    let side = if s.team == Team::Blue { -1.0 } else { 1.0 };
                    let at = vec3(side * (430.0 + 130.0 * *k), [0.0, 170.0, -190.0][*k as usize], 500.0 * *k - 150.0);
                    put(s, ahead.rotate(at), ahead.rotate(vec3(-side * 0.5, 0.0, 0.86)));
                    *k += 1.0;
                }
                put(&mut ships[me], vec3(0.0, 2500.0, -2500.0), Vec3::FORWARD);
                crowd(ships, me, ahead.rotate(vec3(0.0, 60.0, 250.0)), vec3(500.0, 260.0, 650.0), 5);
            }
            "cockpit" => {
                put(&mut ships[red], vec3(9000.0, 3000.0, -9000.0), Vec3::FORWARD);
                put(&mut ships[blue], vec3(-9000.0, 3000.0, -9000.0), Vec3::FORWARD);
                let ahead = towards(vec3(-0.15, 0.0, 0.98));
                crowd(ships, me, ahead.rotate(vec3(0.0, 30.0, 1050.0)), vec3(300.0, 120.0, 260.0), 11);
                put(&mut ships[me], Vec3::ZERO, ahead.rotate(Vec3::FORWARD));
            }
            "artillerie" | "bouclier" => {
                put(&mut ships[blue], Vec3::ZERO, vec3(-0.35, 0.0, 0.94));
                put(&mut ships[red], vec3(-900.0, 60.0, 1500.0), vec3(0.9, 0.0, -0.45));
                put(&mut ships[me], vec3(0.0, 1500.0, -2500.0), Vec3::FORWARD);
            }
            "fin" => {
                put(&mut ships[blue], vec3(700.0, -60.0, -900.0), vec3(-0.45, 0.0, 0.9));
                put(&mut ships[red], Vec3::ZERO, vec3(0.78, 0.0, 0.62));
                put(&mut ships[me], vec3(300.0, 1500.0, -2500.0), Vec3::FORWARD);
            }
            "dca" => {
                put(&mut ships[blue], Vec3::ZERO, vec3(0.76, 0.0, 0.65));
                put(&mut ships[red], vec3(9000.0, 3000.0, -9000.0), Vec3::FORWARD);
                put(&mut ships[me], vec3(0.0, 1500.0, -2500.0), Vec3::FORWARD);
                let mut k = 0.0;
                for s in ships.iter_mut().filter(|s| s.class == Class::Fighter && s.team == Team::Red) {
                    let from = towards(vec3(0.76, 0.0, 0.65)).rotate(vec3(-300.0 + (k * 173.0) % 620.0, 120.0 + (k * 97.0) % 330.0, 750.0 + (k * 71.0) % 800.0));
                    put(s, from, vec3(0.0, 90.0, 0.0) - from);
                    k += 1.0;
                }
            }
            _ => {}
        }
        if self.name == "arrivee" {
            // In the middle of the others.
            put(&mut ships[blue], vec3(500.0, -400.0, -5200.0), vec3(0.76, 0.0, 0.65));
            put(&mut ships[me], vec3(500.0, -200.0, -5200.0), vec3(0.76, 0.0, 0.65));
        }
    }

    /// Before each tick: keeps the ships where the scene needs them.
    fn direct(&mut self) {
        let (blue, red) = (self.frigate(Team::Blue, 0), self.frigate(Team::Red, 0));
        let (t, tick) = (self.t, self.world.tick);
        let ships = &mut self.world.ships;
        match self.name.as_str() {
            "pont" | "siege" | "traversee" => {
                ships[blue].god = true;
                if ships[blue].fold_ready == u32::MAX {
                    ships[blue].fold_ready = 0;
                }
            }
            "escadron" | "cockpit" if !self.gathered => {
                let lead = ships[self.me].body;
                let mut n = 0;
                for s in ships.iter_mut().filter(|s| s.leader == self.me as u16 && s.class == Class::Fighter) {
                    let side = if s.slot % 2 == 0 { -1.0 } else { 1.0 };
                    let row = 1.0 + (s.slot / 2) as f32;
                    s.body = Body { pos: lead.pos + lead.rot.rotate(vec3(side * 28.0 * row, 0.0, -20.0 * row)), ..lead };
                    n += 1;
                }
                self.gathered = n == 4;
            }
            "artillerie" => {
                ships[blue].shield = 4000.0;
                ships[red].hull = 6000.0;
            }
            "bouclier" => {
                ships[red].shield = ships[red].shield.max(2500.0);
                ships[blue].hull = 6000.0;
            }
            "dca" => ships[blue].shield = 4000.0,
            "saut" if ships[blue].fold.is_none() && ships[blue].fold_ready == u32::MAX && t >= 0.4 => {
                let to = ships[blue].body.pos + vec3(0.76, 0.0, 0.65) * 7000.0;
                ships[blue].fold = Some((to, tick + FOLD_TICKS));
                ships[blue].fold_ready = u32::MAX - 1;
            }
            "arrivee" if ships[blue].fold_ready == u32::MAX && t >= -5.8 => {
                ships[blue].fold = Some((vec3(0.0, 0.0, 0.0), tick + FOLD_TICKS));
                ships[blue].fold_ready = u32::MAX - 1;
            }
            "fin" => {
                let s = &mut ships[red];
                s.shield = 0.0;
                if t < 0.0 {
                    s.hull = 2600.0;
                    // Some of it is already gone.
                    for k in [1, 4, 7, 12, 15] {
                        s.parts[k] = 0.0;
                    }
                } else if t < 3.4 {
                    s.hull = s.hull.max(300.0);
                } else {
                    s.hull = s.hull.min(1.0);
                }
                ships[blue].hull = 6000.0;
            }
            _ => {}
        }
        if self.name != "cockpit" {
            self.world.ships[self.me].hull = self.world.ships[self.me].class.specs().hull;
        }
        self.world.ships[self.me].god = true;
    }

    fn view(&self) -> View {
        match self.name.as_str() {
            "cockpit" => View::Cockpit,
            "pont" => View::Walk,
            "siege" | "traversee" => View::Seat,
            _ => View::Free,
        }
    }

    /// Two brackets around a ship to follow, chosen once.
    fn camera(&mut self, dt: f32) -> Option<Camera> {
        if self.t < 0.0 {
            return None;
        }
        let (blue, red) = (self.frigate(Team::Blue, 0), self.frigate(Team::Red, 0));
        let (b, ships) = (&self.battle, &self.world.ships);
        let at = |i: usize| b.ships.get(i).and_then(|s| s.as_ref()).map_or((ships[i].body.pos, ships[i].body.rot), |s| (s.pos, s.rot));
        let t = self.t;
        let planet = PLANET.normalized_or(Vec3::FORWARD);
        Some(match self.name.as_str() {
            "calme" => {
                let (pos, rot) = at(blue);
                let side = vec3(planet.x, 0.0, planet.z).normalized_or(Vec3::FORWARD);
                // It slides along the hull, from the bow to the stern, then lets it go.
                let along = rot.rotate(Vec3::FORWARD);
                let k = ease(t / 8.0);
                let from = pos - side * (190.0 + 190.0 * k) + UP * (34.0 + 45.0 * k) + along * (175.0 - 260.0 * k);
                look(from, pos + along * (70.0 - 60.0 * k) + UP * 2.0, 0.85)
            }
            "saut" => {
                let (pos, rot) = (vec3(0.0, 0.0, 0.0), towards(vec3(0.76, 0.0, 0.65)));
                let pos = pos + rot.rotate(Vec3::FORWARD) * 60.0;
                let k = ease(t / 5.0);
                look(pos + vec3(150.0, 95.0, -330.0) * (1.25 - 0.2 * k) + rot.rotate(Vec3::FORWARD) * 60.0, pos + rot.rotate(Vec3::FORWARD) * 70.0, 0.85)
            }
            "escadron" => {
                let (pos, rot) = at(self.me);
                let k = ease(t / 5.0);
                let off = mix(vec3(-46.0, 7.0, 62.0), vec3(30.0, 13.0, -58.0), k);
                look(pos + rot.rotate(off), pos + rot.rotate(vec3(0.0, 1.0, 4.0 - 20.0 * (1.0 - k))), 0.95)
            }
            "melee" => {
                // Behind a fighter that has an enemy in its sights.
                let good = |i: usize| {
                    let s = &self.world.ships[i];
                    let Some(p) = self.world.ships.get(s.input.target as usize) else { return f32::MAX };
                    let to = p.body.pos - s.body.pos;
                    let ahead = to.normalized_or(UP).dot(s.body.forward());
                    if s.hull <= 0.0 || s.leader != battle_core::sim::NO_TARGET || s.class != Class::Fighter || p.class != Class::Fighter || p.hull <= 0.0 || i == self.me { f32::MAX } else { (to.length() - 260.0).abs() + (1.0 - ahead) * 900.0 }
                };
                let mut who = self.hero;
                if who.is_none_or(|i| self.world.ships[i].hull <= 0.0) {
                    who = (0..self.world.ships.len()).filter(|&i| self.world.ships[i].team == Team::Blue).min_by(|&a, &b| good(a).total_cmp(&good(b)));
                    self.hero = who;
                    self.held = None;
                }
                let (pos, rot) = at(who?);
                let (_, r) = self.held.unwrap_or((pos, rot));
                let r = battle::blend(r, rot, 1.0 - (-3.5 * dt).exp());
                self.held = Some((pos, r));
                Camera { pos: pos + r.rotate(vec3(3.0, 6.5, -27.0)), rot: r * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), 0.06), fov: 1.05 }
            }
            "dca" => {
                let (pos, rot) = at(blue);
                let k = t / 4.0;
                look(pos + rot.rotate(vec3(-95.0 + 25.0 * k, 66.0, -150.0 + 40.0 * k)), pos + rot.rotate(vec3(0.0, 72.0, 170.0)), 0.95)
            }
            "artillerie" => {
                let (pos, rot) = at(blue);
                let k = ease(t / 4.0);
                look(pos + rot.rotate(vec3(58.0 - 12.0 * k, 52.0 - 6.0 * k, 5.0 + 14.0 * k)), pos + rot.rotate(vec3(-14.0, 14.0, 92.0)), 0.85)
            }
            "bouclier" => {
                let (pos, rot) = at(red);
                let k = ease(t / 4.0);
                look(pos + rot.rotate(vec3(150.0 - 30.0 * k, 70.0, 215.0 - 60.0 * k)), pos + rot.rotate(vec3(0.0, 4.0, 10.0)), 0.8)
            }
            "arrivee" => {
                let course = towards(vec3(0.76, 0.0, 0.65));
                let k = ease(t / 4.0);
                look(course.rotate(vec3(330.0 - 60.0 * k, 60.0, 330.0 + 90.0 * k)), course.rotate(vec3(0.0, 0.0, 60.0 + 240.0 * k)), 0.95)
            }
            "titre" => look(vec3(0.0, 12000.0, 0.0), vec3(0.0, 12000.0, 0.0) + towards(PLANET).rotate(vec3(0.42 - 0.008 * t, 0.30, 1.0)), 0.8),
            "bataille" => {
                let ahead = towards(vec3(PLANET.x, 0.0, PLANET.z));
                let k = t / 5.0;
                look(ahead.rotate(vec3(-330.0 + 260.0 * k, 190.0 - 60.0 * k, -900.0 + 260.0 * k)), ahead.rotate(vec3(0.0, 10.0, 300.0)), 0.95)
            }
            "fin" => {
                let (pos, rot) = at(red);
                let (pos, rot) = *self.held.get_or_insert((pos, rot));
                let k = ease(t / 7.0);
                look(pos + rot.rotate(vec3(330.0 + 170.0 * k, 60.0 + 30.0 * k, 70.0)), pos + rot.rotate(vec3(0.0, 5.0, 40.0)), 0.85)
            }
            _ => return None,
        })
    }

    /// One sixtieth of a second for everyone.
    fn tick(&mut self, controls: &mut Controls) {
        const DT: f32 = 1.0 / TICK_RATE as f32;
        self.t += DT;
        let input = self.input(controls);
        self.battle.update(DT, input);
        for event in self.link.poll() {
            if let HostEvent::Packet(_, bytes) = event {
                for (number, input) in self.replicator.receive(&bytes).into_iter().flatten() {
                    self.inputs.push(number, input);
                }
            }
        }
        let input = self.inputs.take();
        self.world.order(self.me, input);
        self.me = self.world.change_ship(self.me);
        self.direct();
        self.world.step();
        let mut states = Vec::new();
        self.world.net_states(&mut states);
        let own = Own::of(&self.world, self.me, self.inputs.done);
        self.link.send(0, self.replicator.build(self.world.tick, &states, &self.world.wrecks, &own));
    }

    fn input(&self, c: &mut Controls) -> Input {
        let Some(me) = self.battle.me() else { return Input::default() };
        let straight = Input { throttle: 200, flight: Style::Agile, ..Input::default() };
        let sight = me.rot.rotate(Vec3::FORWARD);
        c.pilot.look = me.rot;
        match self.view() {
            View::Free => straight,
            View::Cockpit => {
                c.leader.update(1.0 / 60.0, &self.battle.field(sight));
                // Another fighter, ahead if possible.
                if self.battle.alive_target(c.target).is_none() {
                    let cost = |s: &battle::Shown| (s.pos - me.pos).length() * (1.6 - (s.pos - me.pos).normalized_or(UP).dot(sight));
                    let prey = self.battle.living().filter(|(_, s)| s.state.team == Team::Red && s.state.class == Class::Fighter);
                    c.target = prey.min_by(|a, b| cost(a.1).total_cmp(&cost(b.1))).map_or(NO_TARGET, |p| p.0 as u16);
                }
                let flown = autopilot(&self.battle, c, self.world.tick);
                c.keys.fire = flown.fire;
                Input { squad: c.leader.orders(), ..flown }
            }
            View::Seat | View::Walk => {
                c.helm = true;
                c.pilot.helm = true;
                c.pilot.throttle = 0.8;
                c.target = self.battle.best_target(sight, &c.leader, c.target);
                // Turns slowly from side to side while it aims at an enemy frigate.
                let prey = self.battle.living().filter(|(_, s)| s.state.team == Team::Red && s.state.class == Class::Frigate);
                let near = prey.min_by(|a, b| (a.1.pos - me.pos).length().total_cmp(&(b.1.pos - me.pos).length()));
                let aim = near.map_or(sight, |(_, s)| lead(me.pos, s.pos, s.vel, battle_core::guns::SHELL_SPEED));
                let jump = self.name == "traversee" && self.t > -2.0;
                Input {
                    helm: true,
                    throttle: 200,
                    target: c.target,
                    fire: self.name == "siege",
                    gun: pack_dir(aim),
                    fold: jump.then(|| pack_place(me.pos + sight * 6000.0)),
                    ..Input::default()
                }
            }
        }
    }
}

struct Out {
    /// None to save pictures.
    film: Option<Child>,
    name: String,
    count: usize,
}

impl Out {
    fn new(name: String, size: (u32, u32), fps: u32) -> Out {
        let film = std::env::var("STILLS").is_err().then(|| {
            Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{}x{}", size.0, size.1), "-r", &fps.to_string(), "-i", "-"])
                .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "12", "-pix_fmt", "yuv420p", &name])
                .stdin(Stdio::piped())
                .spawn()
                .expect("no ffmpeg")
        });
        Out { film, name, count: 0 }
    }
    fn add(&mut self, picture: &[u8], size: (u32, u32)) {
        self.count += 1;
        match &mut self.film {
            Some(f) => f.stdin.as_mut().expect("closed").write_all(picture).expect("ffmpeg stopped"),
            None => {
                let mut one = Command::new("ffmpeg")
                    .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{}x{}", size.0, size.1), "-i", "-", "-frames:v", "1"])
                    .arg(format!("{}-{:02}.png", self.name, self.count))
                    .stdin(Stdio::piped())
                    .spawn()
                    .expect("no ffmpeg");
                one.stdin.take().expect("closed").write_all(picture).expect("ffmpeg stopped");
                one.wait().expect("ffmpeg stopped");
            }
        }
    }
    fn close(self) {
        if let Some(mut f) = self.film {
            drop(f.stdin.take());
            f.wait().expect("ffmpeg stopped");
        }
    }
}

pub fn shoot(app: &mut App) {
    let order = std::env::var("FILM").unwrap_or_default();
    let mut order = order.split(',');
    let name = order.next().unwrap_or("calme").to_owned();
    if name == "sons" {
        return save_sounds();
    }
    let mut number = |usual: f32| order.next().and_then(|n| n.parse().ok()).unwrap_or(usual);
    let (first, last, fps) = (number(0.0), number(4.0), number(60.0) as u32);
    let stills = std::env::var("STILLS").is_ok();
    let out = std::env::var("OUT").unwrap_or("film.mp4".into());
    let Some(screen) = &mut app.screen else { return };
    let size = screen.window.inner_size();
    let size = (size.width, size.height);
    screen.renderer.resize(size.0, size.1);
    let mut film = Out::new(out.clone(), size, fps);
    let mut set = Scenery::new(&name);
    let (mut c, scene) = (Controls::new(), &mut app.scene);
    let every = if stills { 60 } else { TICK_RATE / fps };
    let (mut heard_all, mut ticks) = (String::new(), 0);
    while set.t < last {
        set.tick(&mut c);
        ticks += 1;
        let camera = set.camera(1.0 / 60.0);
        let shown = set.t >= first && ticks % every == 0;
        let view = set.view();
        scene.film = camera;
        scene.cockpit = view != View::Free;
        scene.helm = matches!(view, View::Seat | View::Walk) && set.battle.at_helm();
        scene.aspect = size.0 as f32 / size.1 as f32;
        scene.target = c.target;
        scene.look = set.battle.me().map_or(Quat::IDENTITY, |m| m.rot);
        scene.walk = None;
        if view == View::Walk {
            let k = ease(set.t / 6.0);
            let place = vec3(1.1, bridge::EYE.y * 0.0 + 1.72, -0.9 + 5.2 * k);
            let up = crate::mesh::frigates::floor(set.battle.me().map_or(battle_core::parts::Model::Slim, |m| m.state.model()));
            scene.walk = Some(crate::walk::Inside { eye: up + place, lift: up.y, still: true });
            let turn = Quat::from_axis_angle(UP, -0.62 + 0.55 * k) * Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), 0.20 - 0.16 * k);
            scene.look = (scene.look * turn).normalized();
        }
        if view == View::Seat {
            let sway = (set.t * 0.5).sin() * 0.04;
            scene.look = (scene.look * Quat::from_axis_angle(UP, sway)).normalized();
        }
        scene.hands = Hands { stick: c.pilot.stick, roll: 0.0, throttle: 0.8, boost: false, brake: false, fire: c.keys.fire };
        let frame = scene.build(&set.battle, 1.0 / 60.0);
        for n in std::mem::take(&mut set.battle.noises) {
            if set.t >= first {
                let (cue, gain, pan) = heard(n, scene.camera.pos, scene.camera.rot, 1.0);
                if gain > 0.004 {
                    let _ = writeln!(heard_all, "{:.3} {cue:?} {gain:.4} {pan:.3}", set.t - first);
                }
            }
        }
        if !shown {
            continue;
        }
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0 as f32, size.1 as f32) / 1.4)),
            viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(1.4), ..Default::default() })].into_iter().collect(),
            ..Default::default()
        };
        let mut sheet = Vec::new();
        let out = screen.egui.run_ui(raw, |ui| {
            if set.battle.me().is_none() || view == View::Free || view == View::Walk {
                return;
            }
            let flight = Flight {
                battle: &set.battle,
                camera: &scene.camera,
                pilot: &c.pilot,
                target: c.target,
                leader: &c.leader,
                hint: false,
                helm: c.helm,
                reach: None,
                rush: None,
                walk: None,
                gun: None,
                god: false,
                camera_outside: false,
            };
            hud::flight(ui.ctx(), &flight);
            sheet = instruments::draw(ui.ctx(), &flight);
        });
        let ui = Ui {
            shapes: screen.egui.tessellate(out.shapes, out.pixels_per_point),
            sheet: screen.egui.tessellate(sheet, out.pixels_per_point),
            textures: out.textures_delta,
            pixels_per_point: out.pixels_per_point,
        };
        screen.renderer.draw(&scene.camera, &frame, ui);
        film.add(&screen.renderer.picture, size);
    }
    film.close();
    std::fs::write(format!("{out}.txt"), heard_all).expect("cannot write");
}

/// Writes every sound of the game as raw 32-bit samples.
fn save_sounds() {
    for (i, s) in sound::sounds().iter().enumerate() {
        let bytes: Vec<u8> = s.frames.iter().flat_map(|f| f.left.to_le_bytes()).collect();
        std::fs::write(format!("{}/{i}.f32", std::env::var("OUT").unwrap_or(".".into())), bytes).expect("cannot write");
    }
}
