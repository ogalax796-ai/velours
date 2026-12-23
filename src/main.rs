#![windows_subsystem = "windows"]
mod dsp;
mod ears;
mod engine;
mod fx;
mod nvidia;
mod tray;
mod update;

use dsp::{EAR_PRESETS, PRESETS};
use eframe::egui::*;
use engine::{HEADSET, PC, Settings, Shared, VIRTUAL, VOICE};
use fx::FX_PRESETS;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(0x1B, 0x16, 0x20);
const PANEL: Color32 = Color32::from_rgb(0x26, 0x1F, 0x2D);
const RAISED: Color32 = Color32::from_rgb(0x38, 0x2E, 0x42);
const GROOVE: Color32 = Color32::from_rgb(0x15, 0x11, 0x19);
const TEXT: Color32 = Color32::from_rgb(0xF4, 0xEC, 0xE6);
const DIM: Color32 = Color32::from_rgb(0xB8, 0xA9, 0xB8);
const PEACH: Color32 = Color32::from_rgb(0xFF, 0xA3, 0x6B);
const RED: Color32 = Color32::from_rgb(0xF2, 0x6B, 0x84);
const CHANNELS: [(&str, Color32, f32); 4] = [
    ("Ma voix", PEACH, 2.0),
    ("Son du PC", Color32::from_rgb(0x7C, 0xC4, 0xE8), 2.0),
    ("Casque", Color32::from_rgb(0x8F, 0xD6, 0xA8), 1.0),
    ("Micro virtuel", VIOLET, 2.0),
];
const VIOLET: Color32 = Color32::from_rgb(0xC7, 0xA2, 0xF5);
const SIZE: Vec2 = vec2(1000.0, 732.0);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Voice,
    Fx,
    Ear,
}

/// Two copies would send the voice twice to the same virtual microphone.
/// A trial build may run beside the real one.
fn instance() -> &'static str {
    if option_env!("VELOURS_SOURCE").is_some() { "Velours-essai" } else { "Velours-mixeur" }
}

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
fn settings_path() -> PathBuf {
    engine::settings_dir().join("reglages.json")
}

/// Keyboard and mouse handling shared by the faders and the sliders. `along` maps a pointer to 0..1.
fn drag(ui: &Ui, rect: Rect, name: &str, value: &mut f32, reset: f32, along: impl Fn(Pos2) -> f32) -> (Response, bool) {
    let mut r = ui.interact(rect, ui.scope_id().with(name), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    let before = *value;
    if r.double_clicked() {
        *value = reset;
    } else if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.clicked()) {
        *value = along(p).clamp(0.0, 1.0);
        r.request_focus();
    }
    if r.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() })
        });
        let step = ui.input(|i| {
            let n = |k| i.num_presses(k) as f32;
            n(Key::ArrowRight) + n(Key::ArrowUp) - n(Key::ArrowLeft) - n(Key::ArrowDown)
        });
        *value = (*value + step * 0.05).clamp(0.0, 1.0);
    }
    let changed = *value != before;
    if changed {
        r.mark_changed();
    }
    let shown = *value as f64;
    r.widget_info(|| WidgetInfo::slider(true, shown, name));
    (r, changed)
}

fn focus_ring(ui: &Ui, r: &Response, rect: Rect, radius: u8) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(3.0), radius + 3, Stroke::new(1.5, TEXT), StrokeKind::Outside);
    }
}

fn knob(ui: &Ui, rect: Rect, active: bool) {
    let p = ui.painter();
    p.add(Shadow { offset: [0, 3], blur: 8, spread: 0, color: Color32::from_black_alpha(110) }.as_shape(rect, 6));
    p.rect_filled(rect, 6, if active { Color32::WHITE } else { TEXT });
}

fn pill(ui: &Ui, rect: Rect, label: &str, on: bool, color: Color32) -> bool {
    let r = ui.interact(rect, ui.scope_id().with((label, rect.min.x as i32)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, label));
    let fill = match (on, r.hovered()) {
        (true, _) => color,
        (false, true) => RAISED.gamma_multiply(1.35),
        (false, false) => RAISED,
    };
    ui.painter().rect_filled(rect, 9, fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, semibold(13.0), if on { BG } else { TEXT });
    focus_ring(ui, &r, rect, 9);
    r.clicked()
}

fn slider(ui: &Ui, rect: Rect, name: &str, value: &mut f32, reset: f32, shown: String, centered: bool, color: Color32) {
    let p = ui.painter();
    p.text(rect.left_top(), Align2::LEFT_TOP, name, regular(14.0), TEXT);
    p.text(rect.right_top(), Align2::RIGHT_TOP, shown, regular(13.0), DIM);
    let track = Rect::from_min_size(pos2(rect.left(), rect.top() + 32.0), vec2(rect.width(), 6.0));
    let (r, _) = drag(ui, track.expand2(vec2(0.0, 11.0)), name, value, reset, |p| (p.x - track.left()) / track.width());
    let x = track.left() + track.width() * *value;
    let from = if centered { track.center().x } else { track.left() };
    p.rect_filled(track, 3, GROOVE);
    p.rect_filled(Rect::from_x_y_ranges(from.min(x)..=from.max(x), track.y_range()), 3, color);
    let k = Rect::from_center_size(pos2(x.clamp(track.left() + 7.0, track.right() - 7.0), track.center().y), vec2(14.0, 22.0));
    knob(ui, k, r.dragged() || r.hovered());
    focus_ring(ui, &r, k, 6);
}

/// What the tone controls do to the sound, from 40 Hz to 16 kHz. It glows with the sound.
fn curve(ui: &Ui, rect: Rect, response_db: impl Fn(f32) -> f32, on: bool, color: Color32, level: f32) {
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 10, GROOVE);
    let y = |db: f32| remap_clamp(db, -20.0..=20.0, rect.bottom()..=rect.top());
    p.hline(rect.x_range(), y(0.0), Stroke::new(1.0, RAISED));
    let color = if on { color } else { DIM };
    let glow = if on { 0.16 + 0.5 * level } else { 0.08 };
    let mut mesh = Mesh::default();
    let mut line = vec![];
    const N: u32 = 96;
    for i in 0..=N {
        let t = i as f32 / N as f32;
        let freq = 40.0 * 400f32.powf(t);
        let db = if on { response_db(freq) } else { 0.0 };
        let top = pos2(rect.left() + rect.width() * t, y(db));
        line.push(top);
        mesh.colored_vertex(top, color.gamma_multiply(glow));
        mesh.colored_vertex(pos2(top.x, rect.bottom()), color.gamma_multiply(0.02));
        if i > 0 {
            let v = i * 2;
            mesh.add_triangle(v - 2, v - 1, v);
            mesh.add_triangle(v - 1, v, v + 1);
        }
    }
    p.add(mesh);
    p.add(Shape::line(line, Stroke::new(2.5, color)));
    for (label, x, align) in [("graves", 14.0, Align2::LEFT_BOTTOM), ("aigus", rect.width() - 14.0, Align2::RIGHT_BOTTOM)] {
        p.text(pos2(rect.left() + x, rect.bottom() - 9.0), align, label, regular(12.0), DIM);
    }
}

fn dress(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or("C:\\Windows".into());
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (key, file, family) in [
        ("segoe", "segoeui.ttf", FontFamily::Proportional),
        ("segoe-semibold", "seguisb.ttf", FontFamily::Name("semibold".into())),
    ] {
        let mut stack = fallback.clone();
        if let Ok(bytes) = std::fs::read(format!("{windir}\\Fonts\\{file}")) {
            fonts.font_data.insert(key.into(), Arc::new(FontData::from_owned(bytes)));
            stack.insert(0, key.into());
        }
        fonts.families.insert(family, stack);
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(Theme::Dark);
    ctx.global_style_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, RAISED);
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = PEACH.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.5, TEXT);
        for (w, fill) in [(&mut v.widgets.inactive, PANEL), (&mut v.widgets.hovered, RAISED), (&mut v.widgets.active, RAISED), (&mut v.widgets.open, RAISED)] {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = CornerRadius::same(8);
            w.expansion = 0.0;
        }
        s.spacing.interact_size.y = 30.0;
        s.spacing.button_padding = vec2(10.0, 5.0);
    });
}

struct App {
    shared: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
    levels: [f32; 4],
    drawn: Instant,
    tab: Tab,
    update: update::Shared,
    saved: (Instant, String),
}

impl App {
    fn new(cc: &eframe::CreationContext, shared: Arc<Shared>) -> Self {
        dress(&cc.egui_ctx);
        let threads = [engine::run, ears::run, nvidia::run]
            .into_iter()
            .map(|run| {
                let shared = shared.clone();
                std::thread::spawn(move || run(&shared))
            })
            .collect();
        let update = update::Shared::default();
        update::check(update.clone(), false);
        tray::start(&cc.egui_ctx);
        // Dev only: pictures of the other tabs.
        let tab = match std::env::var("VELOURS_ONGLET").as_deref() {
            Ok("effets") if cfg!(feature = "capture") => Tab::Fx,
            Ok("casque") if cfg!(feature = "capture") => Tab::Ear,
            _ => Tab::Voice,
        };
        App { shared, threads, levels: [0.0; 4], drawn: Instant::now(), tab, update, saved: (Instant::now(), String::new()) }
    }

    /// Saved as you go: Windows does not wait for the app when the PC is switched off.
    fn save(&mut self, now: bool) {
        if !now && self.saved.0.elapsed() < Duration::from_secs(2) {
            return;
        }
        let text = serde_json::to_string_pretty(&*self.shared.settings.lock().unwrap()).unwrap();
        if text != self.saved.1 && !cfg!(test) {
            let _ = std::fs::create_dir_all(engine::settings_dir());
            let _ = std::fs::write(settings_path(), &text);
        }
        self.saved = (Instant::now(), text);
    }

    fn header(&self, ui: &mut Ui) {
        let p = ui.painter().clone();
        p.text(pos2(28.0, 42.0), Align2::LEFT_CENTER, "Velours", semibold(25.0), TEXT);
        let shared = &self.shared;
        let error = [&shared.error, &shared.ear_error, &shared.nvidia_error].into_iter().find_map(|e| e.lock().unwrap().clone());
        let stray = self.shared.devices.lock().unwrap().stray_default.clone();
        const SOUND: (&str, &str) = ("Réglages son", "ms-settings:sound");
        let (color, text, button) = match (error, stray) {
            (Some(e), _) if e.starts_with("VB-CABLE") => (RED, e, Some(("Installer", "https://vb-audio.com/Cable/"))),
            (Some(e), _) if e.contains("Voicemeeter (gratuit)") => (RED, e, Some(("Installer", "https://vb-audio.com/Voicemeeter/"))),
            (Some(e), _) if e.starts_with("La Voix Studio") => (RED, e, Some(("Installer", "https://www.nvidia.com/broadcast-app/"))),
            (Some(e), _) => (RED, e, Some(SOUND)),
            (None, Some(name)) => {
                let short = name.split(" (").next().unwrap_or(&name);
                (PEACH, format!("Le son du PC sort par « {short} », pas par ton casque."), Some(SOUND))
            }
            (None, None) => (CHANNELS[HEADSET].1, "Tout fonctionne".to_string(), None),
        };
        let right = if button.is_some() { 836.0 } else { 972.0 };
        let r = p.text(pos2(right, 42.0), Align2::RIGHT_CENTER, text, regular(14.0), TEXT);
        p.circle_filled(pos2(r.left() - 14.0, 42.0), 4.5, color);
        if let Some((label, link)) = button
            && pill(ui, Rect::from_min_size(pos2(852.0, 26.0), vec2(120.0, 32.0)), label, false, TEXT)
        {
            let _ = Command::new("explorer.exe").arg(link).spawn();
        }
    }

    fn footer(&self, ui: &mut Ui) {
        use update::State;
        let state = self.update.lock().unwrap().clone();
        let version = Rect::from_min_size(pos2(28.0, 689.0), vec2(112.0, 30.0));
        let busy = matches!(state, State::Checking | State::Downloading | State::Done);
        if pill(ui, version, &format!("Version {}", update::VERSION), false, PEACH) && !busy {
            update::check(self.update.clone(), true);
        }
        let text = |text: &str| ui.painter().text(pos2(154.0, 704.0), Align2::LEFT_CENTER, text, regular(13.0), TEXT).right() + 16.0;
        let button = |x: f32, label: &str| pill(ui, Rect::from_min_size(pos2(x, 689.0), vec2(112.0, 30.0)), label, true, PEACH);
        match state {
            State::Nothing => drop(ui.interact(version, ui.scope_id().with("version"), Sense::hover()).on_hover_text("Rechercher une mise à jour")),
            State::Checking => drop(text("Recherche d'une mise à jour…")),
            State::UpToDate => drop(text("Tu as la dernière version.")),
            State::Available(v) => {
                if button(text(&format!("La version {v} est disponible.")), "Télécharger") {
                    update::install(self.update.clone());
                }
            }
            State::Downloading => drop(text("Téléchargement… Velours va redémarrer tout seul.")),
            State::Failed(why) => {
                if button(text(&why), "Réessayer") {
                    update::check(self.update.clone(), true);
                }
            }
            State::Done => {}
        }
        let cable = self.shared.settings.lock().unwrap().cable.clone();
        let todo = ears::to_rename(&self.shared.devices.lock().unwrap(), &cable);
        if !todo.is_empty() && pill(ui, Rect::from_min_size(pos2(716.0, 689.0), vec2(256.0, 30.0)), "Renommer en « Velours Micro »", false, PEACH) {
            let shared = self.shared.clone();
            std::thread::spawn(move || {
                *shared.ear_error.lock().unwrap() = ears::rename(todo).err().map(|e| format!("Windows a refusé de renommer : {e}"));
                shared.rescan.store(true, Relaxed);
            });
        }
    }

    /// The frame shared by the tabs. Returns the area for the controls.
    fn panel(&mut self, ui: &mut Ui) -> Rect {
        let panel = Rect::from_min_max(pos2(28.0, 76.0), pos2(588.0, 676.0));
        ui.painter().rect_filled(panel, 16, PANEL);
        let bar = Rect::from_min_size(panel.min + vec2(24.0, 20.0), vec2(512.0, 40.0));
        ui.painter().rect_filled(bar, 12, GROOVE);
        let tabs = [("Ma voix", Tab::Voice, PEACH), ("Effets de voix", Tab::Fx, VIOLET), ("Mon casque", Tab::Ear, CHANNELS[HEADSET].1)];
        let w = bar.width() / 3.0;
        for (i, (label, tab, color)) in tabs.into_iter().enumerate() {
            let rect = Rect::from_min_size(bar.min + vec2(i as f32 * w, 0.0), vec2(w, bar.height())).shrink(4.0);
            // "Ma voix" is also the name of a fader: the same id would send the clicks there.
            let r = ui.interact(rect, ui.scope_id().with(("tab", label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let here = self.tab == tab;
            r.widget_info(|| WidgetInfo::selected(Role::Tab, true, here, label));
            let (fill, text) = match (here, r.hovered()) {
                (true, _) => (color, BG),
                (false, true) => (RAISED, TEXT),
                (false, false) => (GROOVE, TEXT),
            };
            ui.painter().rect_filled(rect, 9, fill);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, semibold(15.0), text);
            focus_ring(ui, &r, rect, 9);
            if r.clicked() {
                self.tab = tab;
            }
        }
        Rect::from_min_max(panel.min + vec2(24.0, 72.0), panel.max - vec2(24.0, 20.0))
    }

    fn monitor_pill(ui: &Ui, area: Rect, s: &mut Settings) {
        let rect = Rect::from_min_size(pos2(area.right() - 108.0, area.top()), vec2(108.0, 30.0));
        if pill(ui, rect, "M'entendre", s.monitor, CHANNELS[HEADSET].1) {
            s.monitor = !s.monitor;
        }
    }

    fn fx_panel(&self, ui: &mut Ui, area: Rect, s: &mut Settings) {
        Self::monitor_pill(ui, area, s);
        let note = "Ils s'ajoutent à ton style de voix. « Aucun » les enlève.";
        ui.painter().text(area.left_top() + vec2(0.0, 15.0), Align2::LEFT_CENTER, note, regular(13.0), DIM);
        let f = &mut s.fx;
        Self::preset_pills(ui, area, &FX_PRESETS, f, VIOLET);
        let color = if *f == FX_PRESETS[0].1 { DIM } else { VIOLET };
        let cell = |col, row: f32| Self::cell(area, col, row - 1.45);
        let pct = |x: f32| format!("{:.0} %", x * 100.0);
        let shown = [f.tune, f.robot, f.choir, f.radio, f.echo, f.reverb, f.room].map(pct);
        let [tune, robot, choir, radio, echo, reverb, room] = shown;
        slider(ui, cell(0.0, 0.0), "Autotune", &mut f.tune, 0.0, tune, false, color);
        let mut key = f.key / 12.0;
        slider(ui, cell(1.0, 0.0), "Notes de l'autotune", &mut key, 0.0, f.key_name(), false, color);
        f.key = (key * 12.0).round();
        slider(ui, cell(0.0, 1.0), "Réverb", &mut f.reverb, 0.0, reverb, false, color);
        slider(ui, cell(1.0, 1.0), "Taille de la salle", &mut f.room, 0.5, room, false, color);
        slider(ui, cell(0.0, 2.0), "Écho", &mut f.echo, 0.0, echo, false, color);
        let time = format!("{:.0} ms", f.echo_ms());
        slider(ui, cell(1.0, 2.0), "Temps de l'écho", &mut f.time, 0.4, time, false, color);
        slider(ui, cell(0.0, 3.0), "Chorale", &mut f.choir, 0.0, choir, false, color);
        slider(ui, cell(1.0, 3.0), "Robot", &mut f.robot, 0.0, robot, false, color);
        slider(ui, cell(0.0, 4.0), "Téléphone, mégaphone", &mut f.radio, 0.0, radio, false, color);
        let mut pitch = f.pitch / 24.0 + 0.5;
        slider(ui, cell(1.0, 4.0), "Grave ou aigu", &mut pitch, 0.5, if f.pitch == 0.0 { "normale".into() } else { format!("{:+.0}", f.pitch) }, true, color);
        f.pitch = ((pitch - 0.5) * 24.0).round();
    }

    fn preset_pills<T: PartialEq + Copy>(ui: &Ui, area: Rect, presets: &[(&str, T)], now: &mut T, color: Color32) {
        let w = (area.width() - 4.0 * 8.0) / 5.0;
        for (i, (name, preset)) in presets.iter().enumerate() {
            let (col, row) = ((i % 5) as f32, (i / 5) as f32);
            let rect = Rect::from_min_size(area.left_top() + vec2(col * (w + 8.0), 48.0 + row * 40.0), vec2(w, 32.0));
            if pill(ui, rect, name, now == preset, color) {
                *now = *preset;
            }
        }
    }

    fn cell(area: Rect, col: f32, row: f32) -> Rect {
        let w = (area.width() - 32.0) / 2.0;
        Rect::from_min_size(area.left_top() + vec2(col * (w + 32.0), 268.0 + row * 60.0), vec2(w, 50.0))
    }

    fn ear_panel(&self, ui: &mut Ui, area: Rect, s: &mut Settings) {
        let e = &mut s.ear;
        let green = CHANNELS[HEADSET].1;
        let button = Rect::from_min_size(pos2(area.right() - 108.0, area.top()), vec2(108.0, 30.0));
        if pill(ui, button, if e.on { "Activé" } else { "Activer" }, e.on, green) {
            e.on = !e.on;
            *self.shared.ear_error.lock().unwrap() = None;
        }
        Self::preset_pills(ui, area, &EAR_PRESETS, e, green);
        let rect = Rect::from_min_size(area.left_top() + vec2(0.0, 136.0), vec2(area.width(), 112.0));
        curve(ui, rect, |f| e.response_db(f), e.on, green, self.levels[HEADSET]);
        let color = if e.on { green } else { DIM };
        for (i, (name, value)) in
            [("Basses", &mut e.bass), ("Médiums", &mut e.mids), ("Voix et détails", &mut e.speech), ("Aigus", &mut e.treble)]
                .into_iter()
                .enumerate()
        {
            let mut at = *value / 2.0 + 0.5;
            slider(ui, Self::cell(area, (i % 2) as f32, (i / 2) as f32), name, &mut at, 0.5, format!("{:+.0}", *value * 100.0), true, color);
            // Steps of 5, so that zero is easy to land on.
            *value = ((at - 0.5) * 40.0).round() / 20.0;
        }
        let pct = |x: f32| format!("{:.0} %", x * 100.0);
        let (width, steady) = (pct(e.width), pct(e.steady));
        slider(ui, Self::cell(area, 0.0, 2.0), "Son large", &mut e.width, 0.0, width, false, color);
        slider(ui, Self::cell(area, 1.0, 2.0), "Volume régulier", &mut e.steady, 0.0, steady, false, color);
        let note = if e.on { "Tout le son du PC passe par ces réglages avant ton casque." } else { "Choisis un style ou clique sur Activer pour régler tout le son du PC." };
        ui.painter().text(area.left_top() + vec2(0.0, 474.0), Align2::LEFT_CENTER, note, regular(13.0), DIM);
    }

    fn voice_panel(&self, ui: &mut Ui, area: Rect, s: &mut Settings) {
        Self::monitor_pill(ui, area, s);
        let button = |x: f32, w: f32| Rect::from_min_size(pos2(area.left() + x, area.top()), vec2(w, 30.0));
        let nvidia = match (s.nvidia, self.shared.nvidia_mic.lock().unwrap().is_some()) {
            (true, false) => "Démarrage…",
            _ => "Voix Studio NVIDIA",
        };
        if pill(ui, button(0.0, 176.0), nvidia, s.nvidia, Color32::from_rgb(0x9A, 0xD9, 0x4F)) {
            s.nvidia = !s.nvidia;
            self.shared.nvidia_error.lock().unwrap().take();
        }
        let v = &mut s.voice;
        if pill(ui, button(296.0, 100.0), if v.on { "Activé" } else { "Activer" }, v.on, PEACH) {
            v.on = !v.on;
        }
        Self::preset_pills(ui, area, &PRESETS, v, PEACH);
        let auto_tone = self.shared.auto_tone.each_ref().map(|db| f32::from_bits(db.load(Relaxed)));
        let rect = Rect::from_min_size(area.left_top() + vec2(0.0, 136.0), vec2(area.width(), 112.0));
        let eq: Vec<_> = v.filters().into_iter().chain(dsp::auto_eq(auto_tone)).collect();
        curve(ui, rect, |f| eq.iter().map(|b| b.response_db(f)).sum(), v.on, PEACH, self.levels[VOICE]);

        let color = if v.on { PEACH } else { DIM };
        let cell = |col, row| Self::cell(area, col, row);
        let pct = |x: f32| format!("{:.0} %", x * 100.0);
        let shown = [v.bass, v.warmth, v.clarity, v.steady, v.soft_s, v.studio, v.clean].map(pct);
        let [bass, warmth, clarity, steady, soft_s, studio, clean] = shown;
        slider(ui, cell(0.0, 0.0), "Basses", &mut v.bass, 0.0, bass, false, color);
        slider(ui, cell(1.0, 0.0), "Chaleur", &mut v.warmth, 0.0, warmth, false, color);
        slider(ui, cell(0.0, 1.0), "Clarté", &mut v.clarity, 0.0, clarity, false, color);
        slider(ui, cell(1.0, 1.0), "Volume régulier", &mut v.steady, 0.0, steady, false, color);
        let mut pitch = v.pitch / 12.0 + 0.5;
        let label = match v.pitch {
            p if p < 0.0 => format!("plus grave ({p:.1})"),
            p if p > 0.0 => format!("plus aiguë (+{p:.1})"),
            _ => "normale".into(),
        };
        slider(ui, cell(0.0, 2.0), "Hauteur de voix", &mut pitch, 0.5, label, true, color);
        // Half-semitone steps, so that "normale" is easy to land on and costs nothing.
        v.pitch = ((pitch - 0.5) * 24.0).round() / 2.0;
        slider(ui, cell(1.0, 2.0), "« S » adoucis", &mut v.soft_s, 0.0, soft_s, false, color);
        slider(ui, cell(0.0, 3.0), "Studio automatique", &mut v.studio, 0.0, studio, false, color);
        slider(ui, cell(1.0, 3.0), "Anti-bruit IA", &mut v.clean, 0.0, clean, false, color);
    }

    fn fader(&self, ui: &Ui, s: &mut Settings, ch: usize) {
        let (name, color, max) = CHANNELS[ch];
        let color = if s.mute[ch] { DIM } else { color };
        let x = 616.0 + 89.0 * ch as f32 + 44.5;
        let p = ui.painter();
        p.text(pos2(x, 88.0), Align2::CENTER_CENTER, name, semibold(13.0), TEXT);
        let track = Rect::from_center_size(pos2(x - 7.0, 276.0), vec2(8.0, 332.0));
        let mut value = s.volume[ch] / max;
        let (r, changed) =
            drag(ui, track.expand2(vec2(16.0, 6.0)), name, &mut value, 1.0 / max, |p| (track.bottom() - p.y) / track.height());
        if changed {
            s.volume[ch] = value * max;
        }
        let y = track.bottom() - track.height() * value;
        p.rect_filled(track, 4, GROOVE);
        p.rect_filled(Rect::from_x_y_ranges(track.x_range(), y..=track.bottom()), 4, color);
        if max > 1.0 {
            p.hline(track.left() - 14.0..=track.left() - 6.0, track.center().y, Stroke::new(1.5, DIM));
        }
        let meter = Rect::from_min_size(pos2(track.right() + 18.0, track.top()), vec2(5.0, track.height()));
        p.rect_filled(meter, 2, GROOVE);
        let top = meter.bottom() - meter.height() * self.levels[ch];
        p.rect_filled(Rect::from_x_y_ranges(meter.x_range(), top..=meter.bottom()), 2, if self.levels[ch] > 0.97 { RED } else { color });
        let k = Rect::from_center_size(pos2(track.center().x, y.clamp(track.top() + 8.0, track.bottom() - 8.0)), vec2(34.0, 16.0));
        knob(ui, k, r.dragged() || r.hovered());
        focus_ring(ui, &r, k, 6);
        p.text(pos2(x, 466.0), Align2::CENTER_CENTER, format!("{:.0} %", s.volume[ch] * 100.0), regular(14.0), DIM);
        let rect = Rect::from_center_size(pos2(x, 498.0), vec2(74.0, 32.0));
        if pill(ui, rect, if s.mute[ch] { "Coupé" } else { "Couper" }, s.mute[ch], RED) {
            s.mute[ch] = !s.mute[ch];
        }
    }

    fn device_pickers(&self, ui: &mut Ui, s: &mut Settings) {
        let devices = self.shared.devices.lock().unwrap().clone();
        for (i, (label, list, picked)) in [
            ("Micro", &devices.inputs, &mut s.mic),
            ("Casque", &devices.outputs, &mut s.headset),
            ("Micro virtuel", &devices.outputs, &mut s.cable),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 546.0 + 46.0 * i as f32;
            ui.painter().text(pos2(620.0, y + 15.0), Align2::LEFT_CENTER, label, regular(14.0), DIM);
            let rect = Rect::from_min_size(pos2(716.0, y), vec2(256.0, 30.0));
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                let name = list.iter().find(|(id, _)| Some(id) == picked.as_ref()).map_or("Aucun", |(_, n)| n);
                let menu = ComboBox::from_id_salt(label).width(256.0).truncate().selected_text(name).show_ui(ui, |ui| {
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
    }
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
        // Every mouse move asks for a redraw, up to 1000 a second. 60 are plenty.
        std::thread::sleep(Duration::from_millis(16).saturating_sub(self.drawn.elapsed()));
        self.drawn = Instant::now();
        ui.painter().rect_filled(ui.max_rect(), 0, BG);
        for (shown, peak) in self.levels.iter_mut().zip(&self.shared.peaks) {
            let now = ((dsp::db(f32::from_bits(peak.swap(0, Relaxed))) + 54.0) / 54.0).clamp(0.0, 1.0);
            *shown = now.max(*shown - 0.045);
        }
        self.header(ui);
        // The lock is not held while drawing: the sound thread must never wait for the screen.
        let before = self.shared.settings.lock().unwrap().clone();
        let mut s = before.clone();
        let area = self.panel(ui);
        match self.tab {
            Tab::Voice => self.voice_panel(ui, area, &mut s),
            Tab::Fx => self.fx_panel(ui, area, &mut s),
            Tab::Ear => self.ear_panel(ui, area, &mut s),
        }
        self.footer(ui);
        for ch in [VOICE, PC, HEADSET, VIRTUAL] {
            self.fader(ui, &mut s, ch);
        }
        self.device_pickers(ui, &mut s);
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
        // Meters are the only thing that moves by itself; slow them down when nobody is looking.
        // Reopening the window repaints it, so a minimised one can stop entirely.
        let (focused, minimised) = ui.input(|i| (i.focused, i.viewport().minimized == Some(true)));
        if !minimised {
            ui.ctx().request_repaint_after(Duration::from_millis(if focused { 40 } else { 100 }));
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
            ears::restore(owner);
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
        // Started by an update: let the old version leave first.
        (Some("--apres"), Some(pid)) => wait_for_exit(pid, 15_000),
        _ => {}
    }
    let _only_one = unsafe {
        let mutex = windows::Win32::System::Threading::CreateMutexW(None, true, &windows::core::HSTRING::from(instance()));
        if windows::Win32::Foundation::GetLastError() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
            tray::wake_the_other();
            return Ok(());
        }
        mutex
    };
    update::clean_up();
    // Left by a crash: give the sound back before anything else.
    restore(None);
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
            let app = App { shared: Arc::new(Shared::new(Settings::default())), threads: vec![], levels: [0.0; 4], drawn: Instant::now(), tab: Tab::Voice, update: Default::default(), saved: (Instant::now(), String::new()) };
            let mut desk = Desk { ctx, app, time: 0.0 };
            desk.frame(vec![]);
            desk.frame(vec![]);
            desk
        }
        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let _ = self.ctx.run_ui(input, |ui| eframe::App::ui(&mut self.app, ui, &mut eframe::Frame::_new_kittest()));
        }
        fn drag(&mut self, from: Pos2, to: Pos2) -> Settings {
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            self.frame(vec![Event::PointerMoved(to)]);
            self.frame(vec![button(to, false)]);
            self.frame(vec![]);
            self.app.shared.settings.lock().unwrap().clone()
        }
        fn click(&mut self, x: f32, y: f32) -> Settings {
            self.drag(pos2(x, y), pos2(x, y))
        }
    }

    #[test]
    fn controls_do_what_they_say() {
        let mut desk = Desk::new();
        for (i, (name, preset)) in PRESETS.iter().enumerate() {
            let got = desk.click(100.0 + 104.0 * (i % 5) as f32, 208.0 + 40.0 * (i / 5) as f32).voice;
            assert_eq!(got, *preset, "{name}");
        }
        let radio = desk.click(308.0, 208.0).voice;
        assert_eq!(radio, PRESETS[2].1);
        let bass = desk.drag(pos2(180.0, 447.0), pos2(292.0, 447.0)).voice;
        assert_eq!(bass, Voice { bass: 1.0, ..radio });
        assert_eq!(desk.drag(pos2(172.0, 567.0), pos2(52.0, 567.0)).voice.pitch, -6.0);
        assert_eq!(desk.drag(pos2(444.0, 567.0), pos2(564.0, 567.0)).voice.soft_s, 1.0);
        assert_eq!(desk.drag(pos2(172.0, 627.0), pos2(52.0, 627.0)).voice.studio, 0.0);
        assert_eq!(desk.drag(pos2(444.0, 627.0), pos2(324.0, 627.0)).voice.clean, 0.0);
        assert!(!desk.click(398.0, 159.0).voice.on);
        assert!(desk.click(510.0, 159.0).monitor);
        assert_eq!(desk.click(660.5, 498.0).mute, [true, true, false, false]);
        assert!(!desk.click(749.5, 498.0).mute[PC]);

        let s = desk.drag(pos2(653.5, 276.0), pos2(653.5, 442.0));
        assert_eq!((s.volume[VOICE], s.volume[VIRTUAL]), (0.0, 1.0));
        assert!(!desk.app.shared.headset_touched.load(Relaxed));
        assert_eq!(desk.drag(pos2(831.5, 118.0), pos2(831.5, 276.0)).volume[HEADSET], 0.5);
        assert!(desk.app.shared.headset_touched.load(Relaxed));
    }

    #[test]
    fn headset_tab_has_its_own_settings() {
        let mut desk = Desk::new();
        let voice = desk.click(478.0, 116.0).voice;
        for (i, (name, preset)) in EAR_PRESETS.iter().enumerate() {
            let got = desk.click(100.0 + 104.0 * (i % 5) as f32, 208.0 + 40.0 * (i / 5) as f32);
            assert_eq!((got.ear, got.voice), (*preset, voice), "{name}");
        }
        assert_eq!(desk.drag(pos2(172.0, 447.0), pos2(292.0, 447.0)).ear.bass, 1.0);
        assert_eq!(desk.drag(pos2(444.0, 507.0), pos2(324.0, 507.0)).ear.treble, -1.0);
        assert!(!desk.click(510.0, 159.0).ear.on);
        assert!(!desk.app.shared.settings.lock().unwrap().monitor);
    }

    #[test]
    fn effects_tab_adds_to_the_voice() {
        let mut desk = Desk::new();
        let voice = desk.click(308.0, 116.0).voice;
        for (i, (name, preset)) in FX_PRESETS.iter().enumerate() {
            let got = desk.click(100.0 + 104.0 * (i % 5) as f32, 208.0 + 40.0 * (i / 5) as f32);
            assert_eq!((got.fx, got.voice), (*preset, voice), "{name}");
        }
        desk.click(100.0, 208.0);
        let full = |x: f32, row: f32| (pos2(x, 360.0 + 60.0 * row), pos2(x + 130.0, 360.0 + 60.0 * row));
        let mut to = |x, row| { let (a, b) = full(x, row); desk.drag(a, b).fx };
        assert_eq!(to(172.0, 0.0).tune, 1.0);
        assert_eq!(to(444.0, 0.0).key, 12.0);
        assert_eq!(to(172.0, 1.0).reverb, 1.0);
        assert_eq!(to(172.0, 2.0).echo, 1.0);
        assert_eq!(to(444.0, 3.0).robot, 1.0);
        assert_eq!(to(444.0, 4.0).pitch, 12.0);
    }

    #[test]
    fn every_tab_can_be_reached_from_every_other() {
        let mut desk = Desk::new();
        let tabs = [(137.0, Tab::Voice), (308.0, Tab::Fx), (478.0, Tab::Ear)];
        for (from, _) in tabs {
            for (to, tab) in tabs {
                desk.click(from, 116.0);
                desk.click(to, 116.0);
                assert_eq!(desk.app.tab, tab, "from {from}");
            }
        }
    }

    #[test]
    fn nvidia_button_asks_for_studio_voice() {
        let mut desk = Desk::new();
        assert!(desk.click(140.0, 159.0).nvidia);
        assert!(!desk.click(140.0, 159.0).nvidia);
    }

    #[test]
    fn version_button_looks_for_an_update() {
        let mut desk = Desk::new();
        *desk.app.update.lock().unwrap() = update::State::Downloading;
        desk.click(84.0, 704.0);
        assert_eq!(*desk.app.update.lock().unwrap(), update::State::Downloading, "never twice at once");
        *desk.app.update.lock().unwrap() = update::State::Nothing;
        desk.click(84.0, 704.0);
        assert_ne!(*desk.app.update.lock().unwrap(), update::State::Nothing);
    }

    #[test]
    fn sliders_work_from_the_keyboard() {
        let mut desk = Desk::new();
        let before = desk.click(172.0, 567.0).voice.pitch;
        let key = Event::Key { key: Key::ArrowLeft, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        desk.frame(vec![key]);
        assert!(desk.app.shared.settings.lock().unwrap().voice.pitch < before);
    }
}
