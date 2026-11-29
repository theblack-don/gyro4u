use egui::epaint::{PathShape, PathStroke};
use egui::{
    Align2, Color32, CornerRadius, FontId, Image, Painter, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, include_image, pos2, vec2,
};

use crate::app::DS4UApp;
use crate::inputs::*;

include!(concat!(env!("OUT_DIR"), "/svg_coords.rs"));

const SVG_VIEWPORT: f32 = 128.0;

impl DS4UApp {
    pub(crate) fn render_inputs_section(&self, ui: &mut Ui) {
        if self.is_steam() {
            self.render_steam_inputs_section(ui);
            return;
        }
        if self.is_eightbitdo() {
            self.render_eightbitdo_inputs_section(ui);
            return;
        }
        if self.is_nintendo() {
            self.render_nintendo_inputs_section(ui);
            return;
        }
        if self.is_flydigi() {
            self.render_flydigi_inputs_section(ui);
            return;
        }
        if self.is_gamesir() {
            self.render_gamesir_inputs_section(ui);
            return;
        }
        let c = &self.theme.colors;
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("LIVE VISUALISATION")
                    .size(15.0)
                    .strong()
                    .color(c.accent())
                    .extra_letter_spacing(2.0),
            );
            ui.label(
                RichText::new("Physical controller state (pre-remap)")
                    .size(12.0)
                    .italics()
                    .color(c.text_dim()),
            );
        });
        ui.add_space(20.0);

        let state = self.input.controller_state.as_ref();
        let buttons = state.map_or(0, |s| s.buttons);
        let dpad = state.map_or(DPAD_NEUTRAL, |s| s.dpad);
        let l2_raw = state.map_or(0u8, |s| s.l2);
        let r2_raw = state.map_or(0u8, |s| s.r2);
        let lx = state.map_or(0x80u8, |s| s.left_x);
        let ly = state.map_or(0x80u8, |s| s.left_y);
        let rx = state.map_or(0x80u8, |s| s.right_x);
        let ry = state.map_or(0x80u8, |s| s.right_y);
        let _touch_count = state.map_or(0u8, |s| s.touch_count);
        let touch_pts = state.map(|s| &s.touch_points);

        let l3 = buttons & BTN_L3 != 0;
        let r3 = buttons & BTN_R3 != 0;

        let stick_colors = [c.widget_inactive(), c.accent(), c.text()];

        let avail_w = ui.available_width();
        let avail_h = ui.available_height();
        let side = avail_w.min(avail_h).clamp(320.0, 760.0);

        ui.vertical_centered(|ui| {
            let (response, painter) = ui.allocate_painter(vec2(side, side), Sense::hover());
            let canvas = response.rect;
            Image::new(include_image!("../../assets/controller_body.svg"))
                .maintain_aspect_ratio(true)
                .paint_at(ui, canvas);

            let scale = canvas.width() / SVG_VIEWPORT;

            let map = |x: f32, y: f32| -> Pos2 {
                pos2(
                    canvas.min.x + (x / SVG_VIEWPORT) * canvas.width(),
                    canvas.min.y + (y / SVG_VIEWPORT) * canvas.width(),
                )
            };

            let stick_r = 7.0 * scale;

            Self::render_live_stick(
                &painter,
                map(SVG_STICK_L.0, SVG_STICK_L.1),
                stick_r,
                [lx, ly],
                l3,
                self.sticks.left_deadzone,
                stick_colors,
            );
            Self::render_live_stick(
                &painter,
                map(SVG_STICK_R.0, SVG_STICK_R.1),
                stick_r,
                [rx, ry],
                r3,
                self.sticks.right_deadzone,
                stick_colors,
            );

            let shoulder_r = 4.0 * scale;
            Self::render_button(
                &painter,
                map(SVG_L1.0, SVG_L1.1),
                shoulder_r,
                buttons & BTN_L1 != 0,
                c.accent(),
                c.text(),
            );
            Self::render_button(
                &painter,
                map(SVG_R1.0, SVG_R1.1),
                shoulder_r,
                buttons & BTN_R1 != 0,
                c.accent(),
                c.text(),
            );

            let ps_r = 3.0 * scale;
            Self::render_button(
                &painter,
                map(SVG_PS_BTN.0, SVG_PS_BTN.1),
                ps_r,
                buttons & BTN_PS != 0,
                c.accent(),
                c.text(),
            );

            Self::render_button(
                &painter,
                map(SVG_MIC_BTN.0, SVG_MIC_BTN.1),
                2.5 * scale,
                buttons & BTN_MUTE != 0,
                c.accent(),
                c.text(),
            );

            let trig_sz = vec2(6.0 * scale, 14.0 * scale);
            Self::render_trigger_bar(
                &painter,
                map(SVG_L2.0, SVG_L2.1),
                trig_sz,
                l2_raw,
                c.accent(),
            );
            Self::render_trigger_bar(
                &painter,
                map(SVG_R2.0, SVG_R2.1),
                trig_sz,
                r2_raw,
                c.accent(),
            );

            let meta_r = 2.5 * scale;
            Self::render_button(
                &painter,
                map(SVG_CREATE_BTN.0, SVG_CREATE_BTN.1),
                meta_r,
                buttons & BTN_CREATE != 0,
                c.accent(),
                c.text(),
            );
            Self::render_button(
                &painter,
                map(SVG_OPTIONS_BTN.0, SVG_OPTIONS_BTN.1),
                meta_r,
                buttons & BTN_OPTIONS != 0,
                c.accent(),
                c.text(),
            );

            let fb_r = 3.0 * scale;
            Self::render_button(
                &painter,
                map(SVG_SQUARE.0, SVG_SQUARE.1),
                fb_r,
                buttons & BTN_SQUARE != 0,
                c.accent(),
                c.text(),
            );
            Self::render_button(
                &painter,
                map(SVG_CROSS.0, SVG_CROSS.1),
                fb_r,
                buttons & BTN_CROSS != 0,
                c.accent(),
                c.text(),
            );
            Self::render_button(
                &painter,
                map(SVG_CIRCLE.0, SVG_CIRCLE.1),
                fb_r,
                buttons & BTN_CIRCLE != 0,
                c.accent(),
                c.text(),
            );
            Self::render_button(
                &painter,
                map(SVG_TRIANGLE.0, SVG_TRIANGLE.1),
                fb_r,
                buttons & BTN_TRIANGLE != 0,
                c.accent(),
                c.text(),
            );

            let dp_size = 4.0 * scale;
            Self::render_dpad_button(
                &painter,
                map(SVG_DPAD_T.0, SVG_DPAD_T.1),
                dp_size,
                &[DPAD_N, DPAD_NE, DPAD_NW],
                dpad,
                2,
                c.accent(),
                c.text(),
            );
            Self::render_dpad_button(
                &painter,
                map(SVG_DPAD_B.0, SVG_DPAD_B.1),
                dp_size,
                &[DPAD_S, DPAD_SE, DPAD_SW],
                dpad,
                0,
                c.accent(),
                c.text(),
            );
            Self::render_dpad_button(
                &painter,
                map(SVG_DPAD_L.0, SVG_DPAD_L.1),
                dp_size,
                &[DPAD_W, DPAD_NW, DPAD_SW],
                dpad,
                1,
                c.accent(),
                c.text(),
            );
            Self::render_dpad_button(
                &painter,
                map(SVG_DPAD_R.0, SVG_DPAD_R.1),
                dp_size,
                &[DPAD_E, DPAD_NE, DPAD_SE],
                dpad,
                3,
                c.accent(),
                c.text(),
            );

            let edge_r = 3.0 * scale;
            for (bit, pos, label) in [
                (BTN_EDGE_FN_LEFT, SVG_EDGE_FN_L, "Fn L"),
                (BTN_EDGE_FN_RIGHT, SVG_EDGE_FN_R, "Fn R"),
                (BTN_EDGE_PADDLE_LEFT, SVG_EDGE_PADDLE_L, "Paddle L"),
                (BTN_EDGE_PADDLE_RIGHT, SVG_EDGE_PADDLE_R, "Paddle R"),
            ] {
                Self::render_edge_marker(
                    &painter,
                    map(pos.0, pos.1),
                    edge_r,
                    buttons & bit != 0,
                    label,
                    c.accent(),
                    c.text_dim(),
                );
            }

            {
                let tp_w = 46.0;
                let tp_h = 26.0;
                let tp_center = map(SVG_TOUCHPAD.0, SVG_TOUCHPAD.1);
                let tp_rect = Rect::from_center_size(tp_center, vec2(tp_w * scale, tp_h * scale));
                let rounding = CornerRadius::same(3);

                if buttons & BTN_TOUCHPAD != 0 {
                    painter.rect_filled(
                        tp_rect,
                        rounding,
                        Color32::from_rgba_unmultiplied(90, 160, 255, 50),
                    );
                    painter.rect_stroke(
                        tp_rect,
                        rounding,
                        Stroke::new(1.5, c.accent()),
                        StrokeKind::Outside,
                    );
                }

                if let Some(pts) = touch_pts {
                    for pt in pts.iter().filter(|p| p.active) {
                        let svgx = SVG_TOUCHPAD.0 - tp_w * 0.5
                            + (pt.x as f32 / TOUCHPAD_MAX_X as f32) * tp_w;
                        let svgy = SVG_TOUCHPAD.1 - tp_h * 0.5
                            + (pt.y as f32 / TOUCHPAD_MAX_Y as f32) * tp_h;
                        let dot = map(svgx, svgy);
                        painter.circle_filled(dot, 2.5 * scale, c.accent());
                        painter.circle_stroke(dot, 2.5 * scale, Stroke::new(0.8, Color32::WHITE));
                    }
                }
            }
        });
    }

    pub(crate) fn render_eightbitdo_inputs_section(&self, ui: &mut Ui) {
        let c = &self.theme.colors;
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("LIVE VISUALISATION")
                    .size(15.0)
                    .strong()
                    .color(c.accent())
                    .extra_letter_spacing(2.0),
            );
            ui.label(
                RichText::new("8BitDo Pro 3 physical state (pre-remap)")
                    .size(12.0)
                    .italics()
                    .color(c.text_dim()),
            );
        });
        ui.add_space(20.0);

        let width = ui.available_width().min(760.0).clamp(320.0, 760.0);
        let state = self.input.controller_state.unwrap_or_default();
        ui.vertical_centered(|ui| {
            let height = width * crate::ui::eightbitdo_layout::VIEWBOX_H
                / crate::ui::eightbitdo_layout::VIEWBOX_W;
            let (response, painter) = ui.allocate_painter(vec2(width, height), Sense::hover());
            let layout = crate::ui::eightbitdo_layout::EightBitDoLayout::fit(response.rect);
            crate::ui::eightbitdo::paint(
                ui,
                &painter,
                &layout,
                Some(&state),
                None,
                None,
                self.abxy_layout(),
                c,
            );
        });
    }

    pub(crate) fn render_nintendo_inputs_section(&self, ui: &mut Ui) {
        let c = &self.theme.colors;
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("LIVE VISUALISATION")
                    .size(15.0)
                    .strong()
                    .color(c.accent())
                    .extra_letter_spacing(2.0),
            );
            ui.label(
                RichText::new("Nintendo Switch Pro physical state (pre-remap)")
                    .size(12.0)
                    .italics()
                    .color(c.text_dim()),
            );
        });
        ui.add_space(20.0);

        let width = ui.available_width().min(760.0).clamp(320.0, 760.0);
        let state = self.input.controller_state.unwrap_or_default();
        ui.vertical_centered(|ui| {
            let height = width * crate::ui::switch_pro_layout::VIEWBOX_H
                / crate::ui::switch_pro_layout::VIEWBOX_W;
            let (response, painter) = ui.allocate_painter(vec2(width, height), Sense::hover());
            let layout = crate::ui::switch_pro_layout::SwitchProLayout::fit(response.rect);
            crate::ui::switch_pro::paint(ui, &painter, &layout, Some(&state), None, None, c);
        });
    }

    pub(crate) fn render_flydigi_inputs_section(&self, ui: &mut Ui) {
        let c = &self.theme.colors;
        let kind = self.controller_kind.unwrap_or(ControllerKind::FlydigiApex5);
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("LIVE VISUALISATION")
                    .size(15.0)
                    .strong()
                    .color(c.accent())
                    .extra_letter_spacing(2.0),
            );
            ui.label(
                RichText::new(format!("{} physical state (pre-remap)", kind.label()))
                    .size(12.0)
                    .italics()
                    .color(c.text_dim()),
            );
        });
        ui.add_space(20.0);

        let width = ui.available_width().min(760.0).clamp(320.0, 760.0);
        let state = self.input.controller_state.unwrap_or_default();
        ui.vertical_centered(|ui| {
            if kind.is_vader5() {
                let height = width * crate::ui::vader5_layout::VIEWBOX_H
                    / crate::ui::vader5_layout::VIEWBOX_W;
                let (response, painter) = ui.allocate_painter(vec2(width, height), Sense::hover());
                let layout = crate::ui::vader5_layout::Vader5Layout::fit(response.rect);
                crate::ui::vader5::paint(ui, &painter, &layout, Some(&state), None, None, c);
            } else {
                let height =
                    width * crate::ui::apex5_layout::VIEWBOX_H / crate::ui::apex5_layout::VIEWBOX_W;
                let (response, painter) = ui.allocate_painter(vec2(width, height), Sense::hover());
                let layout = crate::ui::apex5_layout::Apex5Layout::fit(response.rect);
                crate::ui::apex5::paint(ui, &painter, &layout, Some(&state), None, None, c);
            }
        });
    }

    pub(crate) fn render_gamesir_inputs_section(&self, ui: &mut Ui) {
        let c = &self.theme.colors;
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("LIVE VISUALISATION")
                    .size(15.0)
                    .strong()
                    .color(c.accent())
                    .extra_letter_spacing(2.0),
            );
            ui.label(
                RichText::new("GameSir Tarantula Pro physical state (pre-remap)")
                    .size(12.0)
                    .italics()
                    .color(c.text_dim()),
            );
        });
        ui.add_space(20.0);

        let width = ui.available_width().min(760.0).clamp(320.0, 760.0);
        let state = self.input.controller_state.unwrap_or_default();
        ui.vertical_centered(|ui| {
            let height = width * crate::ui::tarantula_layout::VIEWBOX_H
                / crate::ui::tarantula_layout::VIEWBOX_W;
            let (response, painter) = ui.allocate_painter(vec2(width, height), Sense::hover());
            let layout = crate::ui::tarantula_layout::TarantulaLayout::fit(response.rect);
            crate::ui::tarantula::paint(ui, &painter, &layout, Some(&state), None, None, c);
        });
    }

    fn cubic_bezier(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, steps: usize) -> Vec<Pos2> {
        let mut pts = Vec::with_capacity(steps + 1);

        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;

            let x = u * u * u * p0.x
                + 3.0 * u * u * t * p1.x
                + 3.0 * u * t * t * p2.x
                + t * t * t * p3.x;

            let y = u * u * u * p0.y
                + 3.0 * u * u * t * p1.y
                + 3.0 * u * t * t * p2.y
                + t * t * t * p3.y;

            pts.push(Pos2::new(x, y));
        }

        pts
    }

    fn render_dpad_button(
        p: &Painter,
        center: Pos2,
        radius: f32,
        dpad: &[u8; 3],
        dpad_active: u8,
        rotation: u8,
        accent_color: Color32,
        stroke_color: Color32,
    ) {
        let mut points = Vec::new();

        let w = radius;
        let h = radius;

        let cx = center.x;
        let cy = center.y;

        let left = cx - w * 0.5;
        let right = cx + w * 0.5;
        let top = cy - h * 0.5;
        let bot = cy + h * 0.5;

        let tip = Pos2::new(cx, top - h * 0.6);

        let p0 = Pos2::new(left, top);
        let p1 = Pos2::new(cx, tip.y);
        let p2 = Pos2::new(right, top);

        points.push(p0);

        points.extend(Self::cubic_bezier(
            p0,
            Pos2::new(left, top - h * 0.2),
            Pos2::new(cx - w * 0.2, tip.y),
            p1,
            10,
        ));

        points.extend(Self::cubic_bezier(
            p1,
            Pos2::new(cx + w * 0.2, tip.y),
            Pos2::new(right, top - h * 0.2),
            p2,
            10,
        ));

        points.push(Pos2::new(right, bot));
        points.push(Pos2::new(left, bot));

        let rot = rotation % 4;

        for p in &mut points {
            let dx = p.x - center.x;
            let dy = p.y - center.y;

            let (rx, ry) = match rot {
                0 => (dx, dy),
                1 => (-dy, dx),
                2 => (-dx, -dy),
                3 => (dy, -dx),
                _ => unreachable!(),
            };

            p.x = center.x + rx;
            p.y = center.y + ry;
        }

        let s = PathShape {
            points,
            closed: true,
            fill: if dpad.contains(&dpad_active) {
                accent_color
            } else {
                Color32::TRANSPARENT
            },
            stroke: PathStroke::new(1.0, stroke_color),
        };

        p.add(s);
    }

    fn render_trigger_bar(
        p: &Painter,
        anchor: Pos2,
        size: Vec2,
        analog: u8,
        accent_color: Color32,
    ) {
        let rect = Rect::from_min_size(pos2(anchor.x - size.x * 0.5, anchor.y), size);
        let rounding = CornerRadius::same(2);

        p.rect_filled(rect, rounding, Color32::from_gray(35));

        let fill_h = (analog as f32 / 255.0) * size.y;
        if fill_h > 0.5 {
            let fill_rect =
                Rect::from_min_size(pos2(rect.min.x, rect.max.y - fill_h), vec2(size.x, fill_h));
            p.rect_filled(fill_rect, rounding, accent_color);
        }

        p.rect_stroke(
            rect,
            rounding,
            Stroke::new(1.0, Color32::WHITE),
            egui::StrokeKind::Outside,
        );
    }

    fn render_button(
        p: &Painter,
        center: Pos2,
        radius: f32,
        pressed: bool,
        accent_color: Color32,
        stroke_color: Color32,
    ) {
        let fill = if pressed {
            accent_color
        } else {
            Color32::TRANSPARENT
        };

        p.circle_filled(center, radius, fill);
        p.circle_stroke(center, radius, Stroke::new(1.5, stroke_color));
    }

    fn render_edge_marker(
        p: &Painter,
        center: Pos2,
        radius: f32,
        pressed: bool,
        label: &str,
        accent_color: Color32,
        dim_color: Color32,
    ) {
        p.circle_filled(
            center,
            radius,
            if pressed {
                accent_color
            } else {
                Color32::TRANSPARENT
            },
        );

        let ring: Vec<Pos2> = (0..=24)
            .map(|i| {
                let a = i as f32 / 24.0 * std::f32::consts::TAU;
                center + vec2(a.cos(), a.sin()) * (radius + 2.0)
            })
            .collect();
        let stroke = if pressed {
            Stroke::new(1.6_f32, accent_color)
        } else {
            Stroke::new(1.0_f32, dim_color)
        };
        p.extend(egui::Shape::dashed_line(&ring, stroke, 4.0, 3.0));

        if pressed {
            p.circle_filled(center, (radius * 0.35).max(1.0), Color32::WHITE);
        }

        let font = ((radius / 3.0) * 6.5).clamp(9.0, 12.0);
        p.text(
            center + vec2(0.0, radius + 6.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(font),
            if pressed { accent_color } else { dim_color },
        );
    }

    fn render_live_stick(
        p: &Painter,
        center: Pos2,
        radius: f32,
        raw: [u8; 2],
        pressed: bool,
        deadzone: f32,
        colors: [Color32; 3],
    ) {
        p.circle_filled(
            center,
            radius,
            if pressed {
                colors[1]
            } else {
                Color32::TRANSPARENT
            },
        );
        p.circle_stroke(center, radius, egui::Stroke::new(1.0, Color32::WHITE));

        if deadzone > 0.0 {
            p.circle_filled(
                center,
                radius * deadzone.clamp(0.0, 1.0),
                Color32::from_rgba_unmultiplied(200, 50, 50, 60),
            );
        }

        let nx = (raw[0] as f32 - 128.0) / 128.0;
        let ny = (raw[1] as f32 - 128.0) / 128.0;
        let dot_r = (radius * 0.28).clamp(4.0, 10.0);
        let inset = dot_r + 2.0;
        let dot = pos2(
            center.x + nx * (radius - inset),
            center.y + ny * (radius - inset),
        );
        p.circle_filled(dot, dot_r, colors[0]);
        p.circle_stroke(dot, dot_r, egui::Stroke::new(1.0, colors[2]));
    }
}
