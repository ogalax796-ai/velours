//! NVIDIA Studio Voice, on the graphics card. NVIDIA Broadcast does the work: it runs without a
//! window, this thread sets it up through its local gateway, and the voice is then taken from the
//! microphone it creates instead of the real one.
use crate::engine::{Res, Shared};
use crate::update::curl;
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

const MISSING: &str = "La Voix Studio demande NVIDIA Broadcast (gratuit) et une carte RTX 3060 ou mieux.";

fn exe() -> PathBuf {
    let programs = std::env::var_os("ProgramFiles").unwrap_or("C:\\Program Files".into());
    PathBuf::from(programs).join("NVIDIA Corporation\\NVIDIA Broadcast\\NVIDIA Broadcast.exe")
}

fn base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut bits, mut n) = (vec![], 0u32, 0);
    for c in text.trim().trim_end_matches('=').bytes() {
        bits = bits << 6 | ALPHABET.iter().position(|a| *a == c)? as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

/// The gateway changes port when its usual one is taken, and writes it down here.
fn port() -> Option<u64> {
    let file = PathBuf::from(std::env::var_os("APPDATA")?).join("nvidia-broadcast\\gateway.json");
    let record: Value = serde_json::from_slice(&base64(&std::fs::read_to_string(file).ok()?)?).ok()?;
    record["port"].as_u64()
}

/// Read from Broadcast's own file: its gateway says "off" for a few seconds after starting.
fn studio_voice_saved() -> bool {
    let read = || -> Option<Value> {
        let file = PathBuf::from(std::env::var_os("APPDATA")?).join("nvidia-broadcast\\AppSetting.json");
        serde_json::from_slice(&std::fs::read(file).ok()?).ok()
    };
    read().is_some_and(|v| v["AppStorage"]["MaxineEffects"]["MicrophoneEffects"]["studioVoice"]["enabled"] == true)
}

/// The answer is JSON, alone or as an event stream.
fn answer(body: &str) -> Option<Value> {
    let text = body.lines().find_map(|l| l.strip_prefix("data:")).unwrap_or(body);
    serde_json::from_str::<Value>(text).ok()?.get("result").cloned()
}

fn ask(method: &str, params: Value) -> Option<Value> {
    let mut call = curl(&format!("http://127.0.0.1:{}/gateway", port()?), "20")
        .args(["--noproxy", "*", "-H", "Content-Type: application/json"])
        .args(["-H", "Accept: application/json, text/event-stream", "--data-binary", "@-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    call.stdin.take()?.write_all(body.as_bytes()).ok()?;
    answer(&String::from_utf8(call.wait_with_output().ok()?.stdout).ok()?)
}
fn tool(name: &str, arguments: Value) -> Option<Value> {
    ask("tools/call", json!({ "name": name, "arguments": arguments }))?.get("structuredContent").cloned()
}
/// Another program could hold the port: only talk to Broadcast.
fn there() -> bool {
    let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "velours", "version": crate::update::VERSION } });
    ask("initialize", hello).is_some_and(|r| r["serverInfo"]["name"] == "nvidia-broadcast")
}
fn studio_voice(on: bool) -> bool {
    let effect = json!({ "effects": [{ "effectId": "studio_voice", "enabled": on }] });
    tool("set_effects", effect).is_some_and(|r| r["success"] == true)
}

/// What to undo when Studio Voice is switched off.
#[derive(Default)]
struct Session {
    /// Set when Velours started Broadcast itself.
    app: Option<Child>,
    mic: Option<String>,
    /// The user already had Studio Voice on in Broadcast: leave it on.
    was_on: bool,
}

impl Session {
    fn start(&mut self, shared: &Shared, mic: &str) -> Res<()> {
        let wanted = || shared.settings.lock().unwrap().nvidia && !shared.quit.load(Relaxed);
        // Tries until it works, the user changes their mind, or it has clearly failed.
        let until = |seconds: u64, step: &mut dyn FnMut() -> bool| {
            let start = Instant::now();
            while wanted() && start.elapsed().as_secs() < seconds {
                if step() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(400));
            }
            false
        };
        if !exe().exists() {
            return Err(MISSING.into());
        }
        self.was_on = studio_voice_saved();
        if !there() {
            if self.app.is_none() {
                // If it is already open, Windows hands this over to the open one.
                self.app = Some(Command::new(exe()).arg("--launch-hidden").stdout(Stdio::null()).stderr(Stdio::null()).spawn()?);
            }
            if !until(60, &mut there) {
                return Err("NVIDIA Broadcast ne répond pas. Il faut la version 2.3 ou plus récente.".into());
            }
        }
        until(20, &mut || {
            let list = tool("list_devices", json!({ "kind": "microphone" })).unwrap_or_default();
            let microphones = list["microphones"].as_array().cloned().unwrap_or_default();
            match microphones.iter().find(|m| m["id"] == mic) {
                Some(m) if m["active"] == true => true,
                Some(_) => tool("set_active_device", json!({ "kind": "microphone", "deviceId": mic })).is_some(),
                None => false,
            }
        });
        if !until(15, &mut || studio_voice(true)) {
            return Err("Ta carte graphique n'a pas pu lancer la Voix Studio (RTX 3060 ou mieux).".into());
        }
        let found = || shared.devices.lock().unwrap().inputs.iter().find(|(_, n)| n.contains("NVIDIA Broadcast")).map(|(id, _)| id.clone());
        until(15, &mut || {
            shared.rescan.store(true, Relaxed);
            found().is_some()
        });
        self.mic = Some(mic.into());
        *shared.nvidia_mic.lock().unwrap() = Some(found().ok_or("Le micro de NVIDIA Broadcast est introuvable.")?);
        Ok(())
    }

    fn stop(&mut self, shared: &Shared) {
        *shared.nvidia_mic.lock().unwrap() = None;
        if self.mic.take().is_some() && !self.was_on {
            studio_voice(false);
        }
        if let Some(mut app) = self.app.take() {
            let _ = app.kill();
            let _ = app.wait();
        }
    }
}

pub fn run(shared: &Shared) {
    let mut session = Session::default();
    while !shared.quit.load(Relaxed) {
        let (wanted, mic) = {
            let s = shared.settings.lock().unwrap();
            (s.nvidia, s.mic.clone())
        };
        let lost = session.mic.is_some() && shared.nvidia_mic.lock().unwrap().is_none();
        let problem = if wanted && lost {
            Some("NVIDIA Broadcast s'est fermé : Velours a repris ton micro normal.".into())
        } else if let Some(mic) = mic.filter(|m| wanted && session.mic.as_ref() != Some(m)) {
            shared.nvidia_error.lock().unwrap().take();
            session.start(shared, &mic).err().map(|e| e.to_string())
        } else {
            None
        };
        if problem.is_some() {
            shared.settings.lock().unwrap().nvidia = false;
            *shared.nvidia_error.lock().unwrap() = problem;
        }
        if !shared.settings.lock().unwrap().nvidia && (session.mic.is_some() || session.app.is_some()) {
            session.stop(shared);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    session.stop(shared);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_gateway_record_and_answers() {
        assert_eq!(base64("eyJwb3J0IjoxODEwMH0=").unwrap(), br#"{"port":18100}"#);
        assert_eq!(base64("pas du base64 !"), None);
        assert_eq!(answer(r#"{"result":{"success":true}}"#).unwrap()["success"], true);
        assert_eq!(answer("event: message\ndata: {\"result\":{\"success\":true}}\n").unwrap()["success"], true);
        assert!(answer("<html>").is_none() && answer(r#"{"error":{}}"#).is_none());
    }

    /// Everything is muted: nothing reaches the virtual microphone. Sound is only measured, in memory.
    #[test]
    #[ignore = "starts NVIDIA Broadcast; needs an RTX card and a microphone"]
    fn live_studio_voice() {
        use crate::engine::{self, Settings, Source};
        let _ = wasapi::initialize_mta().ok();
        let shared = Shared::new(Settings { nvidia: true, mute: [true; 4], ..Settings::default() });
        std::thread::scope(|scope| {
            scope.spawn(|| engine::run(&shared));
            scope.spawn(|| run(&shared));
            let start = Instant::now();
            while shared.nvidia_mic.lock().unwrap().is_none() && shared.nvidia_error.lock().unwrap().is_none() && start.elapsed().as_secs() < 80 {
                std::thread::sleep(Duration::from_millis(100));
            }
            println!("NV ready after {:.1} s, error {:?}", start.elapsed().as_secs_f32(), shared.nvidia_error.lock().unwrap());
            println!("NV was on before: {}", studio_voice_saved());
            let ids = (shared.settings.lock().unwrap().mic.clone().unwrap(), shared.nvidia_mic.lock().unwrap().clone());
            if let Some(made) = ids.1 {
                let all = wasapi::DeviceEnumerator::new().unwrap();
                let open = |id: &str| Source::open(all.get_device(id).unwrap().get_iaudioclient().unwrap(), 1).unwrap();
                let (mut real, mut made) = (open(&ids.0), open(&made));
                let (mut a, mut b) = (vec![], vec![]);
                let start = Instant::now();
                while start.elapsed().as_secs() < 14 {
                    std::thread::sleep(Duration::from_millis(5));
                    real.read(|x| a.push(x)).unwrap();
                    made.read(|x| b.push(x)).unwrap();
                }
                // Loudness every millisecond, lined up from the end: both streams stop together.
                let shape = |x: &[f32]| -> Vec<f32> {
                    let e: Vec<f32> = x.rchunks(48).map(|c| crate::dsp::db(c.iter().map(|v| v * v).sum::<f32>().sqrt()).max(-70.0)).collect();
                    let mean = e.iter().sum::<f32>() / e.len() as f32;
                    e.into_iter().map(|v| v - mean).collect()
                };
                let (a, b) = (shape(&a), shape(&b));
                let n = a.len().min(b.len()) - 600;
                let score = |lag: usize| {
                    let (x, y) = (&a[lag..lag + n], &b[..n]);
                    let dot = |p: &[f32], q: &[f32]| p.iter().zip(q).map(|(p, q)| p * q).sum::<f32>();
                    dot(x, y) / (dot(x, x) * dot(y, y)).sqrt()
                };
                let best = (0..600).max_by(|p, q| score(*p).total_cmp(&score(*q))).unwrap();
                let state = tool("get_broadcast_state", json!({})).unwrap();
                println!("NV still on 14 s later: {}", state["microphone"]["studio_voice"]);
                println!("NV delay {best} ms, likeness {:.2}, engine error {:?}", score(best), shared.error.lock().unwrap());
            }
            shared.settings.lock().unwrap().nvidia = false;
            std::thread::sleep(Duration::from_secs(3));
            println!("NV saved as on after leaving: {}", studio_voice_saved());
            println!("NV switched off, back to the real microphone: {}, error {:?}", shared.nvidia_mic.lock().unwrap().is_none(), shared.error.lock().unwrap());
            shared.quit.store(true, Relaxed);
        });
    }
}
