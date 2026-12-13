//! GameSir Tarantula Pro onboard configuration protocol and binding projection.
//!
//! Protocol facts were derived from GameGent (GPL-3.0); see
//! `THIRD_PARTY_NOTICES.md`. Only the safe configuration commands are
//! represented here: Get/SetKeyMapping, Get/SetMotionSenseMapping,
//! Get/SetMotionSenseCurve, and SaveConfigPage.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    gamesir::{GAMESIR_REPORT_ID, out_frame},
    gyro::{GyroActivation, GyroConfig, GyroOutputMode},
    inputs::{Button, ControllerKind},
    keycodes::KEY_TABLE,
    remap::{Binding, BindingSlot, Layer, PressType, ProfileAction},
};

pub const KEY_MAPPING_OBJECT: u8 = 0x05;
pub const KEY_MAPPING_OP_SET: u8 = 0x01;
pub const KEY_MAPPING_OP_GET: u8 = 0x02;
pub const MOTION_MAPPING_OBJECT: u8 = 0x04;
pub const MOTION_MAPPING_OP_SET: u8 = 0x03;
pub const MOTION_MAPPING_OP_GET: u8 = 0x04;
pub const MOTION_CURVE_OP_SET: u8 = 0x01;
pub const MOTION_CURVE_OP_GET: u8 = 0x02;
pub const SAVE_CONFIG_OBJECT: u8 = 0x08;
pub const SAVE_CONFIG_OP: u8 = 0x03;

pub const CONFIG_REPLY_TIMEOUT: Duration = Duration::from_millis(500);
pub const CONFIG_COMMAND_GAP: Duration = Duration::from_millis(30);
pub const CONFIG_SAVE_DELAY: Duration = Duration::from_millis(500);
pub const CONFIG_READBACK_SETTLE: Duration = Duration::from_millis(100);

pub const BACKUP_VERSION: u32 = 1;
pub const BACKUP_FILE: &str = "gamesir_onboard_backup.json";
pub const VERIFIED_FIRMWARE: u16 = 0x0206;

pub const KEY_MAPPING_TYPE_VACANT: u8 = 0;
pub const KEY_MAPPING_TYPE_JOYSTICK: u8 = 1;
pub const KEY_MAPPING_TYPE_KEYBOARD: u8 = 2;
pub const KEY_MAPPING_TYPE_MOUSE: u8 = 3;
pub const KEY_MAPPING_TYPE_MEDIA: u8 = 4;

const MEDIA_MUTE: u8 = 1 << 0;
const MEDIA_VOLUME_DOWN: u8 = 1 << 1;
const MEDIA_VOLUME_UP: u8 = 1 << 2;
const MEDIA_MIC_MUTE: u8 = 1 << 3;
const MEDIA_PLAY: u8 = 1 << 4;
const MEDIA_PREVIOUS: u8 = 1 << 5;
const MEDIA_STOP: u8 = 1 << 6;
const MEDIA_NEXT: u8 = 1 << 7;

const MODIFIER_LEFT_CTRL: u8 = 1 << 0;
const MODIFIER_LEFT_SHIFT: u8 = 1 << 1;
const MODIFIER_LEFT_ALT: u8 = 1 << 2;
const MODIFIER_LEFT_META: u8 = 1 << 3;
const MODIFIER_RIGHT_CTRL: u8 = 1 << 4;
const MODIFIER_RIGHT_SHIFT: u8 = 1 << 5;
const MODIFIER_RIGHT_ALT: u8 = 1 << 6;

pub const HOST_ONLY_GYRO_SETTINGS: &[&str] = &[
    "Smoothing",
    "Acceleration",
    "Speed deadzone",
    "Stick curve",
    "Output mixer",
    "Host output curve",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameSirExtra {
    L4,
    R4,
    T1,
    T2,
    T3,
    C1,
    C2,
    C3,
    C4,
}

impl GameSirExtra {
    pub const ALL: [Self; 9] = [
        Self::L4,
        Self::R4,
        Self::T1,
        Self::T2,
        Self::T3,
        Self::C1,
        Self::C2,
        Self::C3,
        Self::C4,
    ];

    pub fn source_id(self) -> u8 {
        match self {
            Self::L4 => 36,
            Self::R4 => 37,
            Self::T1 => 38,
            Self::T2 => 39,
            Self::T3 => 40,
            Self::C1 => 41,
            Self::C2 => 42,
            Self::C3 => 43,
            Self::C4 => 44,
        }
    }

    pub fn from_source_id(source: u8) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|extra| extra.source_id() == source)
    }

    pub fn button(self) -> Button {
        match self {
            Self::L4 => Button::GameSirL4,
            Self::R4 => Button::GameSirR4,
            Self::T1 => Button::GameSirT1,
            Self::T2 => Button::GameSirT2,
            Self::T3 => Button::GameSirT3,
            Self::C1 => Button::GameSirC1,
            Self::C2 => Button::GameSirC2,
            Self::C3 => Button::GameSirC3,
            Self::C4 => Button::GameSirC4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::L4 => "L4",
            Self::R4 => "R4",
            Self::T1 => "T1",
            Self::T2 => "T2",
            Self::T3 => "T3",
            Self::C1 => "C1",
            Self::C2 => "C2",
            Self::C3 => "C3",
            Self::C4 => "C4",
        }
    }

    /// Factory target written when a native/factory mapping is restored.
    pub fn factory_target(self) -> u8 {
        match self {
            Self::C1 | Self::C2 => 10,
            Self::C3 | Self::C4 => 11,
            Self::T3 => 45,
            _ => self.source_id(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirmwareSupport {
    Verified,
    Untested,
    Blocked,
}

pub fn firmware_support(firmware: u16) -> FirmwareSupport {
    if firmware >> 8 != 2 {
        return FirmwareSupport::Blocked;
    }
    if firmware == VERIFIED_FIRMWARE {
        FirmwareSupport::Verified
    } else {
        FirmwareSupport::Untested
    }
}

pub fn firmware_label(firmware: u16) -> String {
    format!(
        "{}.{}.{}",
        firmware >> 8,
        (firmware >> 4) & 0xf,
        firmware & 0xf
    )
}

/// Transport-level write gate: untested 2.x is allowed here because the UI owns
/// the explicit override; unknown majors are always refused.
pub fn write_firmware_gate(firmware: u16) -> Result<(), String> {
    if firmware_support(firmware) == FirmwareSupport::Blocked {
        Err(format!(
            "Writes are blocked on firmware {}; only 2.x firmware is allowed",
            firmware_label(firmware)
        ))
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameSirKeyMapping {
    pub payload: [u8; 16],
}

impl GameSirKeyMapping {
    pub fn from_source(source: u8) -> Self {
        let mut payload = [0u8; 16];
        payload[6] = source;
        payload[9] = 1;
        Self { payload }
    }

    pub fn source(&self) -> u8 {
        self.payload[6]
    }

    pub fn mapping_type(&self) -> u8 {
        self.payload[10]
    }

    /// Factory mappings read back as turbo rate 0x14 in byte 13 and joystick
    /// type in byte 14; a real 20 Hz turbo also matches, so treat it as native.
    pub fn is_native(&self) -> bool {
        self.payload[8] == 0
            && self.payload[9] == 0x14
            && self.payload[10] == KEY_MAPPING_TYPE_JOYSTICK
    }

    pub fn is_vacant(&self) -> bool {
        self.payload[10] == KEY_MAPPING_TYPE_VACANT
            && self.payload[11] == 0
            && self.payload[12..16].iter().all(|byte| *byte == 0)
    }

    pub fn decode(&self) -> DeviceMapping {
        let payload = self.payload;
        if self.is_native() {
            return DeviceMapping::Native;
        }
        match self.mapping_type() {
            KEY_MAPPING_TYPE_VACANT => {
                if self.is_vacant() {
                    DeviceMapping::Vacant
                } else {
                    DeviceMapping::Unknown(payload)
                }
            }
            KEY_MAPPING_TYPE_JOYSTICK => {
                let count = payload[11];
                if (1..=3).contains(&count) {
                    DeviceMapping::Joystick(payload[12..12 + usize::from(count)].to_vec())
                } else {
                    DeviceMapping::Unknown(payload)
                }
            }
            KEY_MAPPING_TYPE_KEYBOARD => {
                let count = payload[11];
                if (1..=4).contains(&count) {
                    let usages = payload[13..12 + usize::from(count)]
                        .iter()
                        .copied()
                        .filter(|usage| *usage != 0)
                        .collect();
                    DeviceMapping::Keyboard {
                        modifiers: payload[12],
                        usages,
                    }
                } else {
                    DeviceMapping::Unknown(payload)
                }
            }
            KEY_MAPPING_TYPE_MOUSE => {
                if payload[11] == 4 {
                    DeviceMapping::Mouse {
                        scroll: payload[14],
                        buttons: payload[15],
                    }
                } else {
                    DeviceMapping::Unknown(payload)
                }
            }
            KEY_MAPPING_TYPE_MEDIA => {
                if payload[11] == 4 {
                    DeviceMapping::Media { bits: payload[15] }
                } else {
                    DeviceMapping::Unknown(payload)
                }
            }
            _ => DeviceMapping::Unknown(payload),
        }
    }

    /// Payload used when restoring a backup. Native entries are reconstructed as
    /// an explicit joystick mapping to the source's factory target.
    pub fn raw_restore_payload(&self) -> [u8; 16] {
        if !self.is_native() {
            let mut payload = self.payload;
            payload[0] = 0;
            if let Some(extra) = GameSirExtra::from_source_id(payload[6]) {
                payload[6] = extra.source_id();
            }
            return payload;
        }
        let mut payload = self.payload;
        payload[0] = 0;
        payload[7] = 0;
        payload[8] = 0;
        payload[9] = 1;
        payload[10] = KEY_MAPPING_TYPE_JOYSTICK;
        payload[11] = 1;
        payload[12] = GameSirExtra::from_source_id(payload[6])
            .map(GameSirExtra::factory_target)
            .unwrap_or(payload[6]);
        payload[13..16].fill(0);
        payload
    }

    /// Compare decoded mappings, treating native/factory entries as their
    /// explicit factory target and ignoring chord ordering.
    pub fn semantically_equals(&self, other: &Self) -> bool {
        normalized_mapping(&self.decode(), self.source())
            == normalized_mapping(&other.decode(), other.source())
    }
}

fn normalized_mapping(mapping: &DeviceMapping, source: u8) -> DeviceMapping {
    match mapping {
        DeviceMapping::Native => DeviceMapping::Joystick(vec![
            GameSirExtra::from_source_id(source)
                .map(GameSirExtra::factory_target)
                .unwrap_or(source),
        ]),
        DeviceMapping::Joystick(ids) => {
            let mut ids = ids.clone();
            ids.sort_unstable();
            ids.dedup();
            DeviceMapping::Joystick(ids)
        }
        DeviceMapping::Keyboard { modifiers, usages } => {
            let mut usages = usages.clone();
            usages.sort_unstable();
            usages.dedup();
            DeviceMapping::Keyboard {
                modifiers: *modifiers,
                usages,
            }
        }
        other => other.clone(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceMapping {
    Native,
    Vacant,
    Joystick(Vec<u8>),
    Keyboard { modifiers: u8, usages: Vec<u8> },
    Mouse { scroll: u8, buttons: u8 },
    Media { bits: u8 },
    Unknown([u8; 16]),
}

impl DeviceMapping {
    pub fn label(&self) -> String {
        match self {
            Self::Native => "Factory default".to_string(),
            Self::Vacant => "Disabled".to_string(),
            Self::Joystick(ids) => {
                let labels: Vec<String> = ids.iter().map(|id| gamepad_label(*id)).collect();
                format!("Gamepad {}", labels.join("+"))
            }
            Self::Keyboard { modifiers, usages } => {
                let mut labels = Vec::new();
                for (bit, label) in [
                    (MODIFIER_LEFT_CTRL, "Ctrl"),
                    (MODIFIER_LEFT_SHIFT, "Shift"),
                    (MODIFIER_LEFT_ALT, "Alt"),
                    (MODIFIER_LEFT_META, "Win"),
                    (MODIFIER_RIGHT_CTRL, "RCtrl"),
                    (MODIFIER_RIGHT_SHIFT, "RShift"),
                    (MODIFIER_RIGHT_ALT, "RAlt"),
                ] {
                    if *modifiers & bit != 0 {
                        labels.push(label.to_string());
                    }
                }
                for usage in usages {
                    labels.push(usage_label(*usage));
                }
                format!("Keyboard {}", labels.join("+"))
            }
            Self::Mouse { scroll, buttons } => {
                let mut labels = Vec::new();
                if *buttons & 1 != 0 {
                    labels.push("Left".to_string());
                }
                if *buttons & 2 != 0 {
                    labels.push("Right".to_string());
                }
                if *buttons & 4 != 0 {
                    labels.push("Middle".to_string());
                }
                match *scroll {
                    0x01 => labels.push("Wheel Up".to_string()),
                    0xff => labels.push("Wheel Down".to_string()),
                    0x80 => labels.push("Wheel Both".to_string()),
                    _ => {}
                }
                if labels.is_empty() {
                    "Mouse (none)".to_string()
                } else {
                    format!("Mouse {}", labels.join("+"))
                }
            }
            Self::Media { bits } => {
                let mut labels = Vec::new();
                for (bit, label) in [
                    (MEDIA_MUTE, "Mute"),
                    (MEDIA_VOLUME_DOWN, "Vol-"),
                    (MEDIA_VOLUME_UP, "Vol+"),
                    (MEDIA_MIC_MUTE, "Mic Mute"),
                    (MEDIA_PLAY, "Play"),
                    (MEDIA_PREVIOUS, "Prev"),
                    (MEDIA_STOP, "Stop"),
                    (MEDIA_NEXT, "Next"),
                ] {
                    if bits & bit != 0 {
                        labels.push(label.to_string());
                    }
                }
                if labels.is_empty() {
                    "Media (none)".to_string()
                } else {
                    format!("Media {}", labels.join("+"))
                }
            }
            Self::Unknown(payload) => format!("Unknown (type {})", payload[10]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameSirMotionMapping {
    pub payload: [u8; 11],
}

impl GameSirMotionMapping {
    pub fn mode(&self) -> u8 {
        self.payload[2]
    }

    pub fn activation_key(&self) -> u8 {
        self.payload[5]
    }

    pub fn activation_trigger(&self) -> u8 {
        self.payload[6]
    }

    pub fn with_settings(&self, settings: &MotionSettings) -> Self {
        let mut payload = self.payload;
        payload[2] = settings.mode;
        payload[5] = settings.activation_key;
        payload[6] = settings.activation_trigger;
        payload[7] = settings.sensitivity;
        payload[8] = settings.sensitivity;
        payload[9] = u8::from(settings.invert_x);
        payload[10] = u8::from(settings.invert_y);
        Self { payload }
    }

    /// Stick output needs a global axis and the fixed geometry GameSir's app
    /// writes; the other fields follow `with_settings`.
    pub fn with_stick_settings(&self, settings: &MotionSettings) -> Self {
        let mut mapping = self.with_settings(settings);
        mapping.payload[0] = 40;
        mapping.payload[1] = 40;
        mapping.payload[3] = 0;
        mapping.payload[4] = 2;
        mapping
    }

    pub fn semantics(&self) -> MotionSemantics {
        MotionSemantics {
            angle: self.payload[0],
            trigger_range: self.payload[1],
            mode: self.payload[2],
            mapping_type: self.payload[3],
            axis: self.payload[4],
            activation_key: self.payload[5],
            activation_trigger: self.payload[6],
            sensitivity_x: self.payload[7],
            sensitivity_y: self.payload[8],
            direction_x: self.payload[9],
            direction_y: self.payload[10],
        }
    }

    pub fn label(&self) -> String {
        let mode = match self.mode() {
            0 => "Off".to_string(),
            1 => "Left Stick".to_string(),
            2 => "Right Stick".to_string(),
            3 => "Keys".to_string(),
            4 => "Mouse".to_string(),
            other => format!("Mode {other}"),
        };
        if self.mode() == 0 {
            return mode;
        }
        let activation = match self.activation_trigger() {
            0 => "No activation".to_string(),
            1 => "Toggle".to_string(),
            2 => "Hold".to_string(),
            3 => "Always".to_string(),
            other => format!("Trigger {other}"),
        };
        if self.activation_key() != 0 {
            format!(
                "{mode}, {activation} {}",
                gamepad_label(self.activation_key())
            )
        } else {
            format!("{mode}, {activation}")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionSemantics {
    pub angle: u8,
    pub trigger_range: u8,
    pub mode: u8,
    pub mapping_type: u8,
    pub axis: u8,
    pub activation_key: u8,
    pub activation_trigger: u8,
    pub sensitivity_x: u8,
    pub sensitivity_y: u8,
    pub direction_x: u8,
    pub direction_y: u8,
}

const DEFAULT_MOTION_CURVE: [u8; 19] = [
    0, 0, 0, 0, 0, 0, 50, 0, 0, 30, 30, 50, 50, 70, 70, 100, 100, 0, 100,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameSirMotionCurve {
    pub payload: [u8; 19],
}

impl GameSirMotionCurve {
    pub fn default_linear() -> Self {
        Self {
            payload: DEFAULT_MOTION_CURVE,
        }
    }

    #[allow(dead_code)] // Kept with the documented payload accessors.
    pub fn page(&self) -> u8 {
        self.payload[0]
    }

    pub fn axis_ratio(&self) -> u8 {
        self.payload[6]
    }

    pub fn deadzone_min(&self) -> u8 {
        self.payload[7]
    }

    pub fn antideadzone_min(&self) -> u8 {
        self.payload[8]
    }

    pub fn deadzone_max(&self) -> u8 {
        self.payload[15]
    }

    pub fn antideadzone_max(&self) -> u8 {
        self.payload[16]
    }

    pub fn curve_type(&self) -> u8 {
        self.payload[17]
    }

    pub fn curve_intensity(&self) -> u8 {
        self.payload[18]
    }

    pub fn label(&self) -> String {
        let curve = match self.curve_type() {
            0 => "Linear",
            1 => "Concave/Convex",
            2 => "S/Inverse S",
            3 => "Custom",
            other => return format!("Curve {other} (intensity {})", self.curve_intensity()),
        };
        format!(
            "{curve} (ratio {}, deadzone {}-{}, antideadzone {}-{}, intensity {})",
            self.axis_ratio(),
            self.deadzone_min(),
            self.deadzone_max(),
            self.antideadzone_min(),
            self.antideadzone_max(),
            self.curve_intensity()
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameSirConfigSnapshot {
    #[serde(default = "default_backup_version")]
    pub version: u32,
    pub firmware: u16,
    pub captured_at: u64,
    pub page: u8,
    pub key_mappings: Vec<GameSirKeyMapping>,
    pub motion: GameSirMotionMapping,
    #[serde(default)]
    pub motion_curve: Option<GameSirMotionCurve>,
}

fn default_backup_version() -> u32 {
    BACKUP_VERSION
}

impl GameSirConfigSnapshot {
    pub fn mapping_for(&self, extra: GameSirExtra) -> Option<&GameSirKeyMapping> {
        self.mapping_for_source_id(extra.source_id())
    }

    pub fn mapping_for_source_id(&self, source: u8) -> Option<&GameSirKeyMapping> {
        self.key_mappings
            .iter()
            .find(|mapping| mapping.source() == source)
    }

    pub fn restore_plan(&self) -> GameSirWritePlan {
        let key_mappings = GameSirExtra::ALL
            .iter()
            .filter_map(|extra| self.mapping_for(*extra))
            .map(|mapping| GameSirKeyMapping {
                payload: mapping.raw_restore_payload(),
            })
            .collect();
        GameSirWritePlan {
            key_mappings,
            motion: Some(self.motion),
            motion_curve: self.motion_curve,
            skipped: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MappingIntent {
    Leave,
    Unsupported(String),
    Write(GameSirKeyMapping),
}

impl MappingIntent {
    pub fn mapping(&self) -> Option<&GameSirKeyMapping> {
        match self {
            Self::Write(mapping) => Some(mapping),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SourceProjection {
    pub source: GameSirExtra,
    pub summary: String,
    pub warnings: Vec<String>,
    pub current: GameSirKeyMapping,
    pub current_decoded: DeviceMapping,
    pub intent: MappingIntent,
}

impl SourceProjection {
    pub fn will_change(&self) -> bool {
        self.intent
            .mapping()
            .is_some_and(|mapping| !mapping.semantically_equals(&self.current))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MotionIntent {
    Unsupported(String),
    Write(GameSirMotionMapping),
}

#[derive(Clone, Debug)]
pub struct MotionProjection {
    pub summary: String,
    pub current: GameSirMotionMapping,
    pub current_curve: Option<GameSirMotionCurve>,
    pub intent: MotionIntent,
    pub curve: Option<GameSirMotionCurve>,
}

impl MotionProjection {
    pub fn will_change(&self) -> bool {
        match &self.intent {
            MotionIntent::Write(mapping) => *mapping != self.current,
            MotionIntent::Unsupported(_) => false,
        }
    }

    pub fn curve_will_change(&self) -> bool {
        self.curve.is_some() && self.curve != self.current_curve
    }
}

#[derive(Clone, Debug)]
pub struct OnboardProjection {
    pub sources: Vec<SourceProjection>,
    pub motion: MotionProjection,
}

impl OnboardProjection {
    pub fn write_plan(&self, before: &GameSirConfigSnapshot) -> GameSirWritePlan {
        let mut key_mappings = Vec::new();
        let mut skipped = Vec::new();
        for source in &self.sources {
            match &source.intent {
                MappingIntent::Leave => {}
                MappingIntent::Unsupported(reason) => skipped.push(GameSirSkipped {
                    source: Some(source.source),
                    reason: reason.clone(),
                }),
                MappingIntent::Write(mapping) => {
                    if !before
                        .mapping_for(source.source)
                        .is_some_and(|current| mapping.semantically_equals(current))
                    {
                        key_mappings.push(*mapping);
                    }
                }
            }
        }
        let motion = match &self.motion.intent {
            MotionIntent::Unsupported(reason) => {
                skipped.push(GameSirSkipped {
                    source: None,
                    reason: reason.clone(),
                });
                None
            }
            MotionIntent::Write(mapping) => (before.motion != *mapping).then_some(*mapping),
        };
        let motion_curve = self
            .motion
            .curve
            .filter(|curve| before.motion_curve != Some(*curve));
        GameSirWritePlan {
            key_mappings,
            motion,
            motion_curve,
            skipped,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameSirSkipped {
    pub source: Option<GameSirExtra>,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct GameSirWritePlan {
    pub key_mappings: Vec<GameSirKeyMapping>,
    pub motion: Option<GameSirMotionMapping>,
    pub motion_curve: Option<GameSirMotionCurve>,
    pub skipped: Vec<GameSirSkipped>,
}

impl GameSirWritePlan {
    pub fn is_empty(&self) -> bool {
        self.key_mappings.is_empty() && self.motion.is_none() && self.motion_curve.is_none()
    }

    pub fn without_unchanged(&self, before: &GameSirConfigSnapshot) -> Self {
        Self {
            key_mappings: self
                .key_mappings
                .iter()
                .copied()
                .filter(|mapping| {
                    !before
                        .mapping_for_source_id(mapping.source())
                        .is_some_and(|current| mapping.semantically_equals(current))
                })
                .collect(),
            motion: self.motion.filter(|mapping| before.motion != *mapping),
            motion_curve: self
                .motion_curve
                .filter(|curve| before.motion_curve != Some(*curve)),
            skipped: self.skipped.clone(),
        }
    }

    pub fn change_lines(&self, before: &GameSirConfigSnapshot) -> Vec<String> {
        let mut lines = Vec::new();
        for mapping in &self.key_mappings {
            let source = GameSirExtra::from_source_id(mapping.source())
                .map(GameSirExtra::label)
                .unwrap_or("Mapping");
            let from = before
                .mapping_for_source_id(mapping.source())
                .map(|mapping| mapping.decode().label())
                .unwrap_or_else(|| "not read".to_string());
            let to = mapping.decode().label();
            lines.push(format!("{source}: {from} -> {to}"));
        }
        if let Some(curve) = &self.motion_curve {
            let from = before
                .motion_curve
                .map(|curve| curve.label())
                .unwrap_or_else(|| "not read".to_string());
            lines.push(format!("Gyro curve: {from} -> {}", curve.label()));
        }
        if let Some(motion) = &self.motion {
            lines.push(format!(
                "Gyro: {} -> {}",
                before.motion.label(),
                motion.label()
            ));
        }
        lines
    }
}

#[derive(Clone, Debug)]
pub struct GameSirWriteOutcome {
    pub written_sources: Vec<GameSirExtra>,
    pub motion_written: bool,
    pub curve_written: bool,
    pub mismatches: Vec<String>,
    pub skipped: Vec<GameSirSkipped>,
    pub read_back: GameSirConfigSnapshot,
}

impl GameSirWriteOutcome {
    pub fn attempted_count(&self) -> usize {
        self.written_sources.len()
            + usize::from(self.motion_written)
            + usize::from(self.curve_written)
    }

    pub fn verified_count(&self) -> usize {
        self.attempted_count().saturating_sub(self.mismatches.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionSettings {
    pub mode: u8,
    pub activation_key: u8,
    pub activation_trigger: u8,
    pub sensitivity: u8,
    pub invert_x: bool,
    pub invert_y: bool,
}

pub fn build_projection(
    bindings: &HashMap<Button, Vec<BindingSlot>>,
    _layers: &[Layer],
    gyro: &GyroConfig,
    snapshot: &GameSirConfigSnapshot,
) -> OnboardProjection {
    let sources = GameSirExtra::ALL
        .iter()
        .map(|extra| {
            let current = snapshot
                .mapping_for(*extra)
                .copied()
                .unwrap_or_else(|| GameSirKeyMapping::from_source(extra.source_id()));
            project_source(
                *extra,
                bindings.get(&extra.button()).map(Vec::as_slice),
                current,
            )
        })
        .collect();
    OnboardProjection {
        sources,
        motion: project_motion(gyro, &snapshot.motion, snapshot.motion_curve.as_ref()),
    }
}

fn project_source(
    source: GameSirExtra,
    slots: Option<&[BindingSlot]>,
    current: GameSirKeyMapping,
) -> SourceProjection {
    let summary = match slots {
        None => "Not in profile (device unchanged)".to_string(),
        Some(slots) if slots.is_empty() => "Disabled (no bindings)".to_string(),
        Some(slots) => slots
            .iter()
            .map(slot_summary)
            .collect::<Vec<_>>()
            .join(", "),
    };
    let current_decoded = current.decode();
    let Some(slots) = slots else {
        return SourceProjection {
            source,
            summary,
            warnings: Vec::new(),
            current,
            current_decoded,
            intent: MappingIntent::Leave,
        };
    };

    let mut warnings = Vec::new();
    let regular: Vec<&BindingSlot> = slots
        .iter()
        .filter(|slot| slot.press == PressType::Regular)
        .collect();
    let non_regular = slots.len() - regular.len();
    if non_regular > 0 {
        warnings.push(format!(
            "{non_regular} long-press/double-tap slot(s) are not projected"
        ));
    }

    let unsupported = |reason: String, warnings: Vec<String>| SourceProjection {
        source,
        summary: summary.clone(),
        warnings,
        current,
        current_decoded: current_decoded.clone(),
        intent: MappingIntent::Unsupported(reason),
    };

    if slots.is_empty() {
        return SourceProjection {
            source,
            summary,
            warnings,
            current,
            current_decoded,
            intent: MappingIntent::Write(encoded_mapping(
                current,
                KEY_MAPPING_TYPE_VACANT,
                0,
                [0; 4],
            )),
        };
    }
    if regular.is_empty() {
        return unsupported(
            "Only long-press/double-tap bindings are present".to_string(),
            warnings,
        );
    }

    for slot in &regular {
        if matches!(&slot.binding, Binding::Profile(_)) {
            return unsupported("Profile actions are not supported".to_string(), warnings);
        }
    }

    let mut gamepad_ids = Vec::new();
    let mut modifiers = 0u8;
    let mut usages = Vec::new();
    let mut mouse_buttons = 0u8;
    let mut scroll = None;
    let mut media = None;

    for slot in &regular {
        match &slot.binding {
            Binding::Gamepad(button) => match gamepad_target_id(*button) {
                Some(id) => {
                    if !gamepad_ids.contains(&id) {
                        gamepad_ids.push(id);
                    }
                }
                None => {
                    return unsupported(
                        format!("Gamepad target '{}' is not supported", button.label()),
                        warnings,
                    );
                }
            },
            Binding::Key(key) => match key_conversion(key.label()) {
                KeyConversion::Modifier(bit) => modifiers |= bit,
                KeyConversion::Usage(usage) => {
                    if !usages.contains(&usage) {
                        usages.push(usage);
                    }
                }
                KeyConversion::Media(bit) => {
                    if media.replace(bit).is_some() {
                        return unsupported(
                            "Only one media key can be mapped".to_string(),
                            warnings,
                        );
                    }
                }
                KeyConversion::Unsupported => {
                    return unsupported(
                        format!("Key '{}' has no GameSir conversion", key.label()),
                        warnings,
                    );
                }
            },
            Binding::Mouse(button) => {
                let bit = match button {
                    crate::remap::MouseButton::Left => 1,
                    crate::remap::MouseButton::Right => 2,
                    crate::remap::MouseButton::Middle => 4,
                    crate::remap::MouseButton::Back | crate::remap::MouseButton::Forward => {
                        return unsupported(
                            format!("Mouse {} is not supported", button.label()),
                            warnings,
                        );
                    }
                };
                mouse_buttons |= bit;
            }
            Binding::Wheel(direction) => {
                let value = match direction {
                    crate::remap::WheelDir::Up => 0x01,
                    crate::remap::WheelDir::Down => 0xff,
                    crate::remap::WheelDir::Left | crate::remap::WheelDir::Right => {
                        return unsupported(
                            format!("Wheel {} is not supported", direction.label()),
                            warnings,
                        );
                    }
                };
                if scroll.replace(value).is_some() {
                    return unsupported(
                        "Only one wheel direction can be mapped".to_string(),
                        warnings,
                    );
                }
            }
            Binding::Profile(_) => {
                return unsupported("Profile actions are not supported".to_string(), warnings);
            }
        }
    }

    let categories = [
        !gamepad_ids.is_empty(),
        !usages.is_empty() || modifiers != 0,
        mouse_buttons != 0 || scroll.is_some(),
        media.is_some(),
    ];
    if categories.iter().filter(|present| **present).count() != 1 {
        return unsupported(
            "Mixed binding types cannot be represented".to_string(),
            warnings,
        );
    }

    let intent = if !gamepad_ids.is_empty() {
        if gamepad_ids.len() > 3 {
            return unsupported(
                "At most three gamepad buttons can be mapped".to_string(),
                warnings,
            );
        }
        let mut code = [0u8; 4];
        code[..gamepad_ids.len()].copy_from_slice(&gamepad_ids);
        MappingIntent::Write(encoded_mapping(
            current,
            KEY_MAPPING_TYPE_JOYSTICK,
            gamepad_ids.len() as u8,
            code,
        ))
    } else if !usages.is_empty() || modifiers != 0 {
        if usages.len() > 3 {
            return unsupported(
                "At most three keyboard keys can be mapped".to_string(),
                warnings,
            );
        }
        let mut code = [0u8; 4];
        code[0] = modifiers;
        code[1..1 + usages.len()].copy_from_slice(&usages);
        MappingIntent::Write(encoded_mapping(
            current,
            KEY_MAPPING_TYPE_KEYBOARD,
            1 + usages.len() as u8,
            code,
        ))
    } else if mouse_buttons != 0 || scroll.is_some() {
        MappingIntent::Write(encoded_mapping(
            current,
            KEY_MAPPING_TYPE_MOUSE,
            4,
            [0, 0, scroll.unwrap_or(0), mouse_buttons],
        ))
    } else {
        MappingIntent::Write(encoded_mapping(
            current,
            KEY_MAPPING_TYPE_MEDIA,
            4,
            [0, 0, 0, media.unwrap_or(0)],
        ))
    };

    SourceProjection {
        source,
        summary,
        warnings,
        current,
        current_decoded,
        intent,
    }
}

fn encoded_mapping(
    current: GameSirKeyMapping,
    mapping_type: u8,
    count: u8,
    code: [u8; 4],
) -> GameSirKeyMapping {
    let mut payload = current.payload;
    payload[0] = 0;
    payload[7] = 0;
    payload[8] = 0;
    payload[9] = 1;
    payload[10] = mapping_type;
    payload[11] = count;
    payload[12..16].copy_from_slice(&code);
    GameSirKeyMapping { payload }
}

fn slot_summary(slot: &BindingSlot) -> String {
    let label = binding_summary(&slot.binding);
    match slot.press {
        PressType::Regular => label,
        PressType::LongPress => format!("Long Press: {label}"),
        PressType::DoubleTap => format!("Double Tap: {label}"),
    }
}

fn binding_summary(binding: &Binding) -> String {
    match binding {
        Binding::Gamepad(button) => {
            format!(
                "Gamepad {}",
                button.device_label(ControllerKind::GameSirTarantulaPro)
            )
        }
        Binding::Key(key) => format!("Key {}", key.label()),
        Binding::Mouse(button) => format!("Mouse {}", button.label()),
        Binding::Wheel(direction) => format!("Wheel {}", direction.label()),
        Binding::Profile(action) => match action {
            ProfileAction::Cycle => "Profile Cycle".to_string(),
            ProfileAction::Switch(name) => format!("Profile {name}"),
        },
    }
}

fn project_motion(
    gyro: &GyroConfig,
    current: &GameSirMotionMapping,
    current_curve: Option<&GameSirMotionCurve>,
) -> MotionProjection {
    if !gyro.enabled {
        return MotionProjection {
            summary: "Off".to_string(),
            current: *current,
            current_curve: current_curve.copied(),
            intent: MotionIntent::Write(current.with_settings(&MotionSettings {
                mode: 0,
                activation_key: 0,
                activation_trigger: 0,
                sensitivity: sensitivity_to_byte(gyro.sensitivity),
                invert_x: gyro.invert_x,
                invert_y: gyro.invert_y,
            })),
            curve: None,
        };
    }
    let mode = match gyro.output {
        GyroOutputMode::LeftStick => 1,
        GyroOutputMode::RightStick => 2,
        GyroOutputMode::Mouse => 4,
    };
    let stick_output = matches!(
        gyro.output,
        GyroOutputMode::LeftStick | GyroOutputMode::RightStick
    );

    let (activation_trigger, activation_key, activation_label) = match &gyro.activation {
        GyroActivation::Always => (3, 0, "Always".to_string()),
        GyroActivation::Hold { button } => match activation_source_id(*button) {
            Some(id) => (2, id, format!("Hold {}", button.label())),
            None => {
                return unsupported_motion(
                    *current,
                    current_curve.copied(),
                    format!("Gyro hold button '{}' is not representable", button.label()),
                );
            }
        },
        GyroActivation::Toggle { button } => match activation_source_id(*button) {
            Some(id) => (1, id, format!("Toggle {}", button.label())),
            None => {
                return unsupported_motion(
                    *current,
                    current_curve.copied(),
                    format!(
                        "Gyro toggle button '{}' is not representable",
                        button.label()
                    ),
                );
            }
        },
        GyroActivation::Trigger { button, threshold } => {
            if *threshold != 0 {
                return unsupported_motion(
                    *current,
                    current_curve.copied(),
                    "Gyro trigger activation with a threshold above 0 is not representable"
                        .to_string(),
                );
            }
            match activation_source_id(*button) {
                Some(id) if matches!(button, Button::L2 | Button::R2) => {
                    (2, id, format!("Hold {}", button.label()))
                }
                _ => {
                    return unsupported_motion(
                        *current,
                        current_curve.copied(),
                        "Gyro trigger activation only supports L2/R2 with threshold 0".to_string(),
                    );
                }
            }
        }
        GyroActivation::Touchpad | GyroActivation::LeftTrackpad | GyroActivation::RightTrackpad => {
            return unsupported_motion(
                *current,
                current_curve.copied(),
                "Touchpad and trackpad gyro activation are not representable".to_string(),
            );
        }
        GyroActivation::AnyOf(_) => {
            return unsupported_motion(
                *current,
                current_curve.copied(),
                "AnyOf gyro activation is not representable".to_string(),
            );
        }
    };

    let settings = MotionSettings {
        mode,
        activation_key,
        activation_trigger,
        sensitivity: sensitivity_to_byte(gyro.sensitivity),
        invert_x: gyro.invert_x,
        invert_y: gyro.invert_y,
    };
    let desired = if stick_output {
        current.with_stick_settings(&settings)
    } else {
        current.with_settings(&settings)
    };
    let curve = stick_output.then(GameSirMotionCurve::default_linear);
    let output = match mode {
        1 => "Left Stick",
        2 => "Right Stick",
        4 => "Mouse",
        _ => "Off",
    };
    MotionProjection {
        summary: format!("{output}, {activation_label}"),
        current: *current,
        current_curve: current_curve.copied(),
        intent: MotionIntent::Write(desired),
        curve,
    }
}

fn unsupported_motion(
    current: GameSirMotionMapping,
    current_curve: Option<GameSirMotionCurve>,
    reason: String,
) -> MotionProjection {
    MotionProjection {
        summary: reason.clone(),
        current,
        current_curve,
        intent: MotionIntent::Unsupported(reason),
        curve: None,
    }
}

pub fn sensitivity_to_byte(sensitivity: f32) -> u8 {
    let value = (sensitivity * 20.0).round();
    if !value.is_finite() || value <= 1.0 {
        1
    } else {
        value.min(100.0) as u8
    }
}

fn activation_source_id(button: Button) -> Option<u8> {
    gamepad_target_id(button).or_else(|| {
        GameSirExtra::ALL
            .into_iter()
            .find(|extra| extra.button() == button)
            .map(GameSirExtra::source_id)
    })
}

pub fn gamepad_target_id(button: Button) -> Option<u8> {
    Some(match button {
        Button::Circle => 0,
        Button::Cross => 1,
        Button::Triangle => 2,
        Button::Square => 3,
        Button::L1 => 4,
        Button::L2 => 5,
        Button::L3 => 6,
        Button::R1 => 7,
        Button::R2 => 8,
        Button::R3 => 9,
        Button::Create => 10,
        Button::Options => 11,
        Button::DPadLeft => 12,
        Button::DPadRight => 13,
        Button::DPadUp => 14,
        Button::DPadDown => 15,
        Button::GameSirShare | Button::Capture => 45,
        _ => return None,
    })
}

fn gamepad_label(id: u8) -> String {
    match id {
        0 => "B".to_string(),
        1 => "A".to_string(),
        2 => "Y".to_string(),
        3 => "X".to_string(),
        4 => "LB".to_string(),
        5 => "LT".to_string(),
        6 => "L3".to_string(),
        7 => "RB".to_string(),
        8 => "RT".to_string(),
        9 => "R3".to_string(),
        10 => "View".to_string(),
        11 => "Menu".to_string(),
        12 => "D-Pad Left".to_string(),
        13 => "D-Pad Right".to_string(),
        14 => "D-Pad Up".to_string(),
        15 => "D-Pad Down".to_string(),
        16..=31 => format!("Wheel Zone {}", id - 15),
        32..=35 => format!("Gyro Wheel {}", id - 31),
        36..=44 => GameSirExtra::from_source_id(id)
            .map(|extra| extra.label().to_string())
            .unwrap_or_else(|| format!("Button {id}")),
        45 => "Capture".to_string(),
        _ => format!("Button {id}"),
    }
}

fn usage_label(usage: u8) -> String {
    KEY_TABLE
        .iter()
        .find(|(name, _)| key_conversion(name) == KeyConversion::Usage(usage))
        .map(|(name, _)| (*name).to_string())
        .unwrap_or_else(|| format!("Usage 0x{usage:02x}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyConversion {
    Modifier(u8),
    Usage(u8),
    Media(u8),
    Unsupported,
}

pub fn key_conversion(name: &str) -> KeyConversion {
    if name.len() == 1 {
        let byte = name.as_bytes()[0];
        if byte.is_ascii_uppercase() {
            return KeyConversion::Usage(0x04 + (byte - b'A'));
        }
        if (b'1'..=b'9').contains(&byte) {
            return KeyConversion::Usage(0x1e + (byte - b'1'));
        }
        if byte == b'0' {
            return KeyConversion::Usage(0x27);
        }
    }
    match name {
        "Esc" => KeyConversion::Usage(0x29),
        "Minus" => KeyConversion::Usage(0x2d),
        "Equal" => KeyConversion::Usage(0x2e),
        "Backspace" => KeyConversion::Usage(0x2a),
        "Tab" => KeyConversion::Usage(0x2b),
        "LeftBracket" => KeyConversion::Usage(0x2f),
        "RightBracket" => KeyConversion::Usage(0x30),
        "Enter" => KeyConversion::Usage(0x28),
        "LeftCtrl" => KeyConversion::Modifier(MODIFIER_LEFT_CTRL),
        "Semicolon" => KeyConversion::Usage(0x33),
        "Apostrophe" => KeyConversion::Usage(0x34),
        "Grave" => KeyConversion::Usage(0x35),
        "LeftShift" => KeyConversion::Modifier(MODIFIER_LEFT_SHIFT),
        "Backslash" => KeyConversion::Usage(0x31),
        "Comma" => KeyConversion::Usage(0x36),
        "Period" => KeyConversion::Usage(0x37),
        "Slash" => KeyConversion::Usage(0x38),
        "RightShift" => KeyConversion::Modifier(MODIFIER_RIGHT_SHIFT),
        "KeypadAsterisk" => KeyConversion::Usage(0x55),
        "LeftAlt" => KeyConversion::Modifier(MODIFIER_LEFT_ALT),
        "Space" => KeyConversion::Usage(0x2c),
        "CapsLock" => KeyConversion::Usage(0x39),
        "F1" => KeyConversion::Usage(0x3a),
        "F2" => KeyConversion::Usage(0x3b),
        "F3" => KeyConversion::Usage(0x3c),
        "F4" => KeyConversion::Usage(0x3d),
        "F5" => KeyConversion::Usage(0x3e),
        "F6" => KeyConversion::Usage(0x3f),
        "F7" => KeyConversion::Usage(0x40),
        "F8" => KeyConversion::Usage(0x41),
        "F9" => KeyConversion::Usage(0x42),
        "F10" => KeyConversion::Usage(0x43),
        "NumLock" => KeyConversion::Usage(0x53),
        "ScrollLock" => KeyConversion::Usage(0x47),
        "Keypad7" => KeyConversion::Usage(0x5f),
        "Keypad8" => KeyConversion::Usage(0x60),
        "Keypad9" => KeyConversion::Usage(0x61),
        "KeypadMinus" => KeyConversion::Usage(0x56),
        "Keypad4" => KeyConversion::Usage(0x5c),
        "Keypad5" => KeyConversion::Usage(0x5d),
        "Keypad6" => KeyConversion::Usage(0x5e),
        "KeypadPlus" => KeyConversion::Usage(0x57),
        "Keypad1" => KeyConversion::Usage(0x59),
        "Keypad2" => KeyConversion::Usage(0x5a),
        "Keypad3" => KeyConversion::Usage(0x5b),
        "Keypad0" => KeyConversion::Usage(0x62),
        "KeypadPeriod" => KeyConversion::Usage(0x63),
        "F11" => KeyConversion::Usage(0x44),
        "F12" => KeyConversion::Usage(0x45),
        "RightCtrl" => KeyConversion::Modifier(MODIFIER_RIGHT_CTRL),
        "KeypadSlash" => KeyConversion::Usage(0x54),
        "PrintScreen" => KeyConversion::Usage(0x46),
        "RightAlt" => KeyConversion::Modifier(MODIFIER_RIGHT_ALT),
        "Home" => KeyConversion::Usage(0x4a),
        "Up" => KeyConversion::Usage(0x52),
        "PageUp" => KeyConversion::Usage(0x4b),
        "Left" => KeyConversion::Usage(0x50),
        "Right" => KeyConversion::Usage(0x4f),
        "End" => KeyConversion::Usage(0x4d),
        "Down" => KeyConversion::Usage(0x51),
        "PageDown" => KeyConversion::Usage(0x4e),
        "Insert" => KeyConversion::Usage(0x49),
        "Delete" => KeyConversion::Usage(0x4c),
        "Mute" => KeyConversion::Media(MEDIA_MUTE),
        "VolumeDown" => KeyConversion::Media(MEDIA_VOLUME_DOWN),
        "VolumeUp" => KeyConversion::Media(MEDIA_VOLUME_UP),
        "Pause" => KeyConversion::Usage(0x48),
        "LeftMeta" => KeyConversion::Modifier(MODIFIER_LEFT_META),
        "RightMeta" => KeyConversion::Unsupported,
        "NextSong" => KeyConversion::Media(MEDIA_NEXT),
        "PlayPause" => KeyConversion::Media(MEDIA_PLAY),
        "PreviousSong" => KeyConversion::Media(MEDIA_PREVIOUS),
        "Stop" => KeyConversion::Media(MEDIA_STOP),
        _ => KeyConversion::Unsupported,
    }
}

pub fn semantic_mismatches(
    plan: &GameSirWritePlan,
    read_back: &GameSirConfigSnapshot,
) -> Vec<String> {
    let mut mismatches = Vec::new();
    for mapping in &plan.key_mappings {
        let label = GameSirExtra::from_source_id(mapping.source())
            .map(GameSirExtra::label)
            .unwrap_or("Mapping");
        match read_back.mapping_for_source_id(mapping.source()) {
            Some(actual) => {
                if !mapping.semantically_equals(actual) {
                    mismatches.push(format!(
                        "{label}: expected {}, read back {}",
                        mapping.decode().label(),
                        actual.decode().label()
                    ));
                }
            }
            None => mismatches.push(format!("{label}: missing from read-back")),
        }
    }
    if let Some(motion) = &plan.motion {
        if motion.semantics() != read_back.motion.semantics() {
            mismatches.push(format!(
                "Gyro: expected {}, read back {}",
                motion.label(),
                read_back.motion.label()
            ));
        }
    }
    if let Some(curve) = &plan.motion_curve {
        match read_back.motion_curve {
            Some(actual) if actual == *curve => {}
            Some(actual) => mismatches.push(format!(
                "Gyro curve: expected {}, read back {}",
                curve.label(),
                actual.label()
            )),
            None => mismatches.push("Gyro curve: missing from read-back".to_string()),
        }
    }
    mismatches
}

pub fn get_key_mapping_report(source: u8) -> Vec<u8> {
    out_frame(KEY_MAPPING_OBJECT, KEY_MAPPING_OP_GET, &[0, source])
}

pub fn set_key_mapping_report(payload: &[u8; 16]) -> Vec<u8> {
    out_frame(KEY_MAPPING_OBJECT, KEY_MAPPING_OP_SET, payload)
}

pub fn get_motion_mapping_report() -> Vec<u8> {
    out_frame(MOTION_MAPPING_OBJECT, MOTION_MAPPING_OP_GET, &[])
}

pub fn set_motion_mapping_report(payload: &[u8; 11]) -> Vec<u8> {
    out_frame(MOTION_MAPPING_OBJECT, MOTION_MAPPING_OP_SET, payload)
}

pub fn get_motion_curve_report() -> Vec<u8> {
    out_frame(MOTION_MAPPING_OBJECT, MOTION_CURVE_OP_GET, &[0])
}

pub fn set_motion_curve_report(payload: &[u8; 19]) -> Vec<u8> {
    out_frame(MOTION_MAPPING_OBJECT, MOTION_CURVE_OP_SET, payload)
}

pub fn save_config_page_report() -> Vec<u8> {
    out_frame(SAVE_CONFIG_OBJECT, SAVE_CONFIG_OP, &[])
}

pub fn parse_key_mapping_reply(data: &[u8]) -> Option<(u8, [u8; 16])> {
    if data.len() < 20
        || data[0] != GAMESIR_REPORT_ID
        || data[2] != KEY_MAPPING_OBJECT
        || data[3] != KEY_MAPPING_OP_GET
    {
        return None;
    }
    let mut payload = [0u8; 16];
    payload.copy_from_slice(&data[4..20]);
    // Source is the mappingKey field (absolute reply byte 10).
    Some((payload[6], payload))
}

pub fn parse_motion_mapping_reply(data: &[u8]) -> Option<[u8; 11]> {
    if data.len() < 15
        || data[0] != GAMESIR_REPORT_ID
        || data[2] != MOTION_MAPPING_OBJECT
        || data[3] != MOTION_MAPPING_OP_GET
    {
        return None;
    }
    let mut payload = [0u8; 11];
    payload.copy_from_slice(&data[4..15]);
    Some(payload)
}

pub fn parse_motion_curve_reply(data: &[u8]) -> Option<[u8; 19]> {
    if data.len() < 23
        || data[0] != GAMESIR_REPORT_ID
        || data[2] != MOTION_MAPPING_OBJECT
        || data[3] != MOTION_CURVE_OP_GET
    {
        return None;
    }
    let mut payload = [0u8; 19];
    payload.copy_from_slice(&data[4..23]);
    Some(payload)
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub fn backup_path() -> PathBuf {
    crate::common::config_dir().join(BACKUP_FILE)
}

pub fn save_backup(snapshot: &GameSirConfigSnapshot) -> Result<()> {
    let path = backup_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(snapshot)
        .context("Cannot serialize the GameSir onboard backup")?;
    fs::write(&path, json).with_context(|| format!("Cannot write {}", path.display()))
}

pub fn load_backup() -> Result<GameSirConfigSnapshot> {
    let path = backup_path();
    let json =
        fs::read_to_string(&path).with_context(|| format!("Cannot read {}", path.display()))?;
    serde_json::from_str(&json).with_context(|| format!("Cannot parse {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remap::{Key, MouseButton, WheelDir};

    fn padded(prefix: &[u8]) -> Vec<u8> {
        let mut frame = prefix.to_vec();
        frame.resize(32, 0);
        frame
    }

    fn slot(binding: Binding) -> BindingSlot {
        binding.into()
    }

    fn slot_with_press(binding: Binding, press: PressType) -> BindingSlot {
        BindingSlot { binding, press }
    }

    fn bindings(entries: Vec<(Button, Vec<BindingSlot>)>) -> HashMap<Button, Vec<BindingSlot>> {
        entries.into_iter().collect()
    }

    fn mapping(source: u8, mapping_type: u8, count: u8, code: [u8; 4]) -> GameSirKeyMapping {
        let mut payload = [0u8; 16];
        payload[6] = source;
        payload[9] = 1;
        payload[10] = mapping_type;
        payload[11] = count;
        payload[12..16].copy_from_slice(&code);
        GameSirKeyMapping { payload }
    }

    fn vacant(source: u8) -> GameSirKeyMapping {
        mapping(source, 0, 0, [0; 4])
    }

    fn native(source: u8) -> GameSirKeyMapping {
        let mut mapping = mapping(source, KEY_MAPPING_TYPE_JOYSTICK, 1, [0; 4]);
        mapping.payload[8] = 0;
        mapping.payload[9] = 0x14;
        mapping
    }

    fn motion(payload: [u8; 11]) -> GameSirMotionMapping {
        GameSirMotionMapping { payload }
    }

    fn curve(payload: [u8; 19]) -> GameSirMotionCurve {
        GameSirMotionCurve { payload }
    }

    fn custom_curve() -> GameSirMotionCurve {
        let mut curve = GameSirMotionCurve::default_linear();
        curve.payload[6] = 60;
        curve.payload[17] = 1;
        curve.payload[18] = 80;
        curve
    }

    fn snapshot_with(
        key_mappings: Vec<GameSirKeyMapping>,
        motion: GameSirMotionMapping,
    ) -> GameSirConfigSnapshot {
        GameSirConfigSnapshot {
            version: BACKUP_VERSION,
            firmware: VERIFIED_FIRMWARE,
            captured_at: 1,
            page: 0,
            key_mappings,
            motion,
            motion_curve: Some(GameSirMotionCurve::default_linear()),
        }
    }

    fn default_snapshot() -> GameSirConfigSnapshot {
        snapshot_with(
            GameSirExtra::ALL
                .iter()
                .map(|extra| vacant(extra.source_id()))
                .collect(),
            motion([40, 40, 0, 0, 0, 0, 0, 50, 50, 0, 0]),
        )
    }

    fn projected(source: GameSirExtra, slots: Vec<BindingSlot>) -> SourceProjection {
        let snapshot = default_snapshot();
        let map = bindings(vec![(source.button(), slots)]);
        let projection = build_projection(&map, &[], &GyroConfig::default(), &snapshot);
        projection
            .sources
            .into_iter()
            .find(|projection| projection.source == source)
            .expect("source projection")
    }

    fn write_payload(source: GameSirExtra, slots: Vec<BindingSlot>) -> [u8; 16] {
        projected(source, slots)
            .intent
            .mapping()
            .expect("write intent")
            .payload
    }

    #[test]
    fn builds_exact_get_key_mapping_frame() {
        assert_eq!(
            get_key_mapping_report(36),
            padded(&[0x07, 0x05, 0x05, 0x02, 0x00, 0x24])
        );
        assert_eq!(
            get_key_mapping_report(44),
            padded(&[0x07, 0x05, 0x05, 0x02, 0x00, 0x2c])
        );
    }

    #[test]
    fn builds_exact_set_key_mapping_frames() {
        let ctrl_shift_a = mapping(
            36,
            KEY_MAPPING_TYPE_KEYBOARD,
            2,
            [MODIFIER_LEFT_CTRL | MODIFIER_LEFT_SHIFT, 0x04, 0, 0],
        );
        assert_eq!(
            set_key_mapping_report(&ctrl_shift_a.payload),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x02, 0x02, 0x03, 0x04, 0x00, 0x00,
            ])
        );

        let gamepad_a = mapping(36, KEY_MAPPING_TYPE_JOYSTICK, 1, [1, 0, 0, 0]);
        assert_eq!(
            set_key_mapping_report(&gamepad_a.payload),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x01, 0x01, 0x01, 0x00, 0x00, 0x00,
            ])
        );

        let mouse_left = mapping(36, KEY_MAPPING_TYPE_MOUSE, 4, [0, 0, 0, 1]);
        assert_eq!(
            set_key_mapping_report(&mouse_left.payload),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x03, 0x04, 0x00, 0x00, 0x00, 0x01,
            ])
        );

        let media_play = mapping(36, KEY_MAPPING_TYPE_MEDIA, 4, [0, 0, 0, MEDIA_PLAY]);
        assert_eq!(
            set_key_mapping_report(&media_play.payload),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x04, 0x04, 0x00, 0x00, 0x00, 0x10,
            ])
        );

        let disabled = mapping(36, 0, 0, [0; 4]);
        assert_eq!(
            set_key_mapping_report(&disabled.payload),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            ])
        );
    }

    #[test]
    fn projects_bindings_to_exact_frames() {
        let keyboard = write_payload(
            GameSirExtra::L4,
            vec![
                slot(Binding::Key(Key::new("LeftCtrl").unwrap())),
                slot(Binding::Key(Key::new("LeftShift").unwrap())),
                slot(Binding::Key(Key::new("A").unwrap())),
            ],
        );
        assert_eq!(
            set_key_mapping_report(&keyboard),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x02, 0x02, 0x03, 0x04, 0x00, 0x00,
            ])
        );

        let gamepad = write_payload(
            GameSirExtra::L4,
            vec![slot(Binding::Gamepad(Button::Cross))],
        );
        assert_eq!(
            set_key_mapping_report(&gamepad),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x01, 0x01, 0x01, 0x00, 0x00, 0x00,
            ])
        );

        let mouse = write_payload(
            GameSirExtra::L4,
            vec![slot(Binding::Mouse(MouseButton::Left))],
        );
        assert_eq!(
            set_key_mapping_report(&mouse),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x03, 0x04, 0x00, 0x00, 0x00, 0x01,
            ])
        );

        let media = write_payload(
            GameSirExtra::L4,
            vec![slot(Binding::Key(Key::new("PlayPause").unwrap()))],
        );
        assert_eq!(
            set_key_mapping_report(&media),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x04, 0x04, 0x00, 0x00, 0x00, 0x10,
            ])
        );

        let disabled = write_payload(GameSirExtra::L4, Vec::new());
        assert_eq!(
            set_key_mapping_report(&disabled),
            padded(&[
                0x07, 0x13, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x01,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            ])
        );
    }

    #[test]
    fn builds_exact_motion_and_save_frames() {
        assert_eq!(
            get_motion_mapping_report(),
            padded(&[0x07, 0x03, 0x04, 0x04])
        );
        let motion = motion([40, 40, 4, 0, 0, 0, 3, 50, 50, 1, 0]);
        assert_eq!(
            set_motion_mapping_report(&motion.payload),
            padded(&[0x07, 0x0e, 0x04, 0x03, 40, 40, 4, 0, 0, 0, 3, 50, 50, 1, 0,])
        );
        assert_eq!(save_config_page_report(), padded(&[0x07, 0x03, 0x08, 0x03]));
    }

    #[test]
    fn builds_exact_motion_curve_frames() {
        assert_eq!(
            get_motion_curve_report(),
            padded(&[0x07, 0x04, 0x04, 0x02, 0x00])
        );
        let curve = GameSirMotionCurve::default_linear();
        assert_eq!(
            curve.payload,
            [
                0, 0, 0, 0, 0, 0, 50, 0, 0, 30, 30, 50, 50, 70, 70, 100, 100, 0, 100
            ]
        );
        assert!(curve.label().contains("Linear"));
        assert_eq!(
            set_motion_curve_report(&curve.payload),
            padded(&[
                0x07, 0x16, 0x04, 0x01, 0, 0, 0, 0, 0, 0, 50, 0, 0, 30, 30, 50, 50, 70, 70, 100,
                100, 0, 100,
            ])
        );
    }

    #[test]
    fn decodes_motion_curve_reply_and_requires_full_payload() {
        let mut reply = vec![0x06, 0x16, 0x04, 0x02];
        let payload = [
            0, 0, 0, 0, 0, 0, 55, 1, 2, 30, 30, 50, 50, 70, 70, 99, 98, 1, 77,
        ];
        reply.extend_from_slice(&payload);
        assert_eq!(parse_motion_curve_reply(&reply), Some(payload));
        assert_eq!(parse_motion_curve_reply(&reply[..22]), None);
        assert_eq!(parse_motion_curve_reply(&[0x06, 0x16, 0x04, 0x01]), None);
    }

    #[test]
    fn decodes_mapping_replies_and_preserves_payloads() {
        let mut reply = vec![0x06, 0x13, 0x05, 0x02];
        let mut payload = [0u8; 16];
        payload[6] = 41;
        payload[10] = 2;
        payload[11] = 2;
        payload[12] = 3;
        payload[13] = 0x04;
        reply.extend_from_slice(&payload);
        assert_eq!(parse_key_mapping_reply(&reply), Some((41, payload)));
        assert_eq!(parse_key_mapping_reply(&reply[..19]), None);

        let mut motion_reply = vec![0x06, 0x0e, 0x04, 0x04];
        motion_reply.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(
            parse_motion_mapping_reply(&motion_reply),
            Some([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11])
        );
        assert_eq!(parse_motion_mapping_reply(&motion_reply[..14]), None);
    }

    #[test]
    fn decodes_native_vacant_and_unknown_mappings() {
        assert_eq!(native(41).decode(), DeviceMapping::Native);
        assert_eq!(vacant(36).decode(), DeviceMapping::Vacant);
        assert_eq!(
            mapping(36, 1, 2, [1, 14, 0, 0]).decode(),
            DeviceMapping::Joystick(vec![1, 14])
        );
        assert_eq!(
            mapping(36, 2, 2, [3, 0x04, 0, 0]).decode(),
            DeviceMapping::Keyboard {
                modifiers: 3,
                usages: vec![0x04]
            }
        );
        assert_eq!(
            mapping(36, 3, 4, [0, 0, 1, 3]).decode(),
            DeviceMapping::Mouse {
                scroll: 1,
                buttons: 3
            }
        );
        assert_eq!(
            mapping(36, 4, 4, [0, 0, 0, MEDIA_PLAY]).decode(),
            DeviceMapping::Media { bits: MEDIA_PLAY }
        );
        let unknown = mapping(36, 9, 4, [0, 0, 0, 0]);
        assert_eq!(unknown.decode(), DeviceMapping::Unknown(unknown.payload));
        assert_eq!(
            mapping(36, 1, 0, [0, 0, 0, 0]).decode(),
            DeviceMapping::Unknown(mapping(36, 1, 0, [0, 0, 0, 0]).payload)
        );
    }

    #[test]
    fn converts_every_key_table_entry_or_marks_it_unsupported() {
        for (name, _) in KEY_TABLE {
            let conversion = key_conversion(name);
            if *name == "RightMeta" {
                assert_eq!(conversion, KeyConversion::Unsupported, "{name}");
            } else {
                assert_ne!(conversion, KeyConversion::Unsupported, "{name}");
            }
        }
        assert_eq!(key_conversion("A"), KeyConversion::Usage(0x04));
        assert_eq!(key_conversion("Z"), KeyConversion::Usage(0x1d));
        assert_eq!(key_conversion("1"), KeyConversion::Usage(0x1e));
        assert_eq!(key_conversion("0"), KeyConversion::Usage(0x27));
        assert_eq!(
            key_conversion("LeftCtrl"),
            KeyConversion::Modifier(MODIFIER_LEFT_CTRL)
        );
        assert_eq!(
            key_conversion("RightAlt"),
            KeyConversion::Modifier(MODIFIER_RIGHT_ALT)
        );
        assert_eq!(
            key_conversion("PlayPause"),
            KeyConversion::Media(MEDIA_PLAY)
        );
        assert_eq!(
            key_conversion("VolumeUp"),
            KeyConversion::Media(MEDIA_VOLUME_UP)
        );
    }

    #[test]
    fn projects_every_gamesir_source() {
        for extra in GameSirExtra::ALL {
            let projection = projected(extra, vec![slot(Binding::Gamepad(Button::Cross))]);
            let mapping = projection.intent.mapping().expect("write intent");
            assert_eq!(mapping.source(), extra.source_id());
            assert_eq!(
                mapping.decode(),
                DeviceMapping::Joystick(vec![1]),
                "{}",
                extra.label()
            );
        }
    }

    #[test]
    fn absent_bindings_leave_the_device_alone() {
        let snapshot = default_snapshot();
        let projection = build_projection(&HashMap::new(), &[], &GyroConfig::default(), &snapshot);
        assert!(
            projection
                .sources
                .iter()
                .all(|source| source.intent == MappingIntent::Leave)
        );
    }

    #[test]
    fn empty_binding_list_writes_vacant() {
        let payload = write_payload(GameSirExtra::L4, Vec::new());
        assert_eq!(payload[10], KEY_MAPPING_TYPE_VACANT);
        assert_eq!(payload[11], 0);
        assert_eq!(&payload[12..16], &[0, 0, 0, 0]);
    }

    #[test]
    fn ignores_layer_bindings() {
        let snapshot = default_snapshot();
        let layer = Layer {
            activator: Button::L1,
            bindings: HashMap::from([(
                Button::GameSirL4,
                vec![slot(Binding::Key(Key::new("A").unwrap()))],
            )]),
        };
        let projection =
            build_projection(&HashMap::new(), &[layer], &GyroConfig::default(), &snapshot);
        let l4 = projection
            .sources
            .iter()
            .find(|source| source.source == GameSirExtra::L4)
            .expect("L4");
        assert_eq!(l4.intent, MappingIntent::Leave);
    }

    #[test]
    fn projects_regular_slots_and_warns_about_press_types() {
        let mixed = projected(
            GameSirExtra::L4,
            vec![
                slot(Binding::Gamepad(Button::Cross)),
                slot_with_press(Binding::Key(Key::new("A").unwrap()), PressType::LongPress),
            ],
        );
        assert!(matches!(mixed.intent, MappingIntent::Write(_)));
        assert_eq!(mixed.warnings.len(), 1);

        let only_long = projected(
            GameSirExtra::L4,
            vec![slot_with_press(
                Binding::Key(Key::new("A").unwrap()),
                PressType::DoubleTap,
            )],
        );
        assert!(matches!(only_long.intent, MappingIntent::Unsupported(_)));
    }

    #[test]
    fn profile_actions_are_unsupported() {
        let projection = projected(
            GameSirExtra::L4,
            vec![slot(Binding::Profile(ProfileAction::Cycle))],
        );
        match projection.intent {
            MappingIntent::Unsupported(reason) => assert!(reason.contains("Profile")),
            other => panic!("expected unsupported, got {other:?}"),
        }
    }

    #[test]
    fn projects_keyboard_and_rejects_too_many_keys() {
        let payload = write_payload(
            GameSirExtra::L4,
            vec![
                slot(Binding::Key(Key::new("LeftCtrl").unwrap())),
                slot(Binding::Key(Key::new("LeftShift").unwrap())),
                slot(Binding::Key(Key::new("A").unwrap())),
            ],
        );
        assert_eq!(payload[10], KEY_MAPPING_TYPE_KEYBOARD);
        assert_eq!(payload[11], 2);
        assert_eq!(payload[12], 3);
        assert_eq!(&payload[13..16], &[0x04, 0, 0]);

        let projection = projected(
            GameSirExtra::L4,
            vec![
                slot(Binding::Key(Key::new("A").unwrap())),
                slot(Binding::Key(Key::new("B").unwrap())),
                slot(Binding::Key(Key::new("C").unwrap())),
                slot(Binding::Key(Key::new("D").unwrap())),
            ],
        );
        assert!(matches!(projection.intent, MappingIntent::Unsupported(_)));
    }

    #[test]
    fn projects_mouse_and_rejects_unsupported_mouse_variants() {
        let payload = write_payload(
            GameSirExtra::R4,
            vec![
                slot(Binding::Mouse(MouseButton::Left)),
                slot(Binding::Wheel(WheelDir::Up)),
            ],
        );
        assert_eq!(payload[10], KEY_MAPPING_TYPE_MOUSE);
        assert_eq!(payload[11], 4);
        assert_eq!(&payload[12..16], &[0, 0, 1, 1]);

        for binding in [
            Binding::Wheel(WheelDir::Left),
            Binding::Wheel(WheelDir::Right),
            Binding::Mouse(MouseButton::Back),
            Binding::Mouse(MouseButton::Forward),
        ] {
            let projection = projected(GameSirExtra::R4, vec![slot(binding)]);
            assert!(matches!(projection.intent, MappingIntent::Unsupported(_)));
        }

        let projection = projected(
            GameSirExtra::R4,
            vec![
                slot(Binding::Wheel(WheelDir::Up)),
                slot(Binding::Wheel(WheelDir::Down)),
            ],
        );
        assert!(matches!(projection.intent, MappingIntent::Unsupported(_)));
    }

    #[test]
    fn projects_media_and_rejects_mixed_types() {
        let payload = write_payload(
            GameSirExtra::T1,
            vec![slot(Binding::Key(Key::new("PlayPause").unwrap()))],
        );
        assert_eq!(payload[10], KEY_MAPPING_TYPE_MEDIA);
        assert_eq!(payload[11], 4);
        assert_eq!(&payload[12..16], &[0, 0, 0, MEDIA_PLAY]);

        let projection = projected(
            GameSirExtra::T1,
            vec![
                slot(Binding::Gamepad(Button::Cross)),
                slot(Binding::Key(Key::new("A").unwrap())),
            ],
        );
        assert!(matches!(projection.intent, MappingIntent::Unsupported(_)));
    }

    #[test]
    fn clears_turbo_and_preserves_unknown_bytes() {
        let snapshot = default_snapshot();
        let mut current = vacant(36);
        current.payload[1] = 0xaa;
        current.payload[2] = 0xbb;
        current.payload[3] = 1;
        current.payload[4] = 2;
        current.payload[5] = 3;
        current.payload[7] = 9;
        current.payload[8] = 7;
        current.payload[9] = 2;
        let map = bindings(vec![(
            Button::GameSirL4,
            vec![slot(Binding::Gamepad(Button::Cross))],
        )]);
        let projection = build_projection(
            &map,
            &[],
            &GyroConfig::default(),
            &snapshot_with(vec![current], snapshot.motion),
        );
        let l4 = projection
            .sources
            .iter()
            .find(|source| source.source == GameSirExtra::L4)
            .expect("L4");
        let payload = l4.intent.mapping().expect("write").payload;
        assert_eq!(&payload[1..6], &[0xaa, 0xbb, 1, 2, 3]);
        assert_eq!(payload[6], 36);
        assert_eq!(&payload[7..10], &[0, 0, 1]);
        assert_eq!(payload[10], KEY_MAPPING_TYPE_JOYSTICK);
        assert_eq!(payload[11], 1);
        assert_eq!(payload[12], 1);
    }

    #[test]
    fn normalizes_native_mappings_when_restoring() {
        let snapshot = snapshot_with(
            vec![
                native(36),
                native(37),
                native(38),
                native(39),
                native(40),
                native(41),
                native(42),
                native(43),
                native(44),
            ],
            motion([40, 40, 0, 0, 0, 0, 0, 50, 50, 0, 0]),
        );
        let plan = snapshot.restore_plan();
        let payload_for = |source: u8| {
            plan.key_mappings
                .iter()
                .find(|mapping| mapping.source() == source)
                .expect("mapping")
                .payload
        };
        assert_eq!(payload_for(36)[10], KEY_MAPPING_TYPE_JOYSTICK);
        assert_eq!(payload_for(36)[11], 1);
        assert_eq!(payload_for(36)[12], 36);
        assert_eq!(payload_for(40)[12], 45);
        assert_eq!(payload_for(41)[12], 10);
        assert_eq!(payload_for(42)[12], 10);
        assert_eq!(payload_for(43)[12], 11);
        assert_eq!(payload_for(44)[12], 11);
    }

    #[test]
    fn restore_preserves_non_native_raw_payloads() {
        let mut current = mapping(36, 2, 2, [3, 0x04, 0, 0]);
        current.payload[1] = 0x42;
        current.payload[3] = 9;
        let snapshot = snapshot_with(vec![current], motion([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]));
        let plan = snapshot.restore_plan();
        assert_eq!(plan.key_mappings[0].payload, current.payload);
        assert_eq!(
            plan.motion.unwrap().payload,
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]
        );
    }

    #[test]
    fn write_plan_skips_unchanged_sources() {
        let snapshot = default_snapshot();
        let payload = write_payload(
            GameSirExtra::L4,
            vec![slot(Binding::Gamepad(Button::Cross))],
        );
        let before = snapshot_with(vec![GameSirKeyMapping { payload }], snapshot.motion);
        let map = bindings(vec![(
            Button::GameSirL4,
            vec![slot(Binding::Gamepad(Button::Cross))],
        )]);
        let projection = build_projection(&map, &[], &GyroConfig::default(), &before);
        assert!(projection.write_plan(&before).is_empty());
    }

    #[test]
    fn native_and_explicit_factory_mappings_compare_equal() {
        let current = native(41);
        let factory = mapping(41, KEY_MAPPING_TYPE_JOYSTICK, 1, [10, 0, 0, 0]);
        assert!(factory.semantically_equals(&current));
        assert!(current.semantically_equals(&factory));

        let before = snapshot_with(vec![current], motion([40, 40, 0, 0, 0, 0, 0, 50, 50, 0, 0]));
        let plan = GameSirWritePlan {
            key_mappings: vec![factory],
            motion: None,
            motion_curve: None,
            skipped: Vec::new(),
        };
        assert!(plan.without_unchanged(&before).is_empty());
        assert!(semantic_mismatches(&plan, &before).is_empty());
    }

    #[test]
    fn read_back_diff_reports_semantic_mismatches() {
        let plan = GameSirWritePlan {
            key_mappings: vec![mapping(36, KEY_MAPPING_TYPE_KEYBOARD, 2, [0, 0x04, 0, 0])],
            motion: Some(motion([40, 40, 4, 0, 0, 0, 3, 50, 50, 1, 0])),
            motion_curve: None,
            skipped: Vec::new(),
        };
        let matching = snapshot_with(
            vec![mapping(36, KEY_MAPPING_TYPE_KEYBOARD, 2, [0, 0x04, 0, 0])],
            motion([40, 40, 4, 0, 0, 0, 3, 50, 50, 1, 0]),
        );
        assert!(semantic_mismatches(&plan, &matching).is_empty());

        let different = snapshot_with(
            vec![mapping(36, KEY_MAPPING_TYPE_KEYBOARD, 2, [0, 0x05, 0, 0])],
            motion([40, 40, 4, 0, 0, 0, 3, 50, 50, 0, 0]),
        );
        assert_eq!(semantic_mismatches(&plan, &different).len(), 2);
    }

    #[test]
    fn read_back_diff_reports_motion_axis_mismatch() {
        let plan = GameSirWritePlan {
            key_mappings: Vec::new(),
            motion: Some(motion([40, 40, 2, 0, 2, 0, 3, 50, 50, 0, 0])),
            motion_curve: None,
            skipped: Vec::new(),
        };
        let matching = snapshot_with(Vec::new(), motion([40, 40, 2, 0, 2, 0, 3, 50, 50, 0, 0]));
        assert!(semantic_mismatches(&plan, &matching).is_empty());

        let wrong_axis = snapshot_with(Vec::new(), motion([40, 40, 2, 0, 0, 0, 3, 50, 50, 0, 0]));
        let mismatches = semantic_mismatches(&plan, &wrong_axis);
        assert_eq!(mismatches.len(), 1);
        assert!(mismatches[0].starts_with("Gyro:"));
    }

    #[test]
    fn stick_projection_sets_global_axis_and_default_curve() {
        let current = motion([10, 20, 4, 1, 1, 0, 0, 10, 10, 0, 0]);
        let mut base = snapshot_with(Vec::new(), current);
        base.motion_curve = Some(custom_curve());
        let config = GyroConfig {
            enabled: true,
            output: GyroOutputMode::RightStick,
            activation: GyroActivation::Always,
            sensitivity: 2.5,
            ..GyroConfig::default()
        };

        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        let desired = projection.motion.intent_mapping().expect("motion write");
        assert_eq!(&desired.payload[..5], &[40, 40, 2, 0, 2]);
        assert_eq!(
            projection.motion.curve,
            Some(GameSirMotionCurve::default_linear())
        );
        assert_eq!(projection.motion.current_curve, Some(custom_curve()));

        let mut config = config;
        config.output = GyroOutputMode::LeftStick;
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        let desired = projection.motion.intent_mapping().expect("motion write");
        assert_eq!(&desired.payload[..5], &[40, 40, 1, 0, 2]);
        assert_eq!(
            projection.motion.curve,
            Some(GameSirMotionCurve::default_linear())
        );
    }

    #[test]
    fn mouse_projection_preserves_axis_and_does_not_write_curve() {
        let current = motion([33, 44, 4, 1, 1, 0, 0, 10, 10, 0, 0]);
        let mut base = snapshot_with(Vec::new(), current);
        base.motion_curve = Some(custom_curve());
        let config = GyroConfig {
            enabled: true,
            output: GyroOutputMode::Mouse,
            activation: GyroActivation::Always,
            sensitivity: 2.5,
            ..GyroConfig::default()
        };

        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        let desired = projection.motion.intent_mapping().expect("motion write");
        assert_eq!(&desired.payload[..5], &[33, 44, 4, 1, 1]);
        assert_eq!(projection.motion.curve, None);
        assert_eq!(projection.motion.current_curve, Some(custom_curve()));
        assert!(!projection.motion.curve_will_change());
    }

    #[test]
    fn projection_plan_includes_and_skips_curve() {
        let current = motion([10, 20, 4, 1, 1, 0, 0, 10, 10, 0, 0]);
        let before = snapshot_with(Vec::new(), current);
        let config = GyroConfig {
            enabled: true,
            output: GyroOutputMode::RightStick,
            activation: GyroActivation::Always,
            ..GyroConfig::default()
        };
        let mut projection = build_projection(&HashMap::new(), &[], &config, &before);
        let plan = projection.write_plan(&before);
        assert_eq!(plan.motion_curve, None, "default curve is unchanged");

        projection.motion.current_curve = Some(custom_curve());
        let mut before_custom = before.clone();
        before_custom.motion_curve = Some(custom_curve());
        let plan = projection.write_plan(&before_custom);
        assert_eq!(
            plan.motion_curve,
            Some(GameSirMotionCurve::default_linear())
        );

        let unchanged = GameSirWritePlan {
            key_mappings: Vec::new(),
            motion: None,
            motion_curve: Some(GameSirMotionCurve::default_linear()),
            skipped: Vec::new(),
        };
        assert!(!unchanged.is_empty());
        assert!(unchanged.without_unchanged(&before).is_empty());
    }

    #[test]
    fn read_back_diff_reports_curve_mismatches() {
        let plan = GameSirWritePlan {
            key_mappings: Vec::new(),
            motion: None,
            motion_curve: Some(GameSirMotionCurve::default_linear()),
            skipped: Vec::new(),
        };
        let matching = default_snapshot();
        assert!(semantic_mismatches(&plan, &matching).is_empty());
        let lines = plan.change_lines(&matching);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("Gyro curve:"));

        let mut changed = matching.clone();
        changed.motion_curve = Some(custom_curve());
        let mismatches = semantic_mismatches(&plan, &changed);
        assert_eq!(mismatches.len(), 1);
        assert!(mismatches[0].contains("Gyro curve"));

        let mut missing = matching;
        missing.motion_curve = None;
        let mismatches = semantic_mismatches(&plan, &missing);
        assert_eq!(mismatches.len(), 1);
        assert!(mismatches[0].contains("missing from read-back"));
    }

    #[test]
    fn restore_plan_includes_curve_only_when_present() {
        let with_curve = default_snapshot();
        assert_eq!(
            with_curve.restore_plan().motion_curve,
            Some(GameSirMotionCurve::default_linear())
        );

        let mut without_curve = default_snapshot();
        without_curve.motion_curve = None;
        assert_eq!(without_curve.restore_plan().motion_curve, None);
    }

    #[test]
    fn projects_gyro_activations() {
        let current = motion([41, 42, 0, 1, 2, 0, 0, 10, 10, 0, 0]);
        let base = GameSirConfigSnapshot {
            version: BACKUP_VERSION,
            firmware: VERIFIED_FIRMWARE,
            captured_at: 1,
            page: 0,
            key_mappings: Vec::new(),
            motion: current,
            motion_curve: Some(GameSirMotionCurve::default_linear()),
        };

        let mut config = GyroConfig {
            enabled: true,
            output: GyroOutputMode::Mouse,
            activation: GyroActivation::Always,
            sensitivity: 2.5,
            invert_x: true,
            ..GyroConfig::default()
        };
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        let desired = projection.motion.intent_mapping().expect("motion write");
        assert_eq!(&desired.payload[..], &[41, 42, 4, 1, 2, 0, 3, 50, 50, 1, 0]);

        config.activation = GyroActivation::Hold { button: Button::L2 };
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        let desired = projection.motion.intent_mapping().expect("motion write");
        assert_eq!(desired.payload[6], 2);
        assert_eq!(desired.payload[5], 5);

        config.activation = GyroActivation::Toggle { button: Button::L1 };
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        let desired = projection.motion.intent_mapping().expect("motion write");
        assert_eq!(desired.payload[6], 1);
        assert_eq!(desired.payload[5], 4);

        config.activation = GyroActivation::Trigger {
            button: Button::R2,
            threshold: 0,
        };
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        let desired = projection.motion.intent_mapping().expect("motion write");
        assert_eq!(desired.payload[6], 2);
        assert_eq!(desired.payload[5], 8);

        config.activation = GyroActivation::Trigger {
            button: Button::R2,
            threshold: 10,
        };
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        assert!(matches!(
            projection.motion.intent,
            MotionIntent::Unsupported(_)
        ));

        config.activation = GyroActivation::Touchpad;
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        assert!(matches!(
            projection.motion.intent,
            MotionIntent::Unsupported(_)
        ));

        config.activation = GyroActivation::AnyOf(vec![GyroActivation::Always]);
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        assert!(matches!(
            projection.motion.intent,
            MotionIntent::Unsupported(_)
        ));

        config.enabled = false;
        let projection = build_projection(&HashMap::new(), &[], &config, &base);
        let desired = projection.motion.intent_mapping().expect("motion write");
        assert_eq!(desired.payload[2], 0);
        assert_eq!(desired.payload[6], 0);
    }

    #[test]
    fn firmware_gate_matches_verified_release() {
        assert_eq!(firmware_support(0x0206), FirmwareSupport::Verified);
        assert_eq!(firmware_support(0x0207), FirmwareSupport::Untested);
        assert_eq!(firmware_support(0x0210), FirmwareSupport::Untested);
        assert_eq!(firmware_support(0x0100), FirmwareSupport::Blocked);
        assert_eq!(firmware_support(0x0300), FirmwareSupport::Blocked);
        assert_eq!(firmware_support(0), FirmwareSupport::Blocked);
        assert_eq!(firmware_label(0x0206), "2.0.6");
        assert_eq!(firmware_label(0x0213), "2.1.3");
        assert!(write_firmware_gate(0x0206).is_ok());
        assert!(write_firmware_gate(0x0207).is_ok());
        assert!(write_firmware_gate(0x0100).is_err());
        assert!(write_firmware_gate(0x0300).is_err());
    }

    #[test]
    fn old_backup_without_curve_still_loads() {
        let json = serde_json::json!({
            "version": 1,
            "firmware": 0x0206u16,
            "captured_at": 1u64,
            "page": 0,
            "key_mappings": [],
            "motion": { "payload": [40, 40, 0, 0, 0, 0, 0, 50, 50, 0, 0] }
        });
        let snapshot: GameSirConfigSnapshot =
            serde_json::from_value(json).expect("old backup should load");
        assert_eq!(snapshot.motion_curve, None);
    }

    #[test]
    fn backup_json_round_trips() {
        let snapshot = snapshot_with(
            GameSirExtra::ALL
                .iter()
                .map(|extra| native(extra.source_id()))
                .collect(),
            motion([40, 40, 4, 0, 0, 0, 3, 50, 50, 0, 0]),
        );
        let json = serde_json::to_string(&snapshot).expect("serialize");
        let decoded: GameSirConfigSnapshot = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, snapshot);
    }

    impl MotionProjection {
        fn intent_mapping(&self) -> Option<&GameSirMotionMapping> {
            match &self.intent {
                MotionIntent::Write(mapping) => Some(mapping),
                MotionIntent::Unsupported(_) => None,
            }
        }
    }

    #[test]
    fn change_lines_describe_exact_changes() {
        let before = default_snapshot();
        let map = bindings(vec![(
            Button::GameSirL4,
            vec![slot(Binding::Key(Key::new("A").unwrap()))],
        )]);
        let projection = build_projection(&map, &[], &GyroConfig::default(), &before);
        let plan = projection.write_plan(&before);
        let lines = plan.change_lines(&before);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0], "L4: Disabled -> Keyboard A");
    }
}
