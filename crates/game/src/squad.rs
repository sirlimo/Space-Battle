//! How the player leads: locking targets, and sending wingmen one by one or
//! all together.

use battle_core::math::Vec3;
use battle_core::sim::{LOCKS, NO_TARGET, SQUAD, Squad, Task};

/// Held longer than this, a key speaks to everyone instead of one.
const HOLD: f32 = 0.35;
/// Holding the lock key widens the zone from the first of these angles to the
/// second, in radians, over `WIDEN` seconds.
const ZONE: [f32; 2] = [0.05, 0.48];
const WIDEN: f32 = 1.2;
/// A single press locks the enemy closest to the sight, within this angle.
const PRESS_ZONE: f32 = 0.6;

/// An enemy the player could lock.
#[derive(Clone, Copy)]
pub struct Enemy {
    pub id: u16,
    pub life: u8,
    pub pos: Vec3,
    /// From the player's sight, in radians.
    pub angle: f32,
    /// Close enough to be locked; it then stays locked at any distance.
    pub near: bool,
}

/// What the player's orders depend on, at one moment.
#[derive(Default)]
pub struct Field {
    /// Every living one.
    pub enemies: Vec<Enemy>,
    /// Where each living wingman is.
    pub wingmen: [Option<Vec3>; SQUAD],
}

impl Field {
    fn enemy(&self, id: u16, life: u8) -> Option<&Enemy> {
        self.enemies.iter().find(|e| (e.id, e.life) == (id, life))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Key {
    Lock = 0,
    Attack = 1,
    Cover = 2,
}

pub struct Leader {
    pub armed: bool,
    pub tasks: [Task; SQUAD],
    /// What each wingman goes back to after an attack.
    before: [Task; SQUAD],
    /// Which life of the ship each attacker was sent after.
    lives: [u8; SQUAD],
    locks: Vec<(u16, u8)>,
    /// Already locked when the key went down: let go if this is a short press.
    letting_go: Option<u16>,
    /// How long each key has been held.
    held: [Option<f32>; 3],
    pub news: String,
    pub since_news: f32,
}

impl Leader {
    pub fn new() -> Leader {
        Leader {
            armed: true,
            tasks: [Task::Formation; SQUAD],
            before: [Task::Formation; SQUAD],
            lives: [0; SQUAD],
            locks: Vec::new(),
            letting_go: None,
            held: [None; 3],
            news: String::new(),
            since_news: 1e9,
        }
    }

    pub fn orders(&self) -> Squad {
        let mut locks = [NO_TARGET; LOCKS];
        for (to, (id, _)) in locks.iter_mut().zip(&self.locks) {
            *to = *id;
        }
        Squad { armed: self.armed, tasks: self.tasks, locks }
    }

    pub fn locked(&self, id: u16) -> bool {
        self.locks.iter().any(|l| l.0 == id)
    }
    pub fn locks(&self) -> usize {
        self.locks.len()
    }
    pub fn attackers(&self, id: u16) -> usize {
        self.tasks.iter().filter(|t| **t == Task::Attack(id)).count()
    }

    /// Size of the zone being locked, while the key is held.
    pub fn zone(&self) -> Option<f32> {
        let grown = (self.held[Key::Lock as usize]? - HOLD) / WIDEN;
        (grown >= 0.0).then(|| ZONE[0] + (ZONE[1] - ZONE[0]) * grown.min(1.0))
    }

    pub fn say(&mut self, news: impl Into<String>) {
        (self.news, self.since_news) = (news.into(), 0.0);
    }

    pub fn update(&mut self, dt: f32, field: &Field) {
        self.since_news += dt;
        self.locks.retain(|&(id, life)| field.enemy(id, life).is_some());
        for i in 0..SQUAD {
            if let Task::Attack(id) = self.tasks[i] {
                if field.enemy(id, self.lives[i]).is_none() {
                    self.tasks[i] = self.before[i];
                    self.say("Cible détruite, l'ailier revient");
                } else if field.wingmen[i].is_none() {
                    // Shot down on the way: the next ship starts beside the player.
                    self.tasks[i] = Task::Formation;
                }
            }
        }
        for key in [Key::Lock, Key::Attack, Key::Cover] {
            let Some(held) = &mut self.held[key as usize] else { continue };
            let before = *held;
            *held += dt;
            let now_long = before < HOLD && *held >= HOLD;
            match key {
                Key::Attack if now_long => self.attack(field, SQUAD),
                Key::Cover if now_long => self.cover(field, SQUAD),
                _ => {}
            }
        }
        if let Some(zone) = self.zone() {
            let mut inside: Vec<Enemy> = field.enemies.iter().filter(|e| e.near && e.angle < zone && !self.locked(e.id)).copied().collect();
            inside.sort_by(|a, b| a.angle.total_cmp(&b.angle));
            inside.truncate(LOCKS - self.locks.len());
            self.locks.extend(inside.iter().map(|e| (e.id, e.life)));
        }
    }

    /// Acts at once for one target or wingman; holding the key does the rest.
    pub fn press(&mut self, key: Key, field: &Field) {
        self.held[key as usize] = Some(0.0);
        match key {
            Key::Lock => self.lock(field),
            Key::Attack => self.attack(field, 1),
            Key::Cover => self.cover(field, 1),
        }
    }
    pub fn release(&mut self, key: Key) {
        let held = self.held[key as usize].take();
        if key == Key::Lock
            && let (Some(id), Some(..HOLD)) = (self.letting_go.take(), held)
        {
            self.locks.retain(|l| l.0 != id);
        }
    }
    pub fn release_all(&mut self) {
        self.held = [None; 3];
    }

    /// Locks the enemy closest to the sight, or gets ready to let it go if it was locked.
    fn lock(&mut self, field: &Field) {
        let near = field.enemies.iter().filter(|e| e.near && e.angle < PRESS_ZONE).min_by(|a, b| a.angle.total_cmp(&b.angle));
        let Some(e) = near else { return };
        if self.locked(e.id) {
            self.letting_go = Some(e.id);
            return;
        }
        if self.locks.len() == LOCKS {
            self.locks.remove(0);
        }
        self.locks.push((e.id, e.life));
    }

    pub fn unlock_all(&mut self) {
        self.locks.clear();
    }

    /// Everyone comes back beside the player.
    pub fn recall(&mut self) {
        self.tasks = [Task::Formation; SQUAD];
        self.say("Escouade, en formation !");
    }

    /// Between shooting ahead and dodging. Those sent elsewhere stay there.
    pub fn change_formation(&mut self) {
        self.armed = !self.armed;
        self.say(if self.armed { "Formation d'attaque : ils tirent devant toi" } else { "Formation d'esquive : ils ne tirent plus" });
    }

    /// Sends up to `count` wingmen who fly beside the player or cover them,
    /// each to the locked enemy with the fewest attackers.
    fn attack(&mut self, field: &Field, count: usize) {
        if self.locks.is_empty() {
            self.say("Aucune cible verrouillée (F)");
            return;
        }
        let mut sent = 0;
        while sent < count {
            let Some(&(id, life)) = self.locks.iter().min_by_key(|l| self.attackers(l.0)) else { break };
            let Some(target) = field.enemy(id, life) else { break };
            let free = |i: &usize| matches!(self.tasks[*i], Task::Formation | Task::Cover);
            let nearest = (0..SQUAD)
                .filter(free)
                .filter_map(|i| Some((i, (field.wingmen[i]? - target.pos).length(), self.tasks[i] == Task::Cover)))
                .min_by(|a, b| a.2.cmp(&b.2).then(a.1.total_cmp(&b.1)));
            let Some((i, _, _)) = nearest else { break };
            (self.before[i], self.lives[i], self.tasks[i]) = (self.tasks[i], life, Task::Attack(id));
            sent += 1;
            self.say(format!("Ailier {} attaque la cible", i + 1));
        }
        self.report(sent, count, "ailiers attaquent les cibles");
    }

    /// Sends up to `count` wingmen from the formation to protect the player.
    fn cover(&mut self, field: &Field, count: usize) {
        let mut sent = 0;
        for i in (0..SQUAD).filter(|&i| field.wingmen[i].is_some()) {
            if sent < count && self.tasks[i] == Task::Formation {
                self.tasks[i] = Task::Cover;
                sent += 1;
                self.say(format!("Ailier {} te couvre", i + 1));
            }
        }
        self.report(sent, count, "ailiers te couvrent");
    }

    /// Everyone left in the formation takes on an enemy.
    pub fn engage(&mut self) {
        let mut sent = 0;
        for t in self.tasks.iter_mut().filter(|t| **t == Task::Formation) {
            *t = Task::Engage;
            sent += 1;
        }
        self.report(sent, SQUAD, "ailiers engagent l'ennemi");
    }

    fn report(&mut self, sent: usize, asked: usize, what: &str) {
        // Holding a key after its last wingman left is not worth a complaint.
        if sent > 1 {
            self.say(format!("{sent} {what}"));
        } else if sent == 0 && asked == 1 || sent == 0 && self.held == [None; 3] {
            self.say("Aucun ailier disponible (1 pour les rappeler)");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use battle_core::math::vec3;

    fn field(angles: &[f32]) -> Field {
        let enemy = |(i, &angle): (usize, &f32)| Enemy { id: 10 + i as u16, life: 0, pos: vec3(0.0, 0.0, 500.0), angle, near: true };
        Field { enemies: angles.iter().enumerate().map(enemy).collect(), wingmen: [0.0, 1.0, 2.0, 3.0].map(|x| Some(vec3(x, 0.0, x))) }
    }
    fn hold(l: &mut Leader, key: Key, f: &Field, seconds: f32) {
        l.press(key, f);
        (0..(seconds * 60.0) as u32).for_each(|_| l.update(1.0 / 60.0, f));
        l.release(key);
    }
    fn sent(l: &Leader) -> [usize; 3] {
        [10, 11, 12].map(|id| l.attackers(id))
    }

    #[test]
    fn a_press_locks_one_target_and_holding_locks_a_zone() {
        let f = field(&[0.2, 0.1, 0.3, 0.9]);
        let mut l = Leader::new();
        hold(&mut l, Key::Lock, &f, 0.1);
        assert!(l.locks() == 1 && l.locked(11));
        hold(&mut l, Key::Lock, &f, 0.1);
        assert_eq!(l.locks(), 0, "a second press lets it go");
        hold(&mut l, Key::Lock, &f, 0.1);
        hold(&mut l, Key::Lock, &f, 2.0);
        assert!(l.locks() == 3 && !l.locked(13), "holding never lets go");
        // Never more than the host accepts; destroyed enemies are forgotten.
        l.unlock_all();
        hold(&mut l, Key::Lock, &field(&[0.1; 20]), 2.0);
        assert_eq!(l.locks(), LOCKS);
        l.update(0.1, &field(&[0.1; 3]));
        assert_eq!(l.locks(), 3);
    }

    #[test]
    fn a_press_sends_one_wingman_and_holding_sends_the_rest() {
        let f = field(&[0.1, 0.2, 0.3]);
        let mut l = Leader::new();
        hold(&mut l, Key::Attack, &f, 0.1);
        assert_eq!(sent(&l), [0; 3], "nothing is locked");
        hold(&mut l, Key::Lock, &f, 2.0);
        hold(&mut l, Key::Attack, &f, 0.1);
        assert_eq!(sent(&l), [1, 0, 0]);
        hold(&mut l, Key::Cover, &f, 0.1);
        assert_eq!(l.tasks.iter().filter(|t| **t == Task::Cover).count(), 1);
        // The two left in formation go first, then the one covering.
        hold(&mut l, Key::Attack, &f, 1.0);
        assert_eq!(sent(&l), [2, 1, 1]);
        // Once its target is destroyed, each goes back to what it did.
        l.update(0.1, &field(&[]));
        assert_eq!(l.tasks.iter().filter(|t| **t == Task::Cover).count(), 1);
        assert_eq!(l.tasks.iter().filter(|t| **t == Task::Formation).count(), 3);
        hold(&mut l, Key::Cover, &f, 1.0);
        assert_eq!(l.tasks, [Task::Cover; SQUAD]);
    }

    #[test]
    fn changing_formation_calls_nobody_back() {
        let mut l = Leader::new();
        l.engage();
        l.change_formation();
        assert!(!l.armed && l.tasks == [Task::Engage; SQUAD]);
        l.recall();
        assert!(!l.armed && l.tasks == [Task::Formation; SQUAD]);
    }
}
