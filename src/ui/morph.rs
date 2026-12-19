//! Window geometry and content transitions. Text stays at native size.

use super::{color::Color, gfx::Gfx, layout::{El, Kind, Paint, Rect}, paint::{DrawState, Painter, mul}};
use windows::Win32::Graphics::Direct2D::{Common::D2D_RECT_F, *};
use windows_numerics::Matrix3x2;

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub size: (f32, f32),
    pub pos: (f32, f32),
}

pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    // Critically damped, normalized to settle exactly; never overshoots.
    (1.0 - (1.0 + 8.0 * t) * (-8.0 * t).exp()) / (1.0 - 9.0 * (-8.0f32).exp())
}

pub fn blend(from: Frame, to: Frame, t: f32) -> Frame {
    let opening = from.size.0 < to.size.0;
    let phase = if opening { t / 0.78 } else { (t - 0.14) / 0.86 };
    let amount = ease(phase);
    blend_axes(from, to, amount, amount)
}

pub(super) fn blend_axes(from: Frame, to: Frame, x: f32, y: f32) -> Frame {
    let pair = |a: (f32, f32), b: (f32, f32)| (a.0 + (b.0 - a.0) * x, a.1 + (b.1 - a.1) * y);
    Frame { size: pair(from.size, to.size), pos: pair(from.pos, to.pos) }
}

pub fn weights(t: f32, opening: bool) -> (f32, f32) {
    let smooth = |p: f32| { let p = p.clamp(0.0, 1.0); p * p * (3.0 - 2.0 * p) };
    if opening {
        (1.0 - smooth(t / 0.48), smooth((t - 0.32) / 0.52))
    } else {
        (1.0 - smooth(t / 0.235), smooth((t - 0.065) / 0.80))
    }
}

pub fn radius(root: &El) -> f32 {
    match shell(root).map(|s| &s.kind) { Some(Kind::Border { radius, .. }) => *radius, _ => 10.0 }
}

pub(super) fn shell(root: &El) -> Option<&El> {
    if matches!(root.kind, Kind::Border { .. }) { return Some(root) }
    root.children.iter().find_map(shell)
}

fn mix(from: &Paint, to: &Paint, t: f32) -> Paint {
    match (from, to) {
        (Paint::Solid(a), Paint::Solid(b)) => {
            let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
            Paint::Solid(Color::argb(channel(a.a, b.a), channel(a.r, b.r), channel(a.g, b.g), channel(a.b, b.b)))
        }
        _ => to.clone(),
    }
}

pub struct Transition {
    pub old: El,
    pub old_frame: Frame,
    pub from: Frame,
    pub from_radius: f32,
    pub old_alpha: f32,
    pub started: Option<std::time::Instant>,
    pub visible: Frame,
    pub progress: f32,
    pub duration: f32,
    pub reveal: Option<super::disclosure::Reveal>,
}

impl Transition {
    pub fn advance(&mut self, target: Frame, now: std::time::Instant) -> Frame {
        let start = *self.started.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start).as_secs_f32() * 1000.0;
        self.progress = (elapsed / self.duration).clamp(0.0, 1.0);
        self.visible = match self.reveal {
            Some(reveal) => reveal.frame(self.from, target, self.progress),
            None => blend(self.from, target, self.progress),
        };
        self.visible
    }
}

fn status_lamp(el: &El) -> Option<(&El, Color)> {
    if el.collapsed || el.skip { return None; }
    if el.fx == super::hud::fx_key("main.dot")
        && let Kind::Ellipse { fill: Paint::Solid(c), .. } = &el.kind
    {
        return Some((el, *c));
    }
    el.children.iter().find_map(status_lamp)
}

/// Paint the interpolated shell and crossfade its contents, without scaling glyphs.
#[allow(clippy::too_many_arguments)]
pub fn draw(p: &mut Painter, gfx: &Gfx, old: &El, new: &El, frame: (f32, f32), old_offset: (f32, f32), new_offset: (f32, f32), t: f32, from_radius: f32, old_alpha: f32, state: &DrawState) {
    let (Some(old_shell), Some(new_shell)) = (shell(old), shell(new)) else { return };
    let Kind::Border { bg, stroke, thickness, radius: target_radius } = &new_shell.kind else { return };
    let amount = ease(t);
    let radius = (from_radius + (target_radius - from_radius) * amount).min(frame.0 / 2.0).min(frame.1 / 2.0);
    let right = new.desired.0 - new_shell.rect.x - new_shell.rect.w;
    let bottom = new.desired.1 - new_shell.rect.y - new_shell.rect.h;
    let rect = Rect { x: new_shell.rect.x, y: new_shell.rect.y, w: (frame.0 - new_shell.rect.x - right).max(1.0), h: (frame.1 - new_shell.rect.y - bottom).max(1.0) };
    let (bg, stroke) = match &old_shell.kind {
        Kind::Border { bg: old_bg, stroke: old_stroke, .. } => (mix(old_bg, bg, amount), mix(old_stroke, stroke, amount)),
        _ => (bg.clone(), stroke.clone()),
    };
    let mut shell = El::border(bg, stroke, *thickness, radius).finish(new_shell.finish);
    shell.rect = rect;
    shell.opacity = old.opacity + (new.opacity - old.opacity) * amount;
    p.draw(&shell, gfx, state);
    let mask = p.round_geometry(rect, radius);
    // Share a single physical lamp between compact and full presentations.
    // Its center follows the *visible* shell, including interrupted reversals.
    let lamp = status_lamp(old_shell).zip(status_lamp(new_shell));
    let dot_key = super::hud::fx_key("main.dot");
    let hidden_dot = |key| {
        if lamp.is_some() && key == dot_key {
            Some(super::layout::Fx { opacity: 0.0, ..super::layout::Fx::identity() })
        } else { (state.fx)(key) }
    };
    let layer_state = DrawState { hovered: state.hovered, pressed: state.pressed, fx: &hidden_dot, custom: state.custom };
    let (outgoing, incoming) = weights(t, old_shell.rect.w < new_shell.rect.w);
    for (root, content, alpha, offset) in [(old, old_shell, outgoing * old_alpha, old_offset), (new, new_shell, incoming, new_offset)] {
        if alpha <= 0.001 { continue }
        unsafe {
            let mut transform = Matrix3x2::default();
            p.target.GetTransform(&mut transform);
            let mut params = D2D1_LAYER_PARAMETERS {
                contentBounds: D2D_RECT_F { left: rect.x, top: rect.y, right: rect.x + rect.w, bottom: rect.y + rect.h },
                geometricMask: std::mem::ManuallyDrop::new(mask.clone()), maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(), opacity: alpha * root.opacity * content.opacity,
                opacityBrush: std::mem::ManuallyDrop::new(None), layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            p.target.PushLayer(&params, None);
            let translation = Matrix3x2 { M31: offset.0, M32: offset.1, ..Matrix3x2::identity() };
            p.target.SetTransform(&mul(&translation, &transform));
            for child in &content.children { p.draw(child, gfx, &layer_state); }
            p.target.SetTransform(&transform);
            p.target.PopLayer();
            std::mem::ManuallyDrop::drop(&mut params.geometricMask);
        }
    }
    if let Some(((a, ca), (b, cb))) = lamp {
        let span = new_shell.rect.w - old_shell.rect.w;
        let q = if span.abs() < 1.0 { amount } else { ((rect.w - old_shell.rect.w) / span).clamp(0.0, 1.0) };
        let lerp = |a: f32, b: f32| a + (b - a) * q;
        let d = lerp(a.rect.w, b.rect.w);
        let x = rect.x + lerp(a.rect.cx() - old_shell.rect.x, b.rect.cx() - new_shell.rect.x);
        let y = rect.y + lerp(a.rect.cy() - old_shell.rect.y, b.rect.cy() - new_shell.rect.y);
        let mut dot = El::ellipse(Paint::Solid(ca.mix(cb, q)), d)
            .finish(super::finish::Finish::Lamp).fx(dot_key);
        dot.rect = Rect { x: x - d * 0.5, y: y - d * 0.5, w: d, h: d };
        dot.opacity = shell.opacity;
        p.draw(&dot, gfx, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quiet_motion_settles_without_overshoot_and_keeps_anchor() {
        let from = Frame { size: (800.0, 200.0), pos: (100.0, 100.0) };
        let to = Frame { size: (66.0, 56.0), pos: (834.0, 244.0) };
        let mut previous = 0.0;
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            let value = ease(t);
            assert!(value >= previous && value <= 1.0);
            previous = value;
            let f = blend(from, to, t);
            assert!((f.pos.0 + f.size.0 - 900.0).abs() < 0.01);
            assert!((f.pos.1 + f.size.1 - 300.0).abs() < 0.01);
        }
        let interrupted = blend(from, to, 0.3);
        let reversed = blend(interrupted, from, 0.0);
        assert_eq!(reversed.pos, interrupted.pos);
        assert_eq!(reversed.size, interrupted.size);
        for opening in [true, false] {
            assert_eq!(weights(0.0, opening), (1.0, 0.0));
            assert_eq!(weights(1.0, opening), (0.0, 1.0));
        }
    }
}
