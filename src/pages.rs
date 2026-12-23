//! The six pages.
use super::*;
use crate::actor::{MEN, WOMEN};
use crate::dsp::Biquad;
use crate::faces::Mood;
use crate::fx::{PARTS, RACKS, UNITS};
use crate::headset::{EAR_BANDS, Ear};
use crate::look::{Fader, HOVER, Knob, PANEL, RAISED, Slider, bead, rgb};
use crate::update::State;
use crate::voice::{BANDS, Voice, auto_eq};

/// What one is about to do: a voice style and a headset style. The character and the effects stay.
pub const SCENES: [(&str, &str, Icon, Color32, [usize; 2]); 6] = [
    ("Jeu", "On entend tout", Icon::Gamepad, GREEN, [4, 6]),
    ("Appel", "Voix claires", Icon::Bubble, CORAL, [5, 9]),
    ("Stream", "Voix de pro", Icon::Live, ROSE, [3, 6]),
    ("Musique", "Basses et aigus", Icon::Note, AMBER, [0, 1]),
    ("Film", "Son cinéma 3D", Icon::Film, BLUE, [6, 8]),
    ("Nuit", "Volume calme", Icon::Moon, rgb(0xB49BFF), [10, 10]),
];

fn percent(x: f32) -> String {
    format!("{:.0} %", x * 100.0)
}
/// With the long minus sign that the typeface of the numbers has.
fn signed(x: f32) -> String {
    if x == 0.0 { "0".into() } else { format!("{x:+}").replace('-', "–").replace('.', ",") }
}

/// Cuts an area into equal parts.
fn grid(area: Rect, columns: usize, rows: usize, gap: f32) -> Vec<Rect> {
    let count = vec2(columns as f32, rows as f32);
    let size = (area.size() - gap * (count - Vec2::splat(1.0))) / count;
    (0..columns * rows).map(|i| Rect::from_min_size(area.min + vec2((i % columns) as f32, (i / columns) as f32) * (size + Vec2::splat(gap)), size)).collect()
}

/// The parts of a page arrive one after the other, from where the page is in the rail.
fn part<R>(ui: &mut Ui, (open, way): (f32, f32), order: usize, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = if still(ui.ctx()) { 1.0 } else { settle((open - 0.045 * order as f32) / 0.42) };
    if t == 1.0 {
        return ui.scope(add).inner;
    }
    let away = emath::TSTransform::from_translation(vec2(0.0, 24.0 * way * (1.0 - t)));
    let moving = |ui: &mut Ui| {
        // Never quite dark: from one page to the next the window would blink.
        ui.multiply_opacity(0.35 + 0.65 * t);
        add(ui)
    };
    ui.with_visual_transform(away, moving).inner
}

/// The name of the page and what to do there. Returns the room under it.
fn head(ui: &Ui, inside: Rect, title: &str, note: &str) -> Rect {
    let p = ui.painter();
    p.text(inside.min + vec2(0.0, 18.0), Align2::LEFT_CENTER, title, look::title(30.0), INK);
    p.text(inside.min + vec2(1.0, 48.0), Align2::LEFT_CENTER, note, text(14.0), SOFT);
    inside.with_min_y(inside.top() + 72.0)
}

/// A panel with its name. Returns the room under it.
fn block(ui: &Ui, rect: Rect, which: Icon, name: &str, color: Color32) -> Rect {
    let p = ui.painter();
    look::panel(p, rect);
    look::icon(p, rect.min + vec2(27.0, 23.0), 18.0, which, color);
    p.text(rect.min + vec2(44.0, 23.0), Align2::LEFT_CENTER, name, bold(14.5), INK);
    Rect::from_min_max(rect.min + vec2(10.0, 42.0), rect.max - vec2(10.0, 6.0))
}

/// A knob among `n` in a block, from 0 to 100 %.
fn dial(ui: &Ui, room: Rect, [i, n]: [usize; 2], name: &str, what: &str, value: &mut f32, reset: f32, color: Color32, on: bool) -> bool {
    let at = pos2(lerp(room.x_range(), (i as f32 + 0.5) / n as f32), room.center().y);
    look::knob(ui, at, value, Knob { name, what, reset, shown: percent(*value), centered: false, steps: None, color, on, radius: 22.0 })
}

/// The ready-made styles, then the user's own. Returns the height it all takes.
fn styles<T: PartialEq + Copy>(ui: &Ui, area: Rect, presets: &[(&str, T)], mine: &mut Vec<(String, T)>, now: &mut T, color: Color32) -> f32 {
    let mut at = area.min;
    let mut place = |width: f32| {
        if at.x + width > area.right() + 0.5 {
            at = pos2(area.left(), at.y + 37.0);
        }
        let rect = Rect::from_min_size(at, vec2(width, 30.0));
        at.x += width + 7.0;
        rect
    };
    for (name, style) in presets {
        if look::chip(ui, place(look::chip_width(ui, name, false)), name, style == now, color, false)[0] {
            *now = *style;
        }
    }
    let mut dropped = None;
    for (i, (name, style)) in mine.iter().enumerate() {
        let [picked, gone] = look::chip(ui, place(look::chip_width(ui, name, true)), name, style == now, color, true);
        if picked {
            *now = *style;
        }
        dropped = dropped.or(gone.then_some(i));
    }
    if let Some(i) = dropped {
        mine.remove(i);
    }
    at.y + 30.0 - area.top()
}

/// Offers to keep a style that has no name yet. It has a place of its own: nothing else may move
/// while a knob is being turned.
fn keeper<T: PartialEq + Copy>(ui: &mut Ui, right: Pos2, presets: &[(&str, T)], mine: &mut Vec<(String, T)>, now: T, on: bool) {
    const MANY: usize = 6;
    let known = presets.iter().any(|(_, t)| *t == now) || mine.iter().any(|(_, t)| *t == now);
    let offered = on && !known && mine.len() < MANY;
    let shown = glide_on(ui.ctx(), ui.scope_id().with("keeper"), offered);
    if shown < 0.01 {
        return;
    }
    ui.scope(|ui| {
        ui.multiply_opacity(shown);
        let rect = Rect::from_min_size(right - vec2(104.0, 15.0), vec2(104.0, 30.0));
        if look::button(ui, rect, "Garder", Some(Icon::Plus), None) && offered {
            let name = (1..).map(|n| format!("Perso {n}")).find(|name| mine.iter().all(|(taken, _)| taken != name)).unwrap();
            mine.push((name, now));
        }
    });
}

fn style_name<T: PartialEq>(now: &T, presets: &[(&str, T)], mine: &[(String, T)], from: u8) -> String {
    let ready = presets.iter().find(|(_, t)| t == now).map(|(name, _)| name.to_string());
    let kept = || mine.iter().find(|(_, t)| t == now).map(|(name, _)| name.clone());
    ready.or_else(kept).unwrap_or_else(|| format!("{} à ta façon", presets[from as usize % presets.len()].0))
}

/// What has a tone: the voice and the headset.
trait Tone: Copy {
    fn handle(&mut self, i: usize) -> &mut f32;
    fn heard(&self, freq: f32) -> f32;
}
impl Tone for Voice {
    fn handle(&mut self, i: usize) -> &mut f32 {
        self.band(i)
    }
    fn heard(&self, freq: f32) -> f32 {
        self.response_db(freq)
    }
}
impl Tone for Ear {
    fn handle(&mut self, i: usize) -> &mut f32 {
        self.band(i)
    }
    fn heard(&self, freq: f32) -> f32 {
        self.response_db(freq)
    }
}

/// The colour a program is known by, light enough to be read on the dark.
fn colour_of(icon: &apps::Icon) -> Color32 {
    let mut sum = [0f32; 4];
    for pixel in icon.pixels.chunks_exact(4) {
        let [r, g, b] = [0, 1, 2].map(|i| pixel[i] as f32 / 255.0);
        let vivid = (r.max(g).max(b) - r.min(g).min(b)).powi(2);
        sum.iter_mut().zip([r, g, b, 1.0]).for_each(|(sum, x)| *sum += x * vivid);
    }
    if sum[3] < 40.0 {
        return SOFT;
    }
    let [r, g, b] = [0, 1, 2].map(|i| sum[i] / sum[3]);
    let full = 255.0 / r.max(g).max(b);
    let color = Color32::from_rgb((r * full) as u8, (g * full) as u8, (b * full) as u8);
    let light = (0.21 * r + 0.72 * g + 0.07 * b) * full;
    mix(color, INK, (135.0 - light) / (245.0 - light))
}

/// One column of the mixer.
struct Strip<'a> {
    name: &'a str,
    color: Color32,
    /// The volume at the top.
    max: f32,
    /// Where a double click puts it.
    reset: f32,
    level: Level,
}

/// The volume and whether it is silenced. The picture above it is drawn by `picture`.
fn strip(ui: &Ui, rect: Rect, s: Strip, volume: &mut f32, mute: &mut bool, picture: impl FnOnce(&Painter, Pos2)) -> [bool; 2] {
    let (p, x) = (ui.painter(), rect.center().x);
    picture(p, pos2(x, rect.top() + 18.0));
    p.text(pos2(x, rect.top() + 47.0), Align2::CENTER_CENTER, look::short(ui, s.name, text(12.5), rect.width() - 6.0), text(12.5), INK);
    let mut at = *volume / s.max;
    let place = Rect::from_min_max(pos2(x - 42.0, rect.top() + 58.0), pos2(x + 38.0, rect.bottom() - 96.0));
    let fader = Fader { name: s.name, color: s.color, unity: 1.0 / s.max, reset: s.reset / s.max, level: s.level.now, peak: s.level.peak, mute: *mute };
    let moved = look::fader(ui, place, &mut at, fader);
    if moved {
        *volume = at * s.max;
    }
    let (words, color) = if *mute { ("coupé".into(), RED) } else { (percent(*volume), INK) };
    p.text(pos2(x, rect.bottom() - 86.0), Align2::CENTER_CENTER, words, digits(14.0), color);
    let names = ["Couper", "Remettre"].map(|what| format!("{what} : {}", s.name));
    let clicked = look::round(ui, pos2(x, rect.bottom() - 57.0), 17.0, [&names[0], &names[1]], Icon::Speaker, s.color, *mute);
    *mute ^= clicked;
    [moved, clicked]
}

impl App {
    /// What is chosen on a page, for the rail, and whether it changes anything.
    pub fn state_of(&self, page: Page, s: &Settings) -> (String, bool) {
        match page {
            Page::Mixer => {
                let scene = SCENES.iter().find(|(.., [v, e])| s.voice == PRESETS[*v].1 && s.ear == EAR_PRESETS[*e].1);
                (scene.map_or("Tes volumes", |scene| scene.0).into(), true)
            }
            Page::Mic if s.voice.on => (style_name(&s.voice, &PRESETS, &s.mine.voice, s.voice.style), true),
            Page::Ear if s.ear.on => (style_name(&s.ear, &EAR_PRESETS, &s.mine.ear, s.ear.style), true),
            Page::Mic | Page::Ear => ("Éteint".into(), false),
            Page::Voice => (style_name(&s.fx, &CHARACTERS, &s.mine.fx, s.fx.who), !s.fx.idle()),
            Page::Fx => {
                let on: Vec<usize> = (0..12).filter(|i| s.rack.0[*i].on).collect();
                let kept = || s.mine.rack.iter().find(|(_, r)| *r == s.rack).map(|(name, _)| name.clone());
                let known = RACKS.iter().find(|(_, r)| *r == s.rack).map(|(name, _)| name.to_string()).or_else(kept);
                (known.unwrap_or_else(|| if on.len() == 1 { UNITS[on[0]].name.into() } else { format!("{} effets", on.len()) }), !on.is_empty())
            }
            Page::Settings => (String::new(), false),
        }
    }

    // ------------------------------------------------------------ mixer

    pub fn mixer_page(&mut self, ui: &mut Ui, inside: Rect, s: &mut Settings) {
        let open = (self.open, self.way);
        let body = part(ui, open, 0, |ui| head(ui, inside, "Mixeur", "Choisis ce que tu fais, puis règle les volumes si tu veux."));
        let top = body.with_max_y(body.top() + 66.0);
        part(ui, open, 1, |ui| {
            for ((name, what, which, color, [v, e]), rect) in SCENES.into_iter().zip(grid(top, SCENES.len(), 1, 12.0)) {
                let on = s.voice == PRESETS[v].1 && s.ear == EAR_PRESETS[e].1;
                if scene(ui, rect, name, what, which, color, on) {
                    (s.voice, s.ear) = (PRESETS[v].1, EAR_PRESETS[e].1);
                }
            }
        });
        let desk = body.with_min_y(top.bottom() + 16.0);
        const EACH: f32 = 94.0;
        let friends = desk.with_max_x(desk.left() + 3.0 * EACH + 32.0);
        let me = desk.with_min_x(friends.right() + 16.0);
        let strips = |panel: Rect| Rect::from_min_max(panel.min + vec2(16.0, 48.0), panel.max - vec2(16.0, 4.0));
        let column = |area: Rect, i: usize| Rect::from_min_size(area.min + vec2(EACH * i as f32, 0.0), vec2(EACH, area.height()));
        let disc = |which: Icon, color: Color32| {
            move |p: &Painter, at: Pos2| {
                p.circle_filled(at, 17.0, mix(PANEL, color, 0.2));
                look::icon(p, at, 19.0, which, color);
            }
        };
        let programs = self.shared.apps.lock().unwrap().clone();
        part(ui, open, 2, |ui| {
            block(ui, friends, Icon::Bubble, "Tes amis entendent", GREEN);
            let area = strips(friends);
            for (i, (ch, name, which, color)) in [(VOICE, "Ma voix", Icon::Mic, CORAL), (engine::PC, "Son partagé", Icon::Note, AMBER), (VIRTUAL, "Total", Icon::Mixer, GREEN)].into_iter().enumerate() {
                let strip_ = Strip { name, color, max: 2.0, reset: 1.0, level: self.levels[ch] };
                strip(ui, column(area, i), strip_, &mut s.volume[ch], &mut s.mute[ch], disc(which, color));
            }
            let heard: Vec<&str> = programs.iter().filter(|a| s.share.contains(&a.exe)).map(|a| a.name.as_str()).collect();
            let words = if heard.is_empty() { "Clique sur « Amis » sous une application pour qu'ils l'entendent aussi.".into() } else { format!("Ils entendent aussi {}.", heard.join(", ")) };
            let words = look::short(ui, &words, text(12.5), area.width() * 1.9);
            let words = ui.painter().layout(words, text(12.5), FAINT, area.width() - 8.0);
            ui.painter().galley(pos2(area.left() + 4.0, area.bottom() - 19.0 - words.size().y / 2.0), words, FAINT);
        });
        part(ui, open, 3, |ui| {
            block(ui, me, Icon::Headphones, "Tu entends", TEAL);
            let area = strips(me);
            // A double click must never send the headset to its loudest.
            let headset = Strip { name: "Casque", color: TEAL, max: 1.0, reset: s.volume[HEADSET], level: self.levels[HEADSET] };
            strip(ui, column(area, 0), headset, &mut s.volume[HEADSET], &mut s.mute[HEADSET], disc(Icon::Headphones, TEAL));
            ui.painter().vline(area.left() + EACH + 8.0, area.top() + 4.0..=area.bottom() - 12.0, Stroke::new(1.0, veil(0.08)));
            let rest = area.with_min_x(area.left() + EACH + 17.0);
            if programs.is_empty() {
                let p = ui.painter();
                look::icon(p, rest.center() - vec2(0.0, 44.0), 40.0, Icon::Note, FAINT);
                let words = "Lance une musique, un jeu ou une vidéo :\nchaque application aura son propre volume ici.";
                p.text(rest.center() + vec2(0.0, 6.0), Align2::CENTER_CENTER, words, text(14.0), SOFT);
                return;
            }
            ui.scope_builder(UiBuilder::new().max_rect(rest), |ui| {
                ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
                    let (all, _) = ui.allocate_exact_size(vec2(EACH * programs.len() as f32, rest.height()), Sense::hover());
                    for (i, app) in programs.iter().enumerate() {
                        ui.push_id(&app.exe, |ui| self.program(ui, column(all, i), app, s));
                    }
                });
            });
        });
    }

    /// The volume of one program, and whether friends hear it too.
    fn program(&mut self, ui: &Ui, rect: Rect, app: &apps::App, s: &mut Settings) {
        let load = || {
            let icon = app.icon.as_ref()?;
            let image = ColorImage::from_rgba_premultiplied([icon.size; 2], &icon.pixels);
            Some((ui.ctx().load_texture(&app.exe, image, TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear))), colour_of(icon)))
        };
        let picture = self.pictures.entry(app.exe.clone()).or_insert_with(load).clone();
        let color = picture.as_ref().map_or(SOFT, |(_, color)| *color);
        let (mut volume, mut mute) = (app.volume, app.mute);
        let level = self.programs.get(&app.exe).copied().unwrap_or_default();
        let look_ = Strip { name: &app.name, color, max: 1.0, reset: 1.0, level };
        let [moved, clicked] = strip(ui, rect, look_, &mut volume, &mut mute, |p, at| match &picture {
            Some((texture, _)) => {
                p.image(texture.id(), Rect::from_center_size(at, Vec2::splat(32.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => {
                p.circle_filled(at, 17.0, RAISED);
                look::icon(p, at, 19.0, Icon::Speaker, SOFT);
            }
        });
        if moved || clicked {
            let order = if moved { apps::Order::Volume(app.exe.clone(), volume) } else { apps::Order::Mute(app.exe.clone(), mute) };
            self.shared.orders.lock().unwrap().push(order);
            // Already true on screen, before Windows has answered.
            for a in self.shared.apps.lock().unwrap().iter_mut().filter(|a| a.exe == app.exe) {
                (a.volume, a.mute) = (volume, mute);
            }
        }
        // In a call friends would hear themselves back.
        if !apps::is_call(&app.exe) {
            let on = s.share.contains(&app.exe);
            if look::chip(ui, Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 20.0), vec2(62.0, 26.0)), "Amis", on, GREEN, false)[0] {
                if on { s.share.retain(|exe| *exe != app.exe) } else { s.share.push(app.exe.clone()) }
            }
        }
    }

    // ------------------------------------------------------------ microphone

    pub fn mic_page(&mut self, ui: &mut Ui, inside: Rect, s: &mut Settings) {
        let (open, color, v) = ((self.open, self.way), CORAL, &mut s.voice);
        let mut moved = false;
        let body = part(ui, open, 0, |ui| {
            let (left, _) = look::switch(ui, pos2(inside.right(), inside.top() + 20.0), "micro actif", "Actif", &mut v.on, color);
            keeper(ui, pos2(left - 16.0, inside.top() + 20.0), &PRESETS, &mut s.mine.voice, *v, v.on);
            head(ui, inside, "Ton micro", "Choisis un style, puis ajuste si tu veux.")
        });
        let taken = part(ui, open, 1, |ui| styles(ui, body, &PRESETS, &mut s.mine.voice, v, color));
        let low = body.with_min_y(body.bottom() - 152.0);
        let graph = Rect::from_min_max(pos2(body.left(), body.top() + taken + 14.0), pos2(body.right(), low.top() - 14.0));
        let auto = auto_eq([0, 1, 2, 3].map(|i| f32::from_bits(self.shared.auto_tone[i].load(Relaxed))));
        moved |= part(ui, open, 2, |ui| self.tone(ui, graph, bridge::MIC, v, &BANDS, &auto, v.on, color));
        part(ui, open, 3, |ui| {
            let (on, start) = (v.on, PRESETS[v.style as usize % PRESETS.len()].1);
            let [left, right] = [0, 1].map(|i| grid(low, 2, 1, 14.0)[i]);
            let room = block(ui, left, Icon::Shield, "Anti-bruit IA", color);
            let removed = self.spectra[bridge::MIC].removed;
            let (words, ink) = match () {
                _ if !on || v.clean < 0.01 => ("éteint".into(), FAINT),
                _ if removed < 3.0 => ("à l'écoute".into(), SOFT),
                _ => (format!("{removed:.0} dB de bruit en moins"), GREEN),
            };
            let end = left.right_top() + vec2(-18.0, 23.0);
            let words = ui.painter().text(end, Align2::RIGHT_CENTER, words, digits(13.0), ink);
            ui.painter().circle_filled(words.left_center() - vec2(11.0, 0.0), 3.5, ink);
            moved |= dial(ui, room, [0, 3], "Bruits", "Clavier, ventilateur, rue : l'IA ne garde que ta voix.", &mut v.clean, start.clean, color, on);
            moved |= dial(ui, room, [1, 3], "Écho de la pièce", "Enlève la résonance de ta chambre, comme si tu étais plus près du micro.", &mut v.room, start.room, color, on);
            moved |= dial(ui, room, [2, 3], "Silences", "Ferme le micro entre tes phrases.", &mut v.hush, start.hush, color, on);
            let room = block(ui, right, Icon::Wand, "Finition", color);
            moved |= dial(ui, room, [0, 4], "Chaleur", "Un ampli à lampe : une voix plus ronde.", &mut v.warmth, start.warmth, color, on);
            moved |= dial(ui, room, [1, 4], "Volume régulier", "Le même volume, que tu parles fort ou doucement.", &mut v.steady, start.steady, color, on);
            moved |= dial(ui, room, [2, 4], "« S » adoucis", "Calme les « S » et les « CH » qui sifflent.", &mut v.soft_s, start.soft_s, color, on);
            moved |= dial(ui, room, [3, 4], "Studio auto", "Écoute ta voix et l'amène au niveau d'un studio.", &mut v.studio, start.studio, color, on);
        });
        s.voice.on |= moved;
    }

    /// The tone, drawn over the sound it changes, with one handle for each band.
    #[allow(clippy::too_many_arguments)]
    fn tone<T: Tone>(&mut self, ui: &Ui, rect: Rect, side: usize, t: &mut T, bands: &[(&str, f32)], auto: &[Biquad], on: bool, color: Color32) -> bool {
        const N: usize = 160;
        const REACH: f32 = 22.0;
        let (ctx, p) = (ui.ctx(), ui.painter());
        look::panel(p, rect);
        let plot = Rect::from_min_max(rect.min + vec2(16.0, 12.0), rect.max - vec2(48.0, 54.0));
        let y_at = |db: f32| lerp(plot.bottom()..=plot.top(), (db / REACH / 2.0 + 0.5).clamp(0.0, 1.0));
        let db_at = |y: f32| ((plot.bottom() - y) / plot.height() - 0.5) * 2.0 * REACH;
        let auto = |freq: f32| auto.iter().map(|b| b.response_db(freq)).sum::<f32>();
        let lit = glide_on(ctx, Id::unique(("tone", side)), on);
        let color = mix(FAINT, color, lit);

        for db in [-12.0, 0.0, 12.0] {
            p.hline(plot.x_range(), y_at(db), Stroke::new(1.0, veil(if db == 0.0 { 0.13 } else { 0.05 })));
            let words = if db == 0.0 { "0 dB".into() } else { signed(db) };
            p.text(pos2(rect.right() - 12.0, y_at(db)), Align2::RIGHT_CENTER, words, digits(11.0), FAINT);
        }
        self.spectra[side].paint(p, plot, color, 1.0);
        let mut x = plot.left() + 6.0;
        for (words, color) in [("Avant", FAINT), ("Après", color)] {
            p.circle_filled(pos2(x, plot.top() + 10.0), 4.0, color);
            x = p.text(pos2(x + 10.0, plot.top() + 10.0), Align2::LEFT_CENTER, words, text(12.5), SOFT).right() + 20.0;
        }

        let mut handles = vec![];
        let mut moved = false;
        for (i, (name, freq)) in bands.iter().enumerate() {
            let x = lerp(plot.x_range(), scopes::place_of(*freq));
            // The curve goes where the mouse is: what this band has to add to the others.
            let mut rest = *t;
            let value = std::mem::take(rest.handle(i));
            let flat = rest.heard(*freq);
            let [up, down] = [1.0, -1.0].map(|v| {
                let mut full = rest;
                *full.handle(i) = v;
                full.heard(*freq) - flat
            });
            let mut at = value / 2.0 + 0.5;
            let column = Rect::from_x_y_ranges(x - 48.0..=x + 48.0, plot.y_range());
            let r = look::drag(ui, column, "band", name, &mut at, 0.5, |mouse| {
                let wanted = db_at(mouse.y) - flat - auto(*freq);
                (if wanted > 0.0 { wanted / up } else { -wanted / down }) / 2.0 + 0.5
            });
            if r.changed() {
                // Steps of 5, so that zero is easy to land on.
                *t.handle(i) = ((at - 0.5) * 40.0).round() / 20.0;
                moved = true;
            }
            handles.push((r, x, *freq));
        }

        let held = handles.iter().any(|(r, ..)| r.dragged());
        let curve = &mut self.curves[side];
        let wanted: Vec<f32> = (0..N).map(|i| scopes::freq_at(i as f32 / (N - 1) as f32)).map(|freq| if on || moved { t.heard(freq) + auto(freq) } else { 0.0 }).collect();
        if curve.len() != N {
            curve.clone_from(&wanted);
        }
        let step = look::ease(ctx, if held { 45.0 } else { 13.0 });
        let far = curve.iter().zip(&wanted).map(|(at, to)| (at - to).abs()).fold(0.0, f32::max);
        curve.iter_mut().zip(&wanted).for_each(|(at, to)| *at += (to - *at) * if far < 0.05 { 1.0 } else { step });
        if far >= 0.05 {
            ctx.request_repaint();
        }
        let line: Vec<Pos2> = curve.iter().enumerate().map(|(i, db)| pos2(lerp(plot.x_range(), i as f32 / (N - 1) as f32), y_at(*db))).collect();
        p.add(Shape::line(line.clone(), Stroke::new(8.0, color.gamma_multiply(0.14))));
        p.add(Shape::line(line.clone(), Stroke::new(2.6, mix(color, INK, 0.6))));
        for (i, (r, x, freq)) in handles.iter().enumerate() {
            let top = line[(scopes::place_of(*freq) * (N - 1) as f32).round() as usize].y;
            let [_, near, _] = look::feel(ui, r, false);
            p.vline(*x, top..=plot.bottom(), Stroke::new(1.0, veil(0.14 + 0.3 * near)));
            bead(ui, r, pos2(*x, top), 9.0, color, near);
            p.text(pos2(*x, rect.bottom() - 36.0), Align2::CENTER_CENTER, bands[i].0, bold(13.0), mix(SOFT, INK, near));
            p.text(pos2(*x, rect.bottom() - 18.0), Align2::CENTER_CENTER, signed((*t.handle(i) * 100.0).round()), digits(13.0), mix(FAINT, INK, 0.45 + 0.55 * near));
        }
        moved
    }

    // ------------------------------------------------------------ characters

    pub fn voice_page(&mut self, ui: &mut Ui, inside: Rect, s: &mut Settings) {
        let open = (self.open, self.way);
        let changed = s.fx.who != 0 || !s.fx.idle();
        let body = part(ui, open, 0, |ui| {
            let shown = glide_on(ui.ctx(), Id::unique("back"), changed);
            if shown > 0.01 {
                ui.scope(|ui| {
                    ui.multiply_opacity(shown);
                    let rect = Rect::from_min_size(pos2(inside.right() - 188.0, inside.top() + 2.0), vec2(188.0, 38.0));
                    if look::button(ui, rect, "Revenir à ma voix", Some(Icon::Mic), Some(CORAL)) {
                        s.fx = CHARACTERS[0].1;
                    }
                });
            }
            head(ui, inside, "Changer de voix", "Choisis qui tu deviens. Ta façon de parler reste la tienne.")
        });
        let stage = body.with_max_x(body.left() + 404.0);
        part(ui, open, 1, |ui| self.stage(ui, stage, s));
        part(ui, open, 2, |ui| {
            let mut gallery = body.with_min_x(stage.right() + 16.0);
            if !s.mine.fx.is_empty() {
                let taken = styles(ui, gallery, &[], &mut s.mine.fx, &mut s.fx, ROSE);
                gallery.min.y += taken + 10.0;
            }
            for (who, rect) in grid(gallery, 5, 5, 9.0).into_iter().enumerate() {
                if self.face_card(ui, rect, who as u8, s.fx.who == who as u8) {
                    s.fx = CHARACTERS[who].1;
                }
            }
        });
    }

    /// Eyes that close now and then, each at its own time.
    fn blink(&self, who: u8) -> f32 {
        let t = (self.clock + who as f32 * 1.37) % 4.6;
        if t < 0.17 { (t / 0.17 * std::f32::consts::PI).sin() } else { 0.0 }
    }

    /// The chosen character, alive, and what it is made of.
    fn stage(&mut self, ui: &mut Ui, rect: Rect, s: &mut Settings) {
        let (ctx, f) = (ui.ctx().clone(), &mut s.fx);
        let color = faces::tint(f.who);
        self.lively = true;
        look::panel(ui.painter(), rect);
        const ROW: f32 = 33.0;
        let parts = Rect::from_min_max(pos2(rect.left() + 20.0, rect.bottom() - 6.0 * ROW - 12.0), pos2(rect.right() - 20.0, rect.bottom() - 12.0));
        let room = Rect::from_min_max(rect.min, pos2(rect.right(), parts.top() - 76.0));

        // It jumps in when it changes.
        if self.shown.0 != f.who {
            self.shown = (f.who, 0.0);
        }
        let t = self.shown.1;
        let pop = if still(&ctx) { 1.0 } else { 1.0 - 0.3 * (-9.0 * t).exp() * (17.0 * t).cos() };
        if t < 0.8 && !still(&ctx) {
            ctx.request_repaint();
        }
        let radius = (room.height() * 0.385).min(rect.width() * 0.34);
        let center = room.center() + vec2(0.0, 12.0);
        let p = ui.painter();
        let mouse = ctx.pointer_hover_pos().map_or(Vec2::ZERO, |m| (m - center) / 260.0);
        let ring = |p: &Painter| self.spectra[bridge::MIC].ring(p, center, radius + 8.0, radius * 0.42, color.gamma_multiply(0.6));
        ring(p);
        let edge = Stroke::new(3.0, mix(PANEL, color, 0.75));
        p.circle_filled(center, radius, mix(PANEL, color, 0.5));
        look::arc(p, center, radius, 0.5, 1.0, edge);
        p.circle_filled(center - vec2(0.0, radius * 0.18), radius * 0.72, mix(PANEL, color, 0.6));
        let clip = Rect::from_min_max(center - Vec2::splat(radius * 1.3), center + Vec2::splat(radius));
        let mood = Mood { mouth: self.mouth, blink: self.blink(0), gaze: mouse.clamp(Vec2::splat(-1.0), Vec2::splat(1.0)), time: self.clock };
        let face = faces::face(center + vec2(0.0, radius * (0.06 + 0.5 * (1.0 - pop))), radius * 1.86 * pop, f.who, mood, 1.0 / p.pixels_per_point());
        p.with_clip_rect(clip.intersect(p.clip_rect())).add(face);
        // The shoulders stay inside the circle, the hair may come out of it.
        let mut frame = Mesh::default();
        for i in 0..=48 {
            let way = Vec2::angled(i as f32 / 48.0 * std::f32::consts::PI);
            frame.colored_vertex(center + way * radius, PANEL);
            frame.colored_vertex(center + way * radius * 1.44, PANEL);
            if i > 0 {
                let n = i * 2;
                frame.add_triangle(n - 2, n - 1, n);
                frame.add_triangle(n - 1, n, n + 1);
            }
        }
        let lower = p.with_clip_rect(rect.with_min_y(center.y).intersect(p.clip_rect()));
        lower.add(frame);
        ring(&lower);
        look::arc(p, center, radius, 0.0, 0.5, edge);

        let name = style_name(f, &CHARACTERS, &s.mine.fx, f.who);
        p.text(pos2(rect.center().x, room.bottom() + 12.0), Align2::CENTER_CENTER, name, look::title(23.0), INK);
        keeper(ui, rect.right_top() + vec2(-14.0, 29.0), &CHARACTERS, &mut s.mine.fx, *f, true);

        if f.real > 0 {
            // Several people can play the same character.
            let (first, many) = if f.real > WOMEN { (WOMEN + 1, MEN) } else { (1, WOMEN) };
            let state = update::VOICES.lock().unwrap().clone();
            let words = match state {
                State::Downloading => "Téléchargement…".into(),
                State::Failed(_) => "Réessayer".into(),
                _ => format!("Voix {} sur {many}", f.real - first + 1),
            };
            let button = Rect::from_min_size(rect.left_top() + vec2(14.0, 14.0), vec2(128.0, 30.0));
            if look::button_as(ui, button, "autre voix", &words, None, None) {
                match state {
                    State::Downloading => {}
                    State::Failed(_) => *update::VOICES.lock().unwrap() = State::Nothing,
                    _ => f.real = first + (f.real - first + 1) % many,
                }
            }
        }

        let on = !f.idle();
        let row = Rect::from_min_size(pos2(parts.left(), parts.top() - 42.0), vec2(parts.width(), 30.0));
        let shown = percent(f.amount);
        look::slider(ui, row, &mut f.amount, Slider { name: "Intensité", reset: 1.0, shown, centered: false, color, on, room: [72.0, 50.0] });
        let mut start = CHARACTERS[f.who as usize % CHARACTERS.len()].1;
        let start = start.parts().map(|v| *v);
        for (i, ((value, (name, low, high, min)), start)) in f.parts().into_iter().zip(PARTS).zip(start).enumerate() {
            let cell = Rect::from_min_size(parts.min + vec2((i / 6) as f32 * (parts.width() / 2.0 + 12.0), (i % 6) as f32 * ROW), vec2(parts.width() / 2.0 - 12.0, ROW - 2.0));
            let span = if min < 0.0 { -2.0 * min } else { 1.0 };
            let word = if *value < 0.0 { low } else { high };
            let shown = match *value {
                v if min == 0.0 => percent(v),
                0.0 => "normale".into(),
                v if min == -1.0 => format!("{word} {}", percent(v.abs())),
                v => format!("{word} {}", signed(v)),
            };
            let mut at = (*value - min) / span;
            if look::slider(ui, cell, &mut at, Slider { name, reset: (start - min) / span, shown, centered: min < 0.0, color, on: on && *value != 0.0, room: [0.0; 2] }) {
                // Half semitones, or hundredths.
                let steps = if min < -1.0 { 2.0 } else { 100.0 };
                *value = ((min + at * span) * steps).round() / steps;
            }
        }
    }

    fn face_card(&mut self, ui: &Ui, rect: Rect, who: u8, on: bool) -> bool {
        let (name, color) = (CHARACTERS[who as usize].0, faces::tint(who));
        let r = look::touch(ui, rect, "face", name, Sense::click());
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
        let [lit, near, press] = look::feel(ui, &r, on);
        let shape = rect.shrink(2.0 * press);
        let p = ui.painter();
        let light = r.hover_pos().unwrap_or(shape.center_top() + vec2(0.0, shape.height() * 0.4));
        let back = |strength: f32| mix(PANEL, color, strength + 0.16 * near + 0.2 * lit);
        look::lit_rect(p, shape, 14.0, light, [back(0.42), back(0.2)]);
        let picture = shape.with_max_y(shape.bottom() - 22.0);
        // It speaks when the mouse comes, or when it is the voice in use.
        let talks = near * (0.3 + 0.3 * (self.clock * 13.0).sin() * (self.clock * 4.1).sin());
        let lively = on || near > 0.0;
        let mood = Mood { mouth: if on { self.mouth } else { talks }, blink: self.blink(who), gaze: Vec2::ZERO, time: if lively { self.clock } else { 0.0 } };
        let size = picture.height().min(picture.width()) * (1.0 + 0.09 * near);
        let (at, pixel) = (picture.center() + vec2(0.0, 6.0 - 2.0 * near), 1.0 / p.pixels_per_point());
        let draw = || Arc::new(faces::face(at, size, who, mood, pixel));
        let face = if lively || mood.blink > 0.0 {
            draw()
        } else {
            // Most of them do nothing most of the time: they are drawn once.
            let same = [at.x, at.y, size, pixel];
            let kept = self.asleep.entry(who).or_insert_with(|| (same, draw()));
            if kept.0 != same {
                *kept = (same, draw());
            }
            kept.1.clone()
        };
        p.with_clip_rect(picture.intersect(p.clip_rect())).add(face);
        p.text(pos2(shape.center().x, shape.bottom() - 11.5), Align2::CENTER_CENTER, name, bold(12.0), mix(SOFT, INK, near.max(lit)));
        if lit > 0.0 {
            p.rect_stroke(shape, 14, Stroke::new(2.5, mix(color, INK, 0.25).gamma_multiply(lit)), StrokeKind::Inside);
        }
        look::focus_ring(ui, &r, rect, 14.0);
        r.clicked()
    }

    // ------------------------------------------------------------ effects

    pub fn fx_page(&mut self, ui: &mut Ui, inside: Rect, s: &mut Settings) {
        let (open, color) = ((self.open, self.way), AMBER);
        let any = s.rack.0.iter().any(|m| m.on);
        let body = part(ui, open, 0, |ui| {
            keeper(ui, pos2(inside.right(), inside.top() + 20.0), &RACKS, &mut s.mine.rack, s.rack, any);
            head(ui, inside, "Effets", "Prends une ambiance toute faite, ou allume les effets un par un. Ils s'ajoutent à ta voix.")
        });
        let taken = part(ui, open, 1, |ui| styles(ui, body, &RACKS, &mut s.mine.rack, &mut s.rack, color));
        let area = body.with_min_y(body.top() + taken + 12.0);
        for (i, (unit, rect)) in UNITS.iter().zip(grid(area, 4, 3, 10.0)).enumerate() {
            let m = &mut s.rack.0[i];
            part(ui, open, 2 + i / 4, |ui| {
                ui.push_id(i, |ui| {
                    let alive = glide_on(ui.ctx(), ui.scope_id().with("alive"), m.on);
                    let p = ui.painter();
                    let r = look::touch(ui, rect.with_max_y(rect.bottom() - 74.0), "module", unit.name, Sense::click());
                    let near = glide_on(ui.ctx(), r.id.with("near"), r.hovered());
                    p.rect_filled(rect, 16, mix(mix(PANEL, HOVER, 0.35 * near), color, 0.09 * alive));
                    p.rect_stroke(rect, 16, Stroke::new(1.0, mix(veil(0.045), color, 0.35 * alive)), StrokeKind::Inside);
                    p.text(rect.min + vec2(16.0, 20.0), Align2::LEFT_CENTER, unit.name, bold(14.0), mix(SOFT, INK, alive.max(near)));
                    m.on ^= r.clicked();
                    look::switch(ui, pos2(rect.right() - 12.0, rect.top() + 20.0), unit.name, "", &mut m.on, color);
                    let scope = Rect::from_min_max(rect.min + vec2(14.0, 36.0), pos2(rect.right() - 14.0, rect.bottom() - 74.0));
                    // It wakes up under the mouse, to show what it would do.
                    let awake = alive.max(0.6 * near);
                    if !still(ui.ctx()) {
                        self.turns[i] += look::dt(ui.ctx()) * alive.max(near);
                    }
                    self.lively |= awake > 0.0;
                    scopes::effect(&p.with_clip_rect(scope.expand(2.0).intersect(p.clip_rect())), scope, i, m.k, awake, self.turns[i], color);
                    for (j, (name, show)) in unit.knobs.iter().enumerate() {
                        let at = pos2(lerp(rect.x_range(), (j as f32 + 0.5) / 3.0) + (1.0 - j as f32) * 3.0, rect.bottom() - 37.0);
                        let shown = show.text(m.k[j]);
                        let knob = Knob { name, what: "", reset: unit.start[j], shown, centered: false, steps: show.steps(), color, on: m.on, radius: 12.0 };
                        m.on |= look::knob(ui, at, &mut m.k[j], knob);
                    }
                    r.on_hover_text(unit.what);
                });
            });
        }
    }

    // ------------------------------------------------------------ headset

    pub fn ear_page(&mut self, ui: &mut Ui, inside: Rect, s: &mut Settings) {
        let (open, color, e) = ((self.open, self.way), TEAL, &mut s.ear);
        let mut moved = false;
        let body = part(ui, open, 0, |ui| {
            let (left, clicked) = look::switch(ui, pos2(inside.right(), inside.top() + 20.0), "casque actif", "Actif", &mut e.on, color);
            if clicked {
                *self.shared.ear_error.lock().unwrap() = None;
            }
            keeper(ui, pos2(left - 16.0, inside.top() + 20.0), &EAR_PRESETS, &mut s.mine.ear, *e, e.on);
            head(ui, inside, "Ton casque", "Tout le son du PC passe par ici, rien que pour toi.")
        });
        let taken = part(ui, open, 1, |ui| styles(ui, body, &EAR_PRESETS, &mut s.mine.ear, e, color));
        let low = body.with_min_y(body.bottom() - 152.0);
        let graph = Rect::from_min_max(pos2(body.left(), body.top() + taken + 14.0), pos2(body.right(), low.top() - 14.0));
        moved |= part(ui, open, 2, |ui| self.tone(ui, graph, bridge::HEADSET, e, &EAR_BANDS, &[], e.on, color));
        part(ui, open, 3, |ui| {
            let (on, start) = (e.on, EAR_PRESETS[e.style as usize % EAR_PRESETS.len()].1);
            const SMALL: f32 = 206.0;
            let cinema = low.with_max_x(low.right() - 2.0 * (SMALL + 14.0));
            let volume = Rect::from_min_size(pos2(cinema.right() + 14.0, low.top()), vec2(SMALL, low.height()));
            let comfort = volume.translate(vec2(SMALL + 14.0, 0.0));
            let room = block(ui, cinema, Icon::Film, "Cinéma 3D", color);
            let picture = Rect::from_min_max(pos2(cinema.right() - 196.0, cinema.top() + 10.0), cinema.max - vec2(12.0, 10.0));
            let alive = glide_on(ui.ctx(), Id::unique("cinema"), on);
            self.lively |= on && e.cinema > 0.0;
            scopes::cinema(ui.painter(), picture, e, alive, self.clock, self.levels[HEADSET].now, color);
            let room = room.with_max_x(picture.left() - 4.0);
            moved |= dial(ui, room, [0, 3], "Son 3D", "Le son vient de tout autour de toi, comme au cinéma.", &mut e.cinema, start.cinema, color, on);
            moved |= dial(ui, room, [1, 3], "Salle", "D'une petite pièce à une grande salle.", &mut e.hall, start.hall, color, on);
            moved |= dial(ui, room, [2, 3], "Largeur", "Écarte la gauche et la droite.", &mut e.width, start.width, color, on);
            let room = block(ui, volume, Icon::Speaker, "Volume", color);
            moved |= dial(ui, room, [0, 2], "Régulier", "Les explosions moins fort, les dialogues plus fort.", &mut e.steady, start.steady, color, on);
            moved |= dial(ui, room, [1, 2], "Sons faibles", "Fait ressortir les pas et les chuchotements.", &mut e.faint, start.faint, color, on);
            let room = block(ui, comfort, Icon::Headphones, "Confort", color);
            moved |= dial(ui, room, [0, 2], "Repos", "Mélange un peu la gauche et la droite, comme des enceintes : moins fatigant.", &mut e.relax, start.relax, color, on);
            let mut at = e.balance / 2.0 + 0.5;
            let shown = match (e.balance * 100.0).round() {
                0.0 => "centre".into(),
                b if b < 0.0 => format!("gauche {:.0}", -b),
                b => format!("droite {b:.0}"),
            };
            let knob = Knob { name: "Balance", what: "Si tu entends mieux d'une oreille que de l'autre.", reset: 0.5, shown, centered: true, steps: None, color, on, radius: 22.0 };
            if look::knob(ui, pos2(lerp(room.x_range(), 0.75), room.center().y), &mut at, knob) {
                e.balance = ((at - 0.5) * 200.0).round() / 100.0;
                moved = true;
            }
        });
        s.ear.on |= moved;
    }

    // ------------------------------------------------------------ settings

    pub fn settings_page(&mut self, ui: &mut Ui, inside: Rect, s: &mut Settings) {
        let open = (self.open, self.way);
        let body = part(ui, open, 0, |ui| head(ui, inside, "Réglages", "Velours trouve tes appareils tout seul. Change-les seulement si besoin."));
        let nvidia = s.nvidia || s.cable.is_some() && !self.ready[bridge::MIC];
        let rows = 4 + nvidia as usize;
        let tall = ((body.height() - 54.0) / rows as f32).min(84.0);
        let all = body.with_max_y(body.top() + tall * rows as f32);
        part(ui, open, 1, |ui| {
            look::panel(ui.painter(), all);
            let row = |ui: &Ui, i: usize, name: &str, note: &str| {
                let (p, y) = (ui.painter(), all.top() + tall * (i as f32 + 0.5));
                if i > 0 {
                    p.hline(all.left() + 20.0..=all.right() - 20.0, y - tall / 2.0, Stroke::new(1.0, veil(0.06)));
                }
                p.text(pos2(all.left() + 22.0, y - 10.0), Align2::LEFT_CENTER, name, bold(15.0), INK);
                p.text(pos2(all.left() + 22.0, y + 11.0), Align2::LEFT_CENTER, note, text(12.5), FAINT);
                Rect::from_x_y_ranges(all.left() + 292.0..=all.right() - 20.0, y - 19.0..=y + 19.0)
            };
            let devices = self.shared.devices.lock().unwrap().clone();
            let place = row(ui, 0, "Micro", "Celui dans lequel tu parles");
            self.device(ui, place, bridge::MIC, &devices.inputs, &mut s.mic, s.nvidia.then_some("En pause : Voix Studio"));
            let place = row(ui, 1, "Casque", "Là où tu écoutes");
            self.device(ui, place, bridge::HEADSET, &devices.outputs, &mut s.headset, (!s.ear.on).then_some("Prêt, mais éteint"));
            let place = row(ui, 2, "Raccourci micro", "Le coupe et le rouvre, même en jeu");
            self.shortcut(ui, place, &mut s.hotkey);
            let place = row(ui, 3, "Lancer avec Windows", "Caché près de l'horloge, prêt à servir");
            let mut on = self.starts;
            if look::switch(ui, place.right_center(), "lancer avec windows", if on { "Oui" } else { "Non" }, &mut on, GREEN).1 {
                tray::start_with_windows(on);
                self.starts = tray::starts_with_windows();
            }
            if nvidia {
                let place = row(ui, 4, "Voix Studio NVIDIA", "Sur la carte graphique, avec un micro virtuel");
                let label = if s.nvidia && self.shared.nvidia_mic.lock().unwrap().is_none() { "Démarrage…" } else { "" };
                if look::switch(ui, place.right_center(), "nvidia", label, &mut s.nvidia, GREEN).1 {
                    self.shared.nvidia_error.lock().unwrap().take();
                }
            }
        });
        part(ui, open, 2, |ui| {
            let y = all.bottom() + 28.0;
            ui.painter().text(pos2(all.left() + 22.0, y), Align2::LEFT_CENTER, "Gratuit et à code ouvert. Anti-bruit : DeepFilterNet 3, de Hendrik Schröter. Vraies voix : Beatrice 2, de Project Beatrice.", text(12.5), FAINT);
            if look::button(ui, Rect::from_min_size(pos2(all.right() - 146.0, y - 16.0), vec2(126.0, 32.0)), "Voir le code", None, None) {
                self.act("https://github.com/ogalax796-ai/velours", s);
            }
        });
    }

    /// One device: which one, and whether the effects are inside.
    fn device(&self, ui: &mut Ui, place: Rect, side: usize, list: &[(String, String)], picked: &mut Option<String>, paused: Option<&str>) {
        let label = ["Micro", "Casque"][side];
        ui.scope_builder(UiBuilder::new().max_rect(place.with_max_x(place.left() + 330.0)), |ui| {
            let name = list.iter().find(|(id, _)| Some(id) == picked.as_ref()).map_or("Aucun", |(_, name)| name);
            let menu = ComboBox::from_id_salt(label).width(330.0).truncate().selected_text(name).show_ui(ui, |ui| {
                for (id, name) in list {
                    ui.selectable_value(picked, Some(id.clone()), name);
                }
            });
            menu.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{label} : {name}")));
            if menu.response.clicked() {
                self.shared.rescan.store(true, Relaxed);
            }
        });
        let busy = matches!(*self.shared.making.lock().unwrap(), direct::State::Busy(_));
        let linked = self.shared.linked[side].load(Relaxed);
        let (color, words, act) = match () {
            _ if picked.is_none() => (FAINT, "Rien n'est branché", ""),
            _ if busy => (BLUE, "Installation…", ""),
            _ if !self.ready[side] => (AMBER, "Pas encore activé", "Activer"),
            _ if linked => (GREEN, "Prêt", "Retirer"),
            _ => paused.map_or((RED, "Ne répond pas", "Réparer"), |why| (SOFT, why, "Retirer")),
        };
        let p = ui.painter();
        p.circle_filled(pos2(place.left() + 354.0, place.center().y), 4.5, color);
        p.text(pos2(place.left() + 368.0, place.center().y), Align2::LEFT_CENTER, words, text(13.5), INK);
        let Some(id) = picked.as_ref().filter(|_| !act.is_empty()) else { return };
        ui.push_id(side, |ui| {
            if look::button(ui, place.with_min_x(place.right() - 104.0).shrink2(vec2(0.0, 1.0)), act, None, (act != "Retirer").then_some(color)) {
                direct::start(self.shared.clone(), id.clone(), act != "Retirer");
            }
        });
    }

    /// The keys that cut the microphone from anywhere.
    fn shortcut(&mut self, ui: &mut Ui, place: Rect, keys: &mut Vec<u8>) {
        const ESCAPE: u8 = 27;
        const WAIT: u8 = 0;
        if let Some(caught) = &mut self.catching {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
            let down = engine::keys_down();
            if caught.contains(&WAIT) {
                // The key that opened this must first be let go.
                if down.is_empty() {
                    caught.clear();
                }
            } else if down.contains(&ESCAPE) {
                self.catching = None;
            } else if down.is_empty() && !caught.is_empty() {
                keys.clone_from(caught);
                self.catching = None;
            } else {
                let new: Vec<u8> = down.into_iter().filter(|k| !caught.contains(k)).collect();
                caught.extend(new);
            }
        }
        let y = place.center().y;
        let catching = self.catching.is_some();
        let shown: Vec<u8> = self.catching.as_ref().unwrap_or(keys).iter().copied().filter(|k| *k != WAIT).collect();
        let p = ui.painter();
        let mut x = place.left();
        for (i, key) in shown.iter().enumerate() {
            if i > 0 {
                x = p.text(pos2(x + 7.0, y), Align2::LEFT_CENTER, "+", text(14.0), FAINT).right() + 7.0;
            }
            let words = p.layout_no_wrap(engine::key_name(*key), bold(13.0), INK);
            let cap = Rect::from_min_size(pos2(x, y - 15.0), vec2(words.size().x + 22.0, 30.0));
            p.rect_filled(cap.translate(vec2(0.0, 2.0)), 8, Color32::from_black_alpha(120));
            p.rect_filled(cap, 8, if catching { mix(HOVER, CORAL, 0.35) } else { HOVER });
            p.galley(cap.center() - words.size() / 2.0, words, INK);
            x = cap.right();
        }
        // A key used for writing would cut the microphone in the middle of a message.
        let typed = !keys.is_empty() && keys.iter().all(|k| matches!(k, 8..=16 | 32 | 48..=90 | 186..=226));
        let words = match () {
            _ if catching && shown.is_empty() => "Appuie sur les touches que tu veux. Échap pour annuler.",
            _ if catching => "Relâche pour garder.",
            _ if shown.is_empty() => "Aucun pour l'instant",
            _ if typed => "Attention, il se déclenche aussi quand tu écris.",
            _ => "",
        };
        let gap = if shown.is_empty() { 0.0 } else { 16.0 };
        p.text(pos2(x + gap, y), Align2::LEFT_CENTER, words, text(13.5), if typed && !catching { AMBER } else { SOFT });
        if catching {
            return;
        }
        let end = place.with_min_x(place.right() - 104.0).shrink2(vec2(0.0, 1.0));
        if look::button(ui, end, if keys.is_empty() { "Choisir" } else { "Changer" }, None, None) {
            self.catching = Some(vec![WAIT]);
        }
        if !keys.is_empty() && look::button(ui, end.translate(vec2(-112.0, 0.0)), "Enlever", None, None) {
            keys.clear();
        }
    }
}

/// One of the big buttons at the top of the mixer.
fn scene(ui: &Ui, rect: Rect, name: &str, what: &str, which: Icon, color: Color32, on: bool) -> bool {
    let r = look::touch(ui, rect, "scene", name, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    let [lit, near, press] = look::feel(ui, &r, on);
    let shape = rect.shrink2(vec2(3.0, 1.5) * press);
    let p = ui.painter();
    let light = r.hover_pos().unwrap_or(shape.left_center() + vec2(30.0, 0.0));
    let back = |strength: f32| mix(mix(PANEL, color, strength + 0.1 * near), color, lit * (0.8 + strength));
    look::lit_rect(p, shape, 16.0, light, [back(0.2), back(0.07)]);
    let center = pos2(shape.left() + 32.0, shape.center().y);
    p.circle_filled(center, 19.0, mix(mix(PANEL, color, 0.28), GROUND, 0.9 * lit));
    look::icon(p, center, 21.0, which, color);
    let at = pos2(shape.left() + 60.0, shape.center().y);
    p.text(at - vec2(0.0, 9.0), Align2::LEFT_CENTER, name, bold(14.5), mix(INK, GROUND, lit));
    p.text(at + vec2(0.0, 10.0), Align2::LEFT_CENTER, what, text(12.0), mix(mix(SOFT, INK, near), GROUND, lit));
    look::focus_ring(ui, &r, rect, 16.0);
    r.clicked()
}
