//! GameSir Tarantula Pro onboard configuration page.

use std::time::Instant;

use egui::{Color32, RichText, Stroke, Ui};

use crate::app::DS4UApp;
use crate::gamesir_config::{self, FirmwareSupport, GameSirWritePlan, MappingIntent, MotionIntent};
use crate::state::OnboardConfirm;
use crate::theme::ThemeColors;
use crate::ui::widgets::{accent_alpha, with_alpha};

enum OnboardAction {
    Read,
    StartDaemon,
    StopDaemon,
    Refresh,
}

impl DS4UApp {
    pub(crate) fn render_onboard_section(&mut self, ui: &mut Ui) {
        self.refresh_onboard_backup(false);

        let c = self.theme.colors.clone();
        let daemon_alive = self.daemon_process_alive();
        let detached = self.daemon_detached();
        let direct = self.controller.is_some() && !self.using_daemon();
        let job_active = self.onboard_job_active();
        let job_label = self.onboard.job.as_ref().map(|job| match job.kind {
            crate::state::OnboardJobKind::Read => "Reading onboard configuration",
            crate::state::OnboardJobKind::Write => "Writing onboard configuration",
            crate::state::OnboardJobKind::Restore => "Restoring last onboard backup",
        });
        let snapshot = self.onboard.snapshot.clone();
        let backup = self.onboard.backup.clone();
        let outcome = self.onboard.outcome.clone();
        let support = snapshot
            .as_ref()
            .map(|snapshot| gamesir_config::firmware_support(snapshot.firmware));
        let projection = snapshot.as_ref().map(|before| {
            gamesir_config::build_projection(
                &self.remap.bindings,
                &self.remap.layers,
                &self.gyro.mouse,
                before,
            )
        });
        let preview_plan = match (&projection, &snapshot) {
            (Some(projection), Some(before)) => Some(projection.write_plan(before)),
            _ => None,
        };
        let layer_extras: Vec<&str> = gamesir_config::GameSirExtra::ALL
            .iter()
            .filter(|extra| {
                self.remap.layers.iter().any(|layer| {
                    layer
                        .bindings
                        .get(&extra.button())
                        .is_some_and(|slots| !slots.is_empty())
                })
            })
            .map(|extra| extra.label())
            .collect();
        let read_enabled = direct && !daemon_alive && !job_active;
        let firmware_writable = !matches!(support, Some(FirmwareSupport::Blocked));
        let write_enabled = read_enabled
            && snapshot.is_some()
            && firmware_writable
            && preview_plan.as_ref().is_some_and(|plan| !plan.is_empty());
        let restore_enabled =
            read_enabled && snapshot.is_some() && backup.is_some() && firmware_writable;

        let mut action = None;
        let mut open_confirm = None;

        if daemon_alive {
            let (title, body) = if detached {
                (
                    "Daemon running - app detached (read/write disabled)",
                    "The gyro4u daemon owns the controller while its process is running, even in \
                     detached mode. Onboard keyboard/mouse output is hidden and onboard mappings \
                     are not active in games. Stop the daemon before reading or writing.",
                )
            } else {
                (
                    "Host mode - daemon running",
                    "Onboard keyboard/mouse output is hidden and onboard mappings are not active \
                     in games; host mappings win. Stop the daemon to read or write the onboard \
                     configuration.",
                )
            };
            if banner(
                ui,
                &c,
                title,
                body,
                c.warning(),
                Some(("Stop daemon", !job_active)),
            ) {
                action = Some(OnboardAction::StopDaemon);
            }
        } else {
            let body = "The daemon is stopped. Onboard mappings control the controller directly \
                        and keep working without gyro4u running. Start the daemon to use host \
                        mappings.";
            if banner(
                ui,
                &c,
                "Onboard mode - daemon stopped",
                body,
                c.success(),
                Some(("Start daemon", !job_active)),
            ) {
                action = Some(OnboardAction::StartDaemon);
            }
        }

        section_title(ui, &c, "Status");
        match snapshot.as_ref() {
            Some(snapshot) => {
                let (support_text, color) = match support {
                    Some(FirmwareSupport::Verified) => ("verified", c.success()),
                    Some(FirmwareSupport::Untested) => {
                        ("untested - writes need an explicit override", c.warning())
                    }
                    Some(FirmwareSupport::Blocked) => {
                        ("unsupported major - writes blocked", c.error())
                    }
                    None => ("", c.text_dim()),
                };
                info_row(
                    ui,
                    &c,
                    "Firmware",
                    &format!(
                        "{} (0x{:04x}) - {support_text}",
                        gamesir_config::firmware_label(snapshot.firmware),
                        snapshot.firmware
                    ),
                    color,
                );
            }
            None => info_row(ui, &c, "Firmware", "Not read yet", c.text_dim()),
        }
        info_row(
            ui,
            &c,
            "Last read",
            &instant_age(self.onboard.read_at),
            c.text_dim(),
        );
        match backup.as_ref() {
            Some(backup) => info_row(
                ui,
                &c,
                "Backup",
                &format!(
                    "{} (firmware {})",
                    age_label(backup.captured_at),
                    gamesir_config::firmware_label(backup.firmware)
                ),
                c.text_dim(),
            ),
            None => info_row(ui, &c, "Backup", "None", c.text_dim()),
        }
        info_row(
            ui,
            &c,
            "Scope",
            "Active config page 0 only. Profiles, banks, layers, long press, double tap, macro \
             steps, turbo settings, and per-game switching are not read or written.",
            c.text_dim(),
        );
        if !layer_extras.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(26.0);
                ui.label(
                    RichText::new(format!(
                        "Layer bindings for {} are host-only and are not stored on the controller.",
                        layer_extras.join(", ")
                    ))
                    .size(12.0)
                    .color(c.warning()),
                );
            });
        }

        if let Some(projection) = projection.as_ref() {
            section_title(ui, &c, "Extra buttons");
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                egui::Grid::new("gyro4u_onboard_projection")
                    .num_columns(5)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        for header in [
                            "Source",
                            "Profile binding",
                            "Device now",
                            "Will write",
                            "Status",
                        ] {
                            ui.label(
                                RichText::new(header)
                                    .size(12.0)
                                    .strong()
                                    .color(c.text_dim()),
                            );
                        }
                        ui.end_row();
                        for source in &projection.sources {
                            render_source_row(ui, &c, source);
                        }
                    });
            });
        } else {
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                ui.label(
                    RichText::new("Read the controller to see its current onboard mappings.")
                        .size(13.0)
                        .color(c.text_dim()),
                );
            });
        }

        section_title(ui, &c, "Gyro");
        if let Some(projection) = projection.as_ref() {
            let motion = &projection.motion;
            let (intent_label, intent_color) = match &motion.intent {
                MotionIntent::Unsupported(reason) => (format!("Not written: {reason}"), c.error()),
                MotionIntent::Write(mapping) => {
                    if motion.will_change() {
                        (mapping.label(), c.success())
                    } else {
                        (format!("Unchanged ({})", mapping.label()), c.text_dim())
                    }
                }
            };
            info_row(ui, &c, "Profile output", &motion.summary, c.text());
            info_row(
                ui,
                &c,
                "Sensitivity",
                &format!(
                    "{:.2}x -> {}",
                    self.gyro.mouse.sensitivity,
                    gamesir_config::sensitivity_to_byte(self.gyro.mouse.sensitivity)
                ),
                c.text(),
            );
            info_row(
                ui,
                &c,
                "Invert X / Y",
                &format!(
                    "{} / {}",
                    if self.gyro.mouse.invert_x {
                        "On"
                    } else {
                        "Off"
                    },
                    if self.gyro.mouse.invert_y {
                        "On"
                    } else {
                        "Off"
                    }
                ),
                c.text(),
            );
            info_row(
                ui,
                &c,
                "Device now",
                &format!(
                    "{} (sens {}/{}, invert X {} / Y {})",
                    motion.current.label(),
                    motion.current.payload[7],
                    motion.current.payload[8],
                    if motion.current.payload[9] != 0 {
                        "on"
                    } else {
                        "off"
                    },
                    if motion.current.payload[10] != 0 {
                        "on"
                    } else {
                        "off"
                    }
                ),
                c.text_dim(),
            );
            info_row(ui, &c, "Will write", &intent_label, intent_color);
            let current_curve = motion
                .current_curve
                .map(|curve| curve.label())
                .unwrap_or_else(|| "Unavailable".to_string());
            let (curve_label, curve_color) = match motion.curve {
                Some(curve) if !motion.curve_will_change() => {
                    (format!("Unchanged ({})", curve.label()), c.text_dim())
                }
                Some(curve) => (curve.label(), c.success()),
                None => ("Not written".to_string(), c.text_dim()),
            };
            info_row(ui, &c, "Device curve", &current_curve, c.text_dim());
            info_row(ui, &c, "Will write curve", &curve_label, curve_color);
        } else {
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                ui.label(
                    RichText::new("Read the controller to see its onboard gyro mapping.")
                        .size(13.0)
                        .color(c.text_dim()),
                );
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_space(26.0);
            ui.label(
                RichText::new(format!(
                    "Not stored on the controller: {}.",
                    gamesir_config::HOST_ONLY_GYRO_SETTINGS.join(", ")
                ))
                .size(12.0)
                .color(c.text_dim()),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(26.0);
            ui.label(
                RichText::new(
                    "Stick output writes a default linear motion curve with a global axis; mouse \
                     output leaves the existing curve and axis untouched.",
                )
                .size(12.0)
                .color(c.text_dim()),
            );
        });

        section_title(ui, &c, "Actions");
        ui.horizontal_wrapped(|ui| {
            ui.add_space(26.0);
            if pill(ui, &c, "Read from controller", read_enabled) {
                action = Some(OnboardAction::Read);
            }
            if pill(ui, &c, "Write to controller", write_enabled) {
                open_confirm = Some(OnboardConfirm::Write);
            }
            if pill(ui, &c, "Restore last backup", restore_enabled) {
                open_confirm = Some(OnboardConfirm::Restore);
            }
            if pill(ui, &c, "Refresh projection", !job_active) {
                action = Some(OnboardAction::Refresh);
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(26.0);
            if let Some(label) = job_label {
                ui.add(egui::Spinner::new().size(14.0).color(c.accent()));
                ui.label(RichText::new(label).size(13.0).color(c.accent()));
                ui.label(
                    RichText::new("Do not unplug the controller or start the daemon.")
                        .size(12.0)
                        .color(c.warning()),
                );
            } else if !read_enabled {
                ui.label(
                    RichText::new(
                        "Read/write requires the controller connected directly while the gyro4u \
                         daemon is stopped.",
                    )
                    .size(12.0)
                    .color(c.text_dim()),
                );
            }
        });

        if !self.onboard.error.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(26.0);
                ui.label(
                    RichText::new(&self.onboard.error)
                        .size(13.0)
                        .color(c.error()),
                );
            });
        }
        if !self.onboard.status.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(26.0);
                ui.label(
                    RichText::new(&self.onboard.status)
                        .size(13.0)
                        .color(c.text_dim()),
                );
            });
        }

        if let Some(outcome) = outcome.as_ref() {
            section_title(ui, &c, "Result");
            let color = if outcome.mismatches.is_empty() {
                c.success()
            } else {
                c.warning()
            };
            info_row(
                ui,
                &c,
                "Verified",
                &format!(
                    "{} of {} writes",
                    outcome.verified_count(),
                    outcome.attempted_count()
                ),
                color,
            );
            if outcome.curve_written {
                let curve_mismatch = outcome
                    .mismatches
                    .iter()
                    .any(|mismatch| mismatch.starts_with("Gyro curve"));
                info_row(
                    ui,
                    &c,
                    "Gyro curve",
                    if curve_mismatch {
                        "written; see mismatch"
                    } else {
                        "written and verified"
                    },
                    if curve_mismatch {
                        c.error()
                    } else {
                        c.success()
                    },
                );
            }
            for mismatch in &outcome.mismatches {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(26.0);
                    ui.label(RichText::new(mismatch).size(12.0).color(c.error()));
                });
            }
            for skipped in &outcome.skipped {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(26.0);
                    let label = skipped
                        .source
                        .map(gamesir_config::GameSirExtra::label)
                        .unwrap_or("Gyro");
                    ui.label(
                        RichText::new(format!("{label}: not written - {}", skipped.reason))
                            .size(12.0)
                            .color(c.warning()),
                    );
                });
            }
            if restore_enabled {
                ui.horizontal(|ui| {
                    ui.add_space(26.0);
                    if pill(ui, &c, "Restore last backup", true) {
                        open_confirm = Some(OnboardConfirm::Restore);
                    }
                });
            }
        }

        if let Some(confirm) = open_confirm {
            self.onboard.confirm = Some(confirm);
        }

        match action {
            Some(OnboardAction::Read) => self.start_onboard_read(),
            Some(OnboardAction::StartDaemon) => self.start_daemon_process(),
            Some(OnboardAction::StopDaemon) => self.stop_daemon_process(),
            Some(OnboardAction::Refresh) => {
                self.onboard.status =
                    "Projection refreshed from the last read and active profile".to_string();
            }
            None => {}
        }

        self.render_onboard_confirm(
            ui,
            &c,
            snapshot.as_ref(),
            backup.as_ref(),
            preview_plan.as_ref(),
            support,
        );
    }

    fn render_onboard_confirm(
        &mut self,
        ui: &mut Ui,
        c: &ThemeColors,
        snapshot: Option<&gamesir_config::GameSirConfigSnapshot>,
        backup: Option<&gamesir_config::GameSirConfigSnapshot>,
        preview_plan: Option<&GameSirWritePlan>,
        support: Option<FirmwareSupport>,
    ) {
        let Some(confirm) = self.onboard.confirm else {
            return;
        };
        let Some(before) = snapshot else {
            self.onboard.confirm = None;
            return;
        };

        let (title, lines, skipped) = match confirm {
            OnboardConfirm::Write => {
                let Some(plan) = preview_plan else {
                    self.onboard.confirm = None;
                    return;
                };
                (
                    "Write onboard configuration?".to_string(),
                    plan.change_lines(before),
                    plan.skipped.clone(),
                )
            }
            OnboardConfirm::Restore => {
                let Some(backup) = backup else {
                    self.onboard.confirm = None;
                    return;
                };
                let plan = backup.restore_plan().without_unchanged(before);
                (
                    format!("Restore backup from {}?", age_label(backup.captured_at)),
                    plan.change_lines(before),
                    plan.skipped.clone(),
                )
            }
        };

        let support = support.unwrap_or(FirmwareSupport::Blocked);
        let needs_override = support == FirmwareSupport::Untested;
        let blocked = support == FirmwareSupport::Blocked;
        let mut override_value = self.onboard.firmware_override;
        let mut confirm_clicked = false;
        let mut cancel_clicked = false;
        let frame = egui::Frame::popup(ui.style())
            .fill(c.window_bg())
            .stroke(Stroke::new(1.0_f32, crate::ui::widgets::sep_color(c)))
            .inner_margin(24.0)
            .corner_radius(8.0);

        let response = egui::Modal::new(egui::Id::new("gyro4u_onboard_confirm"))
            .frame(frame)
            .show(ui.ctx(), |ui| {
                ui.set_min_width(520.0);
                ui.label(RichText::new(&title).size(22.0).strong().color(c.text()));
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "This writes the active config page (page 0), saves it on the controller, \
                         then reads it back to verify.",
                    )
                    .size(13.0)
                    .color(c.text_dim()),
                );
                if let Some(backup) = backup
                    && backup.firmware != before.firmware
                {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "The backup was taken on firmware {}, current firmware is {}. \
                             Restoring across firmware versions may not match exactly.",
                            gamesir_config::firmware_label(backup.firmware),
                            gamesir_config::firmware_label(before.firmware)
                        ))
                        .size(13.0)
                        .color(c.warning()),
                    );
                }
                ui.add_space(10.0);
                ui.label(RichText::new("Changes").size(14.0).strong().color(c.text()));
                egui::ScrollArea::vertical()
                    .max_height(200.0)
                    .show(ui, |ui| {
                        if lines.is_empty() {
                            ui.label(
                                RichText::new("No mapping differences.")
                                    .size(13.0)
                                    .color(c.text_dim()),
                            );
                        }
                        for line in &lines {
                            ui.label(RichText::new(line).size(13.0).color(c.text()));
                        }
                    });
                if !skipped.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Not written")
                            .size(14.0)
                            .strong()
                            .color(c.warning()),
                    );
                    for skipped in &skipped {
                        let label = skipped
                            .source
                            .map(gamesir_config::GameSirExtra::label)
                            .unwrap_or("Gyro");
                        ui.label(
                            RichText::new(format!("{label}: {}", skipped.reason))
                                .size(12.0)
                                .color(c.warning()),
                        );
                    }
                }
                ui.add_space(10.0);
                for warning in [
                    "Turbo is cleared on every written source.",
                    "Macro steps are not read or cleared.",
                    "Keep the controller connected and the daemon stopped until this finishes.",
                    "If the write fails before the save, power-cycle the controller to discard \
                     unsaved changes.",
                ] {
                    ui.label(RichText::new(warning).size(12.0).color(c.warning()));
                }
                if blocked {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "Writes are blocked on firmware {}. Only 2.0.6 is verified.",
                            gamesir_config::firmware_label(before.firmware)
                        ))
                        .size(13.0)
                        .color(c.error()),
                    );
                } else if needs_override {
                    ui.add_space(8.0);
                    ui.checkbox(
                        &mut override_value,
                        RichText::new(
                            "I understand this firmware version is untested and want to write \
                             anyway",
                        )
                        .size(13.0)
                        .color(c.warning()),
                    );
                }
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    let enabled = !blocked && (!needs_override || override_value);
                    let label = match confirm {
                        OnboardConfirm::Write => "Write",
                        OnboardConfirm::Restore => "Restore",
                    };
                    if ui
                        .add_enabled(enabled, egui::Button::new(RichText::new(label).size(14.0)))
                        .clicked()
                    {
                        confirm_clicked = true;
                    }
                    if ui
                        .add(egui::Button::new(
                            RichText::new("Cancel").size(14.0).color(c.text_dim()),
                        ))
                        .clicked()
                    {
                        cancel_clicked = true;
                    }
                });
            });

        self.onboard.firmware_override = override_value;
        if cancel_clicked || response.should_close() {
            self.onboard.confirm = None;
        }
        if confirm_clicked {
            self.onboard.confirm = None;
            match confirm {
                OnboardConfirm::Write => self.start_onboard_write(),
                OnboardConfirm::Restore => self.start_onboard_restore(),
            }
        }
    }
}

fn render_source_row(ui: &mut Ui, c: &ThemeColors, source: &gamesir_config::SourceProjection) {
    let (status, color) = match &source.intent {
        MappingIntent::Leave => ("Not in profile".to_string(), c.text_dim()),
        MappingIntent::Unsupported(reason) => (format!("Not written: {reason}"), c.error()),
        MappingIntent::Write(mapping) => {
            if source.will_change() {
                ("Will write".to_string(), c.success())
            } else {
                (
                    format!("Unchanged ({})", mapping.decode().label()),
                    c.text_dim(),
                )
            }
        }
    };
    let will_write = match &source.intent {
        MappingIntent::Leave => "-".to_string(),
        MappingIntent::Unsupported(_) => "-".to_string(),
        MappingIntent::Write(mapping) => mapping.decode().label(),
    };
    let summary = if source.warnings.is_empty() {
        source.summary.clone()
    } else {
        format!("{}\n{}", source.summary, source.warnings.join("\n"))
    };

    ui.label(
        RichText::new(source.source.label())
            .size(13.0)
            .strong()
            .color(if matches!(&source.intent, MappingIntent::Unsupported(_)) {
                c.error()
            } else {
                c.text()
            }),
    );
    ui.label(RichText::new(summary).size(12.0).color(c.text_dim()));
    ui.label(
        RichText::new(source.current_decoded.label())
            .size(12.0)
            .color(c.text_dim()),
    );
    ui.label(RichText::new(will_write).size(12.0).color(color));
    ui.label(RichText::new(status).size(12.0).color(color));
    ui.end_row();
}

fn section_title(ui: &mut Ui, c: &ThemeColors, text: &str) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.add_space(26.0);
        crate::ui::widgets::ds_panel_title(ui, c, text.to_string());
    });
    ui.add_space(4.0);
}

fn info_row(ui: &mut Ui, c: &ThemeColors, label: &str, value: &str, color: Color32) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(26.0);
        ui.add_sized(
            [170.0, 18.0],
            egui::Label::new(RichText::new(label).size(13.0).color(c.text_dim())).selectable(false),
        );
        ui.label(RichText::new(value).size(13.0).color(color));
    });
}

fn banner(
    ui: &mut Ui,
    c: &ThemeColors,
    title: &str,
    body: &str,
    color: Color32,
    action: Option<(&str, bool)>,
) -> bool {
    let mut clicked = false;
    egui::Frame::NONE
        .fill(with_alpha(color, 22))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 120)))
        .inner_margin(16.0)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).size(16.0).strong().color(color));
                    ui.add_space(2.0);
                    ui.label(RichText::new(body).size(13.0).color(c.text_dim()));
                    if let Some((label, enabled)) = action {
                        ui.add_space(8.0);
                        if pill(ui, c, label, enabled) {
                            clicked = true;
                        }
                    }
                });
            });
        });
    ui.add_space(8.0);
    clicked
}

fn pill(ui: &mut Ui, c: &ThemeColors, label: &str, enabled: bool) -> bool {
    let text_size = 14.0;
    let pad = egui::vec2(14.0, 6.0);
    let galley = ui.painter().layout_no_wrap(
        label.into(),
        egui::FontId::proportional(text_size),
        c.text(),
    );
    let size = galley.size() + pad * 2.0;
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let p = ui.painter();
    let stroke_col = if !enabled {
        with_alpha(c.text(), 40)
    } else if response.hovered() {
        accent_alpha(c, 180)
    } else {
        accent_alpha(c, 110)
    };
    let fill = if enabled && response.hovered() {
        with_alpha(c.text(), 18)
    } else {
        Color32::TRANSPARENT
    };
    let text_col = if enabled {
        c.text()
    } else {
        with_alpha(c.text(), 70)
    };
    p.rect_filled(rect, egui::CornerRadius::same(3), fill);
    p.rect_stroke(
        rect,
        egui::CornerRadius::same(3),
        Stroke::new(1.5_f32, stroke_col),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(text_size),
        text_col,
    );
    response.clicked() && enabled
}

fn instant_age(at: Option<Instant>) -> String {
    let Some(at) = at else {
        return "Never".to_string();
    };
    let secs = at.elapsed().as_secs();
    if secs < 5 {
        "Just now".to_string()
    } else if secs < 60 {
        format!("{secs} s ago")
    } else if secs < 3600 {
        format!("{} min ago", secs / 60)
    } else {
        format!("{} h ago", secs / 3600)
    }
}

fn age_label(captured_at: u64) -> String {
    let secs = gamesir_config::now_unix().saturating_sub(captured_at);
    if secs < 5 {
        "Just now".to_string()
    } else if secs < 60 {
        format!("{secs} s ago")
    } else if secs < 3600 {
        format!("{} min ago", secs / 60)
    } else if secs < 86_400 {
        format!("{} h ago", secs / 3600)
    } else {
        format!("{} d ago", secs / 86_400)
    }
}
