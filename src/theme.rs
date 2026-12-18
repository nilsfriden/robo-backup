//! The look shared by the Nils apps: colors, fonts and a few small widgets.
//! Follows Windows between the dark and the light theme.
#![allow(dead_code)] // the same file is used by several apps

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, TextStyle, Theme, Ui};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub well: Color32,
    pub control: Color32,
    /// Outline of a button. The same as `control` where the fill is enough.
    pub control_line: Color32,
    pub control_hover: Color32,
    pub track: Color32,
    pub line: Color32,
    pub line_strong: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    /// Amber as text or line.
    pub accent_text: Color32,
    /// Selected row.
    pub accent_soft: Color32,
    pub ok: Color32,
    pub ok_bg: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub error: Color32,
    pub error_bg: Color32,
}

const fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const DARK: Palette = Palette {
    bg: c(0x1A1A1C),
    well: c(0x111113),
    control: c(0x2C2C30),
    control_line: c(0x2C2C30),
    control_hover: c(0x38383D),
    track: c(0x3E3E43),
    line: c(0x2C2C30),
    line_strong: c(0x6A6A70),
    text: c(0xEDEDEA),
    muted: c(0xA3A3A8),
    accent: c(0xF2A541),
    on_accent: c(0x1A1A1C),
    accent_text: c(0xF2A541),
    accent_soft: c(0x3A2E1C),
    ok: c(0x8FD6A5),
    ok_bg: c(0x1B2E22),
    warn: c(0xF0C46A),
    warn_bg: c(0x3B3118),
    error: c(0xF19A96),
    error_bg: c(0x45201F),
};

pub const LIGHT: Palette = Palette {
    bg: c(0xF5F5F4),
    well: c(0xFFFFFF),
    control: c(0xFFFFFF),
    control_line: c(0xD9D9D6),
    control_hover: c(0xECECEA),
    track: c(0xD4D4D1),
    line: c(0xDEDEDB),
    line_strong: c(0x85858A),
    text: c(0x1B1B1D),
    muted: c(0x5E5E63),
    accent: c(0xF2A541),
    on_accent: c(0x1A1A1C),
    accent_text: c(0x8A5200),
    accent_soft: c(0xFBEBD0),
    ok: c(0x1E6B3A),
    ok_bg: c(0xE3F3E8),
    warn: c(0x8A5A00),
    warn_bg: c(0xFBF0D9),
    error: c(0xA32D2D),
    error_bg: c(0xFBE6E5),
};

pub fn palette(ui: &Ui) -> &'static Palette {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

/// Fonts and both themes. Call once, before the first frame.
pub fn apply(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let mut add = |name: &str, data: egui::FontData| f.font_data.insert(name.into(), Arc::new(data));
    // Inter with fixed-width digits (design-system/tools/tabular_digits.py), so numbers that tick stay put.
    add("inter", egui::FontData::from_static(include_bytes!("../assets/fonts/Inter-400.ttf")));
    add("inter500", egui::FontData::from_static(include_bytes!("../assets/fonts/Inter-500.ttf")));
    add("inter600", egui::FontData::from_static(include_bytes!("../assets/fonts/Inter-600.ttf")));
    // Only for the lines of the log.
    add("mono", egui::FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")));
    // For letters the bundled fonts don't have, in file and folder names.
    let segoe = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf").ok();
    let has_segoe = segoe.is_some();
    if let Some(b) = segoe {
        add("segoe", egui::FontData::from_owned(b));
    }
    let builtin = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (family, first) in [(FontFamily::Proportional, "inter"), (medium(), "inter500"), (semibold(), "inter600"), (FontFamily::Monospace, "mono")] {
        let mut list = vec![first.to_string()];
        if has_segoe {
            list.push("segoe".into());
        }
        list.extend(builtin.iter().cloned());
        f.families.insert(family, list);
    }
    ctx.set_fonts(f);

    for (theme, p) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |s| style(s, p));
    }
}

fn style(s: &mut egui::Style, p: &Palette) {
    s.text_styles = [
        (TextStyle::Heading, FontId::new(17.0, semibold())),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, medium())),
        (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)), // the log; one smaller, so it looks the size of the Inter around it
    ]
    .into();
    s.drag_value_text_style = TextStyle::Body; // a number you can change is a value, not a button
    s.spacing.item_spacing = egui::vec2(8.0, 8.0);
    s.spacing.button_padding = egui::vec2(12.0, 6.0);
    s.spacing.interact_size.y = 30.0;
    s.spacing.icon_width = 16.0;
    s.spacing.icon_width_inner = 8.0;
    s.spacing.icon_spacing = 8.0;

    let v = &mut s.visuals;
    v.panel_fill = p.bg;
    v.window_fill = p.control;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = p.well;
    v.faint_bg_color = p.control;
    v.code_bg_color = p.well;
    v.weak_text_color = Some(p.muted);
    v.hyperlink_color = p.muted;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent_text); // focus ring of text fields
    v.indent_has_left_vline = false;

    let w = &mut v.widgets;
    for (state, fill, border, text) in [
        (&mut w.noninteractive, p.bg, p.line, p.text),
        (&mut w.inactive, p.control, p.control_line, p.text),
        (&mut w.hovered, p.control_hover, p.line_strong, p.text),
        (&mut w.active, p.track, p.line_strong, p.text),
        (&mut w.open, p.control_hover, p.line_strong, p.text),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, border);
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = CornerRadius::same(6);
        state.expansion = 0.0;
    }
}

/// Controls you type in or tick get a border that can be seen.
pub fn field_borders(ui: &mut Ui) {
    let line = palette(ui).line_strong;
    ui.visuals_mut().widgets.inactive.bg_stroke.color = line;
}

/// Buttons on a card with the `control` fill: one step lighter than the card,
/// or the dark theme would show their label only.
pub fn on_card(ui: &mut Ui) {
    let p = palette(ui);
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.weak_bg_fill = p.control_hover;
    w.hovered.weak_bg_fill = p.track;
}

/// Headline of a status card, name of a sidebar item.
pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, semibold()))
}

/// Section label and status token.
pub fn label(text: &str, color: Color32) -> RichText {
    RichText::new(text).font(FontId::new(12.0, medium())).color(color)
}

/// A line of the log, as the program wrote it. The only text in the mono face.
pub fn data(text: impl Into<String>) -> RichText {
    RichText::new(text).monospace()
}

/// Label of a button: Inter 500. egui 0.37 does not use the Button text style for it.
fn button_text(text: &str) -> RichText {
    RichText::new(text).font(FontId::new(13.0, medium()))
}

pub fn button(text: &str) -> egui::Button<'static> {
    egui::Button::new(button_text(text))
}

pub fn primary(ui: &Ui, text: &str) -> egui::Button<'static> {
    let p = palette(ui);
    egui::Button::new(button_text(text).color(p.on_accent)).fill(p.accent).stroke(Stroke::new(1.0, p.accent_text))
}

/// Checkboxes drawn inside get the small corner.
pub fn checks<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for state in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            state.corner_radius = CornerRadius::same(4);
        }
        add(ui)
    })
    .inner
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// Section                            [right]
pub fn section<R>(ui: &mut Ui, text: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = 18.0;
        let p = palette(ui);
        ui.label(label(text, p.muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right).inner
    })
    .inner
}

/// A section that folds. Remembers whether it was open while the app runs.
pub fn fold(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, text: &str, default_open: bool, force_open: bool, add: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    let id = ui.make_persistent_id(id);
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, default_open);
    if force_open {
        state.set_open(true);
    }
    let row = ui
        .scope_builder(egui::UiBuilder::new().id_salt(id).sense(egui::Sense::click()), |ui| {
            ui.style_mut().interaction.selectable_labels = false;
            let hovered = ui.response().hovered();
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 18.0;
                let p = palette(ui);
                let color = if hovered { p.text } else { p.muted };
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                let pts = if state.is_open() {
                    vec![egui::pos2(r.left(), r.top() + 1.5), egui::pos2(r.right(), r.top() + 1.5), egui::pos2(r.center().x, r.bottom() - 1.0)]
                } else {
                    vec![egui::pos2(r.left() + 1.5, r.top()), egui::pos2(r.right() - 1.0, r.center().y), egui::pos2(r.left() + 1.5, r.bottom())]
                };
                ui.painter().add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
                ui.label(label(text, color));
            });
        })
        .response;
    if row.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        state.toggle(ui);
    }
    state.show_body_unindented(ui, add);
}

/// Sunken box that holds a list or a log.
pub fn well<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui);
    egui::Frame::new()
        .fill(p.well)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(6.0)
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// One row of a list.
pub const ROW: f32 = 28.0;

pub fn list_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_height(ROW);
        add(ui)
    });
}

/// A cell of fixed width, so columns line up between rows.
pub fn cell(ui: &mut Ui, width: f32, text: RichText) -> egui::Response {
    ui.allocate_ui_with_layout(egui::vec2(width, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(width);
        ui.add(egui::Label::new(text).truncate())
    })
    .inner
}

/// A cell for a number or a size: set against the right edge, so the digits line up.
pub fn cell_right(ui: &mut Ui, width: f32, text: RichText) -> egui::Response {
    ui.allocate_ui_with_layout(egui::vec2(width, 18.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.set_min_width(width);
        ui.add(egui::Label::new(text).truncate())
    })
    .inner
}

/// A 6px bar. The text that goes with it is up to the caller.
pub fn bar(ui: &mut Ui, frac: f32, fill: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 3.0, palette(ui).track);
    let mut done = r;
    done.set_width(r.width() * frac.clamp(0.0, 1.0));
    ui.painter().rect_filled(done, 3.0, fill);
    resp
}

/// A 6px bar in parts, left to right, each part a share of the whole (a drive:
/// what's on it, by kind). Rounded only at the outer ends.
pub fn bar_parts(ui: &mut Ui, parts: &[(f32, Color32)]) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 3.0, palette(ui).track);
    let shown: Vec<(f32, Color32)> = parts.iter().map(|&(f, c)| (r.width() * f.clamp(0.0, 1.0), c)).filter(|(w, _)| *w >= 0.5).collect();
    let mut x = r.left();
    for (n, &(w, fill)) in shown.iter().enumerate() {
        let w = w.min(r.right() - x);
        if w <= 0.0 {
            break;
        }
        let left = if n == 0 { 3 } else { 0 };
        let right = if n + 1 == shown.len() || x + w >= r.right() - 0.5 { 3 } else { 0 };
        let seg = egui::Rect::from_min_size(egui::pos2(x, r.top()), egui::vec2(w, r.height()));
        ui.painter().rect_filled(seg, CornerRadius { nw: left, sw: left, ne: right, se: right }, fill);
        x += w;
    }
    resp
}

/// Shorten a path from the start, so its end stays visible.
pub fn fit_path(ui: &Ui, path: &str, width: f32) -> String {
    if ui.is_sizing_pass() {
        return path.to_string();
    }
    fit_start(ui, path, &TextStyle::Body.resolve(ui.style()), width)
}

/// Shorten any text from the start until it fits.
pub fn fit_start(ui: &Ui, text: &str, font: &FontId, width: f32) -> String {
    ui.ctx().fonts_mut(|f| {
        let mut room = width;
        let mut fits = 0;
        for c in text.chars().rev() {
            room -= f.glyph_width(font, c);
            if room < 0.0 {
                break;
            }
            fits += 1;
        }
        let n = text.chars().count();
        // The dots take about two letters.
        if fits == n { text.into() } else { format!("…{}", text.chars().skip(n - fits + 2.min(fits)).collect::<String>()) }
    })
}

pub fn strong_font(size: f32) -> FontId {
    FontId::new(size, semibold())
}

/// Paint the title bar in the window's own color, so the two read as one
/// surface. Windows 11; older versions ignore it.
#[cfg(windows)]
pub fn title_bar(ui: &Ui) {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::EnumThreadWindows;

    static DONE: AtomicU8 = AtomicU8::new(0);
    let dark = ui.visuals().dark_mode;
    if DONE.swap(1 + dark as u8, Relaxed) == 1 + dark as u8 {
        return;
    }
    unsafe extern "system" fn each(window: HWND, color: LPARAM) -> i32 {
        let color = color as u32;
        DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR as u32, &color as *const u32 as *const _, 4);
        1
    }
    let bg = palette(ui).bg;
    let colorref = (bg.b() as isize) << 16 | (bg.g() as isize) << 8 | bg.r() as isize;
    unsafe {
        EnumThreadWindows(GetCurrentThreadId(), Some(each), colorref);
    }
}

#[cfg(not(windows))]
pub fn title_bar(_ui: &Ui) {}
