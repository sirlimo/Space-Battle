//! The battle itself. Only the host runs this; clients see its results.

use crate::ai::{self, Brain};
use crate::math::{Quat, Rng, Vec3, vec3};
use crate::state::{MAX_SHIPS, NetState, Pilot, WORLD_HALF};

pub const TICK_RATE: u32 = 60;
pub const DT: f32 = 1.0 / TICK_RATE as f32;
pub const NO_TARGET: u16 = MAX_SHIPS as u16 - 1;

pub const SHOT_SPEED: f32 = 1200.0;
pub const RESPAWN_TICKS: u32 = 5 * TICK_RATE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Fighter = 0,
    Frigate = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Team {
    Blue = 0,
    Red = 1,
}

pub struct Specs {
    pub radius: f32,
    /// Half the length of the hull's axis; 0 for a sphere.
    pub half_length: f32,
    pub speed: f32,
    pub turn_rate: f32,
    pub hull: f32,
    pub engines: f32,
    pub weapons: f32,
    pub damage: f32,
    pub fire_ticks: u32,
    pub range: f32,
}

const FIGHTER: Specs = Specs {
    radius: 8.0,
    half_length: 0.0,
    speed: 180.0,
    turn_rate: 1.4,
    hull: 100.0,
    engines: 50.0,
    weapons: 50.0,
    damage: 12.0,
    fire_ticks: 12,
    range: 1500.0,
};
const FRIGATE: Specs = Specs {
    radius: 35.0,
    half_length: 130.0,
    speed: 40.0,
    turn_rate: 0.08,
    hull: 6000.0,
    engines: 1500.0,
    weapons: 1500.0,
    damage: 60.0,
    fire_ticks: 6,
    range: 3000.0,
};

impl Class {
    pub fn specs(self) -> &'static Specs {
        match self {
            Class::Fighter => &FIGHTER,
            Class::Frigate => &FRIGATE,
        }
    }
}

/// How a fighter answers its controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flight {
    /// Banks to turn, like a plane in air.
    Plane = 0,
    /// Turns the same in every direction and goes where it points.
    Flat = 1,
    /// Turns freely and keeps sliding until it is pushed another way.
    Weightless = 2,
    /// Turns tightly in every direction and goes where it points. Can brake
    /// hard, turn on the spot, then be thrown forwards.
    Agile = 3,
    /// Like `Agile`, but slides more and can also be pushed sideways.
    Mixed = 4,
}

impl Flight {
    pub const ALL: [Flight; 5] = [Flight::Plane, Flight::Flat, Flight::Weightless, Flight::Agile, Flight::Mixed];

    pub fn slides(self) -> bool {
        matches!(self, Flight::Weightless | Flight::Mixed)
    }
    pub fn brakes(self) -> bool {
        matches!(self, Flight::Agile | Flight::Mixed)
    }
}

/// Fighters flown by the computer that follow each player.
pub const SQUAD: usize = 4;

/// Enemies a player can lock at the same time.
pub const LOCKS: usize = 8;

/// What a player asks of one of their wingmen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Fly beside the leader, see `Squad::armed`.
    Formation,
    /// Go and destroy this ship.
    Attack(u16),
    /// Chase the enemies that come near the leader.
    Cover,
    /// Fight one enemy after another, each wingman its own.
    Engage,
}

/// What a player asks of their squad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Squad {
    /// In formation, shoot at the enemies ahead. Otherwise hold fire and
    /// dodge incoming shots.
    pub armed: bool,
    pub tasks: [Task; SQUAD],
    /// Enemies to shoot first; `NO_TARGET` marks an empty place.
    pub locks: [u16; LOCKS],
}

impl Default for Squad {
    fn default() -> Self {
        Squad { armed: true, tasks: [Task::Formation; SQUAD], locks: [NO_TARGET; LOCKS] }
    }
}

/// The guns of a fighter turn this far from its nose, in radians.
pub const AIM_CONE: f32 = 0.14;

/// What a pilot asks of their ship, human or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    pub pitch: i8,
    pub yaw: i8,
    pub roll: i8,
    pub throttle: u8,
    pub fire: bool,
    /// Full power: much faster, but the ship turns less well.
    pub boost: bool,
    pub flight: Flight,
    /// Where the guns point: right and up, as shares of `AIM_CONE`.
    pub aim: [i8; 2],
    /// Stops almost at once and turns faster; letting go throws the ship
    /// forwards. Only for the ways of flying that brake.
    pub brake: bool,
    /// Push to the right, up and forwards, where `Flight::slides`.
    pub slide: [i8; 3],
    pub target: u16,
    pub squad: Squad,
}

impl Default for Input {
    fn default() -> Self {
        Input {
            pitch: 0,
            yaw: 0,
            roll: 0,
            throttle: 0,
            fire: false,
            boost: false,
            flight: Flight::Plane,
            aim: [0; 2],
            brake: false,
            slide: [0; 3],
            target: NO_TARGET,
            squad: Squad::default(),
        }
    }
}

/// Position and movement of a ship.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub pos: Vec3,
    pub vel: Vec3,
    pub rot: Quat,
    /// Turn rate around the ship's own axes, in radians per second.
    pub spin: Vec3,
    /// Thrust gathered while braking, 0 to 1, spent once the brake is let go.
    pub charge: f32,
}

impl Default for Body {
    fn default() -> Self {
        Body { pos: Vec3::ZERO, vel: Vec3::ZERO, rot: Quat::IDENTITY, spin: Vec3::ZERO, charge: 0.0 }
    }
}

/// How many times faster a ship goes at full power.
pub const BOOST: f32 = 1.65;

fn stick(v: i8) -> f32 {
    v as f32 / 127.0
}

/// Share of its speed that a ship keeps with damaged engines.
fn health(engine_share: f32) -> f32 {
    0.35 + 0.65 * engine_share.clamp(0.0, 1.0)
}

/// Turn rate of an agile fighter, in radians per second.
pub fn agile_turn(brake: bool) -> f32 {
    if brake { 3.5 } else { 2.2 }
}

impl Body {
    pub fn forward(&self) -> Vec3 {
        self.rot.rotate(Vec3::FORWARD)
    }

    /// One tick of flight. The host runs this for every ship, and a player's
    /// machine for their own, so that the controls answer at once.
    pub fn fly(&mut self, class: Class, engine_share: f32, input: &Input) {
        if !input.flight.brakes() {
            self.charge = 0.0;
        }
        match (class, input.flight) {
            (Class::Fighter, Flight::Plane) => self.fly_plane(engine_share, input),
            (Class::Fighter, Flight::Weightless) => self.fly_weightless(engine_share, input),
            (Class::Fighter, Flight::Agile | Flight::Mixed) => self.fly_agile(engine_share, input),
            _ => self.fly_flat(class, engine_share, input),
        }
        self.rot = (self.rot * Quat::from_scaled_axis(self.spin * DT)).normalized();
        self.pos += self.vel * DT;
        for c in [&mut self.pos.x, &mut self.pos.y, &mut self.pos.z] {
            *c = c.clamp(-WORLD_HALF, WORLD_HALF);
        }
    }

    /// Direction of a shot from a fighter.
    pub fn shot_direction(&self, input: &Input) -> Vec3 {
        let [x, y] = input.aim.map(|v| stick(v) * AIM_CONE);
        self.rot.rotate(vec3(x, y, 1.0).normalized_or(Vec3::FORWARD))
    }

    fn turn_flat(&mut self, class: Class, input: &Input) {
        let wanted = vec3(stick(input.pitch), stick(input.yaw), stick(input.roll) * 2.2) * class.specs().turn_rate;
        self.spin += (wanted - self.spin) * 0.12;
    }

    fn slide_push(&self, input: &Input) -> Vec3 {
        let push = vec3(stick(input.slide[0]), stick(input.slide[1]), stick(input.slide[2]));
        self.rot.rotate(push * (1.0 / push.length().max(1.0)))
    }

    fn fly_weightless(&mut self, engine_share: f32, input: &Input) {
        self.turn_flat(Class::Fighter, input);
        // Left alone, it takes many seconds to stop: to turn back, one has to
        // push the other way.
        const DRAG: f32 = 0.08;
        let boost = if input.boost { BOOST } else { 1.0 };
        let power = health(engine_share) * boost;
        self.vel += self.slide_push(input) * (110.0 * power * DT);
        self.vel += self.vel * (-DRAG * DT);
        let (speed, most) = (self.vel.length(), FIGHTER.speed * 1.15 * power);
        if speed > most {
            self.vel = self.vel * (1.0 - (1.0 - most / speed) * 0.05);
        }
    }

    fn fly_agile(&mut self, engine_share: f32, input: &Input) {
        let turn = agile_turn(input.brake);
        let wanted = vec3(stick(input.pitch) * turn, stick(input.yaw) * turn, stick(input.roll) * 3.6);
        self.spin += (wanted - self.spin) * 0.17;

        let full = FIGHTER.speed * health(engine_share);
        if input.brake {
            self.charge = (self.charge + DT / 0.6).min(1.0);
            self.vel += (self.forward() * (full * 0.08) - self.vel) * 0.09;
            return;
        }
        if self.charge > 0.0 {
            // Thrown towards wherever the nose points by now.
            self.charge = (self.charge - DT / 0.45).max(0.0);
            self.vel += (self.forward() * (full * 2.3) - self.vel) * 0.11;
            return;
        }
        let boost = if input.boost { BOOST } else { 1.0 };
        // Hard turns cost speed, which also makes them shorter.
        let effort = 1.0 - 0.13 * self.spin.x.hypot(self.spin.y);
        let speed = full * boost * effort * input.throttle as f32 / 255.0;
        let hold = if input.flight == Flight::Mixed { 0.022 } else { 0.05 };
        self.vel += (self.forward() * speed - self.vel) * hold;
        self.vel += self.slide_push(input) * (170.0 * health(engine_share) * DT);
    }

    fn fly_flat(&mut self, class: Class, engine_share: f32, input: &Input) {
        let s = class.specs();
        self.turn_flat(class, input);
        let boost = if input.boost { BOOST } else { 1.0 };
        let speed = s.speed * health(engine_share) * boost * input.throttle as f32 / 255.0;
        self.vel += (self.forward() * speed - self.vel) * 0.03;
    }

    /// Flies like a plane in air: rolls fast, pulls up well, barely turns with
    /// the rudder, and a banked ship turns towards its lower wing.
    fn fly_plane(&mut self, engine_share: f32, input: &Input) {
        let forward = self.forward();
        let along = self.vel.dot(forward);
        let pace = along / FIGHTER.speed;
        // The controls bite best at medium speed.
        let grip = if pace < 0.7 { 0.6 + 0.4 * (pace / 0.7).max(0.0) } else { (1.0 - 0.45 * (pace - 0.7)).max(0.5) };
        // Pulling up is stronger than pushing down, as pilots bear it better.
        let pitch = stick(input.pitch) * if input.pitch < 0 { 1.7 } else { 0.95 };
        let lean = -self.rot.rotate(vec3(1.0, 0.0, 0.0)).y;
        let turn = self.rot.conjugate().rotate(vec3(0.0, lean * 0.4, 0.0));
        let wanted = vec3(pitch, stick(input.yaw) * 0.45, 0.0) * grip + turn + vec3(0.0, 0.0, stick(input.roll) * 3.4);
        self.spin.x += (wanted.x - self.spin.x) * 0.10;
        self.spin.y += (wanted.y - self.spin.y) * 0.10;
        self.spin.z += (wanted.z - self.spin.z) * 0.14;

        // A plane never stops, gains speed slowly and loses some in hard turns.
        let throttle = 0.35 + 0.65 * input.throttle as f32 / 255.0;
        let boost = if input.boost { BOOST } else { 1.0 };
        let effort = 1.0 - 0.14 * self.spin.x.abs();
        let speed = FIGHTER.speed * health(engine_share) * throttle * boost * effort;
        let gain = if input.boost { 0.028 } else { 0.014 };
        // It slides outwards a little before following its nose.
        let slide = self.vel - forward * along;
        self.vel += forward * ((speed - along) * gain) - slide * 0.06;
    }
}

pub struct Ship {
    pub class: Class,
    pub team: Team,
    pub human: bool,
    pub body: Body,
    pub hull: f32,
    pub engines: f32,
    pub weapons: f32,
    pub input: Input,
    pub life: u8,
    pub shots: u8,
    pub kills: u32,
    pub respawn_at: u32,
    /// The player whose squad this ship belongs to, or `NO_TARGET`.
    pub leader: u16,
    /// Its place in that squad, below `SQUAD`.
    pub slot: u8,
    ready_at: u32,
    pub(crate) brain: Brain,
}

impl Ship {
    pub fn engine_share(&self) -> f32 {
        self.engines / self.class.specs().engines
    }
}

pub(crate) struct Shot {
    pub(crate) pos: Vec3,
    pub(crate) vel: Vec3,
    dies_at: u32,
    owner: u16,
    pub(crate) team: Team,
    damage: f32,
}

pub struct World {
    pub tick: u32,
    pub ships: Vec<Ship>,
    /// Ships destroyed by each team.
    pub score: [u32; 2],
    shots: Vec<Shot>,
    grid: Grid,
    rng: Rng,
}

impl World {
    /// `humans` fighters flown by players, then `frigates` and `fighters`
    /// flown by the computer, split between the two teams.
    pub fn new(humans: usize, frigates: usize, fighters: usize, seed: u64) -> World {
        let total = humans + frigates + fighters;
        assert!(total < MAX_SHIPS, "at most {} ships", MAX_SHIPS - 1);
        let mut w = World {
            tick: 0,
            ships: Vec::with_capacity(total),
            score: [0; 2],
            shots: Vec::new(),
            grid: Grid::default(),
            rng: Rng::new(seed),
        };
        for i in 0..total {
            let class = if (humans..humans + frigates).contains(&i) { Class::Frigate } else { Class::Fighter };
            let mut ship = Ship {
                class,
                team: if i % 2 == 0 { Team::Blue } else { Team::Red },
                human: i < humans,
                body: Body::default(),
                hull: 0.0,
                engines: 0.0,
                weapons: 0.0,
                input: Input::default(),
                life: 0,
                shots: 0,
                kills: 0,
                respawn_at: 0,
                leader: NO_TARGET,
                slot: 0,
                ready_at: 0,
                brain: Brain::default(),
            };
            spawn(&mut ship, &mut w.rng);
            w.ships.push(ship);
        }
        (0..humans).for_each(|i| w.recruit(i));
        w
    }

    pub fn shots_in_flight(&self) -> usize {
        self.shots.len()
    }

    pub fn net_states(&self, out: &mut Vec<NetState>) {
        out.clear();
        out.extend(self.ships.iter().map(|s| {
            let sp = s.class.specs();
            // Anything not destroyed shows at least 1.
            let level = |v: f32, max: f32| if v <= 0.0 { 0 } else { ((v / max * 15.0).ceil() as u8).clamp(1, 15) };
            let hp = [level(s.hull, sp.hull), level(s.engines, sp.engines), level(s.weapons, sp.weapons)];
            let pilot = match (s.human, s.input.flight) {
                (true, _) => Pilot::Human,
                (false, Flight::Plane) => Pilot::Computer,
                (false, _) => Pilot::Wingman,
            };
            NetState::new(&s.body, hp, s.life, s.shots, s.input.target, s.class, s.team, pilot)
        }));
    }

    pub fn step(&mut self) {
        self.tick += 1;
        ai::think(&mut self.ships, &self.shots, self.tick);
        for i in 0..self.ships.len() {
            let ship = &mut self.ships[i];
            if ship.hull <= 0.0 {
                if self.tick >= ship.respawn_at {
                    ship.life = (ship.life + 1) & 3;
                    spawn(ship, &mut self.rng);
                    if ship.human {
                        self.recruit(i);
                    }
                }
                continue;
            }
            let engines = ship.engine_share();
            ship.body.fly(ship.class, engines, &ship.input);
            self.shoot(i);
        }
        self.crash_into_frigates();
        self.grid.build(&self.ships);
        self.move_shots();
    }

    /// Fills the empty places in a player's squad with the nearest fighters
    /// that follow nobody.
    fn recruit(&mut self, leader: usize) {
        let (team, pos) = (self.ships[leader].team, self.ships[leader].body.pos);
        for (slot, _) in self.squad(leader).into_iter().enumerate().filter(|(_, id)| *id == NO_TARGET) {
            let nearest = self
                .ships
                .iter_mut()
                .filter(|s| !s.human && s.class == Class::Fighter && s.team == team && s.leader == NO_TARGET && s.hull > 0.0)
                .min_by(|a, b| (a.body.pos - pos).length().total_cmp(&(b.body.pos - pos).length()));
            let Some(ship) = nearest else { return };
            (ship.leader, ship.slot) = (leader as u16, slot as u8);
        }
    }

    /// The ships of a player's squad; `NO_TARGET` marks an empty place.
    pub fn squad(&self, leader: usize) -> [u16; SQUAD] {
        let mut out = [NO_TARGET; SQUAD];
        for (i, s) in self.ships.iter().enumerate().filter(|(_, s)| s.leader == leader as u16) {
            out[s.slot as usize] = i as u16;
        }
        out
    }

    /// Gives a player a fresh fighter, taken over from the computer, and a
    /// squad. Other players' wingmen are only taken when nothing else is left.
    pub fn take_ship(&mut self, team: Team) -> Option<usize> {
        let free = |s: &Ship| !s.human && s.class == Class::Fighter && s.team == team;
        let (i, _) = self.ships.iter().enumerate().filter(|(_, s)| free(s)).min_by_key(|(_, s)| s.leader != NO_TARGET)?;
        let ship = &mut self.ships[i];
        ship.human = true;
        ship.input = Input::default();
        ship.leader = NO_TARGET;
        ship.kills = 0;
        ship.life = (ship.life + 1) & 3;
        spawn(ship, &mut self.rng);
        self.recruit(i);
        Some(i)
    }

    /// The computer flies the ship again, and its squad is dismissed.
    pub fn release_ship(&mut self, i: usize) {
        self.ships[i].human = false;
        self.ships[i].input = Input::default();
        for s in self.ships.iter_mut().filter(|s| s.leader == i as u16) {
            s.leader = NO_TARGET;
        }
    }

    fn crash_into_frigates(&mut self) {
        let hulls: Vec<(Vec3, Vec3)> = self
            .ships
            .iter()
            .filter(|s| s.class == Class::Frigate && s.hull > 0.0)
            .map(|s| (s.body.pos, s.body.forward() * FRIGATE.half_length))
            .collect();
        for ship in self.ships.iter_mut().filter(|s| s.class == Class::Fighter && s.hull > 0.0) {
            let p = ship.body.pos;
            if hulls.iter().any(|&(c, axis)| segment_gap(p, p, c - axis, c + axis).0 < FRIGATE.radius) {
                destroy(ship, self.tick);
            }
        }
    }

    fn shoot(&mut self, i: usize) {
        let ship = &self.ships[i];
        let sp = ship.class.specs();
        if !ship.input.fire || self.tick < ship.ready_at || ship.weapons <= 0.0 {
            return;
        }
        let dir = match ship.class {
            Class::Fighter => ship.body.shot_direction(&ship.input),
            // Turrets aim by themselves at the chosen target.
            Class::Frigate => {
                let Some(t) = self.ships.get(ship.input.target as usize).filter(|t| t.hull > 0.0) else { return };
                if (t.body.pos - ship.body.pos).length() > sp.range {
                    return;
                }
                let spread = self.rng.in_box(0.04);
                (ai::lead(ship.body.pos, t.body.pos, t.body.vel, SHOT_SPEED) + spread).normalized_or(Vec3::FORWARD)
            }
        };
        let ship = &mut self.ships[i];
        ship.ready_at = self.tick + sp.fire_ticks;
        ship.shots = (ship.shots + 1) & 15;
        self.shots.push(Shot {
            pos: ship.body.pos + dir * (sp.radius + 5.0),
            vel: dir * SHOT_SPEED,
            dies_at: self.tick + (sp.range / SHOT_SPEED * TICK_RATE as f32) as u32,
            owner: i as u16,
            team: ship.team,
            damage: sp.damage,
        });
    }

    fn move_shots(&mut self) {
        let tick = self.tick;
        let mut i = 0;
        while i < self.shots.len() {
            let shot = &mut self.shots[i];
            let from = shot.pos;
            let to = from + shot.vel * DT;
            shot.pos = to;
            let hit = self.grid.first_hit(&self.ships, from, to, shot.team);
            if let Some((target, at)) = hit {
                let (owner, damage) = (shot.owner as usize, shot.damage);
                if damage_ship(&mut self.ships[target], at, damage, tick) {
                    self.ships[owner].kills += 1;
                    self.score[self.ships[owner].team as usize] += 1;
                }
            }
            if hit.is_some() || tick >= self.shots[i].dies_at {
                self.shots.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
}

/// Hits at the back hurt the engines, hits on the sides the weapons, and
/// every hit hurts the hull. Returns true if the ship is destroyed.
fn damage_ship(ship: &mut Ship, at: Vec3, damage: f32, tick: u32) -> bool {
    let sp = ship.class.specs();
    let local = ship.body.rot.conjugate().rotate(at - ship.body.pos);
    let length = sp.half_length + sp.radius;
    if local.z < -0.4 * length {
        ship.engines = (ship.engines - damage).max(0.0);
    } else if local.x.abs() > 0.5 * sp.radius {
        ship.weapons = (ship.weapons - damage).max(0.0);
    }
    ship.hull -= damage;
    if ship.hull > 0.0 {
        return false;
    }
    destroy(ship, tick);
    true
}

fn destroy(ship: &mut Ship, tick: u32) {
    ship.hull = 0.0;
    ship.body.vel = Vec3::ZERO;
    ship.respawn_at = tick + RESPAWN_TICKS;
}

fn spawn(ship: &mut Ship, rng: &mut Rng) {
    let sp = ship.class.specs();
    let side = if ship.team == Team::Blue { -1.0 } else { 1.0 };
    let rot = if side < 0.0 { Quat::IDENTITY } else { Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), std::f32::consts::PI) };
    ship.body = Body {
        pos: rng.in_box(1200.0) + vec3(0.0, 0.0, side * 2500.0),
        vel: rot.rotate(Vec3::FORWARD) * sp.speed,
        rot,
        spin: Vec3::ZERO,
        charge: 0.0,
    };
    (ship.hull, ship.engines, ship.weapons) = (sp.hull, sp.engines, sp.weapons);
}

/// Spatial index: a shot is only tested against the fighters in its cell.
#[derive(Default)]
struct Grid {
    starts: Vec<u32>,
    items: Vec<u16>,
    big: Vec<u16>,
}

const CELL: f32 = 200.0;
const BUCKETS: usize = 4096;

fn cell(v: f32) -> i32 {
    (v / CELL).floor() as i32
}
fn bucket(x: i32, y: i32, z: i32) -> usize {
    let h = (x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663) ^ (z as u32).wrapping_mul(83_492_791);
    h as usize % BUCKETS
}

impl Grid {
    fn build(&mut self, ships: &[Ship]) {
        self.big.clear();
        self.starts.clear();
        self.starts.resize(BUCKETS + 1, 0);
        let of = |s: &Ship| bucket(cell(s.body.pos.x), cell(s.body.pos.y), cell(s.body.pos.z));
        for (i, s) in ships.iter().enumerate().filter(|(_, s)| s.hull > 0.0) {
            match s.class {
                Class::Frigate => self.big.push(i as u16),
                Class::Fighter => self.starts[of(s)] += 1,
            }
        }
        let mut sum = 0;
        for s in &mut self.starts {
            sum += *s;
            *s = sum;
        }
        self.items.clear();
        self.items.resize(sum as usize, 0);
        for (i, s) in ships.iter().enumerate().filter(|(_, s)| s.hull > 0.0 && s.class == Class::Fighter) {
            let b = of(s);
            self.starts[b] -= 1;
            self.items[self.starts[b] as usize] = i as u16;
        }
    }

    fn first_hit(&self, ships: &[Ship], from: Vec3, to: Vec3, team: Team) -> Option<(usize, Vec3)> {
        let mut best: Option<(f32, usize, Vec3)> = None;
        let mut test = |i: u16| {
            let s = &ships[i as usize];
            if s.team == team || s.hull <= 0.0 {
                return;
            }
            let sp = s.class.specs();
            let axis = s.body.forward() * sp.half_length;
            let (dist, t) = segment_gap(from, to, s.body.pos - axis, s.body.pos + axis);
            if dist <= sp.radius && best.is_none_or(|b| t < b.0) {
                best = Some((t, i as usize, from + (to - from) * t));
            }
        };
        self.big.iter().for_each(|&i| test(i));
        let r = FIGHTER.radius;
        let span = |a: f32, b: f32| cell(a.min(b) - r)..=cell(a.max(b) + r);
        for x in span(from.x, to.x) {
            for y in span(from.y, to.y) {
                for z in span(from.z, to.z) {
                    let b = bucket(x, y, z);
                    let (lo, hi) = (self.starts[b] as usize, self.starts[b + 1] as usize);
                    self.items[lo..hi].iter().for_each(|&i| test(i));
                }
            }
        }
        best.map(|(_, i, at)| (i, at))
    }
}

/// Smallest distance between two segments, and where it falls on the first (0..1).
pub fn segment_gap(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (f32, f32) {
    let (d1, d2, r) = (q1 - p1, q2 - p2, p1 - p2);
    let (a, e, f) = (d1.dot(d1), d2.dot(d2), d2.dot(r));
    let c = d1.dot(r);
    let (mut s, t);
    if a <= 1e-6 {
        s = 0.0;
        t = if e > 1e-6 { (f / e).clamp(0.0, 1.0) } else { 0.0 };
    } else if e <= 1e-6 {
        s = (-c / a).clamp(0.0, 1.0);
        t = 0.0;
    } else {
        let b = d1.dot(d2);
        let denom = a * e - b * b;
        s = if denom > 1e-6 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
        let raw = (b * s + f) / e;
        t = raw.clamp(0.0, 1.0);
        if raw != t {
            s = ((b * t - c) / a).clamp(0.0, 1.0);
        }
    }
    (((p1 + d1 * s) - (p2 + d2 * t)).length(), s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fighter_flies_like_a_plane() {
        let fly = |b: &mut Body, input: Input, ticks: u32| (0..ticks).for_each(|_| b.fly(Class::Fighter, 1.0, &input));
        let right_wing = |b: &Body| b.rot.rotate(vec3(1.0, 0.0, 0.0));
        let cruise = Input { throttle: 200, ..Input::default() };
        let mut b = Body::default();
        fly(&mut b, cruise, 120);
        assert!(b.forward().z > 0.999);

        // Rolling right lowers the right wing, which alone starts a right turn.
        fly(&mut b, Input { roll: -127, ..cruise }, 25);
        assert!(right_wing(&b).y < -0.5);
        let mut pulled = b;
        fly(&mut b, cruise, 60);
        assert!(b.forward().x > 0.2, "{:?}", b.forward());
        // Pulling the stick makes the turn much tighter.
        fly(&mut pulled, Input { pitch: -127, ..cruise }, 60);
        assert!(pulled.forward().z < b.forward().z - 0.3);

        // Even without power it keeps flying, and full power is faster.
        fly(&mut b, Input::default(), 600);
        assert!(b.vel.length() > 40.0);
        fly(&mut b, Input { throttle: 255, boost: true, ..Input::default() }, 600);
        assert!(b.vel.length() > 270.0);
    }

    #[test]
    fn a_shot_hits_the_hull_and_the_part_it_strikes() {
        let mut w = World::new(0, 0, 2, 1);
        w.ships[0].body.pos = Vec3::ZERO;
        w.ships[1].body.pos = vec3(0.0, 0.0, 500.0);
        w.ships[1].body.rot = Quat::IDENTITY; // seen from behind by ship 0
        w.grid.build(&w.ships);
        let hit = w.grid.first_hit(&w.ships, vec3(0.0, 0.0, 480.0), vec3(0.0, 0.0, 500.0), Team::Blue);
        let (i, _) = hit.expect("shot passes through the ship");
        assert_eq!(i, 1);
        damage_ship(&mut w.ships[1], vec3(0.0, 0.0, 493.0), 12.0, 0);
        assert_eq!((w.ships[1].hull, w.ships[1].engines, w.ships[1].weapons), (88.0, 38.0, 50.0));
    }

    /// A player in blue with their squad, and one unarmed red fighter far away.
    fn squad_world() -> World {
        let mut w = World::new(1, 0, 11, 3);
        for (i, s) in w.ships.iter_mut().enumerate() {
            s.body.pos = vec3(i as f32 * 40.0, 200.0, -300.0);
            if s.team == Team::Red || !s.human && s.leader == NO_TARGET {
                s.hull = 0.0;
                s.respawn_at = u32::MAX;
            }
        }
        let red = &mut w.ships[1];
        (red.hull, red.weapons) = (100.0, 0.0);
        red.body.pos = vec3(0.0, 0.0, 9000.0);
        assert!(w.squad(0).iter().all(|&i| w.ships[i as usize].team == Team::Blue && i != 0));
        w
    }

    /// Farthest wingman from their leader.
    fn spread(w: &World) -> f32 {
        w.squad(0).iter().map(|&i| (w.ships[i as usize].body.pos - w.ships[0].body.pos).length()).fold(0.0, f32::max)
    }

    #[test]
    fn a_squad_stays_with_its_leader() {
        let mut w = squad_world();
        let cruise = Input { throttle: 200, flight: Flight::Agile, ..Input::default() };
        let mut fly = |name: &str, input: Input, ticks: u32, limit: f32| {
            w.ships[0].input = input;
            (0..ticks).for_each(|_| w.step());
            println!("{name}: {:.0} m", spread(&w));
            assert!(spread(&w) < limit, "{name}: {:.0} m", spread(&w));
        };
        fly("joins", cruise, 600, 60.0);
        fly("turns", Input { yaw: 60, ..cruise }, 300, 90.0);
        fly("turns hard", Input { pitch: -127, ..cruise }, 180, 130.0);
        fly("straight again", cruise, 240, 60.0);
        fly("full power", Input { throttle: 255, boost: true, ..cruise }, 300, 70.0);
        fly("brakes", Input { brake: true, ..cruise }, 120, 80.0);
        fly("is thrown forwards", cruise, 240, 70.0);
        fly("stops", Input { throttle: 0, ..cruise }, 240, 60.0);
    }

    fn all(task: Task) -> Squad {
        Squad { tasks: [task; SQUAD], ..Squad::default() }
    }

    #[test]
    fn a_squad_obeys() {
        // How far the squad ends up from its leader, and which wingmen attacked.
        let chase = |squad: Squad, prey: Vec3| {
            let mut w = squad_world();
            w.ships[0].input = Input { throttle: 128, flight: Flight::Agile, squad, ..Input::default() };
            w.ships[1].body.pos = prey;
            let mut attacked = [false; SQUAD];
            for _ in 0..60 * 20 {
                w.ships[1].hull = 1e6; // too tough to end the test early
                w.step();
                for s in w.ships.iter().filter(|s| s.leader == 0) {
                    attacked[s.slot as usize] |= s.input.target == 1 && s.input.flight == Flight::Plane;
                }
            }
            (spread(&w), attacked)
        };
        let (near, far) = (vec3(0.0, 0.0, 700.0), vec3(0.0, 0.0, 9000.0));
        assert_eq!(chase(Squad::default(), far).1, [false; SQUAD]);
        // One leaves, the others stay.
        let one = Squad { tasks: [Task::Formation, Task::Attack(1), Task::Formation, Task::Formation], ..Squad::default() };
        let (away, attacked) = chase(one, far);
        assert!(attacked == [false, true, false, false] && away > 1000.0, "{away}");
        assert_eq!(chase(all(Task::Cover), near).1, [true; SQUAD]);
        let (away, attacked) = chase(all(Task::Cover), far);
        assert!(attacked == [false; SQUAD] && away < 80.0, "{away}");
        assert_eq!(chase(all(Task::Engage), far).1, [true; SQUAD]);
    }

    /// Puts these red ships at fixed places around the leader, unarmed.
    fn pin(w: &mut World, reds: &[(usize, Vec3)]) {
        let leader = w.ships[0].body;
        for &(i, at) in reds {
            (w.ships[i].hull, w.ships[i].weapons) = (1000.0, 0.0);
            w.ships[i].body = Body { pos: leader.pos + leader.rot.rotate(at), vel: leader.vel, ..Body::default() };
        }
    }

    #[test]
    fn an_engaging_squad_shares_out_the_enemies() {
        let mut w = squad_world();
        w.ships[0].input.squad = all(Task::Engage);
        for _ in 0..90 {
            pin(&mut w, &[(1, vec3(0.0, 0.0, 900.0)), (3, vec3(400.0, 0.0, 900.0)), (5, vec3(-400.0, 0.0, 900.0)), (7, vec3(0.0, 400.0, 900.0))]);
            w.step();
        }
        let mut targets = w.squad(0).map(|i| w.ships[i as usize].input.target);
        targets.sort();
        assert_eq!(targets, [1, 3, 5, 7]);
    }

    #[test]
    fn an_armed_formation_shoots_ahead_and_stays() {
        // Damage done to an enemy ahead and to one off to the side.
        let shoot = |armed: bool, locks: &[u16]| {
            let mut w = squad_world();
            let mut squad = Squad { armed, ..Squad::default() };
            squad.locks[..locks.len()].copy_from_slice(locks);
            w.ships[0].input = Input { throttle: 200, flight: Flight::Agile, squad, ..Input::default() };
            (0..600).for_each(|_| w.step());
            let (mut hurt, mut farthest) = ([0.0; 2], 0.0f32);
            for _ in 0..600 {
                pin(&mut w, &[(1, vec3(20.0, 0.0, 600.0)), (3, vec3(150.0, 60.0, 600.0))]);
                w.step();
                hurt[0] += 1000.0 - w.ships[1].hull;
                hurt[1] += 1000.0 - w.ships[3].hull;
                farthest = farthest.max(spread(&w));
            }
            println!("armed {armed}, locks {locks:?}: {hurt:?}, {farthest:.0} m");
            assert!(farthest < 85.0, "{farthest}");
            hurt
        };
        assert_eq!(shoot(false, &[]), [0.0; 2]);
        let free = shoot(true, &[]);
        assert!(free[0] > 200.0 && free[1] > 200.0);
        let locked = shoot(true, &[3]);
        assert!(locked[0] == 0.0 && locked[1] > 300.0);
    }

    #[test]
    fn a_formation_that_holds_fire_dodges() {
        // A steady gunner behind the squad, who leads their target well.
        let hits = |armed: bool| {
            let mut w = squad_world();
            w.ships[0].input = Input { throttle: 200, flight: Flight::Agile, squad: Squad { armed, ..Squad::default() }, ..Input::default() };
            (0..600).for_each(|_| w.step());
            let (mut hurt, mut farthest) = (0.0, 0.0f32);
            for n in 0..1800 {
                pin(&mut w, &[(1, vec3(30.0, 40.0, -500.0))]);
                let prey = w.squad(0)[n / 60 % SQUAD] as usize;
                if n % 12 == 0 {
                    let from = w.ships[1].body.pos;
                    let dir = ai::lead(from, w.ships[prey].body.pos, w.ships[prey].body.vel, SHOT_SPEED);
                    w.shots.push(Shot { pos: from, vel: dir * SHOT_SPEED, dies_at: w.tick + 60, owner: 1, team: Team::Red, damage: 12.0 });
                }
                w.step();
                for i in w.squad(0) {
                    let s = &mut w.ships[i as usize];
                    hurt += FIGHTER.hull - s.hull;
                    s.hull = FIGHTER.hull;
                }
                farthest = farthest.max(spread(&w));
            }
            println!("armed {armed}: {hurt} damage, {farthest:.0} m");
            assert!(farthest < 100.0);
            hurt
        };
        assert!(hits(false) < hits(true) * 0.3);
    }

    #[test]
    fn squads_are_filled_kept_and_dismissed() {
        let mut w = World::new(0, 0, 24, 3);
        let a = w.take_ship(Team::Blue).unwrap();
        let b = w.take_ship(Team::Blue).unwrap();
        let (first, second) = (w.squad(a), w.squad(b));
        assert!(first.iter().chain(&second).all(|&i| i != NO_TARGET && !w.ships[i as usize].human));
        assert!(first.iter().all(|i| !second.contains(i)));
        // Only two of the twelve blue ships are left: the next player gets one
        // of them to fly and one to lead, the one after takes a wingman's.
        let c = w.take_ship(Team::Blue).unwrap();
        assert_eq!(w.squad(c).iter().filter(|&&i| i != NO_TARGET).count(), 1);
        assert_eq!((w.squad(a), w.squad(b)), (first, second));
        w.take_ship(Team::Blue).unwrap();
        w.release_ship(a);
        assert_eq!(w.squad(a), [NO_TARGET; SQUAD]);
    }

    #[test]
    fn a_long_battle_keeps_going() {
        let mut w = World::new(0, 4, 60, 7);
        for _ in 0..60 * 60 {
            w.step();
        }
        let kills: u32 = w.ships.iter().map(|s| s.kills).sum();
        assert!(kills > 10, "only {kills} kills in a minute");
        assert!(w.ships.iter().all(|s| s.body.pos.length().is_finite()));
    }
}
