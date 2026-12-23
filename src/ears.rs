//! The sound of the PC, tuned before it reaches the headset.
//!
//! Windows plays into a virtual output nobody hears; this thread listens to it, applies the
//! effects and plays the result in the headset. While that lasts the virtual output is the
//! Windows default, so everything here makes sure the real one always comes back.
use crate::dsp::{EarChain, Frame};
use crate::engine::{Devices, Res, Shared, Sink, Source, is_virtual, list, on, real_time, settings_dir};
use std::mem::ManuallyDrop;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::Once;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use wasapi::{Device, DeviceEnumerator, Direction, Role};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{ERole, eCommunications, eConsole, eMultimedia};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, PCWSTR, PWSTR, w};

/// The interface behind the Windows sound settings. Microsoft does not document it, but it has
/// not changed since Windows 7. Only the last two methods are used; the others keep their position.
#[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows_core::IUnknown {
    unsafe fn get_mix_format(&self) -> HRESULT;
    unsafe fn get_device_format(&self) -> HRESULT;
    unsafe fn reset_device_format(&self) -> HRESULT;
    unsafe fn set_device_format(&self) -> HRESULT;
    unsafe fn get_processing_period(&self) -> HRESULT;
    unsafe fn set_processing_period(&self) -> HRESULT;
    unsafe fn get_share_mode(&self) -> HRESULT;
    unsafe fn set_share_mode(&self) -> HRESULT;
    unsafe fn get_property_value(&self) -> HRESULT;
    unsafe fn set_property_value(&self, id: PCWSTR, effects: BOOL, key: *const PROPERTYKEY, value: *const PROPVARIANT) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const ROLES: [(Role, ERole); 3] =
    [(Role::Console, eConsole), (Role::Multimedia, eMultimedia), (Role::Communications, eCommunications)];

fn set_default(id: &str, role: ERole) -> Res<()> {
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
        policy.set_default_endpoint(PCWSTR(HSTRING::from(id).as_ptr()), role).ok()?;
    }
    Ok(())
}

/// A virtual device of its own would need a driver signed by Microsoft. Windows can rename the
/// ones of VB-CABLE and Voicemeeter instead, as its own sound settings do.
pub const MIC_NAME: &str = "Velours Micro";
const HEADSET_NAME: &str = "Velours Casque";

/// The virtual devices still under their original name, with the one to give them.
pub fn to_rename(devices: &Devices, cable: &Option<String>) -> Vec<(String, &'static str)> {
    let starting = |list: &[(String, String)], start: &str| list.iter().find(|(_, n)| n.starts_with(start)).map(|(id, _)| id.clone());
    let borrowed = landing(&devices.outputs, cable).filter(|id| devices.outputs.iter().any(|(i, n)| i == id && !n.starts_with(HEADSET_NAME)));
    [
        (starting(&devices.inputs, "CABLE Output"), MIC_NAME),
        (starting(&devices.outputs, "CABLE Input"), MIC_NAME),
        (borrowed, HEADSET_NAME),
    ]
    .into_iter()
    .filter_map(|(id, name)| Some((id?, name)))
    .collect()
}

pub fn rename(devices: Vec<(String, &'static str)>) -> Res<()> {
    const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 };
    let _ = wasapi::initialize_mta().ok();
    for (id, name) in devices {
        let (id, name) = (HSTRING::from(id), HSTRING::from(name));
        // The ready-made conversion gives a BSTR, which Windows stores but cannot show as a name.
        // Never dropped: it only borrows `name`.
        let mut value = ManuallyDrop::new(PROPVARIANT::default());
        unsafe {
            let inner = &mut value.Anonymous.Anonymous;
            inner.vt = VT_LPWSTR;
            inner.Anonymous.pwszVal = PWSTR(name.as_ptr().cast_mut());
            let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            policy.set_property_value(PCWSTR(id.as_ptr()), false.into(), &NAME, &*value).ok()?;
        }
    }
    Ok(())
}

/// Who redirected the sound, where to, and the three outputs to put back.
fn note_path() -> PathBuf {
    settings_dir().join("sortie-d-origine.txt")
}
fn current(all: &DeviceEnumerator, role: Role) -> String {
    all.get_default_device_for_role(Direction::Render, role).and_then(|d| d.get_id()).unwrap_or_default()
}

fn redirect(all: &DeviceEnumerator, landing: &str) -> Res<()> {
    let before = ROLES.map(|(role, _)| current(all, role));
    // Written before anything changes: a crash at any later point can be undone.
    std::fs::create_dir_all(settings_dir())?;
    std::fs::write(note_path(), format!("{}\n{landing}\n{}", std::process::id(), before.join("\n")))?;
    guard();
    for (_, role) in ROLES {
        set_default(landing, role)?;
    }
    Ok(())
}

/// Puts the outputs back. With `owner`, only if that process made the change.
pub fn restore(owner: Option<u32>) {
    let Ok(note) = std::fs::read_to_string(note_path()) else { return };
    let mut lines = note.lines();
    if owner.is_some() && lines.next().and_then(|l| l.parse().ok()) != owner {
        return;
    } else if owner.is_none() {
        lines.next();
    }
    let landing = lines.next().unwrap_or_default();
    if let Ok(all) = DeviceEnumerator::new() {
        for ((role, e), before) in ROLES.into_iter().zip(lines) {
            // Leave it alone if the user has chosen another output in the meantime.
            if current(&all, role) == landing && !before.is_empty() && before != landing {
                let _ = set_default(before, e);
            }
        }
    }
    let _ = std::fs::remove_file(note_path());
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_ONCE, w!("Velours")) };
}

const RUN_ONCE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce");

/// Two safety nets, because a PC without sound is worse than one without effects: a second
/// process waits for this one to die, and Windows runs the repair if the PC was switched off.
fn guard() {
    static WATCHER: Once = Once::new();
    let Ok(exe) = std::env::current_exe() else { return };
    if cfg!(test) {
        return;
    }
    let repair = HSTRING::from(format!("\"{}\" --retablir", exe.display()));
    unsafe {
        let bytes = (repair.len() as u32 + 1) * 2;
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN_ONCE, w!("Velours"), REG_SZ.0, Some(repair.as_ptr().cast()), bytes);
    }
    WATCHER.call_once(|| {
        const NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new(exe)
            .args(["--garde", &std::process::id().to_string()])
            .creation_flags(NO_WINDOW)
            .spawn();
    });
}

/// A virtual output to borrow. Not the one that carries the voice: friends would hear the PC.
fn landing(outputs: &[(String, String)], cable: &Option<String>) -> Option<String> {
    outputs
        .iter()
        .find(|(id, name)| name.contains("VB-Audio") && !name.starts_with("CABLE In") && Some(id) != cable.as_ref())
        .map(|(id, _)| id.clone())
}

pub fn run(shared: &Shared) {
    let _ = wasapi::initialize_mta().ok();
    let _priority = real_time();
    while !shared.quit.load(Relaxed) {
        let ear = shared.settings.lock().unwrap().ear;
        // Pictures of the window must not move the user's sound.
        if ear.on && !cfg!(feature = "capture") && let Err(e) = session(shared) {
            restore(None);
            *shared.ear_error.lock().unwrap() = Some(e.to_string());
            std::thread::sleep(Duration::from_millis(1000));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

struct Volume(IAudioEndpointVolume);

impl Volume {
    fn of(device: &Device) -> Res<Self> {
        Ok(Volume(unsafe { device.as_immdevice().Activate(CLSCTX_ALL, None)? }))
    }
    fn get(&self) -> Res<(f32, bool)> {
        unsafe { Ok((self.0.GetMasterVolumeLevelScalar()?, self.0.GetMute()?.as_bool())) }
    }
    fn set(&self, (level, mute): (f32, bool)) -> Res<()> {
        unsafe {
            self.0.SetMasterVolumeLevelScalar(level, std::ptr::null())?;
            self.0.SetMute(mute, std::ptr::null())?;
        }
        Ok(())
    }
}

/// Runs until it is switched off, a device changes or fails, or the app closes.
fn session(shared: &Shared) -> Res<()> {
    let all = DeviceEnumerator::new()?;
    let chosen = || {
        let s = shared.settings.lock().unwrap();
        (s.headset.clone(), s.cable.clone())
    };
    let opened = chosen();
    let Some(headset) = opened.0.clone() else {
        // The other thread is still looking for it.
        return Ok(());
    };
    let outputs = list(&all, Direction::Render)?;
    let Some(landing) = landing(&outputs, &opened.1) else {
        shared.settings.lock().unwrap().ear.on = false;
        return Err("Pour régler le casque, installe aussi Voicemeeter (gratuit) : Velours emprunte sa sortie.".into());
    };
    if outputs.iter().any(|(id, name)| *id == headset && is_virtual(name)) {
        shared.settings.lock().unwrap().ear.on = false;
        return Err("Choisis ton vrai casque dans la liste « Casque » avant d'activer ses réglages.".into());
    }
    let (headset, tap) = (all.get_device(&headset)?, all.get_device(&landing)?);
    let mut out = on(&headset, Sink::open(&headset))?;
    let mut pc = on(&tap, tap.get_iaudioclient().map_err(Into::into).and_then(|c| Source::open(c, 2)))?;

    // The Windows volume keys now move the virtual output: keep both volumes equal.
    let (real, virt) = (Volume::of(&headset)?, Volume::of(&tap)?);
    let mut last = real.get()?;
    virt.set(last)?;

    // The live test listens beside the user's own sound instead of taking it over.
    if !cfg!(test) {
        redirect(&all, &landing)?;
    }
    *shared.ear_error.lock().unwrap() = None;
    let mut chain = EarChain::new(shared.settings.lock().unwrap().ear);
    let (mut block, mut tick): (Vec<Frame>, u32) = (vec![], 0);
    let result = loop {
        if shared.quit.load(Relaxed) {
            break Ok(());
        }
        let ear = shared.settings.lock().unwrap().ear;
        if !ear.on || chosen() != opened {
            break Ok(());
        }
        let mut step = || -> Res<()> {
            let playing = pc.ready.wait_for_event(100).is_ok();
            tick += 1;
            if tick % 8 == 0 || !playing {
                let (r, v) = (real.get()?, virt.get()?);
                if v != last {
                    real.set(v)?;
                    last = v;
                } else if r != last {
                    virt.set(r)?;
                    last = r;
                }
            }
            if !playing {
                out.rest();
                return Ok(());
            }
            let mut left = None;
            block.clear();
            pc.read(|x| match left.take() {
                None => left = Some(x),
                Some(l) => block.push([l, x]),
            })?;
            chain.set(ear);
            chain.run(&mut block);
            if !block.is_empty() {
                out.write(&block)?;
            }
            Ok(())
        };
        if let Err(e) = step() {
            break on(&headset, Err(e));
        }
    };
    restore(None);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{EAR_PRESETS, Ear};
    use crate::engine::Settings;

    #[test]
    fn borrows_an_output_that_does_not_reach_the_microphone() {
        let named = |names: &[&str]| names.iter().map(|n| (n.to_string(), n.to_string())).collect::<Vec<_>>();
        let cable = Some("CABLE Input (VB-Audio Virtual Cable)".to_string());
        let mut outputs = named(&["CABLE Input (VB-Audio Virtual Cable)", "CABLE In 16ch (VB-Audio Virtual Cable)", "Casque (Demo)"]);
        assert_eq!(landing(&outputs, &cable), None);
        outputs.extend(named(&["Voicemeeter Input (VB-Audio Voicemeeter VAIO)"]));
        assert!(landing(&outputs, &cable).unwrap().starts_with("Voicemeeter Input"));
    }

    #[test]
    fn renames_only_the_devices_velours_uses_and_only_once() {
        let named = |names: &[&str]| names.iter().map(|n| (n.to_string(), n.to_string())).collect::<Vec<_>>();
        let before = Devices {
            inputs: named(&["Microphone (Demo)", "CABLE Output (VB-Audio Virtual Cable)", "Voicemeeter Out B1 (VB-Audio Voicemeeter VAIO)"]),
            outputs: named(&["CABLE In 16ch (VB-Audio Virtual Cable)", "CABLE Input (VB-Audio Virtual Cable)", "Voicemeeter Input (VB-Audio Voicemeeter VAIO)", "Casque (Demo)"]),
            stray_default: None,
        };
        let cable = Some("CABLE Input (VB-Audio Virtual Cable)".to_string());
        let found: Vec<_> = to_rename(&before, &cable).into_iter().map(|(id, n)| (id.split(" (").next().unwrap().to_string(), n)).collect();
        assert_eq!(found, [("CABLE Output".into(), MIC_NAME), ("CABLE Input".into(), MIC_NAME), ("Voicemeeter Input".into(), HEADSET_NAME)]);

        let after = Devices {
            inputs: named(&["Velours Micro (VB-Audio Virtual Cable)"]),
            outputs: named(&["CABLE In 16ch (VB-Audio Virtual Cable)", "Velours Micro (VB-Audio Virtual Cable)", "Velours Casque (VB-Audio Voicemeeter VAIO)"]),
            stray_default: None,
        };
        let cable = Some("Velours Micro (VB-Audio Virtual Cable)".to_string());
        assert_eq!(to_rename(&after, &cable), []);
        assert!(landing(&after.outputs, &cable).unwrap().starts_with(HEADSET_NAME));
        assert_eq!(to_rename(&Devices { inputs: vec![], outputs: named(&["Casque (Demo)"]), stray_default: None }, &None), []);
    }

    /// Does what the button does, on the real devices.
    #[test]
    #[ignore = "renames the virtual devices of this PC"]
    fn live_rename() {
        let _ = wasapi::initialize_mta().ok();
        let all = DeviceEnumerator::new().unwrap();
        let look = || Devices { inputs: list(&all, Direction::Capture).unwrap(), outputs: list(&all, Direction::Render).unwrap(), stray_default: None };
        let cable = |d: &Devices| d.outputs.iter().find(|(_, n)| n.starts_with("CABLE Input") || n.starts_with(MIC_NAME)).map(|(id, _)| id.clone());
        let devices = look();
        let todo = to_rename(&devices, &cable(&devices));
        println!("RENAME {todo:?}: {:?}", rename(todo.clone()).map_err(|e| e.to_string()));
        std::thread::sleep(std::time::Duration::from_secs(1));
        let devices = look();
        for (id, name) in todo {
            let shown = devices.inputs.iter().chain(&devices.outputs).find(|(i, _)| *i == id).unwrap().1.clone();
            println!("RENAME now: {shown}");
            assert!(shown.starts_with(name) && is_virtual(&shown));
        }
    }

    #[test]
    #[ignore = "needs sound devices; changes nothing"]
    fn live_where_things_stand() {
        let _ = wasapi::initialize_mta().ok();
        let all = DeviceEnumerator::new().unwrap();
        for (role, _) in ROLES {
            let d = all.get_device(&current(&all, role)).unwrap();
            println!("EAR {role}: {} at {:?}", d.get_friendlyname().unwrap(), Volume::of(&d).unwrap().get().unwrap());
        }
        println!("EAR note left behind: {}", note_path().exists());
    }

    /// Asks Windows for the outputs it already has, so that nothing audible changes.
    #[test]
    #[ignore = "needs sound devices"]
    fn live_outputs_are_put_back() {
        let _ = wasapi::initialize_mta().ok();
        let all = DeviceEnumerator::new().unwrap();
        let before = ROLES.map(|(r, _)| current(&all, r));
        redirect(&all, &before[0]).unwrap();
        restore(Some(1));
        assert!(note_path().exists(), "another process must not undo it");
        restore(Some(std::process::id()));
        assert!(!note_path().exists());
        assert_eq!(current(&all, Role::Console), before[0]);
        set_default(&before[2], eCommunications).unwrap();
    }

    /// A quiet tone on the left only, into the virtual output. Widening makes it appear on the right,
    /// so whatever this process plays on the right has gone through the headset chain.
    #[test]
    #[ignore = "needs a headset and Voicemeeter's virtual output"]
    fn live_pc_sound_is_tuned_on_its_way_to_the_headset() {
        let _ = wasapi::initialize_mta().ok();
        let all = DeviceEnumerator::new().unwrap();
        let headset = current(&all, Role::Console);
        let wide = Ear { width: 1.0, ..EAR_PRESETS[0].1 };
        let outputs = list(&all, Direction::Render).unwrap();
        let landing = all.get_device(&landing(&outputs, &None).unwrap()).unwrap();
        let shared = Shared::new(Settings { headset: Some(headset), ear: wide, ..Settings::default() });
        std::thread::scope(|scope| {
            scope.spawn(|| run(&shared));
            std::thread::sleep(Duration::from_millis(800));
            let mut tone = Sink::open(&landing).unwrap();
            let mut ours = Source::open(wasapi::AudioClient::new_application_loopback_client(std::process::id(), true).unwrap(), 2).unwrap();
            let mut phase = 0f32;
            let mut play = |what: &str| {
                let (mut power, mut n, mut zeros, mut gaps, mut i) = (0f32, 0, 0, 0, 0u32);
                for round in 0..300 {
                    let _ = ours.ready.wait_for_event(20);
                    let mut fresh = 0;
                    ours.read(|x| {
                        fresh += 1;
                        i += 1;
                        if round > 80 && i % 2 == 0 {
                            power += x * x;
                            n += 1;
                            zeros = if x.abs() < 1e-7 { zeros + 1 } else { 0 };
                            gaps += (zeros == 48) as i32;
                        }
                    }).unwrap();
                    let block: Vec<Frame> = (0..fresh / 2).map(|_| { phase = (phase + 0.0105) % std::f32::consts::TAU; [phase.sin() * 0.01, 0.0] }).collect();
                    tone.write(if block.is_empty() { &[[0.0; 2]; 480] } else { &block }).unwrap();
                }
                let level = (power / n as f32).sqrt() * std::f32::consts::SQRT_2;
                println!("EAR {what}: right side {level:.5}, gaps {gaps}, error {:?}", shared.ear_error.lock().unwrap());
                (level, gaps)
            };
            let flat = play("neutral");
            shared.settings.lock().unwrap().ear = Ear { bass: 1.0, ..wide };
            let bass = play("bass at full");
            shared.quit.store(true, Relaxed);
            assert!((0.0035..0.0065).contains(&flat.0) && bass.0 > flat.0 * 1.5);
            assert!(flat.1 == 0 && bass.1 == 0, "the sound has holes");
        });
    }
}
