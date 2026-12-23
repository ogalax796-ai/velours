#![windows_subsystem = "windows"]
mod actor;
mod apps;
mod bridge;
mod clean;
mod direct;
mod dsp;
mod ears;
mod engine;
mod faces;
mod fx;
mod headset;
mod look;
mod morph;
mod nvidia;
mod pages;
mod scopes;
#[cfg(test)]
mod tests;
mod tray;
mod update;
mod voice;

use eframe::egui::*;
use engine::{HEADSET, Settings, Shared, VIRTUAL, VOICE, trial};
use fx::CHARACTERS;
use headset::EAR_PRESETS;
use look::{AMBER, BLUE, CORAL, FAINT, GREEN, GROUND, INK, Icon, RAIL, RED, ROSE, SOFT, TEAL, bold, digits, glide, glide_on, mix, settle, spring, still, text, veil};
use scopes::{Spectrum, Wave};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use voice::PRESETS;

/// The window is drawn for this size. Another one only changes the zoom and the room around.
const SIZE: Vec2 = vec2(1240.0, 776.0);
const RAIL_WIDTH: f32 = 212.0;
const BAR: f32 = 78.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Mixer,
    Mic,
    Voice,
    Fx,
    Ear,
    Settings,
}
const PAGES: [Page; 6] = [Page::Mixer, Page::Mic, Page::Voice, Page::Fx, Page::Ear, Page::Settings];

impl Page {
    /// Name, icon, colour, and place in the rail.
    fn look(self) -> (&'static str, Icon, Color32, f32) {
        match self {
            Page::Mixer => ("Mixeur", Icon::Mixer, mix(ROSE, BLUE, 0.55), 72.0),
            Page::Mic => ("Micro", Icon::Mic, CORAL, 150.0),
            Page::Voice => ("Voix", Icon::Face, ROSE, 208.0),
            Page::Fx => ("Effets", Icon::Knob, AMBER, 266.0),
            Page::Ear => ("Casque", Icon::Headphones, TEAL, 414.0),
            Page::Settings => ("Réglages", Icon::Gear, SOFT, SIZE.y - BAR - 112.0),
        }
    }
}

/// Two copies would send the voice twice to the same virtual microphone.
/// A trial build may run beside the real one.
fn instance() -> &'static str {
    if option_env!("VELOURS_SOURCE").is_some() { "Velours-essai" } else { "Velours-mixeur" }
}

fn settings_path() -> PathBuf {
    engine::settings_dir().join("reglages.json")
}

/// A level that jumps up and falls slowly, and the highest point it has just reached.
#[derive(Clone, Copy, Default)]
struct Level {
    now: f32,
    peak: f32,
    since: f32,
}
impl Level {
    fn hear(&mut self, loudest: f32, passed: f32) {
        let loud = ((dsp::db(loudest) + 54.0) / 54.0).clamp(0.0, 1.0);
        self.now = loud.max(self.now - 1.3 * passed);
        self.since += passed;
        if self.now >= self.peak {
            (self.peak, self.since) = (self.now, 0.0);
        } else if self.since > 0.9 {
            self.peak = (self.peak - 0.7 * passed).max(self.now);
        }
    }
}

struct App {
    shared: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
    update: update::Shared,
    saved: (Instant, String),
    drawn: Instant,
    frames: u32,
    page: Page,
    /// Seconds since this page was opened: its parts arrive one after the other, from below (1) or
    /// from above (-1).
    open: f32,
    way: f32,
    /// Seconds since the window appeared.
    born: f32,
    /// Runs as long as the drawings move.
    clock: f32,
    /// The same for each effect, which only moves when it is on or under the mouse.
    turns: [f32; 12],
    /// Something on this page moves by itself, even in silence.
    lively: bool,
    bar: Color32,
    levels: [Level; 4],
    programs: HashMap<String, Level>,
    /// Their icons, and the colour these are known by.
    pictures: HashMap<String, Option<(TextureHandle, Color32)>>,
    spectra: [Spectrum; 2],
    /// The tone curves on screen, on their way to the real ones.
    curves: [Vec<f32>; 2],
    wave: Wave,
    /// How far the face opens its mouth.
    mouth: f32,
    /// The character on stage, and since when.
    shown: (u8, f32),
    /// The faces that do nothing, and where they were drawn.
    asleep: HashMap<u8, ([f32; 4], Arc<Mesh>)>,
    /// Seconds spent speaking with the microphone cut, and seconds left to say it.
    unheard: [f32; 2],
    /// The keys pressed so far for the new shortcut.
    catching: Option<Vec<u8>>,
    /// The effects are in the microphone, in the headset. Looked at now and then.
    ready: [bool; 2],
    /// Velours starts with Windows.
    starts: bool,
    looked: Option<Instant>,
    /// The window is about to hide: this picture is still seen.
    last: bool,
    /// The window has not been seen yet: it only appears once it is drawn.
    cloaked: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext, shared: Arc<Shared>, discreet: bool) -> Self {
        look::dress(&cc.egui_ctx);
        let mut app = App::idle(shared);
        if cfg!(feature = "capture") {
            app.pose(&cc.egui_ctx);
            return app;
        }
        {
            // NVIDIA's voice cannot go in the real microphone: the effects that sit there come first.
            let mut s = app.shared.settings.lock().unwrap();
            s.nvidia &= !s.mic.as_ref().is_some_and(|id| direct::ready(id));
        }
        app.threads = [engine::run, ears::run, nvidia::run, apps::run]
            .into_iter()
            .map(|run| {
                let shared = app.shared.clone();
                std::thread::spawn(move || run(&shared))
            })
            .collect();
        update::check(app.update.clone(), false);
        tray::start(&cc.egui_ctx);
        look::cloak(true);
        app.cloaked = true;
        // Started with Windows: it stays out of sight until it is asked for.
        if discreet {
            app.hide(&cc.egui_ctx);
        }
        app
    }

    fn idle(shared: Arc<Shared>) -> Self {
        App {
            shared,
            threads: vec![],
            update: update::Shared::default(),
            saved: (Instant::now(), String::new()),
            drawn: Instant::now(),
            frames: 0,
            page: Page::Mixer,
            open: 0.0,
            way: 1.0,
            born: 0.0,
            clock: 0.0,
            turns: [1.3; 12],
            lively: false,
            bar: Color32::TRANSPARENT,
            levels: Default::default(),
            programs: HashMap::new(),
            pictures: HashMap::new(),
            spectra: [Spectrum::new(), Spectrum::new()],
            curves: Default::default(),
            wave: Wave::default(),
            mouth: 0.0,
            shown: (0, 9.0),
            asleep: HashMap::new(),
            unheard: [0.0; 2],
            catching: None,
            ready: [false; 2],
            starts: false,
            looked: None,
            last: false,
            cloaked: false,
        }
    }

    /// Dev only: the interface alone, with a pretend sound, to take pictures of it.
    fn pose(&mut self, ctx: &Context) {
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        self.page = PAGES.into_iter().find(|p| p.look().0 == var("VELOURS_PAGE")).unwrap_or(Page::Mixer);
        if var("VELOURS_FIXE") == "1" {
            ctx.global_style_mut(|s| s.animation_time = 0.0);
        }
        self.clock = var("VELOURS_HEURE").parse().unwrap_or(1.3);
        let new = var("VELOURS_NEUF") == "1";
        self.ready = [!new; 2];
        *self.shared.devices.lock().unwrap() = engine::Devices {
            inputs: vec![("a".into(), "Microphone (NEEWER CM20)".into())],
            outputs: vec![("b".into(), "Casque (HyperX Cloud III)".into())],
            ..Default::default()
        };
        let mut s = self.shared.settings.lock().unwrap();
        (s.mic, s.headset) = (Some("a".into()), Some("b".into()));
        s.volume = [1.1, 0.8, 0.72, 1.0];
        s.voice = PRESETS[1].1;
        s.ear = EAR_PRESETS[8].1;
        s.fx = CHARACTERS[var("VELOURS_QUI").parse::<usize>().unwrap_or(19)].1;
        s.rack = fx::RACKS[var("VELOURS_EFFETS").parse::<usize>().unwrap_or(5)].1;
        s.mute[VOICE] = var("VELOURS_MUET") == "1";
        s.share = vec!["Spotify.exe".into()];
        s.hotkey = vec![17, 0x4D];
        if var("VELOURS_PERSO") == "1" {
            s.voice.bass = 0.8;
            s.ear.bass = 0.9;
            s.fx.pitch = -8.0;
            s.rack.0[4].on = true;
            s.mine.voice = vec![("Perso 1".into(), PRESETS[2].1)];
            s.mine.ear = vec![("Perso 1".into(), EAR_PRESETS[2].1)];
            s.mine.fx = vec![("Perso 1".into(), CHARACTERS[3].1)];
        }
        drop(s);
        let words = var("VELOURS_ERREUR");
        *self.shared.error.lock().unwrap() = (!words.is_empty()).then_some(words);
        if let Some(state) = var("VELOURS_ESSAI").parse().ok().filter(|t| *t > 0) {
            self.shared.trial.store(state, Relaxed);
            self.shared.trial_at.store(0.45f32.to_bits(), Relaxed);
        }
        if var("VELOURS_MAJ") == "1" {
            *self.update.lock().unwrap() = update::State::Available("9.9.9".into());
        }
        let app = |exe: &str, name: &str, volume: f32, tint: [u8; 3]| {
            let round = |i: usize| (((i % 64) as f32 - 31.5).hypot((i / 64) as f32 - 31.5) < 31.0) as u8;
            let pixels = (0..64 * 64).flat_map(|i| [tint[0] * round(i), tint[1] * round(i), tint[2] * round(i), 255 * round(i)]).collect();
            apps::App { exe: exe.into(), name: name.into(), pids: vec![], icon: Some(Arc::new(apps::Icon { size: 64, pixels })), volume, mute: false, level: 0.0 }
        };
        if !new {
            *self.shared.apps.lock().unwrap() = vec![
                app("Spotify.exe", "Spotify", 0.6, [30, 215, 96]),
                app("Discord.exe", "Discord", 0.9, [88, 101, 242]),
                app("VALORANT.exe", "VALORANT", 0.75, [255, 70, 85]),
                app("chrome.exe", "Google Chrome", 1.0, [251, 188, 5]),
            ];
        }
        self.shared.linked.iter().for_each(|l| l.store(!new, Relaxed));
        self.shared.watched.store(true, Relaxed);
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            // A voice made of its harmonics, and the noise of a room under it.
            let (mut turns, mut hiss, mut seed) = ([0f32; 40], 0f32, 7u32);
            let mut dice = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                seed as f32 / u32::MAX as f32 * 2.0 - 1.0
            };
            for i in 0.. {
                let t = i as f32 * 0.01;
                let word = ((t * 2.3).sin() * 0.5 + 0.5) * ((t * 7.1).sin() * 0.35 + 0.65);
                let mut voice: Vec<f32> = (0..480)
                    .map(|_| {
                        let sum = |(h, turn): (usize, &mut f32)| {
                            let hz = (h + 1) as f32 * (118.0 + 14.0 * (t * 1.7).sin());
                            *turn = (*turn + hz / 48_000.0).fract();
                            let near = |formant: f32, wide: f32| (-((hz - formant) / wide).powi(2)).exp();
                            (*turn * std::f32::consts::TAU).sin() * (near(420.0, 260.0) + 0.5 * near(1500.0, 420.0) + 0.3 * near(2700.0, 500.0)) * 0.11
                        };
                        turns.iter_mut().enumerate().map(sum).sum::<f32>() * word
                    })
                    .collect();
                let mut dirty = voice.clone();
                dirty.iter_mut().for_each(|x| {
                    hiss += (dice() - hiss) * 0.12;
                    *x += hiss * 0.05 + dice() * 0.002;
                });
                voice.iter_mut().for_each(|x| *x += dice() * 0.0004);
                shared.tap(bridge::MIC, engine::loudest(&dirty), [&dirty, &voice]);
                shared.tap(bridge::HEADSET, engine::loudest(&dirty), [&dirty, &dirty]);
                for (n, peak) in shared.peaks.iter().enumerate() {
                    peak.fetch_max((word * [0.4, 0.2, 0.5, 0.45][n]).to_bits(), Relaxed);
                }
                shared.apps.lock().unwrap().iter_mut().enumerate().for_each(|(n, a)| a.level = 0.05 + 0.5 * ((t * (1.3 + n as f32)).sin() * 0.5 + 0.5) * word);
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        // The first picture already has some sound in it.
        for _ in 0..110 {
            std::thread::sleep(Duration::from_millis(30));
            self.listen(0.03);
        }
    }

    fn hide(&mut self, ctx: &Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        tray::hide(ctx, true);
        self.last = true;
    }

    /// Saved as you go: Windows does not wait for the app when the PC is switched off.
    fn save(&mut self, now: bool) {
        if !now && self.saved.0.elapsed() < Duration::from_secs(2) {
            return;
        }
        let words = serde_json::to_string_pretty(&*self.shared.settings.lock().unwrap()).unwrap();
        if words != self.saved.1 && !cfg!(any(test, feature = "capture")) {
            let _ = std::fs::create_dir_all(engine::settings_dir());
            // In one go: a power cut in the middle would lose the user's own styles.
            let new = settings_path().with_extension("nouveau");
            let _ = std::fs::write(&new, &words).and_then(|()| std::fs::rename(&new, settings_path()));
        }
        self.saved = (Instant::now(), words);
    }

    /// Takes what the sound threads have left since the last frame.
    fn listen(&mut self, passed: f32) {
        for (level, peak) in self.levels.iter_mut().zip(&self.shared.peaks) {
            level.hear(f32::from_bits(peak.swap(0, Relaxed)), passed);
        }
        let side = (self.page == Page::Ear) as usize;
        for tapped in [bridge::MIC, bridge::HEADSET] {
            let mut tap = self.shared.taps[tapped].lock().unwrap();
            if tapped == bridge::MIC {
                self.wave.listen(&mut tap);
            }
            tap.wave.clear();
            if tapped == side && matches!(self.page, Page::Mic | Page::Voice | Page::Ear) {
                let sound = tap.sound.clone();
                drop(tap);
                self.spectra[side].listen(&sound, passed);
            }
        }
        if self.page == Page::Mixer {
            for app in self.shared.apps.lock().unwrap().iter() {
                self.programs.entry(app.exe.clone()).or_default().hear(app.level, passed);
            }
        }
        self.shown.1 += passed;
        let wide = ((self.levels[VOICE].now - 0.38) / 0.42).clamp(0.0, 1.0);
        self.mouth += (wide - self.mouth) * (1.0 - (-passed * if wide > self.mouth { 34.0 } else { 16.0 }).exp());

        let cut = {
            let s = self.shared.settings.lock().unwrap();
            s.mute[VOICE] || s.mute[VIRTUAL]
        };
        let speaks = f32::from_bits(self.shared.clear.load(Relaxed)) > 8.0;
        let [spent, left] = &mut self.unheard;
        *spent = if cut && speaks { *spent + passed } else { (*spent - passed * 0.5).max(0.0) };
        *left = if !cut { 0.0 } else if *spent > 0.7 { 4.0 } else { (*left - passed).max(0.0) };
    }

    /// The path of the sound, which is also the way from page to page.
    fn rail(&mut self, ui: &Ui, area: Rect, s: &Settings) {
        let (p, ctx) = (ui.painter(), ui.ctx());
        p.rect_filled(area, 0, RAIL);
        p.vline(area.right(), area.y_range(), Stroke::new(1.0, veil(0.05)));
        let cut = s.mute[VOICE] || s.mute[VIRTUAL];

        p.text(pos2(24.0, 38.0), Align2::LEFT_CENTER, "Velours", look::title(27.0), INK);

        let row = |page: Page| {
            let y = page.look().3;
            Rect::from_min_size(pos2(8.0, if page == Page::Settings { y + area.bottom() - (SIZE.y - BAR) } else { y }), vec2(RAIL_WIDTH - 16.0, 50.0))
        };
        let here = row(self.page);
        let y = spring(ctx, Id::unique("rail"), here.top(), 300.0);
        let [r, g, b] = [0, 1, 2].map(|i| glide(ctx, Id::unique(("rail", i)), self.page.look().2.to_array()[i] as f32 / 255.0, 14.0) * 255.0);
        let color = Color32::from_rgb(r as u8, g as u8, b as u8);
        p.rect_filled(Rect::from_min_size(pos2(8.0, y), here.size()), 14, mix(RAIL, color, 0.17));

        // The cables. They are drawn when the window opens, then the sound runs along them.
        let node = |page: Page| row(page).left_center() + vec2(28.0, 0.0);
        let grown = if still(ctx) { 1.0 } else { self.born / 1.1 };
        if grown < 1.3 {
            ctx.request_repaint();
        }
        let cable = |from: Pos2, to: Pos2, colors: [Color32; 2], alive: f32, level: f32, turn: usize| {
            let t = settle(grown * 1.6 - 0.18 * turn as f32);
            let end = from.lerp(to, t);
            let off = mix(RAIL, INK, 0.13);
            p.line_segment([from, end], Stroke::new(3.0, off));
            let colors = colors.map(|c| mix(off, c, 0.8 * alive));
            let mut mesh = Mesh::default();
            mesh.add_colored_rect(Rect::from_min_max(from - vec2(1.5, 0.0), end + vec2(1.5, 0.0)), colors[0]);
            mesh.vertices[2].color = colors[1];
            mesh.vertices[3].color = colors[1];
            p.add(mesh);
            if level > 0.02 && alive > 0.5 {
                let at = from.lerp(to, (self.clock * 1.1 - 0.42 * turn as f32).rem_euclid(1.0));
                p.circle_filled(at, 2.6 + 2.4 * level, mix(colors[1], INK, 0.75).gamma_multiply(level.sqrt()));
            }
        };
        let (friends, pc) = (node(Page::Fx) + vec2(0.0, 58.0), node(Page::Ear) - vec2(0.0, 58.0));
        let open = glide_on(ctx, Id::unique("open"), !cut);
        let (voice, sound) = (self.levels[VOICE].now, self.levels[HEADSET].now);
        let away = |from: Pos2, to: Pos2, first: f32, last: f32| (from + (to - from).normalized() * first, to - (to - from).normalized() * last);
        for (i, (from, to, colors, last)) in [
            (node(Page::Mic), node(Page::Voice), [CORAL, ROSE], 17.0),
            (node(Page::Voice), node(Page::Fx), [ROSE, AMBER], 17.0),
            (node(Page::Fx), friends, [AMBER, GREEN], 11.0),
        ]
        .into_iter()
        .enumerate()
        {
            let (from, to) = away(from, to, 17.0, last);
            cable(from, to, colors, open, voice, i);
        }
        let (from, to) = away(pc, node(Page::Ear), 11.0, 17.0);
        cable(from, to, [BLUE, TEAL], 1.0, sound, 1);
        let end = |at: Pos2, which: Icon, words: &str, color: Color32| {
            look::icon(p, at, 17.0, which, color);
            p.text(at + vec2(28.0, 0.0), Align2::LEFT_CENTER, words, text(12.5), color);
        };
        let testing = matches!(self.shared.trial.load(Relaxed), trial::LISTENS | trial::PLAYS);
        let (words, color) = match () {
            _ if cut => ("Tes amis : micro coupé", RED),
            _ if testing => ("Tes amis : en pause", AMBER),
            _ => ("Tes amis t'entendent", mix(FAINT, GREEN, 0.3 + 0.7 * voice)),
        };
        end(friends, Icon::Bubble, words, color);
        end(pc, Icon::Speaker, "Le son de ton PC", mix(FAINT, BLUE, 0.3 + 0.7 * sound));

        let mut go = None;
        for page in PAGES {
            let (name, which, color, _) = page.look();
            let (now, on) = self.state_of(page, s);
            let (_, clicked) = look::place(ui, row(page), name, &now, which, color, [self.page == page, on]);
            if clicked {
                go = Some(page);
            }
        }
        if let Some(page) = go.filter(|page| *page != self.page) {
            self.way = (page as u8 as f32 - self.page as u8 as f32).signum();
            (self.page, self.open, self.catching) = (page, 0.0, None);
        }
        self.version(ui, Rect::from_min_size(pos2(14.0, area.bottom() - 50.0), vec2(RAIL_WIDTH - 28.0, 34.0)));
    }

    /// The version, which is also the button that brings the next one.
    fn version(&self, ui: &Ui, rect: Rect) {
        use update::State;
        let state = self.update.lock().unwrap().clone();
        let words = match &state {
            State::Nothing => format!("Version {}", update::VERSION),
            State::UpToDate => format!("Version {}, à jour", update::VERSION),
            State::Checking => "Recherche…".into(),
            State::Available(v) => format!("Mettre à jour ({v})"),
            State::Downloading | State::Done => "Téléchargement…".into(),
            State::Failed(_) => "Réessayer".into(),
        };
        let r = look::touch(ui, rect, "button", "version", Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &words));
        let bright = matches!(state, State::Available(_) | State::Downloading | State::Done);
        let [lit, near, _] = look::feel(ui, &r, bright);
        let p = ui.painter();
        p.rect_filled(rect, 11, mix(mix(RAIL, INK, 0.07 * near), mix(GREEN, INK, 0.2 * near), lit));
        let color = mix(mix(FAINT, INK, near), GROUND, lit);
        let middle = if bright { rect.center() } else { rect.left_center() + vec2(42.0, 0.0) };
        if matches!(state, State::Checking | State::Downloading) {
            let turn = self.clock * 0.9;
            look::arc(p, rect.left_center() + vec2(22.0, 0.0), 6.5, turn, turn + 0.7, Stroke::new(2.0, color));
        } else {
            look::icon(p, rect.left_center() + vec2(22.0, 0.0), 16.0, Icon::Update, color);
        }
        if bright {
            p.text(middle + vec2(10.0, 0.0), Align2::CENTER_CENTER, &words, bold(13.0), color);
        } else {
            p.text(middle, Align2::LEFT_CENTER, &words, text(12.5), color);
        }
        let busy = matches!(state, State::Checking | State::Downloading | State::Done);
        if r.clicked() && !busy {
            match state {
                State::Available(_) => update::install(self.update.clone()),
                _ => update::check(self.update.clone(), true),
            }
        }
        if !busy && !bright {
            r.on_hover_text("Chercher une nouvelle version");
        }
    }

    /// What must be at hand whatever the page.
    fn bottom(&mut self, ui: &Ui, area: Rect, s: &mut Settings) {
        let p = ui.painter();
        p.rect_filled(area, 0, RAIL);
        p.hline(area.x_range(), area.top(), Stroke::new(1.0, veil(0.05)));
        let y = area.center().y;
        let cut = s.mute[VOICE] || s.mute[VIRTUAL];
        if look::round(ui, pos2(46.0, y), 24.0, ["Couper le micro", "Rouvrir le micro"], Icon::Mic, CORAL, cut) {
            s.mute[VOICE] = !cut;
            s.mute[VIRTUAL] = false;
        }
        p.text(pos2(84.0, y - 9.0), Align2::LEFT_CENTER, "Micro", bold(14.0), INK);
        let (words, color) = if cut { ("Coupé", RED) } else { ("Ouvert", GREEN) };
        p.text(pos2(84.0, y + 10.0), Align2::LEFT_CENTER, words, text(12.5), color);

        let right = area.right();
        let wave = Rect::from_min_max(pos2(150.0, area.top() + 14.0), pos2(right - 512.0, area.bottom() - 14.0));
        self.wave.paint(p, wave, if cut { FAINT } else { mix(CORAL, ROSE, 0.35) });

        let state = self.shared.trial.load(Relaxed);
        let test = Rect::from_min_size(pos2(right - 490.0, y - 20.0), vec2(166.0, 40.0));
        let busy = state == trial::LISTENS || state == trial::PLAYS;
        let (words, which) = if busy { ("Arrêter le test", Icon::Stop) } else { ("Tester ma voix", Icon::Record) };
        if look::button_as(ui, test, "Tester ma voix", words, Some(which), busy.then_some(AMBER)) {
            self.shared.trial.store(if busy { trial::OFF } else { trial::LISTENS }, Relaxed);
        }
        let hear = Rect::from_min_size(pos2(right - 314.0, y - 20.0), vec2(140.0, 40.0));
        if look::button(ui, hear, "M'entendre", Some(Icon::Ear), s.monitor.then_some(CORAL)) {
            s.monitor = !s.monitor;
        }

        p.vline(right - 158.0, y - 18.0..=y + 18.0, Stroke::new(1.0, veil(0.08)));
        if look::round(ui, pos2(right - 46.0, y), 24.0, ["Couper le casque", "Remettre le casque"], Icon::Headphones, TEAL, s.mute[HEADSET]) {
            s.mute[HEADSET] = !s.mute[HEADSET];
        }
        p.text(pos2(right - 84.0, y - 9.0), Align2::RIGHT_CENTER, "Casque", bold(14.0), INK);
        let (words, color) = if s.mute[HEADSET] { ("Coupé".into(), RED) } else { (format!("{:.0} %", s.volume[HEADSET] * 100.0), SOFT) };
        p.text(pos2(right - 84.0, y + 10.0), Align2::RIGHT_CENTER, words, digits(13.0), color);
        let meter = Rect::from_min_max(pos2(right - 142.0, y - 17.0), pos2(right - 137.0, y + 17.0));
        p.rect_filled(meter, 2.5, veil(0.1));
        let level = self.levels[HEADSET].now;
        p.rect_filled(meter.with_min_y(meter.bottom() - meter.height() * level), 2.5, TEAL);
    }

    /// What is wrong or going on, if anything, with one button at most.
    fn news(&self) -> Option<(Color32, String, Option<(&'static str, &'static str)>)> {
        let shared = &self.shared;
        match shared.trial.load(Relaxed) {
            trial::LISTENS => return Some((AMBER, "Parle comme d'habitude, je t'enregistre quelques secondes. Tes amis n'entendent rien.".into(), None)),
            trial::PLAYS => return Some((AMBER, "Tu t'entends en boucle : change les réglages et écoute la différence. Tes amis n'entendent rien.".into(), None)),
            trial::SILENT => return Some((RED, "Je n'ai rien entendu. Vérifie le micro choisi dans les Réglages, puis recommence.".into(), Some(("D'accord", "ok")))),
            _ => {}
        }
        match &*shared.making.lock().unwrap() {
            direct::State::Busy(what) => return Some((BLUE, what.clone(), None)),
            direct::State::Failed(why) => return Some((RED, why.clone(), Some(("D'accord", "ok")))),
            _ => {}
        }
        if self.unheard[1] > 0.0 {
            return Some((RED, "Tu parles, mais ton micro est coupé.".into(), Some(("Rouvrir le micro", "ouvrir"))));
        }
        let error = [&shared.error, &shared.ear_error, &shared.nvidia_error].into_iter().find_map(|e| e.lock().unwrap().clone());
        let (nvidia, linked) = {
            let s = shared.settings.lock().unwrap();
            (s.nvidia, s.mic.as_ref().is_some_and(|id| direct::ready(id)))
        };
        const SOUND: (&str, &str) = ("Réglages son", "ms-settings:sound");
        if let Some(e) = error {
            let button = match () {
                _ if e.starts_with("Tes effets ne sont pas encore") => Some(("Activer", "micro")),
                _ if e.starts_with("Tes réglages ne sont pas encore") => Some(("Activer", "casque")),
                _ if e.contains("n'arrivent plus") => None,
                _ if e.starts_with("La Voix Studio") => Some(("Installer", "https://www.nvidia.com/broadcast-app/")),
                _ => Some(SOUND),
            };
            return Some((RED, e, button));
        }
        if nvidia && linked {
            return Some((AMBER, "La Voix Studio NVIDIA ne va pas dans ton vrai micro. Coupe-la pour y retrouver tes effets.".into(), None));
        }
        if let Some(name) = shared.devices.lock().unwrap().stray_default.clone() {
            let short = name.split(" (").next().unwrap_or(&name);
            return Some((AMBER, format!("Le son du PC sort par « {short} », pas par ton casque."), Some(SOUND)));
        }
        for state in [&*self.update, &update::VOICES] {
            if let update::State::Failed(why) = &*state.lock().unwrap() {
                return Some((RED, why.clone(), None));
            }
        }
        None
    }

    /// Draws the message and returns the room it takes.
    fn notice(&self, ui: &Ui, area: Rect, s: &mut Settings) -> f32 {
        let ctx = ui.ctx();
        let (news, kept) = (self.news(), Id::unique("news"));
        if let Some((color, words, button)) = &news {
            ctx.data_mut(|d| d.insert_temp(kept, (*color, words.clone(), *button)));
        }
        let shown = glide_on(ctx, Id::unique("notice"), news.is_some());
        // On its way out it still says the same thing.
        let Some((color, words, button)) = ctx.data(|d| d.get_temp::<(Color32, String, Option<(&'static str, &'static str)>)>(kept)).filter(|_| shown > 0.01) else { return 0.0 };
        let p = ui.painter().with_clip_rect(area);
        let box_ = Rect::from_min_max(pos2(area.left() + 28.0, area.bottom() - 54.0 * shown), pos2(area.right() - 28.0, area.bottom() - 54.0 * shown + 44.0));
        p.rect_filled(box_, 13, mix(look::PANEL, color, 0.2));
        p.rect_stroke(box_, 13, Stroke::new(1.0, color.gamma_multiply(0.35)), StrokeKind::Inside);
        let y = box_.center().y;
        match self.shared.trial.load(Relaxed) {
            state @ (trial::LISTENS | trial::PLAYS) => {
                let at = f32::from_bits(self.shared.trial_at.load(Relaxed)).clamp(0.0, 1.0);
                let dial = pos2(box_.left() + 24.0, y);
                p.circle_stroke(dial, 9.0, Stroke::new(3.0, color.gamma_multiply(0.25)));
                look::arc(&p, dial, 9.0, -0.25, -0.25 + at, Stroke::new(3.0, color));
                if state == trial::LISTENS {
                    p.circle_filled(dial, 3.5 + 2.0 * self.levels[VOICE].now, RED);
                }
            }
            _ => {
                p.circle_filled(pos2(box_.left() + 24.0, y), 5.0, color);
            }
        }
        let room = button.map_or(16.0, |(label, _)| look::chip_width(ui, label, false) + 40.0);
        let words = p.layout(words, text(14.0), INK, box_.width() - 46.0 - room);
        p.galley(pos2(box_.left() + 44.0, y - words.size().y / 2.0), words, INK);
        if let Some((label, act)) = button.filter(|_| news.is_some()) {
            let wide = room - 16.0;
            if look::button(ui, Rect::from_min_size(pos2(box_.right() - wide - 7.0, y - 15.0), vec2(wide, 30.0)), label, None, Some(color)) {
                self.act(act, s);
            }
        }
        54.0 * shown
    }

    fn act(&self, what: &str, s: &mut Settings) {
        let device = match what {
            "micro" => s.mic.clone(),
            "casque" => s.headset.clone(),
            "ouvrir" => {
                (s.mute[VOICE], s.mute[VIRTUAL]) = (false, false);
                None
            }
            "ok" => {
                let mut making = self.shared.making.lock().unwrap();
                if matches!(*making, direct::State::Failed(_)) {
                    *making = direct::State::Nothing;
                }
                let _ = self.shared.trial.compare_exchange(trial::SILENT, trial::OFF, Relaxed, Relaxed);
                None
            }
            link => {
                let _ = Command::new("explorer.exe").arg(link).spawn();
                None
            }
        };
        device.into_iter().for_each(|id| direct::start(self.shared.clone(), id, true));
    }
}

/// The whole window grows and shrinks with its size, and starts no bigger than the screen.
/// Returns true when there is nothing to draw yet: it has just changed, and is asked again at once.
fn fit(ctx: &Context, first: bool) -> bool {
    // Dev only: pretend to have a small screen.
    let pretend = std::env::var("VELOURS_ECRAN").ok().filter(|_| cfg!(feature = "capture")).and_then(|h| h.parse().ok());
    let zoom = ctx.zoom_factor();
    if first && let Some(screen) = ctx.input(|i| i.viewport().monitor_size).map(|m| m * zoom) {
        // Room for the taskbar and the title bar.
        let small = ((pretend.unwrap_or(screen.y) - 84.0) / SIZE.y).min((screen.x - 20.0) / SIZE.x);
        if small < 1.0 {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(SIZE * small.max(0.5) / zoom));
        }
    }
    let real = ctx.content_rect().size() * zoom;
    let wanted = (real / SIZE).min_elem().min(4.0);
    if wanted < 0.2 || (wanted - zoom).abs() <= 0.004 {
        return wanted < 0.2;
    }
    ctx.set_zoom_factor(wanted);
    ctx.request_discard("another size");
    ctx.will_discard()
}

impl eframe::App for App {
    /// Also runs while the window is hidden.
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if self.cloaked && self.frames > 2 {
            look::cloak(false);
            self.cloaked = false;
        }
        match *self.update.lock().unwrap() {
            update::State::Done if !tray::LEAVING.load(Relaxed) => tray::quit(ctx),
            update::State::Downloading => ctx.request_repaint_after(Duration::from_millis(200)),
            _ => {}
        }
        if !cfg!(test) {
            let voices = update::VOICES.lock().unwrap().clone();
            if voices == update::State::Nothing && self.shared.settings.lock().unwrap().fx.real > 0 {
                update::voices(engine::settings_dir());
            }
            if voices == update::State::Downloading {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !tray::LEAVING.load(Relaxed) && tray::ready() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide(ctx);
            if !std::mem::replace(&mut self.shared.settings.lock().unwrap().tray_told, true) {
                tray::explain();
            }
            self.save(true);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        // Every mouse move asks for a redraw, up to 1000 a second. 100 are plenty.
        std::thread::sleep(Duration::from_millis(10).saturating_sub(self.drawn.elapsed()));
        let passed = self.drawn.elapsed().as_secs_f32().min(0.1);
        self.drawn = Instant::now();
        #[cfg(feature = "capture")]
        eprintln!("frame {:.1}", passed * 1000.0);
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.remove::<Vec<(String, Rect)>>(look::controls()));
        self.frames = self.frames.saturating_add(1);
        if fit(ui.ctx(), self.frames == 1) {
            return;
        }
        // Next to the clock there is nothing to draw, only to remember.
        if tray::hidden(ui.ctx()) && !std::mem::take(&mut self.last) {
            self.shared.watched.store(false, Relaxed);
            self.shared.peaks.iter().for_each(|p| p.store(0, Relaxed));
            self.save(false);
            // The page arrives again when the window comes back.
            self.open = 0.0;
            return ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        self.listen(passed);
        if !still(ui.ctx()) {
            self.clock += passed;
        }
        // The first frames are slow: the entrance waits for them.
        let step = if self.frames < 4 { 0.0 } else { passed.min(0.034) };
        self.born += step;
        self.open += step;
        if self.open < 0.7 && !still(ui.ctx()) {
            ui.ctx().request_repaint();
        }
        if self.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(700)) && !cfg!(feature = "capture") {
            self.looked = Some(Instant::now());
            let s = self.shared.settings.lock().unwrap();
            let ids = [s.mic.clone(), s.headset.clone()];
            drop(s);
            self.ready = ids.map(|id| id.is_some_and(|id| direct::ready(&id)));
            self.starts = tray::starts_with_windows();
        }

        // The lock is not held while drawing: the sound thread must never wait for the screen.
        let before = self.shared.settings.lock().unwrap().clone();
        let mut s = before.clone();
        if self.bar != RAIL {
            self.bar = RAIL;
            look::title_bar(RAIL);
        }
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0, GROUND);
        let bar = all.with_min_y(all.bottom() - BAR);
        let rail = Rect::from_min_max(all.min, pos2(RAIL_WIDTH, bar.top()));
        let page = Rect::from_min_max(pos2(RAIL_WIDTH, all.top()), pos2(all.right(), bar.top()));
        let taken = self.notice(ui, page, &mut s);
        let inside = Rect::from_min_max(page.min + vec2(28.0, 20.0), page.max - vec2(28.0, 18.0 + taken));
        self.lively = false;
        ui.push_id(self.page as u8, |ui| match self.page {
            Page::Mixer => self.mixer_page(ui, inside, &mut s),
            Page::Mic => self.mic_page(ui, inside, &mut s),
            Page::Voice => self.voice_page(ui, inside, &mut s),
            Page::Fx => self.fx_page(ui, inside, &mut s),
            Page::Ear => self.ear_page(ui, inside, &mut s),
            Page::Settings => self.settings_page(ui, inside, &mut s),
        });
        self.rail(ui, rail, &s);
        self.bottom(ui, bar, &mut s);
        self.keep(&before, s);
        self.save(false);

        // What moves asks for its own frames. The rest follows the sound, slower when nobody is
        // looking. Reopening the window repaints it, so a minimised one can stop entirely.
        let (focused, minimised) = ui.input(|i| (i.focused || cfg!(feature = "capture"), i.viewport().minimized == Some(true)));
        self.shared.watched.store(!minimised, Relaxed);
        if !minimised {
            let moves = self.levels.iter().any(|l| l.now > 0.02) || self.lively && !still(ui.ctx());
            ui.ctx().request_repaint_after(Duration::from_millis(if !focused { 100 } else if moves { 16 } else { 50 }));
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        tray::remove();
        self.shared.quit.store(true, Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        self.save(true);
    }
}

impl App {
    /// Writes back only what the window has changed: the engine, the installer and the shortcut
    /// may have changed the rest while it was drawing.
    fn keep(&self, before: &Settings, s: Settings) {
        let mut live = self.shared.settings.lock().unwrap();
        if (s.volume[HEADSET], s.mute[HEADSET]) != (before.volume[HEADSET], before.mute[HEADSET]) {
            self.shared.headset_touched.store(true, Relaxed);
        }
        for ch in 0..4 {
            if s.volume[ch] != before.volume[ch] {
                live.volume[ch] = s.volume[ch];
            }
            if s.mute[ch] != before.mute[ch] {
                live.mute[ch] = s.mute[ch];
            }
        }
        macro_rules! keep {
            ($($field:ident)*) => { $(if s.$field != before.$field { live.$field = s.$field; })* };
        }
        keep!(voice ear fx rack mine nvidia monitor share hotkey mic headset);
    }
}

fn wait_for_exit(pid: u32, ms: u32) {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(process, ms);
        }
    }
}

fn main() -> eframe::Result {
    // On its own thread: the window needs this one to be set up differently for COM.
    let restore = |owner| {
        let _ = std::thread::spawn(move || {
            let _ = wasapi::initialize_mta().ok();
            ears::BOTH.into_iter().for_each(|way| ears::restore(owner, way));
        })
        .join();
    };
    let args: Vec<String> = std::env::args().collect();
    let pid = args.get(2).and_then(|p| p.parse().ok());
    let mut discreet = false;
    match (args.get(1).map(String::as_str), pid) {
        (Some("--retablir"), _) => {
            restore(None);
            return Ok(());
        }
        (Some("--garde"), Some(pid)) => {
            wait_for_exit(pid, u32::MAX);
            restore(Some(pid));
            return Ok(());
        }
        (Some("--module"), _) => std::process::exit(direct::installer(Some(args.get(2).map_or("", |a| a)), true)),
        (Some("--sans-module"), _) => std::process::exit(direct::installer(args.get(2).map(|a| a.as_str()), false)),
        // Started by an update: let the old version leave first.
        (Some("--apres"), Some(pid)) => wait_for_exit(pid, 15_000),
        (Some(tray::DISCREET), _) => discreet = true,
        _ => {}
    }
    // The picture build must never touch the sound, nor the notes of the real one.
    #[cfg(not(feature = "capture"))]
    let _only_one = unsafe {
        let mutex = windows::Win32::System::Threading::CreateMutexW(None, true, &windows::core::HSTRING::from(instance()));
        if windows::Win32::Foundation::GetLastError() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS
            // Released when the other one is really gone, its settings saved and the sound given back.
            && !(tray::replace_the_other()
                && mutex.as_ref().is_ok_and(|m| windows::Win32::System::Threading::WaitForSingleObject(*m, 15_000) != windows::Win32::Foundation::WAIT_TIMEOUT))
        {
            tray::wake_the_other();
            return Ok(());
        }
        mutex
    };
    update::clean_up();
    // Left by a crash: give the sound back before anything else.
    if !cfg!(feature = "capture") {
        restore(None);
    }
    let settings = std::fs::read(settings_path()).map_or_else(|_| Settings::load(b"{}"), |file| Settings::load(&file));
    let shared = Arc::new(Shared::new(settings));
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/velours.png")).unwrap();
    // Dev only: another size, such as 1900x1000.
    let asked = std::env::var("VELOURS_TAILLE").ok().filter(|_| cfg!(feature = "capture"));
    let size = asked.and_then(|t| t.split_once('x').and_then(|(x, y)| Some(vec2(x.parse().ok()?, y.parse().ok()?)))).unwrap_or(SIZE);
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default().with_inner_size(size).with_min_inner_size(SIZE * 0.55).with_icon(icon).with_active(!discreet),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("Velours", options, Box::new(move |cc| Ok(Box::new(App::new(cc, shared, discreet)))))
}
