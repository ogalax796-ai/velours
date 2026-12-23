//! One-click update: compares `version.txt` in the public folder with this build, then swaps the .exe.
use crate::actor;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Default, PartialEq, Debug)]
pub enum State {
    #[default]
    Nothing,
    Checking,
    UpToDate,
    Available(String),
    Downloading,
    /// The new version is running: this one must close.
    Done,
    Failed(String),
}
pub type Shared = Arc<Mutex<State>>;

/// Where new versions are published: `owner/name` of a public GitHub repository, in
/// `assets/depot.txt`. Empty: no updates. `VELOURS_SOURCE` at build time is for trying it locally.
fn source() -> Option<String> {
    if let Some(url) = option_env!("VELOURS_SOURCE") {
        return Some(url.into());
    }
    let repo = include_str!("../assets/depot.txt").trim();
    (!repo.is_empty()).then(|| format!("https://raw.githubusercontent.com/{repo}/main"))
}

/// Windows ships curl; it handles certificates, proxies and redirects.
pub fn curl(url: &str, seconds: &str) -> Command {
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut c = Command::new("curl.exe");
    c.args(["-fsSL", "--max-time", seconds, url]).creation_flags(NO_WINDOW);
    c
}

/// `version.txt` holds the version and the size of the .exe in bytes: `0.3.0 7738368`.
fn parse(text: &str) -> Option<(String, u64)> {
    let (version, size) = text.trim().split_once(' ')?;
    numbers(version)?;
    Some((version.into(), size.trim().parse().ok()?))
}
fn numbers(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|n| n.parse().ok()).collect()
}
fn newer(there: &str, here: &str) -> bool {
    numbers(there) > numbers(here)
}

fn latest() -> Result<(String, u64), String> {
    let source = source().ok_or("Les mises à jour ne sont pas encore en ligne.")?;
    let out = curl(&format!("{source}/version.txt"), "15").output().map_err(|e| e.to_string())?;
    let found = String::from_utf8(out.stdout).ok().and_then(|text| parse(&text));
    found.ok_or("Mise à jour injoignable. Vérifie ta connexion et réessaie.".into())
}

/// `asked`: the user clicked, so a failure is worth telling. At start-up it stays silent.
pub fn check(state: Shared, asked: bool) {
    *state.lock().unwrap() = State::Checking;
    std::thread::spawn(move || {
        let found = match latest() {
            Ok((version, _)) if newer(&version, VERSION) => State::Available(version),
            Ok(_) => State::UpToDate,
            Err(why) if asked => State::Failed(why),
            Err(_) => State::Nothing,
        };
        *state.lock().unwrap() = found;
    });
}

pub fn install(state: Shared) {
    *state.lock().unwrap() = State::Downloading;
    std::thread::spawn(move || {
        let result = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| fetch(&exe).and_then(|()| {
            let after = ["--apres".to_string(), std::process::id().to_string()];
            Command::new(&exe).args(after).spawn().map(drop).map_err(|e| e.to_string())
        }));
        *state.lock().unwrap() = result.map_or_else(State::Failed, |()| State::Done);
    });
}

fn fetch(exe: &Path) -> Result<(), String> {
    let (new, old) = (exe.with_extension("nouveau"), exe.with_extension("ancien"));
    let (_, size) = latest()?;
    let url = format!("{}/Velours.exe", source().unwrap_or_default());
    let ok = curl(&url, "600").arg("-o").arg(&new).status().is_ok_and(|s| s.success());
    // Never swap in a page of errors or half a file.
    let whole = std::fs::read(&new).is_ok_and(|b| b.len() as u64 == size && b.starts_with(b"MZ"));
    if !ok || !whole {
        let _ = std::fs::remove_file(&new);
        return Err("Le téléchargement a échoué. Ta version actuelle est intacte : réessaie.".into());
    }
    // Windows lets a running .exe be renamed, not overwritten.
    let _ = std::fs::remove_file(&old);
    let blocked = |_| "Velours ne peut pas écrire dans son dossier. Déplace-le, par exemple sur le Bureau.".to_string();
    std::fs::rename(exe, &old).map_err(blocked)?;
    std::fs::rename(&new, exe).map_err(|e| {
        let _ = std::fs::rename(&old, exe);
        blocked(e)
    })
}

/// Where the real voices are: kept on this PC, being fetched, or out of reach.
pub static VOICES: Mutex<State> = Mutex::new(State::Nothing);

/// Brings the real voices, once: from `dir` if they are already there, or from the public folder.
pub fn voices(dir: PathBuf) {
    *VOICES.lock().unwrap() = State::Downloading;
    std::thread::spawn(move || {
        let file = dir.join("vraies-voix.bin");
        let kept = std::fs::read(&file).is_ok_and(actor::learn);
        let brought = kept || fetch_voices().is_some_and(|all| {
            // Without room on the disk they still speak, until Velours is closed.
            let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, &all));
            actor::learn(all)
        });
        *VOICES.lock().unwrap() = if brought {
            State::Done
        } else {
            State::Failed("Les vraies voix n'ont pas pu être téléchargées. En attendant, c'est ta voix qui est transformée.".into())
        };
    });
}
fn fetch_voices() -> Option<Vec<u8>> {
    let source = source()?;
    let mut all = vec![];
    for i in [1, 2] {
        let part = curl(&format!("{source}/assets/vraies-voix.{i}.bin"), "300").output().ok()?;
        all.extend(part.status.success().then_some(part.stdout)?);
    }
    Some(all)
}

pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("ancien"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0.0", "0.9.9"));
        assert!(!newer("0.3.0", "0.3.0") && !newer("0.2.9", "0.3.0"));
    }
    /// Run from a copy of the test program, which it replaces: see the size and restart for real.
    #[test]
    #[ignore = "needs a build with VELOURS_SOURCE and a local server"]
    fn live_update() {
        let state = Shared::default();
        let wait = |busy: State| {
            while *state.lock().unwrap() == busy {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            println!("UPDATE {:?}", state.lock().unwrap());
        };
        check(state.clone(), true);
        wait(State::Checking);
        if matches!(*state.lock().unwrap(), State::Available(_)) {
            install(state.clone());
            wait(State::Downloading);
        }
    }
    /// Without a server, with one, then from this PC.
    #[test]
    #[ignore = "needs a build with VELOURS_SOURCE, and a local server three seconds later"]
    fn live_voices() {
        let dir = std::env::temp_dir().join(format!("velours-voix-{}", std::process::id()));
        let bring = || {
            voices(dir.clone());
            let start = std::time::Instant::now();
            while *VOICES.lock().unwrap() == State::Downloading {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            println!("VOICES {:?} in {:.1} s", VOICES.lock().unwrap(), start.elapsed().as_secs_f32());
        };
        bring();
        assert!(matches!(*VOICES.lock().unwrap(), State::Failed(_)) && !actor::ready() && !dir.exists());
        std::thread::sleep(std::time::Duration::from_secs(4));
        bring();
        assert!(*VOICES.lock().unwrap() == State::Done && actor::ready());
        assert!(actor::learn(std::fs::read(dir.join("vraies-voix.bin")).unwrap()), "kept whole");
        bring();
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn ignores_anything_that_is_not_a_version_file() {
        assert_eq!(parse("0.4.0 123\r\n"), Some(("0.4.0".into(), 123)));
        for junk in ["", "404: Not Found", "<html> 12", "0.4.0", "0.4.0 beaucoup"] {
            assert_eq!(parse(junk), None, "{junk}");
        }
    }
}
