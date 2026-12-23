//! The player's choices, kept from one game to the next.

use std::path::PathBuf;

use crate::pilot::Style;

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub volume: f32,
    pub sensitivity: f32,
    pub invert: bool,
    pub style: Style,
    /// Shots bend towards a target close to the sight.
    pub help: bool,
    /// In a plane: pulling the mouse back raises the nose.
    pub pull: bool,
    pub cockpit: bool,
    pub ships: usize,
    pub cooperative: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { volume: 0.6, sensitivity: 1.0, invert: false, style: Style::Assisted, help: true, pull: true, cockpit: false, ships: 300, cooperative: true }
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
                // Called "style" before version 0.6, which starts everyone afresh
                // on the assisted turn.
                ("controls", Some(n)) => s.style = Style::ALL.get(n as usize).copied().unwrap_or(s.style),
                ("help", Some(n)) => s.help = n != 0.0,
                ("pull", Some(n)) => s.pull = n != 0.0,
                ("cockpit", Some(n)) => s.cockpit = n != 0.0,
                ("ships", Some(n)) => s.ships = n.clamp(40.0, 600.0) as usize,
                ("cooperative", Some(n)) => s.cooperative = n != 0.0,
                _ => {}
            }
        }
        s
    }

    fn text(&self) -> String {
        format!(
            "volume={}\nsensitivity={}\ninvert={}\ncontrols={}\nhelp={}\npull={}\ncockpit={}\nships={}\ncooperative={}\n",
            self.volume, self.sensitivity, self.invert as u8, self.style as u8, self.help as u8, self.pull as u8, self.cockpit as u8, self.ships, self.cooperative as u8
        )
    }

    pub fn save(&self) {
        if let Some(p) = path() {
            // Losing the settings is not worth interrupting the player.
            let _ = std::fs::write(p, self.text());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_nonsense() {
        let s = Settings { volume: 0.25, sensitivity: 1.5, invert: true, style: Style::Weightless, help: false, pull: false, cockpit: true, ships: 80, cooperative: false };
        assert!(Settings::parse(&s.text()) == s);
        let odd = Settings::parse("volume=NaN\nships=-4\n???\nsensitivity=99");
        assert!(odd.volume == 0.6 && odd.ships == 40 && odd.sensitivity == 3.0);
    }
}
