//! Keeps the game up to date: compares the installed version with the last one
//! published on GitHub, downloads it when they differ, and says what to start.
//!
//! In the launcher's folder: `game` is the installed version, `next` one that
//! is ready to replace it, `old` the one being replaced. The game always runs
//! from the same path, so Windows asks only once to let it use the network.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

/// Says which version is the last one (written by `outils/publier.sh`). Launchers
/// already handed out only know this address: it must never change. The game itself
/// can move, since `version.txt` gives its address.
pub const LAST: &str = match option_env!("SPACE_BATTLE_LAST") {
    Some(test) => test,
    None => "https://github.com/sirlimo/space-battle/raw/versions/version.txt",
};

/// The game inside a published archive.
const GAME: &str = "SpaceBattle/space-battle.exe";
/// Written last in a version's folder: a folder without it is incomplete.
const MARK: &str = "version.txt";

/// What `version.txt` says of a published version.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub name: String,
    url: String,
    size: u64,
    sha256: String,
}

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let field = |name: &str| {
            text.lines().filter_map(|l| l.split_once('=')).find(|(n, _)| n.trim() == name).map(|(_, v)| v.trim().to_string())
        };
        Some(Version {
            name: field("version")?,
            url: field("url")?,
            size: field("size")?.parse().ok()?,
            sha256: field("sha256")?.to_ascii_lowercase(),
        })
    }

    fn text(&self) -> String {
        format!("version={}\nurl={}\nsize={}\nsha256={}\n", self.name, self.url, self.size, self.sha256)
    }
}

/// What the player sees while waiting.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Checking,
    /// Bytes received, out of a total.
    Downloading(String, u64, u64),
    Installing(String),
}

#[derive(Debug)]
pub struct Ready {
    pub game: PathBuf,
    pub version: String,
    /// Why the game is not the last version, if it may not be.
    pub warning: Option<String>,
}

pub struct Launcher {
    folder: PathBuf,
    last: String,
}

impl Launcher {
    pub fn new(folder: PathBuf, last: &str) -> Launcher {
        Launcher { folder, last: last.to_string() }
    }

    /// Two launchers must not write in the folder at once. `None` when another one is at work.
    pub fn lock(&self) -> io::Result<Option<File>> {
        fs::create_dir_all(&self.folder)?;
        let file = File::create(self.folder.join("lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    /// Installs the last version if needed. Without a connection, an installed game still starts.
    pub fn prepare(&self, mut show: impl FnMut(Step)) -> Result<Ready, String> {
        show(Step::Checking);
        let [game, old] = ["game", "old"].map(|n| self.folder.join(n));
        // Stopped in the middle of a replacement.
        if !game.exists() && old.exists() {
            let _ = fs::rename(&old, &game);
        }
        let failure = self.update(&mut show).err();
        match (installed(&game), failure) {
            (Some(version), warning) => Ok(Ready { game: game.join(GAME), version: version.name, warning }),
            (None, Some(failure)) => Err(failure),
            (None, None) => Err("Le jeu a disparu après son installation. L'antivirus l'a peut-être bloqué.".into()),
        }
    }

    fn update(&self, show: &mut impl FnMut(Step)) -> Result<(), String> {
        let [game, next, old] = ["game", "next", "old"].map(|n| self.folder.join(n));
        let last = self.last_version()?;
        if installed(&game).as_ref() == Some(&last) {
            return Ok(());
        }
        // It may be there already, if the game was running last time.
        if installed(&next).as_ref() != Some(&last) {
            let archive = self.folder.join("download.zip");
            let result = self.download(&last, &archive, show).and_then(|()| {
                show(Step::Installing(last.name.clone()));
                unpack(&archive, &next, &last).map_err(|e| format!("Installation impossible : {e}"))
            });
            let _ = fs::remove_file(&archive);
            result?;
        }
        show(Step::Installing(last.name.clone()));
        replace(&game, &next, &old)
            .map_err(|_| "Mise à jour prête, mais le jeu est encore ouvert. Elle s'installera au prochain lancement.".into())
    }

    fn last_version(&self) -> Result<Version, String> {
        let offline = |e| match e {
            ureq::Error::StatusCode(code) => format!("GitHub ne donne pas la dernière version (erreur {code})."),
            // The cause tells a missing connection from a refused certificate.
            e => format!("Impossible de joindre GitHub. Vérifie ta connexion internet. ({e})"),
        };
        let mut answer = agent(Duration::from_secs(10)).get(&self.last).call().map_err(offline)?;
        let text = answer.body_mut().with_config().limit(10_000).read_to_string().map_err(offline)?;
        Version::parse(&text).ok_or_else(|| "La dernière version publiée est illisible.".into())
    }

    fn download(&self, version: &Version, archive: &Path, show: &mut impl FnMut(Step)) -> Result<(), String> {
        let cut = "Le téléchargement a été interrompu.";
        let answer = agent(Duration::from_secs(3600)).get(&version.url).call().map_err(|_| cut)?;
        // One byte more than announced is enough to know that it is wrong.
        let mut body = answer.into_body().into_reader().take(version.size + 1);
        let disk = |e: io::Error| format!("Écriture impossible sur le disque : {e}");
        let mut file = File::create(archive).map_err(disk)?;
        let mut sum = Sha256::new();
        let mut received = 0;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            show(Step::Downloading(version.name.clone(), received, version.size));
            let n = body.read(&mut buffer).map_err(|_| cut)?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n]).map_err(disk)?;
            sum.update(&buffer[..n]);
            received += n as u64;
        }
        if received < version.size {
            return Err(cut.into());
        }
        if format!("{:x}", sum.finalize()) != version.sha256 {
            return Err("Le fichier téléchargé est abîmé.".into());
        }
        Ok(())
    }
}

fn agent(limit: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(limit))
        .user_agent("space-battle-launcher")
        .build()
        .into()
}

fn installed(folder: &Path) -> Option<Version> {
    if !folder.join(GAME).is_file() {
        return None;
    }
    Version::parse(&fs::read_to_string(folder.join(MARK)).ok()?)
}

fn unpack(archive: &Path, folder: &Path, version: &Version) -> io::Result<()> {
    remove(folder)?;
    // `extract` refuses files that would land outside the folder.
    zip::ZipArchive::new(File::open(archive)?)?.extract(folder)?;
    fs::write(folder.join(MARK), version.text())
}

fn replace(game: &Path, next: &Path, old: &Path) -> io::Result<()> {
    remove(old)?;
    if game.exists() {
        rename(game, old)?;
    }
    if let Err(e) = rename(next, game) {
        let _ = fs::rename(old, game);
        return Err(e);
    }
    let _ = remove(old);
    Ok(())
}

/// Antiviruses hold new files for a moment, and Windows then refuses to move them.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..15 {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    fs::rename(from, to)
}

fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
