//! The effects inside the real microphone: every program that listens to it hears the result.
//!
//! Windows lets a module sit in a sound device (see `module/`). Installing it asks for an
//! administrator once; the app does the rest through the shared memory of `bridge.rs`.
use crate::bridge::{self, CLSID, Shared, guid_of};
use crate::create::{State, run, system};
use crate::dsp::{Drift, Frame};
use crate::engine::{self, Res, Source, list};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use wasapi::{DeviceEnumerator, Direction};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PCWSTR};

const MODULE: &[u8] = include_bytes!("../assets/module.dll");

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or("C:\\Program Files".into())).join("Velours")
}
fn dll() -> PathBuf {
    home().join("velours-module.dll")
}

// --- The registry ---------------------------------------------------------------------------

const DEVICES: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\MMDevices\\Audio\\Capture";
/// What was there before, one key per microphone.
const BEFORE: &str = "SOFTWARE\\Velours\\Micros";
const PROCESSING_OBJECTS: &str = "SOFTWARE\\Classes\\AudioEngine\\AudioProcessingObjects";
const CLASSES: &str = "SOFTWARE\\Classes\\CLSID";
const EFFECTS: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}";
const MODES: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b}";
/// Where a module can sit: on the whole device, on a kind of use, or on each program.
const SLOTS: [u32; 3] = [7, 6, 5];
/// Ordinary use, then calls.
const ORDINARY_AND_CALLS: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}\0{98951333-B9CD-48B1-A0A3-FF40682D73F7}\0";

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

fn effects_of(mic: &str) -> String {
    format!("{DEVICES}\\{mic}\\FxProperties")
}
fn clsid() -> String {
    format!("{{{CLSID:?}}}")
}
/// `{4eb1…}` out of `{0.0.1.00000000}.{4eb1…}`, and nothing else: it ends up in a command line.
fn mic_of(id: &str) -> Option<&str> {
    guid_of(id)?;
    let mic = id.rsplit('.').next()?;
    (mic.len() == 38 && mic.starts_with('{') && mic.ends_with('}')).then_some(mic)
}

/// Whether the module sits in this microphone.
pub fn ready(id: &str) -> bool {
    let ours = wide(&clsid());
    dll().exists()
        && mic_of(id).is_some_and(|mic| SLOTS.iter().any(|slot| read(&effects_of(mic), &format!("{EFFECTS},{slot}")).is_some_and(|(_, v)| v.eq_ignore_ascii_case(&ours))))
}

// --- Installing, as an administrator --------------------------------------------------------

/// Puts the effects in this microphone, or takes them out of every one, without blocking.
pub fn start(shared: Arc<engine::Shared>, id: Option<String>) {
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
        let result = change(id.as_deref());
        if result.is_ok() && id.is_some() {
            // It listens to the real microphone: it would hear its own answer.
            shared.settings.lock().unwrap().nvidia = false;
        }
        *shared.making.lock().unwrap() = result.map_or_else(|e| State::Failed(e.to_string()), |()| State::Nothing);
        shared.no_link.store(false, Relaxed);
        shared.rescan.store(true, Relaxed);
    });
}

/// Asks Windows for an administrator, then installs. `None` takes everything away.
fn change(id: Option<&str>) -> Res<()> {
    let options = match id {
        Some(id) => format!("--module {}", mic_of(id).ok_or("Ce micro n'a pas de nom que je comprends.")?),
        None => "--sans-module".into(),
    };
    match run(&std::env::current_exe()?, &options, "runas")? {
        0 => Ok(()),
        2 => Err("Windows n'a pas voulu charger le module dans ce micro. J'ai tout remis comme avant.".into()),
        _ => Err("L'installation dans le micro a échoué. J'ai tout remis comme avant.".into()),
    }
}

/// The other side of `change`. Returns the exit code.
pub fn installer(id: Option<&str>) -> i32 {
    let _ = wasapi::initialize_mta().ok();
    let mut journal = String::new();
    let result = match id.map(mic_of) {
        Some(None) => Err("not a microphone".into()),
        Some(Some(mic)) => install(mic, &mut journal),
        None => {
            remove(&mut journal);
            return 0;
        }
    };
    let _ = writeln!(journal, "{:?}", result.as_ref().map_err(|e| e.to_string()));
    let code = match result {
        Ok(true) => 0,
        Ok(false) => 2,
        Err(_) => 1,
    };
    if code != 0 {
        // Another microphone may be working well: leave that one alone.
        let mic = id.and_then(mic_of).unwrap_or_default();
        if children(BEFORE).iter().any(|other| other != mic) {
            put_back(mic);
            erase_all(&format!("{BEFORE}\\{mic}"));
            restart_sound();
        } else {
            remove(&mut journal);
        }
        let _ = std::fs::create_dir_all(home());
    }
    let _ = std::fs::write(home().join("journal.txt"), journal);
    code
}

/// Keeps the first place that really carries the voice. Where Windows refuses a module that
/// Microsoft did not sign, it stays refused: its protection is not ours to switch off.
fn install(mic: &str, journal: &mut String) -> Res<bool> {
    let (key, before) = (effects_of(mic), format!("{BEFORE}\\{mic}"));
    std::fs::create_dir_all(home())?;
    place_module()?;
    register()?;
    for slot in SLOTS {
        put_back(mic);
        for (name, kind, data) in [
            (format!("{EFFECTS},{slot}"), REG_SZ, wide(&clsid())),
            (format!("{MODES},{slot}"), REG_MULTI_SZ, wide(ORDINARY_AND_CALLS)),
        ] {
            // An empty note means that there was nothing.
            let (old_kind, old) = read(&key, &name).unwrap_or((REG_NONE, vec![]));
            write(&before, &name, old_kind, &old)?;
            write(&key, &name, kind, &data)?;
        }
        restart_sound();
        let works = carries_the_voice(mic);
        let _ = writeln!(journal, "slot {slot}: {works:?}");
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
    Shared::open(&file).ok_or("the shared memory does not open")?.version.store(bridge::VERSION, Relaxed);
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

fn put_back(mic: &str) {
    let (key, before) = (effects_of(mic), format!("{BEFORE}\\{mic}"));
    for name in SLOTS.iter().flat_map(|slot| [format!("{EFFECTS},{slot}"), format!("{MODES},{slot}")]) {
        match read(&before, &name) {
            Some((REG_NONE, _)) => erase(&key, &name),
            Some((kind, data)) => drop(write(&key, &name, kind, &data)),
            None => continue,
        }
        erase(&before, &name);
    }
}

fn remove(journal: &mut String) {
    for mic in children(BEFORE) {
        let _ = writeln!(journal, "taken out of {mic}");
        put_back(&mic);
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

/// Listens to the microphone for a moment, and looks at whether the module passes it on.
fn carries_the_voice(mic: &str) -> Res<bool> {
    let link = Shared::open(&home().join(bridge::FILE)).ok_or("no shared memory")?;
    link.aim(guid_of(mic).ok_or("no guid")?);
    let before = link.mic.end();
    let mut last = Err("the microphone did not come back".into());
    // The service takes a moment to find its devices again.
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(400));
        let listen = || -> Res<bool> {
            let all = DeviceEnumerator::new()?;
            let id = list(&all, Direction::Capture)?.into_iter().map(|(id, _)| id).find(|id| id.ends_with(mic)).ok_or("the microphone is not there")?;
            let source = Source::open(all.get_device(&id)?.get_iaudioclient()?, 1)?;
            (0..60).for_each(|_| drop(source.ready.wait_for_event(20)));
            Ok(link.mic.end() != before)
        };
        last = listen();
        if last.is_ok() {
            break;
        }
    }
    last
}

// --- While the app runs ---------------------------------------------------------------------

/// The app's end of the shared memory.
pub struct Link {
    shared: Shared,
    seen: u32,
    /// Blocks without news from the module.
    silent: u32,
    live: bool,
    there: Drift,
    back: Drift,
}

impl Link {
    pub fn open(id: &str) -> Option<Self> {
        if !ready(id) {
            return None;
        }
        Self::over(Shared::open(&home().join(bridge::FILE))?, guid_of(id)?)
    }
    fn over(shared: Shared, guid: [u32; 4]) -> Option<Self> {
        if shared.version.load(Relaxed) != bridge::VERSION {
            return None;
        }
        shared.aim(guid);
        Some(Link { seen: shared.mic.end(), shared, silent: 0, live: false, there: Drift::default(), back: Drift::default() })
    }
    /// Frames of the microphone for one of ours.
    fn step(&self) -> f64 {
        self.shared.rate.load(Relaxed).clamp(8_000, 384_000) as f64 / 48_000.0
    }
    /// The voice before the effects. What Windows gives the app already carries them, so it is
    /// only right as long as the module says nothing.
    pub fn listen(&mut self, voice: &mut Vec<f32>) {
        let end = self.shared.mic.end();
        let fresh = end.wrapping_sub(self.seen);
        self.silent = if fresh == 0 { self.silent.saturating_add(1) } else { 0 };
        self.live = (self.live || fresh > 0) && self.silent < 10;
        if !self.live {
            return;
        }
        // After a pause, the past does not matter any more.
        let from = if fresh > 4096 { end.wrapping_sub(480) } else { self.seen };
        self.seen = end;
        voice.clear();
        let step = self.step();
        for i in 0..end.wrapping_sub(from) {
            let [x] = self.shared.mic.at(from.wrapping_add(i));
            self.there.run(&[[x, x]], step, |[x, _]| voice.push(x));
        }
    }
    pub fn answer(&mut self, mix: &[Frame]) {
        if !self.live {
            return;
        }
        let mut out = Vec::with_capacity(mix.len() * 2);
        self.back.run(mix, 1.0 / self.step(), |f| out.push(f));
        self.shared.answer.write(out.into_iter());
        self.shared.app_beat.fetch_add(1, Relaxed);
    }
    pub fn live(&self) -> bool {
        self.live
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_device_reaches_the_command_line() {
        let mic = "{4eb13af7-598e-4a28-abec-e69f9f931ab3}";
        assert_eq!(mic_of(&format!("{{0.0.1.00000000}}.{mic}")), Some(mic));
        assert_eq!(mic_of(mic), Some(mic));
        for bad in ["", "x", "{4eb13af7}", "{4eb13af7-598e-4a28-abec-e69f9f931ab3} --autre", "4eb13af7598e4a28abece69f9f931ab3"] {
            assert_eq!(mic_of(bad), None, "{bad}");
        }
        assert_eq!(clsid().len(), 38);
    }

    /// A pretend module at 48 then 44.1 kHz: the tone that goes in is the tone that comes back.
    #[test]
    fn the_voice_goes_there_and_back() {
        let file = std::env::temp_dir().join(format!("velours-{}.bin", std::process::id()));
        for rate in [48_000u32, 44_100] {
            std::fs::write(&file, vec![0; bridge::SIZE]).unwrap();
            let module = Shared::open(&file).unwrap();
            module.version.store(bridge::VERSION, Relaxed);
            module.rate.store(rate, Relaxed);
            let mut link = Link::over(Shared::open(&file).unwrap(), [1, 2, 3, 4]).unwrap();
            assert!(module.aims_at([1, 2, 3, 4]));
            let mut own = vec![0.5; 480];
            link.listen(&mut own);
            assert_eq!(own, vec![0.5; 480], "the module is silent: keep what Windows gives");
            link.answer(&[[0.0; 2]; 480]);
            assert_eq!(module.app_beat.load(Relaxed), 0, "and do not answer");

            let (n, w) = (rate / 100, 440.0 * std::f32::consts::TAU / rate as f32);
            let mut frames = 0;
            for block in 0..100 {
                module.mic.write((0..n).map(|i| [((block * n + i) as f32 * w).sin()]));
                link.listen(&mut own);
                frames += own.len();
                link.answer(&own.iter().map(|x| [-x, -x]).collect::<Vec<_>>());
            }
            assert!(link.live() && (47_990..=48_010).contains(&frames), "{frames} frames in a second");
            let end = module.answer.end();
            assert!(end.abs_diff(rate) < 10, "{end} frames came back at {rate} Hz");
            let back: Vec<f32> = (0..4096).map(|i| module.answer.at(end - 4096 + i)[0]).collect();
            let (mut s, mut c) = (0.0, 0.0);
            back.iter().enumerate().for_each(|(i, x)| (s, c) = (s + x * (i as f32 * w).sin(), c + x * (i as f32 * w).cos()));
            let level = (s * s + c * c).sqrt() / 2048.0;
            assert!((level - 1.0).abs() < 0.02, "level {level} at {rate} Hz");
            (0..10).for_each(|_| link.listen(&mut own));
            assert!(!link.live());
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
        let (mut ours, mut other, mut link) = (open(), open(), Link::open(&id).unwrap());
        let (mut voice, mut heard, mut sent, mut late) = (vec![], vec![], 0u32, 0);
        let mut slowest = Duration::ZERO;
        for turn in 0..300 {
            let start = std::time::Instant::now();
            late += ours.ready.wait_for_event(100).is_err() as u32;
            slowest = slowest.max(start.elapsed());
            voice.clear();
            ours.read(|x| voice.push(x)).unwrap();
            link.listen(&mut voice);
            if (100..200).contains(&turn) {
                let tone: Vec<Frame> = (0..voice.len()).map(|i| [((sent + i as u32) as f32 * 0.0575).sin() * 0.003; 2]).collect();
                sent += voice.len() as u32;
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
