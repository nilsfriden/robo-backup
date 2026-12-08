//! The look shared by the Nils apps: colors, fonts and a few small widgets.
//! Follows Windows between the dark and the light theme.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, TextStyle, Theme, Ui};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub well: Color32,
    pub control: Color32,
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
    bg: c(0x16181D),
    well: c(0x0B0C0E),
    control: c(0x1F2228),
    control_hover: c(0x2C3037),
    track: c(0x3A3D44),
    line: c(0x2A2D33),
    line_strong: c(0x6B6F78),
    text: c(0xECEAE5),
    muted: c(0x9A9BA0),
    accent: c(0xF2A541),
    on_accent: c(0x16181D),
    accent_text: c(0xF2A541),
    accent_soft: c(0x3A2C1A),
    ok: c(0x8FD6A5),
    ok_bg: c(0x1D3527),
    warn: c(0xF0C46A),
    warn_bg: c(0x3B3118),
    error: c(0xF19A96),
    error_bg: c(0x45201F),
};

pub const LIGHT: Palette = Palette {
    bg: c(0xF4F3F0),
    well: c(0xFFFFFF),
    control: c(0xFFFFFF),
    control_hover: c(0xECEAE5),
    track: c(0xD3D1CC),
    line: c(0xDAD8D3),
    line_strong: c(0x85888F),
    text: c(0x1B1D22),
    muted: c(0x5C5E66),
    accent: c(0xF2A541),
    on_accent: c(0x16181D),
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

/// Fonts and both themes. Call once, before the first frame.
pub fn apply(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let mut add = |name: &str, data: egui::FontData| f.font_data.insert(name.into(), Arc::new(data));
    add("jost", egui::FontData::from_static(include_bytes!("../assets/fonts/Jost-400.ttf")));
    add("jost600", egui::FontData::from_static(include_bytes!("../assets/fonts/Jost-600.ttf")));
    add("mono", egui::FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")));
    // For letters the bundled fonts don't have, in file and folder names.
    let segoe = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf").ok();
    let has_segoe = segoe.is_some();
    if let Some(b) = segoe {
        add("segoe", egui::FontData::from_owned(b));
    }
    let builtin = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (family, first) in [(FontFamily::Proportional, "jost"), (semibold(), "jost600"), (FontFamily::Monospace, "mono")] {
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
        (TextStyle::Heading, FontId::new(18.0, semibold())),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Monospace)),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();
    s.spacing.item_spacing = egui::vec2(8.0, 8.0);
    s.spacing.button_padding = egui::vec2(12.0, 5.0);
    s.spacing.interact_size.y = 28.0;
    s.spacing.icon_width = 16.0;
    s.spacing.icon_width_inner = 8.0;
    s.spacing.icon_spacing = 8.0;

    let v = &mut s.visuals;
    v.panel_fill = p.bg;
    v.window_fill = p.control;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(6);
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
        (&mut w.inactive, p.control, p.line, p.text),
        (&mut w.hovered, p.control_hover, p.line_strong, p.text),
        (&mut w.active, p.track, p.line_strong, p.text),
        (&mut w.open, p.control_hover, p.line_strong, p.text),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, border);
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = CornerRadius::same(3);
        state.expansion = 0.0;
    }
}

/// Controls you type in or tick get a border that can be seen.
pub fn field_borders(ui: &mut Ui) {
    let line = palette(ui).line_strong;
    ui.visuals_mut().widgets.inactive.bg_stroke.color = line;
}

pub fn mono(text: impl Into<String>) -> RichText {
    RichText::new(text).monospace()
}

pub fn mono_small(text: impl Into<String>) -> RichText {
    RichText::new(text).monospace().size(12.0)
}

/// Headline of a status card, name of a sidebar item.
pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, semibold()))
}

/// Section label and status token: small spaced capitals.
pub fn caps(text: &str, color: Color32) -> RichText {
    RichText::new(text.to_uppercase()).monospace().size(11.0).extra_letter_spacing(0.9).color(color)
}

pub fn primary(ui: &Ui, text: &str) -> egui::Button<'static> {
    let p = palette(ui);
    egui::Button::new(mono(text).color(p.on_accent)).fill(p.accent).stroke(Stroke::new(1.0, p.accent))
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// SECTION -------------------------- [right]
pub fn section<R>(ui: &mut Ui, text: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = 18.0;
        let p = palette(ui);
        ui.label(caps(text, p.muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let r = right(ui);
            hairline(ui);
            r
        })
        .inner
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
                ui.label(caps(text, color));
                hairline(ui);
            });
        })
        .response;
    if row.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        state.toggle(ui);
    }
    state.show_body_unindented(ui, add);
}

fn hairline(ui: &mut Ui) {
    let w = ui.available_width().max(0.0);
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), egui::Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, palette(ui).line));
}

/// Sunken box that holds a list or a log.
pub fn well<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui);
    egui::Frame::new()
        .fill(p.well)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(3.0)
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// One row of a list, 26 high.
pub fn list_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_height(26.0);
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

/// A 4px bar. The text that goes with it is up to the caller.
pub fn bar(ui: &mut Ui, frac: f32, fill: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 2.0, palette(ui).track);
    let mut done = r;
    done.set_width(r.width() * frac.clamp(0.0, 1.0));
    ui.painter().rect_filled(done, 2.0, fill);
    resp
}

/// Shorten a path from the start, so its end stays visible.
pub fn fit_path(ui: &Ui, path: &str, width: f32) -> String {
    let one = 13.0 * 0.6; // every JetBrains Mono character is 0.6 wide
    let room = (width / one).floor().max(2.0) as usize;
    let n = path.chars().count();
    if n <= room || ui.is_sizing_pass() {
        return path.to_string();
    }
    format!("…{}", path.chars().skip(n - room + 1).collect::<String>())
}
