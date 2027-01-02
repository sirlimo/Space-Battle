//! The rooms of a frigate: where one can walk, what stands there, and who
//! works there.
//!
//! All of it is in the ship's axes. A room is a box along the ship whose sides may
//! slant. Two of them that touch are open to each other over the wall they share.

use std::sync::LazyLock;

use battle_core::guns::mounts;
use battle_core::math::{Vec3, vec3};
use battle_core::parts::{Model, mouth};

use crate::mesh::bridge::{self, Pose, Sailor};
use crate::mesh::frigates::floor;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Room {
    Corridor,
    Engines,
    Hangar,
    Hole,
    Energy,
    Shields,
    Gravity,
    Workshop,
    Ammo,
    Radar,
    Comms,
    /// Of motherships only.
    Plaza,
    Mess,
    Quarters,
    Garden,
    War,
    Cargo,
    Gunnery,
    Observatory,
    /// Where one waits for the shuttle.
    Station,
    /// A doorway, whose doors slide open for whoever comes.
    Door,
    /// The lift goes up and down in it.
    Shaft,
    /// Not a room: an opening on what is outside, or on the bridge.
    Outside,
}

impl Room {
    pub fn name(self) -> &'static str {
        match self {
            Room::Engines => "SALLE DES MOTEURS",
            Room::Hangar => "HANGAR",
            Room::Hole => "SALLE DU TROU NOIR",
            Room::Energy => "ÉNERGIE",
            Room::Shields => "BOUCLIERS",
            Room::Gravity => "GRAVITÉ",
            Room::Workshop => "ATELIER",
            Room::Ammo => "MUNITIONS",
            Room::Radar => "RADAR",
            Room::Comms => "COMMUNICATIONS",
            Room::Plaza => "GRANDE PLACE",
            Room::Mess => "RÉFECTOIRE",
            Room::Quarters => "QUARTIERS DE L'ÉQUIPAGE",
            Room::Garden => "JARDIN",
            Room::War => "SALLE DE GUERRE",
            Room::Cargo => "SOUTE",
            Room::Gunnery => "SALLE DE TIR",
            Room::Observatory => "OBSERVATOIRE",
            Room::Station => "STATION DE LA NAVETTE",
            Room::Shaft => "ASCENSEUR",
            Room::Corridor | Room::Door | Room::Outside => "",
        }
    }
}

pub struct Zone {
    pub room: Room,
    pub z: [f32; 2],
    /// Left and right, then floor and ceiling, at each end.
    pub x: [[f32; 2]; 2],
    pub y: [[f32; 2]; 2],
    /// One sees through its floor.
    pub glass: bool,
}

impl Zone {
    fn new(room: Room, z: [f32; 2], x: [f32; 2], y: [f32; 2]) -> Zone {
        Zone { room, z, x: [x; 2], y: [y; 2], glass: false }
    }
    fn share(&self, z: f32) -> f32 {
        ((z - self.z[0]) / (self.z[1] - self.z[0])).clamp(0.0, 1.0)
    }
    /// Left and right there.
    pub fn sides(&self, z: f32) -> [f32; 2] {
        let t = self.share(z);
        [0, 1].map(|i| self.x[0][i] + (self.x[1][i] - self.x[0][i]) * t)
    }
    /// Floor and ceiling there.
    pub fn heights(&self, z: f32) -> [f32; 2] {
        let t = self.share(z);
        [0, 1].map(|i| self.y[0][i] + (self.y[1][i] - self.y[0][i]) * t)
    }
    pub fn holds(&self, x: f32, z: f32) -> bool {
        let [low, high] = self.sides(z);
        (self.z[0]..=self.z[1]).contains(&z) && (low..=high).contains(&x)
    }
    pub fn middle(&self) -> Vec3 {
        let z = (self.z[0] + self.z[1]) * 0.5;
        let ([a, b], [low, _]) = (self.sides(z), self.heights(z));
        vec3((a + b) * 0.5, low, z)
    }
    pub fn walkable(&self) -> bool {
        !matches!(self.room, Room::Shaft | Room::Outside)
    }
}

/// What stands in a room. It is drawn in `mesh::rooms`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// A desk with screens, in front of someone at its place.
    Console,
    /// One of the reactors, along the ship.
    Reactor,
    Column,
    Emitter,
    Rings,
    Bench,
    Drone,
    Shells,
    Projector,
    Mast,
    Crates,
    Fighter,
    Tree,
    Seat,
    /// A table with its benches.
    Table,
    Bunks,
    Planter,
}

pub struct Prop {
    pub kind: Kind,
    pub at: Vec3,
    /// In quarter turns to the right.
    pub turn: i32,
    /// How many times bigger than on a frigate.
    pub size: f32,
}

impl Prop {
    /// The room it takes on the floor: left and right, then back and front.
    fn footprint(&self) -> [[f32; 2]; 2] {
        let [w, back, front] = match self.kind {
            Kind::Console => [1.0, -0.5, 1.15],
            Kind::Reactor => [1.9, 7.0, 7.0],
            Kind::Column => [1.9, 1.9, 1.9],
            Kind::Emitter => [2.0, 2.0, 2.0],
            Kind::Rings => [2.0, 2.0, 2.0],
            Kind::Bench => [1.6, 0.5, 0.5],
            Kind::Drone => [0.8, 0.8, 0.8],
            Kind::Shells => [1.0, 3.0, 3.0],
            Kind::Projector => [1.3, 1.3, 1.3],
            Kind::Mast => [0.8, 0.8, 0.8],
            Kind::Crates => [1.4, 1.2, 1.2],
            Kind::Fighter => [5.0, 5.5, 7.5],
            Kind::Tree => [1.7, 1.7, 1.7],
            Kind::Seat => [1.5, 0.45, 0.45],
            Kind::Table => [1.9, 1.25, 1.25],
            Kind::Bunks => [1.1, 0.6, 0.6],
            Kind::Planter => [4.0, 0.9, 0.9],
        };
        let [w, back, front] = [w, back, front].map(|v| v * self.size);
        let (x, z) = (self.at.x, self.at.z);
        match self.turn.rem_euclid(4) {
            0 => [[x - w, x + w], [z - back, z + front]],
            1 => [[x - back, x + front], [z - w, z + w]],
            2 => [[x - w, x + w], [z - front, z + back]],
            _ => [[x - front, x + back], [z - w, z + w]],
        }
    }
    fn blocks(&self, x: f32, z: f32, room: f32) -> bool {
        let [a, b] = self.footprint();
        (a[0] - room..a[1] + room).contains(&x) && (b[0] - room..b[1] + room).contains(&z)
    }
}

/// The way to a gun, by its number: the heavy ones first.
pub struct Ladder {
    pub gun: usize,
    pub at: Vec3,
    pub up: bool,
}

/// Where the shuttle of a mothership stops: the middle of its floor.
pub struct Station {
    pub name: &'static str,
    pub at: Vec3,
}

/// Where what moves people is: the height of the lift, and the shuttle.
#[derive(Clone, Copy)]
pub struct Rides {
    pub lift: f32,
    pub shuttle: Vec3,
}

/// Half the length of the shuttle and of the lift.
pub const CABIN: f32 = 0.9;
/// Out of reach, for ships without a shuttle.
pub const NOWHERE: Vec3 = vec3(0.0, -9000.0, 0.0);

pub struct Deck {
    pub model: Model,
    pub zones: Vec<Zone>,
    pub props: Vec<Prop>,
    pub crew: Vec<Sailor>,
    pub ladders: Vec<Ladder>,
    /// Along the ship, where the lift is, and the floors it stops at.
    pub shaft: [f32; 2],
    pub stops: [f32; 4],
    pub stations: Vec<Station>,
}

/// Half the width of the lift.
pub const SHAFT: f32 = 1.1;
pub const DOOR_HIGH: f32 = 2.8;
/// Height of the corridors.
const LOW: f32 = 2.8;
/// The main deck.
pub const MAIN: f32 = -6.0;
/// The highest step one climbs, and the room one takes.
pub const STEP: f32 = 0.42;
pub const WIDE: f32 = 0.25;

pub fn deck(model: Model) -> &'static Deck {
    static ALL: LazyLock<[Deck; 4]> = LazyLock::new(|| Model::ALL.map(Deck::new));
    &ALL[model as usize]
}

fn blue() -> Vec<Zone> {
    use Room::*;
    let main = [MAIN, MAIN + LOW];
    let fore = [-3.0, -3.0 + LOW];
    let mut all = vec![
        Zone::new(Engines, [-139.0, -116.0], [-16.0, 16.0], [MAIN, 6.0]),
        Zone::new(Door, [-116.0, -114.8], [-1.2, 1.2], main),
        Zone::new(Corridor, [-114.8, -96.0], [-1.8, 1.8], main),
        Zone::new(Corridor, [-86.0, -65.2], [-1.8, 1.8], main),
        Zone::new(Corridor, [-65.2, -61.2], [-16.0, 16.0], main),
        Zone::new(Door, [-61.2, -59.0], [-1.2, 1.2], main),
        Zone::new(Hole, [-59.0, -36.0], [-10.0, 10.0], [MAIN, 9.0]),
        Zone::new(Hole, [-36.0, -28.0], [-6.8, 6.8], [MAIN, 9.0]),
        Zone::new(Outside, [-28.0, -17.0], [-6.3, 6.3], [-5.2, 8.2]),
        Zone::new(Corridor, [33.0, 38.0], [-13.0, 13.0], fore),
        Zone::new(Corridor, [38.0, 64.0], [-1.6, 1.6], fore),
        Zone::new(Gravity, [40.0, 61.0], [-18.0, -2.4], [-3.0, 3.0]),
        Zone::new(Workshop, [40.0, 61.0], [2.4, 18.0], [-3.0, 3.0]),
        Zone::new(Corridor, [64.0, 70.0], [-11.0, 11.0], fore),
        Zone::new(Corridor, [70.0, 73.6], [-1.6, 1.6], fore),
        Zone::new(Door, [73.6, 75.0], [-1.2, 1.2], fore),
        Zone::new(Ammo, [75.0, 95.5], [-12.0, 12.0], [-3.0, 2.6]),
        Zone::new(Door, [95.5, 96.9], [-1.2, 1.2], fore),
        Zone::new(Corridor, [96.9, 100.0], [-1.6, 1.6], fore),
        Zone::new(Corridor, [100.0, 104.0], [-9.0, 9.0], fore),
    ];
    for s in [-1.0f32, 1.0] {
        let across = |a: f32, b: f32| if s > 0.0 { [a, b] } else { [-b, -a] };
        all.push(Zone::new(Hangar, [-108.0, -66.0], across(5.0, 28.2), [MAIN, 7.0]));
        all.push(Zone::new(Door, [-61.2, -59.0], across(12.6, 15.0), main));
        all.push(Zone::new(if s < 0.0 { Energy } else { Shields }, [-59.0, -28.0], across(11.0, 21.5), [MAIN, 7.0]));
        all.push(Zone::new(Door, [49.0, 51.4], across(1.6, 2.4), fore));
        // Over the tunnel of the black hole, seen through a floor of glass.
        let stairs = |z, a: f32, b: f32| Zone { room: Corridor, z, x: [across(7.0, 9.6); 2], y: [[a, a + LOW], [b, b + LOW]], glass: false };
        all.push(stairs([-36.0, -10.0], MAIN, 20.0));
        all.push(Zone { glass: true, ..stairs([-10.0, 10.0], 20.0, 20.0) });
        all.push(stairs([10.0, 33.0], 20.0, -3.0));
    }
    all
}

fn red() -> Vec<Zone> {
    use Room::*;
    let main = [MAIN, MAIN + LOW];
    let mut all = vec![
        Zone::new(Engines, [-162.0, -138.0], [-16.0, 16.0], [MAIN, 6.0]),
        Zone::new(Door, [-138.0, -136.6], [-1.2, 1.2], main),
        Zone::new(Corridor, [-136.6, -126.0], [-1.8, 1.8], main),
        Zone::new(Corridor, [-116.0, -89.0], [-1.8, 1.8], main),
        Zone::new(Corridor, [-89.0, -83.0], [-31.0, 31.0], main),
        Zone::new(Door, [-83.0, -81.5], [-1.2, 1.2], main),
        Zone::new(Hole, [-81.5, -49.0], [-11.0, 11.0], [MAIN, 9.0]),
        Zone::new(Outside, [-49.0, -47.0], [-10.0, 10.0], [-5.2, 8.2]),
    ];
    for s in [-1.0f32, 1.0] {
        let across = |a: f32, b: f32| if s > 0.0 { [a, b] } else { [-b, -a] };
        all.push(Zone { room: Hangar, z: [-132.0, -91.0], x: [across(5.0, 32.6), across(5.0, 37.0)], y: [[MAIN, 7.0]; 2], glass: false });
        all.push(Zone::new(Door, [-83.0, -81.5], across(17.6, 20.0), main));
        all.push(Zone::new(if s < 0.0 { Energy } else { Shields }, [-81.5, -49.0], across(12.0, 25.4), [MAIN, 8.0]));
        // Along the middle of the prong.
        let mut along = |room, z: [f32; 2], c: [f32; 2], half: f32, y: [[f32; 2]; 2]| {
            all.push(Zone { room, z, x: c.map(|c| across(c - half, c + half)), y, glass: false });
        };
        let fore = [[-3.0, -3.0 + LOW]; 2];
        along(Corridor, [-83.0, -46.0], [28.1, 31.0], 1.4, [main, fore[0]]);
        along(Corridor, [-46.0, -38.0], [31.0, 33.0], 1.4, fore);
        along(Door, [-38.0, -36.0], [33.0, 33.5], 1.2, fore);
        let (first, second) = if s < 0.0 { (Gravity, Corridor) } else { (Workshop, Ammo) };
        along(first, [-36.0, -26.0], [33.5, 36.0], 6.8, [[-3.0, 5.0]; 2]);
        along(first, [-26.0, -6.0], [36.0, 39.0], 6.8, [[-3.0, 5.0]; 2]);
        along(Door, [-6.0, -4.6], [39.0, 38.9], 1.2, fore);
        along(Corridor, [-4.6, 15.6], [38.9, 38.1], 1.5, fore);
        if second == Ammo {
            along(Door, [15.6, 17.0], [38.1, 38.0], 1.2, fore);
            along(Ammo, [17.0, 45.0], [38.0, 33.7], 6.0, [[-3.0, 3.6]; 2]);
            along(Door, [45.0, 46.4], [33.7, 33.4], 1.2, fore);
        } else {
            along(Corridor, [15.6, 46.4], [38.1, 33.4], 1.5, fore);
        }
        along(Corridor, [46.4, 59.0], [33.4, 31.0], 1.6, fore);
    }
    all
}

/// Where one climbs to each gun: along the ship and below or not for the gun,
/// then how far to the side and along for the ladder.
const BLUE_WAYS: [(f32, bool, f32, f32); 8] = [
    (102.0, false, 7.5, 102.0),
    (68.0, false, 9.0, 68.4),
    (-120.0, false, 14.6, -118.4),
    (-90.0, false, 8.3, -89.3),
    (36.0, false, 11.0, 36.0),
    (-108.0, true, 13.0, -106.0),
    (-50.0, true, 13.0, -50.0),
    (66.0, true, 5.6, 65.4),
];
const RED_WAYS: [(f32, bool, f32, f32); 8] = [
    (8.0, false, 38.4, 8.0),
    (-70.0, false, 15.6, -71.0),
    (-126.0, false, 25.0, -129.6),
    (-120.0, false, 8.3, -119.3),
    (56.0, false, 31.5, 57.2),
    (-126.0, true, 19.0, -129.6),
    (-76.0, true, 14.4, -77.5),
    (56.0, true, 32.2, 53.0),
];

/// Left and right of the shuttle's middle.
const TRACK: f32 = -7.5;
/// The name of each station, and where its doors are along the ship.
const STATIONS: [(&str, f32); 4] = [("Moteurs et hangars", -470.0), ("Grande place", -224.0), ("Ateliers", 150.0), ("Proue", 530.0)];

fn in_cabin([x, z]: [f32; 2], cabin: Vec3) -> bool {
    (x - cabin.x).abs() <= SHAFT && (z - cabin.z).abs() <= CABIN
}

/// The same rooms for both motherships.
fn mother() -> Vec<Zone> {
    use Room::*;
    let door = [MAIN, MAIN + LOW];
    let hall = [MAIN, MAIN + 4.6];
    let mut all = vec![
        Zone::new(Engines, [-620.0, -476.0], [-70.0, 70.0], [MAIN, 40.0]),
        Zone::new(Door, [-476.0, -474.6], [-1.2, 1.2], door),
        Zone::new(Corridor, [-474.6, -470.0], [-1.8, 1.8], door),
        Zone::new(Station, [-470.0, -456.0], [-24.0, 24.0], hall),
        Zone::new(Garden, [-474.0, -434.0], [-150.0, -25.4], [MAIN, 26.0]),
        Zone::new(Door, [-464.0, -461.6], [-25.4, -24.0], door),
        Zone::new(War, [-474.0, -434.0], [25.4, 80.0], [MAIN, 8.0]),
        Zone::new(Door, [-464.0, -461.6], [24.0, 25.4], door),
        // The avenue, on both sides of the lift.
        Zone::new(Corridor, [-456.0, -346.0], [-4.0, 4.0], hall),
        Zone::new(Corridor, [-336.0, -225.4], [-4.0, 4.0], hall),
        Zone::new(Door, [-225.4, -224.0], [-1.2, 1.2], door),
        Zone::new(Plaza, [-224.0, -130.0], [-40.0, 40.0], [MAIN, 40.0]),
        Zone::new(Door, [-130.0, -128.6], [-1.2, 1.2], door),
        Zone::new(Hole, [-128.6, -92.0], [-30.0, 30.0], [MAIN, 20.0]),
        Zone::new(Outside, [-92.0, -86.0], [-29.0, 29.0], [-5.2, 19.0]),
        // Beyond the black hole.
        Zone::new(Station, [150.0, 164.0], [-24.0, 24.0], hall),
        Zone::new(Corridor, [164.0, 345.0], [-3.0, 3.0], hall),
        Zone::new(Station, [530.0, 540.0], [-14.0, 14.0], hall),
        Zone::new(Door, [540.0, 541.4], [-1.2, 1.2], door),
        Zone::new(Observatory, [541.4, 596.0], [-20.0, 20.0], [MAIN, 12.0]),
        Zone::new(Outside, [596.0, 597.0], [-19.0, 19.0], [-5.2, 11.0]),
    ];
    for (_, z) in STATIONS {
        all.push(Zone::new(Shaft, [z - 2.0 * CABIN, z], [TRACK - SHAFT, TRACK + SHAFT], door));
    }
    for s in [-1.0f32, 1.0] {
        let across = |a: f32, b: f32| if s > 0.0 { [a, b] } else { [-b, -a] };
        fn either<T>(s: f32, left: T, right: T) -> T {
            if s < 0.0 { left } else { right }
        }
        let mut add = |room, z: [f32; 2], x: [f32; 2], y: [f32; 2]| all.push(Zone::new(room, z, x, y));
        add(Hangar, [-430.0, -230.0], across(5.0, 184.0), [MAIN, 40.0]);
        for z in [-424.0, -240.0] {
            add(Door, [z, z + 2.4], across(4.0, 5.0), door);
        }
        add(either(s, Energy, Shields), [-600.0, -484.0], across(71.4, 150.0), [MAIN, 50.0]);
        add(Door, [-500.0, -497.6], across(70.0, 71.4), door);
        add(either(s, Mess, Quarters), [-222.0, -134.0], across(41.4, 83.0), [MAIN, 1.5]);
        for z in [-212.0, -150.0] {
            add(Door, [z, z + 2.4], across(40.0, 41.4), door);
        }
        add(Gunnery, [-127.0, -98.0], across(31.4, 90.0), [MAIN, 1.0]);
        add(Door, [-120.0, -117.6], across(30.0, 31.4), door);
        add(either(s, Gravity, Workshop), [170.0, 230.0], across(4.4, 76.0), either(s, [MAIN, 30.0], [MAIN, 10.0]));
        add(either(s, Ammo, Cargo), [236.0, 300.0], across(4.4, 76.0), either(s, [MAIN, 6.0], [MAIN, 14.0]));
        add(Gunnery, [306.0, 336.0], across(4.4, 50.0), [MAIN, 1.0]);
        for z in [199.0, 267.0, 320.0] {
            add(Door, [z, z + 2.4], across(3.0, 4.4), door);
        }
    }
    all
}

impl Deck {
    fn new(model: Model) -> Deck {
        let Vec3 { y: top, z: middle, .. } = floor(model);
        let (mut zones, foot) = match model {
            Model::Slim => (blue(), 14.0),
            Model::Fork => (red(), 13.0),
            _ => (mother(), top - 36.0),
        };
        let neck = foot + (top - foot) * 0.42;
        let stops = [MAIN, neck + 1.0, neck + 8.6, top];
        let shaft = [middle - 12.2, middle - 10.4];
        // Around the lift.
        let main = [MAIN, MAIN + LOW];
        let (back, front) = (middle - 16.0, middle - 6.0);
        zones.push(Zone::new(Room::Shaft, shaft, [-SHAFT, SHAFT], [MAIN, top + DOOR_HIGH]));
        zones.push(Zone::new(Room::Corridor, [back, shaft[0]], [-4.0, 4.0], main));
        zones.push(Zone::new(Room::Corridor, [shaft[1], front], [-4.0, 4.0], main));
        for x in [[-4.0, -SHAFT], [SHAFT, 4.0]] {
            zones.push(Zone::new(Room::Corridor, shaft, x, main));
        }
        for x in [[-5.0, -4.0], [4.0, 5.0]] {
            zones.push(Zone::new(Room::Door, [middle - 9.4, middle - 7.0], x, main));
        }
        zones.push(Zone::new(Room::Radar, [shaft[1], middle + 6.0], [-5.6, 5.6], [stops[1], stops[1] + 6.0]));
        zones.push(Zone::new(Room::Comms, [shaft[1], middle + 5.0], [-5.0, 5.0], [stops[2], stops[2] + 4.2]));
        zones.push(Zone::new(Room::Outside, [shaft[1], shaft[1] + 0.3], [-SHAFT, SHAFT], [top, top + DOOR_HIGH]));
        // The hangars open on space.
        for right in [false, true] {
            let m = mouth(model, right);
            let out = |x: f32| if right { [x, x + 1.0] } else { [x - 1.0, x] };
            let hangar = |z: f32| zones.iter().find(|h| h.room == Room::Hangar && (h.x[0][0] > 0.0) == right).map_or(0.0, |h| h.sides(z)[usize::from(right)]);
            let x = m.z.map(|z| out(hangar(z)));
            zones.push(Zone { room: Room::Outside, z: m.z, x, y: [m.y; 2], glass: false });
        }
        let ways = if model == Model::Slim { &BLUE_WAYS } else { &RED_WAYS };
        let m = mounts(model);
        let mut ladders: Vec<Ladder> = Vec::new();
        for (gun, m) in m.heavy.iter().chain(&m.flak).enumerate() {
            if model.mother() {
                // In four rooms, one on each side aft and forward.
                let (fore, s) = (m.pos.z > 0.0, m.pos.x.signum());
                let before = ladders.iter().filter(|l: &&Ladder| (l.at.z > 0.0, l.at.x.signum()) == (fore, s)).count() as f32;
                let at = if fore { vec3(s * (12.0 + 13.0 * before), MAIN, 330.0) } else { vec3(s * (40.0 + 10.0 * before), MAIN, -102.0) };
                ladders.push(Ladder { gun, at, up: !m.below });
                continue;
            }
            let Some(w) = ways.iter().find(|w| w.0 == m.pos.z && w.1 == m.below) else { continue };
            let (x, z) = (w.2 * m.pos.x.signum(), w.3);
            let up = zones.iter().find(|k| k.walkable() && k.holds(x, z) && m.pos.y < 45.0).map_or(top, |k| k.heights(z)[0]);
            ladders.push(Ladder { gun, at: vec3(x, up, z), up: !m.below });
        }
        let stations = if model.mother() { STATIONS.map(|(name, z)| Station { name, at: vec3(TRACK, MAIN, z - CABIN) }).into() } else { Vec::new() };
        let mut d = Deck { model, zones, props: Vec::new(), crew: Vec::new(), ladders, shaft, stops, stations };
        if model.mother() { d.furnish_mother() } else { d.furnish() }
        d
    }

    fn furnish(&mut self) {
        let mut done: Vec<(Room, bool)> = Vec::new();
        for n in 0..self.zones.len() {
            let k = &self.zones[n];
            let (m, room, [z0, z1]) = (k.middle(), k.room, k.z);
            // A room may be made of several boxes.
            if done.contains(&(room, m.x > 0.0)) && room != Room::Corridor {
                continue;
            }
            done.push((room, m.x > 0.0));
            let y = m.y;
            let s = if m.x < 0.0 { -1.0 } else { 1.0 };
            let (props, crew) = (&mut self.props, &mut self.crew);
            let mut put = |kind, x: f32, z: f32, turn: i32| props.push(Prop { kind, at: vec3(x, y, z), turn, size: 1.0 });
            let mut man = |x: f32, z: f32, turn: f32, pose, officer| crew.push(Sailor { at: vec3(x, y, z), turn, pose, officer });
            let quarter = std::f32::consts::FRAC_PI_2;
            match room {
                Room::Engines => {
                    for x in [-11.0, -4.6, 4.6, 11.0] {
                        put(Kind::Reactor, x, z0 + 8.0, 0);
                    }
                    for x in [-7.8, 7.8] {
                        put(Kind::Console, x, z1 - 4.4, 2);
                        man(x, z1 - 4.4, 2.0 * quarter, Pose::Seated, false);
                    }
                    man(-2.6, z1 - 5.0, 2.6, Pose::Standing, true);
                    man(0.0, z0 + 8.0, 0.0, Pose::Walking(5.0), false);
                }
                Room::Hole => {
                    // The part next to the window comes last on the blue one.
                    let front = if self.model == Model::Slim { z1 } else { z1 - 7.0 };
                    for x in [-3.4, 3.4] {
                        put(Kind::Console, x, front - 3.4, 0);
                        man(x, front - 3.4, 0.0, Pose::Seated, false);
                        put(Kind::Console, x * 2.2, z0 + 6.0, if x < 0.0 { 3 } else { 1 });
                        man(x * 2.2, z0 + 6.0, quarter * x.signum(), Pose::Seated, false);
                    }
                    put(Kind::Projector, 0.0, z0 + 9.0, 0);
                    man(1.9, z0 + 11.0, 3.6, Pose::Standing, true);
                }
                Room::Energy | Room::Shields => {
                    let far = m.z + 6.0;
                    put(if room == Room::Energy { Kind::Column } else { Kind::Emitter }, m.x, far, 0);
                    put(Kind::Console, m.x + s * 1.6, far - 6.5, 0);
                    man(m.x + s * 1.6, far - 6.5, 0.0, Pose::Seated, false);
                    put(Kind::Console, m.x, far + 5.4, 2);
                    man(m.x, far + 5.4, 2.0 * quarter, Pose::Seated, false);
                    man(m.x - s * 3.2, far - 3.0, 0.6 * s, Pose::Standing, true);
                }
                Room::Gravity => {
                    // On the red frigate, this is only the first of two boxes.
                    let z = if self.model == Model::Slim { m.z } else { z1 + 6.0 };
                    let x = if self.model == Model::Slim { m.x } else { m.x - 2.0 };
                    put(Kind::Rings, x, z, 0);
                    put(Kind::Console, x, z - 6.0, 0);
                    man(x, z - 6.0, 0.0, Pose::Seated, false);
                    put(Kind::Console, x + 1.4, z + 5.6, 2);
                    man(x + 1.4, z + 5.6, 2.0 * quarter, Pose::Seated, false);
                    man(x + 3.6, z - 1.0, -quarter, Pose::Standing, true);
                }
                Room::Workshop => {
                    let (x, z) = if self.model == Model::Slim { (m.x, m.z) } else { (m.x + 1.6, z1 + 5.0) };
                    put(Kind::Bench, x, z, 0);
                    man(x, z - 0.95, 0.0, Pose::Standing, false);
                    put(Kind::Bench, x, z - 6.0, 0);
                    man(x + 0.6, z - 5.0, 2.0 * quarter, Pose::Standing, false);
                    for (dx, dz) in [(-2.4, 7.0), (0.6, 7.0), (3.4, 7.0)] {
                        put(Kind::Drone, x + dx, z + dz, 0);
                    }
                    put(Kind::Crates, x + 4.0, z - 3.0, 0);
                    man(x + 2.2, z + 4.5, 0.2, Pose::Standing, true);
                }
                Room::Ammo => {
                    for x in [-1.0, 1.0] {
                        for z in [z0 + 5.0, z1 - 5.0] {
                            let [a, b] = k.sides(z);
                            put(Kind::Shells, (a + b) * 0.5 + x * ((b - a) * 0.5 - 2.4), z, 0);
                        }
                    }
                    if self.model == Model::Slim {
                        put(Kind::Shells, -4.6, m.z, 0);
                        put(Kind::Shells, 4.6, m.z, 0);
                    }
                    man(m.x - 2.4, z0 + 2.4, 1.2, Pose::Standing, false);
                    man(m.x + 2.2, m.z + 5.5, -2.2, Pose::Standing, false);
                }
                Room::Radar => {
                    put(Kind::Projector, 0.0, m.z + 1.4, 0);
                    for (x, turn) in [(-3.4, 3), (3.4, 1)] {
                        for z in [m.z - 2.2, m.z + 2.6] {
                            put(Kind::Console, x, z, turn);
                            man(x, z, quarter * x.signum(), Pose::Seated, false);
                        }
                    }
                    man(1.4, m.z + 4.2, 3.4, Pose::Standing, true);
                }
                Room::Comms => {
                    put(Kind::Mast, 0.0, m.z + 1.2, 0);
                    for (x, turn) in [(-2.8, 3), (2.8, 1)] {
                        for z in [m.z - 2.4, m.z + 2.0] {
                            put(Kind::Console, x, z, turn);
                            man(x, z, quarter * x.signum(), Pose::Seated, false);
                        }
                    }
                    man(-0.9, m.z + 4.6, 2.6, Pose::Standing, true);
                }
                Room::Hangar => {
                    for z in [z0 + 13.5, z0 + 30.0] {
                        put(Kind::Fighter, s * 17.0, z, if s > 0.0 { 1 } else { 3 });
                    }
                    for x in [8.0, 12.0] {
                        put(Kind::Crates, s * x, z1 - 2.2, 0);
                    }
                    man(s * 9.2, z0 + 21.5, 1.1 * s, Pose::Standing, false);
                    man(s * 23.5, z0 + 25.0, -1.9 * s, Pose::Standing, false);
                    man(s * 7.3, m.z, 0.0, Pose::Walking(9.0), true);
                }
                _ => {}
            }
        }
        self.crew.push(Sailor { at: vec3(-0.9, MAIN, self.shaft[1] + 13.0), turn: 0.0, pose: Pose::Walking(6.0), officer: false });
    }

    /// What stands in the rooms of a mothership: the same things, more of them, and
    /// some of them giants.
    fn furnish_mother(&mut self) {
        use std::f32::consts::{FRAC_PI_2, PI};
        let (props, crew) = (&mut self.props, &mut self.crew);
        let mut put = |kind, x: f32, z: f32, turn: i32, size: f32| props.push(Prop { kind, at: vec3(x, MAIN, z), turn, size });
        let mut man = |x: f32, z: f32, turn: f32, pose, officer| crew.push(Sailor { at: vec3(x, MAIN, z), turn, pose, officer });
        let mut desk = |x: f32, z: f32, turn: i32| {
            put(Kind::Console, x, z, turn, 1.0);
            man(x, z, turn as f32 * FRAC_PI_2, Pose::Seated, false);
        };
        // Desks first.
        for i in 0..6 {
            let x = -37.5 + 15.0 * i as f32;
            desk(x, -486.0, 2);
        }
        for s in [-1.0, 1.0] {
            for i in 0..4 {
                desk(s * (86.0 + 12.0 * i as f32), -512.0, 2);
            }
            for i in 0..5 {
                desk(s * (6.0 + 4.6 * i as f32), -98.0, 0);
                desk(s * (38.0 + 10.0 * i as f32), -114.0, if i % 2 == 0 { 0 } else { 2 });
            }
            for i in 0..3 {
                desk(s * (12.0 + 12.0 * i as f32), 314.0, 2);
                desk(s * (6.0 + 5.0 * i as f32), 588.0, 0);
            }
            for z in [-466.0, -454.0, -442.0] {
                desk(52.7 + s * 20.0, z, if s > 0.0 { 1 } else { 3 });
            }
        }
        for z in [184.0, 216.0] {
            desk(-14.0, z, 3);
        }
        // Giants.
        for x in [-50.0, -24.0, 24.0, 50.0] {
            put(Kind::Reactor, x, -550.0, 0, 4.6);
        }
        put(Kind::Column, -111.0, -550.0, 0, 4.2);
        put(Kind::Emitter, 111.0, -550.0, 0, 7.0);
        put(Kind::Rings, -44.0, 200.0, 0, 6.0);
        put(Kind::Projector, 52.7, -454.0, 0, 3.4);
        put(Kind::Projector, 0.0, -112.0, 0, 2.6);
        put(Kind::Projector, 0.0, 570.0, 0, 2.2);
        for s in [-1.0f32, 1.0] {
            // Rows of fighters, a way between them from the doors to the field.
            for x in [66.0, 104.0, 142.0] {
                for i in 0..8 {
                    let z = -418.0 + 24.0 * i as f32 + if i > 3 { 6.0 } else { 0.0 };
                    put(Kind::Fighter, s * x, z, if s > 0.0 { 1 } else { 3 }, 1.0);
                }
            }
            put(Kind::Fighter, s * 42.0, -330.0, if s > 0.0 { 1 } else { 3 }, 1.0);
            for i in 0..9 {
                let z = -416.0 + 22.0 * i as f32;
                if (z + 340.0).abs() > 12.0 {
                    put(Kind::Crates, s * 16.0, z, i % 4, 1.5);
                    put(Kind::Crates, s * 21.0, z + 2.0, (i + 1) % 4, 1.0);
                }
            }
            for (i, x) in [54.0, 85.0, 123.0].into_iter().enumerate() {
                man(s * x, -330.0 + 9.0 * i as f32, 0.0, Pose::Walking(40.0), i == 1);
                man(s * (x - 1.0), -388.0, 1.6 * s, Pose::Standing, false);
                man(s * (x - 1.0), -270.0, -1.2 * s, Pose::Standing, false);
            }
            man(s * 30.0, -300.0, 0.0, Pose::Walking(50.0), true);
            // Plaza.
            for z in [-206.0, -186.0, -166.0, -146.0] {
                put(Kind::Tree, s * 30.0, z, 0, 1.5);
                put(Kind::Tree, s * 14.0, z + 8.0, 0, 2.1);
                put(Kind::Seat, s * 22.0, z, 1, 1.0);
            }
            man(s * 8.0, -180.0, 0.0, Pose::Walking(34.0), s > 0.0);
            man(s * 24.0, -176.0, -1.5 * s, Pose::Standing, false);
            man(s * 25.5, -176.0, 1.5 * s, Pose::Standing, false);
            man(s * 35.0, -170.0, 0.0, Pose::Walking(26.0), false);
            man(s * 20.0, -462.0, -2.0 * s, Pose::Standing, false);
            man(s * 2.6, -285.0, 0.0, Pose::Walking(44.0), s < 0.0);
            man(s * 2.4, -400.0, 0.0, Pose::Walking(44.0), false);
            man(s * 1.6, 250.0, 0.0, Pose::Walking(70.0), false);
            man(s * 11.0, 158.0, 2.0, Pose::Standing, s > 0.0);
        }
        // Around the big engines.
        for x in [-62.0, -37.0, 0.0, 37.0, 62.0] {
            man(x, -550.0, 0.0, Pose::Walking(50.0), x == 0.0);
        }
        for (x, z) in [(-4.0, -500.0), (30.0, -496.0), (-84.0, -500.0), (84.0, -500.0)] {
            man(x, z, PI, Pose::Standing, x < 0.0);
        }
        man(3.0, -104.0, 0.4, Pose::Standing, true);
        man(47.0, -448.0, 2.0, Pose::Standing, true);
        man(58.0, -460.0, -1.0, Pose::Standing, true);
        // Mess and quarters.
        for i in 0..5 {
            for k in 0..10 {
                let (x, z) = (-48.0 - 7.4 * i as f32, -216.0 + 8.4 * k as f32);
                put(Kind::Table, x, z, 0, 1.0);
                if (i * 3 + k) % 4 == 1 {
                    man(x - 3.0, z, FRAC_PI_2, Pose::Standing, false);
                }
                let (x, z) = (-x, z);
                put(Kind::Bunks, x - 3.2, z, 1, 1.0);
                put(Kind::Bunks, x + 1.4, z, 1, 1.0);
                if (i + k * 2) % 5 == 2 {
                    man(x - 0.9, z + 1.6, 0.6, Pose::Standing, false);
                }
            }
        }
        man(-43.3, -176.0, 0.0, Pose::Walking(36.0), false);
        man(42.6, -176.0, 0.0, Pose::Walking(36.0), false);
        // Garden.
        for i in 0..11 {
            for (k, z) in [-468.0, -463.0, -453.0, -448.0, -439.0].into_iter().enumerate() {
                let x = -36.0 - 10.4 * i as f32;
                if k == 4 && i % 2 == 0 {
                    put(Kind::Tree, x, z, 0, 1.2);
                } else {
                    put(Kind::Planter, x, z, 0, 1.0);
                }
            }
        }
        man(-58.0, -457.8, 1.5, Pose::Standing, false);
        man(-96.0, -457.8, -1.5, Pose::Standing, false);
        // Bow: workshop, ammunition, cargo.
        for i in 0..5 {
            let x = 16.0 + 12.0 * i as f32;
            for z in [180.0, 192.0] {
                put(Kind::Bench, x, z, 0, 1.0);
                if i % 2 == 0 {
                    man(x, z - 1.0, 0.0, Pose::Standing, false);
                }
            }
            for z in [212.0, 218.0, 224.0] {
                put(Kind::Drone, x, z, 0, 1.0);
                put(Kind::Drone, x + 4.0, z, 0, 1.0);
            }
            for z in [243.0, 251.0, 259.0, 276.0, 284.0, 292.0] {
                put(Kind::Shells, -x, z, 0, 1.0);
                put(Kind::Crates, x, z, i % 4, 1.9);
            }
        }
        man(-24.0, 267.0, 1.2, Pose::Standing, false);
        man(30.0, 266.0, -1.2, Pose::Standing, true);
        man(28.0, 200.0, 0.3, Pose::Standing, true);
        for z in [552.0, 560.0] {
            put(Kind::Seat, -12.0, z, 0, 1.0);
            put(Kind::Seat, 12.0, z, 0, 1.0);
        }
        man(5.5, 569.0, -FRAC_PI_2, Pose::Standing, true);
        self.furnish_tower();
    }

    /// The radar and the communications, as on frigates.
    fn furnish_tower(&mut self) {
        let of = |room| self.zones.iter().find(|k| k.room == room).map(Zone::middle).unwrap_or(Vec3::ZERO);
        let quarter = std::f32::consts::FRAC_PI_2;
        for (m, kind, aside, at) in [(of(Room::Radar), Kind::Projector, 3.4, [-2.2, 2.6]), (of(Room::Comms), Kind::Mast, 2.8, [-2.4, 2.0])] {
            self.props.push(Prop { kind, at: m + vec3(0.0, 0.0, 1.3), turn: 0, size: 1.0 });
            for (x, turn) in [(-aside, 3), (aside, 1)] {
                for z in at {
                    let at = m + vec3(x, 0.0, z);
                    self.props.push(Prop { kind: Kind::Console, at, turn, size: 1.0 });
                    self.crew.push(Sailor { at, turn: quarter * x.signum(), pose: Pose::Seated, officer: false });
                }
            }
            self.crew.push(Sailor { at: m + vec3(-0.9, 0.0, 4.4), turn: 2.8, pose: Pose::Standing, officer: true });
        }
    }

    /// The floors there: one may walk above another.
    fn floors(&self, x: f32, z: f32, rides: Rides) -> impl Iterator<Item = f32> {
        let up = floor(self.model);
        let cabin = (x.abs() <= SHAFT && (self.shaft[0]..=self.shaft[1]).contains(&z)).then_some(rides.lift);
        let shuttle = in_cabin([x, z], rides.shuttle).then_some(rides.shuttle.y);
        let bridge = bridge::floor_at(x, z - up.z).map(|y| y + up.y);
        self.zones.iter().filter(move |k| k.walkable() && k.holds(x, z)).map(move |k| k.heights(z)[0]).chain(cabin).chain(shuttle).chain(bridge)
    }

    /// The floor there for someone who comes from this height.
    pub fn floor_at(&self, x: f32, z: f32, from: f32, rides: Rides) -> Option<f32> {
        self.floors(x, z, rides).filter(|y| (y - from).abs() <= STEP).min_by(|a, b| (a - from).abs().total_cmp(&(b - from).abs()))
    }

    pub fn in_lift(&self, [x, z]: [f32; 2]) -> bool {
        x.abs() <= SHAFT && (self.shaft[0]..=self.shaft[1]).contains(&z)
    }

    /// Can someone who stands at `from` go to `to`? Returns the floor there.
    pub fn free(&self, from: [f32; 2], ground: f32, [x, z]: [f32; 2], rides: Rides) -> Option<f32> {
        let here = self.floor_at(x, z, ground, rides)?;
        // The cabin of the lift only opens ahead.
        let cabin = self.in_lift([x, z]);
        let shuttle = self.in_shuttle([x, z], here, rides);
        for (a, b) in [(WIDE, 0.0), (-WIDE, 0.0), (0.0, WIDE), (0.0, -WIDE)] {
            self.floor_at(x + a, z + b, here, rides)?;
            if self.in_shuttle([x + a, z + b], here, rides) != shuttle && z.max(z + b) <= rides.shuttle.z + CABIN {
                return None;
            }
            if self.in_lift([x + a, z + b]) != cabin && z.max(z + b) <= self.shaft[1] {
                return None;
            }
        }
        // Nobody walks through others, but whoever is too close can leave.
        let clear = |to: [f32; 2], room: f32| {
            let far = (x - to[0]).hypot(z - to[1]);
            far > room || far > (from[0] - to[0]).hypot(from[1] - to[1])
        };
        let up = floor(self.model);
        if ground > up.y - 2.5 {
            let (local, level) = ([x, z - up.z], ground - up.y);
            let others = bridge::crew();
            let still = others.iter().filter(|s| !matches!(s.pose, Pose::Walking(_)) && (s.at.y - level).abs() < 1.0);
            let open = !bridge::desk_at(local[0], local[1], WIDE, level)
                && clear([bridge::SEAT[0], bridge::SEAT[1] + up.z], 0.62)
                && still.into_iter().all(|s| clear([s.at.x, s.at.z + up.z], 0.55));
            return open.then_some(here);
        }
        let near = |y: f32| (y - ground).abs() < 1.5;
        let open = !self.props.iter().any(|p| near(p.at.y) && p.blocks(x, z, WIDE))
            && self.crew.iter().filter(|s| !matches!(s.pose, Pose::Walking(_)) && near(s.at.y)).all(|s| clear([s.at.x, s.at.z], 0.5));
        open.then_some(here)
    }

    /// In the shuttle, wherever it is.
    pub fn in_shuttle(&self, at: [f32; 2], ground: f32, rides: Rides) -> bool {
        in_cabin(at, rides.shuttle) && (ground - rides.shuttle.y).abs() < 1.0
    }

    /// Where the shuttle is once it has come this far along the ship. Between two
    /// stations it runs under the floors, and it goes around the black hole: over it on
    /// the blue ship, beside it on the red one.
    pub fn track(&self, z: f32) -> Vec3 {
        let smooth = |t: f32| { let t = t.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
        let near = self.stations.iter().map(|s| (s.at.z - z).abs()).fold(f32::MAX, f32::min);
        let low = MAIN - 9.0 * smooth((near - 2.0) / 12.0);
        let around = smooth((142.0 - z.abs()) / 44.0);
        if self.model == Model::BlueMother { vec3(TRACK, low + (104.0 - low) * around, z) } else { vec3(TRACK + (-137.0 - TRACK) * around, low, z) }
    }

    pub fn room_at(&self, x: f32, z: f32, ground: f32) -> Room {
        if self.in_lift([x, z]) {
            return Room::Shaft;
        }
        let here = self.zones.iter().filter(|k| k.walkable() && k.holds(x, z));
        here.map(|k| (k.room, (k.heights(z)[0] - ground).abs())).filter(|k| k.1 < 1.0).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(Room::Outside, |k| k.0)
    }

    /// Where someone who has just landed in a hangar stands.
    pub fn landing(&self, right: bool) -> [f32; 2] {
        let k = self.zones.iter().find(|k| k.room == Room::Hangar && (k.x[0][0] > 0.0) == right);
        let (aside, along) = if self.model.mother() { (34.0, 100.0) } else { (21.0, 21.5) };
        k.map_or([0.0; 2], |k| [if right { aside } else { -aside }, k.z[0] + along])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashSet, VecDeque};

    /// Every place where one can go from the admiral's seat.
    fn reached(d: &Deck) -> Vec<Vec3> {
        let grid = if d.model.mother() { 0.4 } else { 0.2 };
        let up = floor(d.model);
        let away = Rides { lift: up.y, shuttle: NOWHERE };
        let start = [bridge::RISE[0], bridge::RISE[1] + up.z];
        let first = d.floors(start[0], start[1], away).fold(f32::MIN, f32::max);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut next = VecDeque::from([(start, first, 3usize)]);
        while let Some((at, ground, stop)) = next.pop_front() {
            let key = ((at[0] / grid).round() as i32, (at[1] / grid).round() as i32, (ground / 0.5).round() as i32, if d.in_lift(at) { stop } else { 9 });
            if !seen.insert(key) {
                continue;
            }
            out.push(vec3(at[0], ground, at[1]));
            if d.in_lift(at) {
                next.extend((0..4).map(|s| (at, d.stops[s], s)));
            }
            // The shuttle waits at the nearest station, and goes to all.
            let near = d.stations.iter().min_by(|a, b| (a.at.z - at[1]).abs().total_cmp(&(b.at.z - at[1]).abs()));
            let shuttle = near.map_or(NOWHERE, |s| s.at);
            if d.in_shuttle(at, ground, Rides { shuttle, ..away }) {
                next.extend(d.stations.iter().map(|s| ([at[0], at[1] - shuttle.z + s.at.z], s.at.y, stop)));
            }
            let lift = if d.in_lift(at) { d.stops[stop] } else { d.stops.into_iter().min_by(|a, b| (a - ground).abs().total_cmp(&(b - ground).abs())).unwrap() };
            for (a, b) in [(grid, 0.0), (-grid, 0.0), (0.0, grid), (0.0, -grid)] {
                let to = [at[0] + a, at[1] + b];
                if let Some(y) = d.free(at, ground, to, Rides { lift, shuttle }) {
                    let stop = (0..4).find(|&s| (d.stops[s] - y).abs() < 0.1).unwrap_or(stop);
                    next.push_back((to, y, stop));
                }
            }
        }
        out
    }

    #[test]
    fn one_walks_to_every_room_and_every_gun() {
        for team in Model::ALL {
            let d = deck(team);
            let all = reached(d);
            println!("{team:?}: {} places, {} zones", all.len(), d.zones.len());
            for k in d.zones.iter().filter(|k| k.walkable()) {
                let been = all.iter().any(|p| k.holds(p.x, p.z) && (k.heights(p.z)[0] - p.y).abs() < 0.3);
                assert!(been, "{team:?}: no way to {:?} at {:?}", k.room, k.z);
            }
            assert_eq!(d.ladders.len(), 16);
            for l in &d.ladders {
                let near = all.iter().map(|p| (*p - l.at).length()).fold(f32::MAX, f32::min);
                assert!(near < 0.9, "{team:?}: gun {} at {:?} is {near} away", l.gun, l.at);
            }
            for right in [false, true] {
                let [x, z] = d.landing(right);
                assert!(all.iter().any(|p| (*p - vec3(x, MAIN, z)).length() < 0.4), "{team:?} {right}");
            }
        }
    }

    #[test]
    fn nothing_stands_in_a_wall_or_in_something_else() {
        for model in [Model::BlueMother, Model::RedMother] {
            let d = deck(model);
            for (n, p) in d.props.iter().enumerate() {
                let [x, z] = p.footprint();
                for (x, z) in [(x[0], z[0]), (x[1], z[0]), (x[0], z[1]), (x[1], z[1])] {
                    assert!(d.room_at(x, z, p.at.y) == d.room_at(p.at.x, p.at.z, p.at.y), "{:?} at {:?}", p.kind, p.at);
                }
                let other = d.props[..n].iter().find(|o| {
                    let (a, b) = (o.footprint(), p.footprint());
                    (o.at.y - p.at.y).abs() < 1.0 && (0..2).all(|i| a[i][0] < b[i][1] && b[i][0] < a[i][1])
                });
                assert!(other.is_none(), "{:?} at {:?} in {:?} at {:?}", p.kind, p.at, other.map(|o| o.kind), other.map(|o| o.at));
            }
            for s in &d.crew {
                let inside = d.props.iter().find(|p| p.kind != Kind::Console && (p.at.y - s.at.y).abs() < 1.0 && p.blocks(s.at.x, s.at.z, 0.2));
                assert!(inside.is_none() && d.room_at(s.at.x, s.at.z, s.at.y) != Room::Outside, "{:?} stands in {:?}", s.at, inside.map(|p| p.kind));
            }
        }
    }

    #[test]
    fn rooms_fit_in_the_hull() {
        for team in Model::ALL {
            // The blocks of a mothership are coarser.
            let margin = if team.mother() { 9.0 } else { 2.5 };
            for k in deck(team).zones.iter().filter(|k| k.walkable()) {
                for z in k.z {
                    let ([a, b], [low, high]) = (k.sides(z), k.heights(z));
                    for (x, y) in [(a, low), (b, low), (a, high), (b, high)] {
                        let to = vec3(x, y, z);
                        let room = battle_core::parts::hull_blocks(team).iter().any(|h| {
                            let near = |v: f32, low: f32, high: f32| (low - margin..=high + margin).contains(&v);
                            near(x, h.low.x, h.high.x) && near(y, h.low.y, h.high.y) && near(z, h.low.z, h.high.z)
                        });
                        assert!(room, "{team:?} {:?} sticks out at {to:?}", k.room);
                    }
                }
            }
        }
    }
}
