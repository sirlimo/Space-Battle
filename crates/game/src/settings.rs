//! The player's choices, kept from one game to the next.

use std::path::PathBuf;

use battle_core::rules::{Rules, Skill};
use battle_core::sim::Team;

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub volume: f32,
    pub sensitivity: f32,
    pub invert: bool,
    /// Shots bend towards a target close to the sight.
    pub help: bool,
    pub cockpit: bool,
    /// Lamps cast shadows in the rooms of big ships.
    pub shadows: bool,
    /// Of the last battle created.
    pub rules: Rules,
    pub cooperative: bool,
    /// Where the player starts.
    pub side: Team,
    pub players: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { volume: 0.6, sensitivity: 1.0, invert: false, help: true, cockpit: false, shadows: true, rules: Rules::battle(), cooperative: true, side: Team::Blue, players: 40 }
    }
}

fn path() -> Option<PathBuf> {
    let folder = std::env::var_os("APPDATA").or_else(|| std::env::var_os("XDG_CONFIG_HOME"))?;
    Some(PathBuf::from(folder).join("space-battle.txt"))
}

impl Settings {
    pub fn load() -> Settings {
        path().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(Settings::default, |t| Settings::parse(&t))
    }

    fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let number = value.trim().parse::<f32>().ok().filter(|n| n.is_finite());
            match (name.trim(), number) {
                ("volume", Some(n)) => s.volume = n.clamp(0.0, 1.0),
                ("sensitivity", Some(n)) => s.sensitivity = n.clamp(0.2, 3.0),
                ("invert", Some(n)) => s.invert = n != 0.0,
                ("help", Some(n)) => s.help = n != 0.0,
                ("cockpit", Some(n)) => s.cockpit = n != 0.0,
                ("shadows", Some(n)) => s.shadows = n != 0.0,
                ("players", Some(n)) => s.players = n.clamp(2.0, 40.0) as u32,
                ("cooperative", Some(n)) => s.cooperative = n != 0.0,
                ("red_side", Some(n)) => s.side = if n != 0.0 { Team::Red } else { Team::Blue },
                (name, Some(n)) => set_rule(&mut s.rules, name, n),
                _ => {}
            }
        }
        s.rules = s.rules.sound();
        s
    }

    fn text(&self) -> String {
        let own = [
            ("volume", self.volume),
            ("sensitivity", self.sensitivity),
            ("invert", self.invert as u8 as f32),
            ("help", self.help as u8 as f32),
            ("cockpit", self.cockpit as u8 as f32),
            ("shadows", self.shadows as u8 as f32),
            ("cooperative", self.cooperative as u8 as f32),
            ("red_side", (self.side == Team::Red) as u8 as f32),
            ("players", self.players as f32),
        ];
        own.into_iter().chain(rules_by_name(&self.rules)).map(|(name, n)| format!("{name}={n}\n")).collect()
    }

    pub fn save(&self) {
        if let Some(p) = path() {
            // Losing the settings is not worth interrupting the player.
            let _ = std::fs::write(p, self.text());
        }
    }
}

fn rules_by_name(r: &Rules) -> [(&'static str, f32); 21] {
    let [blue, red] = r.fleets;
    [
        ("blue_fighters", blue.fighters as f32),
        ("blue_frigates", blue.frigates as f32),
        ("blue_motherships", blue.motherships as f32),
        ("blue_skill", blue.skill as u8 as f32),
        ("red_fighters", red.fighters as f32),
        ("red_frigates", red.frigates as f32),
        ("red_motherships", red.motherships as f32),
        ("red_skill", red.skill as u8 as f32),
        ("squad", r.squad as f32),
        ("size", r.size),
        ("gap", r.gap),
        ("wrecks", r.wrecks as f32),
        ("minutes", r.minutes as f32),
        ("goal", r.goal as f32),
        ("waves", r.waves as f32),
        ("delay", r.delay as f32),
        ("friendly_fire", r.friendly_fire as u8 as f32),
        ("damage", r.damage),
        ("shield", r.shield),
        ("hull", r.hull),
        ("jumps", r.jumps as u8 as f32),
    ]
}

/// Changes nothing if there is no such rule. See `Rules::sound` for the limits.
fn set_rule(r: &mut Rules, name: &str, n: f32) {
    // Negative numbers become 0.
    let count = n as u32;
    let skill = Skill::ALL[(count as usize).min(2)];
    let [blue, red] = &mut r.fleets;
    match name {
        "blue_fighters" => blue.fighters = count,
        "blue_frigates" => blue.frigates = count,
        "blue_motherships" => blue.motherships = count,
        "blue_skill" => blue.skill = skill,
        "red_fighters" => red.fighters = count,
        "red_frigates" => red.frigates = count,
        "red_motherships" => red.motherships = count,
        "red_skill" => red.skill = skill,
        "squad" => r.squad = count,
        "size" => r.size = n,
        "gap" => r.gap = n,
        "wrecks" => r.wrecks = count,
        "minutes" => r.minutes = count,
        "goal" => r.goal = count,
        "waves" => r.waves = count,
        "delay" => r.delay = count,
        "friendly_fire" => r.friendly_fire = n != 0.0,
        "damage" => r.damage = n,
        "shield" => r.shield = n,
        "hull" => r.hull = n,
        "jumps" => r.jumps = n != 0.0,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_nonsense() {
        let mut rules = Rules { squad: 2, minutes: 45, waves: 2, delay: 9, friendly_fire: true, damage: 1.5, shield: 0.0, hull: 0.7, jumps: false, ..Rules::total_war() };
        rules.fleets[1] = battle_core::rules::Fleet { fighters: 33, frigates: 0, motherships: 2, skill: Skill::Ace };
        let s = Settings { volume: 0.25, sensitivity: 1.5, invert: true, help: false, cockpit: true, shadows: false, rules, cooperative: false, side: Team::Red, players: 12 };
        assert!(Settings::parse(&s.text()) == s);
        let odd = Settings::parse("volume=NaN\nred_fighters=-4\nblue_fighters=9999\n???\nsensitivity=99");
        assert!(odd.volume == 0.6 && odd.rules.fleets.map(|f| f.fighters) == [350, 0] && odd.sensitivity == 3.0);
    }
}
