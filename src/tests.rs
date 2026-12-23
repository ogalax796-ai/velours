//! The window without a screen: clicks, drags and keys, and what they change.
use super::*;
use crate::fx::{Fx, RACKS, Rack, UNITS};
use crate::headset::{EAR_BANDS, Ear};
use crate::pages::SCENES;
use crate::voice::{BANDS, Voice};
use engine::PC;

struct Desk {
    ctx: Context,
    app: App,
    time: f64,
}

impl Desk {
    fn new() -> Self {
        let ctx = Context::default();
        look::dress(&ctx);
        // Everything arrives at once.
        ctx.global_style_mut(|s| s.animation_time = 0.0);
        let mut desk = Desk { ctx, app: App::idle(Arc::new(Shared::new(Settings::default()))), time: 0.0 };
        let program = |exe: &str, name: &str, volume| apps::App { exe: exe.into(), name: name.into(), pids: vec![], icon: None, volume, mute: false, level: 0.0 };
        *desk.app.shared.apps.lock().unwrap() = vec![program("musique.exe", "Musique", 0.6), program("Discord.exe", "Discord", 0.9), program("jeu.exe", "Un jeu au nom interminable", 1.0)];
        desk.app.shared.settings.lock().unwrap().hotkey.clear();
        desk.frame(vec![]);
        desk.frame(vec![]);
        desk
    }
    fn open(page: Page) -> Self {
        let mut desk = Desk::new();
        desk.click(&format!("page {}", page.look().0));
        assert_eq!(desk.app.page, page);
        desk
    }
    /// Returns how long the window may sleep.
    fn frame(&mut self, events: Vec<Event>) -> Duration {
        self.sized(SIZE, events)
    }
    /// `size` as Windows gives it, before the zoom.
    fn sized(&mut self, size: Vec2, events: Vec<Event>) -> Duration {
        self.time += 0.05;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size / self.ctx.zoom_factor())), time: Some(self.time), events, ..Default::default() };
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(&mut self.app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        out.viewport_output[&ViewportId::ROOT].repaint_delay
    }
    fn controls(&self) -> Vec<(String, Rect)> {
        self.ctx.data(|d| d.get_temp(look::controls())).unwrap()
    }
    fn has(&self, name: &str) -> bool {
        self.controls().iter().any(|(n, _)| n == name)
    }
    fn find(&self, name: &str) -> Rect {
        let all = self.controls();
        all.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no {name} in {all:?}")).1
    }
    fn settings(&self) -> Settings {
        self.app.shared.settings.lock().unwrap().clone()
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
        self.settings()
    }
    fn click(&mut self, name: &str) -> Settings {
        let at = self.find(name).center();
        self.drag(at, at)
    }
    fn double_click(&mut self, name: &str) -> Settings {
        self.click(name);
        self.time -= 1.0;
        self.click(name)
    }
    /// From the middle of a control to one of its ends.
    fn pull(&mut self, name: &str, to: Align2) -> Settings {
        let rect = self.find(name);
        self.drag(rect.center(), to.pos_in_rect(&rect))
    }
    /// Turns a knob all the way.
    fn turn(&mut self, name: &str, up: bool) -> Settings {
        let at = self.find(name).center();
        self.drag(at, at + vec2(0.0, if up { -300.0 } else { 300.0 }))
    }
    fn key(&mut self, key: Key) -> Settings {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
        self.settings()
    }
}
const MIN: Align2 = Align2::LEFT_CENTER;
const MAX: Align2 = Align2::RIGHT_CENTER;
const UP: Align2 = Align2::CENTER_TOP;
const DOWN: Align2 = Align2::CENTER_BOTTOM;

#[test]
fn every_page_can_be_reached_and_nothing_overlaps() {
    let mut desk = Desk::new();
    let check = |desk: &mut Desk, state: &str| {
        for from in PAGES {
            for to in PAGES {
                desk.click(&format!("page {}", from.look().0));
                desk.click(&format!("page {}", to.look().0));
                assert_eq!(desk.app.page, to, "from {from:?}");
                let all = desk.controls();
                for (i, (a, ra)) in all.iter().enumerate() {
                    assert!(Rect::from_min_size(Pos2::ZERO, SIZE).contains_rect(*ra), "{state}, {to:?}: {a} leaves the window");
                    assert!(ra.width() > 15.0 && ra.height() > 15.0, "{state}, {to:?}: {a} is too small to be clicked, {ra:?}");
                    for (b, rb) in &all[..i] {
                        // The switch of an effect sits on its title, which switches it too.
                        let same = a.strip_prefix("switch ").is_some_and(|a| b.strip_prefix("module ") == Some(a));
                        assert!(same || !ra.shrink(0.5).intersects(rb.shrink(0.5)), "{state}, {to:?}: {a} covers {b}");
                    }
                }
            }
        }
    };
    check(&mut desk, "at rest");
    {
        // The most there can be on the screen.
        let s = &mut *desk.app.shared.settings.lock().unwrap();
        s.cable = Some("c".into());
        s.hotkey = vec![17, 18, 0x4D];
        (s.voice.bass, s.ear.bass, s.fx.pitch, s.rack.0[0].on) = (0.33, 0.33, 7.5, true);
        s.mine.voice = (1..6).map(|i| (format!("Perso {i}"), PRESETS[2].1)).collect();
        s.mine.ear = (1..6).map(|i| (format!("Perso {i}"), EAR_PRESETS[2].1)).collect();
        s.mine.fx = (1..6).map(|i| (format!("Perso {i}"), CHARACTERS[3].1)).collect();
        s.mine.rack = (1..6).map(|i| (format!("Perso {i}"), RACKS[3].1)).collect();
        *desk.app.shared.error.lock().unwrap() = Some("Une erreur".into());
        *desk.app.update.lock().unwrap() = update::State::Available("9.9.9".into());
    }
    check(&mut desk, "full");
    assert!(desk.has("button Réglages son"), "the message has its button");
}

#[test]
fn any_size_at_any_moment() {
    let mut desk = Desk::new();
    let sizes = [(1240.0, 776.0), (682.0, 427.0), (3840.0, 2050.0), (700.0, 440.0), (1900.0, 300.0), (300.0, 1900.0), (120.0, 90.0), (1.0, 1.0), (960.0, 1040.0)];
    for page in PAGES {
        desk.click(&format!("page {}", page.look().0));
        for (x, y) in sizes {
            desk.sized(vec2(x, y), vec![]);
            // Drawn at once with the right zoom, not one picture later.
            let (seen, zoom) = (desk.ctx.content_rect().size(), desk.ctx.zoom_factor());
            assert!((seen * zoom - vec2(x, y)).length() < 0.1, "{seen} at {zoom}");
            assert!(x.min(y) < 200.0 || seen.x > SIZE.x * 0.99 && seen.y > SIZE.y * 0.99, "{page:?}, {x} x {y}: only {seen}");
        }
        desk.frame(vec![]);
    }
}

#[test]
fn nothing_is_drawn_next_to_the_clock() {
    let mut desk = Desk::new();
    let shapes = |desk: &mut Desk| {
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), ..Default::default() };
        let mut out = desk.ctx.run_ui(input, |ui| eframe::App::ui(&mut desk.app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        (out.shapes.len(), desk.app.shared.watched.load(Relaxed))
    };
    let (full, watched) = shapes(&mut desk);
    assert!(full > 100 && watched);
    desk.app.hide(&desk.ctx.clone());
    assert!(shapes(&mut desk).0 > 100, "the picture seen while it closes");
    assert_eq!(shapes(&mut desk), (0, false));
    tray::hide(&desk.ctx, false);
    let (back, watched) = shapes(&mut desk);
    assert!(back > 100 && watched, "drawn before it is shown");
}

#[test]
fn scenes_set_the_voice_and_the_headset() {
    let mut desk = Desk::new();
    let start = desk.settings();
    for (name, .., [voice, ear]) in SCENES {
        let s = desk.click(&format!("scene {name}"));
        assert_eq!((s.voice, s.ear), (PRESETS[voice].1, EAR_PRESETS[ear].1), "{name}");
        assert!(s.fx == start.fx && s.rack == start.rack && s.volume == start.volume, "{name} changes nothing else");
        assert_eq!(desk.app.state_of(Page::Mixer, &s).0, name);
    }
}

#[test]
fn volumes_move_alone() {
    let mut desk = Desk::new();
    for (ch, name) in [(VOICE, "Ma voix"), (PC, "Son partagé"), (VIRTUAL, "Total")] {
        let before = desk.settings();
        desk.app.shared.headset_touched.store(false, Relaxed);
        assert!(desk.click(&format!("round Couper : {name}")).mute[ch]);
        let s = desk.click(&format!("round Couper : {name}"));
        assert_eq!(s.mute, before.mute);
        let s = desk.pull(&format!("fader {name}"), DOWN);
        assert_eq!(s.volume[ch], 0.0, "{name}");
        assert!((0..4).all(|other| other == ch || s.volume[other] == before.volume[other]), "{name} moves another one");
        assert_eq!(desk.pull(&format!("fader {name}"), UP).volume[ch], 2.0);
        assert_eq!(desk.double_click(&format!("fader {name}")).volume[ch], 1.0, "a double click puts back 100 %");
        assert!(!desk.app.shared.headset_touched.load(Relaxed));
    }
    let s = desk.pull("fader Casque", DOWN);
    assert_eq!(s.volume[HEADSET], 0.0);
    assert!(desk.app.shared.headset_touched.load(Relaxed));
    let low = desk.click("fader Casque").volume[HEADSET];
    assert!((low - 0.5).abs() < 0.02);
    assert_eq!(desk.double_click("fader Casque").volume[HEADSET], low, "never straight to the loudest");
    assert!(desk.click("round Couper : Casque").mute[HEADSET]);
    assert!(!desk.click("round Couper le casque").mute[HEADSET]);
}

#[test]
fn each_program_has_its_volume_and_can_be_shared() {
    let mut desk = Desk::new();
    let orders = |desk: &Desk| std::mem::take(&mut *desk.app.shared.orders.lock().unwrap());
    let volume = |desk: &Desk, i: usize| desk.app.shared.apps.lock().unwrap()[i].volume;
    desk.pull("fader Musique", DOWN);
    assert!(matches!(orders(&desk).last(), Some(apps::Order::Volume(exe, v)) if exe == "musique.exe" && *v == 0.0));
    assert_eq!([0, 1, 2].map(|i| volume(&desk, i)), [0.0, 0.9, 1.0], "true on screen at once, and the others stay");
    desk.click("round Couper : Discord");
    assert!(matches!(orders(&desk).last(), Some(apps::Order::Mute(exe, true)) if exe == "Discord.exe"));

    // Friends would hear themselves back from a call: only two programs can be shared.
    let friends: Vec<Rect> = desk.controls().into_iter().filter(|(n, _)| n == "chip Amis").map(|(_, r)| r).collect();
    assert_eq!(friends.len(), 2);
    let game = friends[1].center();
    assert_eq!(desk.drag(game, game).share, ["jeu.exe"]);
    let music = friends[0].center();
    assert_eq!(desk.drag(music, music).share, ["jeu.exe", "musique.exe"]);
    assert_eq!(desk.drag(game, game).share, ["musique.exe"]);
}

#[test]
fn mic_page_does_what_it_says() {
    let mut desk = Desk::open(Page::Mic);
    let start = desk.settings();
    for (name, preset) in PRESETS {
        let s = desk.click(&format!("chip {name}"));
        assert_eq!(s.voice, preset, "{name}");
        assert!(s.ear == start.ear && s.fx == start.fx);
    }
    type Of = fn(&mut Voice) -> &mut f32;
    let knobs: [(&str, Of); 7] = [
        ("Bruits", |v| &mut v.clean), ("Écho de la pièce", |v| &mut v.room), ("Silences", |v| &mut v.hush), ("Chaleur", |v| &mut v.warmth),
        ("Volume régulier", |v| &mut v.steady), ("« S » adoucis", |v| &mut v.soft_s), ("Studio auto", |v| &mut v.studio),
    ];
    for (name, of) in knobs {
        for (up, end) in [(true, 1.0), (false, 0.0)] {
            let mut wanted = desk.click("chip Radio").voice;
            *of(&mut wanted) = end;
            assert_eq!(desk.turn(&format!("knob {name}"), up).voice, wanted, "{name}");
        }
        let mut start = PRESETS[2].1;
        assert_eq!(*of(&mut desk.double_click(&format!("knob {name}")).voice), *of(&mut start), "a double click goes back to the style");
    }
    for (i, (name, _)) in BANDS.iter().enumerate() {
        for (to, end) in [(UP, 1.0), (DOWN, -1.0)] {
            let mut wanted = desk.click("chip Radio").voice;
            *wanted.band(i) = end;
            assert_eq!(desk.pull(&format!("band {name}"), to).voice, wanted, "{name}");
        }
    }
    assert!(!desk.click("switch micro actif").voice.on);
    assert!(desk.turn("knob Chaleur", true).voice.on, "a knob that moves turns the voice back on");
}

#[test]
fn headset_page_does_what_it_says() {
    let mut desk = Desk::open(Page::Ear);
    let start = desk.settings();
    for (name, preset) in EAR_PRESETS {
        let s = desk.click(&format!("chip {name}"));
        assert_eq!(s.ear, preset, "{name}");
        assert!(s.voice == start.voice && s.fx == start.fx);
    }
    type Of = fn(&mut Ear) -> &mut f32;
    let knobs: [(&str, Of, f32); 7] = [
        ("Son 3D", |e| &mut e.cinema, 0.0), ("Salle", |e| &mut e.hall, 0.0), ("Largeur", |e| &mut e.width, 0.0), ("Régulier", |e| &mut e.steady, 0.0),
        ("Sons faibles", |e| &mut e.faint, 0.0), ("Repos", |e| &mut e.relax, 0.0), ("Balance", |e| &mut e.balance, -1.0),
    ];
    for (name, of, low) in knobs {
        for (up, end) in [(true, 1.0), (false, low)] {
            let mut wanted = desk.click("chip Rock").ear;
            *of(&mut wanted) = end;
            assert_eq!(desk.turn(&format!("knob {name}"), up).ear, wanted, "{name}");
        }
    }
    for (i, (name, _)) in EAR_BANDS.iter().enumerate() {
        for (to, end) in [(UP, 1.0), (DOWN, -1.0)] {
            let mut wanted = desk.click("chip Neutre").ear;
            *wanted.band(i) = end;
            assert_eq!(desk.pull(&format!("band {name}"), to).ear, wanted, "{name}");
        }
    }
    assert!(!desk.click("switch casque actif").ear.on);
    assert!(desk.pull("band Basses", UP).ear.on, "a handle that moves turns the headset back on");
}

#[test]
fn the_curve_follows_the_mouse() {
    let mut desk = Desk::open(Page::Ear);
    desk.click("chip Rock");
    let column = desk.find("band Médiums");
    // Where 0 dB is, and how many points for one decibel.
    let (zero, each) = (column.center().y, column.height() / 44.0);
    for db in [6.0, 2.0, -4.0] {
        let to = pos2(column.center().x, zero - db * each);
        desk.drag(column.center(), to);
        let freq = EAR_BANDS[2].1;
        let heard = desk.settings().ear.response_db(freq);
        assert!((heard - db).abs() < 0.6, "the mouse asks for {db} dB and the curve is at {heard}");
    }
}

#[test]
fn every_character_and_its_makings() {
    let mut desk = Desk::open(Page::Voice);
    assert!(!desk.has("button Revenir à ma voix"), "nothing to come back from");
    let start = desk.settings();
    for (who, (name, character)) in CHARACTERS.iter().enumerate().rev() {
        let s = desk.click(&format!("face {name}"));
        assert_eq!(s.fx, *character, "{name}");
        assert!(s.voice == start.voice && s.rack == start.rack);
        assert_eq!(s.fx.who as usize, who);
        if who > 0 {
            assert_eq!(desk.click("button Revenir à ma voix").fx, CHARACTERS[0].1);
            assert!(!desk.has("button Revenir à ma voix"));
        }
    }
    assert_eq!(desk.click("face Femme").fx, CHARACTERS[1].1);
    assert_eq!(desk.pull("slider Intensité", MIN).fx, Fx { amount: 0.0, ..CHARACTERS[1].1 });
    // The six women, then the first again. A man is replaced by a man.
    for (face, first) in [("face Femme", 1), ("face Homme grave", 7)] {
        desk.click(face);
        let heard: Vec<u8> = (0..6).map(|_| desk.click("button autre voix").fx.real - first).collect();
        assert_eq!(heard, [1, 2, 3, 4, 5, 0]);
    }
    desk.click("face Robot");
    assert!(!desk.has("button autre voix"));
    for (i, (name, _, _, min)) in fx::PARTS.iter().enumerate() {
        for (to, end) in [(MIN, *min), (MAX, if *min < 0.0 { -min } else { 1.0 })] {
            let mut wanted = desk.click("face Robot").fx;
            *wanted.parts()[i] = end;
            assert_eq!(desk.pull(&format!("slider {name}"), to).fx, wanted, "{name}");
        }
        let mut robot = CHARACTERS[14].1;
        let wanted = *robot.parts()[i];
        assert!((*desk.double_click(&format!("slider {name}")).fx.parts()[i] - wanted).abs() < 0.26, "{name} goes back");
    }
}

#[test]
fn every_effect_and_its_knobs() {
    let mut desk = Desk::open(Page::Fx);
    let start = desk.settings();
    for (name, rack) in RACKS {
        let s = desk.click(&format!("chip {name}"));
        assert!(s.rack == rack, "{name}");
        assert!(s.voice == start.voice && s.fx == start.fx);
    }
    let on = |rack: &Rack| -> Vec<usize> { (0..12).filter(|i| rack.0[*i].on).collect() };
    for (i, unit) in UNITS.iter().enumerate() {
        desk.click("chip Aucun");
        assert_eq!(on(&desk.click(&format!("switch {}", unit.name)).rack), [i]);
        assert!(on(&desk.click(&format!("module {}", unit.name)).rack).is_empty(), "its title switches it too");
        let place = desk.find(&format!("module {}", unit.name));
        let all: Vec<Pos2> = desk.controls().into_iter().filter(|(n, _)| n.starts_with("knob ")).map(|(_, r)| r.center()).collect();
        assert_eq!(all.len(), 36);
        for (j, at) in all[i * 3..i * 3 + 3].iter().enumerate() {
            let before = desk.settings().rack;
            for (way, end) in [(-300.0, 1.0), (300.0, 0.0)] {
                let after = desk.drag(*at, *at + vec2(0.0, way)).rack;
                assert_eq!(after.0[i].k[j], end, "{} {}", unit.name, unit.knobs[j].0);
                assert!((0..36).all(|n| n == i * 3 + j || after.0[n / 3].k[n % 3] == before.0[n / 3].k[n % 3]), "{} moves another knob", unit.name);
            }
            assert_eq!(on(&desk.settings().rack), [i], "a knob that moves switches its effect on");
            assert_eq!(desk.find(&format!("module {}", unit.name)), place, "nothing moves under the hand");
        }
    }
}

#[test]
fn own_styles_are_kept_and_dropped() {
    let mut desk = Desk::open(Page::Mic);
    assert!(!desk.has("button Garder"), "a ready-made style is already there");
    for (n, up) in [(1, true), (2, false)] {
        desk.click("chip Radio");
        let own = desk.turn("knob Chaleur", up).voice;
        let s = desk.click("button Garder");
        assert_eq!(s.mine.voice[n - 1], (format!("Perso {n}"), own));
        assert!(!desk.has("button Garder"));
        desk.click("chip Studio");
        assert_eq!(desk.click(&format!("chip Perso {n}")).voice, own);
    }
    let s = desk.click("drop Perso 1");
    assert_eq!(s.mine.voice.len(), 1);
    assert_eq!(s.mine.voice[0].0, "Perso 2");
    assert_eq!(s.voice, s.mine.voice[0].1, "dropping one changes nothing in the ears");
    desk.click("chip Radio");
    desk.turn("knob Silences", true);
    assert_eq!(desk.click("button Garder").mine.voice[1].0, "Perso 1", "a free number");

    desk.click("page Voix");
    desk.click("face Robot");
    let own = desk.pull("slider Hauteur", MAX).fx;
    assert_eq!(desk.click("button Garder").mine.fx, [("Perso 1".to_string(), own)]);
    assert_eq!(desk.click("face Femme").fx, CHARACTERS[1].1);
    assert_eq!(desk.click("chip Perso 1").fx, own);

    desk.click("page Effets");
    desk.click("switch Écho");
    let own = desk.click("switch Tourbillon").rack;
    assert!(desk.click("button Garder").mine.rack[0].1 == own);
    desk.click("chip Stade");
    assert!(desk.click("chip Perso 1").rack == own);
}

#[test]
fn what_stays_at_hand_on_every_page() {
    let mut desk = Desk::new();
    for page in PAGES {
        desk.click(&format!("page {}", page.look().0));
        assert!(desk.click("round Couper le micro").mute[VOICE]);
        assert!(!desk.click("round Couper le micro").mute[VOICE]);
        assert!(desk.click("round Couper le casque").mute[HEADSET]);
        assert!(!desk.click("round Couper le casque").mute[HEADSET]);
        assert!(desk.click("button M'entendre").monitor);
        assert!(!desk.click("button M'entendre").monitor);
        desk.click("button Tester ma voix");
        assert_eq!(desk.app.shared.trial.load(Relaxed), trial::LISTENS);
        desk.click("button Tester ma voix");
        assert_eq!(desk.app.shared.trial.load(Relaxed), trial::OFF);
    }
    // Cut at the end of the path: one click opens it all the same.
    desk.app.shared.settings.lock().unwrap().mute[VIRTUAL] = true;
    desk.frame(vec![]);
    assert_eq!(desk.click("round Couper le micro").mute, [false; 4]);
}

#[test]
fn speaking_while_cut_is_told() {
    let mut desk = Desk::new();
    desk.click("round Couper le micro");
    desk.app.shared.clear.store(30f32.to_bits(), Relaxed);
    for _ in 0..80 {
        desk.frame(vec![]);
        if desk.has("button Rouvrir le micro") {
            break;
        }
    }
    assert!(!desk.click("button Rouvrir le micro").mute[VOICE]);
    desk.frame(vec![]);
    assert!(!desk.has("button Rouvrir le micro"));
}

#[test]
fn a_failure_is_told_and_can_be_put_away() {
    let mut desk = Desk::new();
    *desk.app.shared.making.lock().unwrap() = direct::State::Failed("Ça n'a pas marché.".into());
    desk.frame(vec![]);
    desk.click("button D'accord");
    assert!(matches!(*desk.app.shared.making.lock().unwrap(), direct::State::Nothing));
    assert!(!desk.has("button D'accord"));
    desk.app.shared.trial.store(trial::SILENT, Relaxed);
    desk.frame(vec![]);
    desk.click("button D'accord");
    assert_eq!(desk.app.shared.trial.load(Relaxed), trial::OFF);
}

#[test]
fn the_shortcut_can_be_removed_and_warns() {
    let mut desk = Desk::open(Page::Settings);
    assert!(!desk.has("button Enlever") && desk.has("button Choisir"));
    desk.app.shared.settings.lock().unwrap().hotkey = vec![17, 0x4D];
    desk.frame(vec![]);
    assert!(desk.click("button Enlever").hotkey.is_empty());
    desk.click("button Choisir");
    assert!(desk.app.catching.is_some() && !desk.has("button Choisir"));
    desk.click("page Mixeur");
    assert!(desk.app.catching.is_none(), "leaving the page gives up");
}

#[test]
fn only_what_the_window_changed_is_written_back() {
    let desk = Desk::new();
    let before = desk.settings();
    let mut mine = before.clone();
    (mine.volume[VOICE], mine.voice.bass) = (0.4, 0.7);
    {
        // Meanwhile the engine and the shortcut have changed the rest.
        let mut live = desk.app.shared.settings.lock().unwrap();
        (live.volume[HEADSET], live.mute[VOICE], live.headset) = (0.21, true, Some("x".into()));
    }
    desk.app.keep(&before, mine);
    let s = desk.settings();
    assert_eq!((s.volume[VOICE], s.voice.bass), (0.4, 0.7));
    assert_eq!((s.volume[HEADSET], s.mute[VOICE], s.headset.as_deref()), (0.21, true, Some("x")));
}

#[test]
fn movements_arrive_and_then_rest() {
    let mut desk = Desk::new();
    desk.ctx.global_style_mut(|s| s.animation_time = 0.1);
    desk.app.frames = 1000;
    for (page, choice) in PAGES.into_iter().zip(["round Couper le casque", "chip Radio", "face Robot", "chip Stade", "chip Rock", "button M'entendre"]) {
        desk.click(&format!("page {}", page.look().0));
        desk.click(choice);
        (desk.app.born, desk.app.open) = (60.0, 60.0);
        for _ in 0..150 {
            desk.frame(vec![]);
        }
        // Only the drawings that move by themselves ask for more.
        let rest = Duration::from_millis(if matches!(page, Page::Voice | Page::Fx) { 16 } else { 50 });
        assert_eq!(desk.frame(vec![]), rest, "{page:?}");
    }
    desk.click("page Casque");
    desk.click("chip Basses +");
    let wanted = EAR_PRESETS[2].1.response_db(scopes::freq_at(20.0 / 159.0));
    assert!((desk.app.curves[1][20] - wanted).abs() > 0.5, "it takes some time");
    for _ in 0..120 {
        desk.frame(vec![]);
    }
    assert!((desk.app.curves[1][20] - wanted).abs() < 0.1);
}

#[test]
#[ignore = "prints what each page costs to draw"]
fn measure_drawing() {
    let mut desk = Desk::new();
    desk.ctx.global_style_mut(|s| s.animation_time = 0.1);
    desk.app.frames = 1000;
    for (page, choice) in PAGES.into_iter().zip(["round Couper le casque", "chip Radio", "face Robot", "chip Stade", "chip Rock", "button M'entendre"]) {
        desk.click(&format!("page {}", page.look().0));
        desk.click(choice);
        (desk.app.born, desk.app.open) = (60.0, 60.0);
        let [mut drawing, mut cutting, mut vertices] = [0.0; 3];
        const N: usize = 200;
        for i in 0..N + 50 {
            for (n, peak) in desk.app.shared.peaks.iter().enumerate() {
                peak.store((0.2 + 0.1 * ((i + n) as f32 * 0.3).sin()).to_bits(), Relaxed);
            }
            desk.time += 0.016;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(desk.time), ..Default::default() };
            // The window limits itself to 100 pictures a second: that wait does not count.
            desk.app.drawn = Instant::now() - Duration::from_millis(16);
            let start = Instant::now();
            let mut out = desk.ctx.run_ui(input, |ui| eframe::App::ui(&mut desk.app, ui, &mut eframe::Frame::_new_kittest()));
            let drawn = start.elapsed().as_secs_f32();
            let start = Instant::now();
            let meshes = desk.ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
            out.textures_delta.clear();
            if i >= 50 {
                drawing += drawn * 1000.0 / N as f32;
                cutting += start.elapsed().as_secs_f32() * 1000.0 / N as f32;
                vertices += meshes.iter().map(|m| if let epaint::Primitive::Mesh(m) = &m.primitive { m.vertices.len() } else { 0 }).sum::<usize>() as f32 / N as f32;
            }
        }
        println!("{:<9} {drawing:.2} ms to draw, {cutting:.2} ms to cut into triangles, {vertices:.0} vertices", page.look().0);
    }
}

#[test]
fn version_button_looks_for_an_update() {
    let mut desk = Desk::new();
    *desk.app.update.lock().unwrap() = update::State::Downloading;
    desk.frame(vec![]);
    desk.click("button version");
    assert_eq!(*desk.app.update.lock().unwrap(), update::State::Downloading, "never twice at once");
    *desk.app.update.lock().unwrap() = update::State::Nothing;
    desk.frame(vec![]);
    desk.click("button version");
    assert_ne!(*desk.app.update.lock().unwrap(), update::State::Nothing);
}

#[test]
fn everything_works_from_the_keyboard() {
    let mut desk = Desk::open(Page::Voice);
    desk.click("face Robot");
    let before = desk.click("slider Hauteur").fx.pitch;
    assert!(desk.key(Key::ArrowLeft).fx.pitch < before);
    desk.click("page Micro");
    desk.click("chip Radio");
    let before = desk.click("knob Chaleur").voice.warmth;
    assert!(desk.key(Key::ArrowUp).voice.warmth > before);
    desk.click("page Effets");
    let gamme = desk.find("knob Gamme").center();
    let before = desk.drag(gamme, gamme).rack.0[0].k[1];
    let after = desk.key(Key::ArrowRight).rack.0[0].k[1];
    assert!((after - before - 1.0 / 13.0).abs() < 0.03 || after > before, "one arrow, one step");
    // Tab goes from one control to the next, and Enter clicks.
    desk.click("page Mixeur");
    let mut seen = std::collections::HashSet::new();
    for _ in 0..12 {
        desk.key(Key::Tab);
        seen.extend(desk.ctx.memory(|m| m.focused()));
    }
    assert!(seen.len() >= 10, "{} controls reached", seen.len());
}
