//! Front-view painting for the Nintendo Switch Pro Controller. Geometry and
//! hit testing live in `switch_pro_layout`; the SVG asset uses the same
//! coordinates.

use egui::{
    Align2, Color32, CornerRadius, FontId, Image, Painter, Stroke, StrokeKind, Ui, include_image,
    vec2,
};

use crate::inputs::*;
use crate::theme::ThemeColors;
use crate::ui::switch_pro_layout::*;
use crate::ui::widgets::accent_alpha;

pub(crate) fn paint(
    ui: &mut Ui,
    painter: &Painter,
    layout: &SwitchProLayout,
    state: Option<&ControllerState>,
    selected: Option<Button>,
    hovered: Option<Button>,
    c: &ThemeColors,
) {
    Image::new(include_image!("../../assets/switch_pro.svg"))
        .maintain_aspect_ratio(true)
        .paint_at(ui, layout.art_rect());

    let has_live_state = state.is_some();
    let state = state.copied().unwrap_or_default();
    paint_overlays(
        painter,
        layout,
        &state,
        has_live_state,
        selected,
        hovered,
        c,
    );
}

fn scaled_font(scale: f32, base: f32, min: f32, max: f32) -> FontId {
    FontId::proportional((base * scale).clamp(min, max))
}

fn scaled_corner(scale: f32, units: f32) -> CornerRadius {
    CornerRadius::same((units * scale).round().clamp(0.0, 255.0) as u8)
}

#[allow(clippy::too_many_arguments)]
fn paint_overlays(
    painter: &Painter,
    layout: &SwitchProLayout,
    state: &ControllerState,
    has_live_state: bool,
    selected: Option<Button>,
    hovered: Option<Button>,
    c: &ThemeColors,
) {
    let scale = layout.scale();
    let accent = c.accent();
    let white = Color32::from_white_alpha(235);
    let dim = Color32::from_white_alpha(165);

    for (rect, button, label) in [
        (ZL_RECT, Button::L2, "ZL"),
        (ZR_RECT, Button::R2, "ZR"),
        (L1_RECT, Button::L1, "L"),
        (R1_RECT, Button::R1, "R"),
    ] {
        let rect = layout.rect(rect);
        let pressed = button.is_pressed(state);
        let fill = if pressed {
            accent_alpha(c, 190)
        } else {
            Color32::from_black_alpha(65)
        };
        painter.rect_filled(rect, scaled_corner(scale, 3.0), fill);
        painter.rect_stroke(
            rect,
            scaled_corner(scale, 3.0),
            Stroke::new(1.0_f32, dim),
            StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            scaled_font(scale, 2.2, 8.0, 13.0),
            if pressed { white } else { dim },
        );
    }

    for (button, center) in [
        (Button::DPadUp, DPAD_UP),
        (Button::DPadRight, DPAD_RIGHT),
        (Button::DPadDown, DPAD_DOWN),
        (Button::DPadLeft, DPAD_LEFT),
    ] {
        if button.is_pressed(state) {
            painter.circle_filled(
                layout.point(center),
                DPAD_HIT_RADIUS * scale,
                accent_alpha(c, 190),
            );
        }
    }

    for (button, center) in [
        (Button::Triangle, FACE_X),
        (Button::Square, FACE_Y),
        (Button::Circle, FACE_A),
        (Button::Cross, FACE_B),
    ] {
        let center = layout.point(center);
        if button.is_pressed(state) {
            painter.circle_filled(center, FACE_RADIUS * scale, accent_alpha(c, 140));
        }
        painter.text(
            center,
            Align2::CENTER_CENTER,
            button.device_label(ControllerKind::SwitchPro),
            scaled_font(scale, 2.8, 9.0, 14.0),
            white,
        );
    }

    for (button, center, raw, label) in [
        (Button::L3, LEFT_STICK, (state.left_x, state.left_y), "L3"),
        (
            Button::R3,
            RIGHT_STICK,
            (state.right_x, state.right_y),
            "R3",
        ),
    ] {
        let center = layout.point(center);
        let radius = STICK_RADIUS * scale;
        if button.is_pressed(state) {
            painter.circle_stroke(center, radius + 2.0, Stroke::new(2.0_f32, accent));
        }
        if has_live_state {
            let nx = (raw.0 as f32 - 128.0) / 128.0;
            let ny = (raw.1 as f32 - 128.0) / 128.0;
            let dot = center + vec2(nx, ny) * (radius * 0.55);
            let dot_radius = (radius * 0.22).max(3.0);
            painter.circle_filled(dot, dot_radius, white);
            painter.circle_stroke(
                dot,
                dot_radius,
                Stroke::new(1.0_f32, Color32::from_black_alpha(180)),
            );
        }
        if button.is_pressed(state) {
            painter.text(
                if button == Button::L3 {
                    center + vec2(-(radius + 5.0), 0.0)
                } else {
                    center + vec2(radius + 5.0, 0.0)
                },
                if button == Button::L3 {
                    Align2::RIGHT_CENTER
                } else {
                    Align2::LEFT_CENTER
                },
                label,
                scaled_font(scale, 2.2, 8.0, 12.0),
                dim,
            );
        }
    }

    for (rect, button) in [(MINUS_PILL, Button::Create), (PLUS_PILL, Button::Options)] {
        if button.is_pressed(state) {
            painter.rect_filled(
                layout.rect(rect),
                scaled_corner(scale, 1.4),
                accent_alpha(c, 190),
            );
        }
    }

    if Button::PS.is_pressed(state) {
        painter.circle_filled(
            layout.point(HOME_CENTER),
            HOME_RADIUS * scale,
            accent_alpha(c, 175),
        );
    }
    if Button::Capture.is_pressed(state) {
        painter.rect_filled(
            layout.rect(CAPTURE_RECT),
            scaled_corner(scale, 1.2),
            accent_alpha(c, 175),
        );
    }

    for hotspot in SWITCH_PRO_HOTSPOTS {
        let is_selected = selected == Some(hotspot.button);
        let is_hovered = hovered == Some(hotspot.button);
        if !is_selected && !is_hovered {
            continue;
        }
        let color = if is_selected {
            accent
        } else {
            Color32::from_white_alpha(220)
        };
        let width = if is_selected { 2.0_f32 } else { 1.2_f32 };

        match hotspot.shape {
            SwitchProShape::Circle { center, radius } => {
                let center = layout.point(center);
                let radius = match hotspot.button {
                    Button::Triangle | Button::Square | Button::Circle | Button::Cross => {
                        FACE_RADIUS
                    }
                    Button::L3 | Button::R3 => STICK_RADIUS,
                    Button::PS => HOME_RADIUS,
                    _ => radius,
                };
                painter.circle_stroke(center, radius * scale + 2.5, Stroke::new(width, color));
            }
            SwitchProShape::Rect(rect) => {
                painter.rect_stroke(
                    layout.rect(rect).expand(1.5),
                    scaled_corner(scale, 3.0),
                    Stroke::new(width, color),
                    StrokeKind::Outside,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn svg_asset_parses_with_the_svg_renderer() {
        let bytes = include_bytes!("../../assets/switch_pro.svg");
        let image = egui_extras::image::load_svg_bytes(bytes, &Default::default())
            .expect("Switch Pro SVG should parse");
        assert!(image.size[0] > 0 && image.size[1] > 0);
    }
}
