//! Shared Nintendo Switch Pro geometry and hit testing for the live and mapping
//! views. Coordinates mirror `assets/switch_pro.svg` (160 x 105 viewBox).

use egui::{Pos2, Rect, vec2};

use crate::inputs::Button;

pub const VIEWBOX_W: f32 = 160.0;
pub const VIEWBOX_H: f32 = 105.0;

/// Small system buttons stay selectable when the diagram is narrow.
pub const MIN_HIT_RADIUS_PX: f32 = 9.0;

#[derive(Clone, Copy, Debug)]
pub struct SwitchProRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl SwitchProRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[cfg(test)]
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    fn distance(&self, point: (f32, f32)) -> f32 {
        let dx = (self.x - point.0).max(point.0 - (self.x + self.w)).max(0.0);
        let dy = (self.y - point.1).max(point.1 - (self.y + self.h)).max(0.0);
        (dx * dx + dy * dy).sqrt()
    }

    #[cfg(test)]
    fn bounds(&self) -> Self {
        *self
    }

    #[cfg(test)]
    fn overlaps(&self, other: &Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

pub const ZL_RECT: SwitchProRect = SwitchProRect::new(29.0, 3.0, 26.0, 5.0);
pub const ZR_RECT: SwitchProRect = SwitchProRect::new(105.0, 3.0, 26.0, 5.0);
pub const L1_RECT: SwitchProRect = SwitchProRect::new(31.0, 9.5, 22.0, 4.5);
pub const R1_RECT: SwitchProRect = SwitchProRect::new(107.0, 9.5, 22.0, 4.5);

#[cfg(test)]
pub const DPAD_CENTER: (f32, f32) = (42.0, 38.0);
#[cfg(test)]
pub const DPAD_ART_RADIUS: f32 = 8.2;
pub const DPAD_HIT_RADIUS: f32 = 2.8;
pub const DPAD_UP: (f32, f32) = (42.0, 31.6);
pub const DPAD_RIGHT: (f32, f32) = (48.4, 38.0);
pub const DPAD_DOWN: (f32, f32) = (42.0, 44.4);
pub const DPAD_LEFT: (f32, f32) = (35.6, 38.0);

/// Switch face layout: Triangle/X top, Square/Y left, Circle/A right,
/// Cross/B bottom.
pub const FACE_RADIUS: f32 = 4.6;
pub const FACE_HIT_RADIUS: f32 = 4.3;
pub const FACE_X: (f32, f32) = (118.0, 26.0);
pub const FACE_Y: (f32, f32) = (107.0, 38.0);
pub const FACE_A: (f32, f32) = (129.0, 38.0);
pub const FACE_B: (f32, f32) = (118.0, 50.0);

pub const LEFT_STICK: (f32, f32) = (57.0, 63.0);
pub const RIGHT_STICK: (f32, f32) = (103.0, 63.0);
pub const STICK_RADIUS: f32 = 9.5;
pub const STICK_HIT_RADIUS: f32 = 9.5;
pub const DIGITAL_DIR_RADIUS: f32 = 1.6;

pub const LEFT_STICK_UP: (f32, f32) = (57.0, 50.6);
pub const LEFT_STICK_RIGHT: (f32, f32) = (69.4, 63.0);
pub const LEFT_STICK_DOWN: (f32, f32) = (57.0, 75.4);
pub const LEFT_STICK_LEFT: (f32, f32) = (44.6, 63.0);
pub const RIGHT_STICK_UP: (f32, f32) = (103.0, 50.6);
pub const RIGHT_STICK_RIGHT: (f32, f32) = (115.4, 63.0);
pub const RIGHT_STICK_DOWN: (f32, f32) = (103.0, 75.4);
pub const RIGHT_STICK_LEFT: (f32, f32) = (90.6, 63.0);

pub const MINUS_PILL: SwitchProRect = SwitchProRect::new(71.0, 24.0, 7.0, 2.8);
pub const PLUS_PILL: SwitchProRect = SwitchProRect::new(82.0, 24.0, 7.0, 2.8);
pub const HOME_CENTER: (f32, f32) = (80.0, 51.0);
pub const HOME_RADIUS: f32 = 3.0;
pub const CAPTURE_RECT: SwitchProRect = SwitchProRect::new(65.0, 46.5, 6.0, 6.0);

#[derive(Clone, Copy, Debug)]
pub enum SwitchProShape {
    Circle { center: (f32, f32), radius: f32 },
    Rect(SwitchProRect),
}

impl SwitchProShape {
    #[cfg(test)]
    pub fn center(&self) -> (f32, f32) {
        match self {
            Self::Circle { center, .. } => *center,
            Self::Rect(rect) => rect.center(),
        }
    }

    #[cfg(test)]
    fn bounds(&self) -> SwitchProRect {
        match self {
            Self::Circle { center, radius } => SwitchProRect::new(
                center.0 - radius,
                center.1 - radius,
                radius * 2.0,
                radius * 2.0,
            ),
            Self::Rect(rect) => rect.bounds(),
        }
    }

    #[cfg(test)]
    fn overlaps(&self, other: &Self) -> bool {
        self.bounds().overlaps(&other.bounds())
    }

    fn distance(&self, point: (f32, f32)) -> f32 {
        match self {
            Self::Circle { center, .. } => {
                ((point.0 - center.0).powi(2) + (point.1 - center.1).powi(2)).sqrt()
            }
            Self::Rect(rect) => rect.distance(point),
        }
    }

    fn reach(&self, min_radius: f32) -> f32 {
        match self {
            Self::Circle { radius, .. } => radius.max(min_radius),
            Self::Rect(_) => min_radius,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SwitchProHotspot {
    pub button: Button,
    pub shape: SwitchProShape,
}

const fn circle(button: Button, center: (f32, f32), radius: f32) -> SwitchProHotspot {
    SwitchProHotspot {
        button,
        shape: SwitchProShape::Circle { center, radius },
    }
}

const fn rect(button: Button, rect: SwitchProRect) -> SwitchProHotspot {
    SwitchProHotspot {
        button,
        shape: SwitchProShape::Rect(rect),
    }
}

pub const SWITCH_PRO_HOTSPOTS: &[SwitchProHotspot] = &[
    rect(Button::L2, ZL_RECT),
    rect(Button::R2, ZR_RECT),
    rect(Button::L1, L1_RECT),
    rect(Button::R1, R1_RECT),
    circle(Button::DPadUp, DPAD_UP, DPAD_HIT_RADIUS),
    circle(Button::DPadRight, DPAD_RIGHT, DPAD_HIT_RADIUS),
    circle(Button::DPadDown, DPAD_DOWN, DPAD_HIT_RADIUS),
    circle(Button::DPadLeft, DPAD_LEFT, DPAD_HIT_RADIUS),
    circle(Button::Triangle, FACE_X, FACE_HIT_RADIUS),
    circle(Button::Square, FACE_Y, FACE_HIT_RADIUS),
    circle(Button::Circle, FACE_A, FACE_HIT_RADIUS),
    circle(Button::Cross, FACE_B, FACE_HIT_RADIUS),
    circle(Button::L3, LEFT_STICK, STICK_HIT_RADIUS),
    circle(Button::R3, RIGHT_STICK, STICK_HIT_RADIUS),
    circle(Button::LeftStickUp, LEFT_STICK_UP, DIGITAL_DIR_RADIUS),
    circle(Button::LeftStickRight, LEFT_STICK_RIGHT, DIGITAL_DIR_RADIUS),
    circle(Button::LeftStickDown, LEFT_STICK_DOWN, DIGITAL_DIR_RADIUS),
    circle(Button::LeftStickLeft, LEFT_STICK_LEFT, DIGITAL_DIR_RADIUS),
    circle(Button::RightStickUp, RIGHT_STICK_UP, DIGITAL_DIR_RADIUS),
    circle(
        Button::RightStickRight,
        RIGHT_STICK_RIGHT,
        DIGITAL_DIR_RADIUS,
    ),
    circle(Button::RightStickDown, RIGHT_STICK_DOWN, DIGITAL_DIR_RADIUS),
    circle(Button::RightStickLeft, RIGHT_STICK_LEFT, DIGITAL_DIR_RADIUS),
    rect(Button::Create, MINUS_PILL),
    rect(Button::Options, PLUS_PILL),
    circle(Button::PS, HOME_CENTER, HOME_RADIUS),
    rect(Button::Capture, CAPTURE_RECT),
];

#[derive(Clone, Copy, Debug)]
pub struct SwitchProLayout {
    origin: Pos2,
    scale: f32,
}

impl SwitchProLayout {
    pub fn fit(rect: Rect) -> Self {
        let scale = (rect.width() / VIEWBOX_W).min(rect.height() / VIEWBOX_H);
        let size = vec2(VIEWBOX_W * scale, VIEWBOX_H * scale);
        Self {
            origin: rect.center() - size * 0.5,
            scale,
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn art_rect(&self) -> Rect {
        Rect::from_min_size(self.origin, vec2(VIEWBOX_W, VIEWBOX_H) * self.scale)
    }

    pub fn point(&self, (x, y): (f32, f32)) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }

    pub fn view_pos(&self, point: Pos2) -> (f32, f32) {
        let local = (point - self.origin) / self.scale;
        (local.x, local.y)
    }

    pub fn rect(&self, rect: SwitchProRect) -> Rect {
        Rect::from_min_size(
            self.point((rect.x, rect.y)),
            vec2(rect.w, rect.h) * self.scale,
        )
    }

    /// Nearest hotspot; small controls keep a minimum screen-space reach.
    pub fn hit_test(&self, point: Pos2) -> Option<Button> {
        let view = self.view_pos(point);
        let min_radius = MIN_HIT_RADIUS_PX / self.scale.max(f32::EPSILON);
        let mut best: Option<(f32, Button)> = None;

        for hotspot in SWITCH_PRO_HOTSPOTS {
            let reach = hotspot.shape.reach(min_radius);
            let distance = hotspot.shape.distance(view);
            if distance > reach {
                continue;
            }
            let score = distance / reach;
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, hotspot.button));
            }
        }

        best.map(|(_, button)| button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::ControllerKind;
    use crate::ui::model_art_tests::{assert_circle, assert_no_text, assert_rect, assert_viewbox};
    use egui::pos2;
    use std::collections::HashSet;

    const SVG: &str = include_str!("../../assets/switch_pro.svg");

    #[test]
    fn svg_art_matches_layout_constants() {
        assert_viewbox(SVG, VIEWBOX_W, VIEWBOX_H);
        assert_no_text(SVG);

        for (id, rect) in [
            ("switchpro-zl", ZL_RECT),
            ("switchpro-zr", ZR_RECT),
            ("switchpro-l1", L1_RECT),
            ("switchpro-r1", R1_RECT),
            ("switchpro-minus", MINUS_PILL),
            ("switchpro-plus", PLUS_PILL),
            ("switchpro-capture", CAPTURE_RECT),
        ] {
            assert_rect(SVG, id, rect.x, rect.y, rect.w, rect.h);
        }

        for (id, (cx, cy), radius) in [
            ("switchpro-dpad", DPAD_CENTER, DPAD_ART_RADIUS),
            ("switchpro-stick-l", LEFT_STICK, STICK_RADIUS),
            ("switchpro-stick-r", RIGHT_STICK, STICK_RADIUS),
            ("switchpro-face-x", FACE_X, FACE_RADIUS),
            ("switchpro-face-y", FACE_Y, FACE_RADIUS),
            ("switchpro-face-a", FACE_A, FACE_RADIUS),
            ("switchpro-face-b", FACE_B, FACE_RADIUS),
            ("switchpro-home", HOME_CENTER, HOME_RADIUS),
        ] {
            assert_circle(SVG, id, cx, cy, radius);
        }
    }

    fn layout() -> SwitchProLayout {
        SwitchProLayout::fit(Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(760.0, 760.0 * VIEWBOX_H / VIEWBOX_W),
        ))
    }

    #[test]
    fn fit_preserves_aspect_ratio_and_centers_in_non_square_canvas() {
        let layout =
            SwitchProLayout::fit(Rect::from_min_size(pos2(10.0, 20.0), vec2(700.0, 400.0)));
        let art = layout.art_rect();
        assert!((art.width() / art.height() - VIEWBOX_W / VIEWBOX_H).abs() < 1e-4);
        assert!((art.center().x - 360.0).abs() < 1e-4);
        assert!((art.center().y - 220.0).abs() < 1e-4);
        assert!((layout.scale() - 400.0 / VIEWBOX_H).abs() < 1e-4);
    }

    #[test]
    fn hotspots_cover_every_nintendo_target_once() {
        let hotspots: HashSet<Button> = SWITCH_PRO_HOTSPOTS.iter().map(|h| h.button).collect();
        let targets: HashSet<Button> = ControllerKind::SwitchPro
            .target_buttons()
            .iter()
            .copied()
            .collect();
        for target in &targets {
            assert!(hotspots.contains(target), "{target:?}");
        }
        for dir in [
            Button::LeftStickUp,
            Button::LeftStickDown,
            Button::LeftStickLeft,
            Button::LeftStickRight,
            Button::RightStickUp,
            Button::RightStickDown,
            Button::RightStickLeft,
            Button::RightStickRight,
        ] {
            assert!(hotspots.contains(&dir), "{dir:?}");
        }
        assert_eq!(SWITCH_PRO_HOTSPOTS.len(), targets.len() + 8);
    }

    #[test]
    fn hotspots_stay_inside_viewbox() {
        for hotspot in SWITCH_PRO_HOTSPOTS {
            let bounds = hotspot.shape.bounds();
            assert!(
                bounds.x >= 0.0 && bounds.x + bounds.w <= VIEWBOX_W,
                "{:?} x",
                hotspot.button
            );
            assert!(
                bounds.y >= 0.0 && bounds.y + bounds.h <= VIEWBOX_H,
                "{:?} y",
                hotspot.button
            );
        }
    }

    #[test]
    fn hotspot_bounds_do_not_overlap() {
        for (index, first) in SWITCH_PRO_HOTSPOTS.iter().enumerate() {
            for second in &SWITCH_PRO_HOTSPOTS[index + 1..] {
                assert!(
                    !first.shape.overlaps(&second.shape),
                    "{} and {} overlap",
                    first.button.label(),
                    second.button.label()
                );
            }
        }
    }

    #[test]
    fn hit_testing_returns_the_expected_button_at_each_center() {
        let layout = layout();
        for hotspot in SWITCH_PRO_HOTSPOTS {
            let center = layout.point(hotspot.shape.center());
            assert_eq!(
                layout.hit_test(center),
                Some(hotspot.button),
                "{} at its center",
                hotspot.button.label()
            );
        }
    }

    #[test]
    fn small_controls_keep_a_minimum_hit_reach() {
        let layout = SwitchProLayout::fit(Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(320.0, 320.0 * VIEWBOX_H / VIEWBOX_W),
        ));
        let minus = layout.point(MINUS_PILL.center());
        assert_eq!(
            layout.hit_test(minus + vec2(3.0, 0.0)),
            Some(Button::Create)
        );
        let capture = layout.point(CAPTURE_RECT.center());
        assert_eq!(
            layout.hit_test(capture + vec2(0.0, 3.0)),
            Some(Button::Capture)
        );
    }
}
