#![windows_subsystem = "windows"]
mod bridge;
mod create;
mod direct;
mod dsp;
mod ears;
mod engine;
mod fx;
mod look;
mod morph;
mod nvidia;
mod tray;
mod update;

use dsp::{EAR_PRESETS, Ear, PRESETS};
use eframe::egui::*;
use engine::{HEADSET, PC, Settings, Shared, VIRTUAL, VOICE};
use fx::{FX_PRESETS, Fx, PLACES, Place};
use look::{AMETHYST, Cloth, EMERALD, GARNET, Hue, INK, Icon, RED, SAPPHIRE, Slider, dress, glide, glide_from, mix, regular, semibold, veil};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

const SIZE: Vec2 = vec2(1120.0, 720.0);
/// The page starts at `LEFT`, right of the menu. The volumes start at `MIXER`.
const LEFT: f32 = 128.0;
const WIDTH: f32 = 624.0;
const MIXER: f32 = 784.0;

/// Name, icon, colour and highest volume. The colours are those of the pages.
const CHANNELS: [(&str, Icon, Color32, f32); 4] = [
    ("Ma voix", Icon::Mic, Color32::from_rgb(0xF0, 0x5A, 0x5E), 2.0),
    ("Son du PC", Icon::Screen, Color32::from_rgb(0x4F, 0x8D, 0xE8), 2.0),
    ("Casque", Icon::Headphones, Color32::from_rgb(0x1F, 0xAE, 0x86), 1.0),
    ("Mes amis", Icon::Bubble, Color32::from_rgb(0x8C, 0x66, 0xE8), 2.0),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Voice,
    Fx,
    Ear,
    Settings,
}
const PAGES: [Page; 4] = [Page::Voice, Page::Fx, Page::Ear, Page::Settings];

impl Page {
    fn look(self) -> (&'static str, Icon, Hue) {
        match self {
            Page::Voice => ("Voix", Icon::Mic, GARNET),
            Page::Fx => ("Effets", Icon::Magic, AMETHYST),
            Page::Ear => ("Casque", Icon::Headphones, EMERALD),
            Page::Settings => ("Réglages", Icon::Gear, SAPPHIRE),
        }
    }
    /// The area of the cloth.
    fn drape(self) -> Rect {
        let bottom = match self {
            Page::Voice => 400.0,
            Page::Fx => 350.0,
            Page::Ear => 560.0,
            Page::Settings => 270.0,
        };
        Rect::from_min_max(pos2(96.0, 100.0), pos2(MIXER, bottom))
    }
    /// From +20 dB to -20 dB.
    fn heights(self) -> (f32, f32) {
        if self == Page::Ear { (112.0, 400.0) } else { (100.0, 276.0) }
    }
    fn y_at(self, db: f32) -> f32 {
        let (top, bottom) = self.heights();
        remap_clamp(db, -20.0..=20.0, bottom..=top)
    }
    fn db_at(self, y: f32) -> f32 {
        let (top, bottom) = self.heights();
        remap_clamp(y, top..=bottom, 20.0..=-20.0)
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

struct App {
    shared: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
    levels: [f32; 4],
    drawn: Instant,
    page: Page,
    /// The effects page shows the places instead of the characters.
    around: std::cell::Cell<bool>,
    /// Counts the page changes: each one plays its own movement.
    turns: u32,
    /// Where the new page comes from: below or above.
    side: f32,
    bar: Color32,
    cloth: Cloth,
    /// When the curtain started to open.
    opening: Option<Instant>,
    frames: u32,
    update: update::Shared,
    saved: (Instant, String),
}

impl App {
    fn new(cc: &eframe::CreationContext, shared: Arc<Shared>) -> Self {
        dress(&cc.egui_ctx);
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
        app.threads = [engine::run, ears::run, nvidia::run]
            .into_iter()
            .map(|run| {
                let shared = app.shared.clone();
                std::thread::spawn(move || run(&shared))
            })
            .collect();
        update::check(app.update.clone(), false);
        tray::start(&cc.egui_ctx);
        app
    }

    fn idle(shared: Arc<Shared>) -> Self {
        App {
            shared,
            threads: vec![],
            levels: [0.0; 4],
            drawn: Instant::now(),
            page: Page::Voice,
            turns: 0,
            side: 1.0,
            bar: Color32::TRANSPARENT,
            cloth: Cloth::default(),
            opening: None,
            frames: 0,
            update: update::Shared::default(),
            saved: (Instant::now(), String::new()),
            around: (cfg!(feature = "capture") && std::env::var_os("VELOURS_AMBIANCE").is_some()).into(),
        }
    }

    /// Dev only: the interface alone, with a pretend sound, to take pictures of it.
    fn pose(&mut self, ctx: &Context) {
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        self.page = PAGES.into_iter().find(|p| p.look().0 == var("VELOURS_PAGE")).unwrap_or(Page::Voice);
        if var("VELOURS_FIXE") == "1" {
            ctx.global_style_mut(|s| s.animation_time = 0.0);
        }
        let mut devices = self.shared.devices.lock().unwrap();
        devices.inputs = vec![("a".into(), "Microphone (USB)".into())];
        devices.outputs = vec![("b".into(), "Casque (USB)".into()), ("c".into(), "Velours Micro (VB-Audio Virtual Cable)".into()), ("d".into(), "Velours Audio (VB-Audio Voicemeeter VAIO)".into())];
        if var("VELOURS_NEUF") == "1" {
            devices.outputs.truncate(1);
        }
        let mut s = self.shared.settings.lock().unwrap();
        (s.mic, s.headset, s.cable) = (Some("a".into()), Some("b".into()), Some("c".into()));
        s.volume = [1.3, 1.0, 0.7, 1.0];
        s.ear = EAR_PRESETS[2].1;
        s.fx = FX_PRESETS[2].1;
        s.voice = PRESETS[1].1;
        let words = var("VELOURS_ERREUR");
        *self.shared.error.lock().unwrap() = (!words.is_empty()).then_some(words);
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            for i in 0.. {
                let t = i as f32 * 0.01;
                for (n, peak) in shared.peaks.iter().enumerate() {
                    let beat = 0.12 + 0.5 * (-((t * 1.9 + n as f32 * 0.13) % 1.0) * 4.0).exp();
                    peak.fetch_max(beat.to_bits(), Relaxed);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
    }

    /// Saved as you go: Windows does not wait for the app when the PC is switched off.
    fn save(&mut self, now: bool) {
        if !now && self.saved.0.elapsed() < Duration::from_secs(2) {
            return;
        }
        let text = serde_json::to_string_pretty(&*self.shared.settings.lock().unwrap()).unwrap();
        if text != self.saved.1 && !cfg!(any(test, feature = "capture")) {
            let _ = std::fs::create_dir_all(engine::settings_dir());
            let _ = std::fs::write(settings_path(), &text);
        }
        self.saved = (Instant::now(), text);
    }

    fn go(&mut self, page: Page) {
        if page != self.page {
            self.side = if page as u8 > self.page as u8 { 1.0 } else { -1.0 };
            self.page = page;
            self.turns += 1;
        }
    }

    fn menu(&mut self, ui: &Ui, hue: Hue) {
        let rect = |page: Page| {
            let y = if page == Page::Settings { SIZE.y - 90.0 } else { 26.0 + 80.0 * page as u8 as f32 };
            Rect::from_min_size(pos2(10.0, y), vec2(76.0, 70.0))
        };
        let y = glide(ui.ctx(), Id::unique("menu"), rect(self.page).top(), 13.0);
        ui.painter().rect_filled(Rect::from_min_size(pos2(10.0, y), vec2(76.0, 70.0)), 20, mix(hue.deep, hue.sheen, 0.3));
        for page in PAGES {
            let (name, icon, _) = page.look();
            if look::entry(ui, rect(page), name, icon, self.page == page) {
                self.go(page);
            }
        }
    }

    fn title(ui: &Ui, title: &str, note: &str) {
        ui.painter().text(pos2(LEFT, 44.0), Align2::LEFT_CENTER, title, semibold(30.0), INK);
        ui.painter().text(pos2(LEFT, 77.0), Align2::LEFT_CENTER, note, regular(14.0), INK.gamma_multiply(0.82));
    }

    /// The ready-made styles, five a row.
    fn styles<T: PartialEq + Copy>(ui: &Ui, top: f32, presets: &[(&str, T)], now: &mut T, hue: Hue) {
        let w = (WIDTH - 4.0 * 9.0) / 5.0;
        for (i, (name, preset)) in presets.iter().enumerate() {
            let at = pos2(LEFT + (i % 5) as f32 * (w + 9.0), top + (i / 5) as f32 * 42.0);
            if look::chip(ui, Rect::from_min_size(at, vec2(w, 34.0)), name, now == preset, hue) {
                *now = *preset;
            }
        }
    }

    fn cell(top: f32, step: f32, i: usize) -> Rect {
        let w = (WIDTH - 40.0) / 2.0;
        Rect::from_min_size(pos2(LEFT + (i % 2) as f32 * (w + 40.0), top + (i / 2) as f32 * step), vec2(w, 46.0))
    }

    /// Sliders from 0 to 100 %. Tells whether one has moved.
    fn slide(ui: &Ui, rect: Rect, hue: Hue, on: bool, name: &str, value: &mut f32) -> bool {
        let shown = format!("{:.0} %", *value * 100.0);
        look::slider(ui, rect, hue, on, value, Slider { name, reset: 0.0, shown, centered: false })
    }

    fn voice_page(&self, ui: &Ui, s: &mut Settings) {
        let hue = GARNET;
        Self::title(ui, "Ma voix", "Choisis un style, puis ajuste si tu veux.");
        let (x, _) = look::switch(ui, pos2(LEFT + WIDTH, 44.0), "voix active", "Actif", &mut s.voice.on, hue);
        let (x, _) = look::switch(ui, pos2(x - 24.0, 44.0), "m'entendre", "M'entendre", &mut s.monitor, hue);
        let label = if s.nvidia && self.shared.nvidia_mic.lock().unwrap().is_none() { "Démarrage…" } else { "Voix Studio NVIDIA" };
        if look::switch(ui, pos2(x - 24.0, 44.0), "nvidia", label, &mut s.nvidia, hue).1 {
            self.shared.nvidia_error.lock().unwrap().take();
        }
        let v = &mut s.voice;
        Self::styles(ui, 292.0, &PRESETS, v, hue);
        let on = v.on;
        let cell = |i| Self::cell(396.0, 76.0, i);
        let mut moved = Self::slide(ui, cell(0), hue, on, "Basses", &mut v.bass);
        moved |= Self::slide(ui, cell(1), hue, on, "Chaleur", &mut v.warmth);
        moved |= Self::slide(ui, cell(2), hue, on, "Clarté", &mut v.clarity);
        moved |= Self::slide(ui, cell(3), hue, on, "Volume régulier", &mut v.steady);
        let mut pitch = v.pitch / 12.0 + 0.5;
        let shown = match v.pitch {
            p if p < 0.0 => format!("plus grave ({p:.1})"),
            p if p > 0.0 => format!("plus aiguë (+{p:.1})"),
            _ => "normale".into(),
        };
        moved |= look::slider(ui, cell(4), hue, on, &mut pitch, Slider { name: "Hauteur de voix", reset: 0.5, shown, centered: true });
        // Half-semitone steps, so that "normale" is easy to land on and costs nothing.
        v.pitch = ((pitch - 0.5) * 24.0).round() / 2.0;
        moved |= Self::slide(ui, cell(5), hue, on, "« S » adoucis", &mut v.soft_s);
        moved |= Self::slide(ui, cell(6), hue, on, "Studio automatique", &mut v.studio);
        moved |= Self::slide(ui, cell(7), hue, on, "Anti-bruit IA", &mut v.clean);
        v.on |= moved;
    }

    fn fx_page(&self, ui: &Ui, s: &mut Settings) {
        let hue = AMETHYST;
        let around = self.around.get();
        Self::title(ui, "Effets", if around { "L'endroit d'où tu parles. Il s'ajoute à ta voix." } else { "Deviens quelqu'un d'autre. Seule ta façon de parler reste." });
        for (i, name) in ["Changer ma voix", "Ambiance"].into_iter().enumerate() {
            let rect = Rect::from_min_size(pos2(LEFT + 126.0 + i as f32 * 159.0, 27.0), vec2(150.0, 34.0));
            if look::chip(ui, rect, name, around == (i == 1), hue) {
                self.around.set(i == 1);
            }
        }
        look::switch(ui, pos2(LEFT + WIDTH, 44.0), "m'entendre", "M'entendre", &mut s.monitor, hue);
        if around {
            let p = &mut s.place;
            Self::styles(ui, 234.0, &PLACES, p, hue);
            let on = *p != PLACES[0].1;
            let cell = |i| Self::cell(396.0, 76.0, i);
            Self::slide(ui, cell(0), hue, on, "Réverb", &mut p.reverb);
            let shown = format!("{:.0} %", p.room * 100.0);
            look::slider(ui, cell(1), hue, on, &mut p.room, Slider { name: "Taille de la salle", reset: 0.5, shown, centered: false });
            Self::slide(ui, cell(2), hue, on, "Écho", &mut p.echo);
            let shown = format!("{:.0} ms", p.echo_ms());
            look::slider(ui, cell(3), hue, on, &mut p.time, Slider { name: "Temps de l'écho", reset: 0.4, shown, centered: false });
            Self::slide(ui, cell(4), hue, on, "Téléphone, mégaphone", &mut p.radio);
            return;
        }
        let f = &mut s.fx;
        Self::styles(ui, 234.0, &FX_PRESETS, f, hue);
        let on = *f != FX_PRESETS[0].1;
        let cell = |i| Self::cell(384.0, 64.0, i);
        for (i, name, value, words) in [
            (0, "Hauteur de voix", &mut f.pitch, ["normale", "plus grave", "plus aiguë"]),
            (1, "Taille de la gorge", &mut f.size, ["normale", "plus grande", "plus petite"]),
        ] {
            let mut at = *value / 24.0 + 0.5;
            let shown = match *value {
                0.0 => words[0].into(),
                v => format!("{} ({v:+})", words[1 + (v > 0.0) as usize]),
            };
            look::slider(ui, cell(i), hue, on, &mut at, Slider { name, reset: 0.5, shown, centered: true });
            *value = ((at - 0.5) * 48.0).round() / 2.0;
        }
        Self::slide(ui, cell(2), hue, on, "Grognement", &mut f.rough);
        Self::slide(ui, cell(3), hue, on, "Double très grave", &mut f.under);
        Self::slide(ui, cell(4), hue, on, "Souffle", &mut f.breath);
        Self::slide(ui, cell(5), hue, on, "Tremblement", &mut f.wobble);
        Self::slide(ui, cell(6), hue, on, "Robot", &mut f.robot);
        Self::slide(ui, cell(7), hue, on, "Chorale", &mut f.choir);
        Self::slide(ui, cell(8), hue, on, "Autotune", &mut f.tune);
        let mut key = f.key / 12.0;
        look::slider(ui, cell(9), hue, on, &mut key, Slider { name: "Notes de l'autotune", reset: 0.0, shown: f.key_name(), centered: false });
        f.key = (key * 12.0).round();
    }

    fn ear_page(&self, ui: &Ui, s: &mut Settings) {
        let (hue, e) = (EMERALD, &mut s.ear);
        let note = if e.on { "Tire le tissu vers le haut ou vers le bas pour régler ton son." } else { "Choisis un style pour régler tout le son du PC." };
        Self::title(ui, "Mon casque", note);
        if look::switch(ui, pos2(LEFT + WIDTH, 44.0), "casque actif", "Actif", &mut e.on, hue).1 {
            *self.shared.ear_error.lock().unwrap() = None;
        }
        let mut moved = false;
        let p = ui.painter();
        for (i, (name, freq)) in [("Basses", 60.0), ("Médiums", 900.0), ("Voix et détails", 2800.0), ("Aigus", 10_000.0)].into_iter().enumerate() {
            let band = |e: &mut Ear, set: Option<f32>| {
                let value = [&mut e.bass, &mut e.mids, &mut e.speech, &mut e.treble].into_iter().nth(i).unwrap();
                set.map_or(*value, |v| std::mem::replace(value, v))
            };
            // The edge follows the mouse: what this band has to add to the others to get there.
            let mut rest = Ear { on: true, ..*e };
            let value = band(&mut rest, Some(0.0));
            let mut full = Ear { on: true, ..EAR_PRESETS[0].1 };
            band(&mut full, Some(1.0));
            let (others, alone) = (rest.response_db(freq), full.response_db(freq));
            let x = x_of(freq);
            let column = Rect::from_x_y_ranges(x - 52.0..=x + 52.0, 104.0..=474.0);
            let mut at = value / 2.0 + 0.5;
            let r = look::drag(ui, column, "band", name, &mut at, 0.5, |p| (Page::Ear.db_at(p.y) - others) / alone / 2.0 + 0.5);
            if r.changed() {
                // Steps of 5, so that zero is easy to land on.
                band(e, Some(((at - 0.5) * 40.0).round() / 20.0));
                moved = true;
            }
            let near = glide(ui.ctx(), r.id.with("near"), (r.hovered() || r.dragged()) as u8 as f32, 16.0);
            let top = pos2(x, self.cloth.edge_at(Page::Ear.drape(), x));
            p.vline(x, top.y..=432.0, Stroke::new(1.5, veil(0.25 + 0.4 * near)));
            look::bead(ui, &r, top, 10.0);
            p.text(pos2(x, 446.0), Align2::CENTER_CENTER, name, semibold(14.0), INK);
            p.text(pos2(x, 466.0), Align2::CENTER_CENTER, signed(band(&mut e.clone(), None) * 100.0), regular(14.0), INK.gamma_multiply(0.82));
        }
        Self::styles(ui, 506.0, &EAR_PRESETS, e, hue);
        moved |= Self::slide(ui, Self::cell(616.0, 0.0, 0), hue, e.on, "Son large", &mut e.width);
        moved |= Self::slide(ui, Self::cell(616.0, 0.0, 1), hue, e.on, "Volume régulier", &mut e.steady);
        e.on |= moved;
    }

    fn put_in_the_mic(&self) {
        let mic = self.shared.settings.lock().unwrap().mic.clone();
        if mic.is_some() {
            direct::start(self.shared.clone(), mic);
        }
    }

    fn settings_page(&self, ui: &mut Ui, s: &mut Settings) {
        Self::title(ui, "Réglages", "Velours choisit tes appareils tout seul. Change-les seulement si besoin.");
        let devices = self.shared.devices.lock().unwrap().clone();
        for (i, (label, note, list, picked)) in [
            ("Micro", "Celui dans lequel tu parles", &devices.inputs, &mut s.mic),
            ("Casque", "Là où tu écoutes", &devices.outputs, &mut s.headset),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 300.0 + 74.0 * i as f32;
            ui.painter().text(pos2(LEFT, y - 10.0), Align2::LEFT_CENTER, label, semibold(16.0), INK);
            ui.painter().text(pos2(LEFT, y + 12.0), Align2::LEFT_CENTER, note, regular(14.0), INK.gamma_multiply(0.82));
            let rect = Rect::from_min_size(pos2(LEFT + 264.0, y - 19.0), vec2(WIDTH - 264.0, 38.0));
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                let name = list.iter().find(|(id, _)| Some(id) == picked.as_ref()).map_or("Aucun", |(_, n)| n);
                let menu = ComboBox::from_id_salt(label).width(rect.width()).truncate().selected_text(name).show_ui(ui, |ui| {
                    for (id, name) in list {
                        ui.selectable_value(picked, Some(id.clone()), name);
                    }
                });
                menu.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{label} : {name}")));
                if menu.response.clicked() {
                    self.shared.rescan.store(true, Relaxed);
                }
            });
        }
        let busy = matches!(*self.shared.making.lock().unwrap(), create::State::Busy(_));
        let place = |i: usize| 300.0 + 74.0 * i as f32;
        let row = |ui: &Ui, i: usize, label: &str, note: &str| {
            let y = place(i);
            ui.painter().text(pos2(LEFT, y - 10.0), Align2::LEFT_CENTER, label, semibold(16.0), INK);
            ui.painter().text(pos2(LEFT, y + 12.0), Align2::LEFT_CENTER, note, regular(14.0), INK.gamma_multiply(0.82));
        };
        let says = |ui: &Ui, i: usize, color: Color32, text: &str| {
            ui.painter().circle_filled(pos2(LEFT + 274.0, place(i)), 4.5, color);
            ui.painter().text(pos2(LEFT + 290.0, place(i)), Align2::LEFT_CENTER, text, regular(14.0), INK);
        };
        let wide = |i: usize| Rect::from_min_size(pos2(LEFT + 264.0, place(i) - 19.0), vec2(WIDTH - 264.0, 38.0));
        let small = |i: usize| Rect::from_min_size(pos2(LEFT + WIDTH - 100.0, place(i) - 17.0), vec2(100.0, 34.0));

        // Same height on every PC: the picture build says what it wants to see.
        let pretend = std::env::var("VELOURS_NEUF").ok().filter(|_| cfg!(feature = "capture"));
        let ready = pretend.as_ref().map_or_else(|| s.mic.as_ref().is_some_and(|id| direct::ready(id)), |v| v != "1");
        let linked = pretend.is_some() || self.shared.linked.load(Relaxed);
        row(ui, 2, "Effets dans ton micro", "Garde ton vrai micro dans Discord");
        if !ready {
            if look::chip(ui, wide(2), if busy { "Installation…" } else { "Mettre les effets dans ce micro" }, !busy, SAPPHIRE) {
                direct::start(self.shared.clone(), s.mic.clone());
            }
        } else if s.nvidia && !linked {
            says(ui, 2, GARNET.sheen, "En pause : la Voix Studio est allumée");
        } else {
            says(ui, 2, if linked { EMERALD.sheen } else { RED }, if linked { "Prêt" } else { "Le module ne répond pas" });
            if look::chip(ui, small(2), if linked { "Retirer" } else { "Réparer" }, !linked, SAPPHIRE) && !busy {
                direct::start(self.shared.clone(), s.mic.clone().filter(|_| !linked));
            }
        }

        row(ui, 3, ears::HEADSET_NAME, "Pour régler le son de ton casque");
        if !create::missing(&devices) {
            says(ui, 3, EMERALD.sheen, "Prêt");
            return;
        }
        if look::chip(ui, wide(3), if busy { "Installation…" } else { "Créer « Velours Audio »" }, false, SAPPHIRE) {
            create::start(self.shared.clone());
        }
        // VB-Audio asks to be named where its driver is installed, here and in the README.
        let credit = "« Velours Audio » installe le pilote gratuit Voicemeeter (voicemeeter.com), de VB-Audio : un « donationware », tous les dons sont bienvenus.";
        let credit = ui.painter().layout(credit.into(), regular(13.0), INK.gamma_multiply(0.82), WIDTH - 24.0);
        ui.painter().galley(pos2(LEFT, 632.0), credit, INK);
    }

    /// The four volumes, always there whatever the page.
    fn mixer(&self, ui: &Ui, s: &mut Settings, hue: Hue) {
        let p = ui.painter();
        p.rect_filled(Rect::from_min_max(pos2(MIXER, 0.0), SIZE.to_pos2()), 0, mix(hue.deep, Color32::BLACK, 0.38));
        p.text(pos2(MIXER + 28.0, 44.0), Align2::LEFT_CENTER, "Volumes", semibold(20.0), INK);
        for ch in [VOICE, PC, HEADSET, VIRTUAL] {
            let (name, icon, color, max) = CHANNELS[ch];
            let x = MIXER + 28.0 + 36.0 + 76.0 * ch as f32 - 6.0;
            let mut value = s.volume[ch] / max;
            let tube = Rect::from_center_size(pos2(x, 266.0), vec2(56.0, 364.0));
            if look::tube(ui, tube, name, &mut value, 1.0 / max, (icon, color), self.levels[ch], s.mute[ch]) {
                s.volume[ch] = value * max;
            }
            p.text(pos2(x, 468.0), Align2::CENTER_CENTER, name, semibold(12.5), INK);
            let shown = if s.mute[ch] { "coupé".into() } else { format!("{:.0} %", s.volume[ch] * 100.0) };
            p.text(pos2(x, 488.0), Align2::CENTER_CENTER, shown, regular(14.0), INK.gamma_multiply(0.82));
            let action = format!("{} : {name}", if s.mute[ch] { "Remettre" } else { "Couper" });
            if look::round(ui, pos2(x, 526.0), &action, Icon::Sound(!s.mute[ch]), s.mute[ch], RED) {
                s.mute[ch] = !s.mute[ch];
            }
        }
    }

    /// What is wrong, if anything, and the version. One button each.
    fn status(&self, ui: &Ui, hue: Hue) {
        use update::State;
        let state = self.update.lock().unwrap().clone();
        let shared = &self.shared;
        let error = [&shared.error, &shared.ear_error, &shared.nvidia_error].into_iter().find_map(|e| e.lock().unwrap().clone());
        let stray = shared.devices.lock().unwrap().stray_default.clone();
        let making = shared.making.lock().unwrap().clone();
        const SOUND: (&str, &str) = ("Réglages son", "ms-settings:sound");
        const CREATE: (&str, &str) = ("Créer", "");
        const DIRECT: (&str, &str) = ("Activer", "micro");
        let studio = {
            let s = shared.settings.lock().unwrap();
            s.nvidia && s.mic.as_ref().is_some_and(|id| direct::ready(id))
        };
        let (color, text, button) = match (error, stray) {
            _ if let create::State::Busy(what) = &making => (SAPPHIRE.sheen, what.clone(), None),
            _ if let create::State::Failed(why) = &making => (RED, why.clone(), None),
            _ if making == create::State::Restart => {
                (GARNET.sheen, "C'est installé. Redémarre ton PC pour voir « Velours Audio ».".into(), Some(("Un souci ?", "https://vb-audio.com/Voicemeeter/")))
            }
            (Some(e), _) if e.contains("n'existe pas encore") => (RED, e, Some(CREATE)),
            (Some(e), _) if e.starts_with("Tes effets ne sont pas encore") => (RED, e, Some(DIRECT)),
            (Some(e), _) if e.starts_with("Tes effets n'arrivent plus") => (RED, e, None),
            (None, _) if studio => (GARNET.sheen, "La Voix Studio NVIDIA ne va pas dans ton vrai micro. Coupe-la pour y retrouver tes effets.".into(), None),
            (Some(e), _) if e.starts_with("La Voix Studio") => (RED, e, Some(("Installer", "https://www.nvidia.com/broadcast-app/"))),
            (Some(e), _) => (RED, e, Some(SOUND)),
            (None, Some(name)) => {
                let short = name.split(" (").next().unwrap_or(&name);
                (GARNET.sheen, format!("Le son du PC sort par « {short} », pas par ton casque."), Some(SOUND))
            }
            (None, None) => match &state {
                State::Failed(why) => (RED, why.clone(), None),
                _ => (EMERALD.sheen, "Tout fonctionne".to_string(), None),
            },
        };
        let (p, left) = (ui.painter(), MIXER + 28.0);
        // Each new message slides in.
        let come = glide_from(ui.ctx(), Id::unique(("message", &text)), 0.0, 1.0, 9.0);
        let words = p.layout(text, regular(14.0), INK.gamma_multiply(come), 270.0);
        let y = 616.0 - words.size().y / 2.0 + 10.0 * (1.0 - come);
        p.circle_filled(pos2(left + 5.0, y + 10.0), 4.5, color.gamma_multiply(come));
        p.galley(pos2(left + 20.0, y), words, INK);

        let busy = matches!(state, State::Checking | State::Downloading | State::Done);
        let (label, w) = match &state {
            State::Nothing => (format!("Version {}", update::VERSION), 124.0),
            State::UpToDate => (format!("{}, à jour", update::VERSION), 124.0),
            State::Checking => ("Recherche…".into(), 124.0),
            State::Available(v) => (format!("Mettre à jour ({v})"), 160.0),
            State::Downloading | State::Done => ("Téléchargement…".into(), 160.0),
            State::Failed(_) => ("Réessayer".into(), 124.0),
        };
        let w = glide(ui.ctx(), Id::unique("version"), w, 14.0);
        let rect = Rect::from_min_size(pos2(left, 662.0), vec2(w, 34.0));
        let bright = matches!(state, State::Available(_) | State::Downloading | State::Done);
        if look::chip(ui, rect, &label, bright, hue) && !busy {
            match state {
                State::Available(_) => update::install(self.update.clone()),
                _ => update::check(self.update.clone(), true),
            }
        }
        if let Some((label, link)) = button {
            let rect = Rect::from_min_size(pos2(SIZE.x - 28.0 - 110.0, 662.0), vec2(110.0, 34.0));
            if look::chip(ui, rect, label, [CREATE, DIRECT].contains(&(label, link)), hue) {
                match link {
                    "" => create::start(shared.clone()),
                    "micro" => self.put_in_the_mic(),
                    _ => drop(Command::new("explorer.exe").arg(link).spawn()),
                }
            }
        }
    }

    /// The curtain opens once the first frames, the slow ones, are done.
    fn curtain(&mut self, ctx: &Context) {
        self.frames = self.frames.saturating_add(1);
        if self.frames > 200 && self.opening.is_none_or(|o| o.elapsed().as_secs() > 5) || ctx.global_style().animation_time == 0.0 {
            return;
        }
        if self.frames > 4 && self.opening.is_none() {
            self.opening = Some(Instant::now());
        }
        let mut t = self.opening.map_or(0.0, |o| (o.elapsed().as_secs_f32() - 0.25) / 1.1).clamp(0.0, 1.0);
        if cfg!(feature = "capture") && let Some(fixed) = std::env::var("VELOURS_RIDEAU").ok().and_then(|v| v.parse().ok()) {
            t = fixed;
        }
        if t < 1.0 {
            ctx.request_repaint();
            let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("curtain")));
            let open = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
            look::curtain(&p, ctx.content_rect(), open, GARNET);
            p.text((SIZE / 2.0).to_pos2(), Align2::CENTER_CENTER, "Velours", semibold(64.0), INK.gamma_multiply((1.0 - t * 4.0).max(0.0)));
        }
    }
}

/// Shrinks the whole window on a screen too low for it, such as a laptop with large text.
fn fit(ctx: &Context) {
    // Dev only: pretend to have such a screen.
    let pretend = std::env::var("VELOURS_ECRAN").ok().filter(|_| cfg!(feature = "capture")).and_then(|h| h.parse().ok());
    let zoom = ctx.zoom_factor();
    let Some(height) = ctx.input(|i| i.viewport().monitor_size).map(|m| pretend.unwrap_or(m.y * zoom)) else { return };
    // Room for the taskbar and the title bar.
    let wanted = ((height - 84.0) / SIZE.y).clamp(0.5, 1.0);
    if (wanted - zoom).abs() > 0.01 {
        ctx.set_zoom_factor(wanted);
    } else if zoom < 1.0 && (ctx.content_rect().size() - SIZE).abs().max_elem() > 3.0 {
        // Only once the zoom is in place: the size is counted with it.
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(SIZE));
    }
}

/// "0" rather than "+0".
fn signed(x: f32) -> String {
    if x.round() == 0.0 { "0".into() } else { format!("{x:+.0}") }
}

/// Where a frequency sits on the page.
fn x_of(freq: f32) -> f32 {
    LEFT + WIDTH * (freq / 40.0).ln() / 400f32.ln()
}
fn freq_at(x: f32) -> f32 {
    40.0 * 400f32.powf(((x - LEFT) / WIDTH).clamp(0.0, 1.0))
}

/// Not a measurement: a drawing of what the effects do to the voice, between 0 and 1.
fn portrait(f: &Fx, place: &Place, x: f32) -> f32 {
    use std::f32::consts::PI;
    let t = ((x - LEFT) / WIDTH).clamp(0.0, 1.0);
    // The higher the note, the higher the cloth. The smaller the throat, the tighter its waves.
    let tight = 2f32.powf(f.size / 7.0);
    let mut y = 0.34 + 0.09 * (t * 11.0 * tight).sin() + f.pitch / 12.0 * 0.2;
    y += f.under * 0.12 * (t * 5.5 * tight).sin();
    y += f.rough * 0.16 * ((t * 13.0).fract() - 0.5) * if (t * 13.0) as i32 % 2 == 0 { 1.0 } else { 0.4 };
    y += f.breath * 0.05 * ((t * 91.0).sin() + (t * 57.0).sin());
    y += f.wobble * 0.11 * (t * 24.0).sin();
    y += f.choir * 0.12 * (t * 30.0).sin();
    y += f.robot * 0.13 * (t * 44.0).sin().signum();
    y += f.tune * (((0.5 + 0.4 * (t * 8.0).sin()) * 5.0).round() / 5.0 * 0.8 - y);
    // Repeats that fade, a tail that lasts.
    y += place.echo * 0.75 * (-t * 2.2).exp() * (PI * t * (9.0 - 6.0 * place.time)).cos().abs().powi(5);
    y += place.reverb * 0.6 * (-t * (5.0 - 3.6 * place.room)).exp();
    let cut = ((t - 0.24) * 14.0).clamp(0.0, 1.0) * ((0.8 - t) * 14.0).clamp(0.0, 1.0);
    (y * (1.0 - place.radio * (1.0 - cut)) + place.radio * 0.3 * cut).clamp(0.02, 1.0)
}

impl eframe::App for App {
    /// Also runs while the window is hidden.
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        match *self.update.lock().unwrap() {
            update::State::Done if !tray::LEAVING.load(Relaxed) => tray::quit(ctx),
            update::State::Downloading => ctx.request_repaint_after(Duration::from_millis(200)),
            _ => {}
        }
        if ctx.input(|i| i.viewport().close_requested()) && !tray::LEAVING.load(Relaxed) && tray::ready() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            if !std::mem::replace(&mut self.shared.settings.lock().unwrap().tray_told, true) {
                tray::explain();
            }
            self.save(true);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        // Every mouse move asks for a redraw, up to 1000 a second. 100 are plenty.
        std::thread::sleep(Duration::from_millis(10).saturating_sub(self.drawn.elapsed()));
        let passed = self.drawn.elapsed().as_secs_f32().min(0.2);
        self.drawn = Instant::now();
        #[cfg(feature = "capture")]
        eprintln!("frame {:.1}", passed * 1000.0);
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.remove::<Vec<(String, Rect)>>(look::controls()));
        for (shown, peak) in self.levels.iter_mut().zip(&self.shared.peaks) {
            let now = ((dsp::db(f32::from_bits(peak.swap(0, Relaxed))) + 54.0) / 54.0).clamp(0.0, 1.0);
            *shown = now.max(*shown - 1.1 * passed);
        }
        if self.frames < 100 {
            fit(ui.ctx());
        }
        // The lock is not held while drawing: the sound thread must never wait for the screen.
        let before = self.shared.settings.lock().unwrap().clone();
        let mut s = before.clone();

        let turned = glide_from(ui.ctx(), Id::unique(("turn", self.turns)), if self.turns == 0 { 1.0 } else { 0.0 }, 1.0, 9.0);
        let shade = look::RAINBOW.iter().position(|h| *h == self.page.look().2).unwrap();
        let hue = look::shimmer(glide(ui.ctx(), Id::unique("shade"), shade as f32, 8.0));
        if hue.deep != self.bar {
            self.bar = hue.deep;
            look::title_bar(hue.deep);
            // Menus are drawn outside of the page.
            ui.ctx().global_style_mut(|s| {
                s.visuals.window_fill = mix(hue.deep, hue.mid, 0.25);
                s.visuals.selection.bg_fill = mix(hue.deep, hue.sheen, 0.45);
            });
        }
        ui.painter().rect_filled(ui.max_rect(), 0, hue.deep);

        let (page, level) = (self.page, [self.levels[VOICE], self.levels[HEADSET]]);
        let auto_tone = self.shared.auto_tone.each_ref().map(|db| f32::from_bits(db.load(Relaxed)));
        let eq: Vec<_> = s.voice.filters().into_iter().chain(dsp::auto_eq(auto_tone)).collect();
        // Settings that are off leave the cloth flat and in the shade.
        let on = match page {
            Page::Voice => s.voice.on,
            Page::Ear => s.ear.on,
            _ => true,
        };
        let lit = glide(ui.ctx(), Id::unique("lit"), on as u8 as f32, 8.0);
        let shade = Hue { mid: mix(mix(hue.deep, hue.mid, 0.4), hue.mid, lit), sheen: mix(hue.mid, hue.sheen, lit), ..hue };
        let level = if page == Page::Ear { level[1] } else { level[0] };
        self.cloth.paint(ui, page.drape(), shade, level * lit, |x| match page {
            _ if !on => page.y_at(0.0),
            Page::Voice => page.y_at(eq.iter().map(|b| b.response_db(freq_at(x))).sum()),
            Page::Ear => page.y_at(s.ear.response_db(freq_at(x))),
            Page::Fx => lerp(212.0..=104.0, portrait(&s.fx, &s.place, x)),
            Page::Settings => 142.0 + 12.0 * (x / 90.0).sin(),
        });
        self.menu(ui, hue);

        // The new page arrives from the side of its icon.
        let shift = self.side * 34.0 * (1.0 - turned);
        // Only the picture moves: a click lands where the control is going to be.
        ui.with_visual_transform(emath::TSTransform::from_translation(vec2(0.0, shift)), |ui| ui.push_id(page as u8, |ui| {
            ui.set_opacity(turned);
            match page {
                Page::Voice => self.voice_page(ui, &mut s),
                Page::Fx => self.fx_page(ui, &mut s),
                Page::Ear => self.ear_page(ui, &mut s),
                Page::Settings => self.settings_page(ui, &mut s),
            }
        }));
        self.mixer(ui, &mut s, hue);
        self.status(ui, hue);
        self.curtain(&ui.ctx().clone());

        let mut live = self.shared.settings.lock().unwrap();
        if (s.volume[HEADSET], s.mute[HEADSET]) != (before.volume[HEADSET], before.mute[HEADSET]) {
            self.shared.headset_touched.store(true, Relaxed);
        } else {
            (s.volume[HEADSET], s.mute[HEADSET]) = (live.volume[HEADSET], live.mute[HEADSET]);
        }
        // Keep a device the engine has just chosen, unless the user picked one in this frame.
        for (new, old, live) in [(&mut s.mic, &before.mic, &live.mic), (&mut s.headset, &before.headset, &live.headset), (&mut s.cable, &before.cable, &live.cable)] {
            if new == old {
                new.clone_from(live);
            }
        }
        if s.nvidia == before.nvidia {
            s.nvidia = live.nvidia;
        }
        *live = s;
        drop(live);
        self.save(false);
        // What moves asks for its own frames. The rest follows the sound, slower when nobody is
        // looking. Reopening the window repaints it, so a minimised one can stop entirely.
        let (focused, minimised) = ui.input(|i| (i.focused, i.viewport().minimized == Some(true)));
        if !minimised {
            let sound = self.levels.iter().any(|l| *l > 0.02);
            ui.ctx().request_repaint_after(Duration::from_millis(if !focused { 100 } else if sound { 16 } else { 50 }));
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
        (Some("--module"), _) => std::process::exit(direct::installer(Some(args.get(2).map_or("", |a| a)))),
        (Some("--sans-module"), _) => std::process::exit(direct::installer(None)),
        // Started by an update: let the old version leave first.
        (Some("--apres"), Some(pid)) => wait_for_exit(pid, 15_000),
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
    let settings = std::fs::read(settings_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let shared = Arc::new(Shared::new(settings));
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/velours.png")).unwrap();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default().with_inner_size(SIZE).with_resizable(false).with_maximize_button(false).with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("Velours", options, Box::new(|cc| Ok(Box::new(App::new(cc, shared)))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsp::Voice;

    struct Desk {
        ctx: Context,
        app: App,
        time: f64,
    }

    impl Desk {
        fn new() -> Self {
            let ctx = Context::default();
            dress(&ctx);
            // Everything arrives at once.
            ctx.global_style_mut(|s| s.animation_time = 0.0);
            let mut desk = Desk { ctx, app: App::idle(Arc::new(Shared::new(Settings::default()))), time: 0.0 };
            desk.frame(vec![]);
            desk.frame(vec![]);
            desk
        }
        /// Returns how long the window may sleep.
        fn frame(&mut self, events: Vec<Event>) -> Duration {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let out = self.ctx.run_ui(input, |ui| eframe::App::ui(&mut self.app, ui, &mut eframe::Frame::_new_kittest()));
            out.viewport_output[&ViewportId::ROOT].repaint_delay
        }
        fn controls(&self) -> Vec<(String, Rect)> {
            self.ctx.data(|d| d.get_temp(look::controls())).unwrap()
        }
        fn find(&self, name: &str) -> Rect {
            let all = self.controls();
            all.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no {name} in {all:?}")).1
        }
        fn drag(&mut self, from: Pos2, to: Pos2) -> Settings {
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            self.frame(vec![Event::PointerMoved(to)]);
            self.frame(vec![button(to, false)]);
            self.frame(vec![]);
            // Far enough in time not to be a double click.
            self.time += 1.0;
            self.app.shared.settings.lock().unwrap().clone()
        }
        fn click(&mut self, name: &str) -> Settings {
            let at = self.find(name).center();
            self.drag(at, at)
        }
        /// From the middle of a control to one of its ends.
        fn pull(&mut self, name: &str, to: Align2) -> Settings {
            let rect = self.find(name);
            self.drag(rect.center(), to.pos_in_rect(&rect))
        }
    }
    const MIN: Align2 = Align2::LEFT_CENTER;
    const MAX: Align2 = Align2::RIGHT_CENTER;

    #[test]
    fn voice_page_does_what_it_says() {
        let mut desk = Desk::new();
        for (name, preset) in PRESETS {
            assert_eq!(desk.click(&format!("chip {name}")).voice, preset, "{name}");
        }
        let v = desk.click("chip Radio").voice;
        assert_eq!(desk.pull("slider Basses", MAX).voice, Voice { bass: 1.0, ..v });
        assert_eq!(desk.pull("slider Hauteur de voix", MIN).voice.pitch, -6.0);
        assert_eq!(desk.pull("slider « S » adoucis", MAX).voice.soft_s, 1.0);
        assert_eq!(desk.pull("slider Studio automatique", MIN).voice.studio, 0.0);
        assert_eq!(desk.pull("slider Anti-bruit IA", MIN).voice.clean, 0.0);
        assert!(!desk.click("switch voix active").voice.on);
        assert!(desk.pull("slider Clarté", MAX).voice.on, "moving a slider turns the voice back on");
        assert!(desk.click("switch m'entendre").monitor);
        assert!(desk.click("switch nvidia").nvidia);
        assert!(!desk.click("switch nvidia").nvidia);
    }

    #[test]
    fn volumes_stay_on_every_page() {
        let mut desk = Desk::new();
        for page in PAGES {
            desk.click(&format!("page {}", page.look().0));
            desk.app.shared.headset_touched.store(false, Relaxed);
            assert!(desk.click("round Couper : Ma voix").mute[VOICE]);
            assert!(!desk.click("round Remettre : Ma voix").mute[VOICE]);
            let s = desk.pull("fader Ma voix", Align2::CENTER_BOTTOM);
            assert_eq!((s.volume[VOICE], s.volume[VIRTUAL]), (0.0, 1.0));
            assert_eq!(desk.click("fader Ma voix").volume[VOICE], 1.0, "the middle is 100 %");
            assert!(!desk.app.shared.headset_touched.load(Relaxed));
            desk.pull("fader Casque", Align2::CENTER_TOP);
            assert_eq!(desk.click("fader Casque").volume[HEADSET], 0.5);
            assert!(desk.app.shared.headset_touched.load(Relaxed));
        }
    }

    #[test]
    fn headset_page_has_its_own_settings() {
        let mut desk = Desk::new();
        let voice = desk.click("page Casque").voice;
        for (name, preset) in EAR_PRESETS {
            let got = desk.click(&format!("chip {name}"));
            assert_eq!((got.ear, got.voice), (preset, voice), "{name}");
        }
        assert_eq!(desk.click("switch casque actif").ear.on, false);
        for (band, of) in [("Basses", (|e| e.bass) as fn(Ear) -> f32), ("Médiums", |e| e.mids), ("Voix et détails", |e| e.speech), ("Aigus", |e| e.treble)] {
            desk.click("chip Neutre");
            let name = format!("band {band}");
            assert_eq!(of(desk.pull(&name, Align2::CENTER_TOP).ear), 1.0, "{band}");
            assert_eq!(of(desk.pull(&name, Align2::CENTER_BOTTOM).ear), -1.0, "{band}");
            assert!(desk.app.shared.settings.lock().unwrap().ear.on);
        }
    }

    #[test]
    fn the_cloth_follows_the_mouse() {
        let mut desk = Desk::new();
        desk.click("page Casque");
        desk.click("chip Rock");
        for y in [150.0, 200.0, 300.0] {
            let x = x_of(60.0);
            desk.drag(pos2(x, 380.0), pos2(x, y));
            let edge = desk.app.cloth.edge_at(Page::Ear.drape(), x);
            assert!((edge - y).abs() < 6.0, "the mouse is at {y}, the cloth at {edge}");
        }
    }

    #[test]
    fn effects_page_adds_to_the_voice() {
        let mut desk = Desk::new();
        let voice = desk.click("page Effets").voice;
        for (name, preset) in FX_PRESETS {
            let got = desk.click(&format!("chip {name}"));
            assert_eq!((got.fx, got.voice), (preset, voice), "{name}");
        }
        desk.click("chip Aucun");
        for (name, of) in [
            ("Grognement", (|f| f.rough) as fn(Fx) -> f32), ("Double très grave", |f| f.under), ("Souffle", |f| f.breath), ("Tremblement", |f| f.wobble),
            ("Robot", |f| f.robot), ("Chorale", |f| f.choir), ("Autotune", |f| f.tune),
        ] {
            assert_eq!(of(desk.pull(&format!("slider {name}"), MAX).fx), 1.0, "{name}");
        }
        assert_eq!(desk.pull("slider Notes de l'autotune", MAX).fx.key, 12.0);
        assert_eq!(desk.pull("slider Hauteur de voix", MAX).fx.pitch, 12.0);
        let fx = desk.pull("slider Taille de la gorge", MIN).fx;
        assert_eq!(fx.size, -12.0);
        desk.click("chip Ambiance");
        for (name, place) in PLACES {
            let got = desk.click(&format!("chip {name}"));
            assert_eq!((got.place, got.fx), (place, fx), "{name}");
        }
        assert_eq!(desk.pull("slider Réverb", MAX).place.reverb, 1.0);
        assert_eq!(desk.pull("slider Écho", MAX).place.echo, 1.0);
        assert_eq!(desk.pull("slider Téléphone, mégaphone", MAX).place.radio, 1.0);
    }

    #[test]
    fn every_page_can_be_reached_and_nothing_overlaps() {
        let mut desk = Desk::new();
        desk.app.shared.devices.lock().unwrap().outputs = vec![("c".into(), "CABLE Input (VB-Audio)".into())];
        *desk.app.shared.error.lock().unwrap() = Some("Une erreur".into());
        *desk.app.update.lock().unwrap() = update::State::Available("9.9.9".into());
        for from in PAGES {
            for to in PAGES {
                desk.click(&format!("page {}", from.look().0));
                desk.click(&format!("page {}", to.look().0));
                assert_eq!(desk.app.page, to, "from {from:?}");
                let all = desk.controls();
                for (i, (a, ra)) in all.iter().enumerate() {
                    assert!(Rect::from_min_size(Pos2::ZERO, SIZE).contains_rect(*ra), "{to:?}: {a} leaves the window");
                    for (b, rb) in &all[..i] {
                        assert!(!ra.shrink(0.5).intersects(rb.shrink(0.5)), "{to:?}: {a} covers {b}");
                    }
                }
            }
        }
    }

    /// Never clicks: the button installs for real.
    #[test]
    fn offers_to_create_only_what_is_missing() {
        let mut desk = Desk::new();
        desk.click("page Réglages");
        let offered = |desk: &mut Desk, outputs: &[&str]| {
            desk.app.shared.devices.lock().unwrap().outputs = outputs.iter().map(|n| (n.to_string(), n.to_string())).collect();
            desk.frame(vec![]);
            desk.frame(vec![]);
            desk.controls().iter().any(|(n, _)| n == "chip Créer « Velours Audio »")
        };
        assert!(offered(&mut desk, &["Casque (USB)"]));
        assert!(!offered(&mut desk, &["Casque (USB)", "Velours Micro (VB-Audio Virtual Cable)", "Velours Audio (VB-Audio Voicemeeter VAIO)"]));
    }

    #[test]
    fn every_page_has_its_velvet_on_the_rainbow() {
        for page in PAGES {
            let hue = page.look().2;
            let at = look::RAINBOW.iter().position(|h| *h == hue).expect("a page of an unknown colour");
            assert!(look::shimmer(at as f32) == hue, "{page:?}");
        }
    }

    #[test]
    fn movements_arrive_and_then_rest() {
        let mut desk = Desk::new();
        desk.ctx.global_style_mut(|s| s.animation_time = 0.1);
        desk.app.frames = 1000;
        desk.app.opening = Some(Instant::now() - Duration::from_secs(60));
        desk.click("page Casque");
        desk.click("chip Rap");
        let x = x_of(60.0);
        let wanted = Page::Ear.y_at(EAR_PRESETS[3].1.response_db(60.0));
        assert!((desk.app.cloth.edge_at(Page::Ear.drape(), x) - wanted).abs() > 2.0, "it takes some time");
        for _ in 0..120 {
            desk.frame(vec![]);
        }
        assert!((desk.app.cloth.edge_at(Page::Ear.drape(), x) - wanted).abs() < 2.0);
        assert!(desk.frame(vec![]) >= Duration::from_millis(50), "nothing moves: no hurry");
    }

    #[test]
    fn version_button_looks_for_an_update() {
        let mut desk = Desk::new();
        *desk.app.update.lock().unwrap() = update::State::Downloading;
        desk.frame(vec![]);
        desk.click("chip Téléchargement…");
        assert_eq!(*desk.app.update.lock().unwrap(), update::State::Downloading, "never twice at once");
        *desk.app.update.lock().unwrap() = update::State::Nothing;
        desk.frame(vec![]);
        desk.click(&format!("chip Version {}", update::VERSION));
        assert_ne!(*desk.app.update.lock().unwrap(), update::State::Nothing);
    }

    #[test]
    fn sliders_work_from_the_keyboard() {
        let mut desk = Desk::new();
        let before = desk.click("slider Hauteur de voix").voice.pitch;
        let key = Event::Key { key: Key::ArrowLeft, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        desk.frame(vec![key]);
        assert!(desk.app.shared.settings.lock().unwrap().voice.pitch < before);
    }
}
