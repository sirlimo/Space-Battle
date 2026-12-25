//! The battle as this player sees it: smooths what arrives from the host,
//! and adds what is only for the eyes, such as shots and explosions.

use std::collections::VecDeque;

use battle_core::ai::lead;
use battle_core::client::ClientView;
use battle_core::math::{Quat, Rng, Vec3, vec3};
use battle_core::protocol::TICKS_PER_CLIENT_PACKET;
use battle_core::sim::{
    AIM_CONE, BOARD_RANGE, Body, Class, CHANGE_TICKS, DT, HEAVY_GUNS, Input, NO_TARGET, RESPAWN_TICKS, SHELL_RANGE, SHELL_SPEED, SHOT_SPEED, SQUAD, TICK_RATE, Team, VOLLEY_TICKS,
    segment_gap,
};
use battle_core::state::{NetState, Pilot, unpack_dir};
use session::link::{GuestLink, Status};

use crate::squad::{Enemy, Field, Leader};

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
}

const TRAIL_POINTS: usize = 16;
const TRAIL_STEP: f32 = 0.05;
/// Farther than this from the player, trails could not be seen.
const TRAIL_REACH: f32 = 1500.0;

impl Shown {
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
    Turret,
    Heavy,
}

pub struct Tracer {
    pub pos: Vec3,
    pub vel: Vec3,
    pub team: Team,
    pub kind: Gun,
    mine: bool,
    left: f32,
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
    BigShot(Vec3),
    /// Heavy guns, and whether they are the player's.
    Volley(Vec3, bool),
    Blast(Vec3, f32),
    IHit,
    ImHit,
    Kill,
    Launch(f32),
    Order,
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
    pub noises: Vec<Noise>,
    /// Difference between where the player's ship was drawn and where the host
    /// says it is, removed little by little.
    pos_offset: Vec3,
    rot_offset: Quat,
    next_shot: u32,
    /// The ship flown at the last update.
    ship: Option<usize>,
    pub died_at: Option<u32>,
    /// Thrust gathered by braking, see `Body::charge`.
    pub charge: f32,
    launching: bool,
    pub since_i_hit: f32,
    pub since_im_hit: f32,
    pub since_kill: f32,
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
            noises: Vec::new(),
            pos_offset: Vec3::ZERO,
            rot_offset: Quat::IDENTITY,
            next_shot: 0,
            ship: None,
            died_at: None,
            charge: 0.0,
            launching: false,
            since_i_hit: NOT_YET,
            since_im_hit: NOT_YET,
            since_kill: NOT_YET,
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
    /// Seconds before the player gets a new ship.
    pub fn respawn_in(&self) -> f32 {
        let died = self.died_at.unwrap_or(0);
        (died + RESPAWN_TICKS).saturating_sub(self.view.tick) as f32 * DT
    }
    pub fn living(&self) -> impl Iterator<Item = (usize, &Shown)> {
        self.ships.iter().enumerate().filter_map(|(i, s)| Some((i, s.as_ref()?))).filter(|(_, s)| s.state.alive())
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
        }
        let charge = self.view.predict().map_or(0.0, |p| p.body.charge);
        let launching = charge > 0.0 && !input.brake;
        if launching && !self.launching {
            self.noises.push(Noise::Launch(charge));
        }
        (self.charge, self.launching) = (charge, launching);
        self.show_ships(dt);
        self.move_tracers(dt);
        self.blasts.retain_mut(|b| {
            b.age += dt;
            b.age < b.life
        });
        for t in [&mut self.since_i_hit, &mut self.since_im_hit, &mut self.since_kill] {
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
        if !input.fire || self.ticks < self.next_shot || !me.state.alive() || me.state.hp[2] == 0 {
            return;
        }
        let body = Body { pos: me.pos, vel: me.vel, rot: me.rot, spin: Vec3::ZERO, charge: 0.0 };
        let team = me.state.team;
        if me.state.class == Class::Frigate {
            if let Some(dir) = unpack_dir(input.gun) {
                self.next_shot = self.ticks + VOLLEY_TICKS;
                self.noises.push(Noise::Volley(body.pos, true));
                self.fire_volley(body.pos, body.rot, dir, team, true);
            }
            return;
        }
        self.next_shot = self.ticks + Class::Fighter.specs().fire_ticks;
        self.noises.push(Noise::MyShot);
        self.fire_fighter(body.pos, body.rot, body.shot_direction(&input), team, true);
    }

    /// How ready the heavy guns are, 0 to 1.
    pub fn reloaded(&self) -> f32 {
        1.0 - self.next_shot.saturating_sub(self.ticks) as f32 / VOLLEY_TICKS as f32
    }

    fn fire_volley(&mut self, pos: Vec3, rot: Quat, dir: Vec3, team: Team, mine: bool) {
        for gun in HEAVY_GUNS {
            let pos = pos + rot.rotate(gun);
            self.tracers.push(Tracer { pos, vel: dir * SHELL_SPEED, team, kind: Gun::Heavy, mine, left: SHELL_RANGE / SHELL_SPEED });
            self.blasts.push(Blast { pos: pos + dir * 14.0, age: 0.0, life: 0.35, size: 9.0 });
        }
    }

    /// The host counts one shot from the nose; it is drawn as two, one per wing.
    fn fire_fighter(&mut self, pos: Vec3, rot: Quat, dir: Vec3, team: Team, mine: bool) {
        for side in [-4.2, 4.2] {
            self.tracers.push(Tracer {
                pos: pos + rot.rotate(vec3(side, -0.6, 6.0)),
                vel: dir * SHOT_SPEED,
                team,
                kind: Gun::Fighter,
                mine,
                left: Class::Fighter.specs().range / SHOT_SPEED,
            });
        }
    }

    fn show_ships(&mut self, dt: f32) {
        let Some(own) = self.view.own().copied() else { return };
        let Some(predicted) = self.view.predict() else { return };
        let mine = own.ship as usize;
        self.ships.resize_with(self.view.ship_slots(), || None);
        for id in 0..self.ships.len() {
            let Some((known_at, _)) = self.view.known(id) else { continue };
            // Past half a second without news, stop guessing any further.
            let at = predicted.tick.min(known_at + TICK_RATE / 2);
            let Some(state) = self.view.estimate(id, at) else { continue };
            let (mut pos, mut vel, mut rot) = (state.position() + state.velocity() * self.clock, state.velocity(), state.rotation());
            if id == mine && state.alive() {
                let b = predicted.body;
                vel = b.vel;
                pos = b.pos + b.vel * self.clock + self.pos_offset;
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
                        pos = moved + (pos - moved) * k;
                        rot = blend(o.rot, rot, k);
                    }
                    if state.hp.iter().zip(o.state.hp).any(|(new, old)| *new < old) {
                        since_hit = 0.0;
                        if id == mine {
                            self.since_im_hit = 0.0;
                            self.noises.push(Noise::ImHit);
                        }
                    }
                } else if o.state.alive() && !state.alive() {
                    // Destroyed. The wreck's state holds where it happened.
                    let size = if state.class == Class::Frigate { 260.0 } else { 26.0 };
                    self.explode(o.pos, size);
                    if id == mine {
                        self.died_at = Some(self.view.tick);
                    }
                }
                let shots = state.shots.wrapping_sub(o.state.shots) & 15;
                // A frigate's turrets shoot by themselves, even the player's.
                let seen = id != mine || state.class == Class::Frigate;
                if same_life && state.alive() && seen && (1..=3).contains(&shots) {
                    self.shots_of(id, &state, pos, rot);
                }
                if same_life && state.alive() && id != mine && state.volleys != o.state.volleys
                    && let Some(dir) = unpack_dir(state.gun)
                {
                    self.noises.push(Noise::Volley(pos, false));
                    self.fire_volley(pos, rot, dir, state.team, false);
                }
            }
            if id == mine && state.alive() {
                self.died_at = None;
            }
            let (trail, trail_in) = match &mut old {
                Some(o) if same_life => (std::mem::take(&mut o.trail), o.trail_in),
                _ => (VecDeque::new(), 0.0),
            };
            let mut ship = Shown { pos, vel, rot, state, since_hit, trail, trail_in };
            let near = (pos - predicted.body.pos).length() < TRAIL_REACH;
            ship.leave_trail(dt, near && state.alive() && state.class == Class::Fighter);
            self.ships[id] = Some(ship);
        }
    }

    fn shots_of(&mut self, _id: usize, state: &NetState, pos: Vec3, rot: Quat) {
        match state.class {
            Class::Fighter => {
                self.noises.push(Noise::Shot(pos));
                // The guns of players and wingmen turn a little towards their target.
                let nose = rot.rotate(Vec3::FORWARD);
                let target = self.ships.get(state.target as usize).and_then(|t| t.as_ref()).filter(|_| state.pilot != Pilot::Computer);
                let dir = target.map(|t| lead(pos, t.pos, t.vel, SHOT_SPEED)).filter(|d| d.dot(nose) > AIM_CONE.cos());
                self.fire_fighter(pos, rot, dir.unwrap_or(nose), state.team, false);
            }
            Class::Frigate => {
                let Some(Some(t)) = self.ships.get(state.target as usize) else { return };
                let turret = pos + rot.rotate(vec3(0.0, 30.0, self.rng.range(-80.0, 90.0)));
                let dir = lead(turret, t.pos, t.vel, SHOT_SPEED);
                self.noises.push(Noise::BigShot(pos));
                self.tracers.push(Tracer {
                    pos: turret,
                    vel: dir * SHOT_SPEED,
                    team: state.team,
                    kind: Gun::Turret,
                    mine: false,
                    left: state.class.specs().range / SHOT_SPEED,
                });
            }
        }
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
        let targets: Vec<(Vec3, Vec3, f32, Team)> = self
            .living()
            .map(|(_, s)| {
                let sp = s.state.class.specs();
                (s.pos, s.rot.rotate(Vec3::FORWARD) * sp.half_length, sp.radius, s.state.team)
            })
            .collect();
        let mut i_hit = false;
        let blasts = &mut self.blasts;
        self.tracers.retain_mut(|t| {
            let from = t.pos;
            t.pos += t.vel * dt;
            t.left -= dt;
            for &(pos, axis, radius, team) in &targets {
                let near = radius + axis.length() + t.vel.length() * dt;
                let to = pos - t.pos;
                if team == t.team || to.dot(to) > near * near {
                    continue;
                }
                let (gap, along) = segment_gap(from, t.pos, pos - axis, pos + axis);
                if gap < radius {
                    let (size, life) = match t.kind {
                        Gun::Fighter => (4.0, 0.22),
                        Gun::Turret => (9.0, 0.22),
                        Gun::Heavy => (42.0, 0.7),
                    };
                    blasts.push(Blast { pos: from + (t.pos - from) * along, age: 0.0, life, size });
                    i_hit |= t.mine;
                    return false;
                }
            }
            t.left > 0.0
        });
        if i_hit {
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

    /// How far the nearest frigate is that the player could take the helm of.
    pub fn frigate_near(&self) -> Option<f32> {
        let me = self.me()?;
        self.living()
            .filter(|(_, s)| s.state.class == Class::Frigate && s.state.team == me.state.team && s.state.pilot != Pilot::Human)
            .map(|(_, s)| (s.pos - me.pos).length())
            .filter(|d| *d < BOARD_RANGE)
            .min_by(f32::total_cmp)
    }
    pub fn at_helm(&self) -> bool {
        self.me().is_some_and(|m| m.state.class == Class::Frigate)
    }

    pub fn field(&self, sight: Vec3) -> Field {
        let Some(me) = self.me() else { return Field::default() };
        let enemies = self
            .living()
            .filter(|(_, s)| s.state.team != me.state.team)
            .map(|(i, s)| {
                let angle = (s.pos - me.pos).normalized_or(sight).dot(sight).clamp(-1.0, 1.0).acos();
                // Beyond that, a fighter is only a speck on the screen.
                let reach = if s.state.class == Class::Frigate { 8000.0 } else { 3500.0 };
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
            .filter(|(_, s)| s.state.team != me.state.team && s.state.target as usize == id)
            .filter_map(|(_, s)| {
                let to = me.pos - s.pos;
                let (dist, range) = (to.length().max(1.0), s.state.class.specs().range);
                let facing = s.state.class == Class::Frigate || to.dot(s.rot.rotate(Vec3::FORWARD)) / dist > 0.96;
                (dist < range * 1.3).then_some((s.pos, facing && dist < range))
            })
            .collect()
    }

    pub fn alive_target(&self, id: u16) -> Option<&Shown> {
        self.ships.get(id as usize)?.as_ref().filter(|s| s.state.alive())
    }
}

pub fn blend(a: Quat, b: Quat, t: f32) -> Quat {
    let same = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w >= 0.0;
    let s = if same { t } else { -t };
    let k = 1.0 - t;
    Quat { x: a.x * k + b.x * s, y: a.y * k + b.y * s, z: a.z * k + b.z * s, w: a.w * k + b.w * s }.normalized()
}
