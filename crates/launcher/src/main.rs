//! The only file players download by hand: updates the game, then starts it.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::Command;

use launcher::{LAST, Launcher, Ready};

#[cfg(windows)]
mod window;

fn launcher() -> Option<Launcher> {
    let folder = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("XDG_DATA_HOME"))?;
    Some(Launcher::new(PathBuf::from(folder).join("SpaceBattle"), LAST))
}

/// Options given to the launcher go to the game.
fn start(ready: &Ready) -> Result<(), String> {
    let mut command = Command::new(&ready.game);
    command.args(std::env::args_os().skip(1));
    // Not the game's own folder, which must stay free to be replaced.
    if let Some(folder) = ready.game.ancestors().nth(3) {
        command.current_dir(folder);
    }
    command.spawn().map(drop).map_err(|e| format!("Le jeu ne démarre pas : {e}"))
}

#[cfg(windows)]
fn main() {
    window::run();
}

/// The game is only published for Windows; elsewhere this only downloads it.
#[cfg(not(windows))]
fn main() -> Result<(), String> {
    let launcher = launcher().ok_or("XDG_DATA_HOME n'est pas défini")?;
    let _lock = launcher.lock().map_err(|e| e.to_string())?.ok_or("Le lanceur est déjà ouvert.")?;
    let ready = launcher.prepare(|step| eprintln!("{step:?}"))?;
    println!("{ready:?}");
    start(&ready)
}
