//! The sound itself: one thread, woken by the microphone every 10 ms.
//!
//! microphone -> voice effects --+--> virtual microphone (Discord, OBS)
//! PC sound (optional) ----------+
//! voice, when "M'entendre" is on ---> headset
use crate::bridge::MIC;
use crate::direct::{self, Link};
use crate::dsp::{Chain, Drift, Ear, Frame, Limiter, Voice};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use crate::ears;
use crate::fx::{Fx, FxChain, Place};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;
use wasapi::{
    AudioCaptureClient, AudioClient, AudioMeterInformation, AudioRenderClient, Device, DeviceEnumerator, Direction,
    Handle, SampleType, StreamMode, WaveFormat,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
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
    pub voice: Voice,
    pub ear: Ear,
    /// The sound of the PC all around instead of inside the head.
    pub cinema: bool,
    pub fx: Fx,
    pub place: Place,
    /// NVIDIA Studio Voice, on the graphics card.
    pub nvidia: bool,
    /// Whether the user knows that closing the window leaves the app running.
    pub tray_told: bool,
    /// 1.0 is unchanged. The headset entry mirrors the Windows volume of that device.
    pub volume: [f32; 4],
    pub mute: [bool; 4],
    pub monitor: bool,
    pub mic: Option<String>,
    pub headset: Option<String>,
    pub cable: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            voice: Voice::default(),
            ear: Ear::default(),
            cinema: false,
            fx: Fx::default(),
            place: Place::default(),
            nvidia: false,
            tray_told: false,
            volume: [1.0; 4],
            // PC sound starts muted: on a call, friends would hear themselves back.
            mute: [false, true, false, false],
            monitor: false,
            mic: None,
            headset: None,
            cable: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct Devices {
    pub inputs: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
    /// Where Windows plays the PC sound when it is not the chosen headset.
    pub stray_default: Option<String>,
}

pub struct Shared {
    pub settings: Mutex<Settings>,
    pub devices: Mutex<Devices>,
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
            sample(f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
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

/// PC sound, buffered to follow the microphone's clock.
struct PcSound {
    source: Source,
    drift: Drift,
    fifo: VecDeque<Frame>,
    flowing: bool,
}

impl PcSound {
    const TARGET: f32 = 960.0;

    fn open() -> Res<Self> {
        // Everything the PC plays except this app, so the voice is never sent twice.
        let client = AudioClient::new_application_loopback_client(std::process::id(), false)?;
        Ok(PcSound { source: Source::open(client, 2)?, drift: Drift::default(), fifo: VecDeque::new(), flowing: false })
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
    block.iter().flatten().fold(0.0, |m, x| m.max(x.abs()))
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
    let (mut monitor, mut pc): (Option<Sink>, Option<PcSound>) = (None, None);

    let no_cable = (cable.is_none() && link.is_none()).then(|| "Tes effets ne sont pas encore dans ton micro : tes amis entendent ta voix normale.".into());
    shared.error.lock().unwrap().clone_from(&no_cable);

    let mut chain = Chain::new(shared.settings.lock().unwrap().voice);
    let mut fx = {
        let s = shared.settings.lock().unwrap();
        FxChain::new(s.fx, s.place)
    };
    let mut limiter = Limiter::new();
    let (mut voice, mut mix): (Vec<f32>, Vec<Frame>) = (vec![], vec![]);
    // Volumes glide to their new value over a block, otherwise moving a fader crackles.
    let mut level = [0.0f32; 4];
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
        chain.set(s.voice);
        chain.run(&mut voice);
        fx.set(s.fx, s.place);
        fx.run(&mut voice);
        shared.auto_tone.iter().zip(chain.tone_db).for_each(|(seen, db)| seen.store(db.to_bits(), Relaxed));

        let from = level;
        for ch in [VOICE, PC, VIRTUAL] {
            level[ch] = if s.mute[ch] { 0.0 } else { s.volume[ch] * s.volume[ch] };
        }
        let n = voice.len() as f32;
        let glide = |ch: usize, i: usize| from[ch] + (level[ch] - from[ch]) * (i as f32 / n);
        voice.iter_mut().enumerate().for_each(|(i, x)| *x *= glide(VOICE, i));
        shared.peak(VOICE, voice.iter().fold(0.0, |m, x| m.max(x.abs())));

        // Streams that are not needed are closed, not just silenced: that is the CPU saved.
        // If one cannot open, it is switched back off and the voice carries on.
        if s.monitor != monitor.is_some() {
            let opened = headset.as_ref().filter(|_| s.monitor).map(|d| on(d, Sink::open(d))).transpose();
            *shared.error.lock().unwrap() = opened.as_ref().err().map(|e| e.to_string()).or(no_cable.clone());
            monitor = opened.unwrap_or(None);
            shared.settings.lock().unwrap().monitor = monitor.is_some();
        }
        if let Some(out) = &mut monitor {
            mix.clear();
            mix.extend(voice.iter().map(|x| [x.clamp(-1.0, 1.0); 2]));
            out.write(&mix)?;
        }

        if s.mute[PC] == pc.is_some() {
            let opened = if s.mute[PC] { Ok(None) } else { PcSound::open().map(Some) };
            *shared.error.lock().unwrap() = opened.as_ref().err().map(|e| format!("Son du PC : {}", explain(&**e))).or(no_cable.clone());
            pc = opened.unwrap_or(None);
            shared.settings.lock().unwrap().mute[PC] = pc.is_none();
        }
        mix.clear();
        if let Some(pc) = &mut pc {
            pc.fill()?;
            mix.extend((0..voice.len()).map(|i| pc.next().map(|x| x * glide(PC, i))));
            shared.peak(PC, peak_of(&mix));
            mix.iter_mut().zip(&voice).for_each(|(f, v)| *f = f.map(|x| x + v));
        } else {
            mix.extend(voice.iter().map(|x| [*x; 2]));
        }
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
        let s: Settings = serde_json::from_str(r#"{"volume":[0.5,1,1,1]}"#).unwrap();
        assert_eq!((s.volume[VOICE], s.mute[PC]), (0.5, true));
    }

    /// Real devices: `cargo test live -- --ignored --nocapture`. Listens to levels, stores nothing.
    #[test]
    #[ignore = "needs a microphone and VB-CABLE, and plays a Windows ding"]
    fn live_sound_reaches_the_cable_without_gaps() {
        let _ = wasapi::initialize_mta().ok();
        let voice = Voice { pitch: -2.0, ..Voice::default() };
        let shared = Shared::new(Settings { voice, ..Settings::default() });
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
            listen("opening PC sound", 1);
            let ding = "(New-Object Media.SoundPlayer 'C:\\Windows\\Media\\Windows Ding.wav').PlaySync()";
            let mut player = std::process::Command::new("powershell").args(["-NoProfile", "-Command", ding]).spawn().unwrap();
            let (sent, heard, _, error) = listen("PC sound", 5);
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
