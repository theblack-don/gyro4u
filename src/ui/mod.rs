use eframe::App;
use egui::{
    CentralPanel, Color32, Image, Margin, RichText, SidePanel, TopBottomPanel, Ui,
    containers::Frame, include_image,
};
use std::time::{Duration, Instant};

use crate::app::DS4UApp;
use crate::inputs::ControllerState;
use crate::state::Section;
use crate::style::apply_style;

pub mod apex5;
pub mod apex5_layout;
pub mod audio;
pub mod eightbitdo;
pub mod eightbitdo_layout;
pub mod firmware;
pub mod gyroscope;
pub mod haptics;
pub mod inputs;
pub mod lightbar;
pub mod mapping;
#[cfg(test)]
mod model_art_tests;
pub mod navigation;
pub mod onboard;
pub mod profiles;
pub mod settings;
pub mod sidebar;
pub mod steam;
pub mod steam_layout;
pub mod sticks;
pub mod switch_pro;
pub mod switch_pro_layout;
pub mod tarantula;
pub mod tarantula_layout;
pub mod touchpad;
pub mod triggers;
pub mod vader5;
pub mod vader5_layout;
pub mod widgets;

impl DS4UApp {
    fn render_main(&mut self, ui: &mut Ui) {
        if !self.section_visible(self.active_section) {
            self.active_section = Section::Inputs;
        }
        egui::ScrollArea::vertical().show(ui, |ui| match self.active_section {
            Section::Lightbar => self.render_lightbar_section(ui),
            Section::Triggers => self.render_triggers_section(ui),
            Section::Sticks => self.render_sticks_section(ui),
            Section::Haptics => self.render_haptics_settings(ui),
            Section::Audio => self.render_audio_settings(ui),
            Section::Advanced => self.render_advanced(ui),
            Section::Inputs => self.render_inputs_section(ui),
            Section::Mapping => self.render_mapping_section(ui),
            Section::Onboard => self.render_onboard_section(ui),
            Section::Settings => self.render_settings_section(ui),
            Section::Gyroscope => self.render_gyroscope_section(ui),
            Section::Touchpad => self.render_touchpad_section(ui),
            Section::Profiles => self.render_profiles_section(ui),
        });
    }

    fn render_connection(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            let time = ui.input(|i| i.time);
            let pulse = (time * 2.0).sin() * 0.3 + 0.7;
            let alpha = (pulse * 255.0) as u8;
            let c = &self.theme.colors;

            let controller_pic = Image::new(include_image!("../../assets/controller.svg"))
                .maintain_aspect_ratio(true)
                .max_width(350.0)
                .tint(Color32::from_white_alpha(alpha));

            ui.add(controller_pic);

            ui.label(
                RichText::new("Connect your controller")
                    .size(32.0)
                    .color(c.text()),
            );

            ui.add_space(20.0);

            ui.label(
                RichText::new(
                    "DualSense / DualSense Edge via USB or Bluetooth, Steam Controller (2026) \
                     via USB, Bluetooth, or puck/receiver, Nintendo Switch Pro Controller in \
                     Switch Pro mode, 8BitDo Pro 3 via USB-C or Bluetooth in D mode, or GameSir \
                     Tarantula Pro via its 2.4 GHz dongle in XInput/PC mode",
                )
                .size(16.0)
                .color(c.text_dim()),
            );

            ui.add_space(15.0);

            ui.horizontal(|ui| {
                ui.add_space(ui.available_width() / 2.0 - 100.0);

                let spinner = egui::Spinner::new().size(16.0).color(c.accent());

                ui.add(spinner);

                ui.label(
                    RichText::new("Searching for controllers...")
                        .size(14.0)
                        .color(c.accent()),
                );
            });
        });
    }
}

impl App for DS4UApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.egui_ctx = Some(ctx.clone());
        self.poll_onboard_job();
        if self.onboard_job_active() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if !self.is_connected() {
            if self.last_connection_check.elapsed() > Duration::from_millis(200) {
                self.check_for_controller();
            }
            ctx.request_repaint_after_secs(0.2);
        } else {
            let needs_input = matches!(
                self.active_section,
                Section::Inputs
                    | Section::Mapping
                    | Section::Sticks
                    | Section::Touchpad
                    | Section::Gyroscope
            );
            let want_poll = !self.firmware.updating
                && !self.onboard_job_active()
                && (!self.haptic_stream_active() || self.is_steam());

            if want_poll {
                if !self.input.polling {
                    self.start_input_polling();
                }

                let states: Vec<ControllerState> = self
                    .input
                    .state_rx
                    .as_ref()
                    .map(|rx| rx.try_iter().collect())
                    .unwrap_or_default();

                if let Some(mut state) = states.into_iter().last() {
                    if needs_input && !self.using_daemon() {
                        self.input_transform.apply_axes(&mut state);
                    }
                    self.input.controller_state = Some(state);
                    self.input.last_state_at = Instant::now();
                }
            } else if self.input.polling {
                self.stop_input_polling();
            }
            self.handle_binding_capture(ctx);
            self.handle_controller_nav(ctx);

            if needs_input || self.active_section == Section::Haptics {
                ctx.request_repaint();
            }

            if self.last_connection_check.elapsed() > Duration::from_secs(1) {
                self.last_connection_check = Instant::now();
                self.check_controller_connection();
            }

            if self.pending_controller_target.is_some() {
                if self.using_daemon()
                    && self.last_connection_check.elapsed() > Duration::from_millis(250)
                {
                    self.last_connection_check = Instant::now();
                    self.check_controller_connection();
                }
                ctx.request_repaint_after(Duration::from_millis(150));
            }

            if self.last_battery_update.elapsed() > Duration::from_secs(2) {
                self.update_battery();
            }

            if !needs_input && self.active_section != Section::Haptics {
                ctx.request_repaint_after_secs(2.0);
            }
        }

        self.check_firmware_progress();

        if self.theme.id == crate::platform::noctalia::ID
            && let Some(theme) = self.theme_manager.poll_noctalia()
        {
            self.theme = theme;
        }

        apply_style(ctx, &self.theme);

        let c = self.theme.colors.clone();
        TopBottomPanel::top("statusbar")
            .exact_height(40.0)
            .frame(
                Frame::NONE
                    .fill(c.window_bg())
                    .inner_margin(Margin {
                        left: 32,
                        right: 32,
                        top: 0,
                        bottom: 0,
                    })
                    .stroke(egui::Stroke::new(1.0, crate::ui::widgets::sep_color(&c))),
            )
            .show(ctx, |ui| self.render_statusbar(ui));

        SidePanel::left("ds_sidebar")
            .exact_width(200.0)
            .resizable(false)
            .frame(Frame::NONE.fill(c.panel_bg()))
            .show(ctx, |ui| self.render_sidebar(ui));

        if self.is_connected() {
            TopBottomPanel::top("header")
                .exact_height(58.0)
                .frame(
                    Frame::NONE
                        .fill(c.window_bg())
                        .inner_margin(Margin::symmetric(28, 0))
                        .stroke(egui::Stroke::new(1.0, crate::ui::widgets::sep_color(&c))),
                )
                .show(ctx, |ui| self.render_header(ui));
        }

        self.focus_begin_frame(ctx);
        CentralPanel::default()
            .frame(Frame::NONE.fill(c.window_bg()))
            .show(ctx, |ui| {
                let bg = ui.available_rect_before_wrap();
                crate::ui::widgets::paint_dotgrid(ui, bg);
                if self.is_connected() || self.active_section == Section::Settings {
                    self.render_main(ui);
                } else {
                    self.render_connection(ui);
                }
            });
        self.focus_end_frame(ctx);

        if self.firmware.updating {
            ctx.request_repaint();
        }
    }
}
