//! Makes « Velours Micro » and « Velours Audio » on a PC that does not have them yet.
//!
//! A sound driver has to be signed by Microsoft, so Velours fetches the ones of VB-Audio from
//! their own site, installs them without a question and gives them its names. Their rules allow
//! it as long as the user can see where they come from: see the settings page.
use crate::ears;
use crate::engine::{Devices, Res, Shared, list};
use crate::update::curl;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use wasapi::{DeviceEnumerator, Direction};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{HSTRING, PCWSTR};

#[derive(Clone, Default, PartialEq, Debug)]
pub enum State {
    #[default]
    Nothing,
    Busy(String),
    /// Installed, but Windows will only show them after a restart.
    Restart,
    Failed(String),
}

struct Pack {
    name: &'static str,
    zip: &'static str,
    setup: &'static str,
}
/// VB-Audio keeps every version online, so these addresses stay valid.
const PACKS: [Pack; 2] = [
    Pack { name: ears::MIC_NAME, zip: "VBCABLE_Driver_Pack46.zip", setup: "VBCABLE_Setup_x64.exe" },
    Pack { name: ears::HEADSET_NAME, zip: "VoicemeeterSetup_v1134.zip", setup: "voicemeetersetup.exe" },
];

/// The microphone, then the sound of the PC.
pub fn missing(devices: &Devices) -> [bool; 2] {
    // Before the first look at the devices, nothing is known.
    let known = !devices.outputs.is_empty();
    let cable = ears::cable(&devices.outputs);
    [known && cable.is_none(), known && ears::landing(&devices.outputs, &cable).is_none()]
}

fn look() -> Res<Devices> {
    let all = DeviceEnumerator::new()?;
    Ok(Devices { inputs: list(&all, Direction::Capture)?, outputs: list(&all, Direction::Render)?, stray_default: None })
}

pub fn start(shared: Arc<Shared>) {
    let mut state = shared.making.lock().unwrap();
    if matches!(*state, State::Busy(_)) {
        return;
    }
    *state = State::Busy("Je prépare tes appareils Velours…".into());
    drop(state);
    std::thread::spawn(move || {
        let _ = wasapi::initialize_mta().ok();
        let done = make(&shared).unwrap_or_else(|e| State::Failed(e.to_string()));
        *shared.making.lock().unwrap() = done;
        shared.rescan.store(true, Relaxed);
    });
}

fn make(shared: &Shared) -> Res<State> {
    let wanted = missing(&look()?);
    // Windows likes to move the sound to a device it has just discovered.
    let all = DeviceEnumerator::new()?;
    let before = ears::BOTH.map(|way| (way, ears::defaults(&all, way)));
    let mut result = Ok(());
    for (pack, _) in PACKS.iter().zip(wanted).filter(|(_, wanted)| *wanted) {
        let say = |text: String| *shared.making.lock().unwrap() = State::Busy(text);
        say(format!("Je télécharge « {} »…", pack.name));
        result = fetch(pack).and_then(|setup| {
            say(format!("Je crée « {} ». Accepte la fenêtre de Windows.", pack.name));
            // The options its manual gives: install, hidden.
            run(&setup, "-i -h", "runas").map(drop)
        });
        let _ = std::fs::remove_dir_all(folder(pack));
        if result.is_err() {
            break;
        }
    }
    let mut left = wanted;
    for _ in 0..15 {
        left = missing(&look()?);
        if left == [false; 2] || result.is_err() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    if left != wanted {
        std::thread::sleep(Duration::from_secs(2));
        before.iter().for_each(|(way, ids)| ears::put_back(&all, *way, ids));
    }
    result?;
    Ok(if left == [false; 2] { State::Nothing } else { State::Restart })
}

fn folder(pack: &Pack) -> PathBuf {
    std::env::temp_dir().join(format!("{}-installation", pack.name.replace(' ', "-")))
}

fn system(program: &str) -> Command {
    const NO_WINDOW: u32 = 0x0800_0000;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut c = Command::new(Path::new(&root).join("System32").join(program));
    c.creation_flags(NO_WINDOW);
    c
}

/// Downloads the installer and checks that it really comes from VB-Audio.
fn fetch(pack: &Pack) -> Res<PathBuf> {
    let dir = folder(pack);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let (zip, setup) = (dir.join("paquet.zip"), dir.join(pack.setup));
    let url = format!("https://download.vb-audio.com/Download_CABLE/{}", pack.zip);
    let ok = curl(&url, "600").arg("-o").arg(&zip).status().is_ok_and(|s| s.success())
        && system("tar.exe").arg("-xf").arg(&zip).arg("-C").arg(&dir).status().is_ok_and(|s| s.success());
    if !ok {
        return Err(format!("Je n'ai pas pu télécharger « {} ». Vérifie ta connexion et réessaie.", pack.name).into());
    }
    if !trusted(&setup) {
        return Err(format!("L'installateur de « {} » n'est pas signé par VB-Audio : je ne l'ai pas lancé.", pack.name).into());
    }
    Ok(setup)
}

fn trusted(setup: &Path) -> bool {
    const CHECK: &str = "$s = Get-AuthenticodeSignature -LiteralPath $env:VELOURS_SETUP; \
        if ($s.Status -eq 'Valid' -and $s.SignerCertificate.Subject -match '^CN=BUREL VINCENT ') { exit 0 }; exit 1";
    system("WindowsPowerShell\\v1.0\\powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", CHECK])
        .env("VELOURS_SETUP", setup)
        // Set by newer PowerShells, whose modules this one cannot load.
        .env_remove("PSModulePath")
        .status()
        .is_ok_and(|s| s.success())
}

/// Runs a program to its end. With the verb `runas`, Windows asks the user first.
fn run(program: &Path, options: &str, verb: &str) -> Res<u32> {
    let (program, options, verb) = (HSTRING::from(program), HSTRING::from(options), HSTRING::from(verb));
    // On its own thread: Windows wants this one to be set up differently for COM.
    let ended = std::thread::spawn(move || unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: PCWSTR(options.as_ptr()),
            ..Default::default()
        };
        ShellExecuteExW(&mut info)?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0;
        let read = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        read.map(|()| code)
    })
    .join()
    .map_err(|_| "L'installation s'est arrêtée. Réessaie.")?;
    ended.map_err(|e| {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            "Windows a besoin de ton accord pour créer tes appareils. Réessaie et choisis « Oui ».".into()
        } else {
            e.into()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_is_missing() {
        let with = |names: &[&str]| {
            missing(&Devices { outputs: names.iter().map(|n| (n.to_string(), n.to_string())).collect(), ..Default::default() })
        };
        assert_eq!(with(&[]), [false, false], "nothing is known yet");
        assert_eq!(with(&["Casque (USB)"]), [true, true]);
        assert_eq!(with(&["Casque (USB)", "CABLE In 16ch (VB-Audio Virtual Cable)", "CABLE Input (VB-Audio Virtual Cable)"]), [false, true]);
        assert_eq!(with(&["Casque (USB)", "Voicemeeter Input (VB-Audio Voicemeeter VAIO)"]), [true, false]);
        assert_eq!(with(&["Velours Micro (VB-Audio Virtual Cable)", "Velours Audio (VB-Audio Voicemeeter VAIO)"]), [false, false]);
    }

    #[test]
    fn waits_for_the_program_and_reads_its_answer() {
        let cmd = Path::new("C:\\Windows\\System32\\cmd.exe");
        assert_eq!(run(cmd, "/c exit 7", "open").unwrap(), 7);
        assert!(run(Path::new("C:\\nulle-part.exe"), "", "open").is_err());
    }

    /// Everything but the installation itself.
    #[test]
    #[ignore = "downloads 24 MB from vb-audio.com"]
    fn live_installers_are_found_and_signed() {
        for pack in &PACKS {
            let setup = fetch(pack).unwrap();
            println!("CREATE {} is ready, {} bytes", pack.name, std::fs::metadata(&setup).unwrap().len());
            // One changed byte must be noticed.
            let mut bytes = std::fs::read(&setup).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            std::fs::write(&setup, bytes).unwrap();
            assert!(!trusted(&setup));
            std::fs::remove_dir_all(folder(pack)).unwrap();
        }
        assert!(!trusted(Path::new("C:\\Windows\\System32\\cmd.exe")), "signed, but by someone else");
    }
}
