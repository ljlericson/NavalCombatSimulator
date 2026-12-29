//! How the user interface looks: like the consoles in a ship's combat information
//! centre. Colours, letters, and the widgets that egui doesn't have.

use std::sync::Arc;

use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    Painter, Pos2, Rect, Response, RichText, Sense, Shadow, Stroke, StrokeKind, TextStyle, Ui,
    vec2,
};

pub const BACK: Color32 = Color32::from_rgba_premultiplied(7, 14, 21, 236);
/// For cards and rows on a panel.
pub const CARD: Color32 = Color32::from_rgb(17, 29, 39);
pub const CARD_HOVERED: Color32 = Color32::from_rgb(28, 48, 62);
pub const EDGE: Color32 = Color32::from_rgb(42, 68, 82);
pub const ACCENT: Color32 = Color32::from_rgb(104, 208, 235);
/// Behind the choice that is made.
pub const CHOSEN: Color32 = Color32::from_rgb(22, 82, 102);
pub const TEXT: Color32 = Color32::from_rgb(206, 219, 227);
pub const DIM: Color32 = Color32::from_rgb(126, 149, 162);
pub const GOOD: Color32 = Color32::from_rgb(112, 208, 142);
pub const GO: Color32 = Color32::from_rgb(24, 98, 62);
pub const DANGER: Color32 = Color32::from_rgb(122, 32, 28);

const HEIGHT: f32 = 26.0;

/// The font for titles and numbers on the map.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

/// Give everything egui draws this look.
pub fn apply(context: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, bytes) in [
        (
            "barlow",
            &include_bytes!("../assets/fonts/Barlow-Medium.ttf")[..],
        ),
        (
            "chakra",
            &include_bytes!("../assets/fonts/ChakraPetch-SemiBold.ttf")[..],
        ),
    ] {
        let data = Arc::new(FontData::from_static(bytes));
        fonts.font_data.insert(name.into(), data);
    }
    // The fonts that come with egui stay behind them, for signs they don't have.
    let usual = fonts.families.entry(FontFamily::Proportional).or_default();
    let mut titles = usual.clone();
    usual.insert(0, "barlow".into());
    titles.insert(0, "chakra".into());
    let family = FontFamily::Name("display".into());
    fonts.families.insert(family, titles);
    context.set_fonts(fonts);

    context.set_theme(egui::Theme::Dark);
    context.all_styles_mut(|style| {
        let body = |size| FontId::new(size, FontFamily::Proportional);
        style.text_styles = [
            (TextStyle::Small, body(12.0)),
            (TextStyle::Body, body(14.5)),
            (TextStyle::Button, body(14.5)),
            (TextStyle::Heading, display(18.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(6.0, 5.0);
        spacing.button_padding = vec2(8.0, 3.0);
        spacing.window_margin = Margin::same(10);
        spacing.interact_size.y = 22.0;
        spacing.slider_rail_height = 4.0;
        // Panels may become as tall as the window. egui stops at 400 points.
        spacing.default_area_size = vec2(600.0, 4000.0);

        let visuals = &mut style.visuals;
        let corners = CornerRadius::same(2);
        visuals.window_fill = BACK;
        visuals.panel_fill = BACK;
        visuals.window_stroke = Stroke::new(1.0, EDGE);
        visuals.window_corner_radius = corners;
        visuals.menu_corner_radius = corners;
        visuals.window_shadow = Shadow {
            offset: [0, 3],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(110),
        };
        visuals.popup_shadow = visuals.window_shadow;
        visuals.window_highlight_topmost = false;
        visuals.extreme_bg_color = Color32::from_rgb(4, 9, 14);
        visuals.faint_bg_color = CARD;
        visuals.weak_text_color = Some(DIM);
        visuals.selection.bg_fill = CHOSEN;
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.slider_trailing_fill = true;

        let widgets = &mut visuals.widgets;
        for (widget, fill, edge, text) in [
            (&mut widgets.noninteractive, BACK, EDGE, TEXT),
            (&mut widgets.inactive, CARD, EDGE, TEXT),
            (&mut widgets.hovered, CARD_HOVERED, ACCENT, Color32::WHITE),
            (&mut widgets.active, CHOSEN, ACCENT, Color32::WHITE),
            (&mut widgets.open, CARD_HOVERED, ACCENT, Color32::WHITE),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0, edge);
            widget.fg_stroke = Stroke::new(1.0, text);
            widget.corner_radius = corners;
            widget.expansion = 0.0;
        }
    });
}

/// The frame of a panel. Add `brackets` once its size is known.
pub fn frame() -> Frame {
    Frame::new()
        .fill(BACK)
        .stroke(Stroke::new(1.0, EDGE))
        .corner_radius(2)
        .inner_margin(10)
}

/// Goes first on a panel with a part that scrolls and may be this tall. Otherwise
/// egui never makes the panel taller than it was in the last frame.
pub fn make_room(ui: &mut Ui, height: f32) {
    const TITLE: f32 = 40.0;
    ui.set_max_height(height + TITLE);
}

/// Marks the corners of a panel, as on a display.
pub fn brackets(context: &egui::Context, panel: &Response, color: Color32) {
    const LENGTH: f32 = 11.0;
    let rect = panel.rect.shrink(0.5);
    let painter = context.layer_painter(panel.layer_id);
    let stroke = Stroke::new(2.0, color);
    for (corner, x, y) in [
        (rect.left_top(), 1.0, 1.0),
        (rect.right_top(), -1.0, 1.0),
        (rect.left_bottom(), 1.0, -1.0),
        (rect.right_bottom(), -1.0, -1.0),
    ] {
        let ends = [
            corner + vec2(x * LENGTH, 0.0),
            corner,
            corner + vec2(0.0, y * LENGTH),
        ];
        painter.line(ends.to_vec(), stroke);
    }
}

pub fn title(text: impl Into<String>) -> RichText {
    let text = text.into().to_uppercase();
    RichText::new(text).font(display(15.0)).color(ACCENT)
}

/// A small heading with a line behind it.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        let text = text.to_uppercase();
        ui.label(RichText::new(text).font(display(11.5)).color(ACCENT));
        let rect = ui.available_rect_before_wrap();
        let line = Stroke::new(1.0, EDGE);
        ui.painter().hline(rect.x_range(), rect.center().y, line);
        ui.allocate_space(vec2(rect.width(), 1.0));
    });
}

/// One of several choices next to each other, with what they are about in front
/// of them. Each has a value, a name and an explanation. Returns the new choice.
pub fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    current: Option<T>,
    choices: &[(T, &str, &str)],
) -> Option<T> {
    const LABEL: f32 = 62.0;
    let mut chosen = None;
    ui.horizontal(|ui| {
        if !label.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(LABEL, HEIGHT - 2.0), Sense::hover());
            let font = TextStyle::Body.resolve(ui.style());
            let at = rect.left_center();
            ui.painter()
                .text(at, Align2::LEFT_CENTER, label, font, TEXT);
        }
        ui.spacing_mut().item_spacing.x = 2.0;
        let count = choices.len() as f32;
        let width = (ui.available_width() - 2.0 * (count - 1.0)) / count;
        for &(value, name, hint) in choices {
            let is_current = current == Some(value);
            let button = egui::Button::selectable(is_current, name)
                .frame_when_inactive(true)
                .min_size(vec2(width, HEIGHT - 2.0));
            let button = ui.add_sized([width, HEIGHT - 2.0], button);
            if button.on_hover_text(hint).clicked() && !is_current {
                chosen = Some(value);
            }
        }
    });
    chosen
}

/// A button as wide as the space that is left.
pub fn wide_button(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    let size = [ui.available_width(), HEIGHT];
    ui.add_sized(size, egui::Button::new(text))
}

/// The same for what matters most.
pub fn main_button(ui: &mut Ui, text: &str, fill: Color32, width: f32) -> Response {
    let text = RichText::new(text).strong().color(Color32::WHITE);
    let stroke = Stroke::new(1.0, fill.gamma_multiply(1.8).to_opaque());
    ui.add_sized(
        [width, HEIGHT + 4.0],
        egui::Button::new(text).fill(fill).stroke(stroke),
    )
}

/// A thin bar that is this full.
pub fn meter(ui: &mut Ui, share: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 1.0, CARD_HOVERED);
    let mut full = rect;
    full.set_width(rect.width() * share.clamp(0.0, 1.0));
    ui.painter().rect_filled(full, 1.0, color);
}

/// A word in a small box. Returns where it ends.
pub fn tag(painter: &Painter, right_top: Pos2, text: &str, color: Color32) -> f32 {
    let galley = painter.layout_no_wrap(text.to_string(), display(9.5), color);
    let size = galley.size() + vec2(8.0, 2.0);
    let rect = Rect::from_min_size(right_top - vec2(size.x, 0.0), size);
    painter.rect(
        rect,
        2.0,
        color.gamma_multiply(0.16),
        Stroke::new(1.0, color.gamma_multiply(0.6)),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + vec2(4.0, 1.0), galley, color);
    rect.left()
}
