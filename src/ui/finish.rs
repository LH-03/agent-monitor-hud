//! Paint-only surface details. Dimensions and hit targets always come from layout.
use super::color::{Color, luminance};
use super::layout::{El, Kind, Paint, Rect, Th};
use super::motion::{Channel, Feedback};
use super::paint::Painter;

#[derive(Clone, Copy, Debug, Default)]
pub enum Finish {
    #[default]
    None,
    Shell {
        dark: bool,
        intensity: u8,
        shadow: u8,
    },
    Action {
        tint: Color,
        dismiss: bool,
    },
    Key,
    Row(Color),
    ListViewport,
    Gauge {
        fill: Color,
        rail: Color,
        value: f32,
    },
    Badge(Color),
    Lamp,
    Chevron {
        key: u32,
        open: bool,
    },
    Switch {
        on: bool,
        enabled: bool,
    },
    Segments(u32),
    Navigation(usize),
}

const WHITE: Color = Color::argb(255, 255, 255, 255);
const BLACK: Color = Color::argb(255, 0, 0, 0);

fn alpha(c: Color, a: f32) -> Color {
    c.scale_alpha(a as f64)
}

/// Keep the existing theme alpha exactly, including layered opacity at 0 and 1.
fn lightness(c: Color, amount: f32) -> Color {
    c.mix(if amount < 0.0 { BLACK } else { WHITE }, amount.abs()).with_alpha(c.a)
}

// Extend row illumination into existing horizontal padding. Do not move
// the lamp, the action keys or their hit targets.
pub(super) fn visual_bounds(el: &El) -> Rect {
    if matches!(el.finish, Finish::Row(_)) { el.rect.deflate(Th::new(-5.5, 0.0, -5.5, 0.0)) } else { el.rect }
}

impl Painter {
    fn flat(&mut self, rect: Rect, radius: f32, c: Color) {
        if c.a > 0
            && let Some(b) = self.paint_brush(&Paint::Solid(c), rect)
        {
            self.fill_round(rect, radius, &b);
        }
    }

    fn wash(&mut self, r: Rect, radius: f32, from: Color, to: Color) {
        if let Some(b) = self.linear(&[(0.0, from), (1.0, to)], (r.x, r.y), (r.x, r.y + r.h)) {
            self.fill_round(r, radius, &b);
        }
    }

    fn rim(&mut self, rect: Rect, radius: f32, width: f32, high: Color, low: Color) {
        if high.a == 0 && low.a == 0 {
            return;
        }
        if let Some(brush) = self.linear(&[(0.0, high), (1.0, low)], (rect.x, rect.y), (rect.x, rect.y + rect.h)) {
            self.stroke_round(rect.deflate(Th::all(width * 0.5)), (radius - width * 0.5).max(0.0), &brush, width);
        }
    }

    pub(super) fn shell_face(&mut self, r: Rect, radius: f32, c: Color, dark: bool) {
        let (head, middle, foot) = if dark { (0.073, 0.023, -0.065) } else { (0.54, 0.17, -0.027) };
        let stops = [(0.0, lightness(c, head)), (0.44, lightness(c, middle)), (1.0, lightness(c, foot))];
        if let Some(b) = self.linear(&stops, (r.x, r.y), (r.x, r.y + r.h.min(190.0))) {
            self.fill_round(r, radius, &b);
        }
    }

    /// The LED is entirely passive at rest. Two soft shoulders and a highlight
    /// keep tiny status indicators legible even on a bright desktop.
    pub(super) fn lamp(&mut self, r: Rect, c: Color) {
        let radius = 0.5 * r.h.min(r.w);
        for (pad, strength) in [(0.52, 0.065), (0.26, 0.13)] {
            let outer = r.deflate(Th::all(-pad * radius));
            self.flat(outer, outer.h * 0.5, alpha(c, strength));
        }
        self.wash(r, radius, lightness(c, 0.25), lightness(c, -0.08));
        self.rim(r, radius, 0.68, alpha(WHITE.with_alpha(c.a), 0.43), alpha(c, 0.05));
    }

    /// A diffuse rim plus a small leading-edge pool reads independently of
    /// scene contrast. It also works on DC targets without an effect context.
    pub(super) fn signal(&mut self, r: Rect, radius: f32, color: Color, energy: f32, strong: bool) {
        let v = energy.clamp(0.0, 1.0);
        if v < 0.006 {
            return;
        }
        let edge = color.mix(WHITE.with_alpha(color.a), 0.18);
        let peak = if strong { 0.82 } else { 0.58 };
        let falloff = if strong { 0.22 } else { 0.11 };
        let stops = [
            (0.0, alpha(color, falloff * v)),
            (0.25, alpha(color, 0.055 * v)),
            (0.74, alpha(color, 0.019 * v)),
            (1.0, alpha(color, 0.082 * v)),
        ];
        if let Some(b) = self.linear(&stops, (r.x, r.y), (r.x + r.w, r.y)) {
            self.fill_round(r, radius, &b);
        }
        self.rim(r, radius, 1.0, alpha(edge, peak * v), alpha(color, 0.4 * v));
    }

    /// Use a few soft outer contours rather than caching a full new shadow
    /// bitmap for every intermediate size during disclosure.
    pub(super) fn elevation(&mut self, r: Rect, radius: f32, strength: u8, deep: bool) {
        let steps = if deep { 10 } else { 6 };
        let ink = Color::argb(strength, 5, 11, 22);
        for i in 0..steps {
            let v = (i as f32 + 0.5) / steps as f32;
            let width = 1.04;
            let distance = i as f32 + 0.5;
            let bounds = r.deflate(Th::all(-distance));
            let shadow = Rect { y: bounds.y + 0.42 * distance, ..bounds };
            let amount = (1.0 - v).powi(2) * if deep { 0.225 } else { 0.115 };
            self.rim(shadow, radius + distance, width, alpha(ink, amount * 0.33), alpha(ink, amount));
        }
    }

    pub(super) fn finish_border(&mut self, el: &El, radius: f32, feedback: Feedback) {
        let r = visual_bounds(el);
        if r.w < 1.0 || r.h < 1.0 {
            return;
        }
        let press = feedback.press.max(0.0);
        let hot = feedback.hover;
        match el.finish {
            Finish::Shell { dark, intensity, .. } => {
                if !matches!(el.kind, Kind::Border { thickness, .. } if thickness > 0.0) {
                    return;
                }
                let opacity = intensity as f32 / 255.0;
                let inset = r.deflate(Th::all(0.65));
                self.rim(
                    inset,
                    (radius - 0.65).max(0.0),
                    0.85,
                    alpha(WHITE, opacity * if dark { 0.13 } else { 0.85 }),
                    alpha(if dark { WHITE } else { BLACK }, opacity * if dark { 0.018 } else { 0.052 }),
                );
            }
            Finish::Action { tint, dismiss } => {
                let white = WHITE.with_alpha(tint.a);
                let dark = BLACK.with_alpha(tint.a);
                let rim = if dismiss { 0.19 } else { 0.28 };
                let top = tint.mix(white, 0.66);
                self.wash(r, radius, alpha(top, 0.11 + hot * 0.075 - press * 0.08), top.with_alpha(0));
                self.wash(r, radius, dark.with_alpha(0), alpha(dark, press * 0.12 + 0.04));
                self.rim(r, radius, 0.9, alpha(top, rim + 0.22 * hot), alpha(tint, 0.10 + 0.15 * hot));
                if hot > 0.01 {
                    // Specular reflection travels along the lip, never across a glyph.
                    let center = r.x + r.w * (0.12 + 0.6 * hot);
                    let span = r.w * 0.45;
                    if let Some(light) = self.linear(
                        &[(0.0, white.with_alpha(0)), (0.5, alpha(white, 0.51 * hot)), (1.0, white.with_alpha(0))],
                        (center - span, r.y),
                        (center + span, r.y + r.h * 0.45),
                    ) {
                        self.stroke_round(r.deflate(Th::all(0.55)), (radius - 0.55).max(0.0), &light, 1.05);
                    }
                }
            }
            Finish::Key => {
                let bright = matches!(&el.kind, Kind::Border { bg: Paint::Solid(c), .. } if luminance(*c) > 0.5);
                self.wash(
                    r,
                    radius,
                    alpha(WHITE, (if bright { 0.70 } else { 0.15 }) * (1.0 - press)),
                    WHITE.with_alpha(0),
                );
                self.wash(r, radius, BLACK.with_alpha(0), alpha(BLACK, 0.021 + press * 0.065));
                self.rim(
                    r.deflate(Th::all(0.8)),
                    (radius - 0.8).max(0.0),
                    0.75,
                    alpha(WHITE, if bright { 0.93 } else { 0.36 }),
                    WHITE.with_alpha(0),
                );
            }
            Finish::Row(c) if hot > 0.0 => {
                if let Some(brush) = self.linear(
                    &[(0.0, alpha(c, 0.105 * hot)), (0.42, alpha(c, 0.038 * hot)), (1.0, alpha(c, 0.075 * hot))],
                    (r.x, r.y),
                    (r.x + r.w, r.y),
                ) {
                    self.fill_round(r, radius, &brush);
                }
            }
            Finish::Gauge { fill, rail, value } if value >= 0.0 => {
                let pad = (radius * 0.82).clamp(4.0, 9.0);
                let track = Rect { x: r.x + pad, y: r.y + r.h - 2.45, w: (r.w - pad * 2.0).max(0.0), h: 1.65 };
                self.flat(track, 0.83, rail);
                let fraction = self.motion.value(Channel::Marker, el.fx, value.clamp(0.0, 1.0));
                if fraction > 0.0 {
                    self.flat(Rect { w: track.w * fraction, ..track }, 0.83, fill);
                }
            }
            Finish::Badge(ink) => {
                self.rim(r, radius, 0.8, alpha(ink, 0.115), alpha(ink, 0.032));
            }
            Finish::Navigation(index) => {
                if let Some(item) = el.children.get(index) {
                    let top = self.motion.value(Channel::NavY, 0, item.rect.y - r.y);
                    let chip = Rect { y: r.y + top, ..item.rect };
                    let blue = Color::argb(255, 10, 132, 255);
                    self.wash(chip, 8.5, blue.with_alpha(35), blue.with_alpha(27));
                    self.rim(chip, 8.5, 0.75, WHITE.with_alpha(155), blue.with_alpha(23));
                    let rail = Rect { x: chip.x + 2.0, y: chip.cy() - 6.5, w: 2.3, h: 13.0 };
                    self.flat(rail, 1.15, blue.with_alpha(226));
                }
            }
            Finish::Segments(selected) => {
                let Some(row) = el.children.first() else { return };
                let Some(item) = row.children.iter().find(|s| s.id == selected) else { return };
                let group = row.children[0].id as u64;
                let left = self.motion.value(Channel::SegmentX, group, item.rect.x - r.x);
                let width = self.motion.value(Channel::SegmentWidth, group, item.rect.w);
                let chip = Rect { x: left + r.x, w: width, ..item.rect };
                self.flat(Rect { y: chip.y + 1.2, ..chip }, 6.6, BLACK.with_alpha(20));
                self.flat(chip, 6.6, WHITE);
                self.rim(chip, 6.6, 0.75, WHITE, BLACK.with_alpha(24));
            }
            _ => {}
        }
    }

    pub(super) fn switch_face(&mut self, el: &El, on: bool, enabled: bool, feedback: Feedback) {
        let r = el.rect;
        let k = self.motion.value(Channel::Switch, el.id.into(), on as u8 as f32);
        let shade = Color::argb(255, 208, 211, 219).mix(Color::argb(255, 9, 126, 250), k);
        let press = if enabled { feedback.press.max(0.0) } else { 0.0 };
        let hover = if enabled { feedback.hover } else { 0.0 };
        let radius = r.h * 0.5;
        self.wash(r, radius, lightness(shade, -0.055 + hover * 0.06), lightness(shade, 0.09));
        self.rim(r, radius, 0.75, BLACK.with_alpha(19), WHITE.with_alpha(45));
        let width = r.h - 4.0 + 2.5 * press + 1.6 * (4.0 * k * (1.0 - k));
        let knob = Rect { x: r.x + 2.0 + (r.w - 4.0 - width) * k, y: r.y + 2.0, w: width, h: r.h - 4.0 };
        self.flat(Rect { y: knob.y + 1.0, ..knob }, radius, BLACK.with_alpha(39));
        self.wash(knob, radius, WHITE, Color::argb(255, 248, 249, 253));
        self.rim(knob, radius, 0.65, WHITE, BLACK.with_alpha(17));
    }
}
