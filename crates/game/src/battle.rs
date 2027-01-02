//! The battle as this player sees it: smooths what arrives from the host,
//! and adds what is only for the eyes, such as shots and explosions.

use std::collections::VecDeque;

use battle_core::ai::lead;
use battle_core::client::ClientView;
use battle_core::guns::{mounts, FLAK_RANGE, Guns, HEAVY, Prey, SHELL_RANGE, SHELL_SPEED, exposure, focus};
use battle_core::math::{Quat, Rng, Vec3, vec3};
use battle_core::parts::{Kind, Part, broken_guns, mouth, parts, strike};
use battle_core::protocol::TICKS_PER_CLIENT_PACKET;
use battle_core::sim::{
    AIM_CONE, AWAY_TICKS, Body, CHANGE_TICKS, Class, DT, FOLD_TICKS, Input, NO_TARGET, RUSH_REST, SHOT_SPEED, SQUAD, TICK_RATE, Team, in_flak, respawn_ticks, segment_gap,
};
use battle_core::state::{Fold, NetState, PART_LEVELS, Pilot, unpack_dir};
use battle_core::parts::{Model, SLICES, ZONES, stern};
use battle_core::rules::Brief;
use battle_core::wrecks::{Chunk, Wreck, chunks};
use session::link::{GuestLink, Status};

use crate::mesh::Shield;
use crate::squad::{Enemy, Field, Leader};

/// The way into a hangar.
pub struct Hangar {
    pub at: Vec3,
    pub right: bool,
    pub far: f32,
    /// The player's fighter is about to go through it.
    pub entering: bool,
    /// Seen from outside, not through the ship.
    open: bool,
}

pub struct Shown {
    pub pos: Vec3,
    pub vel: Vec3,
    pub rot: Quat,
    pub state: NetState,
    /// Seconds since the last visible hit.
    pub since_hit: f32,
    /// Where the wing tips were lately, newest last, and how hard the ship
    /// was turning then.
    pub trail: VecDeque<([Vec3; 2], f32)>,
    /// Seconds before the next point of the trail.
    trail_in: f32,
    /// Of a frigate, see `Battle::work_guns`.
    pub guns: Option<Box<Guns>>,
    /// How well anti-aircraft gunners know its moves, see `guns::exposure`.
    pub exposure: f32,
    /// Where its shield was hit lately, oldest first.
    pub impacts: VecDeque<Impact>,
    /// For frigates: seconds since it came out of a fold.
    pub emerged: f32,
    /// How far its rings have turned, in radians.
    pub spin: f32,
    rushing: bool,
    /// Out of the world, on its way through folded space.
    pub away: bool,
}

/// How far the player is with a trip through folded space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Journey {
    /// The world they came from, or go to, closes to a point ahead: 1 when it is
    /// all around as usual, 0 when nothing is left of it.
    pub mouth: f32,
    /// How bright the other place is, in which they gather speed, 0 to 1, and
    /// for how many seconds they have been there.
    pub plane: f32,
    pub since: f32,
}

impl Journey {
    pub const NONE: Journey = Journey { mouth: 1.0, plane: 0.0, since: 0.0 };

    /// Space draws in, slowly, then faster and faster.
    pub fn closing(t: f32) -> Journey {
        Journey { mouth: 1.0 - t.clamp(0.0, 1.0).powf(1.15), ..Journey::NONE }
    }
    /// `left` is the time before they come out.
    pub fn beyond(since: f32, left: f32) -> Journey {
        let ahead = (1.0 - left / 0.8).clamp(0.0, 1.0);
        Journey { mouth: 0.05 * ahead * ahead, plane: (since / 0.6).min(1.0), since }
    }
    /// The world opens again, this long after they came out.
    pub fn opening(e: f32) -> Journey {
        let t = (e / UNFOLDING).clamp(0.0, 1.0);
        if t >= 1.0 { Journey::NONE } else { Journey { mouth: 0.05 + 0.95 * (1.0 - (1.0 - t).powi(2)) * t.sqrt(), plane: 1.0, since: 10.0 } }
    }
    pub fn under_way(&self) -> bool {
        self.mouth < 0.999
    }
}

/// Seconds in which space unfolds at the end.
const UNFOLDING: f32 = 1.5;
/// A rush leaves this world once this far gathered, and shows the other one at
/// least this long.
/// Ticks between the turrets of a battery, for the eyes only.
pub const SALVO_STEP: u32 = 5;
const LEAVES: f32 = 0.9;
const LEAST_BEYOND: f32 = 1.5;

/// Where a ship has just gone through folded space.
pub struct Mouth {
    pub pos: Vec3,
    pub team: Team,
    pub age: f32,
    pub life: f32,
    /// 1 for a frigate, more for a mothership.
    pub size: f32,
    /// The ship left from here: the space it folded is still to close.
    pub left: bool,
}

/// What is left of a ship.
pub struct Hulk {
    pub wreck: Wreck,
    /// Seconds since the last hit.
    pub age: f32,
    /// When the next explosion runs along it.
    next: f32,
    /// It has broken up.
    pub apart: bool,
}

impl Hulk {
    /// One that was destroyed this long ago, without its explosions.
    pub fn new(wreck: Wreck, age: f32) -> Hulk {
        Hulk { wreck, age, next: f32::MAX, apart: age > wreck.burns() }
    }
    /// How far the explosions have spread from the last hit, in metres.
    fn spread(&self) -> f32 {
        let t = (self.age / self.wreck.burns().max(0.01)).min(1.0);
        (12.0 + 300.0 * t.powf(1.3)) * self.wreck.state.model().scale()
    }
    /// The zones of its hull as the fire leaves them.
    pub fn zones(&self) -> [u8; ZONES] {
        let (state, hit, spread) = (&self.wreck.state, self.wreck.hit(), self.spread());
        std::array::from_fn(|i| {
            let model = state.model();
            let z = stern(model) + ((i % SLICES) as f32 + 0.5) * model.length() / SLICES as f32;
            let far = (z - hit.z).abs() - spread;
            // Pieces keep some of their plates.
            let burnt = if self.apart { (2 + i * 5 % 3) as f32 } else { (far / (12.0 * model.scale())).max(0.0) };
            state.zones[i].min(burnt as u8)
        })
    }
}

/// Something that a shield has just stopped.
pub struct Impact {
    /// In the ship's own axes, on the shield.
    pub at: Vec3,
    pub age: f32,
    pub life: f32,
    pub size: f32,
}

const IMPACTS: usize = 10;

const TRAIL_POINTS: usize = 16;
const TRAIL_STEP: f32 = 0.05;
/// Farther than this from the player, trails could not be seen.
const TRAIL_REACH: f32 = 1500.0;

/// Which of a fighter's two guns still work.
fn guns_left(state: &NetState) -> [bool; 2] {
    [0, 1].map(|i| state.parts[i] > 0)
}

impl Shown {
    pub fn guns_left(&self) -> [bool; 2] {
        guns_left(&self.state)
    }
    /// The parts of one kind and how much is left of each, 0 to 1.
    pub fn parts_of(&self, kind: Kind) -> impl Iterator<Item = f32> {
        let all = parts(self.state.class, self.state.team).iter().zip(self.state.parts);
        all.filter(move |(p, _)| p.kind == kind).map(|(_, left)| left as f32 / PART_LEVELS as f32)
    }
    /// The parts that are destroyed, one bit each.
    pub fn broken(&self) -> u32 {
        (0..parts(self.state.class, self.state.team).len()).filter(|i| self.state.parts[*i] == 0).fold(0, |all, i| all | 1 << i)
    }
    /// Zones of the hull that are open.
    pub fn breaches(&self) -> usize {
        self.state.zones.iter().filter(|z| **z == 0).count()
    }
    /// Is there any part of this kind left?
    pub fn works(&self, kind: Kind) -> bool {
        self.parts_of(kind).any(|left| left > 0.0)
    }

    pub fn wing_tips(&self) -> [Vec3; 2] {
        [-6.6, 6.6].map(|x| self.pos + self.rot.rotate(vec3(x, -0.65, -4.0)))
    }

    /// How hard the ship turns, 0 to 1, seen from how much it slides.
    pub fn strain(&self) -> f32 {
        if self.vel.length() < 40.0 {
            return 0.0;
        }
        let along = self.vel.normalized_or(Vec3::FORWARD).dot(self.rot.rotate(Vec3::FORWARD));
        ((1.0 - along - 0.012) * 18.0).clamp(0.0, 1.0)
    }

    fn leave_trail(&mut self, dt: f32, near: bool) {
        self.trail_in -= dt;
        if self.trail_in > 0.0 {
            return;
        }
        self.trail_in = TRAIL_STEP;
        if !near {
            self.trail.clear();
            return;
        }
        if self.trail.len() == TRAIL_POINTS {
            self.trail.pop_front();
        }
        self.trail.push_back((self.wing_tips(), self.strain()));
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Gun {
    Fighter,
    Flak,
    Heavy,
}

pub struct Tracer {
    pub pos: Vec3,
    pub vel: Vec3,
    pub team: Team,
    pub kind: Gun,
    mine: bool,
    left: f32,
    /// Goes off in the air at the end.
    bursts: bool,
}

pub struct Blast {
    pub pos: Vec3,
    pub age: f32,
    pub life: f32,
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Noise {
    MyShot,
    Shot(Vec3),
    Flak(Vec3),
    /// Heavy guns, and whether they are the player's.
    Volley(Vec3, bool),
    Blast(Vec3, f32),
    IHit,
    ImHit,
    Kill,
    Launch(f32),
    Order,
    /// The player leaves this world for a while, or comes back in a fighter.
    Beyond,
    Back,
    /// Space starts to fold, and a ship comes out.
    Fold(Vec3),
    Emerge(Vec3),
    Rush,
}

pub struct Battle {
    link: Box<dyn GuestLink>,
    view: ClientView,
    clock: f32,
    /// Seconds since anything arrived from the host.
    pub silence: f32,
    ticks: u32,
    pub ships: Vec<Option<Shown>>,
    pub tracers: Vec<Tracer>,
    pub blasts: Vec<Blast>,
    pub mouths: Vec<Mouth>,
    /// Of destroyed ships, and every piece of them.
    pub hulks: Vec<Hulk>,
    pub chunks: Vec<Chunk>,
    pub noises: Vec<Noise>,
    /// Difference between where the player's ship was drawn and where the host
    /// says it is, removed little by little.
    pos_offset: Vec3,
    rot_offset: Quat,
    next_shot: u32,
    /// Anti-aircraft guns shoot too fast to hear every round.
    next_flak_noise: u32,
    prey: Vec<Prey>,
    shields: [Shield; 4],
    /// The ship flown at the last update.
    ship: Option<usize>,
    pub died_at: Option<u32>,
    /// Thrust gathered by braking, see `Body::charge`.
    pub charge: f32,
    launching: bool,
    /// See `Body::warp` and `Body::squeeze`.
    pub warp: f32,
    pub squeeze: f32,
    /// Seconds since the player's frigate began to fold space, smoothed.
    folding: f32,
    /// Seconds that a rush has spent beyond this world, and since it came back.
    beyond: f32,
    back: f32,
    /// The crew flies the player's frigate.
    pub since_i_hit: f32,
    /// The ship that the player hit last.
    last_hit: usize,
    pub since_im_hit: f32,
    pub since_kill: f32,
    /// The last part that the player destroyed, or lost if true.
    pub last_lost: Option<(Kind, bool)>,
    pub since_lost: f32,
    kills: Option<u32>,
    rng: Rng,
}

const NOT_YET: f32 = 1e9;

impl Battle {
    pub fn new(link: Box<dyn GuestLink>) -> Battle {
        Battle {
            link,
            view: ClientView::default(),
            clock: 0.0,
            silence: 0.0,
            ticks: 0,
            ships: Vec::new(),
            tracers: Vec::new(),
            blasts: Vec::new(),
            mouths: Vec::new(),
            hulks: Vec::new(),
            chunks: Vec::new(),
            noises: Vec::new(),
            pos_offset: Vec3::ZERO,
            rot_offset: Quat::IDENTITY,
            next_shot: 0,
            next_flak_noise: 0,
            prey: Vec::new(),
            shields: Model::ALL.map(Shield::new),
            ship: None,
            died_at: None,
            charge: 0.0,
            launching: false,
            warp: 0.0,
            squeeze: 0.0,
            folding: 0.0,
            beyond: 0.0,
            back: NOT_YET,
            since_i_hit: NOT_YET,
            last_hit: usize::MAX,
            since_im_hit: NOT_YET,
            since_kill: NOT_YET,
            last_lost: None,
            since_lost: NOT_YET,
            kills: None,
            rng: Rng::new(9),
        }
    }

    pub fn status(&self) -> Status {
        self.link.status()
    }
    pub fn my_id(&self) -> Option<usize> {
        self.view.own().map(|o| o.ship as usize)
    }
    pub fn me(&self) -> Option<&Shown> {
        self.ships.get(self.my_id()?)?.as_ref()
    }
    /// The rules, and how the battle goes.
    pub fn brief(&self) -> Brief {
        self.view.own().map(|o| o.brief).unwrap_or_default()
    }
    /// Seconds before time runs out, or before the next battle.
    pub fn seconds_left(&self) -> Option<u32> {
        self.brief().seconds_left(self.view.tick)
    }
    pub fn kills(&self) -> u32 {
        self.view.own().map_or(0, |o| o.kills)
    }
    pub fn score(&self) -> [u32; 2] {
        self.view.own().map_or([0; 2], |o| o.score)
    }
    /// The player's wingmen, by place; None where nobody is left to fill it.
    pub fn squad(&self) -> [Option<(usize, &Shown)>; SQUAD] {
        let ids = self.view.own().map_or([NO_TARGET; SQUAD], |o| o.squad);
        ids.map(|id| Some((id as usize, self.ships.get(id as usize)?.as_ref()?)))
    }
    /// Seconds before a ship comes out of this fold.
    pub fn fold_left(&self, fold: &Fold) -> f32 {
        let now = self.view.tick;
        fold.arrival(now).saturating_sub(now) as f32 * DT
    }
    /// How far open it is, 0 to 1.
    pub fn opened(&self, fold: &Fold) -> f32 {
        (1.0 - self.fold_left(fold) / (FOLD_TICKS as f32 * DT)).clamp(0.0, 1.0)
    }
    /// How far a ship there is with drawing space in, 0 to 1, and how long until
    /// it goes.
    pub fn drawn_in(&self, fold: &Fold) -> (f32, f32) {
        const TIME: f32 = (FOLD_TICKS - AWAY_TICKS) as f32 * DT;
        let left = (self.fold_left(fold) - AWAY_TICKS as f32 * DT).max(0.0);
        ((1.0 - left / TIME).clamp(0.0, 1.0), left)
    }
    /// Is the player on a trip through folded space?
    pub fn journey(&self) -> Journey {
        let Some(me) = self.me().filter(|m| m.state.alive()) else { return Journey::NONE };
        if me.state.class.big() {
            const TOTAL: f32 = FOLD_TICKS as f32 * DT;
            const BEYOND: f32 = AWAY_TICKS as f32 * DT;
            return match me.state.fold {
                Some(_) if self.folding < TOTAL - BEYOND => Journey::closing(self.folding / (TOTAL - BEYOND)),
                Some(_) => Journey::beyond(self.folding - (TOTAL - BEYOND), TOTAL - self.folding),
                None => Journey::opening(me.emerged),
            };
        }
        if self.beyond > 0.0 {
            Journey::beyond(self.beyond, 1.0)
        } else if self.back < UNFOLDING {
            Journey::opening(self.back)
        } else {
            Journey::closing(self.warp.max(0.0) / LEAVES)
        }
    }
    /// Seconds before the player's frigate can fold space again.
    pub fn fold_rest(&self) -> f32 {
        self.view.own().map_or(0.0, |o| o.fold_rest as f32)
    }
    /// Seconds before the player's fighter can rush again.
    pub fn rush_rest(&self) -> f32 {
        (-self.warp).max(0.0) * RUSH_REST
    }
    /// Seconds before the player gets a new ship.
    pub fn respawn_in(&self) -> f32 {
        let died = self.died_at.unwrap_or(0);
        (died + self.me().map_or(0, |m| respawn_ticks(m.state.class, self.brief().delay as u32))).saturating_sub(self.view.tick) as f32 * DT
    }
    pub fn living(&self) -> impl Iterator<Item = (usize, &Shown)> {
        self.ships.iter().enumerate().filter_map(|(i, s)| Some((i, s.as_ref()?))).filter(|(_, s)| s.state.alive()).filter(|(i, s)| !s.away || Some(*i) == self.my_id())
    }

    pub fn update(&mut self, dt: f32, input: Input) {
        let before = self.view.predict();
        self.silence += dt;
        for packet in self.link.poll() {
            // A damaged packet is treated as a lost one.
            if self.view.receive(&packet).is_some() {
                self.silence = 0.0;
            }
        }
        if let (Some(b), Some(a)) = (before, self.view.predict()) {
            self.pos_offset += b.body.pos - a.body.pos;
            self.rot_offset = (self.rot_offset * b.body.rot * a.body.rot.conjugate()).normalized();
            if self.pos_offset.length() > 60.0 {
                self.pos_offset = Vec3::ZERO;
                self.rot_offset = Quat::IDENTITY;
            }
        }
        let ease = 1.0 - (-8.0 * dt).exp();
        self.pos_offset = self.pos_offset * (1.0 - ease);
        self.rot_offset = blend(self.rot_offset, Quat::IDENTITY, ease);

        let ship = self.my_id();
        if ship != self.ship {
            self.ship = ship;
            // The host does the same, see `World::change_ship`.
            self.next_shot = self.ticks + CHANGE_TICKS;
            let until = self.next_shot;
            if let Some(guns) = ship.and_then(|id| self.ships.get_mut(id)?.as_mut()?.guns.as_mut()) {
                guns.hold(until);
            }
        }
        // After a long pause, skip ahead rather than replay it all.
        self.clock = (self.clock + dt).min(0.2);
        while self.clock >= DT {
            self.clock -= DT;
            self.ticks += 1;
            self.view.input(input);
            if self.ticks.is_multiple_of(TICKS_PER_CLIENT_PACKET) {
                self.link.send(self.view.build());
            }
            self.my_shots(input);
            self.work_guns(input);
        }
        let charge = self.view.predict().map_or(0.0, |p| p.body.charge);
        let launching = charge > 0.0 && !input.brake;
        if launching && !self.launching {
            self.noises.push(Noise::Launch(charge));
        }
        (self.charge, self.launching) = (charge, launching);
        let warp = self.view.predict().map_or((0.0, 0.0), |p| (p.body.warp, p.body.squeeze()));
        if warp.0 > 0.0 && self.warp <= 0.0 {
            self.noises.push(Noise::Rush);
        }
        (self.warp, self.squeeze) = warp;
        self.back += dt;
        if self.me().is_none_or(|m| !m.state.alive() || m.state.class.big()) {
            (self.beyond, self.back) = (0.0, NOT_YET);
        } else if self.warp >= LEAVES || self.beyond > 0.0 && self.beyond < LEAST_BEYOND {
            if self.beyond == 0.0 {
                self.noises.push(Noise::Beyond);
            }
            self.beyond += dt;
        } else if self.beyond > 0.0 {
            (self.beyond, self.back) = (0.0, 0.0);
            self.noises.push(Noise::Back);
        }
        let folded = self.me().and_then(|m| m.state.fold).map(|f| FOLD_TICKS as f32 * DT - self.fold_left(&f));
        self.folding = folded.map_or(0.0, |real| {
            let next = self.folding + dt;
            if (real - next).abs() > 0.5 { real } else { next + (real - next) * (3.0 * dt).min(1.0) }
        });
        self.mouths.retain_mut(|m| {
            m.age += dt;
            m.age < m.life
        });
        self.show_ships(dt);
        self.show_wrecks();
        self.move_tracers(dt);
        self.blasts.retain_mut(|b| {
            b.age += dt;
            b.age < b.life
        });
        for t in [&mut self.since_i_hit, &mut self.since_im_hit, &mut self.since_kill, &mut self.since_lost] {
            *t += dt;
        }
        let kills = self.view.own().map(|o| o.kills);
        if let (Some(old), Some(new)) = (self.kills, kills)
            && new > old
        {
            self.since_kill = 0.0;
            self.noises.push(Noise::Kill);
        }
        self.kills = kills;
    }

    fn my_shots(&mut self, input: Input) {
        let Some(me) = self.me() else { return };
        if !input.fire || self.ticks < self.next_shot || !me.state.alive() || me.state.class.big() || !me.works(Kind::Gun) || self.warp > 0.0 {
            return;
        }
        let body = Body { pos: me.pos, vel: me.vel, rot: me.rot, ..Body::default() };
        let (team, me_guns) = (me.state.team, me.guns_left());
        self.next_shot = self.ticks + Class::Fighter.specs().fire_ticks;
        self.noises.push(Noise::MyShot);
        let guns = me_guns;
        self.fire_fighter(body.pos, body.rot, body.shot_direction(&input), team, true, guns);
    }

    /// Turns the guns of every frigate for one tick, as the host does, and
    /// shows the fire of the anti-aircraft ones. Those are only for the eyes:
    /// the rounds that count are the host's, just as many and just as good.
    fn work_guns(&mut self, input: Input) {
        let mine = self.my_id();
        let frigates: Vec<(usize, Model, Body)> =
            self.living().filter(|(_, s)| s.state.class.big()).map(|(i, s)| (i, s.state.model(), Body { pos: s.pos, vel: s.vel, rot: s.rot, ..Body::default() })).collect();
        for s in self.ships.iter_mut().flatten() {
            let near = frigates.iter().any(|f| in_flak(s.state.class, s.state.team, s.pos, f.1, &f.2));
            s.exposure = exposure(s.exposure, near);
        }
        let tick = self.ticks;
        for (id, model, body) in frigates {
            let (pos, team) = (body.pos, model.team());
            let own = Some(id) == mine;
            let Some((gun, hand)) = self.ships[id].as_ref().map(|s| (s.state.gun, if own { input.hand } else { s.state.hand })) else { continue };
            let dir = unpack_dir(gun);
            let far = self.focus(team, pos, dir);
            let hand_far = hand.map_or(far, |h| self.focus(team, pos, unpack_dir(h.dir)));
            let Some(s) = self.ships[id].as_mut() else { continue };
            let Some(mut guns) = s.guns.take() else { continue };
            let state = s.state;
            guns.broken = broken_guns(|p| state.parts[p] > 0);
            guns.hand = hand;
            guns.aim(&body, dir, far);
            let (salvo, round) = guns.work(&body, tick, hand_far);
            self.show_salvo(&guns, salvo, &body, None, team, own);
            if let Some(r) = round {
                self.tracers.push(Tracer { pos: r.from, vel: r.dir * SHOT_SPEED, team, kind: Gun::Flak, mine: own, left: FLAK_RANGE / SHOT_SPEED, bursts: false });
                if own || tick >= self.next_flak_noise {
                    self.next_flak_noise = tick + 4;
                    self.noises.push(Noise::Flak(r.from));
                }
            }
            if self.ships[id].as_ref().is_some_and(|s| !s.away) {
                let mut prey = std::mem::take(&mut self.prey);
                prey.clear();
                prey.extend(
                    self.living()
                        .filter(|(_, s)| in_flak(s.state.class, s.state.team, s.pos, model, &body))
                        .map(|(i, s)| Prey { id: i as u16, pos: s.pos, vel: s.vel, exposure: s.exposure }),
                );
                let mut rng = self.rng.clone();
                let mut noise = None;
                let wanted = state.target;
                guns.defend(&body, tick, wanted, &prey, &mut rng, |r| {
                    let bursts = self.rng.unit() < 0.4;
                    let reach = if bursts { (r.distance * self.rng.range(0.9, 1.15)).min(FLAK_RANGE) } else { FLAK_RANGE };
                    let vel = r.dir * SHOT_SPEED;
                    self.tracers.push(Tracer { pos: r.from, vel, team, kind: Gun::Flak, mine: false, left: reach / SHOT_SPEED, bursts });
                    noise = Some(r.from);
                });
                (self.rng, self.prey) = (rng, prey);
                if let Some(at) = noise.filter(|_| tick >= self.next_flak_noise)
                    && self.me().is_some_and(|m| (m.pos - at).length() < 2000.0)
                {
                    self.next_flak_noise = tick + 4;
                    self.noises.push(Noise::Flak(at));
                }
            }
            if let Some(s) = &mut self.ships[id] {
                s.guns = Some(guns);
            }
        }
    }

    /// See `guns::focus`.
    fn focus(&self, team: Team, from: Vec3, dir: Option<Vec3>) -> f32 {
        let enemies = self.living().filter(|(_, s)| s.state.team != team);
        focus(dir, enemies.map(|(_, s)| (s.pos - from, s.state.class.big())))
    }

    /// The player's heavy turrets: whether each points where they aim, and how
    /// far it is with loading, 0 to 1.
    pub fn my_turrets(&self) -> Option<[(bool, f32); HEAVY]> {
        let guns = self.me()?.guns.as_ref()?;
        Some(std::array::from_fn(|i| (guns.heavy[i].aligned, guns.loaded(i, self.ticks))))
    }
    /// The gun that the player works: where its barrels point, how ready it is, and
    /// whether it is destroyed.
    pub fn my_gun(&self, gun: usize) -> Option<(Vec3, f32, bool)> {
        let me = self.me()?;
        let guns = me.guns.as_ref()?;
        let body = Body { pos: me.pos, rot: me.rot, vel: me.vel, ..Body::default() };
        Some((guns.points(gun, &body), guns.ready(gun, self.ticks), self.gun_lost(gun)))
    }
    pub fn gun_lost(&self, gun: usize) -> bool {
        self.me().is_some_and(|m| m.state.parts[gun] == 0)
    }
    /// Counts the same ticks as `Guns`.
    pub fn ticks(&self) -> f32 {
        self.ticks as f32 + self.clock / DT
    }

    /// Shells of these turrets, along the barrels or in the given direction.
    fn show_salvo(&mut self, guns: &Guns, which: u8, body: &Body, aim: Option<(Vec3, f32)>, team: Team, mine: bool) {
        if which == 0 {
            return;
        }
        self.noises.push(Noise::Volley(body.pos, mine));
        for i in (0..HEAVY).filter(|i| which & 1 << i != 0) {
            let (from, along) = guns.heavy_muzzle(i, body);
            let dir = aim.map_or(along, |(dir, far)| guns.bearing(i, body, dir, far));
            let aside = body.rot.rotate(vec3(0.0, 1.0, 0.0)).cross(dir).normalized_or(vec3(1.0, 0.0, 0.0));
            // The host counts one shell for each turret; it is drawn as two, one per barrel.
            let mount = &mounts(guns.model).heavy[i];
            for (n, spot) in mount.spots().enumerate() {
                // Those of a battery shoot one after the other.
                let late = (n as u32 * SALVO_STEP) as f32 * DT;
                let from = from + body.rot.rotate(spot) + dir * 2.0;
                for side in [-2.2, 2.2] {
                    let pos = from + aside * (side * mount.size) - dir * (SHELL_SPEED * late);
                    self.tracers.push(Tracer { pos, vel: dir * SHELL_SPEED, team, kind: Gun::Heavy, mine, left: SHELL_RANGE / SHELL_SPEED + late, bursts: false });
                }
                self.blasts.push(Blast { pos: from + dir * 2.0, age: -late, life: 0.4, size: 11.0 * mount.size });
                self.blasts.push(Blast { pos: from + dir * (11.0 * mount.size), age: -0.05 - late, life: 0.55, size: 7.0 * mount.size });
            }
        }
    }

    /// The host counts one shot from the nose; it is drawn as two, one per wing
    /// whose gun still works.
    fn fire_fighter(&mut self, pos: Vec3, rot: Quat, dir: Vec3, team: Team, mine: bool, guns: [bool; 2]) {
        for (side, _) in [-4.2, 4.2].into_iter().zip(guns).filter(|g| g.1) {
            self.tracers.push(Tracer {
                pos: pos + rot.rotate(vec3(side, -0.6, 6.0)),
                vel: dir * SHOT_SPEED,
                team,
                kind: Gun::Fighter,
                mine,
                left: Class::Fighter.specs().range / SHOT_SPEED,
                bursts: false,
            });
        }
    }

    fn show_ships(&mut self, dt: f32) {
        let Some(own) = self.view.own().copied() else { return };
        let Some(predicted) = self.view.predict() else { return };
        let mine = own.ship as usize;
        self.ships.resize_with(self.view.ship_slots(), || None);
        let mut lost: Vec<(&Part, usize, Vec3)> = Vec::new();
        for id in 0..self.ships.len() {
            let Some((known_at, _)) = self.view.known(id) else { continue };
            // Past half a second without news, stop guessing any further.
            let at = predicted.tick.min(known_at + TICK_RATE / 2);
            let Some(mut state) = self.view.estimate(id, at) else { continue };
            // Its wreck may be known first.
            let lost_now = |w: &&Wreck| w.ship as usize == id && w.state.life == state.life && w.born + 2 * TICK_RATE > known_at;
            if self.view.wrecks().iter().rev().any(|w| lost_now(&w)) {
                state.hull = 0;
            }
            let (mut pos, mut vel, mut rot) = (state.position() + state.velocity() * self.clock, state.velocity(), state.rotation());
            if id == mine && state.alive() {
                let b = predicted.body;
                vel = b.velocity();
                pos = b.pos + vel * self.clock + self.pos_offset;
                rot = (self.rot_offset * b.rot * Quat::from_scaled_axis(b.spin * self.clock)).normalized();
            }
            let mut old = self.ships[id].take();
            let same_life = old.as_ref().is_some_and(|o| (o.state.life, o.state.alive()) == (state.life, state.alive()));
            let mut since_hit = old.as_ref().map_or(NOT_YET, |o| o.since_hit + dt);
            if let Some(o) = &old {
                if same_life {
                    if id != mine {
                        let k = 1.0 - (-12.0 * dt).exp();
                        let moved = o.pos + o.vel * dt;
                        // Out of a fold, a ship is there at once.
                        if (pos - moved).length() < 500.0 {
                            pos = moved + (pos - moved) * k;
                        }
                        rot = blend(o.rot, rot, k);
                    }
                    for (i, p) in parts(state.class, state.team).iter().enumerate() {
                        if state.parts[i] == 0 && o.state.parts[i] > 0 {
                            lost.push((p, id, pos + rot.rotate(p.pos)));
                        }
                    }
                    if state.hull < o.state.hull || state.parts.iter().zip(o.state.parts).chain(state.zones.iter().zip(o.state.zones)).any(|(new, old)| *new < old) {
                        since_hit = 0.0;
                        if id == mine {
                            self.since_im_hit = 0.0;
                            self.noises.push(Noise::ImHit);
                        }
                    }
                } else if o.state.alive() && !state.alive() {
                    // Destroyed. The rest is for `show_wrecks`.
                    if id == mine {
                        self.died_at = Some(self.view.tick);
                    }
                }
                let shots = state.shots.wrapping_sub(o.state.shots) & 15;
                if same_life && state.alive() && id != mine && (1..=3).contains(&shots) {
                    self.shots_of(&state, pos, rot);
                }
            }
            if id == mine && state.alive() {
                self.died_at = None;
            }
            let (mut emerged, was_rushing) = old.as_ref().map_or((NOT_YET, false), |o| (o.emerged + dt, o.rushing));
            let work = state.fold.filter(|_| state.alive()).map_or(0.0, |f| self.drawn_in(&f).0);
            let away = state.alive() && state.fold.is_some_and(|f| self.fold_left(&f) < AWAY_TICKS as f32 * DT);
            if away && old.as_ref().is_some_and(|o| !o.away && o.state.alive()) {
                let at = old.as_ref().map_or(pos, |o| o.pos);
                self.mouths.push(Mouth { pos: at, team: state.team, age: 0.0, life: 1.3, size: state.model().scale(), left: true });
                self.noises.push(if id == mine { Noise::Beyond } else { Noise::Emerge(at) });
            }
            let spin = old.as_ref().map_or(0.0, |o| o.spin) + dt * (0.3 + 4.0 * work * work);
            let before = old.as_ref().and_then(|o| o.state.fold);
            if before != state.fold {
                if let Some(f) = before {
                    let mouth = |pos: Vec3, left| Mouth { pos, team: state.team, age: 0.0, life: 1.3, size: state.model().scale(), left };
                    self.mouths.push(mouth(f.place(), false));
                    let at = f.arrival(self.view.tick);
                    if state.alive() && self.view.tick + 30 >= at {
                        emerged = 0.0;
                        self.noises.push(Noise::Emerge(f.place()));
                    }
                }
                if let Some(f) = state.fold {
                    self.noises.push(Noise::Fold(f.place()));
                    if state.alive() {
                        self.noises.push(Noise::Fold(pos));
                    }
                }
            }
            let rushing = state.class == Class::Fighter && vel.length() > 900.0;
            if rushing != was_rushing && same_life {
                self.mouths.push(Mouth { pos, team: state.team, age: 0.0, life: 0.6, size: 0.06, left: true });
            }
            let (trail, trail_in) = match &mut old {
                Some(o) if same_life => (std::mem::take(&mut o.trail), o.trail_in),
                _ => (VecDeque::new(), 0.0),
            };
            let known = old.as_ref().filter(|_| same_life);
            let (seen, exposure) = known.map_or((None, 0.0), |o| (Some(o.state.volleys), o.exposure));
            let shield = known.map(|o| o.state.shield);
            let (mut guns, mut impacts) = old.map_or((None, VecDeque::new()), |o| (o.guns, o.impacts));
            if !same_life {
                impacts.clear();
            }
            impacts.retain_mut(|i: &mut Impact| {
                i.age += dt;
                i.age < i.life
            });
            // All of it flickers when it fails and when it comes back.
            if shield.is_some_and(|s| (s == 0) != (state.shield == 0)) {
                impacts.push_back(Impact { at: Vec3::ZERO, age: 0.0, life: 1.4, size: 330.0 * state.model().scale() });
            }
            if state.class.big() {
                let guns = guns.get_or_insert_with(|| Box::new(Guns::new(state.model())));
                if state.alive() && seen.is_some_and(|v| v != state.volleys) {
                    // The one worked by hand is shown in `work_guns`.
                    let by_hand = state.hand.filter(|h| (h.gun as usize) < HEAVY).map_or(0, |h| 1 << h.gun);
                    let salvo = state.salvo & !by_hand;
                    guns.fired(salvo, self.ticks);
                    let dir = unpack_dir(state.gun);
                    let aim = dir.map(|d| (d, self.focus(state.team, pos, dir)));
                    self.show_salvo(guns, salvo, &Body { pos, vel, rot, ..Body::default() }, aim, state.team, false);
                }
            }
            let mut ship = Shown { pos, vel, rot, state, since_hit, trail, trail_in, guns, exposure, impacts, emerged, spin, rushing, away };
            let near = (pos - predicted.body.pos).length() < TRAIL_REACH;
            ship.leave_trail(dt, near && state.alive() && state.class == Class::Fighter);
            self.ships[id] = Some(ship);
        }
        for (part, id, at) in lost {
            self.explode(at, part.radius * 3.0);
            // Those the player had a hand in.
            if id == mine || id == self.last_hit && self.since_i_hit < 0.8 {
                self.last_lost = Some((part.kind, id == mine));
                self.since_lost = 0.0;
            }
        }
    }

    /// Burns the ships that are lost: explosions run along them from the last hit,
    /// larger and larger, then a last one breaks them up.
    fn show_wrecks(&mut self) {
        let Some(tick) = self.view.predict().map(|p| p.tick as f32 + self.clock) else { return };
        let mut old = std::mem::take(&mut self.hulks);
        self.hulks = self.view.wrecks().iter().map(|w| {
            let same = |h: &Hulk| h.wreck.serial == w.serial && h.wreck.state.class == w.state.class;
            let age = (tick - w.born as f32) * DT;
            match old.iter().position(same) {
                Some(i) => Hulk { age, ..old.swap_remove(i) },
                // Those from before this player came have long burnt out.
                None if age > w.burns() + 1.0 => Hulk::new(*w, age),
                None => Hulk { wreck: *w, age, next: 0.0, apart: false },
            }
        }).collect();
        chunks(self.view.wrecks(), tick, &mut self.chunks);
        let mut bangs: Vec<(Vec3, f32)> = Vec::new();
        for (n, h) in self.hulks.iter_mut().enumerate() {
            if h.apart {
                continue;
            }
            let (class, end) = (h.wreck.state.class, h.wreck.burns());
            let big = class.big();
            let k = h.wreck.state.model().scale();
            let (at, rot) = h.wreck.whole(h.age);
            if h.next == 0.0 && end > 0.0 {
                bangs.push((at + rot.rotate(h.wreck.hit()), if big { 16.0 * k } else { 5.0 }));
                h.next = if big { 0.5 } else { 0.22 };
            }
            let mine: Vec<&Chunk> = self.chunks.iter().filter(|c| c.wreck == n).collect();
            while h.next <= h.age && h.next < end {
                let t = h.next / end;
                h.next += if big { (0.34 - 0.27 * t) / k.sqrt() } else { 0.20 };
                // Where the fire has just come to, or somewhere behind.
                let front = h.spread() * if self.rng.unit() < 0.7 { 1.0 } else { self.rng.unit() };
                let spot = (0..16).map(|_| {
                    let blocks = &mine[self.rng.next_u32() as usize % mine.len()].piece.blocks;
                    let b = &blocks[self.rng.next_u32() as usize % blocks.len()];
                    let mut p = vec3(self.rng.range(b.low.x, b.high.x), self.rng.range(b.low.y, b.high.y), self.rng.range(b.low.z, b.high.z));
                    if self.rng.unit() < 0.5 { p.y = if p.y > 0.0 { b.high.y } else { b.low.y } } else { p.x = if p.x > 0.0 { b.high.x } else { b.low.x } }
                    p
                }).min_by(|a, b| {
                    let off = |p: &Vec3| ((*p - h.wreck.hit()).length() - front).abs();
                    off(a).total_cmp(&off(b))
                });
                let size = if big { (14.0 + 46.0 * t.powf(1.2)) * k.sqrt() * self.rng.range(0.7, 1.2) } else { 5.0 + 7.0 * t };
                bangs.extend(spot.map(|p| (at + rot.rotate(p), size)));
            }
            if h.age >= end {
                h.apart = true;
                bangs.push((at, if big { 300.0 * k } else { 26.0 }));
                if big {
                    bangs.extend(mine.iter().map(|c| (c.middle, c.piece.radius * 1.7)));
                    self.mouths.push(Mouth { pos: at, team: h.wreck.state.team, age: 0.0, life: 1.6, size: 1.3 * k, left: false });
                }
            }
        }
        for (at, size) in bangs {
            self.explode(at, size);
        }
    }

    /// Shots of another fighter.
    fn shots_of(&mut self, state: &NetState, pos: Vec3, rot: Quat) {
        self.noises.push(Noise::Shot(pos));
        // The guns of players and wingmen turn a little towards their target.
        let nose = rot.rotate(Vec3::FORWARD);
        let target = self.ships.get(state.target as usize).and_then(|t| t.as_ref()).filter(|_| state.pilot != Pilot::Computer);
        let dir = target.map(|t| lead(pos, t.pos, t.vel, SHOT_SPEED)).filter(|d| d.dot(nose) > AIM_CONE.cos());
        self.fire_fighter(pos, rot, dir.unwrap_or(nose), state.team, false, guns_left(state));
    }

    fn explode(&mut self, pos: Vec3, size: f32) {
        self.noises.push(Noise::Blast(pos, size));
        self.blasts.push(Blast { pos, age: 0.0, life: 0.9 + size * 0.006, size });
        for _ in 0..8 {
            self.blasts.push(Blast {
                pos: pos + self.rng.in_box(size * 0.5),
                age: -self.rng.range(0.0, 0.3),
                life: 0.5 + size * 0.004,
                size: size * self.rng.range(0.25, 0.6),
            });
        }
    }

    fn move_tracers(&mut self, dt: f32) {
        let targets: Vec<(usize, &Shown)> = self
            .ships
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Some((i, s.as_ref()?)))
            .filter(|(_, s)| s.state.alive())
            .collect();
        let cover: Vec<&Chunk> = self.chunks.iter().filter(|c| c.class.big()).collect();
        let mut i_hit = None;
        let mut stopped = Vec::new();
        let blasts = &mut self.blasts;
        self.tracers.retain_mut(|t| {
            let from = t.pos;
            t.pos += t.vel * dt;
            t.left -= dt;
            if let Some(along) = cover.iter().filter_map(|c| c.stops(from, t.pos)).min_by(f32::total_cmp) {
                let (size, life) = if t.kind == Gun::Heavy { (42.0, 0.7) } else { (4.0, 0.22) };
                blasts.push(Blast { pos: from + (t.pos - from) * along, age: 0.0, life, size });
                return false;
            }
            for &(id, s) in &targets {
                let (pos, rot, class, team) = (s.pos, s.rot, s.state.class, s.state.team);
                let model = Model::of(class, team);
                let radius = if class.big() { model.span() } else { class.specs().radius };
                let near = radius + t.vel.length() * dt;
                let to = pos - t.pos;
                if team == t.team || to.dot(to) > near * near {
                    continue;
                }
                let along = if class.big() {
                    let local = |p: Vec3| rot.conjugate().rotate(p - pos);
                    strike(model, local(from), local(t.pos)).map(|s| s.0)
                } else {
                    let (gap, along) = segment_gap(from, t.pos, pos, pos);
                    (gap < radius).then_some(along)
                };
                if let Some(along) = along {
                    let at = from + (t.pos - from) * along;
                    if t.mine {
                        i_hit = Some(id);
                    }
                    if s.state.shield > 0 {
                        stopped.push((id, at, t.kind));
                        return false;
                    }
                    let (size, life) = match t.kind {
                        Gun::Fighter => (4.0, 0.22),
                        Gun::Flak => (6.0, 0.22),
                        Gun::Heavy => (42.0, 0.7),
                    };
                    blasts.push(Blast { pos: at, age: 0.0, life, size });
                    return false;
                }
            }
            if t.left <= 0.0 && t.bursts {
                blasts.push(Blast { pos: t.pos, age: 0.0, life: 0.45, size: 7.0 });
            }
            t.left > 0.0
        });
        for (id, at, kind) in stopped {
            let Some(s) = self.ships[id].as_mut() else { continue };
            let at = self.shields[s.state.model() as usize].touch(s.rot.conjugate().rotate(at - s.pos));
            let (size, life) = if kind == Gun::Heavy { (70.0, 1.3) } else { (24.0, 0.7) };
            // Two barrels, one mark.
            if s.impacts.iter().any(|i| i.age < 0.05 && i.size == size && (i.at - at).length() < size * 0.3) {
                continue;
            }
            if s.impacts.len() >= IMPACTS {
                s.impacts.pop_front();
            }
            s.impacts.push_back(Impact { at, age: 0.0, life, size });
        }
        if let Some(id) = i_hit {
            self.last_hit = id;
            self.since_i_hit = 0.0;
            self.noises.push(Noise::IHit);
        }
    }

    /// The enemy the player seems to want: the one closest to the sight, close
    /// ones first, and only locked ones if there are any. Changes only for a
    /// clearly better one.
    pub fn best_target(&self, sight: Vec3, leader: &Leader, current: u16) -> u16 {
        let Some(me) = self.me() else { return NO_TARGET };
        let locked = leader.locks() > 0;
        self.living()
            .filter(|(i, s)| s.state.team != me.state.team && (!locked || leader.locked(*i as u16)))
            .map(|(i, s)| {
                let to = s.pos - me.pos;
                let dist = to.length().max(1.0);
                let cost = (1.0 - to.dot(sight) / dist) * 4000.0 + dist * 0.3;
                (i as u16, if i as u16 == current { cost * 0.6 - 60.0 } else { cost })
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(NO_TARGET, |(i, _)| i)
    }

    /// The nearest hangar where the player's fighter could land: where its force
    /// field is, whether it is on the right, how far it is, and whether the fighter
    /// is about to go through it.
    pub fn hangar_near(&self) -> Option<Hangar> {
        let me = self.me().filter(|m| m.state.class == Class::Fighter && m.state.alive())?;
        let ahead = me.rot.rotate(Vec3::FORWARD);
        let free = self.living().filter(|(_, s)| s.state.class.big() && s.state.team == me.state.team && s.state.pilot != Pilot::Human && !s.away);
        free.flat_map(|(_, s)| [false, true].map(|right| (s, right)))
            .map(|(s, right)| {
                let m = mouth(s.state.model(), right);
                let (at, out) = (s.pos + s.rot.rotate(m.at), s.rot.rotate(m.out));
                let far = (at - me.pos).length();
                let closing = -(me.vel - s.vel).dot(out);
                // Where the course of the fighter meets the field, in the ship's axes. The
                // hangar catches whoever comes close enough.
                let from = s.rot.conjugate().rotate(me.pos - s.pos);
                let speed = s.rot.conjugate().rotate(me.vel - s.vel);
                let gap = (from.x - m.at.x) * m.out.x;
                let when = gap / closing.max(1.0);
                let meets = from + speed * when;
                let through = (m.z[0] - 10.0..m.z[1] + 10.0).contains(&meets.z) && (m.y[0] - 9.0..m.y[1] + 9.0).contains(&meets.y);
                let entering = ahead.dot(out) < -0.2 && closing > 5.0 && (0.0..55.0f32.max(closing * 0.5)).contains(&gap) && through;
                Hangar { at, right, far, entering, open: (me.pos - s.pos).dot(out) > 0.0 }
            })
            .filter(|h| h.far < 1500.0 && h.open)
            .min_by(|a, b| a.far.total_cmp(&b.far))
    }
    /// The enemy that the captain of a frigate points at, frigates first.
    pub fn designated(&self, sight: Vec3) -> u16 {
        let Some(me) = self.me() else { return NO_TARGET };
        self.living()
            .filter(|(_, s)| s.state.team != me.state.team)
            .filter_map(|(i, s)| {
                let to = s.pos - me.pos;
                let angle = (to.dot(sight) / to.length().max(1.0)).clamp(-1.0, 1.0).acos();
                let big = s.state.class.big();
                let near = angle < if big { 0.12f32.max(110.0 * s.state.model().scale() / to.length().max(1.0)) } else { 0.05 };
                near.then_some((i as u16, if big { angle - 0.08 } else { angle }))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(NO_TARGET, |t| t.0)
    }
    /// The far ship that the player seems to want to rush to: the closest to
    /// the sight, frigates first. Returns its number and distance.
    pub fn rush_goal(&self, sight: Vec3) -> Option<(usize, f32)> {
        let me = self.me()?;
        self.living()
            .filter_map(|(i, s)| {
                let to = s.pos - me.pos;
                let dist = to.length();
                let angle = (to.dot(sight) / dist.max(1.0)).clamp(-1.0, 1.0).acos();
                let big = s.state.class.big();
                (dist > 2000.0 && angle < 0.12).then_some((angle - if big { 0.05 } else { 0.0 }, i, dist))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i, dist)| (i, dist))
    }

    /// Would a rush that goes on hit a frigate or leave the battle?
    pub fn rush_blocked(&self) -> bool {
        let Some(me) = self.me() else { return true };
        let ahead = me.rot.rotate(Vec3::FORWARD);
        let out = [me.pos.x, me.pos.y, me.pos.z].iter().any(|c| c.abs() > 14_500.0);
        out || self.living().filter(|(_, s)| s.state.class.big()).any(|(_, s)| {
            let to = s.pos - me.pos;
            let along = to.dot(ahead);
            let big = if s.state.class == Class::Mothership { 700.0 } else { 0.0 };
            (0.0..1100.0 + big).contains(&along) && (to - ahead * along).length() < 260.0 + big
        })
    }

    pub fn at_helm(&self) -> bool {
        self.me().is_some_and(|m| m.state.class.big())
    }

    pub fn field(&self, sight: Vec3) -> Field {
        let Some(me) = self.me() else { return Field::default() };
        let enemies = self
            .living()
            .filter(|(_, s)| s.state.team != me.state.team)
            .map(|(i, s)| {
                let angle = (s.pos - me.pos).normalized_or(sight).dot(sight).clamp(-1.0, 1.0).acos();
                // Beyond that, a fighter is only a speck on the screen.
                let reach = if s.state.class.big() { 8000.0 * s.state.model().scale() } else { 3500.0 };
                Enemy { id: i as u16, life: s.state.life, pos: s.pos, angle, near: (s.pos - me.pos).length() < reach }
            })
            .collect();
        Field { enemies, wingmen: self.squad().map(|w| w.filter(|(_, s)| s.state.alive()).map(|(_, s)| s.pos)) }
    }

    /// Enemies who have chosen the player as their target and are close enough
    /// to be a danger, and whether each could hit now.
    pub fn hunters(&self) -> Vec<(Vec3, bool)> {
        let (Some(me), Some(id)) = (self.me(), self.my_id()) else { return Vec::new() };
        self.living()
            .filter(|(_, s)| s.state.team != me.state.team)
            .filter(|(_, s)| match &s.guns {
                Some(guns) => guns.flak.iter().any(|g| g.target as usize == id),
                None => s.state.target as usize == id,
            })
            .filter_map(|(_, s)| {
                let to = me.pos - s.pos;
                let (dist, range) = (to.length().max(1.0), s.state.class.specs().range);
                let facing = s.state.class.big() || to.dot(s.rot.rotate(Vec3::FORWARD)) / dist > 0.96;
                (dist < range * 1.3).then_some((s.pos, facing && dist < range))
            })
            .collect()
    }

    /// The parts of a frigate that the player could hit from where they are: the
    /// number and place of each that still works and that no hull hides.
    pub fn open_parts<'a>(&'a self, prey: &'a Shown) -> impl Iterator<Item = (usize, Vec3)> + 'a {
        let model = prey.state.model();
        let from = self.me().map_or(Vec3::ZERO, |m| prey.rot.conjugate().rotate(m.pos - prey.pos));
        let all = if prey.state.class.big() { parts(prey.state.class, prey.state.team) } else { &[] };
        all.iter()
            .enumerate()
            .filter(move |(i, p)| prey.state.parts[*i] > 0 && strike(model, from, p.pos).is_some_and(|s| s.1 == Some(*i)))
            .map(|(i, p)| (i, prey.pos + prey.rot.rotate(p.pos)))
    }

    /// The one the player aims at.
    pub fn aimed_part(&self, prey: &Shown, sight: Vec3, speed: f32) -> Option<(usize, Vec3)> {
        let me = self.me()?;
        // Seen through the lead that the shots need.
        let angle = |at: Vec3| lead(me.pos, at, prey.vel, speed).dot(sight).clamp(-1.0, 1.0).acos();
        let near = self.open_parts(prey).map(|(i, at)| (angle(at), i, at)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        let size = parts(prey.state.class, prey.state.team)[near.1].radius / (near.2 - me.pos).length().max(1.0);
        (near.0 < 0.03 + size).then_some((near.1, near.2))
    }

    pub fn alive_target(&self, id: u16) -> Option<&Shown> {
        self.ships.get(id as usize)?.as_ref().filter(|s| s.state.alive() && !s.away)
    }
}

pub fn blend(a: Quat, b: Quat, t: f32) -> Quat {
    let same = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w >= 0.0;
    let s = if same { t } else { -t };
    let k = 1.0 - t;
    Quat { x: a.x * k + b.x * s, y: a.y * k + b.y * s, z: a.z * k + b.z * s, w: a.w * k + b.w * s }.normalized()
}
