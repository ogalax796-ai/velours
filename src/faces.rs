//! The faces of the characters, in the order of `fx::CHARACTERS`. Drawn, not pictures: the mouth
//! follows the voice, the eyes follow the mouse.
use crate::look::{AMBER, BLUE, CORAL, INK, RED, ROSE, TEAL, mix, rgb};
use eframe::egui::*;
use std::cell::RefCell;
use std::f32::consts::TAU;

/// What the face is doing.
#[derive(Clone, Copy, Default)]
pub struct Mood {
    /// From 0, closed, to 1.
    pub mouth: f32,
    pub blink: f32,
    /// Where it looks, from -1 to 1 each way.
    pub gaze: Vec2,
    pub time: f32,
}

/// The colour of its family: humans, funny ones, machines, scary ones.
pub fn tint(who: u8) -> Color32 {
    match who {
        0 => CORAL,
        1..=8 => ROSE,
        9..=13 => AMBER,
        14..=18 => mix(TEAL, BLUE, 0.45),
        _ => mix(RED, rgb(0x9B5CFF), 0.45),
    }
}

type P = (f32, f32);
const DARK: Color32 = rgb(0x3A1428);
const EYE: Color32 = rgb(0x2A1B33);

/// A curve that goes through all the points. `n` steps from one to the next.
fn smooth(points: &[P], closed: bool, n: usize) -> Vec<P> {
    let len = points.len() as isize;
    let at = |i: isize| points[if closed { i.rem_euclid(len) } else { i.clamp(0, len - 1) } as usize];
    let mut curve = vec![];
    for i in 0..if closed { len } else { len - 1 } {
        let [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
        for step in 0..n {
            let t = step as f32 / n as f32;
            let axis = |a: f32, b: f32, c: f32, d: f32| b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
            curve.push((axis(a.0, b.0, c.0, d.0), axis(a.1, b.1, c.1, d.1)));
        }
    }
    if !closed {
        curve.push(at(len - 1));
    }
    curve
}

/// Draws in a square from -100 to 100, y going down. Everything goes straight into triangles: a
/// face that does not move can be kept and shown again for nothing.
struct Pen<'a> {
    mesh: &'a RefCell<Mesh>,
    /// Half a pixel: the edges fade over a whole one.
    half: f32,
    at: Pos2,
    k: f32,
    mood: Mood,
}

impl Pen<'_> {
    fn to(&self, (x, y): P) -> Pos2 {
        self.at + vec2(x, y) * self.k
    }
    /// Steps between two points of a curve: a small face needs fewer.
    fn fine(&self) -> usize {
        ((self.k * 6.0) as usize).clamp(3, 6)
    }
    /// Any shape whose middle sees all of its edge.
    fn fill(&self, edge: &[Pos2], color: Color32) {
        let n = edge.len();
        let middle = (edge.iter().fold(Vec2::ZERO, |sum, at| sum + at.to_vec2()) / n as f32).to_pos2();
        let mut mesh = self.mesh.borrow_mut();
        let first = mesh.vertices.len() as u32;
        mesh.colored_vertex(middle, color);
        for i in 0..n {
            let way = (edge[(i + 1) % n] - edge[(i + n - 1) % n]).rot90().normalized();
            let out = way * self.half * way.dot(edge[i] - middle).signum();
            mesh.colored_vertex(edge[i] - out, color);
            mesh.colored_vertex(edge[i] + out, Color32::TRANSPARENT);
            let [a, b] = [i, (i + 1) % n].map(|i| first + 1 + 2 * i as u32);
            mesh.add_triangle(first, a, b);
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(a + 1, b, b + 1);
        }
    }
    /// Rows of four points, clear, full, full, clear, each tied to the one before.
    fn ribbon(&self, rows: impl Iterator<Item = [Pos2; 4]>, color: Color32) {
        let mut mesh = self.mesh.borrow_mut();
        for (i, row) in rows.enumerate() {
            let b = mesh.vertices.len() as u32;
            for (at, color) in row.into_iter().zip([Color32::TRANSPARENT, color, color, Color32::TRANSPARENT]) {
                mesh.colored_vertex(at, color);
            }
            for x in 0..if i > 0 { 3 } else { 0 } {
                mesh.add_triangle(b + x - 4, b + x - 3, b + x);
                mesh.add_triangle(b + x - 3, b + x, b + x + 1);
            }
        }
    }
    fn trace(&self, points: &[Pos2], closed: bool, width: f32, color: Color32) {
        let width = width.max(0.9) / 2.0;
        let (inner, outer) = ((width - self.half).max(0.0), width + self.half);
        let n = points.len();
        let row = |i: usize| {
            let (before, after) = if closed { ((i + n - 1) % n, (i + 1) % n) } else { (i.max(1) - 1, (i + 1).min(n - 1)) };
            let side = (points[after] - points[before]).rot90().normalized();
            [outer, inner, -inner, -outer].map(|out| points[i % n] + side * out)
        };
        self.ribbon((0..n + closed as usize).map(|i| row(i % n)), color);
    }

    fn oval(&self, (x, y): P, (w, h): P, color: Color32) {
        let n = (6.0 + 2.2 * (w.max(h) * self.k).sqrt()) as usize * 2;
        let edge: Vec<Pos2> = (0..n).map(|i| (i as f32 / n as f32 * TAU).sin_cos()).map(|(sin, cos)| self.to((x + w * cos, y + h * sin))).collect();
        self.fill(&edge, color);
    }
    fn blob(&self, points: &[P], color: Color32) {
        self.sharp(&smooth(points, true, self.fine()), color);
    }
    fn sharp(&self, points: &[P], color: Color32) {
        self.fill(&points.iter().map(|p| self.to(*p)).collect::<Vec<_>>(), color);
    }
    /// Right half of the outline, from the top to the bottom.
    fn even(&self, half: &[P], color: Color32) {
        let left = half.iter().rev().filter(|p| p.0 != 0.0).map(|p| (-p.0, p.1));
        self.blob(&half.iter().copied().chain(left).collect::<Vec<_>>(), color);
    }
    /// What lies between two curves that go the same way.
    fn band(&self, one: &[P], other: &[P], color: Color32) {
        let n = 6 * self.fine();
        let curve = |points: &[P]| -> Vec<Pos2> {
            let all = smooth(points, false, self.fine());
            let at = |i: usize| {
                let x = (i * (all.len() - 1)) as f32 / n as f32;
                let (a, b) = (all[x as usize], all[(x as usize + 1).min(all.len() - 1)]);
                self.to(a).lerp(self.to(b), x.fract())
            };
            (0..=n).map(at).collect()
        };
        let (one, other) = (curve(one), curve(other));
        let row = |i: usize| {
            let out = |curve: &[Pos2], facing: &[Pos2]| {
                let way = (curve[(i + 1).min(n)] - curve[i.max(1) - 1]).rot90().normalized();
                // At the tips the two curves meet: the neighbour tells which side is out.
                let near = i.clamp(1, n - 1);
                way * self.half * way.dot(curve[near] - facing[near]).signum()
            };
            let (a, b) = (out(&one, &other), out(&other, &one));
            [one[i] + a, one[i] - a, other[i] - b, other[i] + b]
        };
        self.ribbon((0..=n).map(row), color);
    }
    /// With round ends.
    fn line(&self, points: &[P], width: f32, color: Color32) {
        for end in [points[0], points[points.len() - 1]] {
            self.oval(end, (width / 2.0, width / 2.0), color);
        }
        let points: Vec<Pos2> = smooth(points, false, self.fine()).into_iter().map(|p| self.to(p)).collect();
        self.trace(&points, false, width * self.k, color);
    }
    fn ring(&self, (x, y): P, radius: f32, width: f32, color: Color32) {
        let n = (6.0 + 2.2 * (radius * self.k).sqrt()) as usize * 2;
        let edge: Vec<Pos2> = (0..n).map(|i| (i as f32 / n as f32 * TAU).sin_cos()).map(|(sin, cos)| self.to((x + radius * cos, y + radius * sin))).collect();
        self.trace(&edge, true, width * self.k, color);
    }
    fn slab(&self, (x0, y0): P, (x1, y1): P, radius: f32, color: Color32) {
        let (left, right, top, bottom) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
        let r = radius.min((right - left) / 2.0).min((bottom - top) / 2.0);
        let mut edge = vec![];
        for (i, (x, y)) in [(right - r, bottom - r), (left + r, bottom - r), (left + r, top + r), (right - r, top + r)].into_iter().enumerate() {
            edge.extend((0..=self.fine()).map(|step| ((i as f32 + step as f32 / self.fine() as f32) * TAU / 4.0).sin_cos()).map(|(sin, cos)| (x + r * cos, y + r * sin)));
        }
        self.sharp(&edge, color);
    }

    fn body(&self, color: Color32, neck: Color32) {
        self.slab((-17.0, 40.0), (17.0, 82.0), 8.0, mix(neck, DARK, 0.22));
        self.even(&[(0.0, 74.0), (30.0, 74.0), (66.0, 82.0), (88.0, 100.0), (92.0, 124.0), (0.0, 124.0)], color);
    }
    /// Width at the cheeks, at the jaw, then top and chin.
    fn head(&self, [w, jaw, top, chin]: [f32; 4], skin: Color32) {
        self.even(&[(0.0, top), (w * 0.62, top * 0.88), (w * 0.98, top * 0.36), (w, chin * 0.2), (jaw, chin * 0.77), (jaw * 0.45, chin * 0.97), (0.0, chin)], skin);
    }
    fn eye(&self, (x, y): P, r: f32, white: Color32, iris: Color32) {
        let open = 1.0 - self.mood.blink;
        if open < 0.15 {
            self.line(&[(x - r, y), (x, y + r * 0.3), (x + r, y)], 2.8, EYE);
            return;
        }
        self.oval((x, y), (r, r * 1.12 * open), white);
        let (x, y) = (x + self.mood.gaze.x * r * 0.38, y + self.mood.gaze.y * r * 0.34 * open);
        self.oval((x, y), (r * 0.6, (r * 0.6).min(r * open)), iris);
        self.oval((x, y), (r * 0.32, (r * 0.32).min(r * open)), EYE);
        self.oval((x - r * 0.2, y - r * 0.24 * open), (r * 0.17, r * 0.17 * open), INK);
    }
    fn eyes(&self, gap: f32, y: f32, r: f32, iris: Color32) {
        [-gap, gap].into_iter().for_each(|x| self.eye((x, y), r, INK, iris));
    }
    /// `anger` lowers the inner ends. They go up when the voice is loud.
    fn brows(&self, gap: f32, y: f32, half: f32, anger: f32, width: f32, color: Color32) {
        let y = y - self.mood.mouth * 4.0;
        for side in [-1.0, 1.0] {
            self.line(&[(side * (gap - half), y + anger), (side * gap, y - 2.0 - anger * 0.2), (side * (gap + half), y - anger * 0.6)], width, color);
        }
    }
    fn nose(&self, y: f32, color: Color32) {
        self.line(&[(-5.0, y), (0.0, y + 4.0), (5.0, y)], 3.0, color);
    }
    fn cheeks(&self, gap: f32, y: f32, r: f32, color: Color32) {
        [-gap, gap].into_iter().for_each(|x| self.oval((x, y), (r, r * 0.66), color.gamma_multiply(0.4)));
    }
    /// The hole of the open mouth. Tells how far it is open.
    fn hole(&self, y: f32, w: f32, smile: f32, lips: Color32) -> f32 {
        let open = self.mood.mouth;
        if open < 0.07 {
            self.line(&[(-w, y - smile), (-w * 0.5, y + smile * 0.3), (0.0, y + smile * 0.7), (w * 0.5, y + smile * 0.3), (w, y - smile)], 3.6, lips);
            return 0.0;
        }
        let w = w * (1.0 - 0.18 * open);
        self.even(&[(0.0, y - 1.0 - open * 5.0), (w * 0.72, y - 2.0 - open * 4.0), (w, y + open * 6.0 - smile * 0.5), (w * 0.64, y + open * 21.0), (0.0, y + 2.0 + open * 26.0)], DARK);
        open
    }
    fn mouth(&self, y: f32, w: f32, smile: f32, lips: Color32) {
        let open = self.hole(y, w, smile, lips);
        if open > 0.0 {
            self.oval((0.0, y + open * 19.0), (w * 0.46, open * 6.5), rgb(0xE8637C));
            let teeth = (open * 14.0).min(6.5);
            self.slab((-w * 0.56, y - open * 4.0), (w * 0.56, y - open * 4.0 + teeth), 3.0, INK);
        }
    }
    /// The same with fangs.
    fn fangs(&self, y: f32, w: f32, smile: f32, lips: Color32, teeth: &[(f32, f32, f32)]) {
        let open = self.hole(y, w, smile, lips);
        for (x, half, long) in teeth {
            let base = if open == 0.0 { y + smile * 0.4 * (1.0 - (x / w).abs() * 2.0) } else { y - 1.0 - open * 4.0 };
            let (base, tip) = if *long > 0.0 { (base, base + long * (0.7 + 0.5 * open)) } else { (y + 1.0 + open * 21.0, y + 1.0 + open * 21.0 + long) };
            self.sharp(&[(x - half, base), (x + half, base), (*x, tip)], INK);
        }
    }
}

/// The face, around `at`. `pixel` is the size of one on screen.
pub fn face(at: Pos2, size: f32, who: u8, mood: Mood, pixel: f32) -> Mesh {
    let mesh = RefCell::default();
    draw(Pen { mesh: &mesh, half: pixel / 2.0, at, k: size / 200.0, mood }, who);
    mesh.into_inner()
}

fn draw(mut f: Pen, who: u8) {
    let (mood, open, time) = (f.mood, f.mood.mouth, f.mood.time);
    let both = [-1.0f32, 1.0];
    match who {
        1 => {
            let (skin, hair) = (rgb(0xF8C6A8), rgb(0x9C4030));
            f.even(&[(0.0, -76.0), (46.0, -66.0), (66.0, -20.0), (62.0, 34.0), (66.0, 78.0), (30.0, 92.0), (0.0, 88.0)], hair);
            f.body(rgb(0xD9467E), skin);
            f.head([46.0, 25.0, -58.0, 60.0], skin);
            f.cheeks(29.0, 20.0, 9.0, ROSE);
            for x in both {
                f.line(&[(x * 27.0, -8.0), (x * 33.0, -13.0)], 2.6, EYE);
                f.oval((x * 47.0, 26.0), (4.5, 4.5), rgb(0xFFD36E));
            }
            f.eyes(19.0, -1.0, 9.0, rgb(0x5E8F4E));
            f.brows(20.0, -20.0, 8.0, -1.0, 2.6, mix(hair, DARK, 0.4));
            f.nose(15.0, rgb(0xDD9A7C));
            f.mouth(33.0, 13.0, 3.0, rgb(0xD8344F));
            f.band(&[(-52.0, 6.0), (-52.0, -44.0), (-12.0, -76.0), (34.0, -70.0), (54.0, -40.0), (52.0, 6.0)], &[(-52.0, 6.0), (-45.0, -26.0), (-20.0, -44.0), (14.0, -46.0), (41.0, -30.0), (52.0, 6.0)], hair);
        }
        2 => {
            let (skin, hair) = (rgb(0xDFA27C), rgb(0x33253A));
            f.body(rgb(0x3A5796), skin);
            both.into_iter().for_each(|x| f.oval((x * 50.0, 2.0), (7.0, 12.0), mix(skin, DARK, 0.12)));
            f.head([49.0, 39.0, -60.0, 64.0], skin);
            f.band(&[(-50.0, -4.0), (-49.0, 34.0), (-32.0, 66.0), (0.0, 78.0), (32.0, 66.0), (49.0, 34.0), (50.0, -4.0)], &[(-50.0, -4.0), (-41.0, 18.0), (-28.0, 27.0), (0.0, 25.0), (28.0, 27.0), (41.0, 18.0), (50.0, -4.0)], hair);
            f.eyes(19.0, -5.0, 7.5, rgb(0x6B4A35));
            f.brows(20.0, -21.0, 11.0, 2.0, 6.0, hair);
            f.nose(14.0, rgb(0xB87A58));
            f.mouth(42.0, 15.0, 0.5, rgb(0xC98067));
            f.band(&[(-53.0, -8.0), (-52.0, -50.0), (0.0, -80.0), (52.0, -50.0), (53.0, -8.0)], &[(-53.0, -8.0), (-44.0, -36.0), (0.0, -46.0), (44.0, -36.0), (53.0, -8.0)], hair);
        }
        3 => {
            let (skin, hair) = (rgb(0xFFD0AE), rgb(0xEFA33A));
            f.body(rgb(0x2FA89A), skin);
            both.into_iter().for_each(|x| f.oval((x * 52.0, 6.0), (9.0, 11.0), mix(skin, DARK, 0.1)));
            f.head([51.0, 36.0, -50.0, 58.0], skin);
            f.sharp(&[(-55.0, -8.0), (-61.0, -38.0), (-46.0, -42.0), (-48.0, -68.0), (-26.0, -60.0), (-13.0, -84.0), (4.0, -63.0), (25.0, -80.0), (29.0, -58.0), (52.0, -63.0), (47.0, -40.0), (61.0, -33.0), (55.0, -8.0), (42.0, -27.0), (22.0, -22.0), (0.0, -32.0), (-22.0, -22.0), (-42.0, -27.0)], hair);
            f.cheeks(32.0, 22.0, 9.0, rgb(0xFF7D68));
            for (x, y) in [(24.0, 17.0), (31.0, 14.0), (36.0, 20.0)] {
                both.into_iter().for_each(|side| f.oval((side * x, y), (1.6, 1.6), rgb(0xD08A62)));
            }
            f.eyes(21.0, 2.0, 11.5, rgb(0x3E7CC9));
            f.brows(21.0, -19.0, 7.0, -2.0, 3.0, mix(hair, DARK, 0.35));
            f.nose(18.0, rgb(0xE59E7B));
            f.mouth(34.0, 17.0, 6.0, rgb(0xB4553F));
        }
        4 => {
            let (skin, hair) = (rgb(0xFFD9C6), rgb(0xC98A4B));
            f.body(rgb(0xF6E3A1), skin);
            f.oval((0.0, 88.0), (32.0, 20.0), INK);
            both.into_iter().for_each(|x| f.oval((x * 57.0, 8.0), (9.0, 11.0), mix(skin, DARK, 0.08)));
            f.head([57.0, 46.0, -54.0, 58.0], skin);
            f.line(&[(2.0, -52.0), (-4.0, -66.0), (6.0, -76.0), (14.0, -66.0), (6.0, -60.0)], 5.0, hair);
            f.cheeks(37.0, 26.0, 12.0, rgb(0xFF6F6F));
            f.eyes(22.0, 6.0, 13.0, rgb(0x4B86C6));
            f.brows(22.0, -17.0, 5.0, -2.0, 3.0, hair);
            f.nose(22.0, rgb(0xEDA78C));
            f.mouth(36.0, 9.0, 3.0, rgb(0xE4707A));
        }
        5 => {
            let (skin, hair) = (rgb(0xF0BF9F), rgb(0xECE6F2));
            f.body(rgb(0x7B5C49), skin);
            for x in both {
                f.blob(&[(x * 40.0, -34.0), (x * 58.0, -30.0), (x * 66.0, -8.0), (x * 58.0, 14.0), (x * 44.0, 12.0)], hair);
            }
            f.head([47.0, 34.0, -64.0, 62.0], skin);
            for y in [-40.0, -32.0] {
                f.line(&[(-18.0, y), (0.0, y - 2.0), (18.0, y)], 2.0, rgb(0xD29A79));
            }
            f.eyes(19.0, -4.0, 7.0, rgb(0x5C7FA8));
            both.into_iter().for_each(|x| f.line(&[(x * 12.0, 7.0), (x * 20.0, 10.0), (x * 28.0, 6.0)], 1.8, rgb(0xD29A79)));
            f.brows(20.0, -18.0, 11.0, -1.0, 8.0, hair);
            f.oval((0.0, 16.0), (9.0, 8.0), rgb(0xE3A586));
            f.mouth(42.0, 13.0, 1.0, rgb(0xB06A56));
            for x in both {
                f.blob(&[(0.0, 24.0), (x * 18.0, 25.0), (x * 34.0, 33.0), (x * 46.0, 48.0), (x * 26.0, 43.0), (x * 6.0, 36.0 - open * 3.0)], hair);
            }
        }
        6 => {
            let (skin, hair) = (rgb(0xF5C8AC), rgb(0xCFC6E4));
            f.oval((0.0, -80.0), (22.0, 19.0), hair);
            f.oval((0.0, -80.0), (12.0, 9.0), mix(hair, DARK, 0.12));
            f.even(&[(0.0, -72.0), (46.0, -62.0), (62.0, -20.0), (58.0, 24.0), (0.0, 40.0)], hair);
            f.body(rgb(0x7E4FA8), skin);
            (0..9).for_each(|i| f.oval((-32.0 + 8.0 * i as f32, 80.0 + 9.0 * (1.0 - ((i as f32 - 4.0) / 4.0).powi(2))), (4.4, 4.4), INK));
            f.head([46.0, 29.0, -56.0, 60.0], skin);
            f.band(&[(-50.0, -2.0), (-48.0, -46.0), (0.0, -72.0), (48.0, -46.0), (50.0, -2.0)], &[(-50.0, -2.0), (-36.0, -30.0), (0.0, -40.0), (36.0, -30.0), (50.0, -2.0)], hair);
            f.cheeks(31.0, 24.0, 8.0, ROSE);
            f.eyes(21.0, 0.0, 7.5, rgb(0x6D87B5));
            both.into_iter().for_each(|x| f.ring((x * 21.0, 0.0), 16.0, 3.4, rgb(0xE0577C)));
            f.line(&[(-5.5, -2.0), (0.0, -4.0), (5.5, -2.0)], 3.4, rgb(0xE0577C));
            f.nose(17.0, rgb(0xDB9C80));
            both.into_iter().for_each(|x| f.line(&[(x * 22.0, 26.0), (x * 26.0, 34.0), (x * 23.0, 42.0)], 1.8, rgb(0xD79C80)));
            f.mouth(36.0, 11.0, 3.0, rgb(0xC93A55));
        }
        7 => {
            let (skin, hair) = (rgb(0xCE9069), rgb(0x1E1624));
            f.body(rgb(0x241D2E), skin);
            f.sharp(&[(-20.0, 72.0), (20.0, 72.0), (0.0, 118.0)], INK);
            both.into_iter().for_each(|x| f.sharp(&[(0.0, 80.0), (x * 17.0, 72.0), (x * 17.0, 90.0)], RED));
            f.oval((0.0, 81.0), (4.0, 4.5), mix(RED, DARK, 0.35));
            both.into_iter().for_each(|x| f.oval((x * 48.0, 2.0), (7.0, 11.0), mix(skin, DARK, 0.14)));
            f.head([48.0, 38.0, -60.0, 64.0], skin);
            f.band(&[(-50.0, -10.0), (-52.0, -52.0), (-10.0, -82.0), (44.0, -70.0), (51.0, -10.0)], &[(-50.0, -10.0), (-40.0, -38.0), (-6.0, -46.0), (34.0, -44.0), (51.0, -10.0)], hair);
            for x in both {
                f.blob(&[(x * 4.0, -14.0), (x * 22.0, -17.0), (x * 40.0, -13.0), (x * 37.0, 3.0), (x * 22.0, 9.0), (x * 8.0, 3.0)], rgb(0x17111D));
                f.line(&[(x * 14.0 - 3.0, 1.0), (x * 14.0 + 5.0, -9.0)], 2.6, rgb(0x6C6480));
            }
            f.line(&[(-44.0, -12.0), (0.0, -13.0), (44.0, -12.0)], 3.6, rgb(0x17111D));
            f.nose(18.0, rgb(0xA56C4B));
            f.mouth(38.0, 15.0, 2.0, rgb(0x9A5440));
        }
        8 => {
            let (skin, hair) = (rgb(0xEDB893), rgb(0xE8336B));
            f.body(rgb(0x2C2738), skin);
            for x in both {
                f.sharp(&[(x * 14.0, 74.0), (x * 44.0, 70.0), (x * 34.0, 98.0)], rgb(0x443C55));
                (0..3).for_each(|i| f.oval((x * (56.0 + 9.0 * i as f32), 92.0 + 3.0 * i as f32), (2.4, 2.4), rgb(0xCFC6E4)));
            }
            f.sharp(&[(-17.0, -40.0), (-34.0, -84.0), (-14.0, -78.0), (-7.0, -103.0), (5.0, -82.0), (23.0, -101.0), (21.0, -76.0), (37.0, -78.0), (17.0, -40.0)], hair);
            both.into_iter().for_each(|x| f.oval((x * 47.0, 4.0), (7.0, 11.0), mix(skin, DARK, 0.12)));
            f.head([46.0, 35.0, -58.0, 62.0], skin);
            f.sharp(&[(-14.0, -40.0), (-17.0, -60.0), (0.0, -66.0), (17.0, -60.0), (14.0, -40.0), (0.0, -33.0)], hair);
            f.band(&[(-44.0, 22.0), (-34.0, 50.0), (0.0, 62.0), (34.0, 50.0), (44.0, 22.0)], &[(-44.0, 22.0), (-28.0, 29.0), (0.0, 26.0), (28.0, 29.0), (44.0, 22.0)], mix(skin, DARK, 0.2));
            both.into_iter().for_each(|x| f.oval((x * 19.0, -2.0), (12.5, 11.5), rgb(0x4B2C45)));
            f.eyes(19.0, -2.0, 8.5, rgb(0x57A05B));
            f.brows(20.0, -19.0, 10.0, 4.0, 4.5, rgb(0x4B2C45));
            f.ring((-47.0, 17.0), 4.5, 2.4, rgb(0xFFD36E));
            f.nose(15.0, rgb(0xC98C69));
            f.mouth(38.0, 17.0, -2.0, rgb(0x8E3F46));
        }
        9 => {
            let (fur, light) = (rgb(0xFFBF3C), rgb(0xFFF0C9));
            f.body(fur, fur);
            for x in both {
                f.blob(&[(x * 14.0, -44.0), (x * 40.0, -92.0), (x * 52.0, -92.0), (x * 60.0, -20.0)], fur);
                f.blob(&[(x * 29.0, -48.0), (x * 43.0, -78.0), (x * 50.0, -34.0)], ROSE);
            }
            f.head([61.0, 47.0, -52.0, 56.0], fur);
            for x in both {
                f.oval((x * 15.0, 25.0), (21.0, 16.0), light);
                f.line(&[(x * 34.0, 22.0), (x * 62.0, 16.0)], 2.0, rgb(0xB9772A));
                f.line(&[(x * 34.0, 28.0), (x * 62.0, 32.0)], 2.0, rgb(0xB9772A));
                f.eye((x * 16.0, -12.0), 17.0, INK, rgb(0x31A06A));
            }
            f.mouth(34.0, 15.0, 4.0, rgb(0x8A4A1E));
            f.blob(&[(-9.0, 9.0), (9.0, 9.0), (0.0, 19.0)], rgb(0x5B2C3E));
        }
        10 => {
            let (skin, felt) = (rgb(0xF8C6A0), rgb(0x3FAE5C));
            f.body(rgb(0xC63D4A), skin);
            for x in both {
                f.blob(&[(x * 40.0, -10.0), (x * 66.0, -22.0), (x * 92.0, -32.0), (x * 74.0, 2.0), (x * 44.0, 20.0)], mix(skin, DARK, 0.1));
            }
            f.head([48.0, 27.0, -52.0, 62.0], skin);
            f.blob(&[(-56.0, -24.0), (-44.0, -56.0), (-14.0, -88.0), (30.0, -102.0), (66.0, -84.0), (48.0, -78.0), (44.0, -58.0), (56.0, -24.0), (0.0, -34.0)], felt);
            f.band(&[(-58.0, -18.0), (0.0, -30.0), (58.0, -18.0)], &[(-56.0, -32.0), (0.0, -44.0), (56.0, -32.0)], rgb(0xFFD36E));
            f.oval((68.0, -78.0), (9.0, 9.0), rgb(0xFFD36E));
            f.oval((68.0, -75.0), (2.4, 3.0), DARK);
            f.cheeks(31.0, 22.0, 9.0, rgb(0xFF6F6F));
            f.eyes(20.0, 1.0, 9.5, rgb(0x3E9B4E));
            f.brows(21.0, -15.0, 8.0, 3.0, 3.6, rgb(0xB9692F));
            f.oval((0.0, 18.0), (7.5, 6.5), rgb(0xF08C78));
            f.mouth(35.0, 19.0, 7.0, rgb(0xA84A3E));
        }
        11 => {
            let skin = rgb(0xFF5F8A);
            f.at.y += (time * 1.7).sin() * 3.0 * f.k;
            f.line(&[(0.0, 66.0), (7.0, 82.0), (-6.0, 98.0), (4.0, 116.0)], 2.4, rgb(0xCFC6E4));
            f.sharp(&[(0.0, 56.0), (10.0, 72.0), (-10.0, 72.0)], mix(skin, DARK, 0.25));
            f.even(&[(0.0, -86.0), (48.0, -68.0), (66.0, -16.0), (44.0, 38.0), (0.0, 62.0)], skin);
            f.blob(&[(-46.0, -34.0), (-34.0, -60.0), (-20.0, -68.0), (-26.0, -52.0), (-38.0, -30.0)], rgb(0xFFB3C8));
            f.cheeks(37.0, 12.0, 10.0, INK);
            f.eyes(20.0, -14.0, 12.0, rgb(0x7A2FA0));
            f.brows(20.0, -36.0, 7.0, -3.0, 3.2, mix(skin, DARK, 0.55));
            f.mouth(20.0, 14.0, 5.0, mix(skin, DARK, 0.6));
        }
        12 => {
            let (skin, moss) = (rgb(0xA8BD80), rgb(0x5E7748));
            f.even(&[(0.0, 60.0), (60.0, 58.0), (110.0, 90.0), (110.0, 124.0), (0.0, 124.0)], rgb(0x7C5A44));
            both.into_iter().for_each(|x| f.oval((x * 68.0, 2.0), (9.0, 14.0), mix(skin, DARK, 0.15)));
            f.head([67.0, 62.0, -72.0, 80.0], skin);
            f.sharp(&[(-34.0, -58.0), (-30.0, -82.0), (-16.0, -72.0), (-4.0, -94.0), (8.0, -74.0), (24.0, -86.0), (34.0, -58.0), (0.0, -66.0)], moss);
            both.into_iter().for_each(|x| f.oval((x * 23.0, -12.0), (12.0, 10.0), mix(skin, DARK, 0.25)));
            f.eyes(23.0, -11.0, 7.5, rgb(0x8A5A2B));
            f.brows(23.0, -28.0, 17.0, 5.0, 10.0, moss);
            f.oval((0.0, 13.0), (17.0, 12.0), mix(skin, DARK, 0.14));
            f.fangs(45.0, 33.0, 1.0, mix(skin, DARK, 0.55), &[(-19.0, 6.0, -13.0), (19.0, 6.0, -13.0)]);
            // Clouds at his shoulders.
            for (x, y, r) in [(-80.0, 78.0, 17.0), (-60.0, 84.0, 21.0), (-36.0, 90.0, 14.0), (84.0, 88.0, 20.0), (64.0, 95.0, 15.0)] {
                f.oval((x + (time * 0.4).sin() * 4.0, y), (r * 1.25, r * 0.8), rgb(0xE8E3F3));
            }
        }
        13 => {
            for (who, x, y, size, late) in [(2, -48.0, -14.0, 0.62, 2.1), (1, 48.0, -14.0, 0.62, 0.7), (6, 0.0, -34.0, 0.56, 3.3), (0, -24.0, 32.0, 0.68, 1.4), (3, 34.0, 38.0, 0.64, 0.0)] {
                let mouth = open * (0.55 + 0.45 * (time * 9.0 + late * 2.0).sin());
                draw(Pen { at: f.to((x, y)), k: size * f.k, mood: Mood { mouth, ..mood }, ..f }, who);
            }
        }
        14 => {
            let (metal, light) = (rgb(0xB4C2D8), rgb(0x5CE9F5));
            f.body(rgb(0x7485A3), rgb(0x56637D));
            f.line(&[(0.0, -54.0), (0.0, -80.0)], 5.0, rgb(0x7485A3));
            f.oval((0.0, -86.0), (9.0, 9.0), mix(rgb(0xB0353F), RED, 0.3 + 0.7 * open));
            both.into_iter().for_each(|x| f.slab((x * 50.0, -18.0), (x * 63.0, 18.0), 5.0, rgb(0x7485A3)));
            f.slab((-53.0, -56.0), (53.0, 56.0), 18.0, metal);
            f.slab((-53.0, -56.0), (53.0, -44.0), 12.0, mix(metal, INK, 0.4));
            f.slab((-41.0, -32.0), (41.0, 6.0), 14.0, rgb(0x232B3D));
            for x in both {
                let look = (x * 19.0 + mood.gaze.x * 4.0, -13.0 + mood.gaze.y * 3.0);
                f.oval(look, (10.5, 10.5 * (1.0 - mood.blink)), mix(rgb(0x232B3D), light, 0.45));
                f.oval(look, (6.5 + open * 2.0, (6.5 + open * 2.0) * (1.0 - mood.blink)), light);
                f.oval((x * 44.0, 48.0), (2.6, 2.6), rgb(0x7485A3));
            }
            f.slab((-32.0, 19.0), (32.0, 42.0), 6.0, rgb(0x232B3D));
            for i in 0..7 {
                let beat = 1.6 + open * (4.0 + 4.0 * (time * 17.0 + i as f32 * 2.3).sin());
                f.slab((-26.0 + i as f32 * 7.8, 30.5 - beat), (-21.0 + i as f32 * 7.8, 30.5 + beat), 1.5, light);
            }
            f.oval((0.0, 98.0), (7.0, 7.0), light);
        }
        15 => {
            let (skin, metal) = (rgb(0xE9B695), rgb(0x9AA7BE));
            f.body(rgb(0x29303F), skin);
            for (x, bend) in [(20.0, 5.0), (30.0, -3.0)] {
                f.line(&[(x, 44.0), (x + bend, 60.0), (x + 4.0, 84.0)], 5.0, rgb(0x56637D));
            }
            f.head([48.0, 34.0, -60.0, 62.0], skin);
            f.band(&[(-50.0, -6.0), (-50.0, -50.0), (-6.0, -78.0), (22.0, -74.0)], &[(-50.0, -6.0), (-38.0, -36.0), (-8.0, -46.0), (10.0, -46.0)], rgb(0x33253A));
            f.blob(&[(6.0, -61.0), (32.0, -55.0), (48.0, -22.0), (48.0, 14.0), (34.0, 46.0), (10.0, 60.0), (14.0, 30.0), (4.0, 6.0), (10.0, -24.0)], metal);
            f.line(&[(22.0, -50.0), (38.0, -36.0)], 2.4, rgb(0x66748F));
            f.line(&[(18.0, 46.0), (34.0, 30.0), (44.0, 28.0)], 2.4, rgb(0x66748F));
            both.into_iter().for_each(|y| f.oval((40.0, y * 20.0 + 4.0), (2.4, 2.4), rgb(0x66748F)));
            f.eye((-20.0, -3.0), 8.5, INK, rgb(0x5C7FA8));
            f.line(&[(-31.0, -18.0), (-20.0, -22.0), (-9.0, -18.0)], 4.0, rgb(0x33253A));
            f.oval((22.0, -3.0), (13.5, 13.5), rgb(0x232B3D));
            f.oval((22.0 + mood.gaze.x * 4.0, -3.0 + mood.gaze.y * 3.0), (6.0 + open * 3.0, 6.0 + open * 3.0), RED);
            f.oval((20.0 + mood.gaze.x * 4.0, -5.0 + mood.gaze.y * 3.0), (2.0, 2.0), INK);
            f.nose(15.0, rgb(0xB88467));
            f.mouth(36.0, 14.0, 0.0, rgb(0x8E5442));
        }
        16 => {
            let (shell, neon) = (rgb(0x7E6BF0), rgb(0xFF6AC1));
            f.slab((-84.0, 78.0), (84.0, 124.0), 8.0, rgb(0x2A2150));
            for i in 0..9 {
                let x = -78.0 + 17.6 * i as f32;
                let down = if open > 0.1 && (time * 6.0) as usize % 9 == i * 4 % 9 { 4.0 } else { 0.0 };
                f.slab((x, 84.0 + down), (x + 15.6, 124.0), 2.0, INK);
                if ![2, 6].contains(&(i % 7)) {
                    f.slab((x + 11.0, 84.0), (x + 21.0, 104.0), 2.0, rgb(0x2A2150));
                }
            }
            f.slab((-20.0, 46.0), (20.0, 80.0), 6.0, rgb(0x4A3BA8));
            f.head([53.0, 42.0, -66.0, 64.0], shell);
            f.band(&[(-40.0, -44.0), (0.0, -62.0), (40.0, -44.0)], &[(-34.0, -46.0), (0.0, -56.0), (34.0, -46.0)], mix(shell, INK, 0.45));
            f.even(&[(0.0, -38.0), (40.0, -34.0), (53.0, -10.0), (42.0, 16.0), (0.0, 22.0)], rgb(0x1A1330));
            let wave: Vec<P> = (0..=16).map(|i| i as f32 / 16.0).map(|t| (-40.0 + 80.0 * t, -8.0 + (t * TAU * 2.4 + time * 9.0).sin() * (2.0 + 15.0 * open) * (t * TAU / 2.0).sin())).collect();
            f.line(&wave, 3.8, neon);
            for i in 0..5 {
                f.line(&[(-14.0 + 7.0 * i as f32, 34.0), (-14.0 + 7.0 * i as f32, 48.0)], 3.0, rgb(0x4A3BA8));
            }
            both.into_iter().for_each(|x| f.oval((x * 54.0, -2.0), (8.0, 15.0), rgb(0x4A3BA8)));
        }
        17 => {
            let skin = rgb(0x8FE36F);
            f.slab((-8.0, 40.0), (8.0, 84.0), 5.0, mix(skin, DARK, 0.25));
            f.even(&[(0.0, 78.0), (26.0, 80.0), (52.0, 96.0), (56.0, 124.0), (0.0, 124.0)], rgb(0xAEB9CF));
            for x in both {
                f.line(&[(x * 18.0, -62.0), (x * 26.0, -82.0), (x * 36.0, -92.0)], 3.4, mix(skin, DARK, 0.2));
                f.oval((x * 37.0, -93.0 + (time * 2.0 + x).sin() * 1.5), (6.0, 6.0), rgb(0xFFE36E));
            }
            f.even(&[(0.0, -74.0), (42.0, -66.0), (64.0, -28.0), (50.0, 14.0), (22.0, 48.0), (0.0, 58.0)], skin);
            for x in both {
                let shut = 1.0 - mood.blink * 0.9;
                let lid = |y: f32| -6.0 + (y + 6.0) * shut;
                f.blob(&[(x * 8.0, lid(8.0)), (x * 15.0, lid(-14.0)), (x * 36.0, lid(-26.0)), (x * 46.0, lid(-18.0)), (x * 38.0, lid(4.0)), (x * 20.0, lid(14.0))], rgb(0x14101C));
                f.oval((x * 27.0 - 5.0 + mood.gaze.x * 5.0, lid(-13.0) + mood.gaze.y * 3.0), (4.5, 4.5 * shut), INK);
                f.oval((x * 3.6, 20.0), (1.6, 2.2), mix(skin, DARK, 0.5));
            }
            f.mouth(33.0, 9.0, 1.5, mix(skin, DARK, 0.6));
        }
        18 => {
            let (cloth, glow) = (rgb(0x465274), rgb(0x9FE8FF));
            f.even(&[(0.0, 58.0), (56.0, 62.0), (92.0, 92.0), (96.0, 124.0), (0.0, 124.0)], mix(cloth, DARK, 0.25));
            f.even(&[(0.0, -84.0), (46.0, -68.0), (64.0, -14.0), (58.0, 40.0), (36.0, 76.0), (0.0, 84.0)], cloth);
            f.even(&[(0.0, -60.0), (34.0, -48.0), (46.0, -6.0), (36.0, 40.0), (0.0, 62.0)], rgb(0x15101D));
            for x in both {
                let at = (x * 17.0 + mood.gaze.x * 4.0, -6.0 + mood.gaze.y * 3.0);
                f.oval(at, (8.0, 4.4 * (1.0 - mood.blink)), glow);
                f.line(&[(x * 20.0, 74.0), (x * 22.0, 92.0), (x * 19.0, 106.0)], 3.0, rgb(0xCFC6E4));
            }
            let wave: Vec<P> = (0..=12).map(|i| i as f32 / 12.0).map(|t| (-20.0 + 40.0 * t, 27.0 + (t * TAU * 2.5 + time * 14.0).sin() * 11.0 * open * (t * TAU / 2.0).sin())).collect();
            f.line(&wave, 2.8, glow.gamma_multiply(0.85));
        }
        19 => {
            let (skin, horn) = (rgb(0xDB3A42), rgb(0x46202F));
            f.body(rgb(0x241822), skin);
            for x in both {
                f.blob(&[(x * 18.0, -48.0), (x * 26.0, -76.0), (x * 52.0, -100.0), (x * 66.0, -102.0), (x * 52.0, -78.0), (x * 44.0, -40.0)], horn);
                f.blob(&[(x * 42.0, -8.0), (x * 62.0, -20.0), (x * 76.0, -34.0), (x * 66.0, -2.0), (x * 46.0, 16.0)], mix(skin, DARK, 0.2));
            }
            f.head([50.0, 30.0, -58.0, 64.0], skin);
            for x in both {
                f.oval((x * 20.0, -4.0), (10.0, 9.0 * (1.0 - mood.blink)), rgb(0xFFDB4D));
                f.oval((x * 20.0 + mood.gaze.x * 4.0, -4.0 + mood.gaze.y * 2.0), (2.4, 8.0 * (1.0 - mood.blink)), DARK);
            }
            f.brows(21.0, -17.0, 13.0, 7.0, 6.0, horn);
            f.nose(15.0, rgb(0x9C2230));
            f.fangs(34.0, 23.0, 5.0, rgb(0x5B1420), &[(-13.0, 3.8, 10.0), (13.0, 3.8, 10.0)]);
            f.sharp(&[(-9.0, 58.0), (9.0, 58.0), (0.0, 84.0)], horn);
        }
        20 => {
            let fur = rgb(0x8558DC);
            let hair = |rx: f32, ry: f32, y: f32| -> Vec<P> {
                (0..44).map(|i| (i as f32 / 44.0 * TAU, if i % 2 == 0 { 1.0 } else { 0.89 })).map(|(a, r)| (a.cos() * rx * r, y + a.sin() * ry * r)).collect()
            };
            f.sharp(&hair(88.0, 60.0, 112.0), mix(fur, DARK, 0.25));
            for x in both {
                f.blob(&[(x * 28.0, -56.0), (x * 42.0, -84.0), (x * 58.0, -92.0), (x * 56.0, -52.0)], rgb(0xFFD9A0));
            }
            f.sharp(&hair(74.0, 76.0, 0.0), fur);
            f.eye((0.0, -32.0), 17.0, INK, rgb(0x3FBF7F));
            f.eye((-31.0, -14.0), 11.0, INK, rgb(0x3FBF7F));
            f.eye((31.0, -14.0), 11.0, INK, rgb(0x3FBF7F));
            f.fangs(22.0, 40.0, 5.0, DARK, &[(-27.0, 5.0, 10.0), (-14.0, 5.0, 12.0), (0.0, 5.0, 12.0), (14.0, 5.0, 12.0), (27.0, 5.0, 10.0), (-17.0, 5.0, -10.0), (17.0, 5.0, -10.0)]);
        }
        21 => {
            let (skin, hair) = (rgb(0xA3BD8C), rgb(0x4A4A36));
            f.body(rgb(0x5D5570), skin);
            f.head([47.0, 33.0, -60.0, 62.0], skin);
            f.sharp(&[(-49.0, -14.0), (-55.0, -46.0), (-40.0, -52.0), (-36.0, -76.0), (-18.0, -64.0), (-2.0, -84.0), (8.0, -66.0), (28.0, -72.0), (24.0, -50.0), (4.0, -48.0), (-8.0, -34.0), (-22.0, -46.0), (-38.0, -30.0)], hair);
            f.oval((-20.0, -3.0), (15.0, 14.0), rgb(0x718A60));
            f.oval((21.0, -1.0), (12.0, 11.0), rgb(0x718A60));
            f.eye((-20.0, -3.0), 11.5, rgb(0xF3EFC4), rgb(0xB8A24A));
            f.eye((21.0, -1.0), 7.5, rgb(0xF3EFC4), rgb(0xB8A24A));
            f.line(&[(16.0, -44.0), (30.0, -36.0), (40.0, -22.0)], 2.6, DARK);
            for (x, y) in [(20.0, -42.0), (29.0, -37.0), (36.0, -28.0)] {
                f.line(&[(x - 4.0, y + 5.0), (x + 4.0, y - 5.0)], 2.0, DARK);
            }
            f.nose(16.0, rgb(0x6E8560));
            f.fangs(37.0, 19.0, -2.5, rgb(0x4E3A3A), &[(-9.0, 3.6, 7.0), (4.0, 3.6, 6.0)]);
            f.line(&[(30.0, 34.0), (36.0, 44.0)], 2.4, rgb(0x8A3B45));
        }
        22 => {
            let sheet = rgb(0xEDE8FB);
            f.at.y += (time * 1.3).sin() * 4.0 * f.k;
            let mut edge: Vec<P> = (0..=16).map(|i| (0.5 + i as f32 / 32.0) * TAU).map(|a| (a.cos() * 58.0, -18.0 + a.sin() * 62.0)).collect();
            edge.extend((0..=24).map(|i| i as f32 / 24.0).map(|t| (66.0 - 132.0 * t, 82.0 + 9.0 * (t * TAU * 3.0 + time * 2.6).sin())));
            f.sharp(&edge, sheet);
            for x in both {
                f.blob(&[(x * 54.0, 10.0), (x * 82.0, 4.0 - open * 12.0), (x * 84.0, 18.0 - open * 12.0), (x * 58.0, 38.0)], sheet);
                f.oval((x * 19.0 + mood.gaze.x * 4.0, -20.0 + mood.gaze.y * 3.0), (9.0, 13.0 * (1.0 - mood.blink).max(0.12)), EYE);
                f.oval((x * 19.0 - 3.0 + mood.gaze.x * 4.0, -25.0), (2.8, 3.2 * (1.0 - mood.blink)), INK);
            }
            f.cheeks(34.0, 2.0, 8.0, rgb(0xB79BFF));
            f.oval((0.0, 14.0 + open * 6.0), (8.0 + open * 5.0, 5.0 + open * 14.0), EYE);
        }
        23 => {
            let (skin, hat) = (rgb(0xA2CC72), rgb(0x34244C));
            f.even(&[(0.0, -50.0), (48.0, -40.0), (62.0, 10.0), (70.0, 84.0), (0.0, 84.0)], rgb(0xB35BD6));
            f.body(rgb(0x2A1D3F), skin);
            f.even(&[(0.0, -52.0), (38.0, -46.0), (46.0, -6.0), (34.0, 30.0), (12.0, 58.0), (0.0, 72.0)], skin);
            f.cheeks(30.0, 20.0, 7.0, rgb(0x6E9A3E));
            for x in both {
                f.eye((x * 18.0, -4.0), 8.5, rgb(0xFFF2A8), rgb(0xC9762B));
            }
            f.brows(19.0, -19.0, 10.0, 5.0, 4.0, hat);
            f.fangs(42.0, 17.0, 4.0, rgb(0x55303F), &[(6.0, 3.4, 8.0)]);
            f.blob(&[(-5.0, -2.0), (5.0, 0.0), (11.0, 15.0), (20.0, 27.0), (8.0, 29.0), (-7.0, 22.0)], mix(skin, DARK, 0.12));
            f.oval((9.0, 11.0), (3.2, 3.2), rgb(0x6E8B45));
            f.blob(&[(-44.0, -46.0), (-24.0, -80.0), (2.0, -104.0), (34.0, -112.0), (22.0, -92.0), (30.0, -72.0), (44.0, -46.0)], hat);
            f.band(&[(-46.0, -48.0), (0.0, -58.0), (46.0, -48.0)], &[(-39.0, -60.0), (0.0, -70.0), (38.0, -60.0)], ROSE);
            f.oval((0.0, -44.0), (80.0, 11.0), hat);
        }
        24 => {
            let (steel, shine, glow) = (rgb(0x2C2F40), rgb(0x565D78), mix(rgb(0xB3202E), rgb(0xFF5A4A), 0.4 + 0.6 * open));
            f.even(&[(0.0, 54.0), (50.0, 60.0), (100.0, 84.0), (108.0, 124.0), (0.0, 124.0)], rgb(0x8E1F2E));
            f.even(&[(0.0, 72.0), (40.0, 72.0), (78.0, 92.0), (84.0, 124.0), (0.0, 124.0)], rgb(0x1B1A26));
            for x in both {
                f.sharp(&[(x * 20.0, -56.0), (x * 34.0, -98.0), (x * 46.0, -44.0)], shine);
            }
            f.sharp(&[(-12.0, -64.0), (0.0, -112.0), (12.0, -64.0)], shine);
            f.even(&[(0.0, -80.0), (42.0, -68.0), (57.0, -18.0), (54.0, 30.0), (32.0, 62.0), (0.0, 78.0)], steel);
            for x in both {
                f.band(&[(x * 14.0, -68.0), (x * 40.0, -50.0), (x * 50.0, -14.0)], &[(x * 14.0, -62.0), (x * 35.0, -46.0), (x * 44.0, -12.0)], shine);
                f.sharp(&[(x * 6.0, -5.0), (x * 44.0, -20.0), (x * 41.0, -5.0), (x * 10.0, 4.0)], rgb(0x120E19));
                f.sharp(&[(x * 12.0, -4.0), (x * 40.0, -15.0), (x * 38.0, -7.0), (x * 14.0, 0.0)], glow);
            }
            f.sharp(&[(-5.0, -76.0), (5.0, -76.0), (7.0, 8.0), (0.0, 26.0), (-7.0, 8.0)], shine);
            for i in 0..5 {
                let x = -16.0 + 8.0 * i as f32;
                f.line(&[(x, 34.0 + x.abs() * 0.1), (x * 0.86, 56.0 - x.abs() * 0.4)], 3.6, mix(rgb(0x120E19), glow, 0.15 + open));
            }
        }
        _ => {
            let (skin, hair) = (rgb(0xF6C09D), rgb(0x4A3360));
            f.body(rgb(0xF26A57), skin);
            f.head([47.0, 33.0, -58.0, 60.0], skin);
            f.band(&[(-51.0, -8.0), (-52.0, -48.0), (-4.0, -81.0), (45.0, -62.0), (52.0, -8.0)], &[(-51.0, -8.0), (-42.0, -32.0), (-20.0, -36.0), (26.0, -46.0), (52.0, -8.0)], hair);
            f.cheeks(30.0, 20.0, 8.0, CORAL);
            f.eyes(19.0, -1.0, 9.0, rgb(0x7A4B2E));
            f.brows(20.0, -19.0, 9.0, 0.0, 3.6, hair);
            f.nose(15.0, rgb(0xD8946F));
            f.mouth(35.0, 14.0, 4.0, rgb(0xB65646));
            // The headset.
            f.line(&[(-52.0, -6.0), (-50.0, -52.0), (0.0, -84.0), (50.0, -52.0), (52.0, -6.0)], 8.0, rgb(0x2B2338));
            f.line(&[(-52.0, 18.0), (-44.0, 42.0), (-22.0, 47.0)], 4.0, rgb(0x2B2338));
            f.oval((-20.0, 47.0), (7.0, 5.0), rgb(0x2B2338));
            for x in both {
                f.slab((x * 44.0, -14.0), (x * 62.0, 24.0), 8.0, rgb(0x2B2338));
                f.slab((x * 57.0, -8.0), (x * 63.0, 18.0), 3.0, mix(CORAL, INK, 0.3 * open));
            }
        }
    }
}
