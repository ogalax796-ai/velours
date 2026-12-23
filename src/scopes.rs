//! Live drawings: what the sound looks like, and what each effect does to it.
use crate::dsp::db;
use crate::engine::Tap;
use crate::fx::{self, UNITS};
use crate::headset::Ear;
use crate::look::{FAINT, HOVER, INK, RAISED, SOFT, arc, mix, under, veil};
use eframe::egui::*;
use realfft::{RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

// The frequencies of the drawings, from left to right.
const LOW: f32 = 30.0;
const HIGH: f32 = 20_000.0;
pub fn place_of(freq: f32) -> f32 {
    (freq / LOW).ln() / (HIGH / LOW).ln()
}
pub fn freq_at(place: f32) -> f32 {
    LOW * (HIGH / LOW).powf(place)
}

/// Same number for the same `i`, between 0 and 1.
fn chance(i: usize) -> f32 {
    let x = (i as u32 ^ 0x9E37_79B9).wrapping_mul(0x85EB_CA6B);
    ((x ^ x >> 13).wrapping_mul(0xC2B2_AE35) >> 8) as f32 / 16_777_216.0
}

/// A grain of noise that has just been taken out of the voice.
struct Speck {
    at: Vec2,
    way: Vec2,
    life: f32,
}

/// The spectrum of a sound, before and after the effects.
pub struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    pub bands: [[f32; Self::N]; 2],
    /// How much quieter the sound comes out than it went in, in dB.
    pub removed: f32,
    specks: Vec<Speck>,
    dice: usize,
}

impl Spectrum {
    pub const N: usize = 110;

    pub fn new() -> Self {
        Spectrum { fft: RealFftPlanner::new().plan_fft_forward(Tap::SIZE), bands: [[0.0; Self::N]; 2], removed: 0.0, specks: vec![], dice: 0 }
    }

    pub fn listen(&mut self, sound: &[Vec<f32>; 2], passed: f32) {
        let mut power = [0f32; 2];
        for ((sound, bands), power) in sound.iter().zip(&mut self.bands).zip(&mut power) {
            if sound.len() != Tap::SIZE {
                continue;
            }
            let mut wave: Vec<f32> = sound.iter().enumerate().map(|(i, x)| x * (0.5 - 0.5 * (TAU * i as f32 / Tap::SIZE as f32).cos())).collect();
            *power = db((sound.iter().map(|x| x * x).sum::<f32>() / Tap::SIZE as f32).sqrt());
            let mut bins = self.fft.make_output_vec();
            let _ = self.fft.process(&mut wave, &mut bins);
            let loud = |bin: f32| {
                let (i, t) = (bin as usize, bin.fract());
                let size = |i: usize| bins.get(i).map_or(0.0, |c| c.norm() * 4.0 / Tap::SIZE as f32);
                lerp(size(i)..=size(i + 1), t)
            };
            for (i, band) in bands.iter_mut().enumerate() {
                let edge = |i: f32| freq_at(i / (Self::N - 1) as f32) * Tap::SIZE as f32 / 48_000.0;
                let (from, to) = (edge(i as f32 - 0.5), edge(i as f32 + 0.5));
                let steps = (to - from).ceil().max(1.0) as usize;
                let peak = (0..=steps).map(|s| loud(lerp(from..=to, s as f32 / steps as f32))).fold(0.0, f32::max);
                // The highs are weaker in every sound, but the ear is not fooled.
                let tilt = 3.0 * (freq_at(i as f32 / (Self::N - 1) as f32) / 1000.0).log2();
                let now = ((db(peak) + tilt + 86.0) / 68.0).clamp(0.0, 1.0);
                *band += (now - *band) * (1.0 - (-passed * if now > *band { 38.0 } else { 9.0 }).exp());
            }
        }
        let removed = if power[0] > -72.0 { (power[0] - power[1].max(-100.0)).clamp(0.0, 60.0) } else { 0.0 };
        self.removed += (removed - self.removed) * (1.0 - (-passed * 6.0).exp());

        self.specks.retain_mut(|s| {
            s.life -= passed * 0.9;
            s.at += s.way * passed;
            s.life > 0.0
        });
        for _ in 0..3 {
            self.dice += 1;
            let i = (chance(self.dice * 3) * Self::N as f32) as usize;
            let (before, after) = (self.bands[0][i], self.bands[1][i]);
            if before - after > 0.1 && self.specks.len() < 70 {
                let at = vec2(i as f32 / Self::N as f32, lerp(after..=before, chance(self.dice * 3 + 1)));
                self.specks.push(Speck { at, way: vec2((chance(self.dice * 3 + 2) - 0.5) * 0.03, 0.12), life: 1.0 });
            }
        }
    }

    fn curve(&self, side: usize, rect: Rect) -> Vec<Pos2> {
        let b = &self.bands[side];
        let soft = |i: usize| (b[i.saturating_sub(1)] + 2.0 * b[i] + b[(i + 1).min(Self::N - 1)]) / 4.0;
        (0..Self::N).map(|i| pos2(lerp(rect.x_range(), i as f32 / (Self::N - 1) as f32), rect.bottom() - 1.0 - soft(i) * rect.height() * 0.92)).collect()
    }

    /// In grey what came in, in colour what goes out.
    pub fn paint(&self, p: &Painter, rect: Rect, color: Color32, strength: f32) {
        let before = self.curve(0, rect);
        under(p, &before, rect.bottom(), FAINT.gamma_multiply(0.26), FAINT.gamma_multiply(0.02));
        p.add(Shape::line(before, Stroke::new(1.0, FAINT.gamma_multiply(0.4))));
        for s in &self.specks {
            let at = pos2(rect.left() + s.at.x * rect.width(), rect.bottom() - s.at.y * rect.height() * 0.92);
            p.circle_filled(at, 1.5, SOFT.gamma_multiply((s.life * 2.0).min(1.0) * 0.7));
        }
        let after = self.curve(1, rect);
        under(p, &after, rect.bottom(), color.gamma_multiply(0.62 * strength), color.gamma_multiply(0.04 * strength));
        p.add(Shape::line(after, Stroke::new(1.6, color.gamma_multiply(0.9 * strength))));
    }

    /// The voice around a face: a ring that its sounds push outwards.
    pub fn ring(&self, p: &Painter, center: Pos2, radius: f32, reach: f32, color: Color32) {
        const N: usize = 160;
        const WIDE: i32 = 7;
        let at = |i: usize| {
            // Low notes at the bottom, high ones at the top, the same on both sides.
            let way = (i as f32 / N as f32 * 2.0 - 1.0).abs();
            let middle = 12.0 + way * 78.0;
            // Neighbours melt into each other: velvet, not teeth.
            let [mut sum, mut all] = [0.0; 2];
            for band in middle as i32 - WIDE..=middle as i32 + WIDE + 1 {
                let near = (1.0 - ((band as f32 - middle) / (WIDE + 1) as f32).powi(2)).max(0.0).powi(2);
                let x = self.bands[1][band.clamp(0, Self::N as i32 - 1) as usize];
                sum += near * x * x;
                all += near;
            }
            center + (radius + sum / all * reach) * Vec2::angled((i as f32 / N as f32 - 0.25) * TAU + PI)
        };
        p.add(Shape::closed_line((0..N).map(at).collect(), Stroke::new(2.0, color)));
    }
}

/// The last seconds of a sound, scrolling to the left.
#[derive(Default)]
pub struct Wave {
    bars: VecDeque<[f32; 2]>,
    now: [f32; 2],
    blocks: usize,
}

impl Wave {
    /// Blocks of 10 ms in one bar, and its room on screen.
    const EACH: usize = 3;
    const STEP: f32 = 5.0;

    pub fn listen(&mut self, tap: &mut Tap) {
        for block in tap.wave.drain(..) {
            self.now = [self.now[0].max(block[0]), self.now[1].max(block[1])];
            self.blocks += 1;
            if self.blocks == Self::EACH {
                self.bars.push_front(std::mem::take(&mut self.now));
                self.bars.truncate(400);
                self.blocks = 0;
            }
        }
    }

    pub fn paint(&self, p: &Painter, rect: Rect, color: Color32) {
        let shift = self.blocks as f32 / Self::EACH as f32;
        for (i, [before, after]) in self.bars.iter().enumerate() {
            let x = rect.right() - (i as f32 + shift + 1.0) * Self::STEP;
            if x < rect.left() {
                break;
            }
            let shown = ((x - rect.left()) / 70.0).min(1.0);
            for (level, color) in [(before, FAINT.gamma_multiply(0.38)), (after, color)] {
                let tall = (((db(*level) + 52.0) / 48.0).clamp(0.0, 1.0) * rect.height()).max(2.4);
                p.rect_filled(Rect::from_center_size(pos2(x, rect.center().y), vec2(3.0, tall)), 1.5, color.gamma_multiply(shown));
            }
        }
    }
}

fn trace(p: &Painter, rect: Rect, n: usize, pen: Stroke, height: impl Fn(f32) -> f32) -> Vec<Pos2> {
    let at = |t: f32| pos2(lerp(rect.x_range(), t), rect.center().y - rect.height() / 2.0 * height(t).clamp(-1.0, 1.0));
    let line: Vec<Pos2> = (0..=n).map(|i| at(i as f32 / n as f32)).collect();
    p.add(Shape::line(line.clone(), pen));
    line
}

/// What an effect does with its knobs where they are. `alive` goes from 0, off, to 1.
pub fn effect(p: &Painter, rect: Rect, which: usize, k: [f32; 3], alive: f32, time: f32, color: Color32) {
    let color = mix(mix(FAINT, color, 0.3), color, alive);
    let pen = Stroke::new(2.0, color);
    let thin = Stroke::new(1.2, FAINT.gamma_multiply(0.75));
    // Asleep it is still there, but flatter.
    let size = 0.35 + 0.65 * alive;
    let step = |i: usize| UNITS[which].knobs[i].1.steps().map_or(0, |n| (k[i] * (n - 1) as f32).round() as usize);
    let voice = |t: f32| size * (t * TAU * 5.0 - time * 5.0).sin() * (0.62 + 0.32 * (t * TAU * 1.2 - time * 1.3).sin());
    let bar = |x: f32, half: f32, wide: f32, color: Color32| {
        p.rect_filled(Rect::from_center_size(pos2(lerp(rect.x_range(), x), rect.center().y), vec2(wide, (half * rect.height()).max(1.5))), wide / 2.0, color);
    };
    match which {
        fx::TUNE => {
            const NOTE: f32 = 0.36;
            (-2..=2).for_each(|i| {
                p.hline(rect.x_range(), rect.center().y - i as f32 * NOTE * rect.height() / 2.0, Stroke::new(1.0, veil(0.07)));
            });
            let sung = |t: f32| size * (0.6 * (t * 5.0 - time * 1.1).sin() + 0.25 * (t * 11.3 - time * 1.7).sin());
            trace(p, rect, 50, thin, sung);
            trace(p, rect, 110, pen, |t| {
                let s = sung(t);
                s + ((s / NOTE).round() * NOTE - s) * k[0] + 0.13 * k[2] * (t * 70.0 - time * 12.0).sin()
            });
        }
        fx::HARMONY => {
            let sung = |t: f32| 0.24 * size * ((t * 9.0 - time * 2.2).sin() + 0.4 * (t * 17.0 - time * 3.0).sin());
            let steps: &[f32] = [&[-0.62f32][..], &[-0.42], &[0.3], &[0.44], &[0.64], &[-0.62, 0.3, 0.6]][step(0).min(5)];
            for (i, up) in steps.iter().enumerate() {
                let late = 0.25 * k[2] * (1.0 + i as f32 * 0.6);
                trace(p, rect, 50, Stroke::new(1.8, color.gamma_multiply(0.25 + 0.55 * k[1])), |t| sung(t - late) + up * size);
            }
            trace(p, rect, 50, Stroke::new(2.0, mix(FAINT, INK, alive)), sung);
        }
        fx::VOCODER => {
            const N: usize = 24;
            for i in 0..N {
                let x = i as f32;
                let beat = ((x * 0.9 + time * 3.1).sin() * (x * 0.37 - time * 1.9).sin()).abs();
                bar((x + 0.5) / N as f32, size * (0.1 + 0.85 * beat * (0.45 + 0.55 * k[2])), (rect.width() / N as f32 * 0.5).min(5.0), color.gamma_multiply(0.5 + 0.5 * beat));
            }
        }
        fx::DRIVE => {
            trace(p, rect, 70, thin, |t| voice(t) * 0.6);
            trace(p, rect, 120, pen, |t| {
                let hot = (voice(t) * (1.0 + 11.0 * k[0])).tanh() * (0.62 + 0.22 * k[0]);
                lerp(voice(t) * 0.6..=hot + 0.14 * k[1] * (t * 190.0 + time * 40.0).sin() * hot.abs(), k[2])
            });
        }
        fx::BITS => {
            let (levels, holds) = (lerp(12.0..=1.5, k[0]), lerp(46.0..=9.0, k[1]));
            trace(p, rect, 70, thin, |t| voice(t) * 0.8);
            trace(p, rect, 230, pen, |t| {
                let held = voice((t * holds).floor() / holds) * 0.85;
                lerp(voice(t) * 0.8..=(held * levels).round() / levels, k[2])
            });
        }
        fx::RADIO => {
            let beat = (time * 18.0) as usize;
            let hiss = |t: f32| chance((t * 150.0) as usize + beat * 151) * 2.0 - 1.0;
            trace(p, rect, 150, pen, |t| {
                let thin = (voice(t) * (1.4 + 2.0 * k[1])).clamp(-0.5, 0.5);
                let gap = if step(0) == 1 && (t * 7.0 + time * 0.9).sin() > 0.93 { 0.15 } else { 1.0 };
                thin * gap + hiss(t) * size * (0.05 + 0.4 * k[2])
            });
        }
        fx::FILTER => {
            let at = (k[1] + 0.22 * k[2] * (time * 1.8).sin()).clamp(0.04, 0.96);
            let gate = |x: f32| 1.0 / (1.0 + (x * 15.0).exp());
            let line = trace(p, rect, 80, pen, |t| {
                let pass = match step(0) {
                    0 => gate(t - at),
                    1 => (-((t - at) / 0.13).powi(2)).exp(),
                    _ => gate(at - t),
                };
                -0.86 + 1.55 * pass * size
            });
            under(p, &line, rect.bottom(), color.gamma_multiply(0.35), Color32::TRANSPARENT);
        }
        fx::SWIRL => {
            let turn = 0.5 + 0.5 * (time * TAU * (0.08 * 50f32.powf(k[0])).min(2.5)).sin();
            let line = trace(p, rect, 130, pen, |t| {
                let comb = (PI * (t * 4.2 + 1.1 * turn)).cos().abs().powf(0.35 + 1.6 * k[2]);
                size * (0.7 - 1.45 * k[1] * (1.0 - comb))
            });
            under(p, &line, rect.bottom(), color.gamma_multiply(0.25), Color32::TRANSPARENT);
        }
        fx::CHORUS => {
            for i in 0..4 {
                let side = i as f32 - 1.5;
                let drift = side * (0.012 + 0.05 * k[0]) * (1.0 + 0.6 * k[1] * (time * (1.1 + 0.4 * i as f32)).sin());
                trace(p, rect, 80, Stroke::new(1.6, color.gamma_multiply(0.25 + 0.6 * k[2])), |t| voice(t + drift) * 0.72 + side * 0.13 * k[0]);
            }
            trace(p, rect, 80, Stroke::new(1.8, mix(FAINT, INK, alive)), |t| voice(t) * 0.72);
        }
        fx::CHOP => {
            let blades = 2.0 + 9.0 * k[0];
            let cut = |t: f32| {
                let wave = 0.5 + 0.5 * (TAU * (t * blades - time * (0.5 + 1.6 * k[0]))).sin();
                1.0 - k[1] * (1.0 - lerp(wave..=((wave - 0.5) * 12.0).clamp(-0.5, 0.5) + 0.5, k[2]))
            };
            for side in [-1.0, 1.0] {
                trace(p, rect, 150, thin, |t| side * 0.84 * size * cut(t));
            }
            trace(p, rect, 190, pen, |t| (t * TAU * 21.0 - time * 5.0).sin() * 0.74 * size * cut(t));
        }
        fx::ECHO => {
            let (gap, again) = (lerp(0.09..=0.34, k[0]), 0.2 + 0.68 * k[1]);
            let head = (time * 0.55).fract() * 1.25;
            for i in 0..12 {
                let at = 0.07 + gap * i as f32;
                if at > 0.98 {
                    break;
                }
                let loud = if i == 0 { 0.85 } else { (0.35 + 0.6 * k[2]) * again.powi(i - 1) };
                let hit = alive * (-((head - at) * 9.0).max(0.0) * 1.2).exp() * (head > at) as u8 as f32;
                let color = mix(color, INK, if i == 0 { 0.7 * alive } else { 0.6 * hit });
                for (dx, tall) in [(-0.026, 0.55), (0.0, 1.0), (0.026, 0.7)] {
                    bar(at + dx, size * loud * tall * (0.75 + 0.25 * hit), 3.0, color.gamma_multiply(0.45 + 0.55 * loud.max(hit)));
                }
            }
        }
        _ => {
            const N: usize = 46;
            let head = (time * 0.4).fract() * 1.5;
            for i in 0..N {
                let t = i as f32 / N as f32;
                let tail = (-t * (7.5 - 6.9 * k[0])).exp() * (0.55 + 0.45 * chance(i));
                let loud = if i == 0 { 0.9 } else { tail * (0.3 + 0.7 * k[2]) };
                let hit = alive * (-((head - t) * 5.0).abs()).exp();
                bar(0.02 + t * 0.96, size * loud * (0.85 + 0.2 * hit), 2.2, mix(color, INK, (0.25 + 0.5 * k[1]) * alive * (hit + 0.2)).gamma_multiply(0.4 + 0.6 * loud.max(hit * 0.6)));
            }
        }
    }
}

/// The listener seen from above, and where the sound seems to come from.
pub fn cinema(p: &Painter, rect: Rect, ear: &Ear, on: f32, time: f32, level: f32, color: Color32) {
    let color = mix(FAINT, color, on);
    let (center, far) = (rect.center(), ear.cinema);
    let p = &p.with_clip_rect(rect.intersect(p.clip_rect()));
    let half = rect.size() / 2.0 * (0.62 + 0.36 * ear.hall);
    p.rect_stroke(Rect::from_center_size(center, half * 2.0), 14, Stroke::new(1.5, SOFT.gamma_multiply(0.45 * far)), StrokeKind::Inside);
    // Angles from straight ahead, in turns. The side and back ones are only there in 3D.
    for (i, (turn, only)) in [(0.085f32, 0.0), (-0.085, 0.0), (0.0, 1.0), (0.27, 1.0), (-0.27, 1.0), (0.4, 1.0), (-0.4, 1.0)].into_iter().enumerate() {
        let shown = lerp(1.0..=far, only) * (0.45 + 0.55 * on);
        if shown < 0.02 {
            continue;
        }
        // Without 3D the sound stays stuck to the ears.
        let wide = lerp(turn.signum() * 0.25..=turn * (1.0 + 0.5 * ear.width), if only == 1.0 { 1.0 } else { far });
        let way = Vec2::angled((wide - 0.25) * TAU);
        let reach = ((half.x - 14.0) / way.x.abs().max(1e-3)).min((half.y - 14.0) / way.y.abs().max(1e-3));
        let at = center + way * lerp(31.0 + 10.0 * ear.width..=reach, if only == 1.0 { far.max(0.5) } else { far });
        let gone = at.distance(center) - 17.0;
        for wave in 0..3 {
            let t = (time * 0.7 + wave as f32 / 3.0 + i as f32 * 0.13).fract();
            let aim = (-way).angle() / TAU;
            arc(p, at, 5.0 + t * gone, aim - 0.055, aim + 0.055, Stroke::new(1.8, color.gamma_multiply((1.0 - t) * shown * (0.18 + 0.82 * level))));
        }
        p.circle_filled(at, 5.0 + 2.2 * level, color.gamma_multiply(shown));
        p.circle_filled(at, 2.0, RAISED);
    }
    // The head: nose, ears, headset.
    let skin = mix(HOVER, INK, 0.72);
    p.add(Shape::convex_polygon(vec![center + vec2(-4.0, -13.0), center + vec2(0.0, -20.0), center + vec2(4.0, -13.0)], skin, Stroke::NONE));
    p.add(Shape::ellipse_filled(center, vec2(13.0, 15.0), skin));
    for side in [-1.0, 1.0] {
        p.rect_filled(Rect::from_center_size(center + vec2(side * 15.5, 0.0), vec2(7.0, 15.0)), 3, color);
    }
    p.line_segment([center - vec2(13.0, 0.0), center + vec2(13.0, 0.0)], Stroke::new(3.0, color));
}
