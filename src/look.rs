//! How Velours looks and moves: colours, letters, springs, icons and controls.
use eframe::egui::*;
use std::f32::consts::TAU;
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_CLOAK, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::EnumThreadWindows;

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

// Dark plum velvet, from the back to the front.
pub const GROUND: Color32 = rgb(0x120E19);
pub const RAIL: Color32 = rgb(0x17121F);
pub const PANEL: Color32 = rgb(0x1E1828);
pub const RAISED: Color32 = rgb(0x2B2338);
pub const HOVER: Color32 = rgb(0x382D49);

pub const INK: Color32 = rgb(0xF7F2FB);
pub const SOFT: Color32 = rgb(0xBFB6CC);
pub const FAINT: Color32 = rgb(0x9A91AB);

// Warm for the voice that leaves, cool for the sound that comes in.
pub const CORAL: Color32 = rgb(0xFF7D68);
pub const ROSE: Color32 = rgb(0xFF66A6);
pub const AMBER: Color32 = rgb(0xFFB84D);
pub const TEAL: Color32 = rgb(0x45DCC8);
pub const BLUE: Color32 = rgb(0x6CA6FF);
pub const RED: Color32 = rgb(0xFF4D5E);
pub const GREEN: Color32 = rgb(0x5BE39A);

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}
/// A lighter patch on any of the backgrounds.
pub fn veil(strength: f32) -> Color32 {
    INK.gamma_multiply(strength)
}
/// Fast at first, then it settles.
pub fn settle(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

// ---------------------------------------------------------------- letters

fn family(name: &str, size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(name.into()))
}
/// The letters of measuring instruments, for titles and numbers.
pub fn title(size: f32) -> FontId {
    family("title", size)
}
pub fn digits(size: f32) -> FontId {
    family("digits", size)
}
pub fn bold(size: f32) -> FontId {
    family("bold", size)
}
pub fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Windows brings them all, an older one a few less: each family has something to fall back on.
fn letters() -> FontDefinitions {
    let folder = std::env::var("WINDIR").unwrap_or("C:\\Windows".into()) + "\\Fonts\\";
    let named = |name: &str| FontFamily::Name(name.into());
    let segoe = |weight: f32| vec![(*b"wght", weight), (*b"opsz", 10.5)];
    let mut fonts = FontDefinitions::empty();
    for (family, file, axes) in [
        (FontFamily::Proportional, "SegUIVar.ttf", segoe(400.0)),
        (FontFamily::Proportional, "segoeui.ttf", vec![]),
        (FontFamily::Monospace, "segoeui.ttf", vec![]),
        (named("bold"), "SegUIVar.ttf", segoe(600.0)),
        (named("bold"), "seguisb.ttf", vec![]),
        (named("title"), "bahnschrift.ttf", vec![(*b"wght", 620.0)]),
        (named("title"), "seguisb.ttf", vec![]),
        (named("digits"), "bahnschrift.ttf", vec![(*b"wght", 420.0)]),
        (named("digits"), "segoeui.ttf", vec![]),
        (FontFamily::Proportional, "arial.ttf", vec![]),
        (FontFamily::Monospace, "arial.ttf", vec![]),
        (named("bold"), "arial.ttf", vec![]),
        (named("title"), "arial.ttf", vec![]),
        (named("digits"), "arial.ttf", vec![]),
    ] {
        if let Ok(bytes) = std::fs::read(format!("{folder}{file}")) {
            let key = format!("{family:?} {file}");
            let mut data = FontData::from_owned(bytes);
            // Segoe sits a little low on its line and Bahnschrift a little high: side by side it shows.
            data.tweak.y_offset_factor = match &file[..2] {
                "ba" => 0.06,
                "ar" => 0.0,
                _ => -0.07,
            };
            data.tweak.coords = epaint::text::VariationCoords::new(axes.iter().map(|(axis, at)| (axis, *at)));
            fonts.font_data.insert(key.clone(), Arc::new(data));
            fonts.families.entry(family).or_default().push(key);
        }
    }
    fonts
}

pub fn dress(ctx: &Context) {
    ctx.set_fonts(letters());
    ctx.set_theme(Theme::Dark);
    let still = !windows_animates();
    ctx.global_style_mut(|s| {
        let v = &mut s.visuals;
        v.window_fill = RAISED;
        v.window_stroke = Stroke::new(1.0, veil(0.12));
        v.window_shadow = Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(130) };
        v.popup_shadow = v.window_shadow;
        v.menu_corner_radius = CornerRadius::same(12);
        v.override_text_color = Some(INK);
        v.selection.bg_fill = HOVER;
        v.selection.stroke = Stroke::new(1.0, INK);
        for (w, fill) in [(&mut v.widgets.inactive, 0.07), (&mut v.widgets.hovered, 0.13), (&mut v.widgets.active, 0.18), (&mut v.widgets.open, 0.13)] {
            w.weak_bg_fill = veil(fill);
            w.bg_fill = veil(fill);
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = CornerRadius::same(10);
            w.expansion = 0.0;
        }
        s.text_styles.insert(TextStyle::Body, text(14.0));
        s.text_styles.insert(TextStyle::Button, text(14.0));
        s.spacing.interact_size.y = 38.0;
        s.spacing.button_padding = vec2(14.0, 8.0);
        s.interaction.tooltip_delay = 0.45;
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

/// One of the looks that Windows gives to a window. Older versions ignore those they do not know.
fn frame(what: DWMWINDOWATTRIBUTE, value: u32) {
    unsafe extern "system" fn each(window: HWND, look: LPARAM) -> windows::core::BOOL {
        let (what, value) = unsafe { *(look.0 as *const (DWMWINDOWATTRIBUTE, u32)) };
        let _ = unsafe { DwmSetWindowAttribute(window, what, &raw const value as _, 4) };
        true.into()
    }
    let look = (what, value);
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(&raw const look as isize));
    }
}
/// The title bar takes the colour of the page.
pub fn title_bar(color: Color32) {
    frame(DWMWA_CAPTION_COLOR, u32::from_le_bytes([color.r(), color.g(), color.b(), 0]));
}
/// Out of sight, while it is there and draws itself.
pub fn cloak(on: bool) {
    frame(DWMWA_CLOAK, on as u32);
}

// ---------------------------------------------------------------- movement

/// Time since the last frame, unless nothing was moving.
pub fn dt(ctx: &Context) -> f32 {
    ctx.input(|i| i.stable_dt).min(0.05)
}
/// Animations are switched off in Windows.
pub fn still(ctx: &Context) -> bool {
    ctx.global_style().animation_time == 0.0
}
/// How much of the way to go in this frame.
pub fn ease(ctx: &Context, speed: f32) -> f32 {
    if still(ctx) { 1.0 } else { 1.0 - (-dt(ctx) * speed).exp() }
}

/// Follows `target` smoothly. It can change its mind half-way, and asks for frames only while it
/// moves. The first time it starts at `from`.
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
pub fn glide_on(ctx: &Context, id: Id, on: bool) -> f32 {
    glide(ctx, id, on as u8 as f32, 16.0)
}

/// Like `glide`, with some weight: it goes a little too far and comes back.
pub fn spring_from(ctx: &Context, id: Id, from: f32, target: f32, stiffness: f32) -> f32 {
    let (mut at, mut speed): (f32, f32) = ctx.data(|d| d.get_temp(id)).unwrap_or((from, 0.0));
    if still(ctx) {
        (at, speed) = (target, 0.0);
    }
    const STEPS: usize = 5;
    let step = dt(ctx) / STEPS as f32;
    for _ in 0..STEPS {
        speed += ((target - at) * stiffness - speed * 1.4 * stiffness.sqrt()) * step;
        at += speed * step;
    }
    if (target - at).abs() < 0.001 && speed.abs() < 0.02 {
        (at, speed) = (target, 0.0);
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, (at, speed)));
    at
}
pub fn spring(ctx: &Context, id: Id, target: f32, stiffness: f32) -> f32 {
    spring_from(ctx, id, target, target, stiffness)
}

// ---------------------------------------------------------------- shapes

pub fn panel(p: &Painter, rect: Rect) {
    p.rect_filled(rect, 18, PANEL);
    p.rect_stroke(rect, 18, Stroke::new(1.0, veil(0.045)), StrokeKind::Inside);
}

pub fn drop_shadow(p: &Painter, rect: Rect, radius: f32, strength: u8) {
    let radius = CornerRadius::same(radius.min(255.0) as u8);
    p.add(Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha(strength) }.as_shape(rect, radius));
}

/// Part of a circle, angles in turns from the right, clockwise.
pub fn arc(p: &Painter, center: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) {
    let n = ((to - from).abs() * radius.max(8.0) * 1.6).ceil().clamp(2.0, 90.0) as usize;
    let at = |i: usize| center + radius * Vec2::angled(lerp(from..=to, i as f32 / n as f32) * TAU);
    p.add(Shape::line((0..=n).map(at).collect(), stroke));
    p.circle_filled(at(0), stroke.width / 2.0, stroke.color);
    p.circle_filled(at(n), stroke.width / 2.0, stroke.color);
}

/// The surface under a curve, lit at the top.
pub fn under(p: &Painter, curve: &[Pos2], bottom: f32, top: Color32, low: Color32) {
    let mut mesh = Mesh::default();
    let highest = curve.iter().map(|at| at.y).fold(bottom, f32::min);
    for (i, at) in curve.iter().enumerate() {
        let lit = mix(low, top, (bottom - at.y) / (bottom - highest).max(1.0));
        mesh.colored_vertex(*at, lit);
        mesh.colored_vertex(pos2(at.x, bottom), low);
        if i > 0 {
            let n = i as u32 * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(mesh);
}

/// A rounded rectangle that is lighter around `light`.
pub fn lit_rect(p: &Painter, rect: Rect, radius: f32, light: Pos2, [near, far]: [Color32; 2]) {
    let mut outline = vec![];
    for (corner, turn) in [(rect.right_bottom() - vec2(radius, radius), 0.0), (rect.left_bottom() + vec2(radius, -radius), 0.25), (rect.left_top() + vec2(radius, radius), 0.5), (rect.right_top() + vec2(-radius, radius), 0.75)] {
        outline.extend((0..=8).map(|i| corner + radius * Vec2::angled((turn + i as f32 / 32.0) * TAU)));
    }
    // Rings, so that the light fades like light and not like a tent.
    const RINGS: usize = 6;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(light, near);
    for ring in 1..=RINGS {
        let t = ring as f32 / RINGS as f32;
        let color = mix(near, far, t * t * (3.0 - 2.0 * t));
        outline.iter().for_each(|at| mesh.colored_vertex(light.lerp(*at, t), color));
    }
    let n = outline.len() as u32;
    for i in 0..n {
        let next = (i + 1) % n;
        mesh.add_triangle(0, 1 + i, 1 + next);
        for ring in 0..RINGS as u32 - 1 {
            let (a, b) = (1 + ring * n, 1 + (ring + 1) * n);
            mesh.add_triangle(a + i, b + i, a + next);
            mesh.add_triangle(b + i, a + next, b + next);
        }
    }
    p.add(mesh);
    p.add(Shape::closed_line(outline, Stroke::new(1.0, far)));
}

// ---------------------------------------------------------------- icons

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Mixer,
    Mic,
    Face,
    Knob,
    Headphones,
    Gear,
    Bubble,
    Speaker,
    Ear,
    Stop,
    Record,
    Plus,
    Cross,
    Gamepad,
    Live,
    Note,
    Film,
    Moon,
    Shield,
    Wand,
    Update,
}

/// Drawn on a 24 × 24 grid, all with the same round pen.
pub fn icon(p: &Painter, center: Pos2, size: f32, which: Icon, color: Color32) {
    let k = size / 24.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * k;
    let pen = Stroke::new(1.8 * k, color);
    let line = |points: &[(f32, f32)]| {
        for (x, y) in [points[0], points[points.len() - 1]] {
            p.circle_filled(at(x, y), 0.9 * k, color);
        }
        p.add(Shape::line(points.iter().map(|(x, y)| at(*x, *y)).collect(), pen));
    };
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| self::arc(p, at(x, y), r * k, from, to, pen);
    let frame = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), r * k, pen, StrokeKind::Middle);
    };
    let dot = |x: f32, y: f32, r: f32| {
        p.circle_filled(at(x, y), r * k, color);
    };
    let ring = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r * k, pen);
    };
    let shape = |points: &[(f32, f32)]| {
        p.add(Shape::closed_line(points.iter().map(|(x, y)| at(*x, *y)).collect(), pen));
    };
    match which {
        Icon::Mixer => {
            for (x, y) in [(5.0, 15.0), (12.0, 8.0), (19.0, 13.0)] {
                line(&[(x, 3.5), (x, y - 2.4)]);
                line(&[(x, y + 2.4), (x, 20.5)]);
                frame(x - 2.6, y - 1.6, x + 2.6, y + 1.6, 1.4);
            }
        }
        Icon::Mic => {
            frame(9.0, 2.8, 15.0, 13.8, 3.0);
            arc(12.0, 10.8, 6.5, 0.0, 0.5);
            line(&[(12.0, 17.3), (12.0, 21.0)]);
        }
        Icon::Face => {
            ring(12.0, 12.0, 9.0);
            dot(8.7, 9.8, 1.35);
            dot(15.3, 9.8, 1.35);
            arc(12.0, 12.2, 4.6, 0.06, 0.44);
        }
        Icon::Knob => {
            arc(12.0, 13.0, 9.2, 0.39, 1.11);
            ring(12.0, 13.0, 5.0);
            line(&[(12.6, 11.9), (14.3, 9.0)]);
        }
        Icon::Headphones => {
            arc(12.0, 12.0, 8.5, 0.5, 1.0);
            line(&[(3.5, 12.0), (3.5, 16.0)]);
            line(&[(20.5, 12.0), (20.5, 16.0)]);
            frame(3.5, 13.5, 7.5, 20.5, 1.8);
            frame(16.5, 13.5, 20.5, 20.5, 1.8);
        }
        Icon::Gear => {
            for i in 0..8 {
                let way = Vec2::angled(i as f32 / 8.0 * TAU) * k;
                p.line_segment([at(12.0, 12.0) + way * 6.6, at(12.0, 12.0) + way * 9.0], Stroke::new(3.1 * k, color));
            }
            ring(12.0, 12.0, 6.2);
            ring(12.0, 12.0, 2.3);
        }
        Icon::Bubble => {
            frame(3.0, 4.0, 21.0, 16.5, 4.0);
            line(&[(8.0, 16.5), (8.0, 21.0), (13.0, 16.5)]);
        }
        Icon::Speaker => {
            shape(&[(3.5, 9.5), (7.0, 9.5), (11.5, 5.5), (11.5, 18.5), (7.0, 14.5), (3.5, 14.5)]);
            arc(11.5, 12.0, 4.0, -0.13, 0.13);
            arc(11.5, 12.0, 8.0, -0.13, 0.13);
        }
        Icon::Ear => {
            arc(12.3, 8.8, 6.2, 0.5, 1.0);
            line(&[(18.5, 8.8), (18.1, 11.0), (17.0, 12.8), (15.4, 14.4), (14.0, 16.0), (13.6, 17.8)]);
            arc(10.1, 17.8, 3.5, 0.0, 0.42);
            arc(12.3, 8.8, 2.6, 0.5, 1.0);
            line(&[(14.9, 8.8), (14.4, 10.6), (12.6, 12.0)]);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(at(6.0, 6.0), at(18.0, 18.0)), 2.5 * k, color);
        }
        Icon::Record => {
            ring(12.0, 12.0, 8.8);
            dot(12.0, 12.0, 4.4);
        }
        Icon::Plus => {
            line(&[(12.0, 5.5), (12.0, 18.5)]);
            line(&[(5.5, 12.0), (18.5, 12.0)]);
        }
        Icon::Cross => {
            line(&[(7.0, 7.0), (17.0, 17.0)]);
            line(&[(17.0, 7.0), (7.0, 17.0)]);
        }
        Icon::Gamepad => {
            frame(2.5, 7.0, 21.5, 17.5, 5.2);
            line(&[(8.0, 10.2), (8.0, 14.3)]);
            line(&[(5.95, 12.25), (10.05, 12.25)]);
            dot(14.8, 13.6, 1.2);
            dot(17.6, 10.9, 1.2);
        }
        Icon::Live => {
            dot(12.0, 12.0, 2.4);
            for r in [5.6, 9.2] {
                arc(12.0, 12.0, r, -0.12, 0.12);
                arc(12.0, 12.0, r, 0.38, 0.62);
            }
        }
        Icon::Note => {
            line(&[(9.0, 17.5), (9.0, 5.5), (19.0, 3.5), (19.0, 15.5)]);
            ring(6.4, 17.6, 2.6);
            ring(16.4, 15.6, 2.6);
        }
        Icon::Film => {
            frame(3.0, 5.0, 21.0, 19.0, 3.0);
            p.add(Shape::convex_polygon([(10.0, 9.0), (15.2, 12.0), (10.0, 15.0)].map(|(x, y)| at(x, y)).to_vec(), color, Stroke::new(0.8 * k, color)));
        }
        Icon::Moon => {
            arc(11.4, 12.6, 8.4, 0.03, 0.72);
            arc(16.6, 7.9, 6.2, 0.29, 0.6);
        }
        Icon::Shield => {
            shape(&[(12.0, 3.0), (19.5, 5.8), (19.0, 12.6), (16.4, 17.4), (12.0, 21.0), (7.6, 17.4), (5.0, 12.6), (4.5, 5.8)]);
            line(&[(8.8, 11.8), (11.2, 14.2), (15.4, 9.4)]);
        }
        Icon::Wand => {
            line(&[(4.0, 20.0), (14.2, 9.8)]);
            for (x, y, r) in [(17.4, 6.6, 3.2), (8.0, 6.0, 1.9), (18.6, 15.4, 1.9)] {
                line(&[(x - r, y), (x + r, y)]);
                line(&[(x, y - r), (x, y + r)]);
            }
        }
        Icon::Update => {
            line(&[(12.0, 3.5), (12.0, 15.0)]);
            line(&[(7.2, 10.4), (12.0, 15.2), (16.8, 10.4)]);
            line(&[(4.5, 20.0), (19.5, 20.0)]);
        }
    }
}

/// The line that strikes out what is muted, drawn as far as `t`.
fn strike(p: &Painter, center: Pos2, size: f32, [color, behind]: [Color32; 2], t: f32) {
    if t > 0.01 {
        let way = vec2(size, size) * 0.4;
        let ends = [center - way, center - way + way * 2.0 * t];
        p.line_segment(ends, Stroke::new(size * 0.24, behind));
        p.line_segment(ends, Stroke::new(size * 0.08, color));
    }
}

// ---------------------------------------------------------------- controls

#[cfg(test)]
pub fn controls() -> Id {
    Id::unique("controls")
}

/// Everything that can be clicked goes through here. `kind` keeps apart two controls that carry
/// the same name, such as a page and a fader.
pub fn touch(ui: &Ui, rect: Rect, kind: &str, name: &str, sense: Sense) -> Response {
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Vec<(String, Rect)>>(controls()).push((format!("{kind} {name}"), rect.intersect(ui.clip_rect()))));
    ui.interact(rect, ui.scope_id().with((kind, name)), sense).on_hover_cursor(CursorIcon::PointingHand)
}

/// Shown only to those who use the keyboard.
pub fn focus_ring(ui: &Ui, r: &Response, rect: Rect, radius: f32) {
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

/// How far a control is lit, hovered and pressed, each on its way.
pub fn feel(ui: &Ui, r: &Response, on: bool) -> [f32; 3] {
    let ctx = ui.ctx();
    let press = glide(ctx, r.id.with("press"), r.is_pointer_button_down_on() as u8 as f32, 30.0);
    [glide_on(ctx, r.id.with("lit"), on), glide_on(ctx, r.id.with("near"), r.hovered() || r.dragged()), press]
}

/// The wheel and the arrows, for all that slides or turns. Returns how far to go.
fn nudge(ui: &Ui, r: &Response) -> f32 {
    let mut step = 0.0;
    if r.hovered() {
        step += ui.input(|i| i.smooth_scroll_delta().y) / 900.0;
    }
    if r.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        step += ui.input(|i| {
            let n = |k| i.num_presses(k) as f32;
            0.05 * (n(Key::ArrowRight) + n(Key::ArrowUp) - n(Key::ArrowLeft) - n(Key::ArrowDown)) + n(Key::End) - n(Key::Home)
        });
    }
    step
}

fn told(r: &mut Response, before: f32, value: f32, name: &str) -> bool {
    if value != before {
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::slider(true, value as f64, name));
    value != before
}

/// What slides follows the pointer. `along` maps a point to 0..1.
pub fn drag(ui: &Ui, rect: Rect, kind: &str, name: &str, value: &mut f32, reset: f32, along: impl Fn(Pos2) -> f32) -> Response {
    let mut r = touch(ui, rect, kind, name, Sense::click_and_drag());
    let before = *value;
    if r.double_clicked() {
        *value = reset;
    } else if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.clicked()) {
        *value = along(p).clamp(0.0, 1.0);
        r.request_focus();
    }
    let step = nudge(ui, &r);
    if step != 0.0 {
        *value = (*value + step).clamp(0.0, 1.0);
    }
    told(&mut r, before, *value, name);
    r
}

/// A handle that swells under the mouse, when it is `near`.
pub fn bead(ui: &Ui, r: &Response, at: Pos2, radius: f32, color: Color32, near: f32) {
    let held = glide_on(ui.ctx(), r.id.with("held"), r.dragged());
    let radius = radius * (1.0 + 0.2 * near);
    let p = ui.painter();
    p.circle_filled(at, radius + 9.0 * held, color.gamma_multiply(0.22 * held));
    let rect = Rect::from_center_size(at, Vec2::splat(radius * 2.0));
    drop_shadow(p, rect, radius, 130);
    p.circle_filled(at, radius, INK);
    p.circle_filled(at, radius * (0.62 - 0.12 * held), color);
    focus_ring(ui, r, rect, radius);
}

pub struct Knob<'a> {
    pub name: &'a str,
    pub what: &'a str,
    pub reset: f32,
    pub shown: String,
    /// Zero is at the top.
    pub centered: bool,
    /// It clicks from one position to the next.
    pub steps: Option<usize>,
    pub color: Color32,
    pub on: bool,
    pub radius: f32,
}

/// Turned by dragging up or down, with the wheel or with the arrows. A double click puts it back.
pub fn knob(ui: &Ui, center: Pos2, value: &mut f32, k: Knob) -> bool {
    let radius = k.radius;
    let mut r = touch(ui, Rect::from_center_size(center, Vec2::splat(radius * 2.0 + 14.0)), "knob", k.name, Sense::click_and_drag());
    let (ctx, before) = (ui.ctx(), *value);
    let snap = |v: f32| {
        let n = k.steps.map_or(100.0, |n| (n - 1) as f32);
        (v * n).round() / n
    };
    // Between two positions the hand keeps moving: what it has done is kept apart.
    let hand = r.id.with("hand");
    let mut at: f32 = ctx.data(|d| d.get_temp(hand)).unwrap_or(before);
    if !r.dragged() && !r.hovered() && !r.has_focus() || snap(at) != snap(before) {
        at = before;
    }
    if r.double_clicked() {
        at = k.reset;
    } else if r.dragged() || r.clicked() {
        r.request_focus();
        let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        at += (r.drag_delta().x - r.drag_delta().y) / 170.0 * fine;
    }
    let step = nudge(ui, &r);
    // An arrow always reaches the next position.
    at += if step.abs() >= 0.05 { step.signum() * step.abs().max(k.steps.map_or(0.0, |n| 1.0 / (n - 1) as f32)) } else { step };
    at = at.clamp(0.0, 1.0);
    ctx.data_mut(|d| d.insert_temp(hand, at));
    if snap(at) != snap(before) {
        *value = snap(at);
    }
    let changed = told(&mut r, before, *value, k.name);
    r = r.on_hover_cursor(CursorIcon::ResizeVertical);

    // Close behind the hand, but a new style makes it swing.
    let shown = spring(ctx, r.id.with("at"), *value, if r.dragged() { 2400.0 } else { 420.0 }).clamp(-0.02, 1.02);
    let [lit, near, _] = feel(ui, &r, k.on);
    let color = mix(FAINT, k.color, lit);
    let p = ui.painter();
    // From the bottom left, over the top, to the bottom right.
    let turn = |t: f32| 0.375 + 0.75 * t;
    let ring = radius + 5.0;
    arc(p, center, ring, turn(0.0), turn(1.0), Stroke::new(3.0, veil(0.09 + 0.06 * near)));
    if let Some(n) = k.steps.filter(|n| *n < 9) {
        for i in 0..n {
            p.circle_filled(center + ring * Vec2::angled(turn(i as f32 / (n - 1) as f32) * TAU), 1.7, veil(0.35));
        }
    }
    let from = if k.centered { 0.5 } else { 0.0 };
    if (shown - from).abs() > 0.004 {
        arc(p, center, ring, turn(from.min(shown)), turn(from.max(shown)), Stroke::new(3.0, color));
    }
    let body = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    drop_shadow(p, body, radius, 120);
    p.circle_filled(center, radius, mix(HOVER, INK, 0.16 + 0.1 * near));
    p.circle_filled(center + vec2(0.0, 0.8), radius - 0.9, mix(RAISED, HOVER, 0.5 + 0.5 * near));
    let way = Vec2::angled(turn(shown) * TAU);
    p.line_segment([center + way * radius * 0.34, center + way * radius * 0.76], Stroke::new((radius * 0.15).max(2.0), mix(SOFT, INK, lit)));
    p.text(center - vec2(0.0, ring + 13.0), Align2::CENTER_CENTER, k.name, text(12.5), mix(SOFT, INK, near));
    p.text(center + vec2(0.0, ring + 11.0), Align2::CENTER_CENTER, k.shown, digits(13.0), mix(FAINT, INK, 0.45 + 0.55 * near));
    focus_ring(ui, &r, body.expand(5.0), radius + 5.0);
    if !k.what.is_empty() && !r.dragged() {
        r.on_hover_text(k.what);
    }
    changed
}

pub struct Slider<'a> {
    pub name: &'a str,
    pub reset: f32,
    pub shown: String,
    pub centered: bool,
    pub color: Color32,
    pub on: bool,
    /// Room for the name on the left, for the value on the right. Without any they go above.
    pub room: [f32; 2],
}

/// The name, the track, the value.
pub fn slider(ui: &Ui, rect: Rect, value: &mut f32, s: Slider) -> bool {
    let above = s.room == [0.0; 2];
    let (left, right) = (rect.left() + s.room[0], rect.right() - s.room[1]);
    let (y, words) = if above { (rect.bottom() - 7.5, rect.top() + 7.5) } else { (rect.center().y, rect.center().y) };
    let track = Rect::from_min_max(pos2(left, y - 2.5), pos2(right, y + 2.5));
    let r = drag(ui, Rect::from_min_max(pos2(left - 6.0, rect.top()), pos2(right + 6.0, rect.bottom())), "slider", s.name, value, s.reset, |p| {
        let v = (p.x - left) / (right - left);
        if s.centered && (v - 0.5).abs() < 0.02 { 0.5 } else { (v * 100.0).round() / 100.0 }
    });
    let ctx = ui.ctx();
    let at = glide(ctx, r.id.with("at"), *value, if r.dragged() { 60.0 } else { 13.0 });
    let [lit, near, _] = feel(ui, &r, s.on);
    let color = mix(FAINT, s.color, lit);
    let p = ui.painter();
    let size = if above { 12.5 } else { 13.0 };
    p.text(pos2(rect.left(), words), Align2::LEFT_CENTER, s.name, text(size), mix(SOFT, INK, near));
    p.text(pos2(rect.right(), words), Align2::RIGHT_CENTER, s.shown, digits(size), mix(FAINT, INK, 0.45 + 0.55 * near));
    let x = lerp(left..=right, at);
    let from = if s.centered { track.center().x } else { left };
    p.rect_filled(track, 3, veil(0.1 + 0.05 * near));
    p.rect_filled(Rect::from_x_y_ranges(from.min(x)..=from.max(x), track.y_range()), 3, color);
    bead(ui, &r, pos2(x, y), 6.5, color, near);
    r.changed()
}

/// A choice among others. `closes` adds a cross, and the second answer tells it was clicked.
pub fn chip(ui: &Ui, rect: Rect, name: &str, on: bool, color: Color32, closes: bool) -> [bool; 2] {
    let r = touch(ui, if closes { rect.with_max_x(rect.right() - 26.0) } else { rect }, "chip", name, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    let [lit, near, press] = feel(ui, &r, on);
    let shape = rect.shrink2(rect.size() * 0.025 * press);
    let p = ui.painter();
    let round = shape.height() / 2.0;
    p.rect_filled(shape, round, mix(PANEL, HOVER, 0.45 + 0.55 * near));
    if lit > 0.0 {
        // The colour spreads from the middle.
        let spread = Rect::from_center_size(shape.center(), vec2(lerp(shape.height()..=shape.width(), settle(lit)), shape.height()));
        p.rect_filled(spread, round, color.gamma_multiply(lit));
    }
    let shift = if closes { 9.0 } else { 0.0 };
    p.text(shape.center() - vec2(shift, 0.0), Align2::CENTER_CENTER, name, bold(13.0), mix(mix(SOFT, INK, near), GROUND, lit));
    focus_ring(ui, &r, rect, round);
    let mut gone = false;
    if closes {
        let at = pos2(shape.right() - 14.0, shape.center().y);
        let cross = touch(ui, Rect::from_center_size(at, Vec2::splat(22.0)), "drop", name, Sense::click());
        cross.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Supprimer {name}")));
        let hover = glide_on(ui.ctx(), cross.id.with("near"), cross.hovered());
        p.circle_filled(at, 8.5, Color32::from_black_alpha((80.0 * hover) as u8));
        icon(p, at, 13.0, Icon::Cross, mix(mix(SOFT, INK, near.max(hover)), GROUND, lit * (1.0 - hover)));
        gone = cross.clicked();
        cross.on_hover_text(format!("Supprimer « {name} »"));
    }
    [r.clicked(), gone]
}
pub fn chip_width(ui: &Ui, name: &str, closes: bool) -> f32 {
    ui.painter().layout_no_wrap(name.into(), bold(13.0), INK).size().x + if closes { 45.0 } else { 27.0 }
}

/// A button with words. `bright` for the one that should be clicked.
pub fn button(ui: &Ui, rect: Rect, name: &str, picture: Option<Icon>, bright: Option<Color32>) -> bool {
    button_as(ui, rect, name, name, picture, bright)
}
/// The same, when its words change: `key` does not.
pub fn button_as(ui: &Ui, rect: Rect, key: &str, name: &str, picture: Option<Icon>, bright: Option<Color32>) -> bool {
    let r = touch(ui, rect, "button", key, Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let [lit, near, press] = feel(ui, &r, bright.is_some());
    let shape = rect.shrink2(vec2(2.0, 1.0) * press);
    let p = ui.painter();
    let color = bright.unwrap_or(HOVER);
    p.rect_filled(shape, 12, mix(mix(RAISED, HOVER, near), mix(color, INK, 0.2 * near), lit));
    let ink = mix(INK, GROUND, lit);
    let words = p.layout_no_wrap(name.into(), bold(13.5), ink);
    let room = if picture.is_some() { 26.0 } else { 0.0 };
    let left = shape.center().x - (words.size().x + room) / 2.0;
    if let Some(which) = picture {
        icon(p, pos2(left + 9.0, shape.center().y), 18.0, which, ink);
    }
    p.galley(pos2(left + room, shape.center().y - words.size().y / 2.0), words, ink);
    focus_ring(ui, &r, rect, 12.0);
    r.clicked()
}

/// A switch with its label on its left, if any. Returns its left edge and whether it was clicked.
pub fn switch(ui: &Ui, right: Pos2, name: &str, label: &str, on: &mut bool, color: Color32) -> (f32, bool) {
    let p = ui.painter();
    let track = Rect::from_min_size(right - vec2(40.0, 12.0), vec2(40.0, 24.0));
    let words = p.layout_no_wrap(label.into(), text(13.5), SOFT);
    let left = track.left() - if label.is_empty() { 0.0 } else { 10.0 + words.size().x };
    let r = touch(ui, Rect::from_x_y_ranges(left..=right.x, right.y - 15.0..=right.y + 15.0), "switch", name, Sense::click());
    if r.clicked() {
        *on = !*on;
    }
    let now = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, true, now, name));
    p.galley(pos2(left, right.y - words.size().y / 2.0), words, SOFT);
    let at = spring(ui.ctx(), r.id.with("at"), now as u8 as f32, 520.0);
    let [lit, near, press] = feel(ui, &r, now);
    p.rect_filled(track, 12, mix(mix(HOVER, INK, 0.08 + 0.1 * near), color, lit));
    // It stretches under the finger.
    let half = 8.5 + 2.5 * press;
    let x = lerp(track.left() + 12.0..=track.right() - 12.0, at.clamp(-0.08, 1.08)) + (0.5 - at) * 5.0 * press;
    let knob = Rect::from_center_size(pos2(x, right.y), vec2(half * 2.0, 17.0));
    drop_shadow(p, knob, 8.0, 90);
    p.rect_filled(knob, 9, mix(SOFT, INK, 0.4 + 0.6 * lit));
    focus_ring(ui, &r, track, 12.0);
    (left, r.clicked())
}

/// A round button that holds an icon, struck out and red when it is `cut`. The names say what a
/// click does, before and after.
pub fn round(ui: &Ui, center: Pos2, radius: f32, names: [&str; 2], which: Icon, color: Color32, cut: bool) -> bool {
    let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    let (r, name) = (touch(ui, rect, "round", names[0], Sense::click()), names[cut as usize]);
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, cut, name));
    let [lit, near, press] = feel(ui, &r, cut);
    let back = mix(mix(RAISED, HOVER, near), mix(RED, INK, 0.12 * near), lit);
    let p = ui.painter();
    p.circle_filled(center, radius - 1.5 * press, back);
    icon(p, center, radius * 1.02, which, mix(color, INK, lit));
    strike(p, center, radius * 1.02, [INK, back], lit);
    focus_ring(ui, &r, rect, radius);
    r.on_hover_text(name).clicked()
}

pub struct Fader<'a> {
    pub name: &'a str,
    pub color: Color32,
    /// Where 100 % is, between 0 and 1.
    pub unity: f32,
    /// Where a double click puts it.
    pub reset: f32,
    pub level: f32,
    pub peak: f32,
    pub mute: bool,
}

/// A mixing desk fader and its meter.
pub fn fader(ui: &Ui, rect: Rect, value: &mut f32, f: Fader) -> bool {
    let (top, bottom) = (rect.top() + 12.0, rect.bottom() - 12.0);
    let r = drag(ui, rect, "fader", f.name, value, f.reset, |p| {
        let v = (bottom - p.y) / (bottom - top);
        if (v - f.unity).abs() < 0.018 { f.unity } else { (v * 200.0).round() / 200.0 }
    })
    .on_hover_cursor(CursorIcon::ResizeVertical);
    let ctx = ui.ctx();
    let at = glide(ctx, r.id.with("at"), *value, if r.dragged() { 60.0 } else { 13.0 });
    let [off, near, _] = feel(ui, &r, f.mute);
    let held = glide_on(ctx, r.id.with("held"), r.dragged());
    let color = mix(f.color, FAINT, off);
    let p = ui.painter();
    let (x, y) = (rect.center().x + 7.0, lerp(bottom..=top, at));
    // The scale, with a longer mark at 100 %.
    for i in 0..=10 {
        let mark = lerp(bottom..=top, i as f32 / 10.0);
        p.hline(x + 8.0..=x + 12.0, mark, Stroke::new(1.0, veil(0.1)));
    }
    p.hline(x + 8.0..=x + 18.0, lerp(bottom..=top, f.unity), Stroke::new(1.5, veil(0.45)));
    p.rect_filled(Rect::from_min_max(pos2(x - 2.0, top), pos2(x + 2.0, bottom)), 2, Color32::from_black_alpha(110));
    p.rect_filled(Rect::from_min_max(pos2(x - 2.0, y), pos2(x + 2.0, bottom)), 2, color.gamma_multiply(0.75 - 0.4 * off));

    let meter = Rect::from_min_max(pos2(x - 32.0, top), pos2(x - 25.0, bottom));
    p.rect_filled(meter, 3, Color32::from_black_alpha(110));
    let level = f.level * (1.0 - off);
    if level > 0.005 {
        let height = |v: f32| lerp(bottom..=top, v.min(1.0));
        let lit = Rect::from_min_max(pos2(meter.left(), height(level)), meter.max);
        p.rect_filled(lit, 3, color);
        // The last stretch is where the sound starts to break.
        if level > 0.92 {
            p.rect_filled(Rect::from_min_max(lit.min, pos2(meter.right(), height(0.92))), 3, RED);
        }
        p.hline(meter.x_range(), height(f.peak), Stroke::new(2.0, if f.peak > 0.97 { RED } else { INK.gamma_multiply(0.85) }));
    }

    let cap = Rect::from_center_size(pos2(x, y), vec2(34.0 + 2.0 * near, 19.0));
    p.circle_filled(cap.center(), 26.0 * held, color.gamma_multiply(0.16 * held));
    drop_shadow(p, cap, 6.0, 150);
    p.rect_filled(cap, 6, mix(HOVER, INK, 0.3 + 0.12 * near));
    p.rect_filled(cap.with_min_y(cap.top() + 1.2), 6, mix(RAISED, INK, 0.13 + 0.1 * near));
    p.hline(cap.left() + 6.0..=cap.right() - 6.0, y, Stroke::new(2.5, color));
    focus_ring(ui, &r, cap, 6.0);
    r.changed()
}

/// A place in the rail, with what is chosen there. Tells where its picture is.
pub fn place(ui: &Ui, rect: Rect, name: &str, now: &str, which: Icon, color: Color32, [here, on]: [bool; 2]) -> (Pos2, bool) {
    let r = touch(ui, rect, "page", name, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Tab, true, here, name));
    let [lit, near, press] = feel(ui, &r, here);
    let live = glide_on(ui.ctx(), r.id.with("live"), on);
    let p = ui.painter();
    p.rect_filled(rect, 14, veil(0.05 * near * (1.0 - lit)));
    let center = pos2(rect.left() + 28.0, rect.center().y);
    p.circle_filled(center, 17.0 - press, mix(mix(RAISED, color, 0.14 * live), color, lit * live));
    icon(p, center, 19.0, which, mix(mix(FAINT, color, live), GROUND, lit * live));
    let lift = if now.is_empty() { 0.0 } else { 9.0 };
    let words = pos2(rect.left() + 56.0, rect.center().y);
    p.text(words - vec2(0.0, lift), Align2::LEFT_CENTER, name, bold(14.5), mix(SOFT, INK, lit.max(near)));
    p.text(words + vec2(0.0, 9.5), Align2::LEFT_CENTER, short(ui, now, text(12.5), rect.right() - words.x - 8.0), text(12.5), mix(FAINT, color, 0.75 * live));
    focus_ring(ui, &r, rect, 14.0);
    (center, r.clicked())
}

/// Cuts a name that is too long, with three dots.
pub fn short(ui: &Ui, name: &str, font: FontId, width: f32) -> String {
    let wide = |s: &str| ui.painter().layout_no_wrap(s.into(), font.clone(), INK).size().x;
    let mut letters: Vec<char> = name.chars().collect();
    let mut cut = name.to_string();
    while wide(&cut) > width && letters.pop().is_some() {
        cut = format!("{}…", letters.iter().collect::<String>().trim_end());
    }
    cut
}
