//! The battle itself. Only the host runs this; clients see its results.

use crate::ai::{self, Brain};
use crate::groups::Groups;
use crate::guns::{self, FLAK_RANGE, FLAK_TICKS, Guns, HEAVY, Hand, Prey, SHELL_RANGE, SHELL_SPEED};
use crate::math::{Quat, Rng, Vec3, vec3};
use crate::rules::{Brief, End, Outcome, PAUSE, Rules, Skill, worth};
use crate::parts::{self, Able, Kind, Model, PARTS, ZONES, parts, zone_at};
use crate::state::{Fold, MAX_SHIPS, NetState, PART_LEVELS, Pilot, WORLD_HALF, unpack_dir, unpack_place};
use crate::wrecks::{Chunk, Wreck, burn_ticks, chunks};

pub const TICK_RATE: u32 = 60;
pub const DT: f32 = 1.0 / TICK_RATE as f32;
pub const NO_TARGET: u16 = MAX_SHIPS as u16 - 1;

pub const SHOT_SPEED: f32 = 1200.0;
/// How long after its last hit a ship is replaced, given `Rules::delay`.
pub const fn respawn_ticks(class: Class, delay: u32) -> u32 {
    delay * TICK_RATE + burn_ticks(class)
}

/// A player who changes ships waits this long before their first shot.
pub const CHANGE_TICKS: u32 = 2 * TICK_RATE;
/// A frigate's shield, how much of it comes back each second, and how long
/// after the last hit.
pub const SHIELD: f32 = 4000.0;
const SHIELD_GAIN: f32 = 200.0;
const SHIELD_REST: u32 = 6 * TICK_RATE;
const SHELL_DAMAGE: f32 = 200.0;
/// The same for each class, and what each zone of its hull can take, see
/// `parts::zone_at`. Once that is open, hits there go deeper, see `OPEN`.
pub fn shield(class: Class) -> f32 {
    if class == Class::Mothership { 20_000.0 } else { SHIELD }
}
fn zone(class: Class) -> f32 {
    if class == Class::Mothership { 4000.0 } else { 500.0 }
}
/// Damage to a mothership when a frigate explodes on it.
const CRUSH: f32 = 2500.0;
/// Share of the damage to a frigate's part that its hull takes as well.
const PART_SHARE: f32 = 0.5;
/// Once a zone of the hull is open, the ship takes that many times more there.
const OPEN: f32 = 1.5;
/// Damage from flying into the wreck of a frigate, and into that of a fighter.
const BUMP: [f32; 2] = [45.0, 15.0];
/// A ship that scrapes along a wreck is not damaged again before this long.
const BUMP_TICKS: u32 = TICK_RATE / 2;
/// Damage to a frigate each time.
const SCRAPE: f32 = 40.0;
/// Damage to a frigate when a fighter explodes on it.
const RAM: f32 = 40.0;
/// Fighters whose middles come this close touch each other.
const TOUCH: f32 = 9.0;
/// How far from its middle a fighter touches something big.
const FIGHTER_SKIN: f32 = 3.0;
/// A frigate folds space to travel. It is seen where it goes this long before it
/// comes out there. The rest after that is long: folds are for great distances,
/// not for every move.
pub const FOLD_TICKS: u32 = 7 * TICK_RATE;
/// The last part of that time, which it spends out of the world.
pub const AWAY_TICKS: u32 = 3 * TICK_RATE;
pub const FOLD_REST: u32 = 180 * TICK_RATE;
/// For one that has just come into the battle.
const FOLD_FRESH: u32 = 60 * TICK_RATE;
/// How near and how far it can go that way.
pub const FOLD_REACH: (f32, f32) = (1000.0, 9000.0);
/// It comes out this fast, then slows down.
const EMERGE_SPEED: f32 = 350.0;
/// Its wingmen this close go with it.
const FOLD_CARRY: f32 = 700.0;

/// A fighter's own black hole is too small to fold space all the way: it
/// squeezes the space ahead, and the ship crosses it at this speed.
pub const RUSH_SPEED: f32 = 2400.0;
/// Seconds to gather it and to stop, and before it can be used again.
const RUSH_START: f32 = 1.8;
const RUSH_STOP: f32 = 0.45;
pub const RUSH_REST: f32 = 120.0;
/// Wingmen in formation this close are drawn along.
const RUSH_CARRY: f32 = 400.0;

/// A player takes the helm of a friendly frigate this close to them, and of a
/// mothership that much closer to its middle than it is long.
pub const BOARD_RANGE: f32 = 450.0;
const BOARD_MORE: f32 = 450.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Fighter = 0,
    Frigate = 1,
    Mothership = 2,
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
    damage: 12.0,
    fire_ticks: 12,
    range: 1500.0,
};
const FRIGATE: Specs = Specs {
    radius: 35.0,
    half_length: 130.0,
    speed: 60.0,
    turn_rate: 0.14,
    hull: 6000.0,
    // Of each anti-aircraft gun; see `SHELL_DAMAGE` for the heavy ones.
    damage: 8.0,
    fire_ticks: FLAK_TICKS,
    range: FLAK_RANGE,
};

const MOTHERSHIP: Specs = Specs {
    radius: 180.0,
    half_length: 620.0,
    speed: 26.0,
    turn_rate: 0.035,
    hull: 60_000.0,
    damage: 8.0,
    fire_ticks: FLAK_TICKS,
    range: FLAK_RANGE,
};

impl Class {
    pub const ALL: [Class; 3] = [Class::Fighter, Class::Frigate, Class::Mothership];
    /// One with rooms, turrets, a shield and a crew.
    pub fn big(self) -> bool {
        self != Class::Fighter
    }
    pub fn specs(self) -> &'static Specs {
        match self {
            Class::Fighter => &FIGHTER,
            Class::Frigate => &FRIGATE,
            Class::Mothership => &MOTHERSHIP,
        }
    }
}

/// How a fighter answers its controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flight {
    /// Banks to turn, like a plane in air. For the computer's pilots.
    Plane = 0,
    /// Turns tightly in every direction and goes where it points. Can brake
    /// hard, turn on the spot, then be thrown forwards.
    Agile = 1,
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
    /// forwards. For `Flight::Agile`.
    pub brake: bool,
    /// Push to the right, up and forwards, for wingmen in formation.
    pub slide: [i8; 3],
    pub target: u16,
    pub squad: Squad,
    /// The team that the player wants to be in, see `World::change_side`.
    pub side: Option<Team>,
    /// The player wants to be at the helm of a frigate rather than in a
    /// fighter, see `World::change_ship`.
    pub helm: bool,
    /// Aboard that frigate, they walk around: the crew steers and shoots.
    pub stand: bool,
    /// Fighters: rush ahead, see `RUSH_SPEED`.
    pub warp: bool,
    /// Frigates: fold space to go there, see `pack_place`.
    pub fold: Option<[i16; 3]>,
    /// Where a frigate's heavy guns should point, see `pack_dir`. `fire` shoots
    /// those that do; the anti-aircraft guns shoot by themselves.
    pub gun: [i16; 3],
    /// The gun that a player who does not steer works by hand.
    pub hand: Option<Hand>,
    /// The hangar they leave by, true for the one on the right.
    pub exit: Option<bool>,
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
            side: None,
            helm: false,
            stand: false,
            warp: false,
            fold: None,
            gun: [0; 3],
            hand: None,
            exit: None,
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
    /// A rush: gathers from 0 to 1, then rests from -1 back to 0.
    pub warp: f32,
    /// Speed of that rush, on top of `vel`: the ship itself hardly moves in the
    /// space that it carries along.
    pub rush: Vec3,
}

impl Default for Body {
    fn default() -> Self {
        Body { pos: Vec3::ZERO, vel: Vec3::ZERO, rot: Quat::IDENTITY, spin: Vec3::ZERO, charge: 0.0, warp: 0.0, rush: Vec3::ZERO }
    }
}

/// How fast a big ship rises or sinks while it stays level, as a share of its speed.
const FRIGATE_LIFT: f32 = 28.0 / 60.0;

/// How many times faster a ship goes at full power.
pub const BOOST: f32 = 1.65;

fn stick(v: i8) -> f32 {
    v as f32 / 127.0
}

/// Share of its speed that a fighter keeps with damaged engines. Without any it
/// still limps along, where a frigate only drifts.
fn health(engine_share: f32) -> f32 {
    0.3 + 0.7 * engine_share.clamp(0.0, 1.0)
}

/// Turn rate of an agile fighter, in radians per second.
pub fn agile_turn(brake: bool) -> f32 {
    if brake { 3.5 } else { 2.2 }
}

impl Body {
    pub fn forward(&self) -> Vec3 {
        self.rot.rotate(Vec3::FORWARD)
    }

    /// How fast it goes, all counted.
    pub fn velocity(&self) -> Vec3 {
        self.vel + self.rush
    }

    /// How strongly the ship squeezes space, 0 to 1.
    pub fn squeeze(&self) -> f32 {
        let k = ((self.warp - 0.6) / 0.4).clamp(0.0, 1.0);
        k * k
    }

    fn work_warp(&mut self, wanted: bool) {
        if self.warp < 0.0 {
            self.warp = (self.warp + DT / RUSH_REST).min(0.0);
        } else if wanted {
            self.warp = (self.warp + DT / RUSH_START).min(1.0);
        } else if self.warp > 0.0 {
            self.warp -= DT / RUSH_STOP;
            if self.warp <= 0.0 {
                self.warp = -1.0;
            }
        }
        self.rush = self.forward() * (RUSH_SPEED * self.squeeze());
    }

    /// One tick of flight. The host runs this for every ship, and a player's
    /// machine for their own, so that the controls answer at once.
    pub fn fly(&mut self, class: Class, able: Able, input: &Input) {
        match (class, input.flight) {
            (Class::Frigate | Class::Mothership, _) => self.fly_frigate(class.specs(), able, input),
            (Class::Fighter, Flight::Plane) => self.fly_plane(able.engines, input),
            (Class::Fighter, Flight::Agile) => self.fly_agile(able.engines, input),
        }
        let warp = input.warp && able.drive;
        if class == Class::Fighter && (warp || self.warp != 0.0) {
            self.work_warp(warp);
        }
        self.drift();
    }

    /// Goes on as it did. A player's machine uses this for a ship that others
    /// steer.
    pub fn drift(&mut self) {
        // Hard to turn while space itself is moving.
        let spin = self.spin * (1.0 - 0.8 * self.squeeze());
        self.rot = (self.rot * Quat::from_scaled_axis(spin * DT)).normalized();
        self.pos += self.velocity() * DT;
        for c in [&mut self.pos.x, &mut self.pos.y, &mut self.pos.z] {
            *c = c.clamp(-WORLD_HALF, WORLD_HALF);
        }
    }

    /// Direction of a shot from a fighter.
    pub fn shot_direction(&self, input: &Input) -> Vec3 {
        let [x, y] = input.aim.map(|v| stick(v) * AIM_CONE);
        self.rot.rotate(vec3(x, y, 1.0).normalized_or(Vec3::FORWARD))
    }

    fn slide_push(&self, input: &Input) -> Vec3 {
        let push = vec3(stick(input.slide[0]), stick(input.slide[1]), stick(input.slide[2]));
        self.rot.rotate(push * (1.0 / push.length().max(1.0)))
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
        self.vel += (self.forward() * speed - self.vel) * 0.05;
        self.vel += self.slide_push(input) * (170.0 * health(engine_share) * DT);
    }

    fn fly_frigate(&mut self, specs: &Specs, able: Able, input: &Input) {
        let turn = if able.steers { specs.turn_rate } else { 0.0 };
        let wanted = vec3(stick(input.pitch), stick(input.yaw), stick(input.roll)) * turn;
        self.spin += (wanted - self.spin) * 0.03;
        let boost = if input.boost { BOOST } else { 1.0 };
        let speed = specs.speed * able.engines * boost * input.throttle as f32 / 255.0;
        // It can rise or sink without leaning, slowly.
        let lift = vec3(0.0, stick(input.slide[1]) * specs.speed * FRIGATE_LIFT * able.engines, 0.0);
        self.vel += (self.forward() * speed + lift - self.vel) * 0.015;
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
    /// What each of its parts can still take, see `parts`.
    pub parts: [f32; PARTS],
    /// And each zone of a frigate's hull.
    pub zones: [f32; ZONES],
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
    bumped_at: u32,
    /// Left behind during this tick.
    wreck: Option<Wreck>,
    /// How well anti-aircraft gunners know its moves, see `guns::exposure`.
    pub exposure: f32,
    /// In reach of an enemy frigate's anti-aircraft guns during this tick.
    hunted: bool,
    /// For frigates: their guns, how many salvos the heavy ones shot and which
    /// took part in the last.
    pub guns: Box<Guns>,
    pub volleys: u8,
    pub salvo: u8,
    /// Takes the damage first. Only frigates have one.
    pub shield: f32,
    shield_hit_at: u32,
    /// For frigates: where it will come out of folded space, and when.
    pub fold: Option<(Vec3, u32)>,
    /// It can fold space again from then on.
    pub fold_ready: u32,
    /// Where it left from, while it is out of the world.
    pub away: Option<Vec3>,
    /// Nothing harms it, and the computer leaves it alone.
    pub god: bool,
    pub(crate) terms: Terms,
    pub(crate) brain: Brain,
}

/// The rules of the battle that concern one ship.
#[derive(Clone, Copy)]
pub(crate) struct Terms {
    /// How much its shield and its hull resist, 1 being usual.
    shield: f32,
    hull: f32,
    delay: u32,
    jumps: bool,
    /// Of the computer, when it flies the ship.
    pub(crate) skill: Skill,
}

/// `Ship::respawn_at` of a place in the list that no ship uses.
const NEVER: u32 = u32::MAX;

impl Ship {
    fn new(class: Class, team: Team, human: bool, rules: &Rules) -> Ship {
        let terms = Terms { shield: rules.shield, hull: rules.hull, delay: rules.delay, jumps: rules.jumps, skill: rules.fleets[team as usize].skill };
        let mut ship = Ship {
            class,
            team,
            human,
            body: Body::default(),
            hull: 0.0,
            parts: [0.0; PARTS],
            zones: [zone(class); ZONES],
            input: Input::default(),
            life: 0,
            shots: 0,
            kills: 0,
            respawn_at: 0,
            leader: NO_TARGET,
            slot: 0,
            ready_at: 0,
            bumped_at: 0,
            wreck: None,
            exposure: 0.0,
            hunted: false,
            guns: Box::new(Guns::new(Model::of(class, team))),
            volleys: 0,
            salvo: 0,
            shield: 0.0,
            shield_hit_at: 0,
            fold: None,
            fold_ready: 0,
            away: None,
            god: false,
            terms,
            brain: Brain::default(),
        };
        renew(&mut ship, Body::default());
        ship
    }

    /// Its shape, for a big ship.
    pub fn model(&self) -> Model {
        Model::of(self.class, self.team)
    }

    /// Where the fighters that come near it are, before `World::arrive_at`: never
    /// inside a mothership.
    fn base(&self) -> Vec3 {
        self.body.pos + if self.class == Class::Mothership { vec3(0.0, 420.0, 0.0) } else { Vec3::ZERO }
    }

    /// Alive, and in the same world as the others: one that travels through
    /// folded space is not.
    pub fn solid(&self) -> bool {
        self.hull > 0.0 && self.away.is_none() && self.body.squeeze() < 0.5
    }

    /// Can the computer choose it as a target?
    pub fn prey(&self) -> bool {
        self.solid() && !self.god
    }

    pub fn able(&self) -> Able {
        let able = parts::able(self.class, self.team, |i| self.parts[i] > 0.0);
        Able { drive: able.drive && self.terms.jumps, ..able }
    }
    /// Has it any gun left?
    pub fn armed(&self) -> bool {
        let gun = |k: Kind| matches!(k, Kind::Gun | Kind::Heavy | Kind::Flak);
        parts(self.class, self.team).iter().zip(self.parts).any(|(p, left)| gun(p.kind) && left > 0.0)
    }
}

pub(crate) struct Shot {
    pub(crate) pos: Vec3,
    pub(crate) vel: Vec3,
    dies_at: u32,
    owner: u16,
    pub(crate) team: Team,
    damage: f32,
    /// It harms its own side as well.
    wild: bool,
}

pub struct World {
    pub tick: u32,
    pub ships: Vec<Ship>,
    pub rules: Rules,
    /// Points of each team, see `rules::worth`.
    pub score: [u32; 2],
    /// Once the battle is over: how, and since when.
    pub outcome: Option<(Outcome, u32)>,
    began: u32,
    /// Ships of each team and class that can still come, unless there is no limit.
    reserves: [[Option<u32>; 3]; 2],
    /// Teams that have had a ship: one that waits for its players has not lost.
    seen: [bool; 2],
    /// Serials of the first wrecks of this battle.
    first_wrecks: [u16; 3],
    shots: Vec<Shot>,
    /// Of destroyed ships, oldest first.
    pub wrecks: Vec<Wreck>,
    /// How many there have been, of each class.
    buried: [u16; 3],
    /// Their pieces during this tick.
    chunks: Vec<Chunk>,
    /// Fighters of the computer that follow no player.
    pub groups: Groups,
    /// Kept between ticks only to reuse its memory.
    prey: Vec<Prey>,
    grid: Grid,
    rng: Rng,
}

impl World {
    /// `humans` fighters flown by players, then `frigates` and `fighters`
    /// flown by the computer, split between the two teams, with the usual rules.
    pub fn new(humans: usize, frigates: usize, fighters: usize, seed: u64) -> World {
        let of = |i: usize| {
            let class = if (humans..humans + frigates).contains(&i) { Class::Frigate } else { Class::Fighter };
            (class, if i.is_multiple_of(2) { Team::Blue } else { Team::Red })
        };
        World::with(Rules::default(), (0..humans + frigates + fighters).map(of), humans, 0, seed)
    }

    /// The battle that these rules describe, with the computer in every ship.
    pub fn with_rules(rules: Rules, seed: u64) -> World {
        // Wrecks that are already there need a past.
        World::with(rules, roster(&rules).into_iter(), 0, OLD * 2, seed)
    }

    fn with(rules: Rules, ships: impl Iterator<Item = (Class, Team)>, humans: usize, tick: u32, seed: u64) -> World {
        let ships: Vec<Ship> = ships.enumerate().map(|(i, (class, team))| Ship::new(class, team, i < humans, &rules)).collect();
        assert!(ships.len() < MAX_SHIPS, "at most {} ships", MAX_SHIPS - 1);
        let mut w = World {
            tick,
            ships,
            rules,
            score: [0; 2],
            outcome: None,
            began: tick,
            reserves: [Team::Blue, Team::Red].map(|t| Class::ALL.map(|c| rules.reserve(t, c))),
            seen: [false; 2],
            first_wrecks: [1; 3],
            shots: Vec::new(),
            wrecks: Vec::new(),
            buried: [0; 3],
            chunks: Vec::new(),
            groups: Groups::default(),
            prey: Vec::new(),
            grid: Grid::default(),
            rng: Rng::new(seed),
        };
        w.line_up();
        w.scatter_wrecks();
        for i in 0..humans {
            w.recruit(i);
            w.muster(i);
        }
        w
    }

    /// Another battle with the same rules, for players who stay connected: time
    /// goes on, and every ship is a new one. Nobody has a ship yet.
    pub fn restart(&mut self, seed: u64) {
        let mut new = World::with(self.rules, roster(&self.rules).into_iter(), 0, self.tick, seed);
        // Those added for players keep their place, which their screens know.
        for old in self.ships.iter().skip(new.ships.len()) {
            let mut spare = Ship::new(old.class, old.team, false, &self.rules);
            (spare.hull, spare.respawn_at) = (0.0, NEVER);
            new.ships.push(spare);
        }
        for (s, old) in new.ships.iter_mut().zip(&self.ships) {
            s.life = (old.life + 1) & 3;
        }
        new.first_wrecks = self.buried.map(|n| n.wrapping_add(1));
        for w in &mut new.wrecks {
            w.serial = w.serial.wrapping_add(self.buried[w.state.class as usize]);
        }
        new.buried = std::array::from_fn(|c| new.buried[c].wrapping_add(self.buried[c]));
        *self = new;
    }

    /// What the players are told about the battle.
    pub fn brief(&self) -> Brief {
        let time = (self.rules.minutes > 0).then(|| self.began + self.rules.minutes * 60 * TICK_RATE);
        let limited = self.rules.waves < crate::rules::ENDLESS;
        Brief {
            delay: self.rules.delay as u8,
            jumps: self.rules.jumps,
            goal: self.rules.goal as u16,
            ends: self.outcome.map(|(_, at)| at + PAUSE * TICK_RATE).or(time),
            left: limited.then(|| [Team::Blue, Team::Red].map(|t| self.strength(t).min(0xFFFF) as u16)),
            outcome: self.outcome.map(|o| o.0),
            first: self.first_wrecks,
        }
    }

    /// Is it time for the next battle?
    pub fn finished(&self) -> bool {
        self.outcome.is_some_and(|(_, at)| self.tick >= at + PAUSE * TICK_RATE)
    }

    /// Ships that a team has, or can still get.
    fn strength(&self, team: Team) -> u32 {
        let there = self.ships.iter().filter(|s| s.team == team && (s.hull > 0.0 || s.fold.is_some())).count() as u32;
        there + self.reserves[team as usize].iter().map(|r| r.unwrap_or(0)).sum::<u32>()
    }

    fn judge(&mut self) {
        if self.outcome.is_some() {
            return;
        }
        let strength = [self.strength(Team::Blue), self.strength(Team::Red)];
        for (seen, left) in self.seen.iter_mut().zip(strength) {
            *seen |= left > 0;
        }
        let best = |of: [u32; 2]| match of[0].cmp(&of[1]) {
            std::cmp::Ordering::Less => Some(Team::Red),
            std::cmp::Ordering::Greater => Some(Team::Blue),
            std::cmp::Ordering::Equal => None,
        };
        let r = &self.rules;
        let end = if r.goal > 0 && self.score.iter().any(|&s| s >= r.goal) {
            Outcome { winner: best(self.score), why: End::Goal }
        } else if r.waves < crate::rules::ENDLESS && self.seen == [true; 2] && strength.contains(&0) {
            Outcome { winner: best(strength), why: End::Fleet }
        } else if r.minutes > 0 && self.tick >= self.began + r.minutes * 60 * TICK_RATE {
            Outcome { winner: best(self.score), why: End::Time }
        } else {
            return;
        };
        self.outcome = Some((end, self.tick));
    }

    /// Can a ship of this kind still come?
    fn expected(&self, team: Team, class: Class) -> bool {
        self.reserves[team as usize][class as usize] != Some(0)
    }

    /// Takes one out of the reserve. False if there is none.
    fn draw(&mut self, team: Team, class: Class) -> bool {
        match &mut self.reserves[team as usize][class as usize] {
            None => true,
            Some(0) => false,
            Some(n) => {
                *n -= 1;
                true
            }
        }
    }

    /// Frigates lost in an earlier battle, between the two fleets.
    fn scatter_wrecks(&mut self) {
        for n in 0..self.rules.wrecks {
            let taken: Vec<Vec3> =
                self.ships.iter().map(|s| s.body.pos).chain(self.wrecks.iter().map(|w| w.state.position())).collect();
            let (size, deep) = (self.rules.size, self.rules.gap * 500.0);
            let mut best = (-1.0, Vec3::ZERO);
            for _ in 0..12 {
                let p = vec3(self.rng.range(-2600.0, 2600.0) * size, self.rng.range(-1500.0, 1500.0) * size, self.rng.range(-deep, deep));
                let room = taken.iter().map(|&t| (t - p).length()).fold(ELBOW_ROOM, f32::min);
                if room > best.0 {
                    best = (room, p);
                }
            }
            let mut ship = Ship::new(Class::Frigate, if n.is_multiple_of(2) { Team::Blue } else { Team::Red }, false, &self.rules);
            let turn = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), self.rng.range(-3.1, 3.1));
            ship.body = Body { pos: best.1, rot: turn, ..Body::default() };
            ship.hull = 0.0;
            for z in &mut ship.zones {
                *z *= if self.rng.unit() < 0.5 { 0.0 } else { 0.5 };
            }
            let count = &mut self.buried[Class::Frigate as usize];
            *count += 1;
            let hit = vec3(0.0, 0.0, self.rng.range(-120.0, 120.0));
            let mut wreck = Wreck::new(net_state(&ship), hit, false, self.tick.saturating_sub(OLD));
            (wreck.serial, wreck.ship) = (*count, NO_TARGET);
            self.wrecks.push(wreck);
        }
    }

    pub fn shots_in_flight(&self) -> usize {
        self.shots.len()
    }

    pub fn net_states(&self, out: &mut Vec<NetState>) {
        out.clear();
        out.extend(self.ships.iter().map(net_state));
    }

    pub fn step(&mut self) {
        self.tick += 1;
        ai::think(&mut self.ships, &self.shots, &self.chunks, &self.grid, &mut self.groups, self.tick);
        self.draw_wingmen_along();
        for i in 0..self.ships.len() {
            let ship = &self.ships[i];
            if !ship.human && ship.class == Class::Fighter && ship.solid() {
                let push = ai::elbow_room(&self.ships, i, &self.grid);
                self.ships[i].body.vel += push;
            }
        }
        for i in 0..self.ships.len() {
            let ship = &mut self.ships[i];
            if ship.class.big() {
                self.work_fold(i);
            }
            let ship = &mut self.ships[i];
            if ship.hull <= 0.0 {
                // Fighters of the computer come back together, see `reinforce`.
                let (team, due) = (ship.team, self.tick >= ship.respawn_at);
                // A frigate was taken from the reserve when its fold opened.
                if due && if ship.class.big() { ship.fold.is_some() } else { ship.human && self.draw(team, Class::Fighter) } {
                    self.revive(i);
                }
                continue;
            }
            if self.tick > ship.shield_hit_at + SHIELD_REST {
                ship.shield = (ship.shield + shield(ship.class) / SHIELD * SHIELD_GAIN * DT).min(if ship.terms.shield > 0.0 { shield(ship.class) } else { 0.0 });
            }
            let able = ship.able();
            ship.body.fly(ship.class, able, &ship.input);
            if self.ships[i].class.big() {
                self.work_guns(i);
            } else {
                self.shoot(i);
            }
        }
        for s in &mut self.ships {
            s.exposure = guns::exposure(s.exposure, std::mem::take(&mut s.hunted));
        }
        if self.tick.is_multiple_of(TICK_RATE / 2) {
            self.reinforce();
        }
        self.grid.build(&self.ships);
        self.collide();
        chunks(&self.wrecks, self.tick as f32, &mut self.chunks);
        self.bump_into_wrecks();
        self.grid.build(&self.ships);
        self.move_shots();
        self.leave_wrecks();
        self.judge();
    }

    fn leave_wrecks(&mut self) {
        for (i, ship) in self.ships.iter_mut().enumerate() {
            if let Some(mut w) = ship.wreck.take() {
                let count = &mut self.buried[ship.class as usize];
                *count = count.wrapping_add(1);
                (w.serial, w.ship) = (*count, i as u16);
                self.wrecks.push(w);
            }
        }
        let (tick, newest) = (self.tick, self.buried);
        self.wrecks.retain(|w| !w.over(tick, newest[w.state.class as usize]));
    }

    /// The frigates are not there yet: they come out of folded space one after
    /// the other during the first seconds.
    pub fn fold_in(&mut self) {
        for i in 0..self.ships.len() {
            let after = (self.rng.range(1.0, 4.0) * TICK_RATE as f32) as u32;
            let ship = &mut self.ships[i];
            if ship.class.big() {
                // It slows down over about this distance.
                let to = ship.body.pos + ship.body.forward() * -320.0;
                (ship.hull, ship.body.vel) = (0.0, Vec3::ZERO);
                ship.respawn_at = self.tick + FOLD_TICKS + after;
                ship.fold = Some((to, ship.respawn_at));
            }
        }
    }

    /// Opens a fold for a frigate that asks for it or is due back, and brings
    /// out one that has waited long enough.
    fn work_fold(&mut self, i: usize) {
        let ship = &self.ships[i];
        let alive = ship.hull > 0.0;
        match ship.fold {
            // Those destroyed are brought back by `revive`.
            Some((_, at)) if alive && self.tick >= at => self.unfold(i),
            Some((to, at)) if alive && ship.away.is_none() && self.tick + AWAY_TICKS >= at => {
                let ship = &mut self.ships[i];
                ship.away = Some(ship.body.pos);
                ship.body.pos = to;
            }
            Some(_) => {}
            None if alive => {
                let Some(place) = ship.input.fold.filter(|_| self.tick >= ship.fold_ready && ship.able().drive) else { return };
                let trip = unpack_place(place) - ship.body.pos;
                let far = trip.length().clamp(FOLD_REACH.0, FOLD_REACH.1);
                let to = in_bounds(ship.body.pos + trip.normalized_or(ship.body.forward()) * far);
                self.ships[i].fold = Some((to, self.tick + FOLD_TICKS));
            }
            None if ship.respawn_at <= self.tick + FOLD_TICKS => {
                let (team, class, at) = (ship.team, ship.class, ship.respawn_at.max(self.tick + AWAY_TICKS));
                if !self.draw(team, class) {
                    return;
                }
                self.ships[i].respawn_at = at;
                let to = self.free_post(team, class);
                self.ships[i].fold = Some((to, at));
            }
            None => {}
        }
    }

    /// Where a frigate of this team can come in.
    fn free_post(&mut self, team: Team, class: Class) -> Vec3 {
        let friends = self.ships.iter().filter(|s| s.class.big() && s.team == team);
        let taken: Vec<Vec3> = friends.filter_map(|s| s.fold.map(|f| f.0).or((s.hull > 0.0).then_some(s.body.pos))).collect();
        let wrecks = self.wrecks.iter().filter(|w| w.state.class.big()).map(|w| w.whole(100.0).0);
        let taken: Vec<Vec3> = taken.into_iter().chain(wrecks).collect();
        if class == Class::Mothership { rear(team, &self.rules, &mut self.rng) } else { post(team, &taken, &self.rules, &mut self.rng) }
    }

    fn unfold(&mut self, i: usize) {
        self.ships[i].body.pos = self.make_room(i, self.ships[i].body.pos);
        let ship = &mut self.ships[i];
        let from = ship.away.take().unwrap_or(ship.body.pos);
        let trip = ship.body.pos - from;
        ship.body.vel = ship.body.forward() * EMERGE_SPEED;
        (ship.fold, ship.fold_ready) = (None, self.tick + FOLD_REST);
        let vel = ship.body.vel;
        for id in self.squad(i) {
            if let Some(w) = self.ships.get_mut(id as usize).filter(|w| w.hull > 0.0 && (w.body.pos - from).length() < FOLD_CARRY) {
                w.body.pos += trip;
                w.body.vel = vel;
            }
        }
    }

    /// A rushing player carries the space around them, and the wingmen in it.
    fn draw_wingmen_along(&mut self) {
        for i in 0..self.ships.len() {
            let Some(leader) = self.ships.get(self.ships[i].leader as usize) else { continue };
            let near = (leader.body.pos - self.ships[i].body.pos).length() < RUSH_CARRY;
            let with = matches!(leader.input.squad.tasks[self.ships[i].slot as usize], Task::Formation | Task::Cover);
            self.ships[i].body.rush = if near && with && leader.hull > 0.0 { leader.body.rush } else { Vec3::ZERO };
        }
    }

    /// Everyone's place at the start: frigates here and there, and fighters in
    /// groups behind them.
    fn line_up(&mut self) {
        for team in [Team::Blue, Team::Red] {
            let (side, rot) = home(team);
            let ids = |class: Class, ships: &[Ship]| -> Vec<usize> {
                (0..ships.len()).filter(|&i| ships[i].team == team && ships[i].class == class && !ships[i].human).collect()
            };
            let frigates = ids(Class::Frigate, &self.ships);
            // Groups start around the frigates, and around other places if
            // there are few of those.
            let mut posts: Vec<Vec3> = Vec::new();
            for _ in 0..frigates.len().max(PLACES) {
                posts.push(post(team, &posts, &self.rules, &mut self.rng));
            }
            for (&i, &pos) in frigates.iter().zip(&posts) {
                self.ships[i].body = Body { pos, vel: rot.rotate(Vec3::FORWARD) * FRIGATE.speed, rot, ..Body::default() };
            }
            let places = posts.len();
            for i in ids(Class::Mothership, &self.ships) {
                let pos = rear(team, &self.rules, &mut self.rng);
                self.ships[i].body = Body { pos, vel: rot.rotate(Vec3::FORWARD) * MOTHERSHIP.speed, rot, ..Body::default() };
                self.ships[i].body.pos = self.make_room(i, pos);
            }
            for (m, &i) in ids(Class::Fighter, &self.ships).iter().enumerate() {
                let (group, slot) = (m / (SQUAD + 1), m % (SQUAD + 1));
                let row = group / places;
                let aside = vec3([-420.0, 420.0, 0.0][row % 3], 180.0 + (row / 3) as f32 * 260.0, side * (300.0 + (row % 3) as f32 * 160.0));
                let lead = Body { pos: posts[group % places] + aside, vel: rot.rotate(Vec3::FORWARD) * FIGHTER.speed * 0.7, rot, ..Body::default() };
                self.ships[i].body = in_formation(&lead, slot);
            }
        }
        for i in 0..self.ships.len() {
            if self.ships[i].human {
                self.ships[i].body = self.arrival(i);
            }
        }
    }

    /// Where a fighter comes into the battle: behind the frigate nearest to
    /// where it was, or on its team's side if there is none.
    fn arrival(&mut self, i: usize) -> Body {
        let (team, was) = (self.ships[i].team, self.ships[i].body.pos);
        self.arrival_near(team, was)
    }

    fn arrival_near(&mut self, team: Team, was: Vec3) -> Body {
        let (side, _) = home(team);
        let base = self
            .ships
            .iter()
            .filter(|s| s.class.big() && s.team == team && s.hull > 0.0)
            .map(Ship::base)
            .min_by(|a, b| (*a - was).length().total_cmp(&(*b - was).length()))
            .unwrap_or_else(|| {
                let size = self.rules.size;
                vec3(was.x.clamp(-2500.0 * size, 2500.0 * size), was.y.clamp(-1500.0 * size, 1500.0 * size), side * self.near_side())
            });
        self.arrive_at(team, base)
    }

    /// Fighters do not arrive closer than this to the middle of the battle.
    fn near_side(&self) -> f32 {
        self.rules.gap * 360.0
    }

    fn arrive_at(&mut self, team: Team, base: Vec3) -> Body {
        let (side, rot) = home(team);
        let mut pos = base + vec3(0.0, 260.0, side * 900.0) + self.rng.in_box(220.0);
        pos.z = side * (side * pos.z).max(self.near_side());
        Body { pos, vel: rot.rotate(Vec3::FORWARD) * FIGHTER.speed, rot, ..Body::default() }
    }

    /// A player's ship or a frigate comes back.
    fn revive(&mut self, i: usize) {
        let ship = &self.ships[i];
        let body = if ship.class.big() {
            let (team, class, rot) = (ship.team, ship.class, home(ship.team).1);
            let to = ship.fold.map(|f| f.0);
            let pos = to.map(|p| self.make_room(i, p)).unwrap_or_else(|| self.free_post(team, class));
            Body { pos, vel: rot.rotate(Vec3::FORWARD) * EMERGE_SPEED, rot, ..Body::default() }
        } else {
            self.arrival(i)
        };
        let ship = &mut self.ships[i];
        ship.life = (ship.life + 1) & 3;
        renew(ship, body);
        ship.fold_ready = self.tick + FOLD_FRESH;
        if ship.human {
            self.recruit(i);
            self.muster(i);
        }
    }

    /// Brings a player's wingmen into formation around them, the destroyed
    /// ones as good as new.
    fn muster(&mut self, leader: usize) {
        if self.ships[leader].class.big() {
            return;
        }
        let lead = self.ships[leader].body;
        for id in self.squad(leader) {
            let Some(ship) = self.ships.get(id as usize) else { continue };
            if ship.hull > 0.0 && (ship.body.pos - lead.pos).length() < 100.0 {
                continue;
            }
            let (body, team, lost) = (in_formation(&lead, ship.slot as usize + 1), ship.team, ship.hull <= 0.0);
            if lost && !self.draw(team, Class::Fighter) {
                continue;
            }
            let ship = &mut self.ships[id as usize];
            ship.life = (ship.life + 1) & 3;
            if lost { renew(ship, body) } else { ship.body = body }
        }
    }

    /// Brings back destroyed fighters of the computer, whole groups at a time.
    fn reinforce(&mut self) {
        /// Past this, a group comes incomplete.
        const PATIENCE: u32 = 8 * TICK_RATE;
        let due = |s: &Ship, tick: u32| !s.human && s.class == Class::Fighter && s.hull <= 0.0 && tick >= s.respawn_at && s.respawn_at != NEVER;
        // Wingmen come back together to a living leader. Without one, they
        // wait for `muster`.
        for leader in 0..self.ships.len() {
            if !self.ships[leader].human || self.ships[leader].hull <= 0.0 {
                continue;
            }
            let lost: Vec<usize> = self.squad(leader).iter().map(|&i| i as usize).filter(|&i| self.ships.get(i).is_some_and(|s| due(s, self.tick))).collect();
            if !lost.is_empty() && self.expected(self.ships[leader].team, Class::Fighter) {
                let lead = self.arrival(leader);
                self.bring(&lost, &lead);
            }
        }
        for team in [Team::Blue, Team::Red] {
            if !self.expected(team, Class::Fighter) {
                continue;
            }
            let mut lost: Vec<usize> =
                (0..self.ships.len()).filter(|&i| self.ships[i].team == team && self.ships[i].leader == NO_TARGET && due(&self.ships[i], self.tick)).collect();
            lost.sort_by_key(|&i| self.ships[i].respawn_at);
            let late = lost.first().is_some_and(|&i| self.tick > self.ships[i].respawn_at + PATIENCE);
            if lost.len() > SQUAD || late {
                lost.truncate(SQUAD + 1);
                let near = self.quietest_place(team);
                let lead = self.arrive_at(team, near);
                self.bring(&lost, &lead);
            }
        }
    }

    /// Where help is needed or there is room: the friendly frigate, or the
    /// free place, with the fewest fighters around.
    fn quietest_place(&mut self, team: Team) -> Vec3 {
        let frigates = self.ships.iter().filter(|s| s.team == team && s.class.big() && s.hull > 0.0);
        let mut places: Vec<Vec3> = frigates.map(Ship::base).collect();
        while places.len() < PLACES {
            places.push(post(team, &places, &self.rules, &mut self.rng));
        }
        let crowd = |at: Vec3| self.ships.iter().filter(|s| s.class == Class::Fighter && s.hull > 0.0 && (s.body.pos - at).length() < 1500.0).count();
        places.into_iter().min_by_key(|&p| crowd(p)).unwrap_or(Vec3::ZERO)
    }

    fn bring(&mut self, group: &[usize], lead: &Body) {
        for (slot, &i) in group.iter().enumerate() {
            if !self.draw(self.ships[i].team, Class::Fighter) {
                return;
            }
            let ship = &mut self.ships[i];
            ship.life = (ship.life + 1) & 3;
            renew(ship, in_formation(lead, slot));
        }
    }

    /// Fills the empty places in a player's squad with the nearest fighters
    /// that follow nobody.
    fn recruit(&mut self, leader: usize) {
        let (team, pos) = (self.ships[leader].team, self.ships[leader].body.pos);
        for (slot, _) in self.squad(leader).into_iter().enumerate().take(self.rules.squad as usize).filter(|(_, id)| *id == NO_TARGET) {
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
    /// squad. Other players' wingmen are only taken when no other is left, and one
    /// more ship joins the fleet when there is none at all.
    pub fn take_ship(&mut self, team: Team) -> Option<usize> {
        let more = self.expected(team, Class::Fighter);
        let free = |s: &Ship| !s.human && s.class == Class::Fighter && s.team == team && s.respawn_at != NEVER && (more || s.hull > 0.0);
        let found = self.ships.iter().enumerate().filter(|(_, s)| free(s)).min_by_key(|(_, s)| (s.leader != NO_TARGET, s.hull <= 0.0));
        let i = match found.map(|f| f.0) {
            Some(i) => {
                if self.ships[i].hull <= 0.0 {
                    self.draw(team, Class::Fighter);
                }
                i
            }
            None => self.enlist(team)?,
        };
        let ship = &mut self.ships[i];
        ship.human = true;
        ship.input = Input::default();
        ship.leader = NO_TARGET;
        ship.kills = 0;
        self.revive(i);
        Some(i)
    }

    /// A place for one more fighter.
    fn enlist(&mut self, team: Team) -> Option<usize> {
        if let Some(i) = self.ships.iter().position(|s| s.team == team && s.class == Class::Fighter && s.respawn_at == NEVER) {
            self.ships[i].respawn_at = 0;
            return Some(i);
        }
        if self.ships.len() + 1 >= MAX_SHIPS {
            return None;
        }
        self.ships.push(Ship::new(Class::Fighter, team, false, &self.rules));
        Some(self.ships.len() - 1)
    }

    /// Gives a ship the orders of its player. One who walks around leaves the
    /// rest to the crew, see `ai::think`.
    pub fn order(&mut self, i: usize, input: Input) {
        let ship = &mut self.ships[i];
        ship.input = if input.stand && ship.class.big() { Input { squad: input.squad, helm: input.helm, stand: true, hand: input.hand, exit: input.exit, ..ship.input } } else { input };
    }

    /// Puts a player, once alive, in a new fighter of this team. Returns the ship
    /// they now fly. The computer takes the old one back.
    pub fn change_side(&mut self, i: usize, team: Team) -> usize {
        if self.ships[i].team == team || self.ships[i].hull <= 0.0 {
            return i;
        }
        let Some(new) = self.take_ship(team) else { return i };
        self.ships[new].kills = std::mem::take(&mut self.ships[i].kills);
        self.release_ship(i);
        new
    }

    /// Puts a player where they ask to be, at the helm of a frigate or in a
    /// fighter, if they can. Returns the ship they now fly.
    ///
    /// Alive, they board a friendly frigate nearby or leave theirs in a new
    /// fighter. Destroyed, they start again in the other kind of ship, or take over
    /// one of the last of their team if no other can come.
    pub fn change_ship(&mut self, i: usize) -> usize {
        let old = &self.ships[i];
        let (aboard, dead) = (old.class.big(), old.hull <= 0.0);
        let wants = old.input.helm != aboard;
        if !wants && !dead || dead && self.tick + 1 < old.respawn_at {
            return i;
        }
        let (team, stuck) = (old.team, dead && old.fold.is_none() && !self.expected(old.team, old.class));
        let new = if !wants { None } else if aboard { self.launch(i) } else { self.board(i) };
        let Some(new) = new.or_else(|| if stuck { self.survivor(team) } else { None }) else { return i };
        let input = std::mem::take(&mut self.ships[i].input);
        let kills = std::mem::take(&mut self.ships[i].kills);
        self.ships[i].human = false;
        for s in self.ships.iter_mut().filter(|s| s.leader == i as u16) {
            s.leader = new as u16;
        }
        let ship = &mut self.ships[new];
        (ship.human, ship.leader, ship.input, ship.kills) = (true, NO_TARGET, input, kills);
        ship.ready_at = self.tick + CHANGE_TICKS;
        ship.guns.hold(self.tick + CHANGE_TICKS);
        self.recruit(new);
        if dead {
            self.muster(new);
        }
        new
    }

    /// One of the last ships of a team, flown by the computer.
    fn survivor(&self, team: Team) -> Option<usize> {
        let free = self.ships.iter().enumerate().filter(|(_, s)| !s.human && s.team == team && s.solid());
        free.min_by_key(|(_, s)| (s.class.big(), s.leader != NO_TARGET)).map(|f| f.0)
    }

    /// The nearest friendly frigate that no player flies.
    fn board(&self, i: usize) -> Option<usize> {
        let me = &self.ships[i];
        let reach = if me.hull > 0.0 { BOARD_RANGE } else { f32::MAX };
        let distance = |s: &Ship| (s.body.pos - me.body.pos).length() - if s.class == Class::Mothership { BOARD_MORE } else { 0.0 };
        (0..self.ships.len())
            .filter(|&j| {
                let s = &self.ships[j];
                s.class.big() && s.team == me.team && !s.human && s.hull > 0.0 && distance(s) < reach
            })
            .min_by(|&a, &b| distance(&self.ships[a]).total_cmp(&distance(&self.ships[b])))
    }

    /// A fighter leaving a frigate, or its fleet if the frigate is destroyed.
    fn launch(&mut self, frigate: usize) -> Option<usize> {
        let (team, body, alive) = (self.ships[frigate].team, self.ships[frigate].body, self.ships[frigate].hull > 0.0);
        let more = self.expected(team, Class::Fighter);
        let (new, _) = self
            .ships
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.human && s.class == Class::Fighter && s.team == team && s.respawn_at != NEVER && (more || s.hull > 0.0))
            .min_by_key(|(_, s)| (s.leader != NO_TARGET, s.hull > 0.0))?;
        if self.ships[new].hull <= 0.0 {
            self.draw(team, Class::Fighter);
        }
        let start = if alive {
            // Out of one of its hangars.
            let m = parts::mouth(self.ships[frigate].model(), self.ships[frigate].input.exit.unwrap_or(true));
            let out = body.rot.rotate(m.out);
            Body {
                pos: body.pos + body.rot.rotate(m.at) + out * 26.0,
                vel: body.vel + out * 130.0,
                rot: body.rot * Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), m.out.x * std::f32::consts::FRAC_PI_2),
                ..Body::default()
            }
        } else {
            self.arrival(frigate)
        };
        let ship = &mut self.ships[new];
        ship.life = (ship.life + 1) & 3;
        renew(ship, start);
        Some(new)
    }

    /// The computer flies the ship again, and its squad is dismissed.
    pub fn release_ship(&mut self, i: usize) {
        self.ships[i].human = false;
        self.ships[i].input = Input::default();
        for s in self.ships.iter_mut().filter(|s| s.leader == i as u16) {
            s.leader = NO_TARGET;
        }
    }

    /// Frigates push each other away instead of passing through.
    /// Ships that touch explode, unless one is much bigger: a frigate hardly
    /// notices the fighter that explodes on its hull.
    fn collide(&mut self) {
        let mut lost: Vec<(usize, Vec3, bool)> = Vec::new();
        let mut crushed: Vec<(usize, Vec3)> = Vec::new();
        let big: Vec<usize> = (0..self.ships.len()).filter(|&i| self.ships[i].class.big() && self.ships[i].solid()).collect();
        for (n, &i) in big.iter().enumerate() {
            for &j in &big[n + 1..] {
                let (a, b) = (&self.ships[i], &self.ships[j]);
                if let Some(at) = parts::contact((a.model(), a.body.pos, a.body.rot), (b.model(), b.body.pos, b.body.rot)) {
                    let local = |s: &Ship| s.body.rot.conjugate().rotate(at - s.body.pos);
                    // A mothership goes on, badly damaged, where a frigate has exploded.
                    let small = |s: &Ship, other: &Ship| s.class == Class::Frigate || other.class == Class::Mothership;
                    for (k, s, other) in [(i, a, b), (j, b, a)] {
                        if small(s, other) { lost.push((k, local(s), false)) } else { crushed.push((k, local(s))) }
                    }
                }
            }
        }
        for (i, at) in crushed {
            damage_ship(&mut self.ships[i], None, at, CRUSH, self.tick);
        }
        for i in 0..self.ships.len() {
            let me = &self.ships[i];
            if me.class != Class::Fighter || !me.solid() {
                continue;
            }
            let (pos, step) = (me.body.pos, me.body.velocity() * DT);
            let hit = big.iter().find_map(|&j| {
                let f = &self.ships[j];
                let moved = step - f.body.vel * DT;
                if (pos - f.body.pos).length() > f.model().span() + moved.length() {
                    return None;
                }
                let local = |p: Vec3| f.body.rot.conjugate().rotate(p - f.body.pos);
                let (from, to) = (local(pos - moved), local(pos));
                // A player may fly into a hangar, see `change_ship`.
                if me.human && !f.human && f.team == me.team && parts::in_hangar(f.model(), to) {
                    return None;
                }
                parts::touch(f.model(), from, to, FIGHTER_SKIN).map(|t| (j, from + (to - from) * t))
            });
            if let Some((j, at)) = hit {
                if !me.god {
                    lost.push((i, Vec3::ZERO, true));
                }
                let f = &mut self.ships[j];
                if self.tick >= f.bumped_at + BUMP_TICKS {
                    f.bumped_at = self.tick;
                    // Never what finishes it.
                    let damage = RAM.min(f.hull * 0.2);
                    damage_ship(f, None, at, damage, self.tick);
                }
                continue;
            }
            // Those carried through squeezed space do not touch anyone.
            if me.body.rush != Vec3::ZERO {
                continue;
            }
            self.grid.near(pos, TOUCH + 2.0 * step.length(), |j| {
                let other = &self.ships[j];
                if j <= i || !other.solid() || other.body.rush != Vec3::ZERO {
                    return;
                }
                // Players could not fly freely if their own wingmen, who follow
                // from so close, were a danger to them.
                if other.leader as usize == i || me.leader as usize == j {
                    return;
                }
                // Closest they were during this tick.
                let (gap, back) = (pos - other.body.pos, step - other.body.vel * DT);
                let t = (gap.dot(back) / back.dot(back).max(1e-6)).clamp(0.0, 1.0);
                if (gap - back * t).length() < TOUCH {
                    lost.extend([(i, Vec3::ZERO, true), (j, Vec3::ZERO, true)]);
                }
            });
        }
        for (i, at, sudden) in lost {
            let ship = &mut self.ships[i];
            if ship.hull > 0.0 && !ship.god {
                // It stops there, or nearly.
                ship.body.vel = ship.body.vel * 0.15;
                destroy(ship, at, sudden, self.tick);
            }
        }
    }

    /// A frigate does not come out of folded space inside another one: it does
    /// so above or below.
    fn make_room(&self, i: usize, at: Vec3) -> Vec3 {
        let wide = |s: &Ship| if s.class == Class::Mothership { 950.0 } else { 190.0 };
        let mine = wide(&self.ships[i]);
        let taken = |p: Vec3| self.ships.iter().enumerate().any(|(j, s)| j != i && s.class.big() && s.solid() && (s.body.pos - p).length() < mine + wide(s));
        let steps = (0..24).map(|k| (k + 1) / 2 * if k % 2 == 0 { 1 } else { -1 });
        steps.map(|k| in_bounds(at + vec3(0.0, k as f32 * 130.0, 0.0))).find(|&p| !taken(p)).unwrap_or(at)
    }

    /// Whoever flies into a wreck is damaged and thrown back. Frigates push their
    /// way through, slowly.
    fn bump_into_wrecks(&mut self) {
        for ship in self.ships.iter_mut().filter(|s| s.solid() && !s.god) {
            let harm = |ship: &mut Ship, damage: f32, at: Vec3| {
                if self.tick >= ship.bumped_at + BUMP_TICKS {
                    ship.bumped_at = self.tick;
                    let at = ship.body.rot.conjugate().rotate(at - ship.body.pos);
                    damage_ship(ship, None, at, damage, self.tick);
                }
            };
            let axis = ship.body.forward() * ship.class.specs().half_length;
            for c in &self.chunks {
                let p = ship.body.pos;
                if ship.class == Class::Fighter {
                    let Some((deep, out)) = c.touches(p, 4.0) else { continue };
                    if c.class.big() {
                        ship.body.pos += out * deep;
                        ship.body.vel += out * (-1.4 * ship.body.vel.dot(out)).max(0.0);
                    }
                    harm(ship, BUMP[usize::from(c.class == Class::Fighter)], p - out * 4.0);
                } else if c.class.big() {
                    let (gap, _) = segment_gap(p - axis, p + axis, c.middle, c.middle);
                    let deep = ship.class.specs().radius * 0.8 + c.piece.radius * 0.7 - gap;
                    if deep > 0.0 {
                        ship.body.pos += (p - c.middle).normalized_or(vec3(0.0, 1.0, 0.0)) * (deep * 0.02).min(0.6);
                        harm(ship, SCRAPE, c.middle);
                    }
                }
                if ship.hull <= 0.0 {
                    break;
                }
            }
        }
    }

    fn shoot(&mut self, i: usize) {
        let ship = &mut self.ships[i];
        // The two guns shoot as one, for half the damage each.
        let guns = parts(ship.class, ship.team).iter().zip(ship.parts).filter(|(p, left)| p.kind == Kind::Gun && *left > 0.0).count();
        if !ship.input.fire || self.tick < ship.ready_at || guns == 0 || ship.body.warp > 0.0 {
            return;
        }
        let mut dir = ship.body.shot_direction(&ship.input);
        if !ship.human && ship.terms.skill == Skill::Rookie {
            dir = (dir + self.rng.in_box(0.03)).normalized_or(dir);
        }
        let from = ship.body.pos + dir * (FIGHTER.radius + 5.0);
        ship.ready_at = self.tick + FIGHTER.fire_ticks;
        ship.shots = (ship.shots + 1) & 15;
        self.add_shot(i, from, dir, SHOT_SPEED, FIGHTER.range, FIGHTER.damage * guns as f32 / 2.0, true);
    }

    #[allow(clippy::too_many_arguments)]
    fn add_shot(&mut self, owner: usize, pos: Vec3, dir: Vec3, speed: f32, range: f32, damage: f32, aimed: bool) {
        let by = &self.ships[owner];
        let wild = aimed && self.rules.friendly_fire && by.human && !by.input.stand;
        let dies_at = self.tick + (range / speed * TICK_RATE as f32) as u32;
        self.shots.push(Shot { pos, vel: dir * speed, dies_at, owner: owner as u16, team: self.ships[owner].team, damage: damage * self.rules.damage, wild });
    }

    /// Turns and shoots the guns of a frigate.
    fn work_guns(&mut self, i: usize) {
        let mut guns = std::mem::take(&mut self.ships[i].guns);
        let (me, team) = (self.ships[i].body.pos, self.ships[i].team);
        let enemies = self.ships.iter().filter(|s| s.team != team && s.hull > 0.0);
        let far = guns::focus(unpack_dir(self.ships[i].input.gun), enemies.map(|s| (s.body.pos - me, s.class.big())));
        let hand_far = self.ships[i].input.hand.map_or(0.0, |h| guns::focus(unpack_dir(h.dir), self.ships.iter().filter(|s| s.team != team && s.hull > 0.0).map(|s| (s.body.pos - me, s.class.big()))));
        let ship = &mut self.ships[i];
        let (body, tick) = (ship.body, self.tick);
        guns.broken = parts::broken_guns(|p| ship.parts[p] > 0.0);
        let there = ship.away.is_none();
        guns.hand = ship.input.hand.filter(|_| ship.human && ship.input.stand).map(|h| Hand { fire: h.fire && there, ..h });
        guns.aim(&body, unpack_dir(ship.input.gun), far);
        let mut salvo = if ship.input.fire && there { guns.shoot(tick) } else { 0 };
        let (by_hand, round) = guns.work(&body, tick, hand_far);
        salvo |= by_hand;
        if salvo != 0 {
            ship.volleys = (ship.volleys + 1) & 7;
            ship.salvo = salvo;
        }
        for gun in (0..HEAVY).filter(|g| salvo & 1 << g != 0) {
            let (from, dir) = guns.heavy_muzzle(gun, &body);
            for spot in guns::mounts(self.ships[i].model()).heavy[gun].spots() {
                self.add_shot(i, from + body.rot.rotate(spot), dir, SHELL_SPEED, SHELL_RANGE, SHELL_DAMAGE, true);
            }
        }

        if let Some(r) = round {
            self.add_shot(i, r.from, r.dir, SHOT_SPEED, FLAK_RANGE, FRIGATE.damage, true);
        }

        let (model, wanted) = (self.ships[i].model(), self.ships[i].input.target);
        let mut prey = std::mem::take(&mut self.prey);
        prey.clear();
        let here = self.ships[i].solid();
        prey.extend(self.ships.iter().enumerate().filter(|(_, s)| here && in_flak(s.class, s.team, s.body.pos, model, &body) && s.prey()).map(
            |(id, s)| Prey { id: id as u16, pos: s.body.pos, vel: s.body.vel, exposure: s.exposure },
        ));
        for p in &prey {
            self.ships[p.id as usize].hunted = true;
        }
        let mut rng = self.rng.clone();
        guns.defend(&body, tick, wanted, &prey, &mut rng, |r| self.add_shot(i, r.from, r.dir, SHOT_SPEED, FLAK_RANGE, FRIGATE.damage, false));
        (self.rng, self.prey) = (rng, prey);
        self.ships[i].guns = guns;
    }

    fn move_shots(&mut self) {
        let tick = self.tick;
        let mut i = 0;
        while i < self.shots.len() {
            let shot = &mut self.shots[i];
            let from = shot.pos;
            let to = from + shot.vel * DT;
            shot.pos = to;
            let own = if shot.wild { shot.owner as usize } else { ANY };
            let hit = self.grid.first_hit(&self.ships, from, to, shot.team, own);
            // What is left of frigates is good cover.
            let far = hit.map_or(to - from, |h| h.1 - from).length();
            let blocked = self.chunks.iter().any(|c| c.stops(from, to).is_some_and(|t| t * (to - from).length() < far));
            if let Some((target, at, part)) = hit.filter(|_| !blocked) {
                let (owner, damage) = (shot.owner as usize, shot.damage);
                let ship = &mut self.ships[target];
                let at = ship.body.rot.conjugate().rotate(at - ship.body.pos);
                if damage_ship(ship, part, at, damage, tick) {
                    let points = worth(ship.class);
                    let (team, foe) = (shot.team, ship.team != shot.team);
                    if foe {
                        self.ships[owner].kills += 1;
                    }
                    if foe && self.outcome.is_none() {
                        self.score[team as usize] += points;
                    }
                }
            }
            if hit.is_some() || blocked || tick >= self.shots[i].dies_at {
                self.shots.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
}

/// What clients are told about a ship.
fn net_state(s: &Ship) -> NetState {
    let sp = s.class.specs();
    // Anything not destroyed shows at least 1.
    let level = |v: f32, max: f32, steps: u8| if v <= 0.0 { 0 } else { ((v / max * steps as f32).ceil() as u8).clamp(1, steps) };
    let mut left = [0; PARTS];
    for ((l, p), h) in left.iter_mut().zip(parts(s.class, s.team)).zip(s.parts) {
        *l = level(h, p.health, PART_LEVELS);
    }
    let pilot = match (s.human, s.input.flight) {
        (true, _) => Pilot::Human,
        (false, Flight::Plane) if s.input.aim == [0; 2] => Pilot::Computer,
        (false, _) => Pilot::Wingman,
    };
    let state = NetState::new(&s.body, level(s.hull, sp.hull, 15), left, s.life, s.shots, s.input.target, s.class, s.team, pilot);
    if !s.class.big() {
        return state;
    }
    NetState {
        volleys: s.volleys,
        salvo: s.salvo,
        gun: s.input.gun,
        hand: s.guns.hand,
        shield: level(s.shield, shield(s.class), 15),
        fold: s.fold.map(|(to, at)| Fold::new(to, at)),
        zones: s.zones.map(|z| level(z, zone(s.class), PART_LEVELS)),
        ..state
    }
}

/// The shield takes it all first, then the part or the zone of hull that is hit,
/// and the ship as a whole. `at` is the place of the hit, in the ship's axes.
/// Returns true if the ship is destroyed.
fn damage_ship(ship: &mut Ship, part: Option<usize>, at: Vec3, damage: f32, tick: u32) -> bool {
    if ship.god {
        return false;
    }
    let mut damage = damage;
    if ship.class.big() {
        let taken = damage.min(ship.shield * ship.terms.shield);
        if taken > 0.0 {
            ship.shield = (ship.shield - taken / ship.terms.shield).max(0.0);
        }
        ship.shield_hit_at = tick;
        damage -= taken;
        if damage <= 0.0 {
            return false;
        }
    }
    damage /= ship.terms.hull;
    if let Some(left) = part.map(|p| &mut ship.parts[p]).filter(|left| **left > 0.0) {
        *left = (*left - damage).max(0.0);
        // The parts of a frigate are big enough to spare its hull.
        if ship.class.big() {
            damage *= PART_SHARE;
        }
    } else if ship.class.big() {
        let left = &mut ship.zones[zone_at(Model::of(ship.class, ship.team), at)];
        let open = *left <= 0.0;
        *left = (*left - damage).max(0.0);
        if open {
            damage *= OPEN;
        }
    }
    ship.hull -= damage;
    if ship.fold.is_some() && !ship.able().drive {
        ship.fold = None;
    }
    if ship.hull > 0.0 {
        return false;
    }
    destroy(ship, at, false, tick);
    true
}

/// Can the anti-aircraft guns of a big ship reach this ship?
pub fn in_flak(class: Class, team: Team, pos: Vec3, model: Model, big: &Body) -> bool {
    if class != Class::Fighter || team == model.team() {
        return false;
    }
    let axis = if model.mother() { big.forward() * MOTHERSHIP.half_length } else { Vec3::ZERO };
    segment_gap(pos, pos, big.pos - axis, big.pos + axis).0 < FLAK_RANGE
}

/// `at` is the place of the last hit, in the ship's axes. `sudden` ships do not
/// burn first, see `Wreck`.
fn destroy(ship: &mut Ship, at: Vec3, sudden: bool, tick: u32) {
    (ship.hull, ship.body.rush) = (0.0, Vec3::ZERO);
    ship.wreck = Some(Wreck::new(net_state(ship), at, sudden, tick));
    ship.body = Body { pos: ship.body.pos, rot: ship.body.rot, ..Body::default() };
    ship.fold = None;
    if !ship.human {
        ship.input.target = NO_TARGET;
    }
    ship.respawn_at = tick + respawn_ticks(ship.class, ship.terms.delay);
}

/// Every ship of a battle. Both teams are mixed, so that neither moves first.
fn roster(rules: &Rules) -> Vec<(Class, Team)> {
    let mut out = Vec::new();
    for class in [Class::Mothership, Class::Frigate, Class::Fighter] {
        let count = rules.fleets.map(|f| f.count(class));
        for n in 0..count[0].max(count[1]) {
            out.extend([Team::Blue, Team::Red].into_iter().filter(|&t| n < count[t as usize]).map(|t| (class, t)));
        }
    }
    out
}

/// Age of the wrecks that are there from the start.
const OLD: u32 = 60 * TICK_RATE;

/// Puts a ship somewhere, as good as new.
fn renew(ship: &mut Ship, body: Body) {
    let sp = ship.class.specs();
    ship.body = body;
    (ship.exposure, ship.shield, ship.fold, ship.away) = (0.0, if ship.terms.shield > 0.0 { shield(ship.class) } else { 0.0 }, None, None);
    (ship.hull, ship.zones) = (sp.hull, [zone(ship.class); ZONES]);
    for (left, p) in ship.parts.iter_mut().zip(parts(ship.class, ship.team)) {
        *left = p.health;
    }
}

fn in_bounds(p: Vec3) -> Vec3 {
    let c = |v: f32| v.clamp(1000.0 - WORLD_HALF, WORLD_HALF - 1000.0);
    vec3(c(p.x), c(p.y), c(p.z))
}

/// Which side of the battle a team starts from, along z, and its heading.
fn home(team: Team) -> (f32, Quat) {
    match team {
        Team::Blue => (-1.0, Quat::IDENTITY),
        Team::Red => (1.0, Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), std::f32::consts::PI)),
    }
}

/// The fighters of a team are spread over this many places at least.
const PLACES: usize = 6;

/// Friendly frigates start at least this far apart, if there is room.
const ELBOW_ROOM: f32 = 1300.0;

/// A place for a frigate to come in: anywhere on its team's side, at any
/// height, but away from those already there.
fn post(team: Team, taken: &[Vec3], rules: &Rules, rng: &mut Rng) -> Vec3 {
    let mut best = (-1.0, Vec3::ZERO);
    let (size, deep) = (rules.size, rules.gap * 500.0);
    // Never on the other side.
    let depth = (1000.0 * size).min(deep * 0.7);
    for _ in 0..12 {
        let p = vec3(rng.range(-2600.0, 2600.0) * size, rng.range(-1700.0, 1700.0) * size, home(team).0 * deep + rng.range(-depth, depth));
        let room = taken.iter().map(|&t| (t - p).length()).fold(ELBOW_ROOM, f32::min);
        if room > best.0 {
            best = (room, p);
        }
    }
    best.1
}

/// A place for a mothership: behind its fleet, about half way up.
fn rear(team: Team, rules: &Rules, rng: &mut Rng) -> Vec3 {
    let size = rules.size;
    vec3(rng.range(-900.0, 900.0) * size, rng.range(-500.0, 500.0) * size, home(team).0 * (rules.gap * 500.0 + 1000.0 * size + 900.0))
}

/// The place of a ship in a formation led from `lead`.
fn in_formation(lead: &Body, slot: usize) -> Body {
    let at = if slot == 0 { Vec3::ZERO } else { ai::PLACES[(slot - 1) % SQUAD] };
    Body { pos: lead.pos + lead.rot.rotate(at), vel: lead.vel, rot: lead.rot, ..Body::default() }
}

/// Spatial index: a shot is only tested against the fighters in its cell.
#[derive(Default)]
pub(crate) struct Grid {
    starts: Vec<u32>,
    items: Vec<u16>,
    big: Vec<u16>,
}

/// See `Grid::first_hit`.
const ANY: usize = usize::MAX;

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
            if s.class.big() { self.big.push(i as u16) } else { self.starts[of(s)] += 1 }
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

    /// Fighters that may be within `reach` of there, some farther ones included.
    pub(crate) fn near(&self, pos: Vec3, reach: f32, mut see: impl FnMut(usize)) {
        if self.starts.is_empty() {
            return;
        }
        let span = |v: f32| cell(v - reach)..=cell(v + reach);
        // Far cells can share a bucket.
        let mut seen: Vec<usize> = Vec::new();
        for (x, y, z) in span(pos.x).flat_map(|x| span(pos.y).flat_map(move |y| span(pos.z).map(move |z| (x, y, z)))) {
            let b = bucket(x, y, z);
            if !seen.contains(&b) {
                seen.push(b);
                self.items[self.starts[b] as usize..self.starts[b + 1] as usize].iter().for_each(|&i| see(i as usize));
            }
        }
    }

    /// `wild` is the ship that shot, if friends are not spared, or `ANY`.
    fn first_hit(&self, ships: &[Ship], from: Vec3, to: Vec3, team: Team, wild: usize) -> Option<(usize, Vec3, Option<usize>)> {
        let mut best: Option<(f32, usize, Option<usize>)> = None;
        let mut test = |i: u16| {
            let s = &ships[i as usize];
            if s.team == team && (wild == ANY || wild == i as usize) || !s.solid() {
                return;
            }
            let sp = s.class.specs();
            let axis = s.body.forward() * sp.half_length;
            let (dist, t) = segment_gap(from, to, s.body.pos - axis, s.body.pos + axis);
            let back = s.body.rot.conjugate();
            let hit = match s.class {
                Class::Fighter if dist <= sp.radius => {
                    let at = back.rotate(from + (to - from) * t - s.body.pos);
                    let dir = (to - from).normalized_or(Vec3::FORWARD);
                    // From where it entered the ship, or nearly.
                    let dir = back.rotate(dir);
                    Some((t, parts::fighter_part(at - dir * sp.radius, dir)))
                }
                // Near enough to look closer.
                Class::Frigate | Class::Mothership if dist <= s.model().reach() => parts::strike(s.model(), back.rotate(from - s.body.pos), back.rotate(to - s.body.pos)),
                _ => None,
            };
            if let Some((t, part)) = hit.filter(|h| best.is_none_or(|b| h.0 < b.0)) {
                best = Some((t, i as usize, part));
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
        best.map(|(t, i, part)| (i, from + (to - from) * t, part))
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
    use crate::parts::ABLE;

    fn disarm(s: &mut Ship) {
        for (left, p) in s.parts.iter_mut().zip(parts(s.class, s.team)) {
            if matches!(p.kind, Kind::Gun | Kind::Heavy | Kind::Flak) {
                *left = 0.0;
            }
        }
    }

    #[test]
    fn a_fighter_flies_like_a_plane() {
        let fly = |b: &mut Body, input: Input, ticks: u32| (0..ticks).for_each(|_| b.fly(Class::Fighter, ABLE, &input));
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

    /// Two frigates, blue then red, far from everyone else.
    fn frigate_world(apart: f32) -> World {
        let mut w = World::new(0, 2, 12, 3);
        for (i, s) in w.ships.iter_mut().enumerate() {
            let z = if i == 1 { apart } else { 0.0 };
            s.body = Body { pos: vec3(if i < 2 { 0.0 } else { 13_000.0 + i as f32 * 60.0 }, 0.0, z), ..Body::default() };
        }
        w
    }

    #[test]
    fn heavy_guns_reach_far_and_only_from_a_good_angle() {
        // Blue sees red ahead, or straight behind, where no turret can turn.
        for (z, hits) in [(2500.0, true), (-2500.0, false)] {
            let mut w = frigate_world(z);
            for _ in 0..60 * 10 {
                w.ships[0].body = Body::default();
                w.ships[1].body = Body { pos: vec3(0.0, 0.0, z), ..Body::default() };
                disarm(&mut w.ships[1]);
                w.step();
            }
            println!("{z} m: shield {}, hull {}", w.ships[1].shield, w.ships[1].hull);
            assert_eq!(w.ships[1].shield < SHIELD - 4.0 * SHELL_DAMAGE, hits);
        }
    }

    /// Seconds that a fighter lasts around a frigate, then the hull it has
    /// left after a quick pass.
    #[test]
    fn staying_around_a_frigate_is_deadly_but_a_pass_is_not() {
        let circling = |seconds: u32, weave: f32, seed: u64| {
            let mut w = World::new(1, 1, 12, seed);
            let frigate = w.ships.iter().position(|s| s.class == Class::Frigate).unwrap();
            for (i, s) in w.ships.iter_mut().enumerate().filter(|(i, _)| *i != 0 && *i != frigate) {
                (s.hull, s.respawn_at) = (0.0, u32::MAX);
                s.body.pos.y = 9000.0 + i as f32;
            }
            assert!(w.ships[0].team != w.ships[frigate].team);
            for t in 0..seconds * TICK_RATE {
                w.ships[frigate].body = Body::default();
                let at = |t: f32| {
                    let (a, b) = (t * 160.0 / 600.0, t * 1.7);
                    vec3(a.cos() * 600.0, 150.0 + b.sin() * weave, a.sin() * 600.0 + (b * 0.7).cos() * weave)
                };
                let now = t as f32 * DT;
                w.ships[0].body = Body { pos: at(now), vel: (at(now + DT) - at(now)) * TICK_RATE as f32, ..Body::default() };
                w.step();
                if w.ships[0].hull <= 0.0 {
                    return (t as f32 * DT, 0.0);
                }
            }
            (seconds as f32, w.ships[0].hull)
        };
        let middle = |mut v: Vec<f32>| {
            v.sort_by(f32::total_cmp);
            v[v.len() / 2]
        };
        for weave in [0.0, 60.0] {
            let lasts = middle((0..15).map(|s| circling(60, weave, s).0).collect());
            let left = middle((0..15).map(|s| circling(5, weave, s).1).collect());
            println!("weaving {weave} m: lasts {lasts:.1} s, {left} left after 5 s");
            assert!((11.0..40.0).contains(&lasts) && left > 80.0);
        }
    }

    #[test]
    fn a_shield_takes_the_damage_first_and_comes_back() {
        let mut w = frigate_world(9000.0);
        (w.ships[1].hull, w.ships[1].respawn_at) = (0.0, u32::MAX);
        let hit = |w: &mut World, damage: f32| {
            let tick = w.tick;
            damage_ship(&mut w.ships[0], None, Vec3::ZERO, damage, tick);
            (w.ships[0].shield, w.ships[0].hull)
        };
        assert_eq!(hit(&mut w, 1000.0), (SHIELD - 1000.0, FRIGATE.hull));
        assert_eq!(hit(&mut w, SHIELD - 500.0), (0.0, FRIGATE.hull - 500.0));
        (0..SHIELD_REST).for_each(|_| w.step());
        assert_eq!(w.ships[0].shield, 0.0);
        (0..60 * 60).for_each(|_| w.step());
        assert_eq!((w.ships[0].shield, w.ships[0].hull), (SHIELD, FRIGATE.hull - 500.0));
    }

    #[test]
    fn frigates_stay_level_and_share_out_their_rivals() {
        let mut w = World::new(0, 8, 100, 4);
        let (mut worst, mut shared) = (0.0f32, 0);
        for t in 0..60 * 90 {
            w.step();
            let living = |w: &World| w.ships[..8].iter().filter(|s| s.hull > 0.0).map(|s| s.body.rot.rotate(vec3(0.0, 1.0, 0.0)).y).fold(1.0, f32::min);
            worst = worst.max(living(&w).min(1.0).acos().to_degrees());
            if t % 60 == 0 && w.ships[..8].iter().all(|s| s.hull > 0.0) {
                let mut rivals: Vec<u16> = w.ships[..8].iter().map(|s| s.input.target).collect();
                rivals.sort();
                rivals.dedup();
                shared += (rivals.len() < 7) as u32;
            }
        }
        println!("frigates lean {worst:.1}° at most, badly shared during {shared} s");
        assert!(worst < 12.0 && shared < 5);
        // At the start and later, they are at all heights.
        for w in [&World::new(0, 8, 100, 4), &w] {
            let heights = w.ships[..8].iter().filter(|s| s.hull > 0.0).map(|s| s.body.pos.y);
            let (low, high) = heights.fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
            println!("frigates from {low:.0} to {high:.0} m high");
            assert!(high - low > 1200.0);
        }
    }

    #[test]
    fn everyone_arrives_in_formation() {
        let mut w = World::new(0, 4, 100, 4);
        let tight = |w: &World, ids: &[usize]| ids.iter().all(|&i| (w.ships[i].body.pos - w.ships[ids[0]].body.pos).length() < 70.0);
        w.step();
        assert!(w.groups.list.iter().all(|g| g.members.len() == 5 && tight(&w, &g.members.iter().map(|&i| i as usize).collect::<Vec<_>>())));
        let me = w.take_ship(Team::Blue).unwrap();
        let mine = |w: &World| -> Vec<usize> { std::iter::once(me).chain(w.squad(me).map(|i| i as usize)).collect() };
        assert!(tight(&w, &mine(&w)));
        // All lost: they come back together.
        for i in mine(&w) {
            destroy(&mut w.ships[i], Vec3::ZERO, false, w.tick);
        }
        (0..=respawn_ticks(Class::Fighter, 4) + 1).for_each(|_| w.step());
        assert!(mine(&w).iter().all(|&i| w.ships[i].hull > 0.0) && tight(&w, &mine(&w)));
    }

    #[test]
    fn frigates_do_not_overlap() {
        let mut w = frigate_world(60.0);
        w.ships[1].body.pos.x = 5.0;
        (0..60 * 20).for_each(|_| w.step());
        let gap = (w.ships[0].body.pos - w.ships[1].body.pos).length();
        assert!(gap > 60.0, "{gap}");
    }

    #[test]
    fn a_frigate_folds_space() {
        let mut w = World::new(0, 2, 24, 3);
        let me = w.take_ship(Team::Blue).unwrap();
        w.ships[me].input.helm = true;
        w.ships[me].body.pos = w.ships[0].body.pos;
        let me = w.change_ship(me);
        let squad = w.squad(me);
        for (slot, &i) in squad.iter().enumerate() {
            w.ships[i as usize].body.pos = w.ships[me].body.pos + vec3(130.0, 40.0 * slot as f32, 0.0);
        }
        let from = w.ships[me].body.pos;
        let to = from + vec3(3000.0, 500.0, 0.0);
        w.ships[me].input.fold = Some(crate::state::pack_place(to));
        w.step();
        // The fold is seen there while the ship is still here.
        let mut states = Vec::new();
        w.net_states(&mut states);
        let fold = states[me].fold.unwrap();
        assert!((fold.place() - to).length() < 5.0 && fold.arrival(w.tick) == w.tick + FOLD_TICKS);
        (1..FOLD_TICKS).for_each(|_| w.step());
        // By then it is there, but out of reach.
        assert!((w.ships[me].body.pos - to).length() < 500.0 && !w.ships[me].solid() && w.ships[me].hull > 0.0);
        assert!(squad.iter().all(|&i| (w.ships[i as usize].body.pos - from).length() < 900.0));
        (0..60).for_each(|_| w.step());
        assert!((w.ships[me].body.pos - to).length() < 500.0 && w.ships[me].fold.is_none(), "it needs a rest first");
        let left = squad.iter().filter(|&&i| (w.ships[i as usize].body.pos - w.ships[me].body.pos).length() > 600.0).count();
        assert_eq!(left, 0);
    }

    #[test]
    fn the_crew_steers_while_the_player_walks() {
        let mut w = World::new(0, 2, 24, 3);
        let me = w.take_ship(Team::Blue).unwrap();
        w.ships[me].input.helm = true;
        w.ships[me].body.pos = w.ships[0].body.pos;
        let me = w.change_ship(me);
        let foe = (0..2).find(|&i| i != me).unwrap();
        w.ships[me].body.pos = Vec3::ZERO;
        w.ships[foe].body.pos = vec3(2500.0, 0.0, 0.0);
        let walk = Input { helm: true, stand: true, ..Input::default() };
        for _ in 0..TICK_RATE * 20 {
            w.order(me, walk);
            w.step();
        }
        let s = &w.ships[me];
        assert!(s.input.target == foe as u16 && s.body.vel.length() > 15.0 && s.volleys > 0, "{:?}", s.input);
        assert!(s.fold.is_none(), "never without the player");
        w.order(me, Input { helm: true, ..Input::default() });
        assert!(!w.ships[me].input.fire && w.ships[me].input.target == NO_TARGET);
    }

    #[test]
    fn a_god_is_neither_hurt_nor_hunted() {
        let mut w = World::new(1, 6, 120, 3);
        w.ships[0].body.pos = Vec3::ZERO;
        w.ships[0].god = true;
        let life = w.ships[0].life;
        for _ in 0..TICK_RATE * 60 {
            w.ships[0].input = Input { throttle: 200, yaw: 10, flight: Flight::Agile, ..Input::default() };
            w.step();
            assert!(w.ships.iter().filter(|s| !s.human).all(|s| s.input.target != 0));
        }
        assert!(w.ships[0].life == life && w.ships[0].hull == FIGHTER.hull);
        assert!(!damage_ship(&mut w.ships[0], None, Vec3::ZERO, 1e6, 0) && w.ships[0].hull > 0.0);
    }

    #[test]
    fn frigates_come_out_of_folds() {
        let mut w = World::new(0, 6, 60, 3);
        w.fold_in();
        let there = |w: &World| w.ships[..6].iter().filter(|s| s.hull > 0.0).count();
        w.step();
        assert!(there(&w) == 0 && w.ships[..6].iter().all(|s| s.fold.is_some()));
        (0..FOLD_TICKS + 5 * TICK_RATE).for_each(|_| w.step());
        assert_eq!(there(&w), 6);
        // The computer uses them to reach a fight that is far.
        let mut jumps = 0;
        for _ in 0..TICK_RATE * 240 {
            let before: Vec<bool> = w.ships[..6].iter().map(|s| s.hull > 0.0 && s.fold.is_some()).collect();
            w.step();
            jumps += w.ships[..6].iter().zip(before).filter(|(s, b)| s.hull > 0.0 && s.fold.is_none() && *b).count();
        }
        println!("{jumps} jumps in four minutes");
        assert!((1..=12).contains(&jumps));
    }

    #[test]
    fn a_fighter_rushes_with_its_squad() {
        let mut w = squad_world();
        let start = w.ships[0].body.pos;
        let rush = Input { throttle: 255, flight: Flight::Agile, warp: true, ..Input::default() };
        w.ships[0].input = rush;
        (0..TICK_RATE * 4).for_each(|_| w.step());
        let gone = (w.ships[0].body.pos - start).length();
        w.ships[0].input.warp = false;
        (0..TICK_RATE).for_each(|_| w.step());
        let far = w.squad(0).iter().map(|&i| (w.ships[i as usize].body.pos - w.ships[0].body.pos).length()).fold(0.0, f32::max);
        println!("{gone:.0} m in 4 s, squad within {far:.0} m, {:.0} m/s after", w.ships[0].body.velocity().length());
        assert!(gone > 4500.0 && far < 200.0 && w.ships[0].body.velocity().length() < 300.0);
        // It needs a rest.
        w.ships[0].input.warp = true;
        (0..TICK_RATE).for_each(|_| w.step());
        assert!(w.ships[0].body.rush == Vec3::ZERO);
    }

    #[test]
    fn a_player_boards_a_frigate_and_leaves_it() {
        let mut w = World::new(0, 2, 24, 3);
        let me = w.take_ship(Team::Blue).unwrap();
        let friendly = (0..2).find(|&i| w.ships[i].team == Team::Blue).unwrap();
        w.ships[me].kills = 5;
        let squad = w.squad(me);
        assert_eq!(w.change_ship(me), me);

        w.ships[me].input.helm = true;
        w.ships[friendly].body.pos = w.ships[me].body.pos + vec3(0.0, 0.0, BOARD_RANGE + 500.0);
        assert_eq!(w.change_ship(me), me, "too far");
        w.ships[friendly].body.pos = w.ships[me].body.pos + vec3(0.0, 0.0, 300.0);
        let aboard = w.change_ship(me);
        assert!(aboard == friendly && w.ships[aboard].human && !w.ships[me].human);
        assert_eq!((w.squad(aboard), w.ships[aboard].kills), (squad, 5));
        // Another player cannot take it.
        let other = w.take_ship(Team::Blue).unwrap();
        w.ships[other].input.helm = true;
        w.ships[other].body.pos = w.ships[aboard].body.pos;
        assert_eq!(w.change_ship(other), other);

        w.ships[aboard].input.helm = false;
        let out = w.change_ship(aboard);
        assert!(w.ships[out].class == Class::Fighter && w.ships[out].human && !w.ships[aboard].human);
        assert_eq!((w.squad(out).len(), w.ships[out].kills), (SQUAD, 5));
        (0..60).for_each(|_| w.step());
        assert!(w.ships[out].hull > 0.0, "launched into the hull");

        // Destroyed, they wait like anyone, then start at the helm.
        destroy(&mut w.ships[out], Vec3::ZERO, false, w.tick);
        w.ships[out].input.helm = true;
        assert_eq!(w.change_ship(out), out);
        w.tick += respawn_ticks(w.ships[out].class, 4);
        assert_eq!(w.change_ship(out), friendly);
    }

    #[test]
    fn a_player_lands_in_a_hangar_and_takes_off_again() {
        for (team, right) in [(Team::Blue, true), (Team::Blue, false), (Team::Red, true), (Team::Red, false)] {
            let mut w = World::new(0, 2, 24, 3);
            let me = w.take_ship(team).unwrap();
            let home = (0..2).find(|&i| w.ships[i].team == team).unwrap();
            let m = parts::mouth(Model::of(Class::Frigate, team), right);
            // Straight at the force field, and through it.
            let frigate = w.ships[home].body;
            let out = frigate.rot.rotate(m.out);
            let rot = frigate.rot * Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), -m.out.x * std::f32::consts::FRAC_PI_2);
            let pos = frigate.pos + frigate.rot.rotate(m.at) + out * 40.0;
            w.ships[me].body = Body { pos, rot, vel: frigate.vel - out * 90.0, ..Body::default() };
            w.ships[me].input = Input { throttle: 128, ..Input::default() };
            (0..TICK_RATE / 2).for_each(|_| w.step());
            assert!(w.ships[me].hull > 0.0, "{team:?} {right}: crashed on the way in");
            w.ships[me].input.helm = true;
            let aboard = w.change_ship(me);
            assert_eq!(aboard, home);
            w.ships[aboard].input = Input { helm: false, exit: Some(right), ..Input::default() };
            let new = w.change_ship(aboard);
            let from = w.ships[aboard].body.rot.conjugate().rotate(w.ships[new].body.pos - w.ships[aboard].body.pos);
            assert!(new != aboard && (from.x > 0.0) == right, "{from:?}");
            w.ships[new].input = Input { throttle: 200, ..Input::default() };
            (0..TICK_RATE * 2).for_each(|_| w.step());
            assert!(w.ships[new].hull > 0.0, "{team:?} {right}: crashed on the way out");
        }
    }

    #[test]
    fn a_player_works_one_gun_and_the_crew_the_others() {
        let mut w = World::new(0, 2, 0, 3);
        w.ships[0].human = true;
        w.ships[0].body = Body::default();
        w.ships[1].body = Body { pos: vec3(300.0, 0.0, 3000.0), ..Body::default() };
        for gun in [0u8, (HEAVY + 5) as u8] {
            // Straight up, where the crew has nothing to shoot.
            let up = crate::state::pack_dir(vec3(0.1, 1.0, 0.0));
            let order = Input { helm: true, stand: true, hand: Some(Hand { gun, dir: up, fire: true }), ..Input::default() };
            let mut mine = 0;
            for _ in 0..TICK_RATE * 9 {
                w.order(0, order);
                let before = w.shots.len();
                w.step();
                mine += w.shots[before.min(w.shots.len())..].iter().filter(|s| s.vel.normalized_or(Vec3::FORWARD).y > 0.9).count();
            }
            println!("gun {gun}: {mine} shots, {} salvos", w.ships[0].volleys);
            assert!(if gun == 0 { (1..=3).contains(&mine) } else { mine > 25 }, "{mine}");
        }
        assert!(w.ships[0].volleys > 0 && w.shots.iter().any(|s| s.vel.z > SHELL_SPEED * 0.8), "the crew stopped");
        // At the helm, the captain says whom to shoot at, and the crew does it.
        w.order(0, Input { helm: true, target: 1, ..Input::default() });
        w.step();
        assert!(w.ships[0].input.fire && w.ships[0].guns.hand.is_none() && w.ships[0].input.target == 1);
    }

    #[test]
    fn a_squad_escorts_a_frigate() {
        let mut w = World::new(0, 2, 24, 3);
        let me = w.take_ship(Team::Blue).unwrap();
        w.ships[me].input.helm = true;
        w.ships[me].body.pos = w.ships[0].body.pos;
        let me = w.change_ship(me);
        for s in w.ships.iter_mut().filter(|s| s.team == Team::Red) {
            (s.hull, s.respawn_at) = (0.0, u32::MAX);
        }
        w.ships[me].input = Input { throttle: 255, yaw: 40, helm: true, ..Input::default() };
        let squad = w.squad(me);
        let lives = squad.map(|i| w.ships[i as usize].life);
        (0..60 * 40).for_each(|_| w.step());
        let far = squad.iter().map(|&i| (w.ships[i as usize].body.pos - w.ships[me].body.pos).length()).fold(0.0, f32::max);
        println!("escort at {far:.0} m");
        assert!(far < 230.0, "{far}");
        assert_eq!(lives, squad.map(|i| w.ships[i as usize].life), "one of them crashed");
    }

    #[test]
    fn a_shot_hits_the_hull_and_the_part_it_strikes() {
        let mut w = World::new(0, 0, 2, 1);
        w.ships[0].body.pos = Vec3::ZERO;
        w.ships[1].body.pos = vec3(0.0, 0.0, 500.0);
        w.ships[1].body.rot = Quat::IDENTITY; // seen from behind by ship 0
        w.grid.build(&w.ships);
        let hit = w.grid.first_hit(&w.ships, vec3(1.9, 0.0, 480.0), vec3(1.9, 0.0, 500.0), Team::Blue, ANY);
        let (i, _, part) = hit.expect("shot passes through the ship");
        assert_eq!(i, 1);
        assert_eq!(parts(Class::Fighter, Team::Red)[part.expect("an engine")].kind, Kind::Engine);
        for _ in 0..3 {
            damage_ship(&mut w.ships[1], part, Vec3::ZERO, 12.0, 0);
        }
        assert_eq!(w.ships[1].hull, 64.0);
        assert_eq!(w.ships[1].able(), Able { engines: 0.5, steers: true, drive: true });
    }

    /// The numbers of a frigate's parts of one kind.
    fn of_kind(team: Team, kind: Kind) -> impl Iterator<Item = usize> {
        parts(Class::Frigate, team).iter().enumerate().filter(move |(_, p)| p.kind == kind).map(|(i, _)| i)
    }

    #[test]
    fn a_frigate_loses_what_its_parts_did() {
        for team in [Team::Blue, Team::Red] {
            let sail = |lost: Option<Kind>| {
                let mut s = World::new(0, 2, 0, 4).ships.swap_remove(0);
                (s.team, s.body) = (team, Body::default());
                renew(&mut s, Body::default());
                lost.into_iter().flat_map(|k| of_kind(team, k)).for_each(|p| s.parts[p] = 0.0);
                let input = Input { yaw: 127, throttle: 255, ..Input::default() };
                (0..600).for_each(|_| s.body.fly(s.class, s.able(), &input));
                (s.body.vel.length(), s.body.forward().z)
            };
            let (whole, still, blind) = (sail(None), sail(Some(Kind::Engine)), sail(Some(Kind::Bridge)));
            assert!(whole.0 > 50.0 && whole.1 < 0.5, "{whole:?}");
            assert!(still.0 < 0.1 && still.1 < 0.5, "{still:?}");
            assert!(blind.0 > 50.0 && blind.1 > 0.999, "{blind:?}");
        }

        // Its black hole breaks while it folds space: it stays where it is.
        let mut w = World::new(0, 2, 0, 4);
        w.ships[0].fold = Some((Vec3::ZERO, 200));
        let drive = of_kind(Team::Blue, Kind::Drive).next();
        let (shield, tick) = (w.ships[0].shield, w.tick);
        damage_ship(&mut w.ships[0], drive, Vec3::ZERO, shield, tick);
        assert!(w.ships[0].fold.is_some());
        damage_ship(&mut w.ships[0], drive, Vec3::ZERO, 600.0, tick);
        assert!(w.ships[0].fold.is_none() && w.ships[0].hull == FRIGATE.hull - 300.0);
        w.ships[0].input.fold = Some([0, 0, 4000]);
        w.ships[0].fold_ready = 0;
        w.work_fold(0);
        assert!(w.ships[0].fold.is_none());
    }

    #[test]
    fn a_destroyed_turret_no_longer_shoots() {
        let mut w = frigate_world(3000.0);
        w.ships[0].parts[..HEAVY - 1].fill(0.0);
        let mut salvos = 0;
        for _ in 0..1200 {
            w.step();
            salvos |= w.ships[0].salvo;
            w.ships[0].parts[..HEAVY - 1].fill(0.0);
        }
        assert!(salvos & 0b0111 == 0, "{salvos:b}");
    }

    #[test]
    fn frigates_lose_parts_before_they_go_down() {
        let (mut deaths, mut hurt) = (0, [0; 6]);
        let mut before: Vec<(f32, [f32; PARTS])> = Vec::new();
        for seed in 0..4 {
            let mut w = World::new(0, 6, 60, seed);
            for _ in 0..60 * 60 * 5 {
                before.clear();
                before.extend(w.ships[..6].iter().map(|s| (s.hull, s.parts)));
                w.step();
                for (s, (hull, left)) in w.ships[..6].iter().zip(&before) {
                    if s.hull <= 0.0 && *hull > 0.0 {
                        deaths += 1;
                        for (p, _) in parts(s.class, s.team).iter().zip(left).filter(|(_, l)| **l <= 0.0) {
                            hurt[p.kind as usize] += 1;
                        }
                    }
                }
            }
        }
        let each = hurt.map(|h| h as f32 / deaths as f32);
        println!("{deaths} frigates down in 20 minutes; each had lost {each:.1?} (fighter gun, heavy, flak, engines, bridge, drive)");
        assert!(each[1..].iter().sum::<f32>() > 2.0);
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
        red.hull = 100.0;
        disarm(red);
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
            w.ships[i].hull = 1000.0;
            disarm(&mut w.ships[i]);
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
                    w.shots.push(Shot { pos: from, vel: dir * SHOT_SPEED, dies_at: w.tick + 60, owner: 1, team: Team::Red, damage: 12.0, wild: false });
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

    #[test]
    fn a_hull_is_damaged_where_it_is_hit() {
        let mut w = frigate_world(3000.0);
        w.ships[1].shield = 0.0;
        let bow = vec3(0.0, 0.0, 130.0);
        let hit = zone_at(Model::Fork, bow);
        for _ in 0..3 {
            damage_ship(&mut w.ships[1], None, bow, 200.0, 0);
        }
        let hull = FRIGATE.hull - w.ships[1].hull;
        assert!(w.ships[1].zones.iter().enumerate().all(|(i, z)| (*z < zone(Class::Frigate)) == (i == hit)));
        // The open hull protects less.
        damage_ship(&mut w.ships[1], None, bow, 200.0, 0);
        assert_eq!((hull, FRIGATE.hull - w.ships[1].hull), (600.0, 600.0 + 200.0 * OPEN));
        let mut states = Vec::new();
        w.net_states(&mut states);
        assert_eq!(states[1].zones[hit], 0);
    }

    #[test]
    fn a_destroyed_frigate_leaves_pieces_in_the_way() {
        let mut w = frigate_world(3000.0);
        destroy(&mut w.ships[1], vec3(0.0, 0.0, 100.0), false, w.tick);
        w.ships[1].respawn_at = u32::MAX;
        (0..12 * TICK_RATE).for_each(|_| w.step());
        assert_eq!(w.wrecks.iter().filter(|w| w.state.class == Class::Frigate).count(), 1);
        let at = w.chunks.iter().find(|c| c.number == 2).unwrap().middle;
        // A shot does not go through.
        w.add_shot(0, at - vec3(0.0, 0.0, 300.0), Vec3::FORWARD, SHOT_SPEED, 2000.0, 1.0, false);
        let mine = w.shots.len();
        (0..TICK_RATE / 2).for_each(|_| w.move_shots());
        assert!(w.shots.len() < mine);
        // A fighter that flies into it is thrown back, damaged.
        let ship = &mut w.ships[5];
        ship.body = Body { pos: at - vec3(0.0, 0.0, 200.0), vel: Vec3::FORWARD * 180.0, ..Body::default() };
        ship.human = true;
        ship.input = Input { throttle: 255, flight: Flight::Agile, ..Input::default() };
        ship.hull = FIGHTER.hull;
        let before = ship.hull;
        let mut slowed = false;
        for _ in 0..3 * TICK_RATE {
            w.step();
            slowed |= w.ships[5].body.vel.z < 130.0;
            if w.ships[5].hull < before {
                break;
            }
        }
        assert!(slowed && w.ships[5].hull <= before - BUMP[0]);
    }

    #[test]
    fn a_long_battle_keeps_few_wrecks() {
        let mut w = World::new(0, 6, 100, 11);
        let (mut most, mut crashes) = ([0; 2], 0);
        for _ in 0..240 * TICK_RATE {
            w.step();
            for (k, class) in [Class::Fighter, Class::Frigate].into_iter().enumerate() {
                most[k] = w.wrecks.iter().filter(|w| w.state.class == class).count().max(most[k]);
            }
            crashes += w.ships.iter().filter(|s| s.bumped_at == w.tick && s.class == Class::Fighter).count();
        }
        println!("wrecks at most: {most:?}, so far {:?}, bumps {crashes}, score {:?}", w.buried, w.score);
        assert!(most[0] <= 40 && most[1] <= 10 && w.buried[1] > 0);
    }

    #[test]
    fn equal_ships_that_touch_explode() {
        // Two fighters nose to nose, friends or not.
        for friends in [false, true] {
            let mut w = frigate_world(5000.0);
            let i = (2..w.ships.len()).find(|&i| w.ships[i].team == Team::Blue).unwrap();
            let j = (2..w.ships.len()).find(|&j| j != i && (w.ships[j].team == Team::Blue) == friends).unwrap();
            for (k, z, rot) in [(i, 0.0, Quat::IDENTITY), (j, 200.0, Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), std::f32::consts::PI))] {
                let s = &mut w.ships[k];
                (s.human, s.leader) = (true, NO_TARGET);
                s.body = Body { pos: vec3(-9000.0, 0.0, z), rot, ..Body::default() };
                s.input = Input { throttle: 255, flight: Flight::Agile, ..Input::default() };
            }
            (0..3 * TICK_RATE).for_each(|_| w.step());
            assert!([i, j].iter().all(|&k| w.ships[k].hull <= 0.0));
        }
        // Two frigates side by side do not, but do once one comes down on the other.
        let mut w = frigate_world(0.0);
        for (y, touch) in [(90.0, false), (30.0, true)] {
            for k in 0..2 {
                w.ships[k].human = true;
                w.ships[k].input = Input::default();
                w.ships[k].body = Body { pos: vec3(k as f32 * 20.0, k as f32 * y, 0.0), ..Body::default() };
            }
            w.step();
            assert_eq!([0, 1].map(|k| w.ships[k].hull <= 0.0), [touch; 2], "{y}");
        }
    }

    #[test]
    fn a_fighter_explodes_on_a_frigate_and_hardly_scratches_it() {
        let mut w = frigate_world(3000.0);
        for shield in [SHIELD, 0.0] {
            w.ships[1].shield = shield;
            let (before, at) = (w.ships[1].hull, w.ships[1].body.pos);
            let s = &mut w.ships[5];
            (s.human, s.leader, s.hull) = (true, NO_TARGET, 100.0);
            s.body = Body { pos: at + vec3(0.0, 300.0, -80.0), rot: Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), std::f32::consts::FRAC_PI_2), ..Body::default() };
            s.input = Input { throttle: 255, flight: Flight::Agile, ..Input::default() };
            for _ in 0..3 * TICK_RATE {
                w.ships[1].body = Body { pos: at, ..Body::default() };
                disarm(&mut w.ships[0]);
                w.step();
            }
            assert!(w.ships[5].hull <= 0.0);
            assert!(w.ships[1].hull > before - 60.0);
        }
        assert!(w.ships[1].hull < FRIGATE.hull);
    }

    /// How often ships of the computer run into each other.
    #[test]
    fn collisions_stay_accidents() {
        for (n, rules) in [("bataille", Rules::battle()), ("dense", Rules { size: 0.5, gap: 1.0, ..Rules::battle() })] {
            let mut w = World::with_rules(rules, 5);
            let (mut lost, mut crashed) = ([0; 2], [0; 2]);
            for _ in 0..180 * TICK_RATE {
                w.step();
                let new = |c: Class| w.wrecks.iter().filter(move |x| x.born == w.tick && x.state.class == c);
                lost[0] += new(Class::Fighter).count();
                crashed[0] += new(Class::Fighter).filter(|x| x.sudden).count();
                let big = new(Class::Frigate).count();
                lost[1] += big;
                crashed[1] += if big > 1 { big } else { 0 };
            }
            println!("{n}: lost {lost:?}, of which in collisions {crashed:?}");
            assert!(crashed[0] * 6 < lost[0], "{crashed:?} of {lost:?}");
        }
    }

    #[test]
    fn a_player_changes_sides_and_leaves_their_ship_to_the_computer() {
        let mut w = World::with_rules(Rules::battle(), 4);
        let mut me = w.take_ship(Team::Blue).unwrap();
        w.ships[me].kills = 3;
        let count = w.ships.len();
        for team in [Team::Red, Team::Blue, Team::Red] {
            let old = me;
            me = w.change_side(old, team);
            assert!(me != old && !w.ships[old].human && w.squad(old) == [NO_TARGET; SQUAD]);
            assert!(w.ships[me].human && w.ships[me].team == team && w.ships[me].kills == 3 && w.ships[me].hull > 0.0);
            assert_eq!(w.change_side(me, team), me);
            (0..60).for_each(|_| w.step());
            assert!(w.squad(me).iter().all(|&i| i != NO_TARGET && w.ships[i as usize].team == team));
        }
        assert_eq!(w.ships.len(), count);
    }
}
