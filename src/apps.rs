//! The programs that play sound: their names, their icons, their volume, and who friends hear too.
use crate::engine::{Res, Shared};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HWND, S_OK, SIZE};
use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, ReleaseDC};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, PlaySoundA, SND_ASYNC,
    SND_MEMORY, SND_NODEFAULT, eRender,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY};
use windows::core::{HSTRING, Interface, PCSTR, PWSTR, w};

/// Everything one program plays, whatever the number of its windows.
#[derive(Clone)]
pub struct App {
    /// The name of its file, which is how it is remembered. Empty for the sounds of Windows.
    pub exe: String,
    pub name: String,
    pub pids: Vec<u32>,
    pub icon: Option<Arc<Icon>>,
    pub volume: f32,
    pub mute: bool,
    pub level: f32,
}

pub struct Icon {
    pub size: usize,
    /// Red, green, blue, opacity, already multiplied by it.
    pub pixels: Vec<u8>,
}

/// What the window asks for a program.
pub enum Order {
    Volume(String, f32),
    Mute(String, bool),
}

/// Friends would hear themselves back.
pub fn is_call(exe: &str) -> bool {
    let exe = exe.to_lowercase();
    ["discord", "teamspeak", "ts3client", "ts5", "zoom", "teams", "skype", "mumble", "whatsapp", "telegram", "signal", "vesktop", "guilded", "facetime"].iter().any(|call| exe.contains(call))
}

/// The processes to listen to, for the programs that are shared.
pub fn shared(apps: &[App], share: &[String]) -> Vec<u32> {
    apps.iter().filter(|a| share.contains(&a.exe) && !is_call(&a.exe)).flat_map(|a| a.pids.clone()).collect()
}

struct Session {
    exe: String,
    volume: ISimpleAudioVolume,
    meter: IAudioMeterInformation,
}

type Known = HashMap<String, (String, Option<Arc<Icon>>)>;

pub fn run(shared: &Shared) {
    let _ = wasapi::initialize_mta().ok();
    let (mut sessions, mut known, mut looked) = (vec![], Known::new(), None::<Instant>);
    while !shared.quit.load(Relaxed) {
        let watched = shared.watched.load(Relaxed);
        let every = Duration::from_secs(if watched { 1 } else { 3 });
        let needed = watched || !shared.settings.lock().unwrap().share.is_empty();
        if needed && looked.is_none_or(|t| t.elapsed() > every) {
            looked = Some(Instant::now());
            if let Ok((found, apps)) = look(&mut known) {
                sessions = found;
                *shared.apps.lock().unwrap() = apps;
            }
        }
        for order in std::mem::take(&mut *shared.orders.lock().unwrap()) {
            obey(&sessions, &order);
        }
        if watched {
            measure(&sessions, &mut shared.apps.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(if watched { 33 } else { 300 }));
    }
}

fn obey(sessions: &[Session], order: &Order) {
    for s in sessions {
        let _ = unsafe {
            match order {
                Order::Volume(exe, v) if *exe == s.exe => s.volume.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null()),
                Order::Mute(exe, m) if *exe == s.exe => s.volume.SetMute(*m, std::ptr::null()),
                _ => Ok(()),
            }
        };
    }
}

fn measure(sessions: &[Session], apps: &mut [App]) {
    for app in apps {
        app.level = 0.0;
        for s in sessions.iter().filter(|s| s.exe == app.exe) {
            unsafe {
                app.level = app.level.max(s.meter.GetPeakValue().unwrap_or(0.0));
                app.volume = s.volume.GetMasterVolume().unwrap_or(app.volume);
                app.mute = s.volume.GetMute().map_or(app.mute, |m| m.as_bool());
            }
        }
    }
}

/// The programs of every output: a call may well play in another one than the music.
fn look(known: &mut Known) -> Res<(Vec<Session>, Vec<App>)> {
    let (mut sessions, mut apps): (Vec<Session>, Vec<App>) = (vec![], vec![]);
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            let Ok(manager) = devices.Item(i).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
            let Ok(list) = manager.GetSessionEnumerator() else { continue };
            for j in 0..list.GetCount()? {
                let Ok(control) = list.GetSession(j).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
                let (pid, windows) = (control.GetProcessId().unwrap_or(0), control.IsSystemSoundsSession() == S_OK);
                if control.GetState() == Ok(AudioSessionStateExpired) || pid == std::process::id() || (pid == 0 && !windows) {
                    continue;
                }
                let Some(path) = (if windows { Some(String::new()) } else { path_of(pid) }) else { continue };
                let exe = path.rsplit('\\').next().unwrap_or_default().to_string();
                if exe.eq_ignore_ascii_case("velours.exe") {
                    continue;
                }
                let (name, icon) = known.entry(path.clone()).or_insert_with(|| describe(&path, &exe)).clone();
                sessions.push(Session { exe: exe.clone(), volume: control.cast()?, meter: control.cast()? });
                match apps.iter_mut().find(|a| a.exe == exe) {
                    Some(app) if app.pids.contains(&pid) => {}
                    Some(app) => app.pids.push(pid),
                    None => apps.push(App { exe, name, pids: vec![pid], icon, volume: 1.0, mute: false, level: 0.0 }),
                }
            }
        }
    }
    measure(&sessions, &mut apps);
    // Always in the same place, whichever woke up last.
    apps.sort_by_key(|a| (a.exe.is_empty(), a.name.to_lowercase()));
    Ok((sessions, apps))
}

fn path_of(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut text, mut len) = ([0u16; 1024], 1024);
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        read.ok().map(|_| String::from_utf16_lossy(&text[..len as usize]))
    }
}

fn describe(path: &str, exe: &str) -> (String, Option<Arc<Icon>>) {
    if path.is_empty() {
        return ("Sons Windows".into(), None);
    }
    let file = exe.trim_end_matches(".exe").trim_end_matches(".EXE");
    // Some write a whole sentence there, and some nothing at all.
    let name = description(path).map(|n| n.trim().to_string()).filter(|n| (2..=28).contains(&n.chars().count())).unwrap_or_else(|| capital(file));
    (name, icon(path).map(Arc::new))
}

/// With a capital, whatever the alphabet.
pub fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
}

/// How the program calls itself, written in its file.
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0);
        VerQueryValueW(data.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut at, &mut len).ok().ok()?;
        if len < 4 {
            return None;
        }
        let [language, page] = *at.cast::<[u16; 2]>();
        let key = HSTRING::from(format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"));
        VerQueryValueW(data.as_ptr().cast(), &key, &mut at, &mut len).ok().ok()?;
        let text = std::slice::from_raw_parts(at.cast::<u16>(), len as usize);
        Some(String::from_utf16_lossy(text).trim_end_matches('\0').to_string())
    }
}

fn icon(path: &str) -> Option<Icon> {
    const SIDE: i32 = 64;
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: SIDE, cy: SIDE }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, ..Default::default() }, ..Default::default() };
        let screen = GetDC(None::<HWND>);
        GetDIBits(screen, bitmap, 0, 0, None, &mut info, DIB_RGB_COLORS);
        let (w, h) = (info.bmiHeader.biWidth, info.bmiHeader.biHeight.abs());
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        // From top to bottom, whatever the way it is stored.
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let lines = GetDIBits(screen, bitmap, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None::<HWND>, screen);
        let _ = DeleteObject(bitmap.into());
        if lines != h || w != h || w == 0 {
            return None;
        }
        pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Some(Icon { size: w as usize, pixels })
    }
}

/// Two soft notes, up when the microphone opens, down when it closes: in a game, nobody sees the window.
pub fn chime(open: bool) {
    static SOUNDS: OnceLock<[Vec<u8>; 2]> = OnceLock::new();
    let sounds = SOUNDS.get_or_init(|| [[587.3, 440.0], [440.0, 587.3]].map(|two| wav(&notes(&two))));
    // Played from memory that is never freed, so it may still be playing when this returns.
    let _ = unsafe { PlaySoundA(PCSTR(sounds[open as usize].as_ptr()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}

fn notes(two: &[f32; 2]) -> Vec<i16> {
    const EACH: usize = 3600;
    let at = |i: usize| {
        let voice = |(k, hz): (usize, &f32)| {
            let t = i.checked_sub(k * EACH).map_or(0.0, |i| i as f32 / 48_000.0);
            0.12 * (std::f32::consts::TAU * hz * t).sin() * (-t * 22.0).exp() * (t * 400.0).min(1.0)
        };
        (two.iter().enumerate().map(voice).sum::<f32>() * 32_767.0) as i16
    };
    (0..12_000).map(at).collect()
}

/// A sound file of one voice, 48 kHz.
pub fn wav(sound: &[i16]) -> Vec<u8> {
    let size = sound.len() as u32 * 2;
    let mut file = b"RIFF".to_vec();
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(48_000u32.to_le_bytes());
    file.extend(96_000u32.to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend(size.to_le_bytes());
    file.extend(sound.iter().flat_map(|x| x.to_le_bytes()));
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friends_never_hear_their_own_call() {
        let app = |exe: &str, pid| App { exe: exe.into(), name: exe.into(), pids: vec![pid], icon: None, volume: 1.0, mute: false, level: 0.0 };
        let apps = [app("Discord.exe", 1), app("Spotify.exe", 2), app("chrome.exe", 3)];
        assert_eq!(shared(&apps, &["Discord.exe".into(), "Spotify.exe".into()]), [2]);
        assert_eq!(shared(&apps, &[]), [] as [u32; 0]);
    }
    #[test]
    fn programs_may_have_any_name() {
        for (exe, name) in [("été.exe", "Été"), ("ゲーム.exe", "ゲーム"), ("spotify.exe", "Spotify"), (".exe", "")] {
            assert_eq!(describe(&format!("Z:\\nowhere\\{exe}"), exe).0, name);
        }
    }
    #[test]
    fn chime_is_a_real_sound_file() {
        let file = wav(&notes(&[440.0, 587.3]));
        assert_eq!((file.len(), u32::from_le_bytes(file[40..44].try_into().unwrap()) as usize), (44 + 24_000, file.len() - 44));
        let last = file[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).collect::<Vec<_>>();
        assert!(last.iter().max().unwrap() > &2000 && last[last.len() - 1] < 400);
    }
    /// Only looks.
    #[test]
    #[ignore = "needs sound devices; changes nothing"]
    fn live_which_programs_play() {
        let _ = wasapi::initialize_mta().ok();
        let mut known = Known::new();
        for turn in 0..2 {
            let start = Instant::now();
            let (sessions, apps) = look(&mut known).unwrap();
            println!("APPS look {turn}: {} sessions in {:?}", sessions.len(), start.elapsed());
            for a in apps {
                println!("APPS {:16} {:22} icon {:?}, volume {:.2}, muted {}, level {:.3}, call {}", a.exe, a.name, a.icon.map(|i| (i.size, i.pixels.iter().skip(3).step_by(4).filter(|a| **a > 0).count())), a.volume, a.mute, a.level, is_call(&a.exe));
            }
        }
    }
}
