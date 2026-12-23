//! The sound itself: one thread, woken by the microphone every 10 ms.
//!
//! microphone -> voice effects --+--> virtual microphone (Discord, OBS)
//! shared programs (optional) ---+
//! voice, when "M'entendre" is on ---> headset
use crate::apps::{self, App};
use crate::bridge::MIC;
use crate::direct::{self, Link};
use crate::dsp::{Drift, Frame, Limiter};
use crate::ears;
use crate::fx::{CHARACTERS, Fx, FxChain, Rack};
use crate::headset::Ear;
use crate::voice::{Chain, PRESETS, Voice};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::time::Duration;
use wasapi::{
    AudioCaptureClient, AudioClient, AudioMeterInformation, AudioRenderClient, Device, DeviceEnumerator, Direction,
    Handle, SampleType, StreamMode, WaveFormat,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW};
use windows::core::w;

pub const VOICE: usize = 0;
pub const PC: usize = 1;
pub const HEADSET: usize = 2;
pub const VIRTUAL: usize = 3;

/// Times an output ran dry, which is heard as a click.
static DROPOUTS: AtomicU32 = AtomicU32::new(0);

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Which version of Velours wrote the file: 0 before 1.0.
    pub version: u32,
    pub voice: Voice,
    pub ear: Ear,
    pub fx: Fx,
    pub rack: Rack,
    /// The styles made by the user.
    pub mine: Mine,
    /// NVIDIA Studio Voice, on the graphics card.
    pub nvidia: bool,
    /// Whether the user knows that closing the window leaves the app running.
    pub tray_told: bool,
    /// 1.0 is unchanged. The headset entry mirrors the Windows volume of that device.
    pub volume: [f32; 4],
    pub mute: [bool; 4],
    pub monitor: bool,
    /// The programs friends hear too, by the name of their file.
    pub share: Vec<String>,
    /// What mutes the microphone from inside a game, see `hotkey`.
    pub hotkey: Vec<u8>,
    pub mic: Option<String>,
    pub headset: Option<String>,
    pub cable: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: 0,
            voice: Voice::default(),
            ear: Ear::default(),
            fx: Fx::default(),
            rack: Rack::default(),
            mine: Mine::default(),
            nvidia: false,
            tray_told: false,
            volume: [1.0; 4],
            mute: [false; 4],
            monitor: false,
            share: vec![],
            hotkey: vec![],
            mic: None,
            headset: None,
            cable: None,
        }
    }
}

/// Settings the user wants to find again, with their names.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mine {
    pub voice: Vec<(String, Voice)>,
    pub fx: Vec<(String, Fx)>,
    pub rack: Vec<(String, Rack)>,
    pub ear: Vec<(String, Ear)>,
}

impl Settings {
    pub fn load(file: &[u8]) -> Self {
        let mut s: Settings = serde_json::from_slice(file).unwrap_or_default();
        if s.version == 0 {
            // Before 1.0 a style had other ingredients: the one that took its place, with the bass the
            // user had chosen.
            const STYLES: [([f32; 4], usize); 10] = [
                ([0.45, 0.4, 0.45, 0.65], 0), ([0.7, 0.6, 0.35, 0.75], 1), ([0.9, 0.7, 0.7, 1.0], 2), ([0.45, 0.35, 0.75, 0.85], 3), ([0.0, 0.1, 0.9, 1.0], 4),
                ([0.15, 0.1, 0.2, 0.3], 6), ([0.65, 0.9, 0.2, 0.6], 7), ([0.9, 0.5, 0.35, 0.7], 8), ([0.05, 0.1, 1.0, 0.65], 9), ([0.6, 0.7, 0.05, 0.8], 10),
            ];
            let old: serde_json::Value = serde_json::from_slice(file).unwrap_or_default();
            let had: [f32; 4] = std::array::from_fn(|i| old["voice"][["bass", "warmth", "clarity", "steady"][i]].as_f64().map_or(STYLES[0].0[i], |x| x as f32));
            let far = |style: &[f32; 4]| style.iter().zip(had).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
            let (style, now) = STYLES.into_iter().min_by(|a, b| far(&a.0).total_cmp(&far(&b.0))).unwrap_or(STYLES[0]);
            let own = PRESETS[now].1;
            s.voice = Voice { on: s.voice.on, clean: s.voice.clean, bass: if (had[0] - style[0]).abs() > 0.02 { had[0] } else { own.bass }, ..own };
            if old["cinema"] == true {
                s.ear.cinema = 0.7;
            }
            // All the sound of the PC was shared or nothing, and characters had no number.
            s.mute[PC] = false;
            let same = |c: &Fx| [c.pitch - s.fx.pitch, c.rough - s.fx.rough, c.robot - s.fx.robot, c.breath - s.fx.breath].iter().all(|gap| gap.abs() < 0.1);
            s.fx = CHARACTERS.iter().map(|c| c.1).find(same).unwrap_or_default();
            s.version = 1;
        }
        if s.version == 1 {
            // These became real voices in 1.1. Those the user had changed stay as they are.
            const NOW_REAL: [(u8, f32); 7] = [(1, 9.0), (2, -4.5), (3, 12.0), (4, 12.0), (5, 1.0), (6, 8.0), (7, -5.0)];
            if NOW_REAL.contains(&(s.fx.who, s.fx.pitch)) {
                s.fx = Fx { amount: s.fx.amount, ..CHARACTERS[s.fx.who as usize].1 };
            }
            s.version = 2;
        }
        s
    }
}

#[derive(Clone, Default)]
pub struct Devices {
    pub inputs: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
    /// Where Windows plays the PC sound when it is not the chosen headset.
    pub stray_default: Option<String>,
}

/// What the window draws of a sound: the sound threads never wait for it.
#[derive(Default)]
pub struct Tap {
    /// The last samples before and after the effects, the newest at the end.
    pub sound: [Vec<f32>; 2],
    /// Loudest sample of each moment since the window last looked, before and after.
    pub wave: VecDeque<[f32; 2]>,
}

impl Tap {
    pub const SIZE: usize = 2048;
}

/// « Tester ma voix »: the user speaks, then hears themselves in a loop while turning the knobs.
pub mod trial {
    pub const OFF: u8 = 0;
    pub const LISTENS: u8 = 1;
    pub const PLAYS: u8 = 2;
    /// Nothing was heard.
    pub const SILENT: u8 = 3;
    pub const SECONDS: f32 = 6.0;
}

pub struct Shared {
    pub settings: Mutex<Settings>,
    pub devices: Mutex<Devices>,
    /// The programs that have opened a sound.
    pub apps: Mutex<Vec<App>>,
    pub orders: Mutex<Vec<apps::Order>>,
    /// The window is on screen: what only serves to draw is worth computing.
    pub watched: AtomicBool,
    pub taps: [Mutex<Tap>; 2],
    pub trial: AtomicU8,
    /// How far into the recording, from 0 to 1.
    pub trial_at: AtomicU32,
    /// How far the voice stands above the noise, in dB.
    pub clear: AtomicU32,
    /// The note that is sung and the one that is heard, 0 when there is none.
    pub notes: [AtomicU32; 2],
    pub error: Mutex<Option<String>>,
    pub ear_error: Mutex<Option<String>>,
    pub nvidia_error: Mutex<Option<String>>,
    /// What is being installed, if anything.
    pub making: Mutex<direct::State>,
    /// The microphone made by NVIDIA Broadcast, while it replaces the real one.
    pub nvidia_mic: Mutex<Option<String>>,
    /// Highest level since the window last looked, as f32 bits (they sort like the floats).
    pub peaks: [AtomicU32; 4],
    /// What the automatic tone is doing right now, in dB as f32 bits, for the curve on screen.
    pub auto_tone: [AtomicU32; 4],
    pub headset_touched: AtomicBool,
    pub rescan: AtomicBool,
    /// The effects reach the real microphone, the real headset.
    pub linked: [AtomicBool; 2],
    /// The installer needs the shared memory for itself.
    pub no_link: AtomicBool,
    pub quit: AtomicBool,
}

impl Shared {
    pub fn new(settings: Settings) -> Self {
        Shared {
            settings: Mutex::new(settings),
            devices: Mutex::default(),
            apps: Mutex::default(),
            orders: Mutex::default(),
            watched: AtomicBool::new(false),
            taps: Default::default(),
            trial: AtomicU8::new(trial::OFF),
            trial_at: AtomicU32::new(0),
            clear: AtomicU32::new(0),
            notes: Default::default(),
            error: Mutex::new(None),
            ear_error: Mutex::new(None),
            nvidia_error: Mutex::new(None),
            making: Mutex::default(),
            nvidia_mic: Mutex::new(None),
            peaks: Default::default(),
            auto_tone: Default::default(),
            headset_touched: AtomicBool::new(false),
            rescan: AtomicBool::new(false),
            linked: Default::default(),
            no_link: AtomicBool::new(false),
            quit: AtomicBool::new(false),
        }
    }
    fn peak(&self, channel: usize, level: f32) {
        self.peaks[channel].fetch_max(level.to_bits(), Relaxed);
    }
    /// Leaves a copy of the sound for the window, `side` being `MIC` or `HEADSET`.
    pub fn tap(&self, side: usize, before_peak: f32, sound: [&[f32]; 2]) {
        if !self.watched.load(Relaxed) {
            return;
        }
        let Ok(mut tap) = self.taps[side].try_lock() else { return };
        for (kept, new) in tap.sound.iter_mut().zip(sound) {
            kept.resize(Tap::SIZE, 0.0);
            let n = new.len().min(Tap::SIZE);
            kept.rotate_left(n);
            kept[Tap::SIZE - n..].copy_from_slice(&new[new.len() - n..]);
        }
        tap.wave.push_back([before_peak, loudest(sound[1])]);
        if tap.wave.len() > 400 {
            tap.wave.pop_front();
        }
    }
}

pub fn settings_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Velours")
}

/// Without this priority, a busy game would starve the sound.
pub fn real_time() -> windows::core::Result<HANDLE> {
    let mut task = 0;
    unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) }
}

pub fn run(shared: &Shared) {
    let _ = wasapi::initialize_mta().ok();
    let _priority = real_time();
    while !shared.quit.load(Relaxed) {
        if let Err(e) = session(shared) {
            *shared.error.lock().unwrap() = Some(explain(&*e));
            // Unplugged devices come back: keep trying.
            for _ in 0..10 {
                if !shared.quit.load(Relaxed) {
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
        }
    }
    ears::restore(Some(std::process::id()), Direction::Capture);
}

fn explain(e: &dyn std::error::Error) -> String {
    let text = e.to_string();
    if text.contains("0x80070005") {
        "Windows bloque le micro : autorise-le dans Confidentialité > Microphone.".into()
    } else if text.contains("0x88890004") {
        "Un appareil audio a été débranché. Je le reprends dès qu'il revient.".into()
    } else if text.contains("0x8889000A") {
        "Un autre programme garde cet appareil pour lui seul. Ferme Voicemeeter s'il est ouvert.".into()
    } else {
        text
    }
}

/// Says which device failed.
pub fn on<T>(device: &Device, result: Res<T>) -> Res<T> {
    result.map_err(|e| {
        let name = device.get_friendlyname().unwrap_or_default();
        format!("{} : {}", name.split(" (").next().unwrap_or(&name), explain(&*e)).into()
    })
}

pub fn is_virtual(name: &str) -> bool {
    ["VB-Audio", "Voicemeeter", "NVIDIA Broadcast", "DroidCam"].iter().any(|v| name.contains(v))
}

pub fn list(all: &DeviceEnumerator, direction: Direction) -> Res<Vec<(String, String)>> {
    let mut found = vec![];
    for d in &all.get_device_collection(direction)? {
        let d = d?;
        found.push((d.get_id()?, d.get_friendlyname()?));
    }
    Ok(found)
}

/// The saved device if it is plugged in, otherwise the most plausible real one.
fn choose(saved: &Option<String>, list: &[(String, String)], default: &str, good: &[&str]) -> Option<String> {
    if let Some((id, _)) = list.iter().find(|(id, _)| Some(id) == saved.as_ref()) {
        return Some(id.clone());
    }
    list.iter()
        .filter(|(_, name)| !is_virtual(name))
        .max_by_key(|(id, name)| {
            let lower = name.to_lowercase();
            2 * good.iter().any(|g| lower.contains(g)) as i32 + (id == default) as i32
                - 4 * lower.contains("hands-free") as i32
        })
        .map(|(id, _)| id.clone())
}

fn scan(shared: &Shared, all: &DeviceEnumerator) -> Res<()> {
    let default = |d| all.get_default_device(d).and_then(|d| d.get_id()).unwrap_or_default();
    let look = || Ok::<_, Box<dyn std::error::Error>>(Devices { inputs: list(all, Direction::Capture)?, outputs: list(all, Direction::Render)?, stray_default: None });
    let mut found = look()?;
    let todo = ears::to_rename(&found);
    // Refused, they still work under their old name.
    if !cfg!(test) && !todo.is_empty() && ears::rename(todo).is_ok() {
        found = look()?;
    }
    let Devices { inputs, outputs, .. } = found;
    let default_out = default(Direction::Render);
    let mut s = shared.settings.lock().unwrap();
    s.mic = choose(&s.mic, &inputs, &default(Direction::Capture), &["micro", "mic"]);
    s.headset = choose(&s.headset, &outputs, &default_out, &["casque", "headphone", "headset", "écouteur"]);
    s.cable = ears::cable(&outputs);
    let mut nvidia = shared.nvidia_mic.lock().unwrap();
    if !inputs.iter().any(|(id, _)| Some(id) == nvidia.as_ref()) {
        *nvidia = None;
    }
    drop(nvidia);
    let stray_default = outputs
        .iter()
        .find(|(id, _)| *id == default_out && Some(id) != s.headset.as_ref()).map(|(_, n)| n.clone());
    *shared.devices.lock().unwrap() = Devices { inputs, outputs, stray_default };
    Ok(())
}

fn format(channels: usize) -> WaveFormat {
    WaveFormat::new(32, 32, SampleType::Float, 48_000, channels, None)
}

pub struct Source {
    client: AudioClient,
    capture: AudioCaptureClient,
    pub ready: Handle,
    bytes: VecDeque<u8>,
}

impl Source {
    pub fn open(mut client: AudioClient, channels: usize) -> Res<Self> {
        let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
        client.initialize_client(&format(channels), Direction::Capture, mode, None)?;
        let ready = client.set_get_eventhandle()?;
        let capture = client.get_audiocaptureclient()?;
        client.start_stream()?;
        Ok(Source { client, capture, ready, bytes: VecDeque::new() })
    }
    pub fn read(&mut self, mut sample: impl FnMut(f32)) -> Res<()> {
        while self.capture.get_next_packet_size()?.unwrap_or(0) > 0 {
            self.capture.read_from_device_to_deque(&mut self.bytes)?;
        }
        for b in self.bytes.make_contiguous().chunks_exact(4) {
            let x = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            // One broken sample would stay in the filters for ever.
            sample(if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 });
        }
        self.bytes.clear();
        Ok(())
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}

pub struct Sink {
    client: AudioClient,
    render: AudioRenderClient,
    drift: Drift,
    started: bool,
    waiting: f32,
    /// Frames kept in advance. Grows when this device proves to need more.
    target: f32,
    bytes: Vec<u8>,
}

impl Sink {
    pub fn open(device: &Device) -> Res<Self> {
        let mut client = device.get_iaudioclient()?;
        let mode = StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 1_000_000 };
        client.initialize_client(&format(2), Direction::Render, mode, None)?;
        let render = client.get_audiorenderclient()?;
        client.start_stream()?;
        Ok(Sink { client, render, drift: Drift::default(), started: false, waiting: 0.0, target: 720.0, bytes: vec![] })
    }
    pub fn write(&mut self, block: &[Frame]) -> Res<()> {
        let waiting = self.client.get_current_padding()? as f32;
        self.bytes.clear();
        if waiting == 0.0 {
            if self.started {
                DROPOUTS.fetch_add(1, Relaxed);
                self.target = (self.target + 240.0).min(1920.0);
            }
            self.started = true;
            self.waiting = self.target;
            self.bytes.resize(self.target as usize * 8, 0);
        }
        self.waiting += (waiting.max(1.0) - self.waiting) * if waiting == 0.0 { 0.0 } else { 0.02 };
        let bytes = &mut self.bytes;
        self.drift.run(block, Drift::step_for(self.waiting, self.target), |f| {
            f.iter().for_each(|x| bytes.extend_from_slice(&x.to_le_bytes()));
        });
        let room = self.client.get_available_space_in_frames()? as usize * 8;
        self.bytes.truncate(room);
        self.render.write_to_device(&self.bytes, None)?;
        Ok(())
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}

/// Beats at the pace of a device, and keeps it awake with silence.
pub struct Clock {
    client: AudioClient,
    render: AudioRenderClient,
    ready: Handle,
    silence: Vec<u8>,
}

impl Clock {
    pub fn open(device: &Device) -> Res<Self> {
        let mut client = device.get_iaudioclient()?;
        let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
        client.initialize_client(&format(2), Direction::Render, mode, None)?;
        let ready = client.set_get_eventhandle()?;
        let render = client.get_audiorenderclient()?;
        client.start_stream()?;
        Ok(Clock { client, render, ready, silence: vec![] })
    }
    /// Waits for the next turn. False when it does not come.
    pub fn beat(&mut self, ms: u32) -> Res<bool> {
        let came = self.ready.wait_for_event(ms).is_ok();
        self.silence.resize(self.client.get_available_space_in_frames()? as usize * 8, 0);
        self.render.write_to_device(&self.silence, None)?;
        Ok(came)
    }
    #[cfg(test)]
    pub fn play(&mut self, mut sound: impl FnMut() -> Frame) {
        let _ = self.ready.wait_for_event(100);
        let n = self.client.get_available_space_in_frames().unwrap();
        let bytes: Vec<u8> = (0..n).flat_map(|_| sound()).flat_map(f32::to_le_bytes).collect();
        self.render.write_to_device(&bytes, None).unwrap();
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}

/// The sound of one program, buffered to follow the microphone's clock.
struct PcSound {
    of: u32,
    source: Source,
    drift: Drift,
    fifo: VecDeque<Frame>,
    flowing: bool,
}

impl PcSound {
    const TARGET: f32 = 960.0;

    fn open(of: u32) -> Res<Self> {
        let client = AudioClient::new_application_loopback_client(of, true)?;
        Ok(PcSound { of, source: Source::open(client, 2)?, drift: Drift::default(), fifo: VecDeque::new(), flowing: false })
    }
    fn fill(&mut self) -> Res<()> {
        let (mut block, mut left) = (vec![], None);
        self.source.read(|x| match left.take() {
            None => left = Some(x),
            Some(l) => block.push([l, x]),
        })?;
        let fifo = &mut self.fifo;
        self.drift.run(&block, Drift::step_for(fifo.len() as f32, Self::TARGET), |f| fifo.push_back(f));
        if fifo.len() > 4800 {
            fifo.drain(..fifo.len() - Self::TARGET as usize);
        }
        self.flowing |= fifo.len() as f32 >= Self::TARGET;
        Ok(())
    }
    fn next(&mut self) -> Frame {
        if self.flowing && self.fifo.is_empty() {
            self.flowing = false;
        }
        if self.flowing { self.fifo.pop_front().unwrap_or_default() } else { [0.0; 2] }
    }
}

struct HeadsetControl {
    volume: IAudioEndpointVolume,
    meter: AudioMeterInformation,
}

impl HeadsetControl {
    /// Whoever moved it last wins: this window, or the Windows volume keys.
    fn sync(&self, shared: &Shared) -> Res<()> {
        let mut s = shared.settings.lock().unwrap();
        unsafe {
            if shared.headset_touched.swap(false, Relaxed) {
                self.volume.SetMasterVolumeLevelScalar(s.volume[HEADSET].clamp(0.0, 1.0), std::ptr::null())?;
                self.volume.SetMute(s.mute[HEADSET], std::ptr::null())?;
            } else {
                s.volume[HEADSET] = self.volume.GetMasterVolumeLevelScalar()?;
                s.mute[HEADSET] = self.volume.GetMute()?.as_bool();
            }
        }
        drop(s);
        shared.peak(HEADSET, self.meter.get_peak_value()?);
        Ok(())
    }
}

fn peak_of(block: &[Frame]) -> f32 {
    loudest(block.as_flattened())
}
pub fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// Mutes and unmutes the microphone from anywhere, with all the chosen keys held together.
#[derive(Default)]
struct Hotkey(bool);

impl Hotkey {
    /// True at the moment they go down.
    fn pressed(&mut self, keys: &[u8]) -> bool {
        let down = !keys.is_empty() && keys.iter().all(|k| unsafe { GetAsyncKeyState(*k as i32) } < 0);
        let was = std::mem::replace(&mut self.0, down);
        down && !was
    }
}

/// The keys and the extra mouse buttons that are down, to choose a shortcut. Left and right Ctrl
/// are the same key here.
pub fn keys_down() -> Vec<u8> {
    (4..=254u8).filter(|k| !(160..=165).contains(k) && unsafe { GetAsyncKeyState(*k as i32) } < 0).collect()
}

/// As it is written on this keyboard.
pub fn key_name(key: u8) -> String {
    let known = match key {
        4 => "Clic molette",
        5 => "Bouton côté 1",
        6 => "Bouton côté 2",
        16 => "Maj",
        17 => "Ctrl",
        18 => "Alt",
        91 | 92 => "Windows",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    let mut name = [0u16; 32];
    let n = unsafe {
        let scan = MapVirtualKeyW(key as u32, MAPVK_VK_TO_VSC_EX);
        // The arrows and their neighbours share their number with the numeric pad.
        let extended = scan & 0xE000 != 0 || matches!(key, 33..=40 | 45 | 46);
        GetKeyNameTextW(((scan & 0xFF) << 16 | (extended as u32) << 24) as i32, &mut name)
    };
    let name = String::from_utf16_lossy(&name[..n.max(0) as usize]).to_lowercase();
    if name.is_empty() { format!("Touche {key}") } else { apps::capital(&name) }
}

/// The recording of « Tester ma voix ».
#[derive(Default)]
struct Take {
    sound: Vec<f32>,
    at: usize,
}

impl Take {
    /// Keeps the part with speech, and a breath before it starts again.
    fn trim(&mut self) -> bool {
        let enough = (loudest(&self.sound) * 0.06).max(0.002);
        let loud: Vec<usize> = self.sound.chunks(480).enumerate().filter(|(_, c)| loudest(c) > enough).map(|(i, _)| i * 480).collect();
        let (Some(first), Some(last)) = (loud.first(), loud.last()) else { return false };
        self.sound.truncate((last + 12_000).min(self.sound.len()));
        self.sound.drain(..first.saturating_sub(4800));
        self.sound.extend([0.0; 16_000]);
        self.at = 0;
        self.sound.len() > 40_000
    }
    /// Listens to the voice, or takes its place.
    fn run(&mut self, voice: &mut [f32], shared: &Shared) {
        match shared.trial.load(Relaxed) {
            trial::LISTENS => {
                if self.at > 0 {
                    *self = Take::default();
                }
                self.sound.extend_from_slice(voice);
                shared.trial_at.store((self.sound.len() as f32 / 48_000.0 / trial::SECONDS).to_bits(), Relaxed);
                if self.sound.len() as f32 > 48_000.0 * trial::SECONDS {
                    shared.trial.store(trial::PLAYS, Relaxed);
                }
            }
            trial::PLAYS => {
                if self.at == 0 && !self.trim() {
                    *self = Take::default();
                    shared.trial.store(trial::SILENT, Relaxed);
                    return;
                }
                for x in voice {
                    *x = self.sound[self.at];
                    self.at = (self.at + 1) % self.sound.len();
                }
                // Never 0 again: that is how a new one begins.
                self.at = self.at.max(1);
                shared.trial_at.store((self.at as f32 / self.sound.len() as f32).to_bits(), Relaxed);
            }
            _ if !self.sound.is_empty() => *self = Take::default(),
            _ => {}
        }
    }
}

/// Runs until a device changes, fails, or the app closes.
fn session(shared: &Shared) -> Res<()> {
    let all = DeviceEnumerator::new()?;
    scan(shared, &all)?;
    let picked = |s: &Settings| (shared.nvidia_mic.lock().unwrap().clone().or(s.mic.clone()), s.headset.clone(), s.cable.clone());
    let opened = picked(&shared.settings.lock().unwrap());
    let (mic, headset, cable) = &opened;

    let mic = all.get_device(mic.as_ref().ok_or("Aucun micro trouvé. Branche-en un, je le détecterai.")?)?;
    let mut mic = on(&mic, mic.get_iaudioclient().map_err(Into::into).and_then(|c| Source::open(c, 1)))?;
    let headset = headset.as_ref().map(|id| all.get_device(id)).transpose()?;
    let control = match &headset {
        Some(d) => Some(HeadsetControl {
            volume: unsafe { d.as_immdevice().Activate(CLSCTX_ALL, None)? },
            meter: d.get_audiometerinformation()?,
        }),
        None => None,
    };
    let cable = cable.as_ref().map(|id| all.get_device(id)).transpose()?;
    let mut cable = cable.as_ref().map(|d| on(d, Sink::open(d))).transpose()?;
    // NVIDIA's microphone listens to the real one: the effects cannot be in both.
    let direct = || !shared.no_link.load(Relaxed) && shared.nvidia_mic.lock().unwrap().is_none() && opened.0.as_ref().is_some_and(|id| direct::ready(id));
    let wanted = direct();
    shared.linked[MIC].store(false, Relaxed);
    let mut link = opened.0.as_ref().filter(|_| wanted).and_then(|id| Link::open(id, MIC));
    // Once: if the user then picks another microphone in Windows, it is theirs to choose.
    static OFFERED: AtomicBool = AtomicBool::new(false);
    if !cfg!(test) && cable.is_some() && link.is_none() && !OFFERED.swap(true, Relaxed) {
        // Refused, « Velours Micro » can still be chosen by hand.
        let real = shared.settings.lock().unwrap().mic.clone().unwrap_or_default();
        let _ = ears::offer_mic(&all, &real);
    }
    let (mut monitor, mut pc): (Option<Sink>, Vec<PcSound>) = (None, vec![]);

    let no_cable = (cable.is_none() && link.is_none()).then(|| "Tes effets ne sont pas encore dans ton micro : tes amis entendent ta voix normale.".into());
    shared.error.lock().unwrap().clone_from(&no_cable);

    let mut chain = Chain::new(shared.settings.lock().unwrap().voice);
    let mut fx = {
        let s = shared.settings.lock().unwrap();
        FxChain::new(s.fx, s.rack)
    };
    let mut limiter = Limiter::new();
    let (mut voice, mut mix): (Vec<f32>, Vec<Frame>) = (vec![], vec![]);
    // Volumes glide to their new value over a block, otherwise moving a fader crackles.
    let mut level = [0.0f32; 5];
    let (mut take, mut hotkey, mut before, mut late) = (Take::default(), Hotkey::default(), vec![], VecDeque::new());
    let (mut tick, mut silent_waits) = (0u32, 0);

    while !shared.quit.load(Relaxed) {
        if mic.ready.wait_for_event(100).is_err() {
            silent_waits += 1;
            if silent_waits > 10 {
                return Err("Le micro ne répond plus. Je réessaie.".into());
            }
            continue;
        }
        silent_waits = 0;

        let s = shared.settings.lock().unwrap().clone();
        if picked(&s) != opened {
            return Ok(());
        }
        if shared.rescan.swap(false, Relaxed) {
            scan(shared, &all)?;
            if direct() != wanted {
                return Ok(());
            }
        }
        if let Some(control) = control.as_ref().filter(|_| tick % 4 == 0) {
            control.sync(shared)?;
        }
        tick = tick.wrapping_add(1);

        voice.clear();
        mic.read(|x| voice.push(x))?;
        if let Some(link) = &mut link {
            // What Windows gives the app already carries the effects.
            if link.listen(&mut mix) {
                voice.clear();
                voice.extend(mix.iter().map(|[l, r]| (l + r) * 0.5));
            }
            shared.linked[MIC].store(link.live(), Relaxed);
            // A Windows update may have thrown the module out.
            if tick % 300 == 0 {
                *shared.error.lock().unwrap() = (!link.live()).then(|| "Tes effets n'arrivent plus dans ton micro. Répare-les dans les Réglages.".into());
            }
        }
        if voice.is_empty() {
            continue;
        }
        if hotkey.pressed(&s.hotkey) {
            let mute = !s.mute[VOICE];
            shared.settings.lock().unwrap().mute[VOICE] = mute;
            apps::chime(!mute);
        }
        take.run(&mut voice, shared);
        before.clone_from(&voice);
        chain.set(s.voice);
        chain.run(&mut voice);
        fx.set(s.fx, &s.rack);
        fx.run(&mut voice);
        shared.auto_tone.iter().zip(chain.tone_db).for_each(|(seen, db)| seen.store(db.to_bits(), Relaxed));
        shared.clear.store(chain.clear.to_bits(), Relaxed);
        shared.notes.iter().zip(fx.notes().unwrap_or_default()).for_each(|(seen, note)| seen.store(note.to_bits(), Relaxed));
        // Shown next to what came out of it, a few moments later.
        late.push_back(loudest(&before));
        late.drain(..late.len().saturating_sub(1 + (chain.delay() + fx.delay()) / voice.len()));
        shared.tap(MIC, late[0], [&before, &voice]);

        let from = level;
        for ch in [VOICE, PC, VIRTUAL] {
            level[ch] = if s.mute[ch] { 0.0 } else { s.volume[ch] * s.volume[ch] };
        }
        // During a test, only the user hears the voice, even with the microphone muted.
        let tested = shared.trial.load(Relaxed);
        let testing = tested == trial::LISTENS || tested == trial::PLAYS;
        if tested == trial::PLAYS {
            level[VOICE] = s.volume[VOICE] * s.volume[VOICE];
        }
        const SENT: usize = 4;
        level[SENT] = if testing { 0.0 } else { 1.0 };
        let n = voice.len() as f32;
        let glide = |ch: usize, i: usize| from[ch] + (level[ch] - from[ch]) * (i as f32 / n);
        voice.iter_mut().enumerate().for_each(|(i, x)| *x *= glide(VOICE, i));
        shared.peak(VOICE, voice.iter().fold(0.0, |m, x| m.max(x.abs())));

        // Streams that are not needed are closed, not just silenced: that is the CPU saved.
        // If one cannot open, it is switched back off and the voice carries on.
        let listens = s.monitor || tested == trial::PLAYS;
        if listens != monitor.is_some() {
            let opened = headset.as_ref().filter(|_| listens).map(|d| on(d, Sink::open(d))).transpose();
            *shared.error.lock().unwrap() = opened.as_ref().err().map(|e| e.to_string()).or(no_cable.clone());
            monitor = opened.unwrap_or(None);
            if listens && monitor.is_none() {
                shared.settings.lock().unwrap().monitor = false;
                shared.trial.store(trial::OFF, Relaxed);
            }
        }
        if let Some(out) = &mut monitor {
            mix.clear();
            // While it listens, hearing oneself would only confuse.
            let quiet = if tested == trial::LISTENS { 0.0 } else { 1.0 };
            mix.extend(voice.iter().map(|x| [(x * quiet).clamp(-1.0, 1.0); 2]));
            out.write(&mix)?;
        }

        // The programs come and go. One that cannot be heard is only missing from the call.
        if tick % 50 == 0 {
            let wanted = apps::shared(&shared.apps.lock().unwrap(), &s.share);
            pc.retain(|p| wanted.contains(&p.of));
            for of in wanted {
                if !pc.iter().any(|p| p.of == of) {
                    pc.extend(PcSound::open(of).ok());
                }
            }
        }
        mix.clear();
        mix.resize(voice.len(), [0.0; 2]);
        // One that has just closed fails once, and is left out.
        pc.retain_mut(|p| p.fill().is_ok());
        for p in &mut pc {
            mix.iter_mut().for_each(|f| { let x = p.next(); *f = [f[0] + x[0], f[1] + x[1]] });
        }
        mix.iter_mut().enumerate().for_each(|(i, f)| *f = f.map(|x| x * glide(PC, i)));
        shared.peak(PC, peak_of(&mix));
        mix.iter_mut().zip(&voice).enumerate().for_each(|(i, (f, v))| *f = f.map(|x| x + v * glide(SENT, i)));
        mix.iter_mut().enumerate().for_each(|(i, f)| *f = f.map(|x| x * glide(VIRTUAL, i)));
        limiter.run(&mut mix);
        shared.peak(VIRTUAL, peak_of(&mix));
        if let Some(link) = &mut link {
            link.answer(&mix);
        }
        if let Some(out) = &mut cable {
            out.write(&mix)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs sound devices"]
    fn live_which_devices_open() {
        let _ = wasapi::initialize_mta().ok();
        let all = DeviceEnumerator::new().unwrap();
        for (direction, output) in [(Direction::Capture, false), (Direction::Render, true)] {
            for (id, name) in list(&all, direction).unwrap().iter().filter(|(_, n)| !n.contains("Hands-Free")) {
                let d = all.get_device(id).unwrap();
                let opened = if output { Sink::open(&d).map(drop) } else { d.get_iaudioclient().map_err(Into::into).and_then(|c| Source::open(c, 1)).map(drop) };
                println!("{} {name}: {:?}", if output { "out" } else { "in " }, opened.map_err(|e| e.to_string()));
            }
        }
    }

    fn named(names: &[&str]) -> Vec<(String, String)> {
        names.iter().map(|n| (n.to_string(), n.to_string())).collect()
    }

    #[test]
    fn picks_the_real_headset_not_the_virtual_default() {
        let list = named(&["Voicemeeter Input (VB-Audio)", "Moniteur (NVIDIA High Definition Audio)", "Casque (Demo Hands-Free)", "Casque (Demo)"]);
        let pick = choose(&None, &list, "Voicemeeter Input (VB-Audio)", &["casque"]);
        assert_eq!(pick.as_deref(), Some("Casque (Demo)"));
    }
    #[test]
    fn keeps_the_saved_device_and_survives_its_absence() {
        let list = named(&["Micro A", "Micro B"]);
        assert_eq!(choose(&Some("Micro B".into()), &list, "Micro A", &["mic"]).as_deref(), Some("Micro B"));
        assert_eq!(choose(&Some("parti".into()), &list, "Micro A", &["mic"]).as_deref(), Some("Micro A"));
        assert_eq!(choose(&None, &[], "", &[]), None);
    }
    #[test]
    fn older_settings_files_still_load() {
        let s = Settings::load(br#"{"volume":[0.5,1,1,1],"mute":[true,true,false,false],"cinema":true,"voice":{"on":true,"pitch":0.0,"bass":0.79,"warmth":0.9,"clarity":0.2,"steady":0.6,"studio":0.6,"soft_s":0.6,"clean":0.5},"fx":{"pitch":-6.0,"size":-4.0,"rough":0.75,"under":0.75,"choir":0.0,"tune":0.0,"key":0.0},"place":{"radio":0.5}}"#);
        assert_eq!((s.volume[VOICE], s.mute, s.version, s.ear.cinema), (0.5, [true, false, false, false], 2, 0.7));
        assert_eq!(s.voice, Voice { bass: 0.79, clean: 0.5, ..PRESETS[7].1 }, "« Chaude » stays warm, with their bass");
        assert_eq!(s.fx, CHARACTERS[19].1, "the demon stays a demon");
        // Written by this version, nothing moves.
        let mut own = Settings { version: 2, ..Settings::default() };
        (own.fx.pitch, own.mute[PC], own.mine.voice) = (-6.0, true, vec![("Perso 1".into(), Voice::default())]);
        let back = Settings::load(&serde_json::to_vec(&own).unwrap());
        assert_eq!((back.fx, back.mute, back.mine.voice), (own.fx, own.mute, own.mine.voice));
        for new in [&b"broken"[..], b"{}"] {
            let s = Settings::load(new);
            assert_eq!((s.version, s.voice, s.ear), (2, Voice::default(), Ear::default()));
        }
        // The woman of 1.0 becomes a real one, unless the user had made her theirs.
        for (pitch, real) in [(9.0, 1), (7.5, 0)] {
            let had = Settings { version: 1, fx: Fx { real: 0, pitch, ..CHARACTERS[1].1 }, ..Settings::default() };
            let now = Settings::load(&serde_json::to_vec(&had).unwrap()).fx;
            assert_eq!((now.real, now.pitch), (real, if real > 0 { 0.0 } else { pitch }));
        }
    }
    #[test]
    fn every_key_has_a_name() {
        assert_eq!([17, 5, 0x78].map(key_name), ["Ctrl", "Bouton côté 1", "F9"]);
        assert!((8..=222).all(|k| !key_name(k).is_empty()));
        assert_ne!(key_name(0x25), key_name(0x64), "the arrow is not the 4 of the numeric pad");
    }

    #[test]
    fn test_loop_keeps_only_the_words() {
        let shared = Shared::new(Settings::default());
        let mut take = Take::default();
        let mut speak = |say: &dyn Fn(usize) -> f32, from: usize, blocks: usize| {
            let mut heard = vec![];
            for b in from..from + blocks {
                let mut block: Vec<f32> = (0..480).map(|i| say(b * 480 + i)).collect();
                take.run(&mut block, &shared);
                heard.extend(block);
            }
            heard
        };
        // One second of silence, one of voice, then nothing.
        let say = |i: usize| if (48_000..96_000).contains(&i) { 0.3 * (i as f32 * 0.02).sin() } else { 0.0 };
        assert!(speak(&say, 0, 20).iter().all(|x| *x == 0.0) && shared.trial.load(Relaxed) == trial::OFF);
        shared.trial.store(trial::LISTENS, Relaxed);
        speak(&say, 0, 601);
        assert_eq!(shared.trial.load(Relaxed), trial::PLAYS);
        let loops = speak(&|_| 9.0, 0, 400);
        let heard = loops.iter().filter(|x| x.abs() > 0.1).count();
        assert!(loops.iter().all(|x| x.abs() < 0.31) && (0.45..0.65).contains(&(heard as f32 / loops.len() as f32)), "{heard}");
        // Listening again starts afresh, and silence is told.
        shared.trial.store(trial::LISTENS, Relaxed);
        speak(&|_| 0.0, 0, 50);
        shared.trial.store(trial::PLAYS, Relaxed);
        speak(&|_| 0.0, 0, 1);
        assert_eq!(shared.trial.load(Relaxed), trial::SILENT);
    }

    /// A tone too quiet to disturb, played by another program: only that program is heard.
    #[test]
    #[ignore = "needs sound devices, and plays a whisper of a tone"]
    fn live_one_program_is_shared() {
        let _ = wasapi::initialize_mta().ok();
        let file = std::env::temp_dir().join("velours-essai.wav");
        let tone: Vec<i16> = (0..48_000 * 4).map(|i| ((i as f32 * 0.0576).sin() * 100.0) as i16).collect();
        std::fs::write(&file, apps::wav(&tone)).unwrap();
        let play = format!("(New-Object Media.SoundPlayer '{}').PlaySync()", file.display());
        let [mut player, mut silent] = [&play, "Start-Sleep 5"].map(|what| std::process::Command::new("powershell").args(["-NoProfile", "-Command", what]).spawn().unwrap());
        let (mut one, mut other) = (PcSound::open(player.id()).unwrap(), PcSound::open(silent.id()).unwrap());
        let mut heard = [0f32; 2];
        for _ in 0..400 {
            std::thread::sleep(Duration::from_millis(10));
            for (p, heard) in [&mut one, &mut other].into_iter().zip(&mut heard) {
                p.fill().unwrap();
                (0..480).for_each(|_| *heard = heard.max(p.next()[0].abs()));
            }
        }
        player.wait().unwrap();
        silent.wait().unwrap();
        println!("SHARE that program {:.5}, the other {:.5}", heard[0], heard[1]);
        assert!((0.002..0.005).contains(&heard[0]) && heard[1] == 0.0);
    }

    /// Real devices: `cargo test live -- --ignored --nocapture`. Listens to levels, stores nothing.
    #[test]
    #[ignore = "needs a microphone and VB-CABLE, and plays a Windows ding"]
    fn live_sound_reaches_the_cable_without_gaps() {
        let _ = wasapi::initialize_mta().ok();
        let shared = Shared::new(Settings::default());
        std::thread::scope(|scope| {
            scope.spawn(|| run(&shared));
            let all = DeviceEnumerator::new().unwrap();
            let (id, _) = list(&all, Direction::Capture).unwrap().into_iter().find(|(_, n)| n.starts_with("CABLE Output") || n.starts_with(ears::MIC_NAME)).unwrap();
            let mut far_end = Source::open(all.get_device(&id).unwrap().get_iaudioclient().unwrap(), 1).unwrap();
            let mut listen = |what: &str, seconds: usize| {
                DROPOUTS.store(0, Relaxed);
                shared.peaks.iter().for_each(|p| p.store(0, Relaxed));
                let mut heard = 0f32;
                for _ in 0..seconds * 100 {
                    let _ = far_end.ready.wait_for_event(100);
                    far_end.read(|x| heard = heard.max(x.abs())).unwrap();
                }
                let sent = [VOICE, PC, VIRTUAL].map(|c| f32::from_bits(shared.peaks[c].load(Relaxed)));
                let (lost, error) = (DROPOUTS.load(Relaxed), shared.error.lock().unwrap().clone());
                println!("{what}: voice/PC/virtual {sent:.6?}, far end {heard:.6}, dropouts {lost}, error {error:?}");
                (sent, heard, lost, error)
            };
            listen("settling", 3);
            let (sent, _, lost, error) = listen("voice", 15);
            assert!(sent[0] > 0.0 && lost == 0 && error.is_none());

            shared.settings.lock().unwrap().mute = [true, false, false, false];
            let ding = "1..6 | % { (New-Object Media.SoundPlayer 'C:\\Windows\\Media\\Windows Ding.wav').PlaySync() }";
            let mut player = std::process::Command::new("powershell").args(["-NoProfile", "-Command", ding]).spawn().unwrap();
            shared.settings.lock().unwrap().share = vec!["powershell.exe".into()];
            scope.spawn(|| apps::run(&shared));
            let (sent, heard, _, error) = listen("shared program", 8);
            player.wait().unwrap();
            assert!(sent[1] > 0.001 && heard > 0.001 && error.is_none());

            // The voice stays muted, so nothing is played in the headset. Voicemeeter may hold it.
            shared.settings.lock().unwrap().monitor = true;
            listen("opening headset", 1);
            let (_, _, lost, error) = listen("with headset", 5);
            assert!(lost == 0 && shared.settings.lock().unwrap().monitor == error.is_none());
            shared.quit.store(true, Relaxed);
        });
    }
}
