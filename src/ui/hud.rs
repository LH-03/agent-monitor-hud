//! Element trees for the main HUD, task bubbles and the agent notice card.
//! Layout styles control the main header; task-list spacing is independent
//! of content detail and scales with typography across all list styles.

use super::color::{Color, color_or};
use super::finish::Finish;
use super::gfx::FontKey;
use super::layout::{Align, El, HoverStyle, IconFit, Kind, Len, Paint, Th};
use super::style::{self, Role, solid, with_alpha, tint};
use crate::config::Settings;
use crate::engine::{Source, TaskView, View};
use crate::format;
use crate::locale::{Locale, status_key};
use crate::util::time;
use std::collections::{HashMap, HashSet};

pub const UI_FAMILY: &str = "Segoe UI Variable Text, Microsoft YaHei UI";
pub const MAIN_INSET: f32 = 18.0;
pub const BUBBLE_INSET: f32 = 16.0;

pub const DETACH: &str = "M1.5,4.5 L1.5,10.5 L7.5,10.5 M5.2,1.5 L10.5,1.5 L10.5,6.8 M10.2,1.8 L4.5,7.5";
pub const MERGE: &str = "M1.5,1.5 L10.5,1.5 L10.5,10.5 L1.5,10.5 Z M9.1,2.9 L4.1,7.9 M4.1,4.8 L4.1,7.9 L7.2,7.9";
pub const DISMISS: &str = "M2.5,2.5 L9.5,9.5 M9.5,2.5 L2.5,9.5";
const RESIZE_GRIP: &str = "M4,13 L13,4 M8,13 L13,8";
/// Official VS Code silhouette from the locally installed application.
pub const ICON_VSCODE: &str = include_str!("../../resources/icons/vscode.path");
pub const ICON_DEEPSEEK: &str = "M1.4,2.1 L12.6,2.1 Q13,2.1 13,2.5 L13,11.5 Q13,11.9 12.6,11.9 L1.4,11.9 Q1,11.9 1,11.5 L1,2.5 Q1,2.1 1.4,2.1 Z M2.8,8.4 C4.1,5.7 5.55,10.4 7.05,7.65 C8.15,5.65 9.3,7.25 11.2,5.75";
pub const ICON_CLI: &str = "M1.4,2.1 L12.6,2.1 Q13,2.1 13,2.5 L13,11.5 Q13,11.9 12.6,11.9 L1.4,11.9 Q1,11.9 1,11.5 L1,2.5 Q1,2.1 1.4,2.1 Z M3,5.15 L5.85,7.15 L3,9.15 M7.15,9.15 L10.65,9.15";
/// Official DeepSeek whale shared by Harness identity and balance groups.
pub const ICON_DSH: &str = include_str!("../../resources/icons/deepseek.path");
pub const ICON_ANTIGRAVITY: &str = include_str!("../../resources/icons/antigravity.path");
pub const ANTIGRAVITY_COLOR: &str = "#FF7A9CFF";
pub const DSH_COLOR: &str = "#FF4D6BFE";
pub const CODEX_DESKTOP_COLOR: &str = "#FFFFFFFF";
pub const CODEX_CLI_COLOR: &str = "#FF0A84FF";
pub const DARK_SOURCE_BADGE: &str = "#FF2C2F35";

// Element ids (hit testing). Row actions are encoded as ROW_BASE + index*8 + action.
pub const ID_SHELL: u32 = 1;
pub const ID_TOGGLE: u32 = 2;
pub const ID_BUBBLE_SHELL: u32 = 10;
pub const ID_BUBBLE_MERGE: u32 = 11;
pub const ID_BUBBLE_DISMISS: u32 = 12;
pub const ID_BUBBLE_RESIZE: u32 = 13;
pub const ID_MAIN_RESIZE: u32 = 14;
pub const ID_NOTICE_CARD: u32 = 20;
pub const ID_NOTICE_CLOSE: u32 = 21;
pub const ROW_BASE: u32 = 1000;
pub const ROW_SURFACE: u32 = 0;
pub const ROW_ACTION: u32 = 1;
pub const ROW_DISMISS: u32 = 2;

pub fn fx_key(text: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h.max(1)
}

pub fn font(family: &str, size: f64, weight: u16) -> FontKey {
    FontKey { family: family.to_string(), size_x100: (size * 100.0).round() as u32, weight, wrap: false, trim: false, center: false }
}

fn font_trim(family: &str, size: f64, weight: u16) -> FontKey {
    FontKey { trim: true, ..font(family, size, weight) }
}

fn font_wrap(family: &str, size: f64, weight: u16) -> FontKey {
    FontKey { wrap: true, ..font(family, size, weight) }
}

pub struct Ctx<'a> {
    pub s: &'a Settings,
    /// HUD text (may be the symbols locale).
    pub loc: &'a Locale,
    /// Settings/tooltips text (English when the HUD shows symbols).
    pub sloc: &'a Locale,
    pub zh: &'a Locale,
    pub en: &'a Locale,
    pub now: i64,
    pub image_available: bool,
}

pub fn source_label(t: &TaskView, loc: &Locale) -> String {
    match t.client {
        "vscode" => loc.get("sourceVsCode").into(),
        "desktop" => loc.get("sourceDesktop").into(),
        "dsh-desktop" => loc.get("sourceDsh").into(),
        "antigravity-desktop" => loc.get("sourceAntigravity").into(),
        _ if t.client == "cli" || t.profile == crate::engine::codex::DEEPSEEK_PROFILE => {
            if t.provider.eq_ignore_ascii_case("deepseek") || t.profile == crate::engine::codex::DEEPSEEK_PROFILE {
                loc.get("sourceCliDeepSeek").into()
            } else if t.provider.trim().is_empty() || t.provider.eq_ignore_ascii_case("openai") {
                loc.get("sourceCliOpenAI").into()
            } else {
                format!("{} · {}", loc.get("sourceCli"), t.provider.trim().chars().take(18).collect::<String>())
            }
        }
        _ => loc.get("sourceUnknown").into(),
    }
}

pub fn source_color(t: &TaskView, s: &Settings) -> String {
    match t.client {
        "vscode" => "#FF007ACC".into(),
        "desktop" => CODEX_DESKTOP_COLOR.into(),
        "dsh-desktop" => DSH_COLOR.into(),
        "antigravity-desktop" => ANTIGRAVITY_COLOR.into(),
        _ if t.provider.eq_ignore_ascii_case("deepseek") || t.profile == crate::engine::codex::DEEPSEEK_PROFILE => CODEX_CLI_COLOR.into(),
        "cli" => CODEX_CLI_COLOR.into(),
        _ => s.muted.clone(),
    }
}

pub fn source_geometry(t: &TaskView) -> &'static str {
    match t.client {
        "vscode" => ICON_VSCODE,
        "desktop" => ICON_CODEX,
        "dsh-desktop" => ICON_DSH,
        "antigravity-desktop" => ICON_ANTIGRAVITY,
        _ if t.provider.eq_ignore_ascii_case("deepseek") || t.profile == crate::engine::codex::DEEPSEEK_PROFILE => ICON_DEEPSEEK,
        _ => ICON_CLI,
    }
}

fn source_badge_background(t: &TaskView, s: &Settings, alpha: u8) -> Paint {
    if t.client == "desktop" {
        solid(DARK_SOURCE_BADGE, DARK_SOURCE_BADGE, Role::Decoration, s, t.status, false)
    } else {
        tint(s, &source_color(t, s), "#FF64748B", alpha)
    }
}

pub fn is_filled_brand(icon: &str) -> bool { icon.starts_with("F1 ") || icon.starts_with("F0 ") }

fn source_icon(t: &TaskView, s: &Settings, status: &str, attention: bool, w: f32) -> El {
    let color = source_color(t, s);
    let stroke = solid(&color, "#FF64748B", Role::Primary, s, status, attention);
    let brand = is_filled_brand(source_geometry(t));
    El::icon(
        source_geometry(t),
        if brand { Paint::None } else { stroke.clone() },
        if brand { stroke } else { Paint::None },
        if brand { 0.0 } else { 1.45 },
        if brand { IconFit::Uniform } else { IconFit::Viewbox },
        w,
        w,
    )
}

pub fn project_name(t: &TaskView, loc: &Locale) -> String {
    if t.workspace.trim().is_empty() { loc.get("unnamedWorkspace").into() } else { t.workspace.clone() }
}

pub fn display_name(t: &TaskView, s: &Settings, loc: &Locale, with_number: bool) -> String {
    let workspace = project_name(t, loc);
    let identity = if s.name_mode != "hidden" && !t.title.trim().is_empty() { format!("{workspace} · {}", t.title) } else { workspace };
    let name = format!("{identity} · {}", time::local_hm(t.started_at));
    if with_number { format!("#{} · {name}", t.number) } else { name }
}

pub fn can_open(t: &TaskView) -> bool {
    t.source == Source::Codex && t.client == "desktop"
}

fn material(s: &Settings, status: &str, attention: bool) -> Finish {
    let strength = style::role_opacity(Role::Background, s, status, attention);
    Finish::Shell {
        dark: style::dark(s),
        intensity: (255.0 * strength).round() as u8,
        shadow: match s.theme.shadow.as_str() { "deep" => 2, "soft" => 1, _ => 0 },
    }
}

fn ink(s: &Settings, value: &str, amount: u8) -> Color {
    color_or(value, "#FF0A84FF").with_alpha(amount)
        .scale_alpha(style::role_opacity(Role::Decoration, s, "active", false))
}

fn context_gauge(s: &Settings, task: &TaskView) -> Finish {
    let Some(snapshot) = task.snapshot.as_ref().filter(|v| v.context_window > 0) else { return Finish::None };
    let pct = snapshot.context_percent;
    let level = if s.context_alerts_active() { format::context_alert_level(pct, &s.context_thresholds) } else { 0 };
    let color = match level { 3 => QUOTA_CRIT, 2 => QUOTA_WARN, _ => &s.accent };
    Finish::Gauge { fill: ink(s, color, 214), rail: ink(s, &s.muted, 75), value: (pct * 0.01) as f32 }
}

fn icon_button_scaled(s: &Settings, id: u32, geometry: &str, color: &str, size: f32, margin: Th, tip: String) -> El {
    let k = type_scale(s);
    let dismiss = geometry == DISMISS;
    let active = if dismiss { "#FFFF605A" } else { color };
    El::border(tint(s, color, "#FF8A94A6", if dismiss { 26 } else { 35 }), Paint::None, 0.0, size * 0.365)
        .finish(Finish::Action { tint: ink(s, color, 255), dismiss })
        .w(size)
        .h(size)
        .m(margin)
        .va(Align::Center)
        .id(id)
        .hand()
        .tip(tip)
        .hover(HoverStyle {
            bg: tint(s, active, "#FF0A84FF", 66),
            stroke: Paint::None,
            pressed_bg: tint(s, active, "#FF0A84FF", 91),
            pressed_opacity: 1.0,
        })
        .child(
            El::icon(geometry, solid(color, "#FF0A84FF", Role::Primary, s, "active", false), Paint::None, 1.25 * k, IconFit::Uniform,
                if geometry == DISMISS { 11.0 * k } else { 13.0 * k }, if geometry == DISMISS { 11.0 * k } else { 13.0 * k })
                .ha(Align::Center)
                .va(Align::Center),
        )
}

struct Density {
    row_padding: f32,
    row_margin: Th,
    dot_margin: Th,
    badge_padding: Th,
    badge_margin: Th,
    badge_radius: f32,
    source_padding: Th,
    source_margin: Th,
    identity_margin: Th,
    subtitle_gap: f32,
    context_padding: Th,
    context_margin: Th,
    action_size: f32,
    action_margin: Th,
    dismiss_margin: Th,
    card_padding: Th,
    card_margin: Th,
    card_radius: f32,
    metrics_margin: Th,
    rail_margin: Th,
    rail_inner_margin: Th,
    rail_content_left: f32,
    shell_padding: Th,
    inline_padding: Th,
    metric_padding: Th,
    metric_card_padding: Th,
    metric_card_height: f32,
    item_gap: f32,
    label_gap: f32,
    separator_gap: f32,
    header_gap: f32,
    toggle_padding: f32,
    section_gap: f32,
    bubble_padding: Th,
}

fn density(name: &str) -> Density {
    let i = match name { "compact" => 0, "relaxed" => 2, _ => 1 };
    let pick = |values: [f32; 3]| values[i];
    let y = pick([0.0, 1.0, 2.0]);
    let pad = |x: [f32; 3], y: [f32; 3]| Th::new(pick(x), pick(y), pick(x), pick(y));
    Density {
        row_padding: pick([1.0, 3.0, 5.0]),
        row_margin: Th::new(0.0, y, 0.0, y),
        dot_margin: Th::new(0.0, 0.0, pick([8.0, 10.0, 12.0]), 0.0),
        badge_padding: pad([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]),
        badge_margin: Th::new(0.0, 0.0, pick([8.0, 10.0, 12.0]), 0.0),
        badge_radius: 6.0,
        source_padding: pad([4.0, 4.0, 4.0], [4.0, 4.0, 4.0]),
        source_margin: Th::new(0.0, 0.0, pick([4.0, 5.0, 6.0]), 0.0),
        identity_margin: Th::new(0.0, 0.0, pick([12.0, 14.0, 16.0]), 0.0),
        subtitle_gap: 1.0,
        context_padding: pad([6.0, 6.0, 6.0], [2.0, 2.0, 2.0]),
        context_margin: Th::new(0.0, 0.0, pick([8.0, 10.0, 12.0]), 0.0),
        action_size: pick([24.0, 26.0, 28.0]),
        action_margin: Th::new(pick([10.0, 12.0, 14.0]), 0.0, 0.0, 0.0),
        dismiss_margin: Th::new(pick([4.0, 6.0, 8.0]), 0.0, 0.0, 0.0),
        card_padding: pad([8.0, 10.0, 12.0], [4.0, 6.0, 8.0]),
        card_margin: pad([0.0, 0.0, 0.0], [2.0, 3.0, 4.0]),
        card_radius: 10.0,
        metrics_margin: Th::new(0.0, 0.0, 0.0, pick([2.0, 3.0, 4.0])),
        rail_margin: Th::new(0.0, y, 0.0, y),
        rail_inner_margin: pad([0.0, 0.0, 0.0], [2.0, 3.0, 4.0]),
        rail_content_left: pick([8.0, 10.0, 12.0]),
        shell_padding: pad([14.0, 16.0, 18.0], [8.0, 10.0, 12.0]),
        inline_padding: pad([14.0, 16.0, 18.0], [6.0, 8.0, 10.0]),
        metric_padding: pad([8.0, 10.0, 12.0], [4.0, 5.0, 6.0]),
        metric_card_padding: pad([9.0, 11.0, 13.0], [6.0, 8.0, 10.0]),
        metric_card_height: pick([44.0, 48.0, 52.0]),
        item_gap: pick([6.0, 8.0, 10.0]),
        label_gap: pick([4.0, 5.0, 6.0]),
        separator_gap: pick([6.0, 8.0, 10.0]),
        header_gap: pick([8.0, 10.0, 12.0]),
        toggle_padding: pick([7.0, 8.0, 9.0]),
        section_gap: pick([6.0, 8.0, 10.0]),
        bubble_padding: pad([14.0, 16.0, 18.0], [8.0, 10.0, 12.0]),
    }
}

fn metric_text(m: &format::Metric) -> String {
    format!("{} {}", m.label, m.value)
}

/// Derive the countdown from its deadline. Delayed frames and system resume
/// must not accumulate drift, or show 00:00 before the wake event arrives.
pub(super) fn sleep_seconds(task: &TaskView, now: i64) -> Option<i64> {
    let left = task.sleep_until?.saturating_sub(now);
    (left > 0).then(|| 1 + (left - 1) / 1000)
}

fn countdown(seconds: i64) -> String {
    let (hours, minutes, secs) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

fn task_status_text(t: &TaskView, c: &Ctx) -> String {
    let label = c.loc.get(status_key(t.status));
    if let Some(left) = sleep_seconds(t, c.now) {
        if t.status == "active" {
            format!("{} · {} {}", c.loc.get("statusWorkerActive"), c.loc.get("statusParentSleeping"), countdown(left))
        } else {
            format!("{label} {}", countdown(left))
        }
    } else {
        label.to_string()
    }
}

/// `GetTaskMetricsText`.
pub fn task_metrics_text(t: &TaskView, c: &Ctx, list: bool) -> String {
    let Some(snapshot) = &t.snapshot else {
        return if t.sleep_until.is_some() { task_status_text(t, c) } else { c.loc.get("waiting").into() };
    };
    let s = c.s;
    let mut parts = vec![task_status_text(t, c)];
    if (list || s.bubble_fields.model) && !snapshot.model.trim().is_empty() {
        parts.push(snapshot.model.clone());
    }
    if s.show_average_tps {
        parts.push(average_tps_text(t, c));
    }
    if list {
        let metrics = format::task_list_metrics(snapshot, &s.list_detail, c.loc, &s.number_format);
        parts.extend(metrics.primary.iter().map(metric_text));
        if !metrics.diagnostics.is_empty() {
            let diagnostics: Vec<String> = metrics.diagnostics.iter().map(metric_text).collect();
            return format!("{}\n{}", parts.join(" · "), diagnostics.join(" · "));
        }
    } else {
        let f = &s.bubble_fields;
        if f.call_total {
            parts.push(format!("{} {}", c.loc.get("callTotal"), format::number(snapshot.call_total, &s.number_format)));
        }
        if f.cache_hit_rate {
            parts.push(format!("{} {}", c.loc.get("cacheHitRate"), format::cache_hit_rate(snapshot.input, snapshot.cached)));
        }
        if f.task_total {
            parts.push(format!("{} {}", c.loc.get("taskTotal"), format::number(snapshot.task_total, &s.number_format)));
        }
        if f.estimated_cost {
            parts.push(format!("{} {}", c.loc.get("estimatedCost"), format::cost(snapshot.cost_usd)));
        }
        if f.updated {
            parts.push(time::local_hms(snapshot.timestamp));
        }
    }
    parts.join(" · ")
}

fn average_tps_text(t: &TaskView, c: &Ctx) -> String {
    let dsh=t.source==Source::Dsh;
    let value = if !dsh && (t.status != "active" || t.sleep_until.is_some()) { Some(0.0) } else { t.snapshot.as_ref().and_then(|s| s.average_tps) };
    let number=value.map(|v| if dsh {
        // Harness rounds to whole tokens at 10 TPS and above, otherwise one decimal.
        if v>=10.0 { format!("{}",v.round() as i64) } else { ((v*10.0).round()/10.0).to_string() }
    } else if v==0.0 { "0".into() } else { format!("{v:.1}") }).unwrap_or_else(||"--".into());
    format!("{} {number}",c.loc.get("averageTps"))
}
fn average_tps_tooltip(t: &TaskView, c: &Ctx) -> String {
    let Some(s)=&t.snapshot else { return c.sloc.get("averageTpsUnavailable").into() };
    let key=match s.average_tps_basis { "response-window"=>"averageTpsCodex", "decode"=>"averageTpsDsh", "antigravity-decode"=>"averageTpsAntigravity", _=>"averageTpsUnavailable" };
    let mut text=c.sloc.get(key).to_string();
    if s.average_tps_samples>0 {
        text.push_str(&format!(" · {}: {}",c.sloc.get("averageTpsSamples"),s.average_tps_samples));
    }
    if s.average_tps_at>0 { text.push_str(&format!(" · {}",time::local_hms(s.average_tps_at))); }
    text
}

pub fn context_tooltip(t: &TaskView, loc: &Locale) -> String {
    match &t.snapshot {
        Some(s) if s.context_window > 0 => {
            let model = if s.model.trim().is_empty() { loc.get("modelUnknown").to_string() } else { s.model.clone() };
            format!("{model} · {} {}", loc.get("contextWindow"), format::number(s.context_window, "auto"))
        }
        _ => loc.get("contextUnavailable").into(),
    }
}

fn context_text(t: &TaskView, loc: &Locale) -> String {
    match &t.snapshot {
        None => loc.get("waiting").into(),
        Some(s) => format!("{} {}", loc.get("context"), format::context_value(s)),
    }
}

// ------------------------------------------------------------------------- main

pub struct MainModel<'a> {
    pub view: &'a View,
    pub detached: &'a HashSet<String>,
    pub list_visible: bool,
    pub quiet: bool,
    pub overall: &'static str,
    /// Hovered: show the corner resize grip.
    pub show_grip: bool,
    /// Spacing looseness 0..1 (horizontal, vertical) from the corner drag.
    pub spread: (f32, f32),
}

// What full spread adds (DIPs): each side of the shell, each gap between
// items, each side vertically, and above/below each list row.
const SPREAD_SIDE: f32 = 10.0;
const SPREAD_GAP: f32 = 22.0;
const SPREAD_V: f32 = 9.0;
const SPREAD_ROW: f32 = 3.0;

/// Maps hit-test ids back to (task key, action).
pub type ActionMap = HashMap<u32, (String, u32)>;

/// Shell sizes (DIPs, without the glow inset) at no spread and at full
/// spread: the corner drag maps the pointer between the two, so the bubble
/// can only loosen up to a limit and never reflows.
pub fn spread_limits(gfx: &super::gfx::Gfx, c: &Ctx, m: &mut MainModel, dpi: f32) -> ((f32, f32), (f32, f32)) {
    let keep = m.spread;
    let mut measure = |spread: (f32, f32)| {
        m.spread = spread;
        let mut scratch = ActionMap::new();
        let mut root = build_main(c, m, &mut scratch);
        let size = super::layout::layout_root(&mut root, (f32::INFINITY, f32::INFINITY), &super::layout::Ctx { gfx, scale: dpi });
        (size.0 - MAIN_INSET * 2.0, size.1 - MAIN_INSET * 2.0)
    };
    let limits = (measure((0.0, 0.0)), measure((1.0, 1.0)));
    m.spread = keep;
    limits
}

pub fn build_main(c: &Ctx, m: &MainModel, actions: &mut ActionMap) -> El {
    let s = c.s;
    let status = m.overall;
    let attention = m.view.tasks.iter().any(|t| t.attention_until > c.now);
    let shell_padding = if m.quiet {
        if s.idle_layout == "overall" { Th::new(12.0, 7.0, 12.0, 7.0) } else { Th::new(7.0, 5.0, 7.0, 5.0) }
    } else {
        expanded_padding(s, m.spread)
    };
    let radius = if m.quiet { 10.0 } else { s.corner_radius as f32 };
    let mut shell = El::border(
        style::surface(s, status, attention, c.image_available),
        solid(&s.border, "#22FFFFFF", Role::Decoration, s, status, attention),
        s.theme.border_width as f32,
        radius,
    )
    .p(shell_padding)
    .finish(material(s, status, attention))
    .id(ID_SHELL)
    .fx(fx_key("main.shell"));
    if m.quiet {
        shell.push(quiet_panel(c, m));
    } else {
        shell.push(content_panel(c, m, status, attention, actions));
    }
    let mut root = El::panel().m(Th::all(MAIN_INSET)).child(shell);
    if m.show_grip && !m.quiet {
        root.push(
            El::panel()
                .w(16.0)
                .h(16.0)
                .ha(Align::End)
                .va(Align::End)
                .m(Th::new(0.0, 0.0, 3.0, 3.0))
                .opacity(0.55)
                .id(ID_MAIN_RESIZE)
                .tip(c.sloc.get("resizeMainBubble"))
                .child(El::icon(RESIZE_GRIP, solid(&s.muted, "#FF8A94A6", Role::Secondary, s, "idle", false), Paint::None, 1.35, IconFit::Viewbox, 14.0, 14.0)),
        );
    }
    root
}

pub(super) fn expanded_padding(s: &Settings, spread: (f32, f32)) -> Th {
    let d = density(&s.list_density);
    let p = scale_th(if s.layout == "inline" { d.inline_padding } else { d.shell_padding }, type_scale(s));
    Th::new(p.l + SPREAD_SIDE * spread.0, p.t + SPREAD_V * spread.1, p.r + SPREAD_SIDE * spread.0, p.b + SPREAD_V * spread.1)
}

pub(super) fn task_list(c: &Ctx, tasks: &[TaskView], detached: &HashSet<String>, spread_y: f32, actions: &mut ActionMap) -> El {
    let mut rows = El::vstack().shared_widths();
    for (index, t) in tasks.iter().enumerate() {
        rows.push(task_row(c, t, index as u32, detached.contains(&t.key), SPREAD_ROW * spread_y, actions));
    }
    rows
}

fn content_panel(c: &Ctx, m: &MainModel, status: &str, attention: bool, actions: &mut ActionMap) -> El {
    let s = c.s;
    let d = density(&s.list_density);
    let tasks = &m.view.tasks;
    let mut header = El::grid(vec![Len::Auto, Len::Star(1.0), Len::Auto], vec![]);
    let dot_size = s.theme.status_dot_size as f32;
    header.push(
        El::ellipse(solid(&s.status_color(status), "#FF8E8E93", Role::Status, s, status, attention), dot_size).finish(Finish::Lamp)
            .m(Th::new(0.0, 0.0, d.header_gap * type_scale(s) + SPREAD_GAP * 0.4 * m.spread.0, 0.0))
            .va(Align::Center)
            .collapsed(!s.show_status_dot)
            .tip(format!("{} ({})", c.zh.get(status_key(status)), c.en.get(status_key(status))))
            .fx(fx_key("main.dot"))
            .at(0, 0),
    );
    let folded = !m.list_visible && super::sleep_group::eligible(m.view, c.now);
    let info = if folded {
        sleep_item(c, tasks).unwrap_or_else(|| metrics_panel(c, m))
    } else {
        metrics_panel(c, m)
    };
    header.push(info.at(0, 1));
    if !tasks.is_empty() {
        let list_expanded = m.list_visible;
        let k = type_scale(s);
        header.push(
            // The disclosure and row actions share one control size and radius.
            El::border(tint(s, &s.accent, "#FF0A84FF", 42), Paint::None, 0.0, d.action_size * k * 0.50)
                .finish(Finish::Action { tint: ink(s, &s.accent, 255), dismiss: false })
                .p(scale_th(Th::new(d.toggle_padding, 0.0, d.toggle_padding, 0.0), k))
                .m(Th::new(d.header_gap * k + SPREAD_GAP * 0.4 * m.spread.0, 0.0, 0.0, 0.0))
                .min_w((d.action_size * k).round())
                .h((d.action_size * k).round())
                .ha(Align::End)
                .va(Align::Center)
                .id(ID_TOGGLE)
                .hand()
                .tip(c.sloc.get("activeTasks"))
                .hover(HoverStyle {
                    bg: tint(s, &s.accent, "#FF0A84FF", 73),
                    stroke: Paint::None,
                    pressed_bg: tint(s, &s.accent, "#FF0A84FF", 98),
                    pressed_opacity: 1.0,
                })
                .child({
                    let blue = solid(&s.accent, "#FF0A84FF", Role::Primary, s, status, attention);
                    let chevron = El::icon(
                        if list_expanded { "M0.8,4.6 L4.5,1 L8.2,4.6" } else { "M0.8,1 L4.5,4.6 L8.2,1" },
                        blue.clone(),
                        Paint::None,
                        1.25 * k,
                        IconFit::Uniform,
                        9.0 * k,
                        5.6 * k,
                    )
                    .finish(Finish::Chevron { key: ID_TOGGLE, open: list_expanded })
                    .va(Align::Center);
                    let mut content = El::hstack().ha(Align::Center).va(Align::Center);
                    if !list_expanded && !folded {
                        content.push(El::text(tasks.len().to_string(), font(&s.theme.font_family, scaled(12.0, k), 600), blue).va(Align::Center).m(Th::new(0.0, 0.0, 4.0, 0.0)));
                    }
                    content.push(chevron);
                    content
                })
                .at(0, 2),
        );
    }
    let mut panel = El::vstack().child(header);
    if m.list_visible && !tasks.is_empty() {
        let rows = task_list(c, tasks, m.detached, m.spread.1, actions);
        // The list takes the width its rows need (no fixed minimum), so a
        // short list leaves no band of empty space.
        panel.push(El::new(Kind::Custom { custom: SCROLL_LIST }).finish(Finish::ListViewport).m(Th::new(0.0, (d.section_gap * type_scale(s)).round(), 0.0, 0.0)).min_w(360.0).max_h(420.0).child(rows));
    }
    panel
}

/// Custom id for the scrollable list host (drawn with a clip + offset).
pub const SCROLL_LIST: u32 = 1;

/// Official OpenAI knot shared by Codex desktop identity and quota groups.
pub const ICON_CODEX: &str = include_str!("../../resources/icons/openai.path");
const CODEX_COLOR: &str = "#FF10A37F";
const QUOTA_WARN: &str = "#FFFF9F0A";
const QUOTA_CRIT: &str = "#FFFF453A";

/// Styled container for one main-bubble item, following the chosen layout.
fn item_container(s: &Settings) -> El {
    let accent = &s.accent;
    let r = s.corner_radius as f32;
    let d = density(&s.list_density);
    let mut item = match s.layout.as_str() {
        "chips" => El::border(tint(s, accent, "#FF0A84FF", 24), Paint::None, 0.0, (r - 10.0).max(8.0)),
        "compact" => El::border(tint(s, accent, "#FF0A84FF", 18), Paint::None, 0.0, (r - 12.0).max(7.0)),
        "outline" => El::border(tint(s, accent, "#FF0A84FF", 8), tint(s, accent, "#FF0A84FF", 82), 1.0, (r - 10.0).max(8.0)),
        "cards" => El::border(tint(s, accent, "#FF0A84FF", 16), tint(s, accent, "#FF0A84FF", 42), 1.0, (r - 8.0).max(9.0)).min_h(d.metric_card_height * type_scale(s)),
        "stacked" => El::border(tint(s, accent, "#FF0A84FF", 16), Paint::None, 0.0, (r - 10.0).max(8.0)),
        _ => El::border(Paint::None, Paint::None, 0.0, 0.0),
    };
    item.padding = scale_th(match s.layout.as_str() {
        "cards" => d.metric_card_padding,
        "compact" => Th::new(d.metric_padding.l - 2.0, d.metric_padding.t - 1.0, d.metric_padding.r - 2.0, d.metric_padding.b - 1.0),
        "chips" | "outline" | "stacked" => d.metric_padding,
        _ => Th::ZERO,
    }, type_scale(s));
    item.margin = scale_th(match s.layout.as_str() {
        "stacked" => Th::new(0.0, 0.0, 0.0, d.item_gap),
        "inline" => Th::ZERO,
        _ => Th::new(0.0, 0.0, d.item_gap, 0.0),
    }, type_scale(s));
    item
}

fn label_text(s: &Settings, text: impl Into<String>) -> El {
    El::text(text, font(&s.theme.font_family, (s.font_size - 2.0).max(10.0), 400), solid(&s.muted, "#FF8A94A6", Role::Secondary, s, "idle", false)).va(Align::Center)
}

fn value_text(s: &Settings, text: impl Into<String>, color: Option<&str>) -> El {
    let paint = match color {
        Some(c) => solid(c, c, Role::Status, s, "active", false),
        None => solid(&s.foreground, "#FFFFFFFF", Role::Primary, s, "idle", false),
    };
    El::text(text, font(&s.theme.font_family, s.font_size, 600), paint).va(Align::Center)
}

/// A classic labelled metric (label then value; stacked for the cards layout).
fn metric_item(s: &Settings, label: &str, value: &str, color: Option<&str>) -> El {
    labeled_item(s, label, value_text(s, value, color))
}

fn labeled_item(s: &Settings, label: &str, value: El) -> El {
    let cards = s.layout == "cards";
    let label = label_text(s, label).m(scale_th(if cards { Th::new(0.0, 0.0, 0.0, 2.0) } else { Th::new(0.0, 0.0, density(&s.list_density).label_gap, 0.0) }, type_scale(s)));
    let content = if cards { El::vstack() } else { El::hstack() }.child(label).child(value);
    item_container(s).va(Align::Center).child(content.va(Align::Center))
}

/// Remaining-percent level colour: none when comfortable.
fn quota_color(remaining: f64) -> Option<&'static str> {
    if remaining < 10.0 {
        Some(QUOTA_CRIT)
    } else if remaining < 30.0 {
        Some(QUOTA_WARN)
    } else {
        None
    }
}

struct QuotaSource {
    source: Source,
    name: &'static str,
    icon: &'static str,
    color: &'static str,
    /// (short label, full label key, remaining %, enabled)
    windows: Vec<(String, String, Option<f64>, bool)>,
    balance: Option<(String, bool)>,
    note: String,
}

fn quota_sources(c: &Ctx, d: &crate::model::Snapshot, account: &crate::engine::AccountView, tasks: &[TaskView]) -> Vec<QuotaSource> {
    let s = c.s;
    let short5 = c.loc.get("quotaShortFiveHour").to_string();
    let short_week = c.loc.get("quotaShortWeek").to_string();
    let balance_note = d.dsh_balance_at.map(|at| c.sloc.get("quotaUpdatedAt").replace("{0}", &time::local_hm(at))).unwrap_or_default();
    let mut sources = vec![
        QuotaSource {
            source: Source::Codex,
            name: agent_short_name(Source::Codex),
            icon: ICON_CODEX,
            color: CODEX_COLOR,
            windows: vec![
                (short5.clone(), c.loc.get("fiveHourRemaining").to_string(), d.five_hour_remaining, s.field("fiveHourRemaining")),
                (short_week.clone(), c.loc.get("weeklyRemaining").to_string(), d.weekly_remaining, s.field("weeklyRemaining")),
            ],
            balance: None,
            note: String::new(),
        },
        QuotaSource {
            source: Source::Dsh,
            name: agent_short_name(Source::Dsh),
            icon: ICON_DSH,
            color: DSH_COLOR,
            windows: Vec::new(),
            balance: d.dsh_balance.clone().map(|b| (b, s.field("dshBalance"))).or_else(|| (!s.main.hide_empty && s.field("dshBalance")).then(|| ("--".to_string(), true))),
            note: balance_note,
        },
    ];
    if let Some(q) = account.codex {
        use crate::engine::quota::{FIVE_HOURS, WEEK, Spending};
        let codex = &mut sources[0];
        let extra_enabled = s.field("fiveHourRemaining") || s.field("weeklyRemaining");
        codex.windows = q.windows.iter().flatten().map(|w| {
            let label = format::quota_label(w.minutes, c.loc);
            let enabled = match w.minutes {
                Some(FIVE_HOURS) => s.field("fiveHourRemaining"),
                Some(WEEK) => s.field("weeklyRemaining"),
                _ => extra_enabled,
            };
            (label.clone(), label, Some(w.remaining), enabled)
        }).collect();
        if let Some(Spending::Capped { remaining, .. }) = q.individual {
            let label = c.sloc.get("quotaPersonal").to_string();
            codex.windows.push((label.clone(), label, Some(remaining), extra_enabled));
        }
        if codex.windows.is_empty() {
            codex.balance = q.credits.map(|credit| (format::credit_value(credit, c.sloc), extra_enabled));
        }
        let updated = c.sloc.get("quotaUpdatedAt").replace("{0}", &time::local_hm(q.at));
        let details = format::codex_details(&q, c.sloc);
        codex.note = if details.is_empty() { updated } else { format!("{updated} · {details}") };
    }
    if account.codex.is_none() && d.five_hour_remaining.is_none() && d.weekly_remaining.is_none() {
        // While a plan is unknown, even a requested placeholder must not
        // promise a specific period that the account might not have.
        let label = c.sloc.get("quotaOther").to_string();
        sources[0].windows = vec![(label.clone(), label, None,
            s.field("fiveHourRemaining") || s.field("weeklyRemaining"))];
    }
    if let Some(q) = account.antigravity {
        let updated = c.sloc.get("quotaUpdatedAt").replace("{0}", &time::local_hm(q.at));
        let mut note = format!("Gemini · {updated}");
        for (label, window) in [(&short5, q.five_hour), (&short_week, q.weekly)] {
            if let Some(at) = window.and_then(|w| w.reset_at) {
                let local = time::local_iso(at);
                let when = local.get(5..16).unwrap_or(&local).replace('T', " ");
                note.push_str(&format!(" · {label} {}", c.sloc.get("quotaResetsAt").replace("{0}", &when)));
            }
        }
        sources.push(QuotaSource {
            source: Source::Antigravity,
            name: agent_short_name(Source::Antigravity),
            icon: ICON_ANTIGRAVITY,
            color: ANTIGRAVITY_COLOR,
            windows: vec![
                (short5, c.loc.get("fiveHourRemaining").into(), q.five_hour.map(|w| w.remaining), s.field("fiveHourRemaining")),
                (short_week, c.loc.get("weeklyRemaining").into(), q.weekly.map(|w| w.remaining), s.field("weeklyRemaining")),
            ],
            balance: None,
            note,
        });
    }
    sources.retain(|source| tasks.iter().any(|t| {
        if !matches!(t.status, "active" | "waiting" | "listening" | "sleeping") {
            return false;
        }
        if source.source == Source::Antigravity {
            t.source == Source::Antigravity && t.snapshot.as_ref().is_none_or(|s| {
                s.model.is_empty() || s.model.to_ascii_lowercase().starts_with("gemini")
            })
        } else {
            t.source.quota_source(&t.provider, t.profile) == Some(source.source)
        }
    }));
    sources
}

/// Quota items: per-agent meters, compact readings, or classic labelled chips.
fn quota_items(c: &Ctx, d: &crate::model::Snapshot, account: &crate::engine::AccountView, tasks: &[TaskView]) -> Vec<El> {
    let s = c.s;
    let k = type_scale(s);
    let hide = s.main.hide_empty;
    let compact = s.main.quota_style == "compact";
    let mut items = Vec::new();
    for source in quota_sources(c, d, account, tasks) {
        // A missing window in a measured plan is unavailable, even when
        // placeholders are requested for accounts with no readings yet.
        let measured = source.windows.iter().any(|w| w.2.is_some());
        let windows: Vec<_> = source.windows.iter()
            .filter(|w| w.3 && (w.2.is_some() || (!hide && !measured)))
            .collect();
        let balance = source.balance.as_ref().filter(|b| b.1);
        let balance_label = if source.source == Source::Codex { c.sloc.get("quotaCredits") } else { c.loc.get("quotaShortBalance") };
        let standard_pair = windows.len() == 2 && windows[0].0 == c.loc.get("quotaShortFiveHour")
            && windows[1].0 == c.loc.get("quotaShortWeek");
        if windows.is_empty() && balance.is_none() {
            continue;
        }
        if s.main.quota_style == "chips" {
            for (short, _, value, _) in windows {
                let text = value.map(format::percent).unwrap_or_else(|| "--".into());
                items.push(metric_item(s, &format!("{} {short}", source.name), &text, value.and_then(quota_color)).tip(source.note.clone()));
            }
            if let Some((text, _)) = balance {
                items.push(metric_item(s, &format!("{} {}", source.name, balance_label), text, None).tip(source.note.clone()));
            }
            continue;
        }
        let mut group = El::hstack().va(Align::Center);
        let brand = is_filled_brand(source.icon);
        let paint = solid(source.color, source.color, Role::Primary, s, "idle", false);
        let icon = El::icon(source.icon, if brand { Paint::None } else { paint.clone() }, if brand { paint } else { Paint::None }, if brand { 0.0 } else { 1.4 }, if brand { IconFit::Uniform } else { IconFit::Viewbox }, (12.0 * k).round(), (12.0 * k).round())
                .va(Align::Center)
                .m(Th::new(0.0, 0.0, (6.0 * k).round(), 0.0));
        let card_header = if s.layout == "cards" && !compact {
            Some(El::hstack().child(icon).child(label_text(s, source.name)).m(Th::new(0.0, 0.0, 0.0, 3.0 * k)))
        } else {
            group.push(icon);
            None
        };
        let mut tip = vec![source.name.to_string()];
        for (i, (short, _, value, _)) in windows.iter().enumerate() {
            let text = value.map(format::percent).unwrap_or_else(|| "--".into());
            tip.push(format!("{short} {text}"));
            let color = value.and_then(quota_color);
            let fill = color.unwrap_or("#FF34C759");
            if compact {
                if i > 0 {
                    group.push(label_text(s, "/").m(scale_th(Th::new(6.0, 0.0, 6.0, 0.0), k)));
                }
                if !standard_pair {
                    group.push(label_text(s, short.clone()).m(scale_th(Th::new(0.0, 0.0, 4.0, 0.0), k)));
                }
            } else {
                group.push(label_text(s, short.clone()).m(Th::new(if i > 0 { (8.0 * k).round() } else { 0.0 }, 0.0, (4.0 * k).round(), 0.0)));
                group.push(
                El::bar(
                    value.unwrap_or(0.0) as f32 / 100.0,
                    tint(s, &s.muted, "#FF8A94A6", 0x40),
                    solid(fill, fill, Role::Status, s, "active", false),
                    (26.0 * k).round(),
                    (4.0 * k).round().max(3.0),
                )
                .va(Align::Center)
                .m(Th::new(0.0, 0.0, (5.0 * k).round(), 0.0)),
            );
            }
            group.push(value_text(s, text, color));
        }
        if let Some((text, _)) = balance {
            tip.push(format!("{balance_label} {text}"));
            if !compact || source.source == Source::Codex { group.push(label_text(s, balance_label).m(Th::new(0.0, 0.0, (4.0 * k).round(), 0.0))); }
            group.push(value_text(s, text.clone(), None));
        }
        if !source.note.is_empty() {
            tip.push(source.note.clone());
        }
        let content = match card_header {
            Some(header) => El::vstack().child(header).child(group).va(Align::Center),
            None => group,
        };
        let mut item = item_container(s);
        if compact {
            item.kind = Kind::Border { bg: tint(s, &s.foreground, "#FF111827", 0x0D), stroke: Paint::None, thickness: 0.0, radius: 12.0 * k };
            item.padding = scale_th(density(&s.list_density).metric_padding, k);
            item.min_h = 0.0;
            item.finish = Finish::Badge(ink(s, &s.foreground, 214));
        }
        items.push(item.va(Align::Center).tip(tip.join(" · ")).child(content));
    }
    items
}

/// "Activity rhythm": last N minutes of tokens as a sparkline plus today's total.
fn rhythm_item(c: &Ctx, m: &MainModel) -> El {
    let s = c.s;
    let k = type_scale(s);
    let ledger = &m.view.ledger;
    let n = s.main.rhythm_minutes.min(ledger.minutes.len()).max(2);
    let values: Vec<f32> = ledger.minutes[ledger.minutes.len() - n..].iter().map(|v| *v as f32).collect();
    let mut row = El::hstack().va(Align::Center);
    let spark = El::spark(values, solid(&s.accent, "#FF0A84FF", Role::Primary, s, "active", false), tint(s, &s.accent, "#FF0A84FF", 0x30), (64.0 * k).round(), (16.0 * k).round())
            .va(Align::Center)
            .m(Th::new(0.0, 0.0, (8.0 * k).round(), 0.0));
    if s.layout != "cards" {
        row.push(label_text(s, c.loc.get("todayLabel")).m(Th::new(0.0, 0.0, (5.0 * k).round(), 0.0)));
    }
    row.push(value_text(s, format::number(ledger.today_tokens, &s.number_format), None));
    if s.main.rhythm_cost
        && let Some(cost) = ledger.today_cost.filter(|c| *c > 0.0)
    {
        row.push(label_text(s, "\u{00B7}").m(Th::new((5.0 * k).round(), 0.0, (5.0 * k).round(), 0.0)));
        row.push(value_text(s, format::cost(Some(cost)), None));
    }
    let tip = c.sloc.get("rhythmTooltip").replace("{0}", &n.to_string());
    let content = if s.layout == "cards" {
        El::vstack().va(Align::Center)
            .child(El::hstack().child(label_text(s, c.loc.get("todayLabel"))).child(spark.m(Th::new(7.0 * k, 0.0, 0.0, 0.0))).m(Th::new(0.0, 0.0, 0.0, 2.0 * k)))
            .child(row)
    } else {
        row.children.insert(0, spark);
        row
    };
    item_container(s).va(Align::Center).tip(tip).child(content)
}

/// Compact task summary: "3 tasks · 2 running · 1 waiting".
fn status_item(c: &Ctx, tasks: &[TaskView], list_visible: bool) -> El {
    let s = c.s;
    let running = tasks.iter().filter(|t| t.status == "active").count();
    let waiting = tasks.iter().filter(|t| t.status == "waiting").count();
    let sleeping = if list_visible { tasks.iter().filter(|t| t.status == "sleeping").count() } else { 0 };
    let mut row = El::hstack().va(Align::Center);
    row.push(value_text(s, tasks.len().to_string(), None).m(Th::new(0.0, 0.0, 4.0, 0.0)));
    row.push(label_text(s, c.loc.get("statusTasksUnit")));
    for (n, key, color) in [
        (running, "statusRunningUnit", None),
        (waiting, "statusWaitingUnit", Some(QUOTA_WARN)),
        (sleeping, "statusSleepingUnit", None),
    ] {
        if n > 0 {
            row.push(label_text(s, "\u{00B7}").m(Th::new(6.0, 0.0, 6.0, 0.0)));
            row.push(value_text(s, n.to_string(), color).m(Th::new(0.0, 0.0, 4.0, 0.0)));
            row.push(label_text(s, c.loc.get(key)));
        }
    }
    let groups = agent_counts(tasks);
    let tip = groups.iter().map(|(l, n)| format!("{l} {n}")).collect::<Vec<_>>().join(" · ");
    let content = if s.layout == "cards" {
        El::vstack().va(Align::Center).child(label_text(s, c.loc.get("activeTasks")).m(Th::new(0.0, 0.0, 0.0, 3.0 * type_scale(s)))).child(row)
    } else {
        row
    };
    item_container(s).va(Align::Center).tip(tip).child(content)
}

/// Amber "needs you" pill in front of everything while a task waits.
fn waiting_badge(c: &Ctx, tasks: &[TaskView]) -> Option<El> {
    let s = c.s;
    let waiting: Vec<&TaskView> = tasks.iter().filter(|t| t.status == "waiting").collect();
    if !s.main.waiting_badge || waiting.is_empty() {
        return None;
    }
    let text = if waiting.len() == 1 {
        c.loc.get("waitingBadgeOne").replace("{0}", &waiting[0].number.to_string())
    } else {
        c.loc.get("waitingBadgeMany").replace("{0}", &waiting.len().to_string())
    };
    let tip = waiting.iter().map(|t| display_name(t, s, c.loc, true)).collect::<Vec<_>>().join("\n");
    let k = type_scale(s);
    Some(
        El::border(tint(s, QUOTA_WARN, QUOTA_WARN, 0x2E), tint(s, QUOTA_WARN, QUOTA_WARN, 0x66), 1.0, (s.corner_radius as f32 - 10.0).max(8.0))
            .p(scale_th(density(&s.list_density).metric_padding, k))
            .m(scale_th(Th::new(0.0, 0.0, density(&s.list_density).item_gap, 0.0), k))
            .va(Align::Center)
            .tip(tip)
            .fx(fx_key("main.waiting"))
            .child(value_text(s, text, Some(QUOTA_WARN))),
    )
}

/// A folded list shows the next wake-up. In an expanded list each task
/// owns its countdown, so the summary stays the same width once opened.
fn sleep_item(c: &Ctx, tasks: &[TaskView]) -> Option<El> {
    // A sleeping parent with a running worker is included in the running
    // count. Show its timer separately only when no task is fully asleep.
    let delegated = !tasks.iter().any(|t| t.status == "sleeping");
    let mut sleepers: Vec<_> = tasks.iter()
        .filter(|t| if delegated { t.status == "active" } else { t.status == "sleeping" })
        .filter_map(|t| Some((t.sleep_until?, t.number, sleep_seconds(t, c.now)?))).collect();
    sleepers.sort_unstable();
    let (_, number, first) = *sleepers.first()?;
    let mut tip = sleepers.iter().take(8).map(|(at, number, _)| {
        format!("#{number}  {}", time::local_hms(*at))
    }).collect::<Vec<_>>();
    if sleepers.len() > tip.len() { tip.push(format!("+{}", sleepers.len() - tip.len())); }
    let label = c.loc.get(if delegated { "statusParentSleeping" } else { "statusSleeping" });
    let label = match sleepers.len() {
        1 if tasks.len() > 1 => format!("#{number} {label}"),
        1 => label.to_string(),
        n => format!("{label} ×{n}"),
    };
    let clock = value_text(c.s, countdown(first), None).clock(true);
    Some(labeled_item(c.s, &label, clock).tip(tip.join("\n")))
}

/// In the classic header add detail only for a mix involving timers.
fn timed_breakdown(c: &Ctx, tasks: &[TaskView], list_visible: bool) -> String {
    if !tasks.iter().any(|t| t.sleep_until.is_some()) { return String::new(); }
    if tasks.len() == 1 && tasks[0].status == "active" && !list_visible {
        return format!(" · {}", c.loc.get("statusWorkerActive"));
    }
    let mut suffix = String::new();
    let mut add = |count: usize, key: &str| {
        if count > 0 { suffix.push_str(&format!(" · {count} {}", c.loc.get(key))); }
    };
    // Count each user task once, regardless of how many workers it owns.
    let running = tasks.iter().filter(|t| t.status == "active").count();
    add(running, "statusRunningUnit");
    if list_visible { add(tasks.iter().filter(|t| t.status == "sleeping").count(), "statusSleepingUnit"); }
    suffix
}

fn metrics_panel(c: &Ctx, m: &MainModel) -> El {
    let s = c.s;
    let view = m.view;
    let mut wrap = if s.layout == "stacked" { El::new(Kind::Wrap { horizontal: false }) } else { El::wrap() };
    wrap = wrap.ha(Align::Start).va(Align::Center).max_w(1480.0);
    let display = match (&view.display, view.paused) {
        (Some(display), false) => display,
        _ => {
            let text = if view.paused {
                c.loc.get("paused")
            } else if view.initial_scan_complete && view.tasks.is_empty() {
                c.loc.get("noActiveTasks")
            } else {
                c.loc.get("waiting")
            };
            if !view.paused && let Some(timer) = sleep_item(c, &view.tasks) {
                wrap.push(timer);
            } else {
                wrap.push(
                    El::text(text, font(&s.theme.font_family, s.font_size, 600), solid(&s.foreground, "#FFFFFFFF", Role::Primary, s, "idle", false))
                        .va(Align::Center),
                );
            }
            if !view.paused && !view.tasks.is_empty() {
                let mut account = crate::model::Snapshot::default();
                view.account.apply_to(&mut account);
                for item in quota_items(c, &account, &view.account, &view.tasks) {
                    wrap.push(item);
                }
            }
            return wrap;
        }
    };
    let mut items: Vec<El> = Vec::new();
    if let Some(badge) = waiting_badge(c, &view.tasks) {
        items.push(badge);
    }
    const QUOTA_KEYS: [&str; 2] = ["weeklyRemaining", "fiveHourRemaining"];
    let metrics = format::summary_metrics(display, &s.fields, c.loc, &s.number_format);
    match s.main.lead.as_str() {
        "rhythm" => items.push(rhythm_item(c, m)),
        "metrics" => {
            for metric in metrics.iter().filter(|mt| mt.key != "activeTasks" && !QUOTA_KEYS.contains(&mt.key)) {
                let fx = if metric.key == "context" { fx_key("main.context") } else { 0 };
                items.push(metric_item(s, &metric.label, &metric.value, None).fx(fx));
            }
        }
        _ => {}
    }
    if s.field("activeTasks") {
        if s.main.status_style == "classic" {
            let classic = add_source_breakdown(metrics.iter().filter(|mt| mt.key == "activeTasks").cloned().collect(), &view.tasks);
            for mut metric in classic {
                metric.value.push_str(&timed_breakdown(c, &view.tasks, m.list_visible));
                items.push(metric_item(s, &metric.label, &metric.value, None));
            }
        } else {
            items.push(status_item(c, &view.tasks, m.list_visible));
        }
        if !m.list_visible && let Some(timer) = sleep_item(c, &view.tasks) {
            items.push(timer);
        }
    }
    items.extend(quota_items(c, display, &view.account, &view.tasks));
    let gap = SPREAD_GAP * m.spread.0;
    for (i, mut item) in items.into_iter().enumerate() {
        if s.layout != "inline" && i > 0 {
            if s.layout == "stacked" { item.margin.t += SPREAD_ROW * m.spread.1; } else { item.margin.l += gap; }
        }
        if s.layout == "inline" && i > 0 {
            wrap.push(
                El::text(
                    if s.separator == "bar" { "|" } else { "\u{00B7}" },
                    font(&s.theme.font_family, s.font_size, 400),
                    solid(&s.muted, "#FF8A94A6", Role::Secondary, s, "idle", false),
                )
                .m(Th::new(density(&s.list_density).separator_gap * type_scale(s) + gap / 2.0, 0.0, density(&s.list_density).separator_gap * type_scale(s) + gap / 2.0, 0.0))
                .va(Align::Center)
                .joint(),
            );
        }
        wrap.push(item);
    }
    wrap
}

fn agent_counts(tasks: &[TaskView]) -> Vec<(&'static str, usize)> {
    let mut groups: Vec<_> = [Source::Codex, Source::Dsh, Source::Antigravity].into_iter()
        .map(|source| (agent_short_name(source), tasks.iter().filter(|t| t.source == source).count()))
        .filter(|(_, count)| *count > 0).collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.1));
    groups
}

fn agent_short_name(source: Source) -> &'static str {
    match source { Source::Codex => "Codex", Source::Dsh => "DSH", Source::Antigravity => "AGY" }
}

fn add_source_breakdown(mut metrics: Vec<format::Metric>, tasks: &[TaskView]) -> Vec<format::Metric> {
    if metrics.is_empty() || tasks.is_empty() {
        return metrics;
    }
    if let Some(metric) = metrics.iter_mut().find(|m| m.key == "activeTasks") { metric.value = tasks.len().to_string(); }
    let groups = agent_counts(tasks);
    if groups.len() == 1 && tasks.iter().all(|t| t.client != "cli") {
        return metrics;
    }
    let suffix: Vec<String> = groups.iter().map(|(l, n)| format!("{l} {n}")).collect();
    if let Some(metric) = metrics.iter_mut().find(|m| m.key == "activeTasks") {
        metric.value = format!("{} · {}", metric.value, suffix.join(" · "));
    }
    metrics
}

/// Typography scale relative to the default 14 px, so list rows keep their
/// proportions when the font size changes (3.x only grew the subtitle).
fn type_scale(s: &Settings) -> f32 {
    (s.font_size as f32 / 14.0).clamp(0.78, 1.6)
}

fn scaled(v: f64, k: f32) -> f64 {
    (v * k as f64 * 2.0).round() / 2.0
}

fn scale_th(t: Th, k: f32) -> Th {
    let r = |v: f32| (v * k).round();
    Th::new(r(t.l), r(t.t), r(t.r), r(t.b))
}

pub(super) fn task_row(c: &Ctx, t: &TaskView, index: u32, detached: bool, row_gap: f32, actions: &mut ActionMap) -> El {
    let s = c.s;
    let k = type_scale(s);
    let status = t.status;
    let attention = t.attention_until > c.now;
    let d = density(&s.list_density);
    let detailed = s.list_detail == "detailed";
    let id = |action: u32| ROW_BASE + index * 8 + action;
    actions.insert(id(ROW_SURFACE), (t.key.clone(), ROW_SURFACE));
    actions.insert(id(ROW_ACTION), (t.key.clone(), ROW_ACTION));
    actions.insert(id(ROW_DISMISS), (t.key.clone(), ROW_DISMISS));
    let family = s.theme.font_family.as_str();
    let body_padding = scale_th(Th::new(0.0, d.row_padding, 0.0, d.row_padding), k);
    let mut row = El::border(Paint::None, Paint::None, 0.0, (8.0 * k).round())
        .m(scale_th(d.row_margin, k)).p(body_padding);
    let mut grid = El::grid(
        vec![Len::Auto, Len::Auto, Len::Auto, Len::Auto, Len::Star(1.0), Len::Auto, Len::Auto],
        if detailed || s.list_style == "cards" { vec![Len::Auto, Len::Auto] } else { vec![] },
    );
    let dot = El::ellipse(solid(&s.status_color(status), "#FF8E8E93", Role::Status, s, status, attention), (7.0 * k).round()).finish(Finish::Lamp)
        .m(scale_th(d.dot_margin, k))
        .va(Align::Center)
        .fx(fx_key(&format!("row.dot:{}", t.key)))
        .collapsed(s.list_style == "rail");
    let source = El::border(
        source_badge_background(t, s, 20),
        Paint::None,
        0.0,
        (d.badge_radius * k).round(),
    )
    .p(scale_th(d.source_padding, k))
    .finish(Finish::Badge(ink(s, &s.foreground, 220)))
    .m(scale_th(d.source_margin, k))
    .va(Align::Center)
    .tip(source_label(t, c.loc))
    .child(source_icon(t, s, status, false, (14.0 * k).round()).ha(Align::Center).va(Align::Center));
    let badge = El::border(Paint::None, Paint::None, 0.0, (d.badge_radius * k).round())
        .p(scale_th(d.badge_padding, k))
        .m(scale_th(d.badge_margin, k))
        .shared_width(1)
        .va(Align::Center)
        .tip(display_name(t, s, c.loc, true))
        .child(El::text(format!("#{}", t.number), font(family, scaled(12.0, k), 600), solid(&s.accent, "#FF0A84FF", Role::Primary, s, status, false)));
    let collapsed_subtitle = time::local_hm(t.started_at);
    let subtitle = if s.name_mode == "hidden" || t.title.trim().is_empty() {
        collapsed_subtitle.clone()
    } else {
        format!("{} \u{00B7} {collapsed_subtitle}", t.title)
    };
    let identity = El::vstack()
        .va(Align::Center)
        .m(scale_th(d.identity_margin, k))
        .max_w(280.0 * k)
        .shared_width(2)
        .tip(display_name(t, s, c.loc, false))
        .child(El::text(project_name(t, c.loc), font_trim(family, scaled(12.0, k), 600), solid(&s.foreground, "#FF111827", Role::Primary, s, status, attention)).ha(Align::Stretch))
        .child(El::text(subtitle, font_trim(family, scaled(11.0, k).max(9.0), 400), solid(&s.muted, "#FF667085", Role::Secondary, s, status, attention))
            .m(scale_th(Th::new(0.0, d.subtitle_gap, 0.0, 0.0), k)).ha(Align::Stretch));
    let notice = t.notice.is_some() && !detached;
    let metrics_text = task_metrics_text(t, c, true);
    let wrap_metrics = detailed || s.list_style == "cards";
    let metrics_font = if wrap_metrics {
        font_wrap(family, scaled(12.0, k), if notice { 600 } else { 400 })
    } else {
        font_trim(family, scaled(12.0, k), if notice { 600 } else { 400 })
    };
    let metrics = El::text(
        metrics_text.clone(),
        metrics_font,
        if notice {
            solid(&s.foreground, "#FFFFFFFF", Role::Primary, s, status, true)
        } else {
            solid(&s.muted, "#FF667085", Role::Secondary, s, status, false)
        },
    )
    .clock(t.sleep_until.is_some())
    .va(Align::Center)
    .ha(Align::Stretch)
    .tip(if s.show_average_tps { format!("{metrics_text}\n{}",average_tps_tooltip(t,c)) } else { metrics_text })
    .at(0, 1);
    let context = El::border(
        tint(s, &s.foreground, "#FF111827", 0x08),
        Paint::None,
        0.0,
        (d.badge_radius * k).round(),
    )
    .finish(context_gauge(s, t))
    .p(scale_th(d.context_padding, k))
    .m(scale_th(d.context_margin, k))
    .shared_width(3)
    .min_h((22.0 * k).round())
    .va(Align::Center)
    .tip(context_tooltip(t, c.loc))
    .fx(fx_key(&format!("row.context:{}", t.key)))
    .child(El::text(context_text(t, c.loc), font(family, scaled(12.0, k), 600), solid(&s.foreground, "#FF111827", Role::Primary, s, status, attention)).va(Align::Center))
    .at(0, 0);
    let mut metrics_host = El::grid(vec![Len::Auto, Len::Star(1.0)], vec![]).va(Align::Center).child(context).child(metrics);
    let action = icon_button_scaled(
        s,
        id(ROW_ACTION),
        if detached { MERGE } else { DETACH },
        &s.accent,
        (d.action_size * k).round(),
        scale_th(d.action_margin, k),
        c.sloc.get(if detached { "mergeTask" } else { "detachTask" }).into(),
    );
    let dismiss = icon_button_scaled(s, id(ROW_DISMISS), DISMISS, &s.muted, (d.action_size * k).round(), scale_th(d.dismiss_margin, k), c.sloc.get("dismissTask").into());
    let two_rows = detailed || s.list_style == "cards";
    let span = if two_rows { 2 } else { 1 };
    grid.push(dot.at(0, 0).span(span, 1));
    if detailed {
        metrics_host = metrics_host.at(1, 3).span(1, 2).m(scale_th(d.metrics_margin, k));
        grid.push(source.at(0, 1).span(2, 1));
        grid.push(badge.at(0, 2).span(2, 1));
    } else if s.list_style == "cards" {
        metrics_host = metrics_host.at(1, 1).span(1, 4).m(scale_th(d.metrics_margin, k));
        grid.push(source.at(0, 1));
        grid.push(badge.at(0, 2));
    } else {
        metrics_host = metrics_host.at(0, 4);
        grid.push(source.at(0, 1));
        grid.push(badge.at(0, 2));
    }
    grid.push(identity.at(0, 3));
    grid.push(metrics_host);
    grid.push(action.at(0, 5).span(span, 1));
    grid.push(dismiss.at(0, 6).span(span, 1));

    let item = match s.list_style.as_str() {
        "cards" => {
            row = El::border(Paint::None, Paint::None, 0.0, 0.0).p(body_padding).child(grid);
            El::border(
                solid("#0D0A84FF", "#0D0A84FF", Role::Decoration, s, status, false),
                solid("#220A84FF", "#220A84FF", Role::Decoration, s, status, false),
                1.0,
                (d.card_radius * k).round(),
            )
            .p(scale_th(d.card_padding, k))
            .m(scale_th(d.card_margin, k))
            .child(row)
        }
        "rail" => {
            row = El::border(Paint::None, Paint::None, 0.0, 0.0).p(body_padding).m(scale_th(Th::new(d.rail_content_left, 0.0, 0.0, 0.0), k)).child(grid).at(0, 1);
            El::grid(vec![Len::Px((4.0 * k).round()), Len::Star(1.0)], vec![])
                .m(scale_th(d.rail_margin, k))
                .child(
                    El::border(solid(&s.status_color(status), "#FF8E8E93", Role::Status, s, status, attention), Paint::None, 0.0, 2.0)
                        .m(scale_th(d.rail_inner_margin, k))
                        .at(0, 0),
                )
                .child(row)
                .wrap_bg(solid("#08000000", "#08000000", Role::Decoration, s, status, false))
        }
        _ => {
            row.push(grid);
            row
        }
    };
    El::border(Paint::None, Paint::None, 0.0, d.card_radius.max(9.0))
        .m(Th::new(0.0, row_gap, 0.0, row_gap))
        .finish(Finish::Row(ink(s, &s.accent, 255)))
        .id(id(ROW_SURFACE))
        .fx(fx_key(&format!("row.surface:{}", t.key)))
        .tip(if s.open_task_on_double_click && can_open(t) { c.sloc.get("openTaskTooltip") } else { "" })
        .child(item)
}

trait WrapBackground {
    fn wrap_bg(self, bg: Paint) -> El;
}

impl WrapBackground for El {
    /// Gives a grid a background by wrapping it in a borderless Border.
    fn wrap_bg(self, bg: Paint) -> El {
        let margin = self.margin;
        let mut inner = self;
        inner.margin = Th::ZERO;
        El::border(bg, Paint::None, 0.0, 0.0).m(margin).child(inner)
    }
}

fn quiet_task_light(c: &Ctx, t: &TaskView) -> El {
    let color = solid(&c.s.status_color(t.status), "#FF8E8E93", Role::Status, c.s, t.status, false);
    let mark = if c.s.idle_layout != "overall" && c.s.idle_task_style == "bar" {
        El::border(color, Paint::None, 0.0, 1.5).w(12.0).h(3.0)
    } else {
        El::ellipse(color, 5.0).finish(Finish::Lamp)
    };
    El::hstack().va(Align::Center)
        .child(mark.va(Align::Center).m(Th::new(0.0, 0.0, 5.0, 0.0)))
        .child(El::text(format!("#{}", t.number), font(&c.s.theme.font_family, 10.0, 500), solid(&c.s.foreground, "#FFFFFFFF", Role::Primary, c.s, t.status, false)).va(Align::Center))
        .tip(display_name(t, c.s, c.sloc, false))
}

fn quiet_panel(c: &Ctx, m: &MainModel) -> El {
    if c.s.idle_layout == "overall" {
        return El::ellipse(solid(&c.s.status_color(m.overall), "#FF8E8E93", Role::Status, c.s, m.overall, false), 6.0).finish(Finish::Lamp)
            .ha(Align::Center).va(Align::Center).fx(fx_key("main.dot"));
    }
    let vertical = c.s.idle_layout == "vertical";
    let mut lights = if vertical { El::vstack() } else { El::hstack() };
    for (index, task) in m.view.tasks.iter().take(12).enumerate() {
        lights.push(quiet_task_light(c, task).m(if index == 0 { Th::ZERO } else if vertical {
            Th::new(0.0, 6.0, 0.0, 0.0)
        } else { Th::new(10.0, 0.0, 0.0, 0.0) }));
    }
    if m.view.tasks.len() > 12 {
        lights.push(label_text(c.s, format!("+{}", m.view.tasks.len() - 12)).m(if vertical {
            Th::new(0.0, 6.0, 0.0, 0.0)
        } else { Th::new(10.0, 0.0, 0.0, 0.0) }));
    }
    lights.ha(Align::Center).va(Align::Center)
}

// ----------------------------------------------------------------------- bubble

pub fn build_bubble(c: &Ctx, t: &TaskView, collapsed: bool, manual: Option<(f32, f32)>) -> El {
    let s = c.s;
    let k = type_scale(s);
    let d = density(&s.list_density);
    let status = t.status;
    let attention = t.attention_until > c.now;
    let notice = t.notice.is_some();
    let family = s.theme.font_family.as_str();
    let dot = El::ellipse(solid(&s.status_color(status), "#FF8E8E93", Role::Status, s, status, attention), s.theme.status_dot_size as f32).finish(Finish::Lamp)
        .m(if collapsed { Th::ZERO } else { scale_th(d.dot_margin, k) })
        .va(Align::Center)
        .fx(fx_key(&format!("bubble.dot:{}", t.key)))
        .at(0, 0);
    let mut dock = El::grid(vec![Len::Auto, Len::Star(1.0), Len::Auto, Len::Auto], vec![]).child(dot);
    if !collapsed {
        let header = El::hstack()
            .child(
                El::border(source_badge_background(t, s, 20), Paint::None, 0.0, d.badge_radius * k)
                    .p(scale_th(d.source_padding, k))
                    .finish(Finish::Badge(ink(s, &s.foreground, 220)))
                    .m(scale_th(d.source_margin, k))
                    .va(Align::Center)
                    .tip(source_label(t, c.loc))
                    .child(source_icon(t, s, status, attention, (14.0 * k).round())),
            )
            .child(
                El::border(Paint::None, Paint::None, 0.0, d.badge_radius * k)
                    .p(scale_th(d.badge_padding, k))
                    .m(scale_th(d.badge_margin, k))
                    .va(Align::Center)
                    .child(El::text(format!("#{}", t.number), font(family, scaled(12.0, k), 600), solid(&s.accent, "#FF0A84FF", Role::Primary, s, status, attention))),
            )
            .child(
                El::text(display_name(t, s, c.loc, false), font_trim(family, scaled(12.0, k), 600), solid(&s.foreground, "#FF111827", Role::Primary, s, status, attention))
                    .max_w(230.0)
                    .va(Align::Center),
            );
        let context_visible = s.field("context");
        let metrics_text = task_metrics_text(t, c, false);
        let details = El::hstack()
            .m(scale_th(Th::new(0.0, d.section_gap, 0.0, 0.0), k))
            .child(
                El::border(
                    tint(s, &s.foreground, "#FF111827", 0x08),
                    Paint::None,
                    0.0,
                    d.badge_radius * k,
                )
                .finish(context_gauge(s, t))
                .p(scale_th(d.context_padding, k))
                .m(scale_th(d.context_margin, k))
                .min_h((22.0 * k).round())
                .va(Align::Center)
                .collapsed(!context_visible)
                .tip(context_tooltip(t, c.loc))
                .fx(fx_key(&format!("bubble.context:{}", t.key)))
                .child(El::text(context_text(t, c.loc), font(family, scaled(12.0, k), 600), solid(&s.foreground, "#FF111827", Role::Primary, s, status, attention)).va(Align::Center)),
            )
            .child(
                El::text(
                    metrics_text,
                    font_trim(family, scaled(12.0, k), if notice { 600 } else { 400 }),
                    if notice {
                        solid(&s.foreground, "#FFFFFFFF", Role::Primary, s, status, true)
                    } else {
                        solid(&s.muted, "#FF667085", Role::Secondary, s, status, false)
                    },
                )
                .clock(t.sleep_until.is_some())
                .max_w(520.0 * k)
                .tip(if s.show_average_tps { average_tps_tooltip(t,c) } else { String::new() })
                .va(Align::Center),
            );
        dock.push(El::vstack().child(header).child(details).va(Align::Center).at(0, 1));
        dock.push(icon_button_scaled(s, ID_BUBBLE_MERGE, MERGE, &s.accent, (d.action_size * k).round(), scale_th(d.action_margin, k), c.sloc.get("mergeTask").into()).at(0, 2));
        dock.push(icon_button_scaled(s, ID_BUBBLE_DISMISS, DISMISS, &s.muted, (d.action_size * k).round(), scale_th(d.dismiss_margin, k), c.sloc.get("closeTaskBubble").into()).at(0, 3));
    }
    let shell = El::border(
        style::surface(s, status, attention, c.image_available),
        solid(&s.border, "#22FFFFFF", Role::Decoration, s, status, attention),
        s.theme.border_width as f32,
        if collapsed { 10.0 } else { s.corner_radius as f32 },
    )
    .p(if collapsed { Th::new(10.0, 6.0, 10.0, 6.0) } else { scale_th(d.bubble_padding, k) })
    .finish(material(s, status, attention))
    .id(ID_BUBBLE_SHELL)
    .tip(if s.open_task_on_double_click && can_open(t) { c.sloc.get("openTaskTooltip") } else { "" })
    .fx(fx_key(&format!("bubble.shell:{}", t.key)))
    .child(if collapsed { quiet_task_light(c, t) } else { dock });
    let mut root = El::panel().m(Th::all(BUBBLE_INSET)).child(shell);
    if !collapsed {
        root.push(
            El::panel()
                .w(18.0)
                .h(18.0)
                .m(scale_th(Th::new(0.0, 0.0, 4.0, 4.0), k))
                .ha(Align::End)
                .va(Align::End)
                .opacity(0.38)
                .id(ID_BUBBLE_RESIZE)
                .tip(c.sloc.get("resizeTaskBubble"))
                .child(El::icon(RESIZE_GRIP, solid(&s.muted, "#FF8A94A6", Role::Decoration, s, status, attention), Paint::None, 1.25, IconFit::Viewbox, 12.0, 12.0).ha(Align::Center).va(Align::Center)),
        );
    }
    let mut window = El::panel().max_w(960.0).max_h(360.0).child(root);
    if let (Some((w, h)), false) = (manual, collapsed) {
        window = window.w(w).h(h);
    }
    window
}

// ------------------------------------------------------------------ notice card

/// The proactive-notice card shown next to the HUD (new in 4.0: a labelled,
/// readable card instead of a prefix in the metrics line).
pub fn build_notice(c: &Ctx, t: &TaskView) -> Option<El> {
    let mut notice_settings = c.s.clone();
    notice_settings.opacity = 1.0;
    notice_settings.transparency_mode = "uniform".into();
    let s = &notice_settings;
    let notice = t.notice.as_ref()?;
    let accent = notice.recipe.as_ref().map(|r| r.color.clone()).unwrap_or_else(|| s.notices.color.clone());
    let family = s.theme.font_family.as_str();
    let badge = match notice.agent {
        Source::Dsh => c.loc.get("agentNotificationBadgeDsh"),
        Source::Antigravity => c.loc.get("sourceAntigravity"),
        Source::Codex => c.loc.get("agentNotificationBadge"),
    };
    let header = El::grid(vec![Len::Auto, Len::Auto, Len::Star(1.0), Len::Auto], vec![])
        .child(
            El::border(with_alpha(&accent, "#FF7C3AED", 0x2E), with_alpha(&accent, "#FF7C3AED", 0x66), 1.0, 8.0)
                .p(Th::new(8.0, 3.0, 8.0, 3.0))
                .m(Th::new(0.0, 0.0, 7.0, 0.0))
                .va(Align::Center)
                .child(El::text(format!("\u{2726} {badge}"), font(&s.theme.font_family, 12.0, 700), solid(&s.foreground, "#FFFFFFFF", Role::Primary, s, "active", true)))
                .at(0, 0),
        )
        .child(
            El::border(source_badge_background(t, s, 24), with_alpha(&source_color(t, s), "#FF64748B", 72), 1.0, 7.0)
                .p(Th::new(4.0, 3.0, 4.0, 3.0))
                .m(Th::new(0.0, 0.0, 7.0, 0.0))
                .va(Align::Center)
                .tip(source_label(t, c.loc))
                .child(source_icon(t, s, "active", true, 14.0))
                .at(0, 1),
        )
        .child(
            El::text(display_name(t, s, c.loc, true), font_trim(family, 12.0, 600), solid(&s.muted, "#FF667085", Role::Secondary, s, "active", true))
                .va(Align::Center)
                .ha(Align::Stretch)
                .at(0, 2),
        )
        .child(
            El::border(Paint::None, Paint::None, 0.0, 8.0)
                .w(24.0)
                .h(24.0)
                .m(Th::new(8.0, 0.0, 0.0, 0.0))
                .va(Align::Center)
                .finish(Finish::Action { tint: ink(s, &s.foreground, 255), dismiss: true })
                .id(ID_NOTICE_CLOSE)
                .hand()
                .tip(c.sloc.get("agentNotificationDismiss"))
                .hover(HoverStyle { bg: with_alpha(&accent, "", 0x22), stroke: Paint::None, pressed_bg: with_alpha(&accent, "", 0x33), pressed_opacity: 0.85 })
                .child(
                    El::icon(DISMISS, solid(&s.foreground, "#FFFFFFFF", Role::Primary, s, "active", true), Paint::None, 1.45, IconFit::Viewbox, 11.0, 11.0)
                        .ha(Align::Center)
                        .va(Align::Center),
                )
                .at(0, 3),
        );
    let message = El::text(notice.text.clone(), font_wrap(family, s.font_size.max(13.0), 600), solid(&s.foreground, "#FFFFFFFF", Role::Primary, s, "active", true))
        .m(Th::new(2.0, 8.0, 2.0, 2.0))
        .max_w(380.0);
    // The notice must stay readable over anything: always an opaque shell,
    // whatever the HUD transparency mode.
    let mut opaque = s.clone();
    opaque.transparency_mode = "uniform".into();
    let card = El::border(
        style::surface(&opaque, "active", true, c.image_available),
        Paint::Solid(color_or(&accent, "#FF7C3AED")),
        1.5,
        s.corner_radius as f32,
    )
    .p(Th::new(12.0, 10.0, 12.0, 11.0))
    .min_w(300.0)
    .max_w(440.0)
    .finish(material(s, "active", true))
    .id(ID_NOTICE_CARD)
    .fx(fx_key("notice.card"))
    .child(El::vstack().child(header).child(message));
    Some(El::panel().m(Th::all(BUBBLE_INSET + 8.0)).child(card))
}

#[cfg(test)]
mod quota_tests {
    use super::*;
    use crate::locale::Catalog;

    #[test]
    fn average_speed_control_and_inactive_states_match_list_and_bubble() {
        let catalog=Catalog::load(std::path::Path::new("nonexistent-preview-locales"));
        let mut doc=crate::config::defaults();
        let mut task=crate::ui::preview::synthetic(1,1000);
        task.snapshot.as_mut().unwrap().average_tps=Some(52.4);
        let check=|doc:&serde_json::Value,task:&TaskView,list| {
            let settings=Settings::from(doc);
            let ctx=Ctx{s:&settings,loc:&catalog.zh,sloc:&catalog.zh,zh:&catalog.zh,en:&catalog.en,now:1000,image_available:false};
            task_metrics_text(task,&ctx,list)
        };
        for list in [true,false] {
            assert!(check(&doc,&task,list).contains("TPS 52.4"));
            task.status="waiting";assert!(check(&doc,&task,list).contains("TPS 0"));
            task.status="active";
            doc["multiTask"]["showAverageTps"]=serde_json::json!(false);
            assert!(!check(&doc,&task,list).contains("TPS"));
            doc["multiTask"]["showAverageTps"]=serde_json::json!(true);
        }
        task.source=Source::Dsh;
        task.status="waiting";
        task.snapshot.as_mut().unwrap().average_tps=Some(236.7);
        for list in [true,false] { assert!(check(&doc,&task,list).contains("TPS 237")); }
        task.status="idle";
        task.snapshot.as_mut().unwrap().average_tps=Some(7.46);
        assert!(check(&doc,&task,true).contains("TPS 7.5"));
        task.snapshot.as_mut().unwrap().average_tps=None;
        assert!(check(&doc,&task,true).contains("TPS --"));
    }

    #[test]
    fn folded_timer_names_one_task_or_uses_the_earliest_deadline() {
        let catalog = Catalog::load(std::path::Path::new("no-locales"));
        let settings = Settings::from(&crate::config::defaults());
        let ctx = Ctx { s: &settings, loc: &catalog.zh, sloc: &catalog.zh, zh: &catalog.zh, en: &catalog.en, now: 1000, image_available: false };
        let mut tasks: Vec<_> = (1..=3).map(|i| crate::ui::preview::synthetic(i, 1000)).collect();
        fn labels(el: &El) -> Vec<String> {
            let mut text = Vec::new();
            if let Kind::Text { text: value, .. } = &el.kind { text.push(value.clone()); }
            for child in &el.children { text.extend(labels(child)); }
            text
        }
        assert!(sleep_item(&ctx, &tasks).is_none());
        tasks[1].sleep_until = Some(49_000);
        assert_eq!(labels(&sleep_item(&ctx, &tasks).unwrap()), ["#2 主任务休眠", "00:48"]);
        tasks[1].status = "sleeping";
        assert_eq!(labels(&sleep_item(&ctx, &tasks).unwrap()), ["#2 休眠", "00:48"]);
        tasks[0].status = "sleeping";
        tasks[0].sleep_until = Some(101_000);
        tasks[2].status = "sleeping";
        tasks[2].sleep_until = Some(120_000);
        assert_eq!(labels(&sleep_item(&ctx, &tasks).unwrap()), ["休眠 ×3", "00:48"]);
    }

    #[test]
    fn clock_digits_preserve_measure_and_arrangement_across_dpis() {
        use crate::ui::{gfx::Gfx, layout};
        use windows::Win32::System::Com::*;
        unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
        let gfx = Gfx::new().unwrap();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let ctx = layout::Ctx { gfx: &gfx, scale };
            for (family, size, weight) in [(UI_FAMILY, 14.0, 600), ("Microsoft YaHei UI", 12.0, 400)] {
                for prefix in ["", "休眠 ", "子代理运行 · 主任务休眠 01:"] {
                    let mut sizes = Vec::new();
                    for digit in 0..10 {
                        let label = format!("{prefix}0{digit}:0{digit} · TPS 0");
                        let mut el = El::text(label, font(family, size, weight), Paint::None).clock(true);
                        let dims = layout::layout_root(&mut el, (1200.0, 400.0), &ctx);
                        sizes.push(((dims.0 * scale).round() as i32, (dims.1 * scale).round() as i32));
                    }
                    assert!(sizes.iter().all(|size| size == &sizes[0]), "{family} {prefix} {scale} {sizes:?}");
                }
            }
        }
    }

    #[test]
    fn sleeping_rows_use_deadlines_and_keep_tps_zero() {
        let catalog = Catalog::load(std::path::Path::new("no-locales"));
        let mut doc = crate::config::defaults();
        doc["multiTask"]["showAverageTps"] = serde_json::json!(true);
        let settings = Settings::from(&doc);
        let mut task = crate::ui::preview::synthetic(1, 1000);
        task.status = "sleeping";
        task.sleep_until = Some(49_000);
        for (loc, label) in [(&catalog.zh, "休眠"), (&catalog.en, "Sleeping"), (&catalog.symbols, "☾")] {
            let ctx = Ctx { s: &settings, loc, sloc: loc, zh: &catalog.zh, en: &catalog.en, now: 1001, image_available: false };
            for list in [true, false] {
                let row = task_metrics_text(&task, &ctx, list);
                assert!(row.starts_with(&format!("{label} 00:48 · ")), "{row}");
                assert!(row.contains(&format!("{} 0", loc.get("averageTps"))));
            }
            assert!(sleep_item(&ctx, std::slice::from_ref(&task)).is_some());
            assert!(waiting_badge(&ctx, std::slice::from_ref(&task)).is_none());
        }
        let ctx = Ctx { s: &settings, loc: &catalog.zh, sloc: &catalog.zh, zh: &catalog.zh, en: &catalog.en, now: 1001, image_available: false };
        let mut delegated = task.clone();
        delegated.status = "active";
        let row = task_metrics_text(&delegated, &ctx, true);
        assert!(row.starts_with("子代理运行 · 主任务休眠 00:48 · ") && row.contains("TPS 0"), "{row}");
        let mix = [delegated, task.clone()];
        assert_eq!(timed_breakdown(&ctx, &mix, true), " · 1 运行 · 1 休眠");
        assert_eq!(timed_breakdown(&ctx, &mix, false), " · 1 运行");
        assert_eq!(sleep_seconds(&task, 48_999), Some(1));
        assert_eq!(sleep_seconds(&task, 49_000), None);
        assert_eq!(countdown(3601), "01:00:01");
        assert_eq!(countdown(43_200), "12:00:00");
    }

    #[test]
    fn tps_stays_before_cache_with_or_without_model_in_every_list_detail() {
        let catalog = Catalog::load(std::path::Path::new("nonexistent-preview-locales"));
        let mut task = crate::ui::preview::synthetic(1, 1000);
        task.status = "active";
        task.snapshot.as_mut().unwrap().average_tps = Some(34.2);
        for detail in ["compact", "balanced", "detailed"] {
            for show in [true, false] {
                let mut doc = crate::config::defaults();
                doc["multiTask"]["listDetail"] = serde_json::json!(detail);
                doc["multiTask"]["showAverageTps"] = serde_json::json!(show);
                let settings = Settings::from(&doc);
                for loc in [&catalog.zh, &catalog.en] {
                    let ctx = Ctx { s: &settings, loc, sloc: loc, zh: &catalog.zh, en: &catalog.en, now: 1000, image_available: false };
                    for model in ["gpt-6.3-astra", "", "   "] {
                        task.snapshot.as_mut().unwrap().model = model.into();
                        let text = task_metrics_text(&task, &ctx, true);
                        let row: Vec<_> = text.lines().next().unwrap().split(" · ").collect();
                        let mut i = 1;
                        if !model.trim().is_empty() {
                            assert_eq!(row[i], model);
                            i += 1;
                        }
                        if show {
                            assert_eq!(row[i], "TPS 34.2");
                            i += 1;
                        }
                        assert!(row[i].starts_with(loc.get("cacheHitRate")), "{text}");
                        assert_eq!(text.matches("TPS").count(), usize::from(show));
                        assert_eq!(text.lines().count(), 1 + usize::from(detail == "detailed"));
                    }
                }
            }
        }
    }

    #[test]
    fn compact_readings_keep_window_order_and_do_not_draw_meters() {
        let catalog = Catalog::load(std::path::Path::new("nonexistent-preview-locales"));
        let mut doc = crate::config::defaults();
        doc["mainBubble"]["quotaStyle"] = serde_json::json!("compact");
        let settings = Settings::from(&doc);
        let c = Ctx { s: &settings, loc: &catalog.zh, sloc: &catalog.zh, zh: &catalog.zh, en: &catalog.en, now: 1000, image_available: false };
        let mut tasks: Vec<_> = (1..=3).map(|i| crate::ui::preview::synthetic(i, 1000)).collect();
        tasks[2].source = Source::Dsh;
        let mut snapshot = crate::model::Snapshot { five_hour_remaining: Some(75.0), weekly_remaining: Some(80.0), dsh_balance: Some("¥23.50".into()), ..Default::default() };
        fn text(el: &El) -> Vec<String> {
            assert!(!matches!(el.kind, Kind::Bar { .. }));
            let mut values = if let Kind::Text { text, .. } = &el.kind { vec![text.clone()] } else { Vec::new() };
            for child in &el.children { values.extend(text(child)); }
            values
        }
        let items = quota_items(&c, &snapshot, &Default::default(), &tasks);
        assert_eq!(items.len(), 2);
        assert_eq!(text(&items[0]), ["75%", "/", "80%"]);
        assert_eq!(text(&items[1]), ["¥23.50"]);
        snapshot.weekly_remaining = None;
        assert_eq!(text(&quota_items(&c, &snapshot, &Default::default(), &tasks)[0]), ["5h", "75%"]);
        snapshot.five_hour_remaining = None;
        assert_eq!(quota_items(&c, &snapshot, &Default::default(), &tasks).len(), 1);
        snapshot.weekly_remaining = Some(95.0);
        let mut weekly_settings = settings.clone();
        weekly_settings.main.hide_empty = false;
        let weekly_ctx = Ctx { s: &weekly_settings, ..c };
        assert_eq!(text(&quota_items(&weekly_ctx, &snapshot, &Default::default(), &tasks)[0]), ["周", "95%"]);
        let mut account = crate::engine::AccountView::default();
        let limits = serde_json::json!({"primary":{"windowDurationMins":1440,"usedPercent":2},
            "secondary":{"windowDurationMins":15,"usedPercent":100}});
        account.codex = crate::engine::quota::Allowance::parse(&limits, 1000);
        assert_eq!(text(&quota_items(&weekly_ctx, &snapshot, &account, &tasks)[0]), ["15m","0%","/","1d","98%"]);
        account.codex = crate::engine::quota::Allowance::parse(&serde_json::json!({
            "primary":null, "secondary":null, "credits":{"balance":"25.50"}
        }), 1000);
        assert_eq!(text(&quota_items(&weekly_ctx, &snapshot, &account, &tasks)[0]), ["积分","25.50"]);
        account.codex = crate::engine::quota::Allowance::parse(&serde_json::json!({
            "primary":null,"secondary":null
        }), 1000);
        assert_eq!(quota_items(&weekly_ctx, &snapshot, &account, &tasks).len(), 1);
        doc["mainBubble"]["quotaStyle"] = serde_json::json!("chips");
        let settings = Settings::from(&doc);
        let c = Ctx { s: &settings, loc: &catalog.zh, sloc: &catalog.zh, zh: &catalog.zh, en: &catalog.en, now: 1000, image_available: false };
        snapshot.five_hour_remaining = Some(11.0); snapshot.weekly_remaining = Some(80.0);
        let chips = quota_items(&c, &snapshot, &Default::default(), &tasks);
        assert_eq!(text(&chips[0]), ["Codex 5h", "11%"]);
        assert_eq!(text(&chips[1]), ["Codex 周", "80%"]);
    }

    #[test]
    fn only_live_accounts_appear_in_summary() {
        let catalog = Catalog::load(std::path::Path::new("nonexistent-preview-locales"));
        let settings = Settings::from(&crate::config::defaults());
        let c = Ctx { s: &settings, loc: &catalog.zh, sloc: &catalog.zh, zh: &catalog.zh, en: &catalog.en, now: 1000, image_available: false };
        let snapshot = crate::model::Snapshot::default();
        let mut tasks: Vec<_> = (1..=3).map(|i| crate::ui::preview::synthetic(i, 1000)).collect();
        tasks[1].source = Source::Dsh;
        tasks[1].status = "idle";
        tasks[2].source = Source::Dsh;
        tasks[2].status = "completed";
        let visible = |tasks: &[TaskView]| quota_sources(&c, &snapshot, &Default::default(), tasks).into_iter().map(|s| s.source).collect::<Vec<_>>();
        assert_eq!(visible(&tasks), vec![Source::Codex]);
        tasks[1].status = "waiting";
        assert_eq!(visible(&tasks), vec![Source::Codex, Source::Dsh]);
        tasks[0].status = "completed";
        tasks[1].status = "completed";
        tasks[2].status = "active";
        tasks[2].source = Source::Codex;
        tasks[2].provider = "deepseek".into();
        assert_eq!(visible(&tasks), vec![Source::Dsh]);
        tasks[2].status = "idle";
        assert!(visible(&tasks).is_empty());
    }
}
