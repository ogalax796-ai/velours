//! How Velours looks and moves: the cloth, the curtain, the icons and the controls.
use eframe::egui::*;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

pub const INK: Color32 = Color32::from_rgb(0xFF, 0xF3, 0xEA);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x5C, 0x6E);

/// One colour of velvet: in the shade, flat, and where it catches the light.
#[derive(Clone, Copy, PartialEq)]
pub struct Hue {
    pub deep: Color32,
    pub mid: Color32,
    pub sheen: Color32,
}

const fn hue(deep: [u8; 3], mid: [u8; 3], sheen: [u8; 3]) -> Hue {
    const fn c([r, g, b]: [u8; 3]) -> Color32 {
        Color32::from_rgb(r, g, b)
    }
    Hue { deep: c(deep), mid: c(mid), sheen: c(sheen) }
}
pub const GARNET: Hue = hue([0x2A, 0x0A, 0x17], [0xA8, 0x1F, 0x3F], [0xFF, 0x8E, 0x78]);
pub const AMETHYST: Hue = hue([0x1C, 0x10, 0x38], [0x5E, 0x35, 0xBE], [0xC0, 0xA6, 0xFF]);
pub const EMERALD: Hue = hue([0x04, 0x26, 0x21], [0x0B, 0x7D, 0x64], [0x78, 0xE8, 0xBC]);
pub const SAPPHIRE: Hue = hue([0x0C, 0x18, 0x32], [0x2A, 0x50, 0x9C], [0x94, 0xBE, 0xFF]);

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}
/// The four velvets, side by side as in a rainbow: straight from red to green would be mud.
pub const RAINBOW: [Hue; 4] = [GARNET, AMETHYST, SAPPHIRE, EMERALD];
pub fn shimmer(at: f32) -> Hue {
    let i = (at.max(0.0) as usize).min(RAINBOW.len() - 2);
    let (a, b, t) = (RAINBOW[i], RAINBOW[i + 1], at - i as f32);
    Hue { deep: mix(a.deep, b.deep, t), mid: mix(a.mid, b.mid, t), sheen: mix(a.sheen, b.sheen, t) }
}
/// A lighter patch on any velvet.
pub fn veil(strength: f32) -> Color32 {
    INK.gamma_multiply(strength)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn dress(ctx: &Context) {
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
    let still = !windows_animates();
    ctx.global_style_mut(|s| {
        let v = &mut s.visuals;
        v.window_stroke = Stroke::new(1.0, veil(0.12));
        v.menu_corner_radius = CornerRadius::same(14);
        v.override_text_color = Some(INK);
        for (w, fill) in [(&mut v.widgets.inactive, 0.08), (&mut v.widgets.hovered, 0.15), (&mut v.widgets.active, 0.2), (&mut v.widgets.open, 0.15)] {
            w.weak_bg_fill = veil(fill);
            w.bg_fill = veil(fill);
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = CornerRadius::same(12);
            w.expansion = 0.0;
        }
        s.spacing.interact_size.y = 38.0;
        s.spacing.button_padding = vec2(14.0, 8.0);
        if still {
            s.animation_time = 0.0;
        }
    });
}

/// The "animation effects" switch of the Windows accessibility settings.
fn windows_animates() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut on = windows::core::BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&raw mut on as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on.as_bool()
}

/// Windows 11 lets the title bar take the colour of the page. Older versions ignore it.
pub fn title_bar(color: Color32) {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
    unsafe extern "system" fn paint(window: HWND, color: LPARAM) -> windows::core::BOOL {
        let color = color.0 as u32;
        let _ = unsafe { DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR, &raw const color as _, 4) };
        true.into()
    }
    let bgr = u32::from_le_bytes([color.r(), color.g(), color.b(), 0]);
    unsafe {
        let thread = windows::Win32::System::Threading::GetCurrentThreadId();
        let _ = windows::Win32::UI::WindowsAndMessaging::EnumThreadWindows(thread, Some(paint), LPARAM(bgr as isize));
    }
}

/// Time since the last frame, unless nothing was moving.
fn dt(ctx: &Context) -> f32 {
    ctx.input(|i| i.stable_dt).min(0.05)
}
/// How much of the way to go in this frame.
fn ease(ctx: &Context, speed: f32) -> f32 {
    if ctx.global_style().animation_time == 0.0 { 1.0 } else { 1.0 - (-dt(ctx) * speed).exp() }
}

/// Follows `target` smoothly: every movement of the interface goes through here. It can change
/// its mind half-way, and asks for frames only while it moves. The first time it starts at `from`.
pub fn glide_from(ctx: &Context, id: Id, from: f32, target: f32, speed: f32) -> f32 {
    let at = ctx.data(|d| d.get_temp(id)).unwrap_or(from);
    let mut next = at + (target - at) * ease(ctx, speed);
    if (target - next).abs() < 0.002 {
        next = target;
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, next));
    next
}
pub fn glide(ctx: &Context, id: Id, target: f32, speed: f32) -> f32 {
    glide_from(ctx, id, target, target, speed)
}
fn glide_on(ctx: &Context, id: Id, on: bool) -> f32 {
    glide(ctx, id, on as u8 as f32, 16.0)
}

// ---------------------------------------------------------------- velvet

/// How much light a fold catches. `x` runs along the cloth, `v` down from its edge.
fn fold(x: f32, v: f32, phase: f32) -> f32 {
    let sway = 0.7 * (x * 0.9 + phase * 0.35).sin();
    let wide = 0.5 + 0.5 * (x * 2.6 + sway + v * 0.5 + phase * 0.5).sin();
    let thin = 0.5 + 0.5 * (x * 6.1 - sway * 1.6 - v * 0.8 - phase * 0.3).sin();
    wide * wide * 0.72 + thin * 0.28
}

fn grid(mesh: &mut Mesh, w: usize, h: usize, vertex: impl Fn(usize, usize) -> (Pos2, Color32)) {
    let first = mesh.vertices.len() as u32;
    for row in 0..=h {
        for col in 0..=w {
            let (at, color) = vertex(col, row);
            mesh.colored_vertex(at, color);
        }
    }
    let line = w as u32 + 1;
    for row in 0..h as u32 {
        for col in 0..w as u32 {
            let a = first + row * line + col;
            mesh.add_triangle(a, a + 1, a + line);
            mesh.add_triangle(a + 1, a + line, a + line + 1);
        }
    }
}

/// The cloth behind each page. Its edge draws the settings, its folds move with the sound, and
/// the mouse brushes it like real velvet.
#[derive(Default)]
pub struct Cloth {
    /// Height of the edge on screen, one value a column.
    edge: Vec<f32>,
    /// Where the mouse has brushed the pile.
    nap: Vec<f32>,
    phase: f32,
}

impl Cloth {
    const W: usize = 160;
    const H: usize = 14;

    pub fn edge_at(&self, rect: Rect, x: f32) -> f32 {
        let at = ((x - rect.left()) / rect.width() * Self::W as f32).clamp(0.0, Self::W as f32 - 0.001);
        let i = at as usize;
        self.edge.get(i..i + 2).map_or(rect.center().y, |e| lerp(e[0]..=e[1], at.fract()))
    }

    /// `edge` gives the height wanted at each x; the cloth settles into it.
    pub fn paint(&mut self, ui: &Ui, rect: Rect, hue: Hue, level: f32, edge: impl Fn(f32) -> f32) {
        let (ctx, k) = (ui.ctx(), ease(ui.ctx(), 13.0));
        let x_of = |col: usize| rect.left() + rect.width() * col as f32 / Self::W as f32;
        let first = self.edge.is_empty();
        self.edge.resize(Self::W + 1, rect.bottom());
        let mut moving = false;
        for (col, y) in self.edge.iter_mut().enumerate() {
            let target = edge(x_of(col));
            *y += (target - *y) * if first { 1.0 } else { k };
            moving |= (target - *y).abs() > 0.3;
        }
        // Still when it is silent: no movement, no work.
        let frozen = ctx.global_style().animation_time == 0.0;
        self.phase += if frozen { 0.0 } else { dt(ctx) * level * 2.4 };

        self.nap.resize((Self::W + 1) * (Self::H + 1), 0.0);
        let (pointer, stroke) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.delta().length()));
        let brush = pointer.filter(|p| stroke > 0.0 && rect.contains(*p) && !frozen);
        let fade = (-dt(ctx) * 1.7).exp();
        let edges = &self.edge;
        let at = |col: usize, row: usize| {
            let v = row as f32 / Self::H as f32;
            pos2(x_of(col), lerp(edges[col]..=rect.bottom(), v))
        };
        for (i, nap) in self.nap.iter_mut().enumerate() {
            *nap = if *nap < 0.01 { 0.0 } else { *nap * fade };
            if let Some(p) = brush {
                let far = at(i % (Self::W + 1), i / (Self::W + 1)).distance(p) / 44.0;
                *nap = (*nap + (stroke / 26.0).min(0.5) * (-far * far).exp()).min(1.0);
            }
            moving |= *nap > 0.0;
        }
        if moving {
            ctx.request_repaint();
        }

        let mut mesh = Mesh::default();
        grid(&mut mesh, Self::W, Self::H, |col, row| {
            let (p, v) = (at(col, row), row as f32 / Self::H as f32);
            let light = fold((p.x - rect.left()) / 40.0, v, self.phase) + 0.55 * self.nap[row * (Self::W + 1) + col];
            let rim = (1.0 - v * 5.0).max(0.0);
            let lit = mix(hue.deep, hue.mid, 0.16 + light * 0.95 + rim * 0.2);
            let lit = mix(lit, hue.sheen, (light - 0.62).max(0.0) * (0.55 + 0.5 * level) + rim * 0.16);
            // It melts into the page, where the controls are.
            let side = 1.0 - (col as f32 / 5.0).min(1.0);
            let gone = ((v - 0.3) / 0.7).clamp(0.0, 1.0).max(side);
            (p, mix(lit, hue.deep, gone * gone * (3.0 - 2.0 * gone)))
        });
        let p = ui.painter();
        p.add(mesh);
        let hem = (0..=Self::W).map(|c| at(c, 0)).collect();
        let bright = mix(hue.mid, hue.sheen, 0.55 + 0.45 * level);
        let left = rect.left();
        let stroke = epaint::PathStroke::new_uv(2.0, move |_, at| bright.gamma_multiply(((at.x - left) / 24.0).clamp(0.0, 1.0)));
        p.add(epaint::PathShape::line(hem, stroke));
    }
}

/// The curtain that opens on the window. `open` goes from 0 to 1.
pub fn curtain(p: &Painter, rect: Rect, open: f32, hue: Hue) {
    let mut mesh = Mesh::default();
    let half = rect.width() / 2.0 + 2.0;
    let left = 1.0 - open;
    for side in [-1.0, 1.0f32] {
        grid(&mut mesh, 84, 10, |col, row| {
            let (u, v) = (col as f32 / 84.0, row as f32 / 10.0);
            // Drawn from the top: the bottom trails behind, and the folds bunch up.
            let lag = (open * PI).sin() * 0.16 * v * v;
            let outer = if side < 0.0 { rect.left() } else { rect.right() };
            let x = outer - side * half * u * (left + lag * left.sqrt());
            let light = fold(u * 9.0 + side, v * 0.6, open * 3.0);
            let lit = mix(hue.deep, hue.mid, 0.12 + light * 0.95);
            (pos2(x, rect.top() + rect.height() * v), mix(lit, hue.sheen, (light - 0.66).max(0.0) * 0.8))
        });
    }
    p.add(mesh);
}

// ---------------------------------------------------------------- icons

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Mic,
    Magic,
    Headphones,
    Gear,
    Screen,
    Bubble,
    Sound(bool),
}

/// Drawn on a 24 × 24 grid, all with the same round pen.
pub fn icon(p: &Painter, center: Pos2, size: f32, which: Icon, color: Color32) {
    let k = size / 24.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * k;
    let pen = Stroke::new(1.9 * k, color);
    let line = |points: &[(f32, f32)]| {
        for (x, y) in [points[0], points[points.len() - 1]] {
            p.circle_filled(at(x, y), 0.95 * k, color);
        }
        p.add(Shape::line(points.iter().map(|(x, y)| at(*x, *y)).collect(), pen));
    };
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| {
        let points: Vec<_> = (0..=20).map(|i| lerp(from..=to, i as f32 / 20.0) * TAU).map(|a| (x + r * a.cos(), y + r * a.sin())).collect();
        line(&points);
    };
    let frame = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), r * k, pen, StrokeKind::Middle);
    };
    let around = |n: usize, radius: &dyn Fn(usize) -> f32, x: f32, y: f32, turn: f32| {
        let points = (0..n).map(|i| (radius(i), (i as f32 + turn) / n as f32 * TAU)).map(|(r, a)| at(x + r * a.cos(), y + r * a.sin())).collect();
        p.add(Shape::closed_line(points, pen));
    };
    match which {
        Icon::Mic => {
            frame(9.0, 3.0, 15.0, 14.0, 3.0);
            arc(12.0, 11.0, 6.5, 0.0, 0.5);
            line(&[(12.0, 17.5), (12.0, 21.0)]);
        }
        Icon::Magic => {
            around(8, &|i| if i % 2 == 0 { 8.0 } else { 2.9 }, 10.5, 13.0, 0.0);
            line(&[(19.0, 2.5), (19.0, 7.5)]);
            line(&[(16.5, 5.0), (21.5, 5.0)]);
        }
        Icon::Headphones => {
            arc(12.0, 12.0, 8.5, 0.5, 1.0);
            line(&[(3.5, 12.0), (3.5, 16.0)]);
            line(&[(20.5, 12.0), (20.5, 16.0)]);
            frame(3.5, 13.5, 7.5, 20.5, 1.8);
            frame(16.5, 13.5, 20.5, 20.5, 1.8);
        }
        Icon::Gear => {
            around(32, &|i| if i / 2 % 2 == 0 { 9.3 } else { 6.9 }, 12.0, 12.0, -0.5);
            p.circle_stroke(at(12.0, 12.0), 2.9 * k, pen);
        }
        Icon::Screen => {
            frame(3.0, 4.0, 21.0, 16.5, 2.5);
            line(&[(8.5, 20.5), (15.5, 20.5)]);
        }
        Icon::Bubble => {
            frame(3.0, 4.0, 21.0, 16.5, 4.0);
            line(&[(8.0, 16.5), (8.0, 21.0), (13.0, 16.5)]);
        }
        Icon::Sound(on) => {
            let shape = [(3.5, 9.5), (7.0, 9.5), (11.5, 5.5), (11.5, 18.5), (7.0, 14.5), (3.5, 14.5)];
            p.add(Shape::closed_line(shape.iter().map(|(x, y)| at(*x, *y)).collect(), pen));
            if on {
                arc(11.5, 12.0, 4.0, -0.13, 0.13);
                arc(11.5, 12.0, 8.0, -0.13, 0.13);
            } else {
                line(&[(15.5, 9.5), (20.5, 14.5)]);
                line(&[(20.5, 9.5), (15.5, 14.5)]);
            }
        }
    }
}

// ---------------------------------------------------------------- controls

#[cfg(test)]
pub fn controls() -> Id {
    Id::unique("controls")
}

/// Everything that can be clicked goes through here. `kind` keeps apart two controls that carry
/// the same name, such as the page and the fader called "Ma voix".
pub fn touch(ui: &Ui, rect: Rect, kind: &str, name: &str, sense: Sense) -> Response {
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Vec<(String, Rect)>>(controls()).push((format!("{kind} {name}"), rect)));
    ui.interact(rect, ui.scope_id().with((kind, name)), sense).on_hover_cursor(CursorIcon::PointingHand)
}

/// Shown only to those who use the keyboard.
fn focus_ring(ui: &Ui, r: &Response, rect: Rect, radius: f32) {
    let (tab, click) = ui.input(|i| (i.key_pressed(Key::Tab), i.pointer.any_pressed()));
    let keyboard = ui.ctx().data_mut(|d| {
        let using = d.get_temp_mut_or_default::<bool>(Id::unique("keyboard"));
        *using = !click && (*using || tab);
        *using
    });
    if keyboard && r.has_focus() {
        ui.painter().rect_stroke(rect.expand(3.0), radius + 3.0, Stroke::new(2.0, INK), StrokeKind::Outside);
    }
}

/// Mouse and keyboard handling shared by all that slides. `along` maps a pointer to 0..1.
pub fn drag(ui: &Ui, rect: Rect, kind: &str, name: &str, value: &mut f32, reset: f32, along: impl Fn(Pos2) -> f32) -> Response {
    let mut r = touch(ui, rect, kind, name, Sense::click_and_drag());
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
    if *value != before {
        r.mark_changed();
    }
    let shown = *value as f64;
    r.widget_info(|| WidgetInfo::slider(true, shown, name));
    r
}

/// A handle that swells under the mouse.
pub fn bead(ui: &Ui, r: &Response, at: Pos2, radius: f32) {
    let held = glide_on(ui.ctx(), r.id.with("held"), r.hovered() || r.dragged());
    let pressed = glide_on(ui.ctx(), r.id.with("pressed"), r.dragged());
    let radius = radius * (1.0 + 0.22 * held);
    let p = ui.painter();
    p.circle_filled(at, radius + 9.0 * pressed, veil(0.18 * pressed));
    let rect = Rect::from_center_size(at, Vec2::splat(radius * 2.0));
    p.add(Shadow { offset: [0, 3], blur: 9, spread: 0, color: Color32::from_black_alpha(120) }.as_shape(rect, radius));
    p.circle_filled(at, radius, INK);
    focus_ring(ui, r, rect, radius);
}

pub struct Slider<'a> {
    pub name: &'a str,
    pub reset: f32,
    pub shown: String,
    /// Zero is in the middle.
    pub centered: bool,
}

pub fn slider(ui: &Ui, rect: Rect, hue: Hue, on: bool, value: &mut f32, s: Slider) -> bool {
    let track = Rect::from_min_size(rect.left_top() + vec2(0.0, 31.0), vec2(rect.width(), 7.0));
    // The bead stays inside the track.
    let (start, end) = (track.left() + 9.0, track.right() - 9.0);
    let r = drag(ui, track.expand2(vec2(0.0, 12.0)), "slider", s.name, value, s.reset, |p| (p.x - start) / (end - start));
    let ctx = ui.ctx();
    // Close behind the mouse, but a new style makes the bead travel.
    let at = glide(ctx, r.id.with("at"), *value, if r.dragged() { 60.0 } else { 11.0 });
    let lit = glide_on(ctx, r.id.with("lit"), on);
    let near = glide_on(ctx, r.id.with("near"), r.hovered() || r.dragged());
    let p = ui.painter();
    p.text(rect.left_top(), Align2::LEFT_TOP, s.name, regular(15.0), INK);
    p.text(rect.right_top(), Align2::RIGHT_TOP, s.shown, semibold(14.0), INK.gamma_multiply(0.72 + 0.28 * near));
    let x = lerp(start..=end, at);
    let from = if s.centered { track.center().x } else { track.left() };
    p.rect_filled(track, 4, veil(0.13));
    p.rect_filled(Rect::from_x_y_ranges(from.min(x)..=from.max(x), track.y_range()), 4, mix(veil(0.35), hue.sheen, lit));
    if s.centered {
        p.circle_filled(track.center(), 2.0, INK);
    }
    bead(ui, &r, pos2(x, track.center().y), 9.0);
    r.changed()
}

pub fn chip(ui: &Ui, rect: Rect, name: &str, on: bool, hue: Hue) -> bool {
    let r = touch(ui, rect, "chip", name, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    let ctx = ui.ctx();
    let lit = glide_on(ctx, r.id.with("lit"), on);
    let near = glide_on(ctx, r.id.with("near"), r.hovered());
    let press = glide(ctx, r.id.with("press"), r.is_pointer_button_down_on() as u8 as f32, 30.0);
    let shape = rect.shrink2(rect.size() * 0.03 * press);
    let p = ui.painter();
    // Readable over the brightest fold.
    p.rect_filled(shape, shape.height() / 2.0, hue.deep.gamma_multiply(0.6));
    p.rect_filled(shape, shape.height() / 2.0, veil(0.1 + 0.09 * near));
    // The colour spreads from the middle.
    let spread = Rect::from_center_size(shape.center(), shape.size() * vec2(0.4 + 0.6 * lit, 0.4 + 0.6 * lit));
    p.rect_filled(spread, spread.height() / 2.0, hue.sheen.gamma_multiply(lit));
    p.text(shape.center(), Align2::CENTER_CENTER, name, semibold(14.0), mix(INK, hue.deep, lit));
    focus_ring(ui, &r, rect, rect.height() / 2.0);
    r.clicked()
}

/// A switch with its label on its left. Returns its left edge.
pub fn switch(ui: &Ui, right: Pos2, name: &str, label: &str, on: &mut bool, hue: Hue) -> (f32, bool) {
    let p = ui.painter();
    let track = Rect::from_min_size(right - vec2(44.0, 13.0), vec2(44.0, 26.0));
    let text = p.layout_no_wrap(label.into(), regular(14.0), INK);
    let left = track.left() - 10.0 - text.size().x;
    let r = touch(ui, Rect::from_x_y_ranges(left..=right.x, right.y - 17.0..=right.y + 17.0), "switch", name, Sense::click());
    if r.clicked() {
        *on = !*on;
    }
    let now = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, true, now, label));
    p.galley(pos2(left, right.y - text.size().y / 2.0), text, INK);
    let lit = glide_on(ui.ctx(), r.id.with("lit"), now);
    let near = glide_on(ui.ctx(), r.id.with("near"), r.hovered());
    p.rect_filled(track, 13, mix(veil(0.16 + 0.08 * near), hue.sheen, lit));
    let x = lerp(track.left() + 13.0..=track.right() - 13.0, lit);
    // It stretches on the way.
    let knob = Rect::from_center_size(pos2(x, right.y), vec2(18.0 + 20.0 * lit * (1.0 - lit), 18.0));
    p.rect_filled(knob, 9, mix(INK, hue.deep, lit));
    focus_ring(ui, &r, track, 13.0);
    (left, r.clicked())
}

/// A vertical volume: a tube filled up to the volume, in which the sound rises.
pub fn tube(ui: &Ui, rect: Rect, name: &str, value: &mut f32, unity: f32, look: (Icon, Color32), level: f32, mute: bool) -> bool {
    let r = drag(ui, rect.expand2(vec2(6.0, 0.0)), "fader", name, value, unity, |p| {
        let v = (rect.bottom() - 8.0 - p.y) / (rect.height() - 16.0);
        if (v - unity).abs() < 0.015 { unity } else { v }
    });
    let ctx = ui.ctx();
    let at = glide(ctx, r.id.with("at"), *value, if r.dragged() { 60.0 } else { 11.0 });
    let off = glide_on(ctx, r.id.with("off"), mute);
    let near = glide_on(ctx, r.id.with("near"), r.hovered() || r.dragged());
    let color = mix(look.1, mix(look.1, Color32::from_gray(90), 0.75), off);
    let p = ui.painter();
    let radius = rect.width() / 2.0;
    p.rect_filled(rect, radius, veil(0.08 + 0.04 * near));
    let top = rect.bottom() - 8.0 - (rect.height() - 16.0) * at;
    let part = |top: f32, color: Color32| {
        let shown = Rect::from_x_y_ranges(rect.x_range(), top..=rect.bottom());
        p.with_clip_rect(shown.intersect(p.clip_rect())).rect_filled(rect, radius, color);
    };
    part(top, color.gamma_multiply(0.55 + 0.1 * near));
    part(rect.bottom() - (rect.bottom() - top) * level, if level > 0.97 { RED } else { color });
    let grip = Rect::from_center_size(pos2(rect.center().x, top), vec2(rect.width() + 6.0 * near, 5.0 + near));
    p.rect_filled(grip, 3, INK.gamma_multiply(1.0 - 0.45 * off));
    if unity < 1.0 {
        let y = rect.bottom() - 8.0 - (rect.height() - 16.0) * unity;
        p.hline(rect.right() + 5.0..=rect.right() + 10.0, y, Stroke::new(2.0, veil(0.5)));
    }
    let drawn = pos2(rect.center().x, rect.bottom() - radius);
    icon(p, drawn, 22.0, look.0, INK);
    focus_ring(ui, &r, rect, radius);
    r.changed()
}

/// A round button that holds an icon.
pub fn round(ui: &Ui, center: Pos2, name: &str, which: Icon, on: bool, color: Color32) -> bool {
    let rect = Rect::from_center_size(center, Vec2::splat(40.0));
    let r = touch(ui, rect, "round", name, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    let lit = glide_on(ui.ctx(), r.id.with("lit"), on);
    let near = glide_on(ui.ctx(), r.id.with("near"), r.hovered());
    let press = glide(ui.ctx(), r.id.with("press"), r.is_pointer_button_down_on() as u8 as f32, 30.0);
    ui.painter().circle_filled(center, 20.0 - 1.5 * press, mix(veil(0.09 + 0.09 * near), color, lit));
    icon(ui.painter(), center, 20.0, which, INK);
    focus_ring(ui, &r, rect, 20.0);
    r.on_hover_text(name).clicked()
}

/// An entry of the menu on the left.
pub fn entry(ui: &Ui, rect: Rect, name: &str, which: Icon, here: bool) -> bool {
    let r = touch(ui, rect, "page", name, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Tab, true, here, name));
    let lit = glide_on(ui.ctx(), r.id.with("lit"), here);
    let near = glide_on(ui.ctx(), r.id.with("near"), r.hovered());
    let color = INK.gamma_multiply(0.72 + 0.28 * lit.max(near));
    icon(ui.painter(), rect.center_top() + vec2(0.0, 25.0), 25.0 + 2.0 * near, which, color);
    ui.painter().text(rect.center_bottom() - vec2(0.0, 15.0), Align2::CENTER_CENTER, name, semibold(13.0), color);
    focus_ring(ui, &r, rect, 18.0);
    r.clicked()
}
