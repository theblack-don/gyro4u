use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::inputs::{Button, ControllerState};

pub const RAW_COUNTS_PER_DPS: f32 = 16.0;
#[cfg(test)]
const TIMESTAMP_UNITS_PER_SECOND: f32 = 3_000_000.0;
const DT_MIN: f32 = 0.0005;
const DT_MAX: f32 = 0.02;
const MAX_COUNTS_PER_TICK: f32 = 4096.0;

#[cfg(test)]
fn timestamp_delta_seconds(delta: u32) -> f32 {
    delta as f32 / TIMESTAMP_UNITS_PER_SECOND
}

fn timestamp_delta_seconds_scaled(delta: u32, unit_us: f32) -> f32 {
    delta as f32 * unit_us.max(f32::EPSILON) / 1_000_000.0
}

fn clamp_dt(dt: f32) -> f32 {
    dt.clamp(DT_MIN, DT_MAX)
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct GyroConfig {
    pub enabled: bool,
    pub activation: GyroActivation,
    pub output: GyroOutputMode,
    pub dots_per_360: f32,
    pub sensitivity: f32,
    pub output_mixer: f32,
    pub acceleration: GyroAcceleration,
    pub speed_deadzone: f32,
    pub precision_speed: f32,
    pub smoothing: f32,
    pub horizontal_axis: GyroHorizontalAxis,
    pub invert_x: bool,
    pub invert_y: bool,
    pub stick_max_rate: f32,
    pub stick_sensitivity: f32,
    pub stick_deadzone: f32,
    pub stick_min_output: f32,
    pub stick_curve: GyroStickCurve,
    pub bias_dps: [f32; 3],
}

impl Default for GyroConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            activation: GyroActivation::Touchpad,
            output: GyroOutputMode::Mouse,
            dots_per_360: 6545.0,
            sensitivity: 2.5,
            output_mixer: 0.0,
            acceleration: GyroAcceleration::Off,
            speed_deadzone: 0.36,
            precision_speed: 0.75,
            smoothing: 0.0,
            horizontal_axis: GyroHorizontalAxis::Yaw,
            invert_x: false,
            invert_y: false,
            stick_max_rate: 360.0,
            stick_sensitivity: 1.0,
            stick_deadzone: 0.05,
            stick_min_output: 0.0,
            stick_curve: GyroStickCurve::Linear,
            bias_dps: [0.0; 3],
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum GyroActivation {
    Always,
    Hold {
        button: Button,
    },
    Toggle {
        button: Button,
    },
    #[default]
    Touchpad,
    LeftTrackpad,
    RightTrackpad,
    Trigger {
        button: Button,
        threshold: u8,
    },
    AnyOf(Vec<GyroActivation>),
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum GyroAcceleration {
    #[default]
    Off,
    Linear,
    Relaxed,
    Aggressive,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum GyroOutputMode {
    #[default]
    Mouse,
    RightStick,
    LeftStick,
}

impl GyroOutputMode {
    pub fn is_stick(self) -> bool {
        matches!(self, Self::RightStick | Self::LeftStick)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mouse => "Mouse",
            Self::RightStick => "Right Stick",
            Self::LeftStick => "Left Stick",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum GyroStickCurve {
    #[default]
    Linear,
    Relaxed,
    Aggressive,
    Exponential,
}

impl GyroStickCurve {
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Relaxed => "Relaxed",
            Self::Aggressive => "Aggressive",
            Self::Exponential => "Exponential",
        }
    }

    fn apply(self, t: f32) -> f32 {
        match self {
            Self::Linear => t,
            Self::Relaxed => t * t,
            Self::Aggressive => t.sqrt(),
            Self::Exponential => t * t * t,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum GyroHorizontalAxis {
    #[default]
    Yaw,
    YawRoll,
}

impl GyroHorizontalAxis {
    pub fn label(self) -> &'static str {
        match self {
            Self::Yaw => "Yaw",
            Self::YawRoll => "Yaw + Roll",
        }
    }

    pub(crate) fn horizontal(self, yaw: f32, roll: f32) -> f32 {
        match self {
            Self::Yaw => yaw,
            Self::YawRoll => {
                let mag = (yaw * yaw + roll * roll).sqrt();
                if yaw.abs() >= roll.abs() {
                    yaw.signum() * mag
                } else {
                    roll.signum() * mag
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GyroOutput {
    pub mouse: (i32, i32),
    pub stick: Option<[f32; 2]>,
}

pub fn apply_stick_deflection(x: &mut u8, y: &mut u8, d: [f32; 2]) {
    fn offset(value: f32) -> f32 {
        if value.is_finite() {
            (value.clamp(-1.0, 1.0) * 128.0).round()
        } else {
            0.0
        }
    }
    *x = (*x as f32 + offset(d[0])).clamp(0.0, 255.0) as u8;
    *y = (*y as f32 + offset(d[1])).clamp(0.0, 255.0) as u8;
}

impl GyroConfig {
    pub fn dps_from_raw(&self, raw: [i16; 3]) -> [f32; 3] {
        std::array::from_fn(|i| raw[i] as f32 / RAW_COUNTS_PER_DPS - self.bias_dps[i])
    }

    pub fn dps_from_state(&self, s: &ControllerState) -> [f32; 3] {
        let scale = if s.gyro_counts_per_dps.is_finite() && s.gyro_counts_per_dps > 0.0 {
            s.gyro_counts_per_dps
        } else {
            RAW_COUNTS_PER_DPS
        };
        if (scale - RAW_COUNTS_PER_DPS).abs() < f32::EPSILON {
            return self.dps_from_raw(s.gyro);
        }
        std::array::from_fn(|i| s.gyro[i] as f32 / scale - self.bias_dps[i])
    }

    pub fn acceleration_multiplier(&self, speed: f32) -> f32 {
        let t = (speed / 360.0).max(0.0);
        let multiplier = match self.acceleration {
            GyroAcceleration::Off => 1.0,
            GyroAcceleration::Linear => 1.0 + 2.0 * t,
            GyroAcceleration::Relaxed => 1.0 + 3.0 * t * t,
            GyroAcceleration::Aggressive => 1.0 + 1.5 * t.sqrt(),
        };
        multiplier.min(8.0)
    }

    pub fn precision_multiplier(&self, speed: f32) -> f32 {
        if self.precision_speed > self.speed_deadzone && speed < self.precision_speed {
            (speed / self.precision_speed).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    pub fn mixer_factors(&self) -> (f32, f32) {
        let mixer = self.output_mixer.clamp(-1.0, 1.0);
        (1.0 - mixer.max(0.0), 1.0 - (-mixer).max(0.0))
    }

    pub fn stick_deflection(&self, yaw: f32, pitch: f32) -> [f32; 2] {
        let speed = (yaw * yaw + pitch * pitch).sqrt();
        if !speed.is_finite() || speed <= f32::EPSILON {
            return [0.0, 0.0];
        }

        let max_rate = if self.stick_max_rate.is_finite() {
            self.stick_max_rate.max(1.0)
        } else {
            360.0
        };
        let sensitivity = if self.stick_sensitivity.is_finite() {
            self.stick_sensitivity.clamp(0.1, 10.0)
        } else {
            1.0
        };
        let t = (speed * sensitivity / max_rate).clamp(0.0, 1.0);
        let deadzone = self.stick_deadzone.clamp(0.0, 0.95);
        if t <= deadzone {
            return [0.0, 0.0];
        }

        let min_output = if self.stick_min_output.is_finite() {
            self.stick_min_output.clamp(0.0, 0.95)
        } else {
            0.0
        };
        let scaled = ((t - deadzone) / (1.0 - deadzone)).clamp(0.0, 1.0);
        let shaped = self.stick_curve.apply(scaled);
        let magnitude = min_output + shaped * (1.0 - min_output);
        let dir_x = yaw / speed;
        let dir_y = pitch / speed;
        let invert_x = if self.invert_x { -1.0 } else { 1.0 };
        let invert_y = if self.invert_y { -1.0 } else { 1.0 };
        [
            (dir_x * magnitude * invert_x).clamp(-1.0, 1.0),
            (dir_y * magnitude * invert_y).clamp(-1.0, 1.0),
        ]
    }
}

#[derive(Clone, Debug)]
pub struct GyroRuntime {
    prev_ts: u32,
    primed: bool,
    filter_primed: bool,
    smoothed: [f32; 3],
    accum: [f32; 2],
    deadzone_active: bool,
    toggle_states: HashMap<Button, bool>,
    prev_toggle_buttons: HashSet<Button>,
}

impl Default for GyroRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl GyroRuntime {
    pub fn new() -> Self {
        Self {
            prev_ts: 0,
            primed: false,
            filter_primed: false,
            smoothed: [0.0; 3],
            accum: [0.0; 2],
            deadzone_active: false,
            toggle_states: HashMap::new(),
            prev_toggle_buttons: HashSet::new(),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn is_activation_active(
        &mut self,
        s: &ControllerState,
        activation: &GyroActivation,
        touchpad_owned: bool,
    ) -> bool {
        match activation {
            GyroActivation::Always => true,
            GyroActivation::Hold { button } => button.is_pressed(s),
            GyroActivation::Toggle { button } => {
                let pressed = button.is_pressed(s);
                if pressed && !self.prev_toggle_buttons.contains(button) {
                    let state = self.toggle_states.entry(*button).or_insert(false);
                    *state = !*state;
                }
                if pressed {
                    self.prev_toggle_buttons.insert(*button);
                } else {
                    self.prev_toggle_buttons.remove(button);
                }
                self.toggle_states.get(button).copied().unwrap_or(false)
            }
            GyroActivation::Touchpad => {
                (touchpad_owned && s.touch_count == 1)
                    || s.steam_left_pad.touch
                    || s.steam_right_pad.touch
            }
            GyroActivation::LeftTrackpad => s.steam_left_pad.touch,
            GyroActivation::RightTrackpad => s.steam_right_pad.touch,
            GyroActivation::Trigger { button, threshold } => match button {
                Button::L2 => s.l2 >= *threshold,
                Button::R2 => s.r2 >= *threshold,
                _ => false,
            },
            GyroActivation::AnyOf(list) => {
                let mut active = false;
                for source in list {
                    // Evaluate every source so toggle edges update while another is active.
                    active |= self.is_activation_active(s, source, touchpad_owned);
                }
                active
            }
        }
    }

    fn reset_filter(&mut self) {
        self.prev_ts = 0;
        self.primed = false;
        self.filter_primed = false;
        self.smoothed = [0.0; 3];
        self.accum = [0.0; 2];
        self.deadzone_active = false;
    }

    /// Kept for existing callers; daemon uses `process_output`.
    #[allow(dead_code)]
    pub fn process(
        &mut self,
        s: &ControllerState,
        cfg: &GyroConfig,
        touchpad_owned: bool,
    ) -> (i32, i32) {
        self.process_output(s, cfg, touchpad_owned).mouse
    }

    pub fn process_output(
        &mut self,
        s: &ControllerState,
        cfg: &GyroConfig,
        touchpad_owned: bool,
    ) -> GyroOutput {
        let centered = GyroOutput {
            mouse: (0, 0),
            stick: cfg.output.is_stick().then_some([0.0, 0.0]),
        };

        if !cfg.enabled {
            self.reset();
            return centered;
        }

        let active = self.is_activation_active(s, &cfg.activation, touchpad_owned);

        if !active {
            self.reset_filter();
            return centered;
        }

        let rate = cfg.dps_from_state(s);

        if !self.primed {
            self.prev_ts = s.sensor_timestamp;
            self.primed = true;
            self.smoothed = rate;
            self.filter_primed = true;
            return centered;
        }

        let delta = s.sensor_timestamp.wrapping_sub(self.prev_ts);
        self.prev_ts = s.sensor_timestamp;
        if delta == 0 {
            return GyroOutput {
                mouse: (0, 0),
                stick: None,
            };
        }
        let dt = clamp_dt(timestamp_delta_seconds_scaled(delta, s.timestamp_unit_us));

        if self.filter_primed {
            let smoothing = cfg.smoothing.clamp(0.0, 0.95);
            for (smoothed, current) in self.smoothed.iter_mut().zip(rate) {
                *smoothed = *smoothed * smoothing + current * (1.0 - smoothing);
            }
        } else {
            self.smoothed = rate;
            self.filter_primed = true;
        }

        // Raw +RY = yaw left, raw +RZ = roll left, raw +RX = pitch up on DualSense; negate for right/up.
        let yaw = -self.smoothed[1];
        let pitch = -self.smoothed[0];
        let roll = -self.smoothed[2];
        let horizontal = cfg.horizontal_axis.horizontal(yaw, roll);
        let speed = (horizontal * horizontal + pitch * pitch).sqrt();

        let deadzone = cfg.speed_deadzone.max(0.0);
        if self.deadzone_active {
            if speed < deadzone * 0.8 {
                self.deadzone_active = false;
                self.accum = [0.0; 2];
                return centered;
            }
        } else if speed < deadzone {
            self.accum = [0.0; 2];
            return centered;
        } else {
            self.deadzone_active = true;
        }

        if cfg.output.is_stick() {
            return GyroOutput {
                mouse: (0, 0),
                stick: Some(cfg.stick_deflection(horizontal, pitch)),
            };
        }

        let precision = cfg.precision_multiplier(speed);
        let accel = cfg.acceleration_multiplier(speed);
        let (h, v) = cfg.mixer_factors();
        let scale = dt * (cfg.dots_per_360 / 360.0) * cfg.sensitivity.max(0.0) * accel * precision;

        let x = if cfg.invert_x {
            -horizontal
        } else {
            horizontal
        } * scale
            * h;
        let y = if cfg.invert_y { -pitch } else { pitch } * scale * v;

        self.accum[0] += x;
        self.accum[1] += y;
        let out_x = self.accum[0]
            .trunc()
            .clamp(-MAX_COUNTS_PER_TICK, MAX_COUNTS_PER_TICK) as i32;
        let out_y = self.accum[1]
            .trunc()
            .clamp(-MAX_COUNTS_PER_TICK, MAX_COUNTS_PER_TICK) as i32;
        self.accum[0] -= out_x as f32;
        self.accum[1] -= out_y as f32;
        GyroOutput {
            mouse: (out_x, out_y),
            stick: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::{BTN_CROSS, BTN_L3, BTN_R3, BTN_TRIANGLE, EXTRA_BTN_RIGHT_PAD_TOUCH};

    fn cfg() -> GyroConfig {
        GyroConfig {
            enabled: true,
            activation: GyroActivation::Always,
            sensitivity: 1.0,
            speed_deadzone: 0.0,
            precision_speed: 0.0,
            ..Default::default()
        }
    }

    fn sample(ts: u32, gyro: [i16; 3]) -> ControllerState {
        ControllerState {
            gyro,
            sensor_timestamp: ts,
            ..ControllerState::default()
        }
    }

    fn run_ticks(cfg: &GyroConfig, gyro: [i16; 3], dt_raw: u32, ticks: u32) -> (i32, i32) {
        let mut runtime = GyroRuntime::new();
        let mut ts = 0u32;
        let mut out = (0, 0);
        for _ in 0..=ticks {
            let (x, y) = runtime.process(&sample(ts, gyro), cfg, true);
            out.0 += x;
            out.1 += y;
            ts = ts.wrapping_add(dt_raw);
        }
        out
    }

    fn stick_cfg() -> GyroConfig {
        GyroConfig {
            output: GyroOutputMode::RightStick,
            stick_deadzone: 0.0,
            ..cfg()
        }
    }

    fn run_output(cfg: &GyroConfig, gyro: [i16; 3], dt_raw: u32, ticks: u32) -> Vec<GyroOutput> {
        let mut runtime = GyroRuntime::new();
        let mut ts = 0u32;
        let mut out = Vec::new();
        for _ in 0..=ticks {
            out.push(runtime.process_output(&sample(ts, gyro), cfg, true));
            ts = ts.wrapping_add(dt_raw);
        }
        out
    }

    #[test]
    fn defaults_match_spec() {
        let cfg = GyroConfig::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.activation, GyroActivation::Touchpad);
        assert_eq!(cfg.dots_per_360, 6545.0);
        assert_eq!(cfg.sensitivity, 2.5);
        assert_eq!(cfg.output_mixer, 0.0);
        assert_eq!(cfg.acceleration, GyroAcceleration::Off);
        assert_eq!(cfg.speed_deadzone, 0.36);
        assert_eq!(cfg.precision_speed, 0.75);
        assert_eq!(cfg.smoothing, 0.0);
        assert_eq!(cfg.horizontal_axis, GyroHorizontalAxis::Yaw);
        assert!(!cfg.invert_x);
        assert!(!cfg.invert_y);
        assert_eq!(cfg.output, GyroOutputMode::Mouse);
        assert_eq!(cfg.stick_max_rate, 360.0);
        assert_eq!(cfg.stick_sensitivity, 1.0);
        assert_eq!(cfg.stick_deadzone, 0.05);
        assert_eq!(cfg.stick_min_output, 0.0);
        assert_eq!(cfg.stick_curve, GyroStickCurve::Linear);
        assert_eq!(cfg.bias_dps, [0.0; 3]);
    }

    #[test]
    fn serde_uses_defaults_for_missing_fields() {
        let parsed: GyroConfig = serde_json::from_str("{}").expect("parse empty config");
        assert_eq!(parsed, GyroConfig::default());
        assert_eq!(parsed.horizontal_axis, GyroHorizontalAxis::Yaw);

        let legacy: GyroConfig =
            serde_json::from_str(r#"{"stick_max_rate":360.0,"stick_deadzone":0.05}"#)
                .expect("parse config without stick_sensitivity");
        assert_eq!(legacy.stick_sensitivity, 1.0);
        assert_eq!(legacy.stick_min_output, 0.0);
        assert_eq!(legacy.horizontal_axis, GyroHorizontalAxis::Yaw);
    }

    #[test]
    fn serde_round_trips_activation() {
        let cfg = GyroConfig {
            enabled: true,
            activation: GyroActivation::Trigger {
                button: Button::R2,
                threshold: 42,
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&cfg).expect("serialize");
        let back: GyroConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, cfg);
    }

    #[test]
    fn raw_counts_convert_to_dps() {
        let cfg = GyroConfig::default();
        assert_eq!(cfg.dps_from_raw([1440, 0, 0])[0], 90.0);
        assert_eq!(cfg.dps_from_raw([-1440, 0, 0])[0], -90.0);
    }

    #[test]
    fn bias_is_subtracted_from_raw_rates() {
        let cfg = GyroConfig {
            bias_dps: [1.5, -0.7, -0.5],
            ..Default::default()
        };
        let dps = cfg.dps_from_raw([1464, -11, -8]);
        assert!((dps[0] - 90.0).abs() < 1e-4);
        assert!((dps[1] - 0.0).abs() < 0.1);
        assert!((dps[2] - 0.0).abs() < 0.1);
    }

    #[test]
    fn timestamp_seconds_and_clamp() {
        assert_eq!(timestamp_delta_seconds(3_000_000), 1.0);
        assert_eq!(timestamp_delta_seconds(1_500), 0.0005);
        assert_eq!(clamp_dt(1.0), 0.02);
        assert_eq!(clamp_dt(0.0), 0.0005);
    }

    #[test]
    fn timestamp_wrap_delta_is_positive() {
        let prev = u32::MAX - 999;
        assert_eq!(1000u32.wrapping_sub(prev), 2000);
    }

    #[test]
    fn wrapped_timestamp_produces_dt() {
        let cfg = cfg();
        let mut runtime = GyroRuntime::new();
        let start = u32::MAX - 14_999;
        runtime.process(&sample(start, [0, 1440, 0]), &cfg, true);
        let (x, _) = runtime.process(
            &sample(start.wrapping_add(30_000), [0, 1440, 0]),
            &cfg,
            true,
        );
        assert_ne!(x, 0, "wrapped timestamp should still produce motion");
    }

    #[test]
    fn ninety_dps_for_one_second() {
        let out = run_ticks(&cfg(), [0, 1440, 0], 60_000, 50);
        assert_eq!(out.1, 0);
        assert!(
            (out.0 as f32 + 1636.25).abs() <= 1.0,
            "expected ~1636 counts, got {}",
            out.0
        );
    }

    #[test]
    fn deadzone_uses_release_hysteresis() {
        let mut cfg = cfg();
        cfg.speed_deadzone = 10.0;
        let mut runtime = GyroRuntime::new();
        let mut ts = 0u32;
        let mut tick = |raw_yaw: i16| {
            let out = runtime.process(&sample(ts, [0, raw_yaw, 0]), &cfg, true);
            ts = ts.wrapping_add(30_000);
            out
        };

        assert_eq!(tick(80), (0, 0));
        assert_eq!(tick(80), (0, 0));
        assert_ne!(tick(192), (0, 0));
        assert_ne!(tick(144), (0, 0));
        assert_eq!(tick(112), (0, 0));
        assert_eq!(tick(144), (0, 0));
        assert_ne!(tick(192), (0, 0));
    }

    #[test]
    fn precision_multiplier_scales_low_speed() {
        let mut cfg = cfg();
        cfg.precision_speed = 100.0;
        assert_eq!(cfg.precision_multiplier(50.0), 0.5);
        assert_eq!(cfg.precision_multiplier(100.0), 1.0);
        assert_eq!(cfg.precision_multiplier(200.0), 1.0);

        let out = run_ticks(&cfg, [0, 800, 0], 30_000, 1);
        assert_eq!(out, (-4, 0));
    }

    #[test]
    fn acceleration_curves_and_cap() {
        let mut cfg = cfg();
        assert_eq!(cfg.acceleration_multiplier(360.0), 1.0);

        cfg.acceleration = GyroAcceleration::Linear;
        assert_eq!(cfg.acceleration_multiplier(360.0), 3.0);

        cfg.acceleration = GyroAcceleration::Relaxed;
        assert_eq!(cfg.acceleration_multiplier(360.0), 4.0);

        cfg.acceleration = GyroAcceleration::Aggressive;
        assert_eq!(cfg.acceleration_multiplier(360.0), 2.5);

        cfg.acceleration = GyroAcceleration::Linear;
        assert_eq!(cfg.acceleration_multiplier(360_000.0), 8.0);
        cfg.acceleration = GyroAcceleration::Aggressive;
        assert_eq!(cfg.acceleration_multiplier(360_000.0), 8.0);
    }

    #[test]
    fn mixer_factors_match_mapping() {
        let mut cfg = cfg();
        assert_eq!(cfg.mixer_factors(), (1.0, 1.0));
        cfg.output_mixer = 1.0;
        assert_eq!(cfg.mixer_factors(), (0.0, 1.0));
        cfg.output_mixer = -1.0;
        assert_eq!(cfg.mixer_factors(), (1.0, 0.0));
        cfg.output_mixer = 0.5;
        assert_eq!(cfg.mixer_factors(), (0.5, 1.0));
        cfg.output_mixer = -0.5;
        assert_eq!(cfg.mixer_factors(), (1.0, 0.5));
    }

    #[test]
    fn smoothing_uses_previous_sample() {
        let mut cfg = cfg();
        cfg.smoothing = 0.5;
        let mut runtime = GyroRuntime::new();

        runtime.process(&sample(0, [0, 1600, 0]), &cfg, true);
        let (x, _) = runtime.process(&sample(30_000, [0, 0, 0]), &cfg, true);

        assert_eq!(x, -9);
    }

    #[test]
    fn invert_axes_flip_output() {
        let mut cfg = cfg();
        cfg.invert_x = true;
        cfg.invert_y = true;
        let out = run_ticks(&cfg, [1440, 1440, 0], 30_000, 1);
        assert_eq!(out, (16, 16));
    }

    #[test]
    fn default_axis_signs() {
        let out = run_ticks(&cfg(), [0, 1440, 0], 30_000, 1);
        assert!(out.0 < 0, "raw +RY (yaw left) should move REL_X negative");
        assert_eq!(out.1, 0);

        let out = run_ticks(&cfg(), [1440, 0, 0], 30_000, 1);
        assert!(out.1 < 0, "raw +RX (pitch up) should move REL_Y negative");
        assert_eq!(out.0, 0);

        let mut inverted = cfg();
        inverted.invert_x = true;
        inverted.invert_y = true;
        let out = run_ticks(&inverted, [1440, 1440, 0], 30_000, 1);
        assert!(out.0 > 0, "Invert X flips yaw");
        assert!(out.1 > 0, "Invert Y flips pitch");
    }

    #[test]
    fn horizontal_axis_yaw_ignores_roll() {
        let cfg = cfg();
        assert_eq!(cfg.horizontal_axis, GyroHorizontalAxis::Yaw);

        assert_eq!(run_ticks(&cfg, [0, 0, 1440], 30_000, 1), (0, 0));
        assert_eq!(run_ticks(&cfg, [0, 0, -1440], 30_000, 1), (0, 0));

        let out = run_output(&stick_cfg(), [0, 0, 1440], 30_000, 1);
        assert_eq!(out[1].stick, Some([0.0, 0.0]));
    }

    #[test]
    fn horizontal_axis_yaw_roll_mouse_output() {
        let yaw_roll = GyroConfig {
            horizontal_axis: GyroHorizontalAxis::YawRoll,
            ..cfg()
        };

        let roll_right = run_ticks(&yaw_roll, [0, 0, -1440], 30_000, 1);
        let yaw_right = run_ticks(&yaw_roll, [0, -1440, 0], 30_000, 1);
        assert!(roll_right.0 > 0, "roll right should move X positive");
        assert_eq!(roll_right, yaw_right);

        let roll_left = run_ticks(&yaw_roll, [0, 0, 1440], 30_000, 1);
        let yaw_left = run_ticks(&yaw_roll, [0, 1440, 0], 30_000, 1);
        assert!(roll_left.0 < 0, "roll left should move X negative");
        assert_eq!(roll_left, yaw_left);

        assert_eq!(run_ticks(&yaw_roll, [0, 0, 0], 30_000, 1), (0, 0));

        let single = yaw_right.0 as f32;
        let combined = run_ticks(&yaw_roll, [0, -1440, -1440], 30_000, 1);
        assert!(combined.0 > 0, "same-sign yaw + roll stays positive");
        assert!((combined.0 as f32 - single * std::f32::consts::SQRT_2).abs() <= 2.0);
        assert!(
            combined.0 < yaw_right.0 * 2,
            "combined adds magnitude, not linearly"
        );
        assert_eq!(combined.1, 0);

        let opposing = run_ticks(&yaw_roll, [0, -1440, 1440], 30_000, 1);
        assert!(opposing.0 > 0, "yaw wins tie and output stays positive");
        assert_eq!(opposing, combined);

        let roll_dominant = run_ticks(&yaw_roll, [0, -1440, 2880], 30_000, 1);
        assert!(
            roll_dominant.0 < 0,
            "stronger opposing roll chooses direction"
        );
        assert!((roll_dominant.0.abs() as f32 - single * 5.0_f32.sqrt()).abs() <= 2.0);
        assert_eq!(roll_dominant.1, 0);

        let yaw_pitch = run_ticks(&cfg(), [1440, 0, 0], 30_000, 1);
        let yaw_roll_pitch = run_ticks(&yaw_roll, [1440, 0, 0], 30_000, 1);
        assert_eq!(yaw_roll_pitch, yaw_pitch);
    }

    #[test]
    fn horizontal_axis_yaw_roll_stick_output() {
        let mut cfg = stick_cfg();
        cfg.horizontal_axis = GyroHorizontalAxis::YawRoll;

        let roll_right = run_output(&cfg, [0, 0, -1440], 30_000, 1);
        let yaw_right = run_output(&cfg, [0, -1440, 0], 30_000, 1);
        assert_eq!(roll_right[1].stick, yaw_right[1].stick);
        let d = roll_right[1].stick.expect("stick output");
        assert!((d[0] - 0.25).abs() < 1e-4, "roll right -> +x, got {d:?}");
        assert!(d[1].abs() < 1e-6);

        let mut left = cfg.clone();
        left.output = GyroOutputMode::LeftStick;
        let out = run_output(&left, [0, 0, -1440], 30_000, 1);
        assert!((out[1].stick.expect("stick output")[0] - 0.25).abs() < 1e-4);

        let mut inverted = cfg.clone();
        inverted.invert_x = true;
        let out = run_output(&inverted, [0, 0, -1440], 30_000, 1);
        assert!((out[1].stick.expect("stick output")[0] + 0.25).abs() < 1e-4);

        let mut deadzoned = cfg.clone();
        deadzoned.speed_deadzone = 10.0;
        let out = run_output(&deadzoned, [0, 0, -144], 30_000, 1);
        assert_eq!(out[1].stick, Some([0.0, 0.0]));

        let combined = run_output(&cfg, [0, -1440, -1440], 30_000, 1);
        let d = combined[1].stick.expect("stick output");
        assert!((d[0] - 0.25 * std::f32::consts::SQRT_2).abs() < 1e-4);
        assert!(d[1].abs() < 1e-6);

        let opposing = run_output(&cfg, [0, -1440, 1440], 30_000, 1);
        let d = opposing[1].stick.expect("stick output");
        assert!(d[0] > 0.0, "yaw wins tie and output stays positive");
        assert!((d[0] - 0.25 * std::f32::consts::SQRT_2).abs() < 1e-4);
        assert!(d[1].abs() < 1e-6);

        let roll_dominant = run_output(&cfg, [0, -1440, 2880], 30_000, 1);
        let d = roll_dominant[1].stick.expect("stick output");
        assert!(d[0] < 0.0, "stronger opposing roll chooses direction");
        assert!((d[0] + 0.25 * 5.0_f32.sqrt()).abs() < 1e-4);
        assert!(d[1].abs() < 1e-6);

        let zero = run_output(&cfg, [0, 0, 0], 30_000, 1);
        assert_eq!(zero[1].stick, Some([0.0, 0.0]));
    }

    #[test]
    fn output_defaults_and_legacy_serde() {
        let cfg = GyroConfig::default();
        assert_eq!(cfg.output, GyroOutputMode::Mouse);
        assert_eq!(cfg.stick_max_rate, 360.0);
        assert_eq!(cfg.stick_deadzone, 0.05);
        assert_eq!(cfg.stick_min_output, 0.0);
        assert_eq!(cfg.stick_curve, GyroStickCurve::Linear);

        let old = r#"{"enabled":true,"activation":"Always","dots_per_360":6545.0,"sensitivity":2.5,"output_mixer":0.0,"acceleration":"Off","speed_deadzone":0.36,"precision_speed":0.75,"smoothing":0.0,"invert_x":false,"invert_y":false,"bias_dps":[0.0,0.0,0.0]}"#;
        let parsed: GyroConfig = serde_json::from_str(old).expect("parse old config");
        assert_eq!(parsed.output, GyroOutputMode::Mouse);
        assert_eq!(parsed.stick_max_rate, 360.0);
        assert_eq!(parsed.stick_deadzone, 0.05);
        assert_eq!(parsed.stick_min_output, 0.0);
        assert_eq!(parsed.stick_curve, GyroStickCurve::Linear);
        assert_eq!(parsed.horizontal_axis, GyroHorizontalAxis::Yaw);
    }

    #[test]
    fn output_mode_and_curve_round_trip() {
        for output in [
            GyroOutputMode::Mouse,
            GyroOutputMode::RightStick,
            GyroOutputMode::LeftStick,
        ] {
            let cfg = GyroConfig {
                output,
                ..Default::default()
            };
            let json = serde_json::to_string(&cfg).expect("serialize");
            let back: GyroConfig = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back.output, output);
        }

        for curve in [
            GyroStickCurve::Linear,
            GyroStickCurve::Relaxed,
            GyroStickCurve::Aggressive,
            GyroStickCurve::Exponential,
        ] {
            let cfg = GyroConfig {
                stick_curve: curve,
                ..Default::default()
            };
            let json = serde_json::to_string(&cfg).expect("serialize");
            let back: GyroConfig = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back.stick_curve, curve);
        }

        for axis in [GyroHorizontalAxis::Yaw, GyroHorizontalAxis::YawRoll] {
            let cfg = GyroConfig {
                horizontal_axis: axis,
                ..Default::default()
            };
            let json = serde_json::to_string(&cfg).expect("serialize");
            let back: GyroConfig = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back.horizontal_axis, axis);
        }
    }

    #[test]
    fn stick_signs_match_mouse_conventions() {
        let cfg = stick_cfg();

        let out = run_output(&cfg, [0, -1440, 0], 30_000, 1);
        assert!(out.iter().all(|o| o.mouse == (0, 0)));
        let d = out[1].stick.expect("stick output");
        assert!((d[0] - 0.25).abs() < 1e-4, "yaw right -> +x, got {d:?}");
        assert!(d[1].abs() < 1e-6);

        let out = run_output(&cfg, [1440, 0, 0], 30_000, 1);
        let d = out[1].stick.expect("stick output");
        assert!((d[1] + 0.25).abs() < 1e-4, "pitch up -> -y, got {d:?}");
        assert!(d[0].abs() < 1e-6);

        // Raw +RY is yaw left.
        let out = run_output(&cfg, [0, 1440, 0], 30_000, 1);
        assert!(out[1].stick.unwrap()[0] < 0.0);

        let mut left = cfg.clone();
        left.output = GyroOutputMode::LeftStick;
        let out = run_output(&left, [0, -1440, 0], 30_000, 1);
        assert!(out[1].stick.unwrap()[0] > 0.0);
    }

    #[test]
    fn stick_invert_flips_deflection() {
        let mut cfg = stick_cfg();
        cfg.invert_x = true;
        assert!((cfg.stick_deflection(90.0, 0.0)[0] + 0.25).abs() < 1e-4);

        cfg.invert_x = false;
        cfg.invert_y = true;
        assert!((cfg.stick_deflection(0.0, -90.0)[1] - 0.25).abs() < 1e-4);
    }

    #[test]
    fn stick_saturates_at_and_beyond_max_rate() {
        let cfg = stick_cfg();
        assert_eq!(cfg.stick_deflection(360.0, 0.0), [1.0, 0.0]);
        assert_eq!(cfg.stick_deflection(4000.0, 0.0), [1.0, 0.0]);
        assert_eq!(cfg.stick_deflection(-720.0, 0.0), [-1.0, 0.0]);
        assert_eq!(cfg.stick_deflection(0.0, -360.0), [0.0, -1.0]);
    }

    #[test]
    fn stick_sensitivity_scales_before_max_rate() {
        let cfg = stick_cfg();
        assert_eq!(cfg.stick_sensitivity, 1.0);
        assert!((cfg.stick_deflection(180.0, 0.0)[0] - 0.5).abs() < 1e-6);

        let mut faster = stick_cfg();
        faster.stick_sensitivity = 2.0;
        assert_eq!(faster.stick_deflection(180.0, 0.0), [1.0, 0.0]);

        let mut slower = stick_cfg();
        slower.stick_sensitivity = 0.5;
        assert!((slower.stick_deflection(360.0, 0.0)[0] - 0.5).abs() < 1e-6);
        assert_eq!(slower.stick_deflection(720.0, 0.0), [1.0, 0.0]);

        let diagonal = faster.stick_deflection(180.0, 180.0);
        assert!((diagonal[0] - diagonal[1]).abs() < 1e-6);
        assert!(diagonal[0] > 0.0);
    }

    #[test]
    fn stick_sensitivity_sanitizes_and_clamps() {
        let cfg = stick_cfg();

        for sensitivity in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut fallback = stick_cfg();
            fallback.stick_sensitivity = sensitivity;
            assert_eq!(
                fallback.stick_deflection(90.0, 45.0),
                cfg.stick_deflection(90.0, 45.0)
            );
        }

        let mut high = stick_cfg();
        high.stick_sensitivity = 100.0;
        assert!((high.stick_deflection(18.0, 0.0)[0] - 0.5).abs() < 1e-6);
        assert_eq!(high.stick_deflection(36.0, 0.0), [1.0, 0.0]);

        let mut low = stick_cfg();
        low.stick_sensitivity = 0.0;
        assert!((low.stick_deflection(360.0, 0.0)[0] - 0.1).abs() < 1e-6);
        assert_eq!(low.stick_deflection(3600.0, 0.0), [1.0, 0.0]);
    }

    #[test]
    fn stick_deadzone_is_radial_and_reescales() {
        let mut cfg = stick_cfg();
        cfg.stick_deadzone = 0.5;
        assert_eq!(cfg.stick_deflection(180.0, 0.0), [0.0, 0.0]);

        let d = cfg.stick_deflection(270.0, 0.0);
        assert!((d[0] - 0.5).abs() < 1e-4);

        let d = cfg.stick_deflection(180.0, 180.0);
        assert!(d[0] > 0.0 && d[1] > 0.0);
        assert!((d[0] - d[1]).abs() < 1e-6);
    }

    #[test]
    fn stick_curves_match_stick_mouse() {
        assert_eq!(GyroStickCurve::Linear.apply(0.5), 0.5);
        assert_eq!(GyroStickCurve::Relaxed.apply(0.5), 0.25);
        assert_eq!(GyroStickCurve::Aggressive.apply(0.5), 0.5f32.sqrt());
        assert_eq!(GyroStickCurve::Exponential.apply(0.5), 0.125);

        let mut cfg = stick_cfg();
        for (curve, expected) in [
            (GyroStickCurve::Linear, 0.5),
            (GyroStickCurve::Relaxed, 0.25),
            (GyroStickCurve::Aggressive, 0.5f32.sqrt()),
            (GyroStickCurve::Exponential, 0.125),
        ] {
            cfg.stick_curve = curve;
            let d = cfg.stick_deflection(180.0, 0.0)[0];
            assert!((d - expected).abs() < 1e-5, "{curve:?} gave {d}");
        }
    }

    #[test]
    fn stick_min_output_floors_magnitude() {
        let mut cfg = stick_cfg();
        cfg.stick_min_output = 0.2;
        let d = cfg.stick_deflection(180.0, 0.0);
        assert!((d[0] - 0.6).abs() < 1e-6, "got {d:?}");
        assert!(d[1].abs() < 1e-6);
        assert_eq!(cfg.stick_deflection(360.0, 0.0), [1.0, 0.0]);
        assert_eq!(cfg.stick_deflection(0.0, 0.0), [0.0, 0.0]);
    }

    #[test]
    fn stick_min_output_applies_after_curve_and_deadzone() {
        let mut cfg = stick_cfg();
        cfg.stick_min_output = 0.2;
        cfg.stick_curve = GyroStickCurve::Relaxed;
        let d = cfg.stick_deflection(180.0, 0.0);
        assert!((d[0] - 0.4).abs() < 1e-6, "got {d:?}");

        let mut deadzoned = stick_cfg();
        deadzoned.stick_min_output = 0.2;
        deadzoned.stick_deadzone = 0.5;
        assert_eq!(deadzoned.stick_deflection(180.0, 0.0), [0.0, 0.0]);
        assert_eq!(deadzoned.stick_deflection(90.0, 0.0), [0.0, 0.0]);
    }

    #[test]
    fn stick_min_output_sanitizes_and_clamps() {
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut fallback = stick_cfg();
            fallback.stick_min_output = invalid;
            assert_eq!(
                fallback.stick_deflection(180.0, 0.0),
                stick_cfg().stick_deflection(180.0, 0.0)
            );
        }
        let mut negative = stick_cfg();
        negative.stick_min_output = -1.0;
        assert_eq!(
            negative.stick_deflection(180.0, 0.0),
            stick_cfg().stick_deflection(180.0, 0.0)
        );

        let mut high = stick_cfg();
        high.stick_min_output = 5.0;
        let d = high.stick_deflection(180.0, 0.0);
        assert!((d[0] - (0.95 + 0.5 * 0.05)).abs() < 1e-5, "got {d:?}");
        assert_eq!(high.stick_deflection(360.0, 0.0), [1.0, 0.0]);
    }

    #[test]
    fn stick_speed_deadzone_still_centers_with_min_output() {
        let mut cfg = stick_cfg();
        cfg.speed_deadzone = 10.0;
        cfg.stick_min_output = 0.2;
        let mut runtime = GyroRuntime::new();

        assert_eq!(
            runtime
                .process_output(&sample(0, [0, 80, 0]), &cfg, true)
                .stick,
            Some([0.0, 0.0])
        );
        assert_eq!(
            runtime
                .process_output(&sample(30_000, [0, 80, 0]), &cfg, true)
                .stick,
            Some([0.0, 0.0])
        );

        let out = runtime.process_output(&sample(60_000, [0, -1440, 0]), &cfg, true);
        let d = out.stick.expect("stick output");
        assert!((d[0] - 0.4).abs() < 1e-4, "got {d:?}");
    }

    #[test]
    fn stick_diagonal_preserves_direction_and_normalizes() {
        let cfg = stick_cfg();
        let d = cfg.stick_deflection(180.0, 180.0);
        assert!((d[0] - 0.5).abs() < 1e-4);
        assert!((d[1] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn stick_output_ignores_mouse_response_settings() {
        let mut tuned = stick_cfg();
        tuned.dots_per_360 = 1.0;
        tuned.sensitivity = 0.01;
        tuned.output_mixer = 1.0;
        tuned.acceleration = GyroAcceleration::Aggressive;
        tuned.precision_speed = 1000.0;
        assert_eq!(
            tuned.stick_deflection(90.0, 45.0),
            stick_cfg().stick_deflection(90.0, 45.0)
        );

        let out = run_output(&tuned, [1440, -1440, 0], 30_000, 1);
        let d = out[1].stick.expect("stick output");
        assert!((d[0] - 0.25).abs() < 1e-4, "got {d:?}");
        assert!((d[1] + 0.25).abs() < 1e-4, "got {d:?}");
    }

    #[test]
    fn stick_smoothing_uses_previous_sample() {
        let mut cfg = stick_cfg();
        cfg.smoothing = 0.5;
        let mut runtime = GyroRuntime::new();
        runtime.process_output(&sample(0, [0, -1440, 0]), &cfg, true);
        let out = runtime.process_output(&sample(30_000, [0, 0, 0]), &cfg, true);
        let d = out.stick.expect("stick output");
        assert!((d[0] - 0.125).abs() < 1e-4, "got {d:?}");
    }

    #[test]
    fn stick_activation_gates_and_centers() {
        let mut cfg = stick_cfg();
        cfg.activation = GyroActivation::Hold { button: Button::R3 };
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, -1440, 0]);

        let out = runtime.process_output(&s, &cfg, true);
        assert_eq!(out.stick, Some([0.0, 0.0]));

        s.buttons = BTN_R3;
        s.sensor_timestamp = 30_000;
        assert_eq!(
            runtime.process_output(&s, &cfg, true).stick,
            Some([0.0, 0.0]),
            "priming tick stays centered"
        );

        s.sensor_timestamp = 60_000;
        let out = runtime.process_output(&s, &cfg, true);
        assert!(out.stick.unwrap()[0] > 0.0);

        s.buttons = 0;
        s.sensor_timestamp = 90_000;
        let out = runtime.process_output(&s, &cfg, true);
        assert_eq!(out.stick, Some([0.0, 0.0]), "release centers output");
        assert_eq!(out.mouse, (0, 0));
    }

    #[test]
    fn stick_speed_deadzone_centers_output() {
        let mut cfg = stick_cfg();
        cfg.speed_deadzone = 10.0;
        let mut runtime = GyroRuntime::new();

        assert_eq!(
            runtime
                .process_output(&sample(0, [0, 80, 0]), &cfg, true)
                .stick,
            Some([0.0, 0.0])
        );
        assert_eq!(
            runtime
                .process_output(&sample(30_000, [0, 80, 0]), &cfg, true)
                .stick,
            Some([0.0, 0.0])
        );

        let out = runtime.process_output(&sample(60_000, [0, -1440, 0]), &cfg, true);
        assert!(out.stick.unwrap()[0] > 0.0);
    }

    #[test]
    fn stick_disabled_and_reset_center() {
        let mut cfg = stick_cfg();
        cfg.enabled = false;
        let mut runtime = GyroRuntime::new();
        let s = sample(0, [0, -1440, 0]);
        assert_eq!(
            runtime.process_output(&s, &cfg, true).stick,
            Some([0.0, 0.0])
        );

        cfg.enabled = true;
        runtime.process_output(&s, &cfg, true);
        let s2 = sample(30_000, [0, -1440, 0]);
        assert!(runtime.process_output(&s2, &cfg, true).stick.unwrap()[0] > 0.0);

        runtime.reset();
        assert_eq!(
            runtime.process_output(&s2, &cfg, true).stick,
            Some([0.0, 0.0])
        );
    }

    #[test]
    fn stick_duplicate_timestamp_holds_previous_axis() {
        let cfg = stick_cfg();
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, -1440, 0]);
        assert_eq!(
            runtime.process_output(&s, &cfg, true).stick,
            Some([0.0, 0.0])
        );

        s.sensor_timestamp = 30_000;
        assert!(runtime.process_output(&s, &cfg, true).stick.unwrap()[0] > 0.0);

        let out = runtime.process_output(&s, &cfg, true);
        assert_eq!(out.stick, None);
        assert_eq!(out.mouse, (0, 0));
    }

    #[test]
    fn mouse_mode_output_matches_process() {
        let cfg = cfg();
        let mut legacy = GyroRuntime::new();
        let mut output = GyroRuntime::new();
        let mut ts = 0u32;
        for _ in 0..12 {
            let s = sample(ts, [100, -1440, 0]);
            let out = output.process_output(&s, &cfg, true);
            assert_eq!(out.mouse, legacy.process(&s, &cfg, true));
            assert_eq!(out.stick, None);
            ts = ts.wrapping_add(30_000);
        }
    }

    #[test]
    fn triton_scale_drives_stick_deflection() {
        let cfg = stick_cfg();
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, -16384, 0]);
        s.gyro_counts_per_dps = crate::steam_controller::TRITON_GYRO_COUNTS_PER_DPS;
        s.timestamp_unit_us = 32.0;
        assert_eq!(
            runtime.process_output(&s, &cfg, true).stick,
            Some([0.0, 0.0])
        );

        s.sensor_timestamp = 32;
        let out = runtime.process_output(&s, &cfg, true);
        let d = out.stick.expect("stick output");
        assert!((d[0] - 1.0).abs() < 1e-4, "1000 °/s saturates, got {d:?}");
    }

    #[test]
    fn stick_max_rate_zero_is_safe() {
        let mut cfg = stick_cfg();
        cfg.stick_max_rate = 0.0;
        let d = cfg.stick_deflection(90.0, 0.0);
        assert!(d[0].is_finite());
        assert!((d[0] - 1.0).abs() < 1e-5);

        cfg.stick_max_rate = f32::NAN;
        let d = cfg.stick_deflection(90.0, 0.0);
        assert!(d.iter().all(|v| v.is_finite()));

        assert_eq!(cfg.stick_deflection(0.0, 0.0), [0.0, 0.0]);
        assert_eq!(cfg.stick_deflection(f32::NAN, 0.0), [0.0, 0.0]);
    }

    #[test]
    fn stick_deflection_adds_to_u8_and_clamps() {
        let mut x = 128;
        let mut y = 128;
        apply_stick_deflection(&mut x, &mut y, [1.0, 1.0]);
        assert_eq!((x, y), (255, 255));

        let mut x = 128;
        let mut y = 128;
        apply_stick_deflection(&mut x, &mut y, [-1.0, -1.0]);
        assert_eq!((x, y), (0, 0));

        let mut x = 200;
        let mut y = 50;
        apply_stick_deflection(&mut x, &mut y, [0.25, -0.25]);
        assert_eq!((x, y), (232, 18));

        let mut x = 130;
        let mut y = 120;
        apply_stick_deflection(&mut x, &mut y, [0.5, -0.5]);
        assert_eq!((x, y), (194, 56));

        let mut x = 130;
        let mut y = 120;
        apply_stick_deflection(&mut x, &mut y, [f32::NAN, f32::INFINITY]);
        assert_eq!((x, y), (130, 120));
    }

    #[test]
    fn subpixel_remainders_accumulate() {
        let mut cfg = cfg();
        cfg.dots_per_360 = 360.0;
        let out = run_ticks(&cfg, [0, 800, 0], 30_000, 10);
        assert!(
            (4..=5).contains(&out.0.abs()),
            "expected carry to emit ~5 counts, got {}",
            out.0
        );
    }

    #[test]
    fn per_tick_output_is_clamped() {
        let mut cfg = cfg();
        cfg.dots_per_360 = 20_000.0;
        cfg.sensitivity = 10.0;
        let out = run_ticks(&cfg, [0, 20_000, 0], 60_000, 1);
        assert_eq!(out.0, -4096);
    }

    #[test]
    fn hold_activation_requires_button() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::Hold { button: Button::R3 };
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, 1440, 0]);

        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.sensor_timestamp = 30_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));

        s.buttons = BTN_R3;
        s.sensor_timestamp = 60_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.sensor_timestamp = 90_000;
        assert_ne!(runtime.process(&s, &cfg, true), (0, 0));
    }

    #[test]
    fn toggle_activation_uses_rising_edge_and_resets() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::Toggle { button: Button::R3 };
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, 1440, 0]);
        s.buttons = BTN_R3;

        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.buttons = 0;
        s.sensor_timestamp = 30_000;
        assert!(runtime.process(&s, &cfg, true).0 < 0);

        s.buttons = BTN_R3;
        s.sensor_timestamp = 60_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.buttons = 0;
        s.sensor_timestamp = 90_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));

        runtime.process(&s, &cfg, true);
        s.buttons = BTN_R3;
        s.sensor_timestamp = 120_000;
        runtime.process(&s, &cfg, true);
        runtime.reset();
        s.buttons = 0;
        s.sensor_timestamp = 150_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.sensor_timestamp = 180_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
    }

    #[test]
    fn touchpad_activation_needs_ownership_and_one_finger() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::Touchpad;
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, 1440, 0]);
        s.touch_count = 1;

        assert_eq!(runtime.process(&s, &cfg, false), (0, 0));
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.sensor_timestamp = 30_000;
        assert!(runtime.process(&s, &cfg, true).0 < 0);

        s.touch_count = 2;
        s.sensor_timestamp = 60_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
    }

    #[test]
    fn trigger_activation_uses_raw_threshold() {
        for button in [Button::L2, Button::R2] {
            let mut cfg = cfg();
            cfg.activation = GyroActivation::Trigger {
                button,
                threshold: 100,
            };
            let set = |s: &mut ControllerState, value: u8| match button {
                Button::L2 => s.l2 = value,
                _ => s.r2 = value,
            };
            let mut runtime = GyroRuntime::new();
            let mut s = sample(0, [0, 1440, 0]);

            set(&mut s, 99);
            assert_eq!(runtime.process(&s, &cfg, true), (0, 0));

            set(&mut s, 100);
            s.sensor_timestamp = 30_000;
            assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
            s.sensor_timestamp = 60_000;
            assert_ne!(runtime.process(&s, &cfg, true), (0, 0));
        }
    }

    #[test]
    fn disabled_config_returns_no_output() {
        let mut cfg = cfg();
        cfg.enabled = false;
        assert_eq!(run_ticks(&cfg, [0, 1440, 0], 30_000, 5), (0, 0));
    }

    #[test]
    fn any_of_activates_when_one_source_is_active() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::AnyOf(vec![
            GyroActivation::Hold {
                button: Button::Triangle,
            },
            GyroActivation::Hold {
                button: Button::Cross,
            },
        ]);
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, 1440, 0]);

        s.buttons = BTN_TRIANGLE;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.sensor_timestamp = 30_000;
        assert!(runtime.process(&s, &cfg, true).0 < 0);

        s.buttons = BTN_CROSS;
        s.sensor_timestamp = 60_000;
        assert!(runtime.process(&s, &cfg, true).0 < 0);

        s.buttons = BTN_TRIANGLE | BTN_CROSS;
        s.sensor_timestamp = 90_000;
        assert!(runtime.process(&s, &cfg, true).0 < 0);
    }

    #[test]
    fn any_of_touchpad_and_two_holds() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::AnyOf(vec![
            GyroActivation::Touchpad,
            GyroActivation::Hold {
                button: Button::Triangle,
            },
            GyroActivation::Hold {
                button: Button::Cross,
            },
        ]);
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, 1440, 0]);
        s.touch_count = 1;

        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.sensor_timestamp = 30_000;
        assert!(runtime.process(&s, &cfg, true).0 < 0);

        s.touch_count = 0;
        s.sensor_timestamp = 60_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));

        s.buttons = BTN_TRIANGLE;
        s.sensor_timestamp = 90_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.sensor_timestamp = 120_000;
        assert_ne!(runtime.process(&s, &cfg, true).0, 0);

        s.buttons = BTN_CROSS;
        s.sensor_timestamp = 150_000;
        assert_ne!(runtime.process(&s, &cfg, true).0, 0);

        s.buttons = 0;
        s.sensor_timestamp = 180_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
    }

    #[test]
    fn any_of_with_all_sources_inactive() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::AnyOf(vec![
            GyroActivation::Hold {
                button: Button::Triangle,
            },
            GyroActivation::Toggle { button: Button::R3 },
            GyroActivation::Touchpad,
            GyroActivation::Trigger {
                button: Button::R2,
                threshold: 100,
            },
        ]);

        assert_eq!(run_ticks(&cfg, [0, 1440, 0], 30_000, 5), (0, 0));
    }

    #[test]
    fn any_of_updates_toggle_edges_while_another_source_is_active() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::AnyOf(vec![
            GyroActivation::Hold {
                button: Button::Triangle,
            },
            GyroActivation::Toggle { button: Button::R3 },
        ]);
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, 1440, 0]);

        s.buttons = BTN_TRIANGLE | BTN_R3;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));

        s.buttons = 0;
        s.sensor_timestamp = 30_000;
        assert!(runtime.process(&s, &cfg, true).0 < 0);

        s.buttons = BTN_R3;
        s.sensor_timestamp = 60_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));

        s.buttons = 0;
        s.sensor_timestamp = 90_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
        s.sensor_timestamp = 120_000;
        assert_eq!(runtime.process(&s, &cfg, true), (0, 0));
    }

    #[test]
    fn multiple_toggles_are_independent() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::AnyOf(vec![
            GyroActivation::Toggle { button: Button::R3 },
            GyroActivation::Toggle { button: Button::L3 },
        ]);
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, 1440, 0]);
        let mut tick = |s: &mut ControllerState, buttons: u32| {
            s.buttons = buttons;
            let out = runtime.process(s, &cfg, true);
            s.sensor_timestamp = s.sensor_timestamp.wrapping_add(30_000);
            out
        };

        assert_eq!(tick(&mut s, 0), (0, 0));
        assert_eq!(tick(&mut s, BTN_R3), (0, 0));
        assert_ne!(tick(&mut s, 0).0, 0);
        assert_ne!(tick(&mut s, BTN_L3).0, 0);
        assert_ne!(tick(&mut s, 0).0, 0);
        assert_ne!(tick(&mut s, BTN_R3).0, 0);
        assert_ne!(tick(&mut s, 0).0, 0);
        assert_eq!(tick(&mut s, BTN_L3), (0, 0));
        assert_eq!(tick(&mut s, 0), (0, 0));
    }

    #[test]
    fn legacy_activation_variants_parse_and_round_trip() {
        let cases = [
            ("\"Always\"", GyroActivation::Always),
            ("\"Touchpad\"", GyroActivation::Touchpad),
            ("\"LeftTrackpad\"", GyroActivation::LeftTrackpad),
            ("\"RightTrackpad\"", GyroActivation::RightTrackpad),
            (
                "{\"Hold\":{\"button\":\"R3\"}}",
                GyroActivation::Hold { button: Button::R3 },
            ),
            (
                "{\"Toggle\":{\"button\":\"L3\"}}",
                GyroActivation::Toggle { button: Button::L3 },
            ),
            (
                "{\"Trigger\":{\"button\":\"R2\",\"threshold\":42}}",
                GyroActivation::Trigger {
                    button: Button::R2,
                    threshold: 42,
                },
            ),
        ];

        for (json, expected) in cases {
            let parsed: GyroActivation = serde_json::from_str(json).expect("parse legacy variant");
            assert_eq!(parsed, expected);
            let round: GyroActivation =
                serde_json::from_str(&serde_json::to_string(&parsed).expect("serialize"))
                    .expect("round trip");
            assert_eq!(round, expected);
        }
    }

    #[test]
    fn device_scale_metadata_is_used() {
        let cfg = GyroConfig::default();
        let sony = sample(0, [1440, 0, 0]);
        assert_eq!(cfg.dps_from_state(&sony)[0], 90.0);

        let mut triton = sony;
        triton.gyro = [16384, 0, 0];
        triton.gyro_counts_per_dps = crate::steam_controller::TRITON_GYRO_COUNTS_PER_DPS;
        assert!((cfg.dps_from_state(&triton)[0] - 1000.0).abs() < 0.01);
    }

    #[test]
    fn device_timestamp_units_are_used() {
        assert!((timestamp_delta_seconds_scaled(1000, 32.0) - 0.032).abs() < 1e-6);
        assert!((timestamp_delta_seconds_scaled(30_000, 1.0 / 3.0) - 0.01).abs() < 1e-6);

        let mut cfg = cfg();
        cfg.dots_per_360 = 360.0;
        let mut runtime = GyroRuntime::new();
        let mut triton = sample(0, [0, 16384, 0]);
        triton.gyro_counts_per_dps = crate::steam_controller::TRITON_GYRO_COUNTS_PER_DPS;
        triton.timestamp_unit_us = 32.0;
        runtime.process(&triton, &cfg, true);
        triton.sensor_timestamp = 60;
        assert_ne!(runtime.process(&triton, &cfg, true).0, 0);
    }

    #[test]
    fn steam_pad_touch_activates_touchpad_mode_without_dualsense_ownership() {
        let cfg = cfg();
        for which in ["left", "right"] {
            let mut runtime = GyroRuntime::new();
            let mut s = sample(0, [0, 1440, 0]);
            if which == "left" {
                s.steam_left_pad.touch = true;
            } else {
                s.steam_right_pad.touch = true;
            }

            assert_eq!(runtime.process(&s, &cfg, false), (0, 0));
            s.sensor_timestamp = 30_000;
            assert_ne!(runtime.process(&s, &cfg, false).0, 0, "{which} pad");
        }
    }

    #[test]
    fn explicit_trackpad_activation_uses_only_that_pad() {
        for (activation, which) in [
            (GyroActivation::LeftTrackpad, "left"),
            (GyroActivation::RightTrackpad, "right"),
        ] {
            let mut cfg = cfg();
            cfg.activation = activation.clone();
            let mut runtime = GyroRuntime::new();
            let mut s = sample(0, [0, 1440, 0]);

            if which == "left" {
                s.steam_right_pad.touch = true;
            } else {
                s.steam_left_pad.touch = true;
            }
            assert_eq!(runtime.process(&s, &cfg, false), (0, 0));

            s.steam_left_pad.touch = which == "left";
            s.steam_right_pad.touch = which == "right";
            s.sensor_timestamp = 30_000;
            assert_eq!(runtime.process(&s, &cfg, false), (0, 0));
            s.sensor_timestamp = 60_000;
            assert_ne!(runtime.process(&s, &cfg, false).0, 0);
        }
    }

    #[test]
    fn left_pad_does_not_activate_right_trackpad_or_dualsense_touchpad_path() {
        let mut s = sample(0, [0, 1440, 0]);
        s.steam_left_pad.touch = true;
        s.touch_count = 0;

        let mut right_cfg = cfg();
        right_cfg.activation = GyroActivation::RightTrackpad;
        assert_eq!(GyroRuntime::new().process(&s, &right_cfg, false), (0, 0));

        let mut touchpad_cfg = cfg();
        touchpad_cfg.activation = GyroActivation::Touchpad;
        let mut runtime = GyroRuntime::new();
        assert_eq!(runtime.process(&s, &touchpad_cfg, false), (0, 0));
        s.sensor_timestamp = 30_000;
        assert_ne!(runtime.process(&s, &touchpad_cfg, false).0, 0);
    }

    #[test]
    fn hold_right_pad_touch_still_works() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::Hold {
            button: Button::RightPadTouch,
        };
        let mut runtime = GyroRuntime::new();
        let mut s = sample(0, [0, 1440, 0]);

        assert_eq!(runtime.process(&s, &cfg, false), (0, 0));
        s.extra_buttons = EXTRA_BTN_RIGHT_PAD_TOUCH;
        assert_eq!(runtime.process(&s, &cfg, false), (0, 0));
        s.sensor_timestamp = 30_000;
        assert_ne!(runtime.process(&s, &cfg, false).0, 0);
    }

    #[test]
    fn right_pad_does_not_activate_left_trackpad() {
        let mut cfg = cfg();
        cfg.activation = GyroActivation::LeftTrackpad;
        let mut s = sample(0, [0, 1440, 0]);
        s.steam_right_pad.touch = true;
        assert_eq!(GyroRuntime::new().process(&s, &cfg, false), (0, 0));
    }

    #[test]
    fn any_of_round_trips() {
        let activation = GyroActivation::AnyOf(vec![
            GyroActivation::Touchpad,
            GyroActivation::Hold {
                button: Button::Triangle,
            },
            GyroActivation::Hold {
                button: Button::Cross,
            },
        ]);
        let json = serde_json::to_string(&activation).expect("serialize");
        assert!(json.contains("AnyOf"));
        let back: GyroActivation = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, activation);
    }
}
