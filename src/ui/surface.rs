//! A per-pixel-alpha layered window rendered by Direct2D in software into a
//! DIB section, then composited with `UpdateLayeredWindow`. Transparent
//! pixels are click-through, exactly like the old AllowsTransparency windows.

use super::gfx::Gfx;
use super::layout::{Ctx, El, layout_root};
use super::paint::{DrawState, Painter};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR};

pub struct Surface {
    pub hwnd: HWND,
    mem_dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    px: (i32, i32),
    buffer_size: (i32, i32),
    target: ID2D1DCRenderTarget,
    pub painter: Painter,
    pub animate: bool,
    pub scale: f32,
    pub root: Option<El>,
    /// Content size in DIPs from the last layout.
    pub size: (f32, f32),
    /// Window position in physical pixels.
    pub pos: (i32, i32),
    pub alpha: u8,
    pub visible: bool,
    /// Extra render scale on top of the monitor DPI (main bubble fit-to-box).
    pub zoom: f32,
    compact: Option<bool>,
    transition: Option<super::morph::Transition>,
    visual_pos: (i32, i32),
    content_origin: (f32, f32),
    arrival: Option<(std::time::Instant, f32)>,
}

impl Surface {
    pub fn create(gfx: &Gfx, class: PCWSTR, title: &str, ex_style: WINDOW_EX_STYLE, owner: Option<HWND>) -> Option<Surface> {
        unsafe {
            let hwnd = CreateWindowExW(
                ex_style | WS_EX_LAYERED,
                class,
                &windows::core::HSTRING::from(title),
                WS_POPUP,
                0,
                0,
                1,
                1,
                owner,
                None,
                None,
                None,
            )
            .ok()?;
            let screen = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let target = gfx.create_dc_target().ok()?;
            let painter = Painter::new(target.cast().ok()?);
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            if super::window_layer::install(hwnd, ex_style.contains(WS_EX_TOPMOST)).is_err() {
                let _ = DeleteDC(mem_dc);
                let _ = DestroyWindow(hwnd);
                return None;
            }
            Some(Surface {
                hwnd,
                mem_dc,
                dib: HBITMAP::default(),
                old: HGDIOBJ::default(),
                px: (0, 0),
                buffer_size: (0, 0),
                target,
                painter,
                animate: false,
                scale,
                root: None,
                size: (0.0, 0.0),
                pos: (0, 0),
                alpha: 255,
                visible: false,
                zoom: 1.0,
                compact: None,
                transition: None,
                visual_pos: (0, 0),
                content_origin: (0.0, 0.0),
                arrival: None,
            })
        }
    }

    pub fn refresh_dpi(&mut self) -> bool {
        let scale = unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 / 96.0 } * self.zoom;
        let changed = (scale - self.scale).abs() > 0.001;
        self.scale = scale;
        changed
    }

    /// Measures and arranges `root` sized to content (bounded by `max`).
    pub fn set_root(&mut self, gfx: &Gfx, mut root: El, max: (f32, f32)) {
        let ctx = Ctx { gfx, scale: self.scale };
        self.size = layout_root(&mut root, max, &ctx);
        self.root = Some(root);
    }

    pub fn set_root_quiet(&mut self, gfx: &Gfx, root: El, max: (f32, f32), compact: bool, animated: bool) {
        use super::morph::{self, Frame, Transition};
        self.animate = animated;
        let changed = self.compact.replace(compact).is_some_and(|old| old != compact);
        if !animated { self.transition = None; }
        let reveal = if !changed && animated && self.visible {
            self.root.as_ref().and_then(|old| super::disclosure::change(old, &root, self.transition.as_ref()))
        } else { None };
        if (changed || reveal.is_some()) && animated && self.visible {
            let old_frame = Frame { size: self.size, pos: (self.pos.0 as f32, self.pos.1 as f32) };
            if let Some(old) = self.root.take() {
                let (from, from_radius, old, scene_frame, old_alpha) = match self.transition.take() {
                    Some(previous) => {
                        // Reverse from the last displayed frame, even if
                        // painting stalled or the layout changed in between.
                        let t = previous.progress;
                        let from = previous.visible;
                        let r = previous.from_radius + (morph::radius(&old) - previous.from_radius) * morph::ease(t);
                        let (a, b) = morph::weights(t, previous.old_frame.size.0 < old_frame.size.0);
                        if reveal.is_some() || previous.reveal.is_some() {
                            (from, r, old, old_frame, 1.0)
                        } else if a * previous.old_alpha > b {
                            (from, r, previous.old, previous.old_frame, a * previous.old_alpha)
                        } else { (from, r, old, old_frame, b) }
                    }
                    None => (old_frame, morph::radius(&old), old, old_frame, 1.0),
                };
                self.transition = Some(Transition {
                    old, old_frame: scene_frame, from, from_radius, old_alpha,
                    started: None, visible: from, progress: 0.0,
                    duration: reveal.map(|r| r.duration()).unwrap_or(if compact { 280.0 } else { 320.0 }),
                    reveal,
                });
            }
        }
        self.set_root(gfx, root, max);
    }

    pub fn transitioning(&self) -> bool { self.transition.is_some() || self.painter.motion.moving() }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<(u32, Option<String>, bool, super::layout::Rect)> {
        let root = self.root.as_ref()?;
        if let Some(t) = &self.transition {
            if t.reveal.is_some() {
                return super::disclosure::hit(t, root, x - self.content_origin.0, y - self.content_origin.1);
            }
            // Ignore invisible controls while the quiet indicator morphs.
            if t.progress < 0.65 { return None; }
        }
        super::layout::hit(root, x, y)
    }

    /// Lays out `root` into a fixed DIP size (resizable windows).
    pub fn set_root_fixed(&mut self, gfx: &Gfx, mut root: El, size: (f32, f32)) {
        let ctx = Ctx { gfx, scale: self.scale };
        super::layout::measure(&mut root, size, &ctx);
        super::layout::arrange(&mut root, super::layout::Rect { x: 0.0, y: 0.0, w: size.0, h: size.1 }, &ctx);
        self.size = size;
        self.root = Some(root);
    }

    /// Monitor scale without the zoom (screen DIPs).
    pub fn dpi(&self) -> f32 {
        self.scale / self.zoom.max(0.01)
    }

    pub fn px_size(&self) -> (i32, i32) {
        ((self.size.0 * self.scale).ceil().max(1.0) as i32, (self.size.1 * self.scale).ceil().max(1.0) as i32)
    }

    fn ensure_buffer(&mut self, w: i32, h: i32) -> bool {
        // BindDC can draw a subrectangle of a larger DIB. Allocate once at
        // the larger endpoint, then shrink on settle instead of every frame.
        let capacity = if let Some(t) = &self.transition {
            let end = self.px_size();
            (w.max(end.0).max((t.from.size.0 * self.scale).ceil() as i32),
             h.max(end.1).max((t.from.size.1 * self.scale).ceil() as i32))
        } else { (w, h) };
        if !self.dib.is_invalid() && (self.buffer_size == capacity ||
            (self.transition.is_some() && self.buffer_size.0 >= capacity.0 && self.buffer_size.1 >= capacity.1)) {
            self.px = (w, h);
            return true;
        }
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: capacity.0,
                    biHeight: -capacity.1,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(Some(self.mem_dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return false };
            let previous = SelectObject(self.mem_dc, dib.into());
            if self.dib.is_invalid() {
                self.old = previous;
            } else {
                let _ = DeleteObject(self.dib.into());
            }
            self.dib = dib;
            self.buffer_size = capacity;
            self.px = (w, h);
        }
        true
    }

    /// Renders the current root and composites it at `pos` (physical pixels).
    pub fn render(&mut self, gfx: &Gfx, state: &DrawState) {
        self.render_at(gfx, state, std::time::Instant::now());
    }

    fn render_at(&mut self, gfx: &Gfx, state: &DrawState, now: std::time::Instant) {
        self.painter.motion.begin(now, self.animate);
        let Some(root) = self.root.take() else { return };
        let target = super::morph::Frame { size: self.size, pos: (self.pos.0 as f32, self.pos.1 as f32) };
        let frame = self.transition.as_mut().map(|t| t.advance(target, now)).unwrap_or(target);
        if self.transition.as_ref().is_some_and(|t| t.progress >= 1.0) { self.transition = None; }
        let mut left = frame.pos.0.round() as i32;
        let mut top = frame.pos.1.round() as i32;
        let mut w = (frame.size.0 * self.scale).ceil().max(1.0) as i32;
        let mut h = (frame.size.1 * self.scale).ceil().max(1.0) as i32;
        self.content_origin = (0.0, 0.0);
        if let Some(t) = &self.transition && t.reveal.is_some() {
            // A right/bottom anchored window used to move its client origin
            // between pointer-down and release. Keep the origin fixed on each
            // moving axis and animate the transparent DIB contents instead.
            // Bound it to a size change, never a move between monitors.
            let axis = |before: f32, after: f32, extent: f32, dest: f32, pos: &mut i32, size: &mut i32| {
                if before == after || (before - after).abs() > (extent - dest).abs() * self.scale + 2.0 {
                    return 0.0;
                }
                let lo = before.min(after).round() as i32;
                let hi = (before + (extent * self.scale).ceil()).max(after + (dest * self.scale).ceil()).round() as i32;
                let offset = *pos - lo;
                if offset < 0 || offset + *size > hi - lo + 1 { return 0.0; }
                *pos = lo;
                *size = hi - lo;
                offset as f32 / self.scale
            };
            let old = t.old_frame;
            self.content_origin.0 = axis(old.pos.0, target.pos.0, old.size.0, target.size.0, &mut left, &mut w);
            self.content_origin.1 = axis(old.pos.1, target.pos.1, old.size.1, target.size.1, &mut top, &mut h);
        }
        self.visual_pos = (left, top);
        if !self.ensure_buffer(w, h) {
            self.root = Some(root);
            return;
        }
        unsafe {
            let rect = RECT { left: 0, top: 0, right: w, bottom: h };
            let bound = self.target.BindDC(self.mem_dc, &rect);
            if let Err(error) = &bound {
                crate::util::log::write(format!("BindDC failed: {error}"));
            }
            if bound.is_ok() {
                self.target.SetDpi(96.0 * self.scale, 96.0 * self.scale);
                self.target.BeginDraw();
                self.target.Clear(Some(&super::color::Color::argb(0, 0, 0, 0).d2d(1.0)));
                if let Some(t) = &self.transition && t.reveal.is_some() {
                    let identity = windows_numerics::Matrix3x2::identity();
                    self.target.SetTransform(&windows_numerics::Matrix3x2 {
                        M31: self.content_origin.0, M32: self.content_origin.1, ..identity
                    });
                    if !super::disclosure::draw(&mut self.painter, gfx, t, &root, state) {
                        self.painter.draw(&root, gfx, state);
                    }
                    self.target.SetTransform(&identity);
                } else if let Some(t) = &self.transition {
                    let offset = |pos: (f32, f32)| ((pos.0 - frame.pos.0) / self.scale, (pos.1 - frame.pos.1) / self.scale);
                    super::morph::draw(&mut self.painter, gfx, &t.old, &root, frame.size, offset(t.old_frame.pos), offset(target.pos), t.progress, t.from_radius, t.old_alpha, state);
                } else { self.painter.draw(&root, gfx, state); }
                if let Err(error) = self.target.EndDraw(None, None) {
                    crate::util::log::write(format!("EndDraw failed: {error}"));
                    // Device loss cannot happen for a software target, but a
                    // failed frame must not leave stale cached resources.
                    self.painter.reset_caches();
                }
            }
        }
        self.root = Some(root);
        self.present();
    }

    /// Compose a newly opened window from the existing DIB. This path does
    /// not rerun text layout or redraw the scene as the window settles.
    pub fn arrive(&mut self, travel: f32) {
        self.arrival = self.animate.then(|| (std::time::Instant::now(), travel));
    }

    pub fn arriving(&self) -> bool { self.arrival.is_some() }

    pub fn advance_arrival(&mut self) {
        if self.arriving() { self.present(); }
    }

    pub fn present(&mut self) {
        let (w, h) = self.px;
        let (mut x, mut y) = self.pos;
        let mut opacity = self.alpha;
        if self.transition.is_some() {
            (x, y) = self.visual_pos;
            self.arrival = None;
        } else if let Some((start, travel)) = self.arrival {
            let t = start.elapsed().as_secs_f32() / if travel == 0.0 { 0.145 } else { 0.225 };
            if !self.animate || t >= 1.0 {
                self.arrival = None;
            } else {
                let remaining = 1.0 - super::morph::ease(t);
                y += (self.scale * travel * remaining).round() as i32;
                opacity = (opacity as f32 * (1.0 - 0.72 * remaining)).round() as u8;
            }
        }
        unsafe {
            let screen = GetDC(None);
            let pos = POINT { x, y };
            let size = SIZE { cx: w, cy: h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: opacity, AlphaFormat: AC_SRC_ALPHA as u8 };
            if let Err(error) = UpdateLayeredWindow(self.hwnd, Some(screen), Some(&pos), Some(&size), Some(self.mem_dc), Some(&src), Default::default(), Some(&blend), ULW_ALPHA) {
                crate::util::log::write(format!("UpdateLayeredWindow failed: {error} size={w}x{h}"));
            }
            ReleaseDC(None, screen);
        }
    }

    pub fn show(&mut self, activate: bool) {
        if !self.visible {
            self.visible = super::window_layer::show(self.hwnd, activate);
        }
    }

    pub fn hide(&mut self) {
        self.painter.motion.clear();
        self.arrival = None;
        self.transition = None;
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }

    pub fn set_topmost(&self, topmost: bool) {
        super::window_layer::set(self.hwnd, topmost);
    }

    pub fn raise(&self) {
        super::window_layer::raise(self.hwnd);
    }

    pub fn set_ex_style_flag(&self, flag: WINDOW_EX_STYLE, on: bool) {
        unsafe {
            let current = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            let next = if on { current | flag.0 } else { current & !flag.0 };
            if next != current {
                SetWindowLongW(self.hwnd, GWL_EXSTYLE, next as i32);
            }
        }
    }

    /// Physical-pixel point to DIP coordinates inside the window.
    pub fn to_dip(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.dib.is_invalid() {
                SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(self.dib.into());
            }
            let _ = DeleteDC(self.mem_dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{color::Color, hud, layout::{Paint, Th}};
    use windows::core::w;
    use windows::Win32::System::Com::*;

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: windows::Win32::Foundation::WPARAM, lp: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    #[test]
    fn disclosure_keeps_the_anchor_toggle_and_back_buffer_during_a_reversal() {
        use crate::config::{self, Settings};
        use crate::ui::{layout, preview};
        use std::time::{Duration, Instant};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("AgentMonitorHUD.DisclosureTest"), ..Default::default() });
        }
        let gfx = Gfx::new().unwrap();
        let loc = crate::locale::Catalog::load(std::path::Path::new("nonexistent-preview-locales"));
        let settings = Settings::from(&config::defaults());
        let ctx = hud::Ctx { s: &settings, loc: &loc.zh, sloc: &loc.zh, zh: &loc.zh, en: &loc.en, now: 1000, image_available: false };
        let tasks: Vec<_> = (1..=4).map(|i| preview::synthetic(i, 1000)).collect();
        let view = crate::engine::View { display: tasks[0].snapshot.clone(), tasks, overall_status:"active", ..Default::default() };
        let scene = |list_visible| hud::build_main(&ctx, &hud::MainModel {
            view: &view, detached: &Default::default(), list_visible, quiet: false, overall: "active", show_grip: false, spread: (0.0, 0.0)
        }, &mut Default::default());
        let state = DrawState { hovered: 0, pressed: 0, fx: &|_| None, custom: &|_, _, _| {} };
        let start = Instant::now();
        for dpi in [1.0, 1.5, 2.0] {
            let mut win = Surface::create(&gfx, w!("AgentMonitorHUD.DisclosureTest"), "", WS_EX_TOOLWINDOW, None).unwrap();
            win.scale = dpi;
            let set = |win: &mut Surface, open, animate| {
                win.set_root_quiet(&gfx, scene(open), (1250.0, 600.0), false, animate);
                let size = win.px_size();
                win.pos = (2400 - size.0, 1300 - size.1);
            };
            set(&mut win, false, true);
            win.render_at(&gfx, &state, start);
            let small = win.px;
            win.visible = true; // Hidden test HWND, with transitions enabled.
            set(&mut win, true, true);
            win.render_at(&gfx, &state, start);
            let dib = win.dib;
            win.render_at(&gfx, &state, start + Duration::from_millis(72));
            assert_eq!(win.dib, dib);
            let middle = win.px;
            let drawn = win.transition.as_ref().unwrap().visible;
            assert!(drawn.size.1 * dpi > small.1 as f32 && drawn.size.1 < win.size.1);
            // Hiding the task count can make a short list narrower than
            // the summary. The window uses the enclosing rectangle either way.
            let expected = (2400 - win.px_size().0.max(small.0), 1300 - win.px_size().1.max(small.1));
            assert_eq!(win.visual_pos, expected, "stable client origin on expansion");
            assert!((win.visual_pos.0 + middle.0 - 2400).abs() <= 1);
            assert!((win.visual_pos.1 + middle.1 - 1300).abs() <= 1);
            let target = layout::find(win.root.as_ref().unwrap(), hud::ID_TOGGLE).unwrap().rect;
            let x = target.cx() + (middle.0 - win.px_size().0) as f32 / dpi;
            assert_eq!(win.hit(x, target.cy() + win.content_origin.1).unwrap().0, hud::ID_TOGGLE);
            set(&mut win, false, true);
            win.render_at(&gfx, &state, start + Duration::from_secs(1));
            assert_eq!(win.px, middle);
            assert_eq!(win.transition.as_ref().unwrap().visible.size, drawn.size);
            win.render_at(&gfx, &state, start + Duration::from_secs(2));
            assert_eq!(win.px, small);
            assert_eq!(win.buffer_size, small);
            assert!(!win.transitioning());
            set(&mut win, true, false);
            win.render_at(&gfx, &state, start + Duration::from_secs(3));
            assert!(!win.transitioning());
            let action = layout::find(win.root.as_ref().unwrap(), hud::ROW_BASE + hud::ROW_ACTION).unwrap().rect;
            assert_eq!(win.hit(action.cx(), action.cy()).unwrap().0, hud::ROW_BASE + hud::ROW_ACTION);
        }
    }

    #[test]
    fn quiet_transition_renders_resizes_and_reverses_in_a_hidden_window() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("AgentMonitorHUD.QuietMotionTest"), ..Default::default() });
        }
        let gfx = Gfx::new().unwrap();
        let mut surface = Surface::create(&gfx, w!("AgentMonitorHUD.QuietMotionTest"), "", WS_EX_TOOLWINDOW, None).unwrap();
        let scene = |compact| {
            let content = if compact { El::ellipse(Paint::Solid(Color::argb(255, 142, 142, 147)), 6.0) }
                else { El::text("Stable text size", hud::font(hud::UI_FAMILY, 14.0, 500), Paint::Solid(Color::argb(255, 255, 255, 255))).w(440.0).h(90.0) };
            El::panel().child(El::panel().m(Th::all(18.0)).child(El::border(Paint::Solid(Color::argb(255, 25, 25, 30)), Paint::None, 0.0, if compact { 10.0 } else { 22.0 }).p(Th::new(12.0, 7.0, 12.0, 7.0)).child(content)))
        };
        let fx = |_: u64| None;
        let custom = |_: &mut Painter, _: u32, _: crate::ui::layout::Rect| {};
        let state = DrawState { hovered: 0, pressed: 0, fx: &fx, custom: &custom };
        surface.set_root_quiet(&gfx, scene(false), (1000.0, 400.0), false, true);
        surface.render(&gfx, &state);
        let expanded = surface.px;
        // Keep the HWND hidden; this flag only enables the renderer's transition.
        surface.visible = true;
        surface.set_root_quiet(&gfx, scene(true), (1000.0, 400.0), true, true);
        let start = std::time::Instant::now();
        surface.render_at(&gfx, &state, start);
        surface.render_at(&gfx, &state, start + std::time::Duration::from_millis(100));
        let middle = surface.px;
        assert!(middle.0 < expanded.0 && middle.0 > surface.px_size().0);
        assert_ne!(unsafe { GetPixel(surface.mem_dc, middle.0 / 2, middle.1 / 2) }.0, 0, "nested bubble shells must paint during the transition");
        surface.set_root_quiet(&gfx, scene(false), (1000.0, 400.0), false, true);
        // Simulate a stalled UI queue before the first reversed frame.
        surface.render_at(&gfx, &state, start + std::time::Duration::from_secs(1));
        assert_eq!(surface.px, middle, "reversal must continue from the displayed frame");
        surface.render_at(&gfx, &state, start + std::time::Duration::from_secs(2));
        assert!(!surface.transitioning());
        assert_eq!(surface.px, expanded);
    }
}
