//! What a client needs to know about a ship, in the reduced precision sent on
//! the wire, and its encoding as a difference from a state the client has.

use crate::bits::{BitReader, BitWriter};
use crate::guns::{HEAVY, Hand};
use crate::math::{Quat, Vec3, vec3};
use crate::parts::{Model, PARTS, ZONES, parts};
use crate::sim::{Body, Class, TICK_RATE, Team};

pub const MAX_SHIPS: usize = 1 << ID_BITS;
pub const ID_BITS: u32 = 10;
/// The battle fits in a cube of this half-size, in metres.
pub const WORLD_HALF: f32 = 16_000.0;

const POS_PER_M: f32 = 32.0;
const VEL_PER_MS: f32 = 16.0;
const POS_BITS: u32 = 20;
const VEL_BITS: u32 = 17;
const ROT_BITS: u32 = 10;
const POS_LIMIT: i32 = (1 << (POS_BITS - 1)) - 1;
const VEL_LIMIT: i32 = (1 << (VEL_BITS - 1)) - 1;

/// A place in few bits, to about 4 metres.
pub fn pack_place(v: Vec3) -> [i16; 3] {
    [v.x, v.y, v.z].map(|c| ((c / PLACE_STEP).round() as i16).clamp(-PLACE_MAX, PLACE_MAX))
}
pub fn unpack_place(p: [i16; 3]) -> Vec3 {
    vec3(p[0] as f32, p[1] as f32, p[2] as f32) * PLACE_STEP
}
pub(crate) fn write_place(w: &mut BitWriter, p: [i16; 3]) {
    p.iter().for_each(|&c| w.write((c.clamp(-PLACE_MAX, PLACE_MAX) + PLACE_MAX) as u32, PLACE_BITS));
}
pub(crate) fn read_place(r: &mut BitReader) -> Option<[i16; 3]> {
    let mut p = [0; 3];
    for c in &mut p {
        *c = r.read(PLACE_BITS)? as i16 - PLACE_MAX;
    }
    Some(p)
}
const PLACE_BITS: u32 = 13;
const PLACE_MAX: i16 = 4095;
const PLACE_STEP: f32 = WORLD_HALF / PLACE_MAX as f32;

/// Where and when a frigate comes out of folded space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fold {
    to: [i16; 3],
    /// The low bits of the tick.
    at: u16,
}

const FOLD_BITS: u32 = 10;
const FOLD_MASK: u32 = (1 << FOLD_BITS) - 1;

impl Fold {
    pub fn new(to: Vec3, at: u32) -> Fold {
        Fold { to: pack_place(to), at: (at & FOLD_MASK) as u16 }
    }
    pub fn place(&self) -> Vec3 {
        unpack_place(self.to)
    }
    /// The tick of the arrival, given one less than 8 seconds away from it.
    pub fn arrival(&self, near: u32) -> u32 {
        let ahead = (self.at as u32).wrapping_sub(near) & FOLD_MASK;
        if ahead > FOLD_MASK / 2 { (near + ahead).saturating_sub(FOLD_MASK + 1) } else { near + ahead }
    }
}

/// Who flies a ship.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pilot {
    Computer = 0,
    /// The computer, flying in formation: its guns turn like a player's.
    Wingman = 1,
    Human = 2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetState {
    pub pos: [i32; 3],
    pub vel: [i32; 3],
    /// Index of the largest quaternion component, then the three others.
    pub rot: [u32; 4],
    /// 0 (destroyed) to 15 (intact).
    pub hull: u8,
    /// Each part, see `parts`: 0 (destroyed) to `PART_LEVELS` (intact).
    pub parts: [u8; PARTS],
    /// The same for each zone of a frigate's hull, see `parts::zone_at`.
    pub zones: [u8; ZONES],
    /// Changes at each respawn, so a client never glides a ship to its new spot.
    pub life: u8,
    /// Counts shots, modulo 16. Clients draw the shots from this and the target.
    pub shots: u8,
    pub target: u16,
    pub pilot: Pilot,
    pub class: Class,
    pub team: Team,
    /// For frigates: counts salvos of the heavy guns, modulo 8, which turrets
    /// took part in the last, and where the captain aims, see `pack_dir`.
    pub volleys: u8,
    pub salvo: u8,
    /// 0 (down) to 15 (full).
    pub shield: u8,
    pub gun: [i16; 3],
    /// The gun that a player on board works.
    pub hand: Option<Hand>,
    /// Also while it is destroyed, to come back.
    pub fold: Option<Fold>,
}

const PART_BITS: u32 = 3;
pub const PART_LEVELS: u8 = 7;

const DIR_BITS: u32 = 10;
const DIR_MAX: f32 = 511.0;

/// A direction in few bits, to about a tenth of a degree.
pub fn pack_dir(v: Vec3) -> [i16; 3] {
    let v = v.normalized_or(Vec3::FORWARD);
    [v.x, v.y, v.z].map(|c| (c * DIR_MAX).round() as i16)
}
/// None for a direction that was never set.
pub fn unpack_dir(d: [i16; 3]) -> Option<Vec3> {
    let v = vec3(d[0] as f32, d[1] as f32, d[2] as f32);
    (v.length() > DIR_MAX * 0.5).then(|| v.normalized_or(Vec3::FORWARD))
}
pub(crate) fn write_dir(w: &mut BitWriter, d: [i16; 3]) {
    d.iter().for_each(|&c| w.write((c + 512).clamp(0, 1023) as u32, DIR_BITS));
}
pub(crate) fn read_dir(r: &mut BitReader) -> Option<[i16; 3]> {
    let mut d = [0; 3];
    for c in &mut d {
        *c = r.read(DIR_BITS)? as i16 - 512;
    }
    Some(d)
}

/// A gun worked by a player on board.
pub(crate) fn write_hand(w: &mut BitWriter, h: Option<Hand>) {
    w.flag(h.is_some());
    if let Some(h) = h {
        w.write(h.gun as u32, 4);
        write_dir(w, h.dir);
        w.flag(h.fire);
    }
}
pub(crate) fn read_hand(r: &mut BitReader) -> Option<Option<Hand>> {
    if !r.flag()? {
        return Some(None);
    }
    Some(Some(Hand { gun: r.read(4)? as u8, dir: read_dir(r)?, fire: r.flag()? }))
}

fn quantize(v: Vec3, scale: f32, limit: i32) -> [i32; 3] {
    [v.x, v.y, v.z].map(|c| ((c * scale).round() as i32).clamp(-limit, limit))
}

fn dequantize(v: [i32; 3], scale: f32) -> Vec3 {
    let k = 1.0 / scale;
    vec3(v[0] as f32 * k, v[1] as f32 * k, v[2] as f32 * k)
}

fn pack_rot(q: Quat) -> [u32; 4] {
    let c = [q.x, q.y, q.z, q.w];
    let big = (0..4).max_by(|&a, &b| c[a].abs().total_cmp(&c[b].abs())).unwrap_or(3);
    let sign = if c[big] < 0.0 { -1.0 } else { 1.0 };
    let max = ((1 << ROT_BITS) - 1) as f32;
    let mut out = [big as u32, 0, 0, 0];
    let mut i = 1;
    for (j, v) in c.iter().enumerate() {
        if j != big {
            let unit = (v * sign * std::f32::consts::FRAC_1_SQRT_2 + 0.5).clamp(0.0, 1.0);
            out[i] = (unit * max).round() as u32;
            i += 1;
        }
    }
    out
}

fn unpack_rot(r: [u32; 4]) -> Quat {
    let max = ((1 << ROT_BITS) - 1) as f32;
    let mut c = [0.0f32; 4];
    let mut sum = 0.0;
    let mut i = 1;
    for (j, v) in c.iter_mut().enumerate() {
        if j != r[0] as usize {
            *v = (r[i] as f32 / max - 0.5) * std::f32::consts::SQRT_2;
            sum += *v * *v;
            i += 1;
        }
    }
    c[r[0] as usize & 3] = (1.0f32 - sum).max(0.0).sqrt();
    Quat { x: c[0], y: c[1], z: c[2], w: c[3] }.normalized()
}

impl NetState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        body: &Body, hull: u8, parts: [u8; PARTS], life: u8, shots: u8, target: u16, class: Class, team: Team, pilot: Pilot,
    ) -> NetState {
        NetState {
            pos: quantize(body.pos, POS_PER_M, POS_LIMIT),
            vel: quantize(body.velocity(), VEL_PER_MS, VEL_LIMIT),
            rot: pack_rot(body.rot),
            hull,
            parts,
            zones: [PART_LEVELS; ZONES],
            life: life & 3,
            shots: shots & 15,
            target,
            pilot,
            class,
            team,
            volleys: 0,
            salvo: 0,
            shield: 0,
            gun: [0; 3],
            hand: None,
            fold: None,
        }
    }
    /// Its shape, for a big ship.
    pub fn model(&self) -> Model {
        Model::of(self.class, self.team)
    }
    pub fn alive(&self) -> bool {
        self.hull > 0
    }
    pub fn position(&self) -> Vec3 {
        dequantize(self.pos, POS_PER_M)
    }
    pub fn velocity(&self) -> Vec3 {
        dequantize(self.vel, VEL_PER_MS)
    }
    pub fn rotation(&self) -> Quat {
        unpack_rot(self.rot)
    }

    /// Where the ship would be `ticks` later in a straight line. Whole-number
    /// arithmetic, so both ends of the connection get exactly the same answer.
    pub fn extrapolated(&self, ticks: u32) -> NetState {
        const DIV: i64 = TICK_RATE as i64 * (VEL_PER_MS / POS_PER_M * 1024.0) as i64;
        let mut s = *self;
        for i in 0..3 {
            let moved = self.vel[i] as i64 * ticks as i64 * 1024 / DIV;
            s.pos[i] = (self.pos[i] as i64 + moved).clamp(-POS_LIMIT as i64, POS_LIMIT as i64) as i32;
        }
        s
    }

    /// `base` is a state the client has, already extrapolated to now.
    pub fn write(&self, w: &mut BitWriter, base: Option<&NetState>) {
        let Some(b) = base else {
            for p in self.pos {
                w.write((p + POS_LIMIT) as u32, POS_BITS);
            }
            for v in self.vel {
                w.write((v + VEL_LIMIT) as u32, VEL_BITS);
            }
            self.write_rot(w);
            w.write(self.hull as u32, 4);
            self.write_misc(w);
            w.write(self.class as u32, 2);
            w.write(self.team as u32, 1);
            self.write_parts(w, None);
            if self.class.big() {
                self.write_salvo(w);
                write_dir(w, self.gun);
                write_hand(w, self.hand);
                w.write(self.shield as u32, 4);
                self.write_fold(w);
                write_levels(w, &self.zones, &[PART_LEVELS; ZONES]);
            }
            return;
        };
        write_triple(w, sub(self.pos, b.pos), POS_WIDTHS);
        write_triple(w, sub(self.vel, b.vel), VEL_WIDTHS);
        w.flag(self.rot != b.rot);
        if self.rot != b.rot {
            let d = [1, 2, 3].map(|i| self.rot[i] as i32 - b.rot[i] as i32);
            let small = self.rot[0] == b.rot[0];
            w.flag(small);
            if small {
                write_triple(w, d, ROT_WIDTHS);
            } else {
                self.write_rot(w);
            }
        }
        w.flag(self.hull != b.hull);
        if self.hull != b.hull {
            w.write(self.hull as u32, 4);
        }
        w.flag(self.parts != b.parts);
        if self.parts != b.parts {
            self.write_parts(w, Some(b));
        }
        let misc = (self.life, self.shots, self.target, self.pilot) != (b.life, b.shots, b.target, b.pilot);
        w.flag(misc);
        if misc {
            self.write_misc(w);
        }
        if self.class.big() {
            let shot = (self.volleys, self.salvo) != (b.volleys, b.salvo);
            w.flag(shot);
            if shot {
                self.write_salvo(w);
            }
            w.flag(self.gun != b.gun);
            if self.gun != b.gun {
                write_dir(w, self.gun);
            }
            w.flag(self.hand != b.hand);
            if self.hand != b.hand {
                write_hand(w, self.hand);
            }
            w.flag(self.shield != b.shield);
            if self.shield != b.shield {
                w.write(self.shield as u32, 4);
            }
            w.flag(self.fold != b.fold);
            if self.fold != b.fold {
                self.write_fold(w);
            }
            w.flag(self.zones != b.zones);
            if self.zones != b.zones {
                write_levels(w, &self.zones, &b.zones);
            }
        }
    }

    pub fn read(r: &mut BitReader, base: Option<&NetState>) -> Option<NetState> {
        let Some(b) = base else {
            let mut pos = [0; 3];
            for p in &mut pos {
                *p = r.read(POS_BITS)? as i32 - POS_LIMIT;
            }
            let mut vel = [0; 3];
            for v in &mut vel {
                *v = r.read(VEL_BITS)? as i32 - VEL_LIMIT;
            }
            let rot = read_rot(r)?;
            let hull = r.read(4)? as u8;
            let (life, shots, target, pilot) = read_misc(r)?;
            let class = *Class::ALL.get(r.read(2)? as usize)?;
            let team = if r.flag()? { Team::Red } else { Team::Blue };
            let parts = read_parts(r, class, team, None)?;
            let ((volleys, salvo), gun, hand, shield, fold, zones) = if class.big() {
                (read_salvo(r)?, read_dir(r)?, read_hand(r)?, r.read(4)? as u8, read_fold(r)?, read_levels(r, &[PART_LEVELS; ZONES], ZONES)?)
            } else {
                ((0, 0), [0; 3], None, 0, None, [PART_LEVELS; ZONES])
            };
            return Some(NetState { pos, vel, rot, hull, parts, zones, life, shots, target, pilot, class, team, volleys, salvo, gun, hand, shield, fold });
        };
        let mut s = *b;
        s.pos = add(b.pos, read_triple(r, POS_WIDTHS)?, POS_LIMIT);
        s.vel = add(b.vel, read_triple(r, VEL_WIDTHS)?, VEL_LIMIT);
        if r.flag()? {
            if r.flag()? {
                let d = read_triple(r, ROT_WIDTHS)?;
                for (c, d) in s.rot[1..].iter_mut().zip(d) {
                    *c = (*c as i32 + d).clamp(0, (1 << ROT_BITS) - 1) as u32;
                }
            } else {
                s.rot = read_rot(r)?;
            }
        }
        if r.flag()? {
            s.hull = r.read(4)? as u8;
        }
        if r.flag()? {
            s.parts = read_parts(r, s.class, s.team, Some(&b.parts))?;
        }
        if r.flag()? {
            (s.life, s.shots, s.target, s.pilot) = read_misc(r)?;
        }
        if s.class.big() {
            if r.flag()? {
                (s.volleys, s.salvo) = read_salvo(r)?;
            }
            if r.flag()? {
                s.gun = read_dir(r)?;
            }
            if r.flag()? {
                s.hand = read_hand(r)?;
            }
            if r.flag()? {
                s.shield = r.read(4)? as u8;
            }
            if r.flag()? {
                s.fold = read_fold(r)?;
            }
            if r.flag()? {
                s.zones = read_levels(r, &s.zones, ZONES)?;
            }
        }
        Some(s)
    }

    fn write_rot(&self, w: &mut BitWriter) {
        w.write(self.rot[0], 2);
        for c in &self.rot[1..] {
            w.write(*c, ROT_BITS);
        }
    }
    fn write_parts(&self, w: &mut BitWriter, base: Option<&NetState>) {
        let count = parts(self.class, self.team).len();
        write_levels(w, &self.parts[..count], &base.map_or([PART_LEVELS; PARTS], |b| b.parts));
    }
    fn write_salvo(&self, w: &mut BitWriter) {
        w.write(self.volleys as u32, 3);
        w.write(self.salvo as u32, HEAVY as u32);
    }
    fn write_fold(&self, w: &mut BitWriter) {
        w.flag(self.fold.is_some());
        if let Some(f) = self.fold {
            write_place(w, f.to);
            w.write(f.at as u32, FOLD_BITS);
        }
    }
    fn write_misc(&self, w: &mut BitWriter) {
        w.write(self.life as u32, 2);
        w.write(self.shots as u32, 4);
        w.write(self.target as u32, ID_BITS);
        w.write(self.pilot as u32, 2);
    }
}

fn read_rot(r: &mut BitReader) -> Option<[u32; 4]> {
    Some([r.read(2)?, r.read(ROT_BITS)?, r.read(ROT_BITS)?, r.read(ROT_BITS)?])
}
fn read_parts(r: &mut BitReader, class: Class, team: Team, base: Option<&[u8; PARTS]>) -> Option<[u8; PARTS]> {
    let count = parts(class, team).len();
    let new = std::array::from_fn(|i| if i < count { PART_LEVELS } else { 0 });
    read_levels(r, base.unwrap_or(&new), count)
}
/// Only those that changed.
fn write_levels(w: &mut BitWriter, all: &[u8], base: &[u8]) {
    for (now, before) in all.iter().zip(base) {
        w.flag(now != before);
        if now != before {
            w.write(*now as u32, PART_BITS);
        }
    }
}
fn read_levels<const N: usize>(r: &mut BitReader, base: &[u8; N], count: usize) -> Option<[u8; N]> {
    let mut all = *base;
    for left in &mut all[..count] {
        if r.flag()? {
            *left = r.read(PART_BITS)? as u8;
        }
    }
    Some(all)
}
fn read_salvo(r: &mut BitReader) -> Option<(u8, u8)> {
    Some((r.read(3)? as u8, r.read(HEAVY as u32)? as u8))
}
fn read_fold(r: &mut BitReader) -> Option<Option<Fold>> {
    if !r.flag()? {
        return Some(None);
    }
    Some(Some(Fold { to: read_place(r)?, at: r.read(FOLD_BITS)? as u16 }))
}
fn read_misc(r: &mut BitReader) -> Option<(u8, u8, u16, Pilot)> {
    let (life, shots, target) = (r.read(2)? as u8, r.read(4)? as u8, r.read(ID_BITS)? as u16);
    let pilot = *[Pilot::Computer, Pilot::Wingman, Pilot::Human].get(r.read(2)? as usize)?;
    Some((life, shots, target, pilot))
}

fn sub(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [i32; 3], b: [i32; 3], limit: i32) -> [i32; 3] {
    [0, 1, 2].map(|i| (a[i] + b[i]).clamp(-limit, limit))
}

// Bits per number for the three sizes of difference; the last holds any value.
const POS_WIDTHS: [u32; 3] = [5, 9, POS_BITS + 1];
const VEL_WIDTHS: [u32; 3] = [4, 8, VEL_BITS + 1];
const ROT_WIDTHS: [u32; 3] = [4, 7, ROT_BITS + 1];

/// Two bits choose a width (0 = no change), then three signed numbers follow.
fn write_triple(w: &mut BitWriter, d: [i32; 3], widths: [u32; 3]) {
    if d == [0; 3] {
        w.write(0, 2);
        return;
    }
    let fits = |bits: u32| d.iter().all(|v| (-(1 << (bits - 1))..1 << (bits - 1)).contains(v));
    let i = widths.iter().position(|&b| fits(b)).unwrap_or(2);
    w.write(i as u32 + 1, 2);
    for v in d {
        w.write((v + (1 << (widths[i] - 1))) as u32, widths[i]);
    }
}

fn read_triple(r: &mut BitReader, widths: [u32; 3]) -> Option<[i32; 3]> {
    let size = r.read(2)? as usize;
    if size == 0 {
        return Some([0; 3]);
    }
    let bits = widths[size - 1];
    let mut d = [0; 3];
    for v in &mut d {
        *v = r.read(bits)? as i32 - (1 << (bits - 1));
    }
    Some(d)
}
