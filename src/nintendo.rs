//! Native Nintendo Switch Pro Controller support over evdev.
//!
//! hid-nintendo exposes the controller as a gamepad event node plus a separate
//! IMU event node. The receiver can re-enumerate while idle, so nodes are
//! resolved from the HID sysfs directory on every connect and never cached.
//! The backend owns EVIOCGRAB on the gamepad node; the IMU node stays readable
//! by other clients.

use std::{
    collections::HashSet,
    fs, io,
    mem::{MaybeUninit, size_of},
    os::unix::io::AsRawFd,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use hidapi::{BusType, HidApi};
use libc::input_event;

use crate::{
    common::BatteryInfo,
    inputs::{
        BTN_CIRCLE, BTN_CREATE, BTN_CROSS, BTN_L1, BTN_L2, BTN_L3, BTN_OPTIONS, BTN_PS, BTN_R1,
        BTN_R2, BTN_R3, BTN_SQUARE, BTN_TRIANGLE, ControllerState, DPAD_E, DPAD_N, DPAD_NE,
        DPAD_NEUTRAL, DPAD_NW, DPAD_S, DPAD_SE, DPAD_SW, DPAD_W, EXTRA_BTN_CAPTURE,
        SWITCH_PRO_ACCEL_COUNTS_PER_G, SWITCH_PRO_GYRO_COUNTS_PER_DPS,
        SWITCH_PRO_TIMESTAMP_UNIT_US,
    },
};

pub const NINTENDO_VID: u16 = 0x057e;
pub const SWITCH_PRO_PID: u16 = 0x2009;
pub const AOLION_VID: u16 = 0x1a34;
pub const AOLION_UPDATE_PID: u16 = 0xf517;

/// hid-nintendo reports gyro in hardware counts; one degree/second is about
/// 14247 counts on this receiver, and gyro4u stores 16 counts per degree/second.
pub const SWITCH_PRO_GYRO_RAW_PER_DPS: f32 = 14247.0;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_MSC: u16 = 0x04;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0x00;
const SYN_DROPPED: u16 = 0x03;
const MSC_TIMESTAMP: u16 = 0x05; // evdev code; sysfs MSC=0x20 is the capability bitmask

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_Z: u16 = 0x02;
const ABS_RX: u16 = 0x03;
const ABS_RY: u16 = 0x04;
const ABS_RZ: u16 = 0x05;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;

const BTN_SOUTH: u16 = 0x130;
const BTN_EAST: u16 = 0x131;
const BTN_NORTH: u16 = 0x133;
const BTN_WEST: u16 = 0x134;
const BTN_Z: u16 = 0x135;
const BTN_TL: u16 = 0x136;
const BTN_TR: u16 = 0x137;
const BTN_TL2: u16 = 0x138;
const BTN_TR2: u16 = 0x139;
const BTN_SELECT: u16 = 0x13a;
const BTN_START: u16 = 0x13b;
const BTN_MODE: u16 = 0x13c;
const BTN_THUMBL: u16 = 0x13d;
const BTN_THUMBR: u16 = 0x13e;

const KEY_COUNT: usize = 0x140;
const EVENT_READ_LIMIT: usize = 512;

fn eviocgrab() -> u64 {
    (1u64 << 30) | ((size_of::<i32>() as u64) << 16) | ((b'E' as u64) << 8) | 0x90
}

pub fn is_nintendo_vid(vid: u16) -> bool {
    vid == NINTENDO_VID
}

pub fn is_supported_pid(pid: u16) -> bool {
    pid == SWITCH_PRO_PID
}

pub fn is_receiver_update_mode(vid: u16, pid: u16) -> bool {
    vid == AOLION_VID && pid == AOLION_UPDATE_PID
}

pub fn skip_reason(pid: u16) -> Option<&'static str> {
    if is_supported_pid(pid) {
        None
    } else {
        Some(
            "unsupported Nintendo controller; only the Switch Pro (057e:2009) in Switch Pro mode is supported",
        )
    }
}

pub fn receiver_update_reason() -> &'static str {
    "receiver is idle/updating (1a34:f517); switch it back to Switch Pro mode to expose 057e:2009"
}

/// Map an evdev stick axis to the u8 range used by the rest of gyro4u.
/// Linux evdev Y is positive down, matching gyro4u's 0=up/255=down; the
/// Nintendo evdev axes already match, so Y is not inverted.
pub fn map_stick(value: i16, invert_y: bool) -> u8 {
    let value = if invert_y {
        -(value as i32).clamp(i16::MIN as i32, i16::MAX as i32)
    } else {
        value as i32
    };
    (((value + 32767) as f32 / 65534.0) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8
}

pub fn dpad_from_hat(x: i32, y: i32) -> u8 {
    match (x.signum(), y.signum()) {
        (0, -1) => DPAD_N,
        (1, -1) => DPAD_NE,
        (1, 0) => DPAD_E,
        (1, 1) => DPAD_SE,
        (0, 1) => DPAD_S,
        (-1, 1) => DPAD_SW,
        (-1, 0) => DPAD_W,
        (-1, -1) => DPAD_NW,
        _ => DPAD_NEUTRAL,
    }
}

/// `pressed` is indexed by evdev key code (BTN_SOUTH ..= BTN_THUMBR).
pub fn app_buttons(pressed: &[bool]) -> (u32, u32, u8, u8) {
    let on = |code: u16| pressed.get(code as usize).copied().unwrap_or(false);
    let mut buttons = 0;
    let mut extra_buttons = 0;
    let mut l2 = 0;
    let mut r2 = 0;

    for (code, mask) in [
        (BTN_SOUTH, BTN_CROSS),
        (BTN_EAST, BTN_CIRCLE),
        (BTN_NORTH, BTN_TRIANGLE),
        (BTN_WEST, BTN_SQUARE),
        (BTN_TL, BTN_L1),
        (BTN_TR, BTN_R1),
        (BTN_TL2, BTN_L2),
        (BTN_TR2, BTN_R2),
        (BTN_SELECT, BTN_CREATE),
        (BTN_START, BTN_OPTIONS),
        (BTN_MODE, BTN_PS),
        (BTN_THUMBL, BTN_L3),
        (BTN_THUMBR, BTN_R3),
    ] {
        if on(code) {
            buttons |= mask;
        }
    }
    if on(BTN_TL2) {
        l2 = 255;
    }
    if on(BTN_TR2) {
        r2 = 255;
    }
    if on(BTN_Z) {
        extra_buttons |= EXTRA_BTN_CAPTURE;
    }
    (buttons, extra_buttons, l2, r2)
}

fn scale_gyro(value: i32) -> i16 {
    let scaled = (value as f64) * (SWITCH_PRO_GYRO_COUNTS_PER_DPS as f64)
        / (SWITCH_PRO_GYRO_RAW_PER_DPS as f64);
    scaled.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16
}

fn neg_i32(value: i32) -> i32 {
    (value as i64)
        .saturating_neg()
        .clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn clamp_i16(value: i32) -> i16 {
    value.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

/// Nintendo axes are oriented differently from SDL/evdev conventions. Raw gyro
/// values are much larger than i16, so scale before clamping; accel stays at
/// the hardware 4096 counts/g.
pub fn imu_axes(gyro: [i32; 3], accel: [i32; 3]) -> ([i16; 3], [i16; 3]) {
    (
        [
            scale_gyro(neg_i32(gyro[1])),
            scale_gyro(gyro[2]),
            scale_gyro(neg_i32(gyro[0])),
        ],
        [
            clamp_i16(neg_i32(accel[1])),
            clamp_i16(accel[2]),
            clamp_i16(neg_i32(accel[0])),
        ],
    )
}

pub fn battery_from_levels(level: &str, status: &str) -> Result<BatteryInfo> {
    let capacity = match level.trim().to_ascii_lowercase().as_str() {
        "critical" => 5,
        "low" => 25,
        "normal" => 50,
        "high" => 75,
        "full" => 100,
        _ => bail!("Nintendo Switch Pro battery level is unknown"),
    };
    let status = if capacity == 100 {
        "Full"
    } else if status.trim().eq_ignore_ascii_case("charging") {
        "Charging"
    } else {
        "Discharging"
    };
    Ok(BatteryInfo {
        capacity,
        status: status.to_string(),
    })
}

fn norm_mac(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_uppercase();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() == 12 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut out = String::with_capacity(17);
        for (index, chunk) in trimmed.as_bytes().chunks(2).enumerate() {
            if index > 0 {
                out.push(':');
            }
            out.push_str(std::str::from_utf8(chunk).ok()?);
        }
        Some(out)
    } else {
        Some(trimmed)
    }
}

fn hid_dir_for(path: &str) -> Option<PathBuf> {
    if let Ok(canonical) = fs::canonicalize(path)
        && let Some(hid_dir) = hid_dir_from_canonical(&canonical)
    {
        return Some(hid_dir);
    }
    // hidapi usually returns a /dev/hidrawN device node, which canonicalize
    // does not turn into a sysfs path. Resolve it through the class symlink.
    let name = Path::new(path).file_name()?.to_str()?;
    let canonical = fs::canonicalize(Path::new("/sys/class/hidraw").join(name)).ok()?;
    hid_dir_from_canonical(&canonical)
}

fn hid_dir_from_canonical(canonical: &Path) -> Option<PathBuf> {
    let hidraw_dir = canonical.parent()?;
    if hidraw_dir.file_name()? != "hidraw" {
        return None;
    }
    hidraw_dir.parent().map(Path::to_path_buf)
}

/// Resolve the stable controller MAC from the HID sysfs tree. hidapi's serial
/// for this receiver is a placeholder (000000000001), so it must not be used.
pub fn mac_from_hid_path(path: &str) -> Option<String> {
    let hid_dir = hid_dir_for(path)?;
    mac_from_hid_dir(&hid_dir)
}

fn mac_from_hid_dir(hid_dir: &Path) -> Option<String> {
    let input_dir = hid_dir.join("input");
    for entry in fs::read_dir(input_dir).ok()?.flatten() {
        let uniq = fs::read_to_string(entry.path().join("uniq")).ok();
        if let Some(mac) = uniq.as_deref().and_then(norm_mac) {
            return Some(mac);
        }
    }
    None
}

fn event_nodes_from_hid_dir(hid_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let input_dir = hid_dir.join("input");
    let mut gamepad = None;
    let mut imu = None;
    for entry in fs::read_dir(input_dir).ok()?.flatten() {
        let name = fs::read_to_string(entry.path().join("name")).unwrap_or_default();
        let Some(event_name) = fs::read_dir(entry.path()).ok()?.flatten().find_map(|node| {
            let name = node.file_name();
            let name = name.to_str()?;
            name.starts_with("event").then(|| name.to_string())
        }) else {
            continue;
        };
        let devnode = Path::new("/dev/input").join(event_name);
        if name.contains("(IMU)") {
            imu.get_or_insert(devnode);
        } else {
            gamepad.get_or_insert(devnode);
        }
    }
    Some((gamepad?, imu?))
}

fn open_evdev(path: &Path) -> Result<fs::File> {
    let file = fs::OpenOptions::new()
        .read(true)
        .open(path)
        .with_context(|| format!("Cannot open {}", path.display()))?;
    let fd = file.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        bail!(
            "Cannot query flags for {}: {}",
            path.display(),
            io::Error::last_os_error()
        );
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        bail!(
            "Cannot make {} non-blocking: {}",
            path.display(),
            io::Error::last_os_error()
        );
    }
    Ok(file)
}

fn grab_gamepad(file: &fs::File, path: &Path) -> Result<()> {
    let fd = file.as_raw_fd();
    if unsafe { libc::ioctl(fd, eviocgrab() as _, 1i32) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::EBUSY) {
        bail!(
            "Nintendo Switch Pro gamepad {} is already grabbed by another process; close other \
             remappers or a second gyro4u instance",
            path.display()
        );
    }
    bail!(
        "Cannot grab Nintendo Switch Pro gamepad {}: {}",
        path.display(),
        error
    );
}

fn read_error(context: &str, error: io::Error) -> anyhow::Error {
    anyhow::Error::new(error).context(context.to_string())
}

pub struct NintendoSwitchPro {
    gamepad: fs::File,
    imu: fs::File,
    gamepad_path: PathBuf,
    imu_path: PathBuf,
    mac: String,
    is_bluetooth: bool,
    state: ControllerState,
    keys: [bool; KEY_COUNT],
    gyro: [i32; 3],
    accel: [i32; 3],
    imu_timestamp: u32,
    hat_x: i32,
    hat_y: i32,
    dirty: bool,
    last_poll: Instant,
    latest_poll_at: Option<Instant>,
}

impl NintendoSwitchPro {
    pub fn new(api: &HidApi, selector: Option<&str>) -> Result<Self> {
        let mut seen = HashSet::new();
        let candidates: Vec<(String, bool)> = api
            .device_list()
            .filter(|info| is_nintendo_vid(info.vendor_id()) && is_supported_pid(info.product_id()))
            .filter_map(|info| {
                let path = info.path().to_string_lossy().to_string();
                seen.insert(path.clone())
                    .then(|| (path, matches!(info.bus_type(), BusType::Bluetooth)))
            })
            .collect();

        if candidates.is_empty() {
            bail!(
                "No Nintendo Switch Pro Controller (057e:2009) found. Set the receiver to \
                 Switch Pro mode and reconnect it."
            );
        }

        let selected: Vec<&(String, bool)> = match selector {
            Some(selector) => candidates
                .iter()
                .filter(|(path, _)| {
                    path == selector || mac_from_hid_path(path).as_deref() == Some(selector)
                })
                .collect(),
            None => candidates.iter().collect(),
        };
        if selected.is_empty() {
            bail!(
                "Nintendo Switch Pro Controller '{}' not found. The receiver may have \
                 re-enumerated; select it again after it returns to Switch Pro mode.",
                selector.unwrap_or_default()
            );
        }

        let mut last_error = None;
        for attempt in 0..5 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(100));
            }
            for (path, is_bluetooth) in selected.iter().copied() {
                let Some(hid_dir) = hid_dir_for(path) else {
                    last_error = Some(anyhow::anyhow!(
                        "Cannot resolve HID sysfs directory for Nintendo receiver {}",
                        path
                    ));
                    continue;
                };
                let Some((gamepad_path, imu_path)) = event_nodes_from_hid_dir(&hid_dir) else {
                    last_error = Some(anyhow::anyhow!(
                        "Nintendo event nodes are not available yet for {}",
                        path
                    ));
                    continue;
                };
                let Some(mac) = mac_from_hid_dir(&hid_dir) else {
                    last_error = Some(anyhow::anyhow!(
                        "Cannot resolve the Nintendo controller MAC from {}",
                        hid_dir.display()
                    ));
                    continue;
                };

                let gamepad = match open_evdev(&gamepad_path) {
                    Ok(file) => file,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                let imu = match open_evdev(&imu_path) {
                    Ok(file) => file,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                if let Err(error) = grab_gamepad(&gamepad, &gamepad_path) {
                    return Err(error);
                }

                let mut state = ControllerState::default();
                state.gyro_counts_per_dps = SWITCH_PRO_GYRO_COUNTS_PER_DPS;
                state.accel_counts_per_g = SWITCH_PRO_ACCEL_COUNTS_PER_G;
                state.timestamp_unit_us = SWITCH_PRO_TIMESTAMP_UNIT_US;
                return Ok(Self {
                    gamepad,
                    imu,
                    gamepad_path,
                    imu_path,
                    mac,
                    is_bluetooth: *is_bluetooth,
                    state,
                    keys: [false; KEY_COUNT],
                    gyro: [0; 3],
                    accel: [0; 3],
                    imu_timestamp: 0,
                    hat_x: 0,
                    hat_y: 0,
                    dirty: false,
                    last_poll: Instant::now(),
                    latest_poll_at: None,
                });
            }
        }

        Err(last_error.unwrap_or_else(|| {
            anyhow::anyhow!("No usable Nintendo Switch Pro Controller event nodes found")
        }))
    }

    pub fn vendor_id(&self) -> u16 {
        NINTENDO_VID
    }

    pub fn product_id(&self) -> u16 {
        SWITCH_PRO_PID
    }

    pub fn serial(&self) -> &str {
        &self.mac
    }

    pub fn identity(&self) -> &str {
        &self.mac
    }

    pub fn is_bluetooth(&self) -> bool {
        self.is_bluetooth
    }

    fn read_one(fd: i32, path: &Path) -> Result<Option<input_event>> {
        loop {
            let mut event = MaybeUninit::<input_event>::uninit();
            let size = size_of::<input_event>();
            let read = unsafe {
                libc::read(
                    fd,
                    event.as_mut_ptr().cast::<libc::c_void>(),
                    size as libc::size_t,
                )
            };
            if read < 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return match error.raw_os_error() {
                    Some(libc::EAGAIN) => Ok(None),
                    _ => Err(read_error(
                        &format!("Nintendo input read failed for {}", path.display()),
                        error,
                    )),
                };
            }
            if read == 0 {
                return Ok(None);
            }
            if read as usize != size {
                bail!(
                    "Short Nintendo input event read from {} ({} bytes)",
                    path.display(),
                    read
                );
            }
            return Ok(Some(unsafe { event.assume_init() }));
        }
    }

    fn handle_gamepad_event(&mut self, event: &input_event) -> Result<()> {
        match event.type_ {
            EV_KEY => {
                if let Some(key) = self.keys.get_mut(event.code as usize) {
                    *key = event.value != 0;
                }
            }
            EV_ABS => match event.code {
                ABS_X => {
                    self.state.left_x = map_stick(event.value.clamp(-32767, 32767) as i16, false)
                }
                ABS_Y => {
                    self.state.left_y = map_stick(event.value.clamp(-32767, 32767) as i16, false)
                }
                ABS_RX => {
                    self.state.right_x = map_stick(event.value.clamp(-32767, 32767) as i16, false)
                }
                ABS_RY => {
                    self.state.right_y = map_stick(event.value.clamp(-32767, 32767) as i16, false)
                }
                ABS_HAT0X => {
                    self.hat_x = event.value;
                    self.state.dpad = dpad_from_hat(self.hat_x, self.hat_y);
                }
                ABS_HAT0Y => {
                    self.hat_y = event.value;
                    self.state.dpad = dpad_from_hat(self.hat_x, self.hat_y);
                }
                _ => {}
            },
            EV_SYN if event.code == SYN_REPORT => {
                let (buttons, extra_buttons, l2, r2) = app_buttons(&self.keys);
                self.state.buttons = buttons;
                self.state.extra_buttons = extra_buttons;
                self.state.l2 = l2;
                self.state.r2 = r2;
                self.dirty = true;
            }
            EV_SYN if event.code == SYN_DROPPED => {
                // The next full report carries absolute state for every control.
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_imu_event(&mut self, event: &input_event) {
        match event.type_ {
            EV_ABS => match event.code {
                ABS_X => self.accel[0] = event.value,
                ABS_Y => self.accel[1] = event.value,
                ABS_Z => self.accel[2] = event.value,
                ABS_RX => self.gyro[0] = event.value,
                ABS_RY => self.gyro[1] = event.value,
                ABS_RZ => self.gyro[2] = event.value,
                _ => {}
            },
            EV_MSC if event.code == MSC_TIMESTAMP => {
                self.imu_timestamp = (event.value as i64 & 0xffff_ffff) as u32;
            }
            EV_SYN if event.code == SYN_REPORT => {
                let (gyro, accel) = imu_axes(self.gyro, self.accel);
                self.state.gyro = gyro;
                self.state.accel = accel;
                self.state.sensor_timestamp = self.imu_timestamp;
                self.dirty = true;
            }
            _ => {}
        }
    }

    fn drain(&mut self) -> Result<()> {
        self.last_poll = Instant::now();
        for _ in 0..EVENT_READ_LIMIT {
            let Some(event) = Self::read_one(self.gamepad.as_raw_fd(), &self.gamepad_path)? else {
                break;
            };
            self.handle_gamepad_event(&event)?;
        }
        for _ in 0..EVENT_READ_LIMIT {
            let Some(event) = Self::read_one(self.imu.as_raw_fd(), &self.imu_path)? else {
                break;
            };
            self.handle_imu_event(&event);
        }
        Ok(())
    }

    pub fn poll_latest_input(&mut self) -> Result<Option<ControllerState>> {
        self.drain()?;
        self.latest_poll_at = Some(Instant::now());
        if !self.dirty {
            return Ok(None);
        }
        self.dirty = false;
        Ok(Some(self.state.clone()))
    }

    pub fn get_input_state(&mut self) -> Result<ControllerState> {
        // While the daemon's poll loop is draining both fds, return its cached
        // state so that the IPC reader does not consume evdev events first. In
        // direct mode nothing else drains the fds, so read on every call.
        let daemon_polling = self
            .latest_poll_at
            .is_some_and(|at| at.elapsed() < Duration::from_millis(50));
        if daemon_polling && self.last_poll.elapsed() < Duration::from_millis(50) {
            return Ok(self.state.clone());
        }
        self.drain()?;
        Ok(self.state.clone())
    }

    pub fn get_battery(&mut self) -> Result<BatteryInfo> {
        let entries: Vec<PathBuf> = fs::read_dir("/sys/class/power_supply")
            .context("Cannot scan power supplies for the Nintendo controller")?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with("nintendo_switch_controller_battery_")
                            && name.to_ascii_uppercase().contains("057E:2009")
                    })
            })
            .collect();
        let Some(dir) = entries.first() else {
            bail!("No Nintendo Switch Pro battery found; reconnect the controller");
        };
        let present = fs::read_to_string(dir.join("present"))
            .ok()
            .map(|value| value.trim() == "1")
            .unwrap_or(true);
        if !present {
            bail!("Nintendo Switch Pro battery is not present");
        }
        let level = fs::read_to_string(dir.join("capacity_level")).unwrap_or_default();
        let status = fs::read_to_string(dir.join("status")).unwrap_or_default();
        battery_from_levels(&level, &status)
    }

    pub fn get_firmware_info(&self) -> Result<(u16, String, String)> {
        bail!("Firmware information is not supported for the Nintendo Switch Pro Controller")
    }

    pub fn set_motion(&mut self, _enabled: bool) -> Result<()> {
        Ok(())
    }

    pub fn force_motion(&mut self, _enabled: bool) -> Result<()> {
        Ok(())
    }

    pub fn set_update_mode(&self, _active: bool) {}

    pub fn set_lightbar(&mut self, _r: u8, _g: u8, _b: u8, _brightness: u8) -> Result<()> {
        Ok(())
    }

    pub fn set_lightbar_enabled(&mut self, _enabled: bool) -> Result<()> {
        Ok(())
    }

    pub fn set_player_leds(&mut self, _leds: u8) -> Result<()> {
        Ok(())
    }

    pub fn set_mic(&mut self, _enabled: bool) -> Result<()> {
        Ok(())
    }

    pub fn set_mic_led(&mut self, _state: crate::common::MicLedState) -> Result<()> {
        Ok(())
    }

    pub fn set_trigger_effects(
        &mut self,
        _left: Option<(u8, [u8; 10])>,
        _right: Option<(u8, [u8; 10])>,
    ) -> Result<()> {
        Ok(())
    }

    pub fn set_trigger_effect(
        &mut self,
        _left: bool,
        _right: bool,
        _mode: u8,
        _params: &[u8],
    ) -> Result<()> {
        Ok(())
    }

    pub fn set_trigger_off(&mut self) -> Result<()> {
        Ok(())
    }

    pub fn set_vibration(&mut self, _rumble: u8, _trigger: u8) -> Result<()> {
        Ok(())
    }

    pub fn set_rumble(&mut self, _left: u8, _right: u8) -> Result<()> {
        Ok(())
    }

    pub fn set_haptics(&mut self, _samples: &[i8]) -> Result<()> {
        Ok(())
    }

    pub fn set_speaker(&mut self, _mode: &str) -> Result<()> {
        Ok(())
    }

    pub fn set_volume(&mut self, _volume: u8) -> Result<()> {
        Ok(())
    }
}

impl Drop for NintendoSwitchPro {
    fn drop(&mut self) {
        unsafe {
            libc::ioctl(self.gamepad.as_raw_fd(), eviocgrab() as _, 0i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(codes: &[u16]) -> Vec<bool> {
        let mut keys = vec![false; KEY_COUNT];
        for code in codes {
            keys[*code as usize] = true;
        }
        keys
    }

    fn test_device() -> NintendoSwitchPro {
        NintendoSwitchPro {
            gamepad: fs::File::open("/dev/null").expect("open /dev/null"),
            imu: fs::File::open("/dev/null").expect("open /dev/null"),
            gamepad_path: PathBuf::from("/dev/null"),
            imu_path: PathBuf::from("/dev/null"),
            mac: "00:00:00:00:00:00".to_string(),
            is_bluetooth: false,
            state: ControllerState::default(),
            keys: [false; KEY_COUNT],
            gyro: [0; 3],
            accel: [0; 3],
            imu_timestamp: 0,
            hat_x: 0,
            hat_y: 0,
            dirty: false,
            last_poll: Instant::now(),
            latest_poll_at: None,
        }
    }

    #[test]
    fn imu_timestamp_event_updates_sensor_timestamp() {
        let mut device = test_device();
        let mut timestamp: libc::input_event = unsafe { std::mem::zeroed() };
        timestamp.type_ = EV_MSC;
        timestamp.code = 5; // MSC_TIMESTAMP
        timestamp.value = 42_000;
        device.handle_imu_event(&timestamp);

        let mut sync: libc::input_event = unsafe { std::mem::zeroed() };
        sync.type_ = EV_SYN;
        sync.code = SYN_REPORT;
        device.handle_imu_event(&sync);

        assert_eq!(device.state.sensor_timestamp, 42_000);
        assert!(device.dirty);
    }

    #[test]
    fn stick_mapping_centers_and_hits_endpoints() {
        assert_eq!(map_stick(0, false), 128);
        assert_eq!(map_stick(0, true), 128);
        assert_eq!(map_stick(-32767, false), 0);
        assert_eq!(map_stick(32767, false), 255);
        assert_eq!(map_stick(-32767, true), 255);
        assert_eq!(map_stick(32767, true), 0);
        assert_eq!(map_stick(-32768, false), 0);
    }

    #[test]
    fn gamepad_sticks_match_screen_orientation() {
        let mut device = test_device();
        let mut event: libc::input_event = unsafe { std::mem::zeroed() };
        event.type_ = EV_ABS;

        event.code = ABS_X;
        event.value = -32767;
        device.handle_gamepad_event(&event).expect("left x");
        assert_eq!(device.state.left_x, 0);
        event.value = 32767;
        device.handle_gamepad_event(&event).expect("left x");
        assert_eq!(device.state.left_x, 255);

        event.code = ABS_Y;
        event.value = -32767;
        device.handle_gamepad_event(&event).expect("left y");
        assert_eq!(device.state.left_y, 0);
        event.value = 32767;
        device.handle_gamepad_event(&event).expect("left y");
        assert_eq!(device.state.left_y, 255);

        event.code = ABS_RY;
        event.value = -32767;
        device.handle_gamepad_event(&event).expect("right y");
        assert_eq!(device.state.right_y, 0);
        event.value = 32767;
        device.handle_gamepad_event(&event).expect("right y");
        assert_eq!(device.state.right_y, 255);
    }

    #[test]
    fn dpad_hat_covers_eight_directions_and_neutral() {
        for (x, y, expected) in [
            (0, -1, DPAD_N),
            (1, -1, DPAD_NE),
            (1, 0, DPAD_E),
            (1, 1, DPAD_SE),
            (0, 1, DPAD_S),
            (-1, 1, DPAD_SW),
            (-1, 0, DPAD_W),
            (-1, -1, DPAD_NW),
            (0, 0, DPAD_NEUTRAL),
        ] {
            assert_eq!(dpad_from_hat(x, y), expected, "{x},{y}");
        }
        assert_eq!(dpad_from_hat(5, 0), DPAD_E);
    }

    #[test]
    fn app_buttons_map_every_switch_pro_control() {
        for (code, mask) in [
            (BTN_SOUTH, BTN_CROSS),
            (BTN_EAST, BTN_CIRCLE),
            (BTN_NORTH, BTN_TRIANGLE),
            (BTN_WEST, BTN_SQUARE),
            (BTN_TL, BTN_L1),
            (BTN_TR, BTN_R1),
            (BTN_TL2, BTN_L2),
            (BTN_TR2, BTN_R2),
            (BTN_SELECT, BTN_CREATE),
            (BTN_START, BTN_OPTIONS),
            (BTN_MODE, BTN_PS),
            (BTN_THUMBL, BTN_L3),
            (BTN_THUMBR, BTN_R3),
        ] {
            let (buttons, extra, l2, r2) = app_buttons(&keys(&[code]));
            assert_eq!(buttons, mask, "code {code:#x}");
            assert_eq!(extra, 0);
            assert_eq!(l2 != 0, code == BTN_TL2);
            assert_eq!(r2 != 0, code == BTN_TR2);
            assert_eq!(l2, if code == BTN_TL2 { 255 } else { 0 });
            assert_eq!(r2, if code == BTN_TR2 { 255 } else { 0 });
        }
        let (buttons, extra, _, _) = app_buttons(&keys(&[BTN_Z]));
        assert_eq!(buttons, 0);
        assert_eq!(extra, EXTRA_BTN_CAPTURE);
    }

    #[test]
    fn imu_axes_reorder_signs_scale_and_clamp() {
        let (gyro, accel) = imu_axes([14247, -14247, 14247], [100, -200, 300]);
        assert_eq!(gyro, [16, 16, -16]);
        assert_eq!(accel, [200, 300, -100]);

        let (gyro, accel) = imu_axes([i32::MIN, i32::MAX, i32::MIN], [i32::MIN, i32::MIN, 0]);
        assert_eq!(gyro, [i16::MIN, i16::MIN, i16::MAX]);
        assert_eq!(accel, [i16::MAX, 0, i16::MAX]);
    }

    #[test]
    fn gyro_scale_rounds_to_sixteen_counts_per_dps() {
        assert_eq!(scale_gyro(14247), 16);
        assert_eq!(scale_gyro(-7123), -8);
        assert_eq!(scale_gyro(0), 0);
        assert_eq!(scale_gyro(i16::MAX as i32), 37);
        assert_eq!(scale_gyro(-255_000), -286);
        assert_eq!(scale_gyro(i32::MAX), i16::MAX);
        assert_eq!(scale_gyro(i32::MIN), i16::MIN);
    }

    #[test]
    fn battery_levels_map_to_coarse_percentages() {
        for (level, capacity) in [
            ("Critical", 5),
            ("Low", 25),
            ("Normal", 50),
            ("High", 75),
            ("Full", 100),
            ("low", 25),
        ] {
            let info = battery_from_levels(level, "Discharging").expect("known level");
            assert_eq!(info.capacity, capacity, "{level}");
        }
        assert_eq!(
            battery_from_levels("Low", "Charging").expect("charging"),
            BatteryInfo {
                capacity: 25,
                status: "Charging".to_string(),
            }
        );
        assert_eq!(
            battery_from_levels("Full", "Discharging").expect("full"),
            BatteryInfo {
                capacity: 100,
                status: "Full".to_string(),
            }
        );
        assert_eq!(
            battery_from_levels("High", "Unknown").expect("unknown status"),
            BatteryInfo {
                capacity: 75,
                status: "Discharging".to_string(),
            }
        );
        assert!(battery_from_levels("Unknown", "Discharging").is_err());
    }

    #[test]
    fn mac_normalization_accepts_colons_and_plain_hex() {
        assert_eq!(
            norm_mac(" 98:b6:e9:08:67:78 ").as_deref(),
            Some("98:B6:E9:08:67:78")
        );
        assert_eq!(
            norm_mac("98B6E9086778").as_deref(),
            Some("98:B6:E9:08:67:78")
        );
        assert_eq!(norm_mac("  "), None);
    }

    #[test]
    fn sysfs_layout_resolves_mac_and_both_event_nodes() {
        let base = std::env::temp_dir().join(format!(
            "gyro4u-nintendo-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let hid = base.join("0003:057E:2009.0001");
        let input = hid.join("input");
        for (input_name, event_name, name, uniq) in [
            (
                "input20",
                "event31",
                "Nintendo Co., Ltd. Pro Controller\n",
                "98:B6:E9:08:67:78\n",
            ),
            (
                "input21",
                "event30",
                "Nintendo Co., Ltd. Pro Controller (IMU)\n",
                "",
            ),
        ] {
            let dir = input.join(input_name);
            fs::create_dir_all(dir.join(event_name)).expect("create input tree");
            fs::write(dir.join("name"), name).expect("write name");
            fs::write(dir.join("uniq"), uniq).expect("write uniq");
        }

        assert_eq!(mac_from_hid_dir(&hid).as_deref(), Some("98:B6:E9:08:67:78"));
        assert_eq!(
            event_nodes_from_hid_dir(&hid),
            Some((
                PathBuf::from("/dev/input/event31"),
                PathBuf::from("/dev/input/event30"),
            ))
        );
        assert_eq!(
            hid_dir_from_canonical(&hid.join("hidraw/hidraw21")).as_deref(),
            Some(hid.as_path())
        );
        assert_eq!(hid_dir_from_canonical(Path::new("/dev/hidraw21")), None);

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn video_gamepad_controls_do_not_leak_into_extra_buttons() {
        let mut pressed = vec![false; KEY_COUNT];
        pressed[BTN_SOUTH as usize] = true;
        pressed[BTN_EAST as usize] = true;
        let (buttons, extra, _, _) = app_buttons(&pressed);
        assert_eq!(buttons, BTN_CROSS | BTN_CIRCLE);
        assert_eq!(extra, 0);
    }
}
