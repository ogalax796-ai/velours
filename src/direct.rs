//! The effects inside the real microphone and the real headset: every program gets the result.
//!
//! Windows lets a module sit in a sound device (see `module/`). Installing it asks for an
//! administrator once; the app does the rest through the shared memory of `bridge.rs`.
use crate::bridge::{self, CLSID, HEADSET, MIC, Shared, guid_of};
use crate::dsp::{Drift, Frame};
use crate::engine::{self, Clock, Res, Source, list};
use std::fmt::Write as _;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use wasapi::{DeviceEnumerator, Direction};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{HSTRING, PCWSTR};

/// What is being installed, if anything.
#[derive(Clone, Default, PartialEq, Debug)]
pub enum State {
    #[default]
    Nothing,
    Busy(String),
    Failed(String),
}

const MODULE: &[u8] = include_bytes!("../assets/module.dll");

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or("C:\\Program Files".into())).join("Velours")
}
fn dll() -> PathBuf {
    home().join("velours-module.dll")
}

// --- The registry ---------------------------------------------------------------------------

const DEVICES: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\MMDevices\\Audio";
/// What was there before, one key per device.
const BEFORE: &str = "SOFTWARE\\Velours\\Micros";
const PROCESSING_OBJECTS: &str = "SOFTWARE\\Classes\\AudioEngine\\AudioProcessingObjects";
const CLASSES: &str = "SOFTWARE\\Classes\\CLSID";
const EFFECTS: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}";
const MODES: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b}";
/// Where a module can sit: on the whole device, on a kind of use, or on each program. In a headset
/// the last one would hear each program apart.
const SLOTS: [&[u32]; 2] = [&[7, 6, 5], &[7, 6]];
/// Ordinary use, then calls. Calls go to a headset as ordinary sound, as they did before.
const USES: [&str; 2] = ["{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}\0{98951333-B9CD-48B1-A0A3-FF40682D73F7}\0", "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}\0"];

fn read(key: &str, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let (mut kind, mut size) = (REG_VALUE_TYPE(0), 0);
    unsafe {
        let ask = |kind: &mut REG_VALUE_TYPE, data: Option<*mut _>, size: &mut u32| {
            RegGetValueW(HKEY_LOCAL_MACHINE, &key, &name, RRF_RT_ANY | RRF_NOEXPAND, Some(kind), data, Some(size)) == ERROR_SUCCESS
        };
        if !ask(&mut kind, None, &mut size) {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        ask(&mut kind, Some(data.as_mut_ptr().cast()), &mut size).then(|| {
            data.truncate(size as usize);
            (kind, data)
        })
    }
}
fn write(key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Res<()> {
    let result = unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(name), kind.0, Some(data.as_ptr().cast()), data.len() as u32) };
    result.ok().map_err(|e| format!("{key}\\{name} : {e}").into())
}
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}
fn write_text(key: &str, name: &str, text: &str) -> Res<()> {
    write(key, name, REG_SZ, &wide(text))
}
fn write_number(key: &str, name: &str, n: u32) -> Res<()> {
    write(key, name, REG_DWORD, &n.to_le_bytes())
}
fn erase(key: &str, name: &str) {
    let _ = unsafe { RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(name)) };
}
fn erase_all(key: &str) {
    let _ = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(key)) };
}
fn children(key: &str) -> Vec<String> {
    let mut found = vec![];
    unsafe {
        let mut open = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), None, KEY_READ, &mut open) != ERROR_SUCCESS {
            return found;
        }
        let mut name = [0u16; 256];
        while RegEnumKeyW(open, found.len() as u32, Some(&mut name)) == ERROR_SUCCESS {
            found.push(PCWSTR(name.as_ptr()).to_string().unwrap_or_default());
        }
        let _ = RegCloseKey(open);
    }
    found
}

/// Which kind of device this is, and the place of its effects.
fn place(guid: &str) -> (usize, String) {
    let headset = format!("{DEVICES}\\Render\\{guid}");
    if children(&headset).is_empty() { (MIC, format!("{DEVICES}\\Capture\\{guid}\\FxProperties")) } else { (HEADSET, format!("{headset}\\FxProperties")) }
}
fn clsid() -> String {
    format!("{{{CLSID:?}}}")
}
/// `{4eb1…}` out of `{0.0.1.00000000}.{4eb1…}`, and nothing else: it ends up in a command line.
fn short(id: &str) -> Option<&str> {
    guid_of(id)?;
    let guid = id.rsplit('.').next()?;
    (guid.len() == 38 && guid.starts_with('{') && guid.ends_with('}')).then_some(guid)
}

/// Whether the module sits in this device.
pub fn ready(id: &str) -> bool {
    let ours = wide(&clsid());
    let there = |guid| {
        let (side, key) = place(guid);
        SLOTS[side].iter().any(|slot| read(&key, &format!("{EFFECTS},{slot}")).is_some_and(|(_, v)| v.eq_ignore_ascii_case(&ours)))
    };
    dll().exists() && short(id).is_some_and(there)
}

// --- Installing, as an administrator --------------------------------------------------------

pub fn system(program: &str) -> Command {
    const NO_WINDOW: u32 = 0x0800_0000;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut c = Command::new(Path::new(&root).join("System32").join(program));
    c.creation_flags(NO_WINDOW);
    c
}

/// Runs a program to its end. With the verb `runas`, Windows asks the user first.
pub fn run(program: &Path, options: &str, verb: &str) -> Res<u32> {
    let (program, options, verb) = (HSTRING::from(program), HSTRING::from(options), HSTRING::from(verb));
    // On its own thread: Windows wants this one to be set up differently for COM.
    let ended = std::thread::spawn(move || unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // The window has its own place for errors.
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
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
            "Windows a besoin de ton accord pour l'installation. Réessaie et choisis « Oui ».".into()
        } else {
            e.into()
        }
    })
}

/// Puts the effects in this device, or takes them out, without blocking.
pub fn start(shared: Arc<engine::Shared>, id: String, put: bool) {
    let mut state = shared.making.lock().unwrap();
    if matches!(*state, State::Busy(_)) {
        return;
    }
    *state = State::Busy("Accepte la fenêtre de Windows. Le son se coupe ensuite quelques secondes.".into());
    drop(state);
    std::thread::spawn(move || {
        // The app lets go of the shared memory, so that the installer may replace it.
        shared.no_link.store(true, Relaxed);
        shared.rescan.store(true, Relaxed);
        std::thread::sleep(Duration::from_millis(500));
        let result = change(&id, put);
        if result.is_ok() {
            let mut s = shared.settings.lock().unwrap();
            if s.headset.as_ref() == Some(&id) {
                s.ear.on = put;
            } else if put {
                // It listens to the real microphone: it would hear its own answer.
                s.nvidia = false;
            }
        }
        *shared.making.lock().unwrap() = result.map_or_else(|e| State::Failed(e.to_string()), |()| State::Nothing);
        shared.no_link.store(false, Relaxed);
        shared.rescan.store(true, Relaxed);
    });
}

/// Asks Windows for an administrator, then installs or removes.
fn change(id: &str, put: bool) -> Res<()> {
    let guid = short(id).ok_or("Cet appareil n'a pas de nom que je comprends.")?;
    match run(&std::env::current_exe()?, &format!("--{}module {guid}", if put { "" } else { "sans-" }), "runas")? {
        0 => Ok(()),
        2 if place(guid).0 == HEADSET => Err("Ce casque n'accepte pas le module. S'il est réglé en 5.1 ou 7.1, mets-le en stéréo. J'ai tout remis comme avant.".into()),
        2 => Err("Windows n'a pas voulu charger le module dans ce micro. J'ai tout remis comme avant.".into()),
        _ => Err("L'installation a échoué. J'ai tout remis comme avant.".into()),
    }
}

/// The other side of `change`. Without a device, takes everything away. Returns the exit code.
pub fn installer(id: Option<&str>, put: bool) -> i32 {
    let _ = wasapi::initialize_mta().ok();
    let mut journal = String::new();
    let guid = id.and_then(short);
    if !put || guid.is_none() {
        if id.is_some() && guid.is_none() {
            return 1;
        }
        take_out(guid);
        return 0;
    }
    let guid = guid.unwrap_or_default();
    let result = install(guid, &mut journal);
    let _ = writeln!(journal, "{:?}", result.as_ref().map_err(|e| e.to_string()));
    let code = match result {
        Ok(true) => 0,
        Ok(false) => 2,
        Err(_) => 1,
    };
    if code != 0 {
        take_out(Some(guid));
        let _ = std::fs::create_dir_all(home());
    }
    let _ = std::fs::write(home().join("journal.txt"), journal);
    code
}

/// Keeps the first place that really carries the sound. Where Windows refuses a module that
/// Microsoft did not sign, it stays refused: its protection is not ours to switch off.
fn install(guid: &str, journal: &mut String) -> Res<bool> {
    let (side, key) = place(guid);
    let before = format!("{BEFORE}\\{guid}");
    std::fs::create_dir_all(home())?;
    place_module()?;
    register()?;
    for slot in SLOTS[side] {
        put_back(guid);
        for (name, kind, data) in [
            (format!("{EFFECTS},{slot}"), REG_SZ, wide(&clsid())),
            (format!("{MODES},{slot}"), REG_MULTI_SZ, wide(USES[side])),
        ] {
            // An empty note means that there was nothing, or only us.
            let (old_kind, old) = read(&key, &name).filter(|(_, old)| *old != wide(&clsid())).unwrap_or((REG_NONE, vec![]));
            write(&before, &name, old_kind, &old)?;
            write(&key, &name, kind, &data)?;
        }
        restart_sound();
        let works = carries_the_sound(side, guid);
        let steps = Shared::open(&home().join(bridge::FILE)).map(|b| b[side].steps.each_ref().map(|n| n.swap(0, Relaxed)));
        let _ = writeln!(journal, "side {side}, slot {slot}: {works:?}, steps {steps:x?}");
        if works.unwrap_or(false) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn place_module() -> Res<()> {
    let (dll, file) = (dll(), home().join(bridge::FILE));
    // Windows lets a file in use be renamed, not overwritten.
    let replace = |path: &std::path::Path, data: &[u8]| {
        let old = path.with_extension(format!("{}.ancien", std::process::id()));
        if std::fs::rename(path, &old).is_ok() {
            let _ = unsafe { MoveFileExW(&HSTRING::from(old.as_path()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
        }
        std::fs::write(path, data)
    };
    if std::fs::read(&dll).map_or(true, |now| now != MODULE) {
        replace(&dll, MODULE)?;
    }
    if std::fs::metadata(&file).map_or(true, |m| m.len() as usize != bridge::SIZE) {
        replace(&file, &vec![0; bridge::SIZE])?;
    }
    // The person at the PC, and the account that the sound engine runs under.
    let ok = system("icacls.exe").arg(&file).args(["/grant", "*S-1-5-4:(M)", "*S-1-5-19:(M)"]).status()?.success();
    if !ok {
        return Err("icacls".into());
    }
    Shared::open(&file).ok_or("the shared memory does not open")?[0].version.store(bridge::VERSION, Relaxed);
    Ok(())
}

fn register() -> Res<()> {
    let class = format!("{CLASSES}\\{}", clsid());
    write_text(&class, "", "Velours")?;
    write_text(&format!("{class}\\InprocServer32"), "", &dll().to_string_lossy())?;
    write_text(&format!("{class}\\InprocServer32"), "ThreadingModel", "Both")?;
    let object = format!("{PROCESSING_OBJECTS}\\{}", clsid());
    write_text(&object, "FriendlyName", "Velours")?;
    write_text(&object, "Copyright", "Velours, licence MIT")?;
    write_text(&object, "APOInterface0", "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}")?;
    for (name, n) in [
        ("MajorVersion", 1), ("MinorVersion", 0), ("Flags", 15), ("MinInputConnections", 1), ("MaxInputConnections", 1),
        ("MinOutputConnections", 1), ("MaxOutputConnections", 1), ("MaxInstances", u32::MAX), ("NumAPOInterfaces", 1),
    ] {
        write_number(&object, name, n)?;
    }
    Ok(())
}

fn names() -> impl Iterator<Item = String> {
    SLOTS[MIC].iter().flat_map(|slot| [format!("{EFFECTS},{slot}"), format!("{MODES},{slot}")])
}

fn put_back(guid: &str) {
    let (key, before) = (place(guid).1, format!("{BEFORE}\\{guid}"));
    for name in names() {
        match read(&before, &name) {
            Some((REG_NONE, _)) => erase(&key, &name),
            Some((kind, data)) => drop(write(&key, &name, kind, &data)),
            None => continue,
        }
        erase(&before, &name);
    }
}

/// Out of this device, or out of all of them. With the last one, everything goes.
fn take_out(guid: Option<&str>) {
    let all = children(BEFORE);
    for each in all.iter().filter(|each| guid.is_none_or(|g| g.eq_ignore_ascii_case(each))) {
        put_back(each);
        erase_all(&format!("{BEFORE}\\{each}"));
    }
    if !children(BEFORE).is_empty() {
        restart_sound();
        return;
    }
    erase_all("SOFTWARE\\Velours");
    erase_all(&format!("{CLASSES}\\{}", clsid()));
    erase_all(&format!("{PROCESSING_OBJECTS}\\{}", clsid()));
    restart_sound();
    // Only what `install` puts there.
    for file in std::fs::read_dir(home()).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with("velours-module") || name.starts_with("pont.") || name == "journal.txt" {
            let _ = std::fs::remove_file(file.path());
        }
    }
    let _ = std::fs::remove_dir(home());
}

/// Programs that were playing go on by themselves after a second or two.
fn restart_sound() {
    const AGAIN: &str = "$d = @('Audiosrv','AudioEndpointBuilder' | ForEach-Object { Get-Service $_ -DependentServices } | Where-Object Status -eq 'Running' | ForEach-Object Name); \
        Stop-Service AudioEndpointBuilder -Force; Start-Service AudioEndpointBuilder; Start-Service Audiosrv; $d | ForEach-Object { Start-Service $_ }";
    let _ = system("WindowsPowerShell\\v1.0\\powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", AGAIN]).env_remove("PSModulePath").status();
}

/// Uses the device for a moment, and looks at whether the module passes its sound on.
fn carries_the_sound(side: usize, guid: &str) -> Res<bool> {
    let both = Shared::open(&home().join(bridge::FILE)).ok_or("no shared memory")?;
    let link = &both[side];
    link.aim(guid_of(guid).ok_or("no guid")?);
    let before = link.heard.end();
    let mut last = Err("the device did not come back".into());
    // The service takes a moment to find its devices again.
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(400));
        let try_it = || -> Res<bool> {
            let all = DeviceEnumerator::new()?;
            let way = [Direction::Capture, Direction::Render][side];
            let id = list(&all, way)?.into_iter().map(|(id, _)| id).find(|id| id.ends_with(guid)).ok_or("the device is not there")?;
            let device = all.get_device(&id)?;
            if side == HEADSET {
                let mut clock = Clock::open(&device)?;
                (0..200).filter(|_| link.heard.end() == before).try_for_each(|_| clock.beat(20).map(drop))?;
            } else {
                let source = Source::open(device.get_iaudioclient()?, 1)?;
                (0..200).filter(|_| link.heard.end() == before).for_each(|_| drop(source.ready.wait_for_event(20)));
            }
            Ok(link.heard.end() != before)
        };
        last = try_it();
        if last.is_ok() {
            break;
        }
    }
    last
}

// --- While the app runs ---------------------------------------------------------------------

/// The app's end of the shared memory, for one device.
pub struct Link {
    shared: Shared,
    side: usize,
    seen: u32,
    /// Turns without news from the module.
    silent: u32,
    live: bool,
    there: Drift,
    back: Drift,
}

impl Link {
    pub fn open(id: &str, side: usize) -> Option<Self> {
        if !ready(id) {
            return None;
        }
        Self::over(Shared::open(&home().join(bridge::FILE))?, side, guid_of(id)?)
    }
    fn over(shared: Shared, side: usize, guid: [u32; 4]) -> Option<Self> {
        if shared[0].version.load(Relaxed) != bridge::VERSION {
            return None;
        }
        shared[side].aim(guid);
        Some(Link { seen: shared[side].heard.end(), shared, side, silent: 0, live: false, there: Drift::default(), back: Drift::default() })
    }
    /// Frames of the device for one of ours.
    fn step(&self) -> f64 {
        self.shared[self.side].rate.load(Relaxed).clamp(8_000, 384_000) as f64 / 48_000.0
    }
    /// The sound before the effects. False when the module says nothing: what Windows gives the
    /// app is then the only sound there is, and it only carries no effects in that case.
    pub fn listen(&mut self, sound: &mut Vec<Frame>) -> bool {
        sound.clear();
        let step = self.step();
        let ring = &self.shared[self.side].heard;
        let end = ring.end();
        let fresh = end.wrapping_sub(self.seen);
        self.silent = if fresh == 0 { self.silent.saturating_add(1) } else { 0 };
        self.live = (self.live || fresh > 0) && self.silent < 10;
        // After a pause, the past does not matter any more: 100 ms at most, else start from 10.
        let from = if fresh as f64 > step * 4800.0 { end.wrapping_sub((step * 480.0) as u32) } else { self.seen };
        self.seen = end;
        for i in 0..end.wrapping_sub(from) {
            self.there.run(&[ring.at(from.wrapping_add(i))], step, |f| sound.push(f));
        }
        self.live
    }
    pub fn answer(&mut self, mix: &[Frame]) {
        if !self.live {
            return;
        }
        let mut out = Vec::with_capacity(mix.len() * 2);
        self.back.run(mix, 1.0 / self.step(), |f| out.push(f));
        let link = &self.shared[self.side];
        link.answer.write(out.into_iter());
        link.app_beat.fetch_add(1, Relaxed);
    }
    pub fn live(&self) -> bool {
        self.live
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_program_and_reads_its_answer() {
        let cmd = Path::new("C:\\Windows\\System32\\cmd.exe");
        assert_eq!(run(cmd, "/c exit 7", "open").unwrap(), 7);
        assert!(run(Path::new("C:\\nulle-part.exe"), "", "open").is_err());
    }

    #[test]
    fn only_a_real_device_reaches_the_command_line() {
        let mic = "{4eb13af7-598e-4a28-abec-e69f9f931ab3}";
        assert_eq!(short(&format!("{{0.0.1.00000000}}.{mic}")), Some(mic));
        assert_eq!(short(mic), Some(mic));
        for bad in ["", "x", "{4eb13af7}", "{4eb13af7-598e-4a28-abec-e69f9f931ab3} --autre", "4eb13af7598e4a28abece69f9f931ab3"] {
            assert_eq!(short(bad), None, "{bad}");
        }
        assert_eq!(clsid().len(), 38);
    }

    /// A pretend module at 48 then 44.1 kHz: the tone that goes in is the tone that comes back.
    #[test]
    fn the_voice_goes_there_and_back() {
        let file = std::env::temp_dir().join(format!("velours-{}.bin", std::process::id()));
        for (side, rate) in [(MIC, 48_000u32), (HEADSET, 48_000), (HEADSET, 44_100), (HEADSET, 192_000)] {
            std::fs::write(&file, vec![0; bridge::SIZE]).unwrap();
            let module = Shared::open(&file).unwrap();
            module[0].version.store(bridge::VERSION, Relaxed);
            let mut link = Link::over(Shared::open(&file).unwrap(), side, [1, 2, 3, 4]).unwrap();
            let module = &module[side];
            module.rate.store(rate, Relaxed);
            assert!(module.aims_at([1, 2, 3, 4]));
            let mut own = vec![];
            assert!(!link.listen(&mut own), "the module is silent: keep what Windows gives");
            link.answer(&[[0.0; 2]; 480]);
            assert_eq!(module.app_beat.load(Relaxed), 0, "and do not answer");

            let (n, w) = (rate / 100, 440.0 * std::f32::consts::TAU / rate as f32);
            let mut frames = 0;
            for block in 0..100 {
                module.heard.write((0..n).map(|i| [((block * n + i) as f32 * w).sin(), 0.0]));
                link.listen(&mut own);
                frames += own.len();
                link.answer(&own);
            }
            assert!(link.live() && (47_990..=48_010).contains(&frames), "{frames} frames in a second");
            let end = module.answer.end();
            assert!(end.abs_diff(rate) < 10, "{end} frames came back at {rate} Hz");
            assert!((0..4096).all(|i| module.answer.at(end - 4096 + i)[1] == 0.0), "each side keeps its own sound");
            let back: Vec<f32> = (0..4096).map(|i| module.answer.at(end - 4096 + i)[0]).collect();
            let (mut s, mut c) = (0.0, 0.0);
            back.iter().enumerate().for_each(|(i, x)| (s, c) = (s + x * (i as f32 * w).sin(), c + x * (i as f32 * w).cos()));
            let level = (s * s + c * c).sqrt() / 2048.0;
            assert!((level - 1.0).abs() < 0.02, "level {level} at {rate} Hz");
            (0..9).for_each(|_| assert!(link.listen(&mut own)));
            assert!(!link.listen(&mut own), "a module that stops is noticed");
        }
        let _ = std::fs::remove_file(file);
    }

    /// Another program listens to the real microphone. A very quiet tone takes the place of the
    /// voice for a second, then the voice comes back.
    #[test]
    #[ignore = "needs the module installed in the microphone named by VELOURS_MICRO"]
    fn live_other_programs_hear_the_answer() {
        let _ = wasapi::initialize_mta().ok();
        let id = std::env::var("VELOURS_MICRO").unwrap();
        let open = || {
            let all = DeviceEnumerator::new().unwrap();
            Source::open(all.get_device(&id).unwrap().get_iaudioclient().unwrap(), 1).unwrap()
        };
        let (mut ours, mut other, mut link) = (open(), open(), Link::open(&id, MIC).unwrap());
        let mut frames = vec![];
        let (mut voice, mut heard, mut sent, mut late) = (vec![], vec![], 0u32, 0);
        let mut slowest = Duration::ZERO;
        for turn in 0..300 {
            let start = std::time::Instant::now();
            late += ours.ready.wait_for_event(100).is_err() as u32;
            slowest = slowest.max(start.elapsed());
            voice.clear();
            ours.read(|x| voice.push(x)).unwrap();
            link.listen(&mut frames);
            if (100..200).contains(&turn) {
                let tone: Vec<Frame> = (0..frames.len()).map(|i| [((sent + i as u32) as f32 * 0.0575).sin() * 0.003; 2]).collect();
                sent += frames.len() as u32;
                link.answer(&tone);
            }
            other.read(|x| heard.push((turn, x))).unwrap();
        }
        assert!(link.live());
        let measure = |from: i32, to: i32| {
            let part: Vec<f32> = heard.iter().filter(|(t, _)| (from..to).contains(t)).map(|(_, x)| *x).collect();
            let (mut s, mut c, mut p) = (0.0f32, 0.0f32, 0.0f32);
            part.iter().enumerate().for_each(|(i, x)| (s, c, p) = (s + x * (i as f32 * 0.0575).sin(), c + x * (i as f32 * 0.0575).cos(), p + x * x));
            let n = part.len() as f32;
            ((s * s + c * c).sqrt() * 2.0 / n, (p / n).sqrt())
        };
        let (before, during, after) = (measure(20, 100), measure(110, 198), measure(230, 300));
        println!("DIRECT tone and level: before {before:?}, during {during:?}, after {after:?}; slowest wait {slowest:?}, late {late}");
        assert!((during.0 - 0.003).abs() < 0.0003 && (during.1 - 0.00212).abs() < 0.0003, "only the tone is heard");
        assert!(before.0 < 0.001 && after.0 < 0.001, "and it leaves with the app");
    }
}
