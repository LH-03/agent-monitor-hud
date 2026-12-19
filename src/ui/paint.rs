//! Draws an element tree with Direct2D: WPF-style borders (inset stroke,
//! inner background radius), text layouts, vector icons, and the animated
//! effects (glow = drop shadow, scale, opacity, flowing border gradient).

use super::color::Color;
use super::gfx::Gfx;
use super::finish::Finish;
use super::motion::{Channel, Feedback, Motion};
use super::layout::{El, Fx, IconFit, Kind, Paint, Rect};
use std::collections::HashMap;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Interface;
use windows_numerics::{Matrix3x2, Vector2};

pub struct Painter {
    pub target: ID2D1RenderTarget,
    context: Option<ID2D1DeviceContext>,
    solid: HashMap<u32, ID2D1SolidColorBrush>,
    shadows: HashMap<String, ID2D1Bitmap>,
    corners: HashMap<[u32; 5], ID2D1Geometry>,
    round: Option<ID2D1StrokeStyle>,
    pub images: HashMap<String, ID2D1Bitmap>,
    pub motion: Motion,
    gradients: HashMap<Vec<(u32, u32)>, ID2D1GradientStopCollection>,
}

pub struct DrawState<'a> {
    pub hovered: u32,
    pub pressed: u32,
    pub fx: &'a dyn Fn(u64) -> Option<Fx>,
    pub custom: &'a dyn Fn(&mut Painter, u32, Rect),
}

fn rect_f(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }
}

fn overlay(base: &Paint, target: &Paint, amount: f32) -> Option<Paint> {
    if amount <= 0.0 || target.is_none() { return None; }
    let Paint::Solid(to) = target else { return Some(target.clone()) };
    let from = match base { Paint::Solid(c) if c.a > 0 => *c, _ => to.with_alpha(0) };
    Some(Paint::Solid(from.mix(*to, amount)))
}

fn key(c: Color) -> u32 {
    ((c.a as u32) << 24) | ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32
}

impl Painter {
    pub fn new(target: ID2D1RenderTarget) -> Painter {
        let context = target.cast::<ID2D1DeviceContext>().ok();
        Painter { target, context, solid: HashMap::new(), shadows: HashMap::new(), corners: HashMap::new(), round: None, images: HashMap::new(), motion: Motion::default(), gradients: HashMap::new() }
    }

    /// Resources are bound to the render target; drop them when it changes.
    pub fn reset_caches(&mut self) {
        self.solid.clear();
        self.gradients.clear();
        self.shadows.clear();
        self.corners.clear();
        self.images.clear();
    }

    pub fn brush(&mut self, color: Color) -> Option<ID2D1SolidColorBrush> {
        if let Some(b) = self.solid.get(&key(color)) {
            return Some(b.clone());
        }
        let brush = unsafe { self.target.CreateSolidColorBrush(&color.d2d(1.0), None).ok()? };
        if self.solid.len() > 256 {
            self.solid.clear();
        }
        self.solid.insert(key(color), brush.clone());
        Some(brush)
    }

    fn round_style(&mut self, gfx: &Gfx) -> Option<ID2D1StrokeStyle> {
        if self.round.is_none() {
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            self.round = unsafe { gfx.d2d.cast::<ID2D1Factory>().ok().and_then(|f| f.CreateStrokeStyle(&props, None).ok()) };
        }
        self.round.clone()
    }

    /// A brush for `paint` laid over `bounds` (gradients are element-relative).
    pub fn paint_brush(&mut self, paint: &Paint, bounds: Rect) -> Option<ID2D1Brush> {
        match paint {
            Paint::None => None,
            Paint::Solid(c) => self.brush(*c).map(|b| b.cast().unwrap()),
            Paint::Linear { start, end, stops } => self.linear(stops, (bounds.x + start.0 * bounds.w, bounds.y + start.1 * bounds.h), (bounds.x + end.0 * bounds.w, bounds.y + end.1 * bounds.h)),
            Paint::Image { key, opacity, stretch } => {
                let bitmap = self.images.get(key)?.clone();
                unsafe {
                    let size = bitmap.GetSize();
                    if size.width <= 0.0 || size.height <= 0.0 {
                        return None;
                    }
                    let (sx, sy) = match stretch.as_str() {
                        "fill" => (bounds.w / size.width, bounds.h / size.height),
                        "uniform" => {
                            let s = (bounds.w / size.width).min(bounds.h / size.height);
                            (s, s)
                        }
                        "none" => (1.0, 1.0),
                        _ => {
                            let s = (bounds.w / size.width).max(bounds.h / size.height);
                            (s, s)
                        }
                    };
                    let ox = bounds.x + (bounds.w - size.width * sx) / 2.0;
                    let oy = bounds.y + (bounds.h - size.height * sy) / 2.0;
                    let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    };
                    let brush = self.target.CreateBitmapBrush(&bitmap, Some(&props), None).ok()?;
                    brush.SetTransform(&Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: ox, M32: oy });
                    brush.SetOpacity(*opacity);
                    Some(brush.cast().unwrap())
                }
            }
        }
    }

    pub fn linear(&mut self, stops: &[(f32, Color)], start: (f32, f32), end: (f32, f32)) -> Option<ID2D1Brush> {
        let signature: Vec<_> = stops.iter().map(|(p, c)| (p.to_bits(), key(*c))).collect();
        unsafe {
            let collection = if let Some(cached) = self.gradients.get(&signature) {
                cached.clone()
            } else {
                let gradient: Vec<_> = stops.iter().map(|(p, c)| D2D1_GRADIENT_STOP { position: *p, color: c.d2d(1.0) }).collect();
                let created = self.target.CreateGradientStopCollection(&gradient, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
                if self.gradients.len() >= 96 { self.gradients.clear(); }
                self.gradients.insert(signature, created.clone());
                created
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: start.0, Y: start.1 },
                endPoint: Vector2 { X: end.0, Y: end.1 },
            };
            let brush = self.target.CreateLinearGradientBrush(&props, None, &collection).ok()?;
            Some(brush.cast().unwrap())
        }
    }

    pub fn round_geometry(&mut self, rect: Rect, radius: f32) -> Option<ID2D1Geometry> {
        let radius = super::shape::radius(rect, radius);
        let key = [rect.x.to_bits(), rect.y.to_bits(), rect.w.to_bits(), rect.h.to_bits(), radius.to_bits()];
        if let Some(path) = self.corners.get(&key) { return Some(path.clone()); }
        let factory = unsafe { self.target.GetFactory().ok()? };
        let path = super::shape::geometry(&factory, rect, radius).ok()?;
        if self.corners.len() >= 192 { self.corners.clear(); }
        self.corners.insert(key, path.clone());
        Some(path)
    }

    pub fn fill_round(&mut self, r: Rect, radius: f32, brush: &ID2D1Brush) {
        unsafe {
            if radius > 0.0 {
                if let Some(path) = self.round_geometry(r, radius) { self.target.FillGeometry(&path, brush, None); }
            } else {
                self.target.FillRectangle(&rect_f(r), brush);
            }
        }
    }

    pub fn stroke_round(&mut self, r: Rect, radius: f32, brush: &ID2D1Brush, width: f32) {
        unsafe {
            if radius > 0.0 {
                if let Some(path) = self.round_geometry(r, radius) { self.target.DrawGeometry(&path, brush, width, None); }
            } else {
                self.target.DrawRectangle(&rect_f(r), brush, width, None);
            }
        }
    }

    /// A WPF DropShadowEffect below a rounded rect (`ShadowDepth` = `dy`).
    /// Smoothed sparkline with a translucent area under it.
    fn spark(&mut self, rect: Rect, values: &[f32], stroke: &Paint, area: &Paint) {
        if values.len() < 2 {
            return;
        }
        let max = values.iter().cloned().fold(0.0f32, f32::max).max(1.0);
        let step = rect.w / (values.len() - 1) as f32;
        let pad = 1.5;
        let point = |i: usize| Vector2 { X: rect.x + i as f32 * step, Y: rect.y + pad + (rect.h - 2.0 * pad) * (1.0 - values[i] / max) };
        unsafe {
            let Ok(factory) = self.target.GetFactory() else { return };
            for closed in [true, false] {
                let Ok(geometry) = factory.CreatePathGeometry() else { return };
                let Ok(sink) = geometry.Open() else { return };
                let first = point(0);
                if closed {
                    sink.BeginFigure(Vector2 { X: rect.x, Y: rect.y + rect.h }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(first);
                } else {
                    sink.BeginFigure(first, D2D1_FIGURE_BEGIN_HOLLOW);
                }
                for i in 1..values.len() {
                    let (a, b) = (point(i - 1), point(i));
                    let mid = (a.X + b.X) / 2.0;
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: Vector2 { X: mid, Y: a.Y }, point2: Vector2 { X: mid, Y: b.Y }, point3: b });
                }
                if closed {
                    sink.AddLine(Vector2 { X: rect.x + rect.w, Y: rect.y + rect.h });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                } else {
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                }
                let _ = sink.Close();
                if closed {
                    let fill = match area {
                        Paint::Solid(c) => self.linear(&[(0.0, c.scale_alpha(1.75)), (1.0, c.with_alpha(0))],
                            (rect.x, rect.y), (rect.x, rect.y + rect.h)),
                        _ => self.paint_brush(area, rect),
                    };
                    if let Some(brush) = fill {
                        self.target.FillGeometry(&geometry, &brush, None);
                    }
                } else if let Some(brush) = self.paint_brush(stroke, rect) {
                    self.target.DrawGeometry(&geometry, &brush, 1.4, None);
                }
            }
        }
    }

    pub fn drop_shadow(&mut self, shape: Rect, radius: f32, color: Color, blur: f32, opacity: f32, dy: f32) {
        let shifted = Rect { y: shape.y + dy, ..shape };
        self.glow(shifted, radius, false, color.with_alpha(255), blur, opacity * color.a as f32 / 255.0, false);
    }

    /// Draws a cached drop shadow ("glow") for a rounded rect / ellipse.
    /// `hollow` keeps only the halo outside the shape, so a translucent
    /// element (a list row) is not flooded with the glow colour.
    #[allow(clippy::too_many_arguments)]
    fn glow(&mut self, shape: Rect, radius: f32, ellipse: bool, color: Color, blur: f32, opacity: f32, hollow: bool) {
        if opacity <= 0.003 || blur <= 0.0 || shape.w <= 0.0 || shape.h <= 0.0 {
            return;
        }
        let Some(context) = self.context.clone() else { return };
        let pad = (blur * 1.2).ceil() + 2.0;
        let key = format!(
            "{:.1}x{:.1}r{:.1}e{}b{:.1}c{:08x}h{}",
            shape.w, shape.h, radius, ellipse as u8, blur, key(color.with_alpha(255)), hollow as u8
        );
        if !self.shadows.contains_key(&key) {
            let Some(bitmap) = self.render_shadow(&context, shape.w, shape.h, radius, ellipse, color, blur, pad, hollow) else { return };
            if self.shadows.len() > 48 {
                self.shadows.clear();
            }
            self.shadows.insert(key.clone(), bitmap);
        }
        let bitmap = self.shadows[&key].clone();
        let dest = Rect { x: shape.x - pad, y: shape.y - pad, w: shape.w + pad * 2.0, h: shape.h + pad * 2.0 };
        unsafe {
            self.target.DrawBitmap(&bitmap, Some(&rect_f(dest)), (opacity * color.a as f32 / 255.0).clamp(0.0, 1.0), D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_shadow(&mut self, context: &ID2D1DeviceContext, w: f32, h: f32, radius: f32, ellipse: bool, color: Color, blur: f32, pad: f32, hollow: bool) -> Option<ID2D1Bitmap> {
        unsafe {
            let size = D2D_SIZE_F { width: w + pad * 2.0, height: h + pad * 2.0 };
            let mask = self.target.CreateCompatibleRenderTarget(Some(&size), None, None, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE).ok()?;
            mask.BeginDraw();
            mask.Clear(Some(&Color::argb(0, 0, 0, 0).d2d(1.0)));
            let white = mask.CreateSolidColorBrush(&Color::argb(255, 255, 255, 255).d2d(1.0), None).ok()?;
            let shape = Rect { x: pad, y: pad, w, h };
            if ellipse {
                let e = D2D1_ELLIPSE { point: Vector2 { X: pad + w / 2.0, Y: pad + h / 2.0 }, radiusX: w / 2.0, radiusY: h / 2.0 };
                mask.FillEllipse(&e, &white);
            } else {
                let geometry = super::shape::geometry(&mask.GetFactory().ok()?, shape, radius).ok()?;
                mask.FillGeometry(&geometry, &white, None);
            }
            mask.EndDraw(None, None).ok()?;
            let source = mask.GetBitmap().ok()?;
            let effect = context.CreateEffect(&CLSID_D2D1Shadow).ok()?;
            effect.SetInput(0, &source, true);
            let deviation = (blur / 3.0).max(0.5);
            effect.SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &deviation.to_le_bytes()).ok()?;
            let rgba = [color.r as f32 / 255.0, color.g as f32 / 255.0, color.b as f32 / 255.0, 1.0f32];
            let bytes: Vec<u8> = rgba.iter().flat_map(|f| f.to_le_bytes()).collect();
            effect.SetValue(D2D1_SHADOW_PROP_COLOR.0 as u32, D2D1_PROPERTY_TYPE_VECTOR4, &bytes).ok()?;
            let output = effect.GetOutput().ok()?;
            let result = self.target.CreateCompatibleRenderTarget(Some(&size), None, None, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE).ok()?;
            let result_context: ID2D1DeviceContext = result.cast().ok()?;
            result.BeginDraw();
            result.Clear(Some(&Color::argb(0, 0, 0, 0).d2d(1.0)));
            result_context.DrawImage(&output, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            if hollow {
                result_context.DrawImage(&source, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_DESTINATION_OUT);
            }
            result.EndDraw(None, None).ok()?;
            result.GetBitmap().ok()
        }
    }

    pub fn draw(&mut self, el: &El, gfx: &Gfx, state: &DrawState) {
        self.draw_part(el, gfx, state, 1.0, (0.0, 0.0));
    }

    pub(super) fn draw_part(&mut self, el: &El, gfx: &Gfx, state: &DrawState, alpha: f32, offset: (f32, f32)) {
        if el.collapsed || el.skip {
            return;
        }
        let fx = if el.fx != 0 { (state.fx)(el.fx) } else { None };
        let fx_ref = fx.as_ref();
        let feedback = if matches!(el.finish, Finish::Row(_)) {
            // A row remains illuminated when the pointer crosses its action keys.
            self.motion.feedback(el.id, state.hovered >= el.id && state.hovered - el.id <= 2, false)
        } else if el.hover.is_some() || matches!(el.finish, Finish::Action { .. } | Finish::Key | Finish::Switch { .. }) {
            self.motion.feedback(el.id, state.hovered == el.id, state.pressed == el.id)
        } else { Feedback::default() };
        let depth = feedback.press.clamp(0.0, 1.0);
        let opacity = alpha * el.opacity * fx_ref.map(|f| f.opacity).unwrap_or(1.0)
            * el.hover.as_ref().map_or(1.0, |h| 1.0 - depth * (1.0 - h.pressed_opacity).min(0.12));
        if opacity <= 0.001 {
            return;
        }
        let bounds = super::finish::visual_bounds(el);
        let content_surface = matches!(el.finish, Finish::Shell { .. } | Finish::Row(_) | Finish::Gauge { .. });
        let pulse = fx_ref.map(|f| f.scale).unwrap_or(1.0);
        // On text surfaces, breathe the material lip without stretching
        // DirectWrite glyphs or moving any controls outside their hit targets.
        let rect = if content_surface && (pulse - 1.0).abs() > 0.0001 {
            let d = (pulse - 1.0).clamp(-0.07, 0.07);
            bounds.deflate(super::layout::Th::new(-d * 32.0, -d * 15.0, -d * 32.0, -d * 15.0))
        } else { bounds };
        let mut old_transform = Matrix3x2::default();
        let (key_scale, lift) = match el.finish {
            Finish::Action { .. } => (1.0 + 0.037 * feedback.hover - 0.105 * feedback.press, 0.55 * feedback.hover - 1.1 * feedback.press),
            Finish::Key => (1.0 - feedback.press * (2.4 / rect.w.max(40.0)), 0.4 * feedback.hover - 0.95 * feedback.press),
            _ => (1.0, 0.0),
        };
        let scale = if content_surface { key_scale } else { pulse * key_scale };
        let angle = if let Finish::Chevron { key, open } = el.finish {
            let target = open as u8 as f32;
            (self.motion.value(Channel::Chevron, key.into(), target) - target) * std::f32::consts::PI
        } else { 0.0 };
        unsafe {
            self.target.GetTransform(&mut old_transform);
            if (scale - 1.0).abs() > 0.0005 || angle.abs() > 0.001 || lift.abs() > 0.001 || offset != (0.0, 0.0) {
                let (cx, cy) = (rect.cx(), rect.cy());
                let (sin, cos) = angle.sin_cos();
                let (a, b) = (cos * scale, sin * scale);
                let m = Matrix3x2 { M11: a, M12: b, M21: -b, M22: a, M31: offset.0 + cx - cx*a + cy*b, M32: offset.1 + cy - cy*a - cx*b - lift };
                self.target.SetTransform(&mul(&m, &old_transform));
            }
        }
        // Glow sits behind the element and is not affected by its own opacity layer.
        if let Some((color, blur, glow_opacity)) = fx_ref.and_then(|f| f.glow) {
            let (radius, ellipse) = match &el.kind {
                Kind::Border { radius, .. } => (*radius, false),
                Kind::Ellipse { .. } => (0.0, true),
                _ => (4.0, false),
            };
            // A see-through element gets a soft halo outside plus a light
            // wash of the colour inside, never a solid band.
            let see_through = match &el.kind {
                Kind::Border { bg: Paint::Solid(c), .. } => c.a < 0x80,
                Kind::Border { bg: Paint::None, .. } => true,
                _ => false,
            };
            self.glow(bounds, radius, ellipse, color, blur, glow_opacity * opacity * if see_through { 0.55 } else { 1.0 }, see_through);

        }
        let layered = opacity < 0.999;
        if layered {
            unsafe {
                let params = D2D1_LAYER_PARAMETERS {
                    contentBounds: D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 },
                    geometricMask: std::mem::ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 },
                    opacity,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS_NONE,
                };
                self.target.PushLayer(&params, None);
            }
        }
        match &el.kind {
            Kind::Border { bg, stroke, thickness, radius } => {
                let mut hot_bg = None;
                let mut hot_stroke = None;
                if let Some(h) = &el.hover && (feedback.hover > 0.0 || depth > 0.0) {
                    hot_bg = overlay(bg, &h.bg, feedback.hover);
                    if let Some(pressed) = overlay(hot_bg.as_ref().unwrap_or(bg), &h.pressed_bg, depth) {
                        hot_bg = Some(pressed);
                    }
                    hot_stroke = overlay(stroke, &h.stroke, feedback.hover);
                }
                let bg = hot_bg.as_ref().unwrap_or(bg);
                let stroke = hot_stroke.as_ref().unwrap_or(stroke);
                let t = *thickness;
                let inner_radius = (super::shape::radius(rect, *radius) - t / 2.0).max(0.0);
                if let Finish::Shell { shadow, intensity, .. } = el.finish
                    && shadow > 0 && intensity > 0 {
                    self.elevation(rect, *radius, intensity, shadow == 2);
                }
                if let Finish::Switch { on, enabled } = el.finish {
                    self.switch_face(el, on, enabled, feedback);
                } else {
                    if let (Finish::Shell { dark, .. }, Paint::Solid(color)) = (el.finish, bg) {
                        self.shell_face(rect, *radius, *color, dark);
                    } else if let Some(brush) = self.paint_brush(bg, rect) {
                        self.fill_round(rect, *radius, &brush);
                    }
                    self.finish_border(el, *radius, feedback);
                    if let Some((color, _, energy)) = fx_ref.and_then(|f| f.glow) {
                        self.signal(rect, *radius, color, energy, matches!(el.finish, Finish::Gauge { .. } | Finish::Row(_)));
                    }
                    for child in &el.children { self.draw(child, gfx, state); }
                }
                if t > 0.0 && let Some(brush) = self.paint_brush(stroke, rect) {
                    self.stroke_round(rect.deflate(super::layout::Th::all(t / 2.0)), inner_radius, &brush, t);
                }
                if let Some((stops, offset, ft)) = fx_ref.and_then(|f| f.flow.as_ref()) {
                    let x0 = rect.x + rect.w * offset;
                    if let Some(brush) = self.linear(stops, (x0, rect.y), (x0 + rect.w, rect.y + rect.h.min(52.0))) {
                        // Concentric strokes put a soft shoulder behind the specular line.
                        for (width, opacity) in [(ft * 3.6, 0.056), (ft * 2.0, 0.14), (*ft, 1.0)] {
                            unsafe { brush.SetOpacity(opacity); }
                            self.stroke_round(rect.deflate(super::layout::Th::all(width * 0.5)), (radius - width * 0.5).max(0.0), &brush, width);
                        }
                    }
                }
            }
            Kind::Text { color, layout, .. } => {
                if let (Some((layout, _)), Some(brush)) = (layout, self.paint_brush(color, rect)) {
                    unsafe {
                        self.target.DrawTextLayout(
                            Vector2 { X: rect.x, Y: rect.y },
                            layout,
                            &brush,
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                    }
                }
                for child in &el.children {
                    self.draw(child, gfx, state);
                }
            }
            Kind::Ellipse { fill, stroke, thickness } => {
                let e = D2D1_ELLIPSE { point: Vector2 { X: rect.cx(), Y: rect.cy() }, radiusX: rect.w / 2.0, radiusY: rect.h / 2.0 };
                unsafe {
                    if let (Finish::Lamp, Paint::Solid(c)) = (el.finish, fill) {
                        self.lamp(rect, *c);
                    } else if let Some(brush) = self.paint_brush(fill, rect) {
                        self.target.FillEllipse(&e, &brush);
                    }
                    if *thickness > 0.0
                        && let Some(brush) = self.paint_brush(stroke, rect)
                    {
                        let inset = D2D1_ELLIPSE { radiusX: e.radiusX - thickness / 2.0, radiusY: e.radiusY - thickness / 2.0, ..e };
                        self.target.DrawEllipse(&inset, &brush, *thickness, None);
                    }
                }
            }
            Kind::Bar { fraction, track, fill } => {
                let radius = rect.h / 2.0;
                if let Some(brush) = self.paint_brush(track, rect) {
                    self.fill_round(rect, radius, &brush);
                }
                if *fraction > 0.0 {
                    let filled = Rect { w: (rect.w * fraction).max(rect.h), ..rect };
                    if let Some(brush) = self.paint_brush(fill, filled) {
                        self.fill_round(filled, radius, &brush);
                    }
                }
            }
            Kind::Spark { values, stroke, area } => self.spark(rect, values, stroke, area),
            Kind::Icon { data, stroke, fill, thickness, fit } => {
                self.icon(gfx, data, stroke, fill, *thickness, *fit, rect);
            }
            Kind::Custom { custom } => {
                // Keep overscroll clipped vertically, but allow light to extend
                // a few DIPs into the shell padding beside the action keys.
                let list = matches!(el.finish, Finish::ListViewport);
                let clip = if list { rect.deflate(super::layout::Th::new(-7.0, 0.0, -7.0, 0.0)) } else { rect };
                unsafe {
                    self.target.PushAxisAlignedClip(&rect_f(clip), D2D1_ANTIALIAS_MODE_ALIASED);
                }
                (state.custom)(self, *custom, rect);
                for child in &el.children {
                    if list && child.width_scope {
                        for row in &child.children {
                            if row.rect.y >= clip.y + clip.h { break; }
                            if row.rect.y + row.rect.h > clip.y { self.draw(row, gfx, state); }
                        }
                    } else {
                        self.draw(child, gfx, state);
                    }
                }
                unsafe {
                    self.target.PopAxisAlignedClip();
                }
            }
            _ => {
                if matches!(el.finish, Finish::Navigation(_)) {
                    self.finish_border(el, 0.0, feedback);
                }
                for child in &el.children {
                    self.draw(child, gfx, state);
                }
            }
        }
        unsafe {
            if layered {
                self.target.PopLayer();
            }
            self.target.SetTransform(&old_transform);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn icon(&mut self, gfx: &Gfx, data: &str, stroke: &Paint, fill: &Paint, thickness: f32, fit: IconFit, rect: Rect) {
        let Some(geometry) = gfx.geometry(data) else { return };
        let style = self.round_style(gfx);
        unsafe {
            let Ok(bounds) = geometry.GetBounds(None) else { return };
            let half = thickness / 2.0;
            let (scale, ox, oy) = match fit {
                IconFit::Viewbox => {
                    // Path desired size = stroked bounds measured from the origin.
                    let right = (bounds.right + half).max(0.001);
                    let bottom = (bounds.bottom + half).max(0.001);
                    let s = (rect.w / right).min(rect.h / bottom);
                    (s, rect.x + (rect.w - right * s) / 2.0, rect.y + (rect.h - bottom * s) / 2.0)
                }
                IconFit::Uniform => {
                    let bw = (bounds.right - bounds.left).max(0.001);
                    let bh = (bounds.bottom - bounds.top).max(0.001);
                    let s = ((rect.w - thickness) / bw).min((rect.h - thickness) / bh).max(0.001);
                    (
                        s,
                        rect.x + (rect.w - bw * s) / 2.0 - bounds.left * s,
                        rect.y + (rect.h - bh * s) / 2.0 - bounds.top * s,
                    )
                }
            };
            let mut old = Matrix3x2::default();
            self.target.GetTransform(&mut old);
            let m = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: ox, M32: oy };
            self.target.SetTransform(&mul(&m, &old));
            if let Some(brush) = self.paint_brush(fill, rect) {
                self.target.FillGeometry(&geometry, &brush, None);
            }
            if thickness > 0.0
                && let Some(brush) = self.paint_brush(stroke, rect)
            {
                // In a Viewbox the pen scales with the geometry; a stretched
                // Path keeps its pen width in device units.
                let width = match fit {
                    IconFit::Viewbox => thickness,
                    IconFit::Uniform => thickness / scale,
                };
                self.target.DrawGeometry(&geometry, &brush, width, style.as_ref());
            }
            self.target.SetTransform(&old);
        }
    }
}

pub fn mul(a: &Matrix3x2, b: &Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}
