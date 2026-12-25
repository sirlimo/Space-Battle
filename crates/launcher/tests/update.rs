//! The launcher against a small local server that stands in for GitHub.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use launcher::{Launcher, Step};
use sha2::{Digest, Sha256};

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

struct Site {
    address: String,
    files: Files,
}

impl Site {
    fn open() -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let files = Files::default();
        let served = files.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map(|l| l.unwrap());
                let request = lines.next().unwrap();
                while lines.next().is_some_and(|l| !l.is_empty()) {}
                let body = served.lock().unwrap().get(request.split(' ').nth(1).unwrap()).cloned();
                let status = if body.is_some() { "200 OK" } else { "404 Not Found" };
                let body = body.unwrap_or_default();
                write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                let _ = stream.write_all(&body);
            }
        });
        Site { address, files }
    }

    fn last(&self) -> String {
        format!("{}/version.txt", self.address)
    }

    fn publish(&self, version: &str, game: &str) {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("SpaceBattle/space-battle.exe", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(game.as_bytes()).unwrap();
        let zip = zip.finish().unwrap().into_inner();
        let about = format!("version={version}\nurl={}/{version}.zip\nsize={}\nsha256={:x}\n", self.address, zip.len(), Sha256::digest(&zip));
        let mut files = self.files.lock().unwrap();
        files.insert("/version.txt".into(), about.into());
        files.insert(format!("/{version}.zip"), zip);
    }
}

fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// The content of the game that would start, whether it was downloaded, and the warning.
fn open(launcher: &Launcher) -> Result<(String, bool, Option<String>), String> {
    let mut downloaded = false;
    let ready = launcher.prepare(|s| downloaded |= matches!(s, Step::Downloading(..)))?;
    Ok((fs::read_to_string(ready.game).unwrap(), downloaded, ready.warning))
}

#[test]
fn installs_then_updates_only_when_needed() {
    let (site, folder) = (Site::open(), folder("updates"));
    let launcher = Launcher::new(folder.clone(), &site.last());
    site.publish("0.1", "one");
    assert_eq!(open(&launcher), Ok(("one".into(), true, None)));
    assert_eq!(open(&launcher), Ok(("one".into(), false, None)));
    site.publish("0.2", "two");
    assert_eq!(open(&launcher), Ok(("two".into(), true, None)));
    // Published again under the same name.
    site.publish("0.2", "two, repaired");
    assert_eq!(open(&launcher), Ok(("two, repaired".into(), true, None)));
    for left in ["old", "next", "download.zip"] {
        assert!(!folder.join(left).exists(), "{left} is still there");
    }
}

#[test]
fn starts_the_installed_game_when_the_update_fails() {
    let (site, folder) = (Site::open(), folder("failures"));
    let launcher = Launcher::new(folder.clone(), &site.last());
    assert!(open(&launcher).is_err());
    site.publish("0.1", "one");
    open(&launcher).unwrap();

    // Damaged, then cut short, then no answer at all.
    site.publish("0.2", "two");
    let good = site.files.lock().unwrap()["/0.2.zip"].clone();
    let mut damaged = good.clone();
    damaged[40] ^= 1;
    for bad in [damaged, good[..50].to_vec()] {
        site.files.lock().unwrap().insert("/0.2.zip".into(), bad);
        let (game, _, warning) = open(&launcher).unwrap();
        assert_eq!(game, "one");
        assert!(warning.is_some());
    }
    let offline = Launcher::new(folder, "http://127.0.0.1:1");
    let (game, _, warning) = open(&offline).unwrap();
    assert_eq!(game, "one");
    assert!(warning.is_some());
}

#[test]
fn repairs_what_was_interrupted_or_deleted() {
    let (site, folder) = (Site::open(), folder("repairs"));
    let launcher = Launcher::new(folder.clone(), &site.last());
    site.publish("0.1", "one");
    open(&launcher).unwrap();
    fs::remove_file(folder.join("game/SpaceBattle/space-battle.exe")).unwrap();
    assert_eq!(open(&launcher), Ok(("one".into(), true, None)));
    fs::rename(folder.join("game"), folder.join("old")).unwrap();
    assert_eq!(open(&launcher), Ok(("one".into(), false, None)));
}

#[test]
fn only_one_launcher_at_a_time() {
    let launcher = Launcher::new(folder("lock"), "");
    let lock = launcher.lock().unwrap();
    assert!(lock.is_some());
    assert!(launcher.lock().unwrap().is_none());
    drop(lock);
    assert!(launcher.lock().unwrap().is_some());
}
