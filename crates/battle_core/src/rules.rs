//! What the host chooses when they create a battle, and what the players are told
//! about how it goes.

use crate::bits::{BitReader, BitWriter};
use crate::sim::{Class, SQUAD, TICK_RATE, Team};

/// How well the computer's pilots and gunners shoot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Skill {
    Rookie,
    #[default]
    Regular,
    Ace,
}

impl Skill {
    pub const ALL: [Skill; 3] = [Skill::Rookie, Skill::Regular, Skill::Ace];
}

/// The ships of one team at the start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fleet {
    pub fighters: u32,
    pub frigates: u32,
    pub motherships: u32,
    pub skill: Skill,
}

impl Fleet {
    pub fn count(&self, class: Class) -> u32 {
        match class {
            Class::Fighter => self.fighters,
            Class::Frigate => self.frigates,
            Class::Mothership => self.motherships,
        }
    }
}

/// What the host's computer and the network can bear, for each team.
pub const MOST_FIGHTERS: u32 = 350;
pub const MOST_FRIGATES: u32 = 12;
pub const MOST_MOTHERSHIPS: u32 = 2;
/// `Rules::waves` for reinforcements without end.
pub const ENDLESS: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub fleets: [Fleet; 2],
    /// Wingmen of each player.
    pub squad: u32,
    /// How spread out the ships are, 1 being usual.
    pub size: f32,
    /// Between the two fleets at the start, in kilometres.
    pub gap: f32,
    /// Wrecks of frigates already there.
    pub wrecks: u32,
    /// Length of the battle in minutes, or 0 for no limit.
    pub minutes: u32,
    /// The first team to get this many points wins, or 0 for no such goal.
    pub goal: u32,
    /// How many times each fleet can be replaced, `ENDLESS` for no limit.
    pub waves: u32,
    /// Seconds to wait for a new ship, once the old one has burnt out.
    pub delay: u32,
    /// Players' shots also harm their own side.
    pub friendly_fire: bool,
    /// Share of the usual damage, shields and hulls.
    pub damage: f32,
    pub shield: f32,
    pub hull: f32,
    /// Black holes can be used to travel.
    pub jumps: bool,
}

/// A battle without end.
impl Default for Rules {
    fn default() -> Rules {
        let fleet = Fleet { fighters: 145, frigates: 5, motherships: 1, skill: Skill::Regular };
        Rules {
            fleets: [fleet; 2],
            squad: SQUAD as u32,
            size: 1.0,
            gap: 5.0,
            wrecks: 0,
            minutes: 0,
            goal: 0,
            waves: ENDLESS,
            delay: 4,
            friendly_fire: false,
            damage: 1.0,
            shield: 1.0,
            hull: 1.0,
            jumps: true,
        }
    }
}

impl Rules {
    pub fn skirmish() -> Rules {
        let fleet = Fleet { fighters: 25, frigates: 1, motherships: 0, skill: Skill::Regular };
        Rules { fleets: [fleet; 2], size: 0.6, gap: 3.0, minutes: 10, waves: 1, ..Rules::default() }
    }
    pub fn battle() -> Rules {
        Rules { minutes: 20, goal: 2000, ..Rules::default() }
    }
    pub fn total_war() -> Rules {
        let fleet = Fleet { fighters: 290, frigates: 10, motherships: 1, skill: Skill::Regular };
        Rules { fleets: [fleet; 2], size: 1.6, gap: 7.0, wrecks: 6, minutes: 30, waves: 3, ..Rules::default() }
    }

    /// Every value within what the game can bear.
    pub fn sound(mut self) -> Rules {
        for f in &mut self.fleets {
            f.fighters = f.fighters.min(MOST_FIGHTERS);
            f.frigates = f.frigates.min(MOST_FRIGATES);
            f.motherships = f.motherships.min(MOST_MOTHERSHIPS);
        }
        self.squad = self.squad.min(SQUAD as u32);
        self.size = self.size.clamp(0.4, 2.5);
        self.gap = self.gap.clamp(2.0, 12.0);
        self.wrecks = self.wrecks.min(10);
        self.minutes = self.minutes.min(120);
        self.goal = self.goal.min(10_000);
        self.waves = self.waves.min(ENDLESS);
        self.delay = self.delay.clamp(2, 60);
        self.damage = self.damage.clamp(0.25, 4.0);
        self.shield = self.shield.clamp(0.0, 4.0);
        self.hull = self.hull.clamp(0.25, 4.0);
        self
    }

    /// Ships of this kind that can still come once the first are lost. A mothership
    /// is never replaced, unless the battle has no end.
    pub(crate) fn reserve(&self, team: Team, class: Class) -> Option<u32> {
        let count = if class == Class::Mothership { 0 } else { self.fleets[team as usize].count(class) };
        (self.waves < ENDLESS).then_some(count * self.waves)
    }
}

/// Points for destroying a ship.
pub fn worth(class: Class) -> u32 {
    match class {
        Class::Fighter => 1,
        Class::Frigate => 10,
        Class::Mothership => 100,
    }
}

/// How a battle ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Goal,
    Time,
    /// A fleet has no ship left.
    Fleet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Nobody, if both did as well.
    pub winner: Option<Team>,
    pub why: End,
}

/// Seconds between the end of a battle and the next one.
pub const PAUSE: u32 = 15;

/// What every player is told, now and then, about the rules and the battle as a
/// whole.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Brief {
    pub delay: u8,
    pub jumps: bool,
    pub goal: u16,
    /// The tick at which time runs out, or the next battle starts.
    pub ends: Option<u32>,
    /// Ships that each team has or can still get, unless there is no limit.
    pub left: Option<[u16; 2]>,
    pub outcome: Option<Outcome>,
    /// Wrecks older than these, of each class, are from an earlier battle.
    pub first: [u16; 3],
}

impl Brief {
    pub fn seconds_left(&self, tick: u32) -> Option<u32> {
        self.ends.map(|e| e.saturating_sub(tick).div_ceil(TICK_RATE))
    }

    pub(crate) fn write(&self, w: &mut BitWriter) {
        w.write(self.delay as u32, 8);
        w.flag(self.jumps);
        w.write(self.goal as u32, 16);
        w.flag(self.ends.is_some());
        self.ends.into_iter().for_each(|e| w.write(e, 32));
        w.flag(self.left.is_some());
        self.left.into_iter().flatten().for_each(|n| w.write(n as u32, 16));
        w.flag(self.outcome.is_some());
        if let Some(o) = self.outcome {
            w.write(o.winner.map_or(2, |t| t as u32), 2);
            w.write(o.why as u32, 2);
        }
        self.first.iter().for_each(|&n| w.write(n as u32, 16));
    }

    pub(crate) fn read(r: &mut BitReader) -> Option<Brief> {
        let mut b = Brief { delay: r.read(8)? as u8, jumps: r.flag()?, goal: r.read(16)? as u16, ..Brief::default() };
        if r.flag()? {
            b.ends = Some(r.read(32)?);
        }
        if r.flag()? {
            b.left = Some([r.read(16)? as u16, r.read(16)? as u16]);
        }
        if r.flag()? {
            let winner = [Some(Team::Blue), Some(Team::Red), None].get(r.read(2)? as usize).copied()?;
            let why = [End::Goal, End::Time, End::Fleet].get(r.read(2)? as usize).copied()?;
            b.outcome = Some(Outcome { winner, why });
        }
        b.first = [r.read(16)? as u16, r.read(16)? as u16, r.read(16)? as u16];
        Some(b)
    }
}
