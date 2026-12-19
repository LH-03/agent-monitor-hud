//! One expanding shell, one persistent header and a clipped task stack.
//! Painting and hit testing share the geometry of the last presented frame.
use super::gfx::Gfx;
use super::hud::{ID_SHELL, ID_TOGGLE, SCROLL_LIST};
use super::layout::{self, El, Kind, Rect};
use super::morph::{self, Transition};
use super::paint::{DrawState, Painter};
use windows::Win32::Graphics::Direct2D::{Common::D2D_RECT_F, D2D1_ANTIALIAS_MODE_ALIASED};

#[derive(Clone, Copy)]
pub struct Reveal {
    pub from: f32,
    pub to: f32,
}

impl Reveal {
    pub fn level(self, t: f32) -> f32 {
        (self.from + (self.to - self.from) * morph::ease(t)).clamp(0.0, 1.0)
    }

    pub fn frame(self, from: morph::Frame, to: morph::Frame, t: f32) -> morph::Frame {
        // Open the horizontal runway first. On close, hold it until the
        // buttons have left. Both axes preserve the user's screen anchor.
        let x = if self.to > self.from {
            1.0 - (1.0 - t / 0.52).clamp(0.0, 1.0).powi(5)
        } else {
            morph::ease((t - 0.32) / 0.68)
        };
        let y = if self.to > self.from { morph::ease(t) } else { morph::ease((t - 0.055) / 0.945) };
        morph::blend_axes(from, to, x, y)
    }

    pub fn duration(self) -> f32 {
        let full = if self.to > self.from { 315.0 } else { 245.0 };
        full * (self.to - self.from).abs().sqrt().clamp(0.45, 1.0)
    }
}

struct Parts<'a> {
    shell: &'a El,
    header: &'a El,
    button: &'a El,
    list: Option<&'a El>,
}

fn parts(root: &El) -> Option<Parts<'_>> {
    let shell = morph::shell(root).filter(|e| e.id == ID_SHELL)?;
    let panel = shell.children.first()?;
    let header = panel.children.first()?;
    let button = header.children.iter().find(|e| e.id == ID_TOGGLE)?;
    let list = panel.children.iter().find(|e| matches!(e.kind, Kind::Custom { custom: SCROLL_LIST }));
    Some(Parts { shell, header, button, list })
}

pub fn change(old: &El, new: &El, previous: Option<&Transition>) -> Option<Reveal> {
    let opening = parts(new)?.list.is_some();
    if parts(old)?.list.is_some() == opening {
        return None;
    }
    let to = opening as u8 as f32;
    let from = previous.and_then(|t| t.reveal.map(|r| r.level(t.progress))).unwrap_or(1.0 - to);
    Some(Reveal { from, to })
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct Scene<'a> {
    target: Parts<'a>,
    summary: &'a El,
    rows: &'a El,
    surface: Rect,
    viewport: Rect,
    toggle: Rect,
    phase: f32,
}

impl<'a> Scene<'a> {
    fn new(transition: &'a Transition, root: &'a El) -> Option<Self> {
        let phase = transition.reveal?.level(transition.progress);
        let old = parts(&transition.old)?;
        let target = parts(root)?;
        let (summary, expanded) = if target.list.is_some() { (&old, &target) } else { (&target, &old) };
        let rows = expanded.list?;
        let (w, h) = transition.visible.size;
        let r = target.shell.rect;
        let surface = Rect { w: (r.w + w - root.desired.0).max(1.0), h: (r.h + h - root.desired.1).max(1.0), ..r };
        let button = target.button.rect;
        let width = summary.button.rect.w + (expanded.button.rect.w - summary.button.rect.w) * phase;
        let toggle = Rect { x: button.x + button.w - width + w - root.desired.0, w: width, ..button };
        let rect = rows.rect;
        let viewport = Rect {
            w: (surface.x + surface.w - 4.0 - rect.x).clamp(0.0, rect.w),
            h: (surface.y + surface.h - 3.0 - rect.y).clamp(0.0, rect.h),
            ..rect
        };
        Some(Self { summary: summary.button, rows, surface, viewport, toggle, phase, target })
    }

    fn row_frame(&self, row: &El) -> (f32, f32) {
        let y = (row.rect.y - self.rows.rect.y) / self.rows.rect.h.max(1.0);
        let timing = smooth((self.phase - 0.20 - 0.46 * y.clamp(0.0, 1.0)) / 0.36);
        let bottom = (row.rect.y + row.rect.h).min(self.rows.rect.y + self.rows.rect.h);
        let room = self.viewport.y + self.viewport.h - bottom;
        let fit = smooth((room + 8.0) / 8.0);
        let opacity = if self.viewport.w + 0.01 < self.rows.rect.w { 0.0 } else { timing * fit };
        (opacity, -8.0 * (1.0 - opacity))
    }

    fn draw_header(&self, p: &mut Painter, gfx: &Gfx, state: &DrawState) {
        // Keep the summary at full contrast throughout. Clip it before the
        // trailing disclosure on very narrow and wrapped headers.
        let h = self.target.header.rect;
        let left = Rect { w: (self.toggle.x - h.x - 1.0).max(0.0), ..h };
        clip(p, left, |p| {
            for child in &self.target.header.children {
                if child.id != ID_TOGGLE {
                    p.draw(child, gfx, state);
                }
            }
        });
        let b = self.target.button;
        let Kind::Border { bg, stroke, thickness, radius } = &b.kind else { return };
        let mut pill = El::border(bg.clone(), stroke.clone(), *thickness, *radius).id(b.id).finish(b.finish);
        pill.hover.clone_from(&b.hover);
        pill.rect = self.toggle;
        p.draw(&pill, gfx, state);
        let offset =
            |item: &El| (self.toggle.x + self.toggle.w - item.rect.x - item.rect.w, self.toggle.y - item.rect.y);
        if let Some(arrow) = b.children.first().and_then(|row| row.children.last()) {
            p.draw_part(arrow, gfx, state, 1.0, offset(b));
        }
        let opacity = 1.0 - smooth(self.phase / 0.56);
        if opacity > 0.0
            && let Some(count) = self.summary.children.first().and_then(|row| row.children.first())
        {
            p.draw_part(count, gfx, state, opacity, offset(self.summary));
        }
    }
}

fn clip(p: &mut Painter, rect: Rect, draw: impl FnOnce(&mut Painter)) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let r = D2D_RECT_F { left: rect.x, top: rect.y, right: rect.x + rect.w, bottom: rect.y + rect.h };
    unsafe {
        p.target.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
    }
    draw(p);
    unsafe {
        p.target.PopAxisAlignedClip();
    }
}

pub fn draw(p: &mut Painter, gfx: &Gfx, t: &Transition, root: &El, state: &DrawState) -> bool {
    let Some(scene) = Scene::new(t, root) else { return false };
    let shell = scene.target.shell;
    let Kind::Border { bg, stroke, thickness, radius } = &shell.kind else { return false };
    let mut frame = El::border(bg.clone(), stroke.clone(), *thickness, *radius).finish(shell.finish).fx(shell.fx);
    frame.rect = scene.surface;
    p.draw(&frame, gfx, state);
    scene.draw_header(p, gfx, state);
    let inset = (scene.viewport.x - scene.surface.x - 2.0).clamp(0.0, 7.0);
    let clipping = Rect { x: scene.viewport.x - inset, w: scene.viewport.w + 2.0 * inset, ..scene.viewport };
    clip(p, clipping, |p| {
        if let Some(stack) = scene.rows.children.first() {
            for row in &stack.children {
                let (opacity, dy) = scene.row_frame(row);
                if opacity > 0.001
                    && row.rect.y + dy < scene.viewport.y + scene.viewport.h
                    && row.rect.y + row.rect.h + dy > scene.viewport.y
                {
                    p.draw_part(row, gfx, state, opacity, (0.0, dy));
                }
            }
        }
        for thumb in scene.rows.children.iter().skip(1) {
            p.draw_part(thumb, gfx, state, scene.phase, (0.0, 0.0));
        }
    });
    true
}

type Hit = (u32, Option<String>, bool, Rect);

pub fn hit(t: &Transition, root: &El, x: f32, y: f32) -> Option<Hit> {
    let scene = Scene::new(t, root)?;
    if scene.toggle.contains(x, y) {
        return Some((ID_TOGGLE, scene.target.button.tip.clone(), true, scene.toggle));
    }
    if let Some(list) = scene.target.list
        && scene.viewport.contains(x, y)
        && let Some(stack) = list.children.first()
    {
        for row in &stack.children {
            let (opacity, dy) = scene.row_frame(row);
            if opacity >= 0.6
                && let Some(hit) = layout::hit(row, x, y - dy)
            {
                return Some(hit);
            }
        }
    }
    if scene.surface.contains(x, y) && y < scene.viewport.y {
        if let Some(hit) = layout::hit(scene.target.header, x, y)
            && hit.0 != ID_TOGGLE
            && hit.0 != 0
        {
            return Some(hit);
        }
        return Some((ID_SHELL, None, false, scene.surface));
    }
    None
}
