use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
};

use anyhow::{Context, Result, bail};

use crate::{
    common::{DS_PID, DS_VID, DSE_PID},
    inputs::{
        BTN_CIRCLE, BTN_CREATE, BTN_CROSS, BTN_EDGE_FN_LEFT, BTN_EDGE_FN_RIGHT,
        BTN_EDGE_PADDLE_LEFT, BTN_EDGE_PADDLE_RIGHT, BTN_L1, BTN_L2, BTN_L3, BTN_MUTE, BTN_OPTIONS,
        BTN_PS, BTN_R1, BTN_R2, BTN_R3, BTN_SQUARE, BTN_TOUCHPAD, BTN_TRIANGLE, ControllerKind,
        ControllerState, TOUCHPAD_MAX_X, TOUCHPAD_MAX_Y,
    },
};

// sizeof(struct uhid_event); the kernel accepts short, zero-padded writes.
const UHID_EVENT_SIZE: usize = 4384;
const UHID_DESTROY: u32 = 1;
const UHID_GET_REPORT: u32 = 9;
const UHID_GET_REPORT_REPLY: u32 = 10;
const UHID_CREATE2: u32 = 11;
const UHID_INPUT2: u32 = 12;
const UHID_SET_REPORT: u32 = 13;
const UHID_SET_REPORT_REPLY: u32 = 14;

pub const UHID_FEATURE_REPORT: u8 = 0;
pub const UHID_OUTPUT_REPORT: u8 = 1;

const UHID_BUS_USB: u16 = 0x03;
const UHID_VERSION: u32 = 0x8111;
const UHID_DATA_MAX: usize = 4096;
const FEATURE_REPORT_SIZE: usize = 64;

const DS_INPUT_REPORT_USB: u8 = 0x01;
const DS_INPUT_REPORT_USB_SIZE: usize = 64;
const DS_FEATURE_REPORT_PAIRING_INFO: u8 = 0x09;
const PAIRING_INFO_MAC_OFFSET: usize = 1;
const PAIRING_INFO_MAC_LEN: usize = 6;

const FALLBACK_MAC: &str = "02:00:00:00:00:01";

const STANDARD_NAME: &str = "Sony Interactive Entertainment DualSense Wireless Controller";
const EDGE_NAME: &str = "Sony Interactive Entertainment DualSense Edge Wireless Controller";

const REPORT_DESCRIPTOR: &[u8; 405] = include_bytes!("../assets/dualsense_report_descriptor.bin");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualIdentity {
    pub vendor_id: u16,
    pub product_id: u16,
    pub name: &'static str,
}

impl VirtualIdentity {
    /// The virtual pad uses the opposite PID so `PROTON_DISABLE_HIDRAW` can
    /// hide only the physical controller.
    pub fn for_kind(kind: ControllerKind) -> Result<Self> {
        match kind {
            ControllerKind::DualSenseEdge => Ok(Self {
                vendor_id: DS_VID,
                product_id: DS_PID,
                name: STANDARD_NAME,
            }),
            ControllerKind::DualSense => Ok(Self {
                vendor_id: DS_VID,
                product_id: DSE_PID,
                name: EDGE_NAME,
            }),
            other => bail!("virtual DualSense is not available for {}", other.label()),
        }
    }

    pub fn label(self) -> &'static str {
        if self.product_id == DS_PID {
            "DualSense"
        } else {
            "DualSense Edge"
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum UhidRequest {
    GetReport {
        id: u32,
        report_number: u8,
        report_type: u8,
    },
    SetReport {
        id: u32,
        report_number: u8,
        report_type: u8,
        data: Vec<u8>,
    },
}

pub struct VirtualDualSense {
    file: File,
    identity: VirtualIdentity,
    serial: String,
    sequence: u8,
    read_buf: Vec<u8>,
}

impl VirtualDualSense {
    pub fn new(kind: ControllerKind, physical_serial: Option<&str>) -> Result<Self> {
        let identity = VirtualIdentity::for_kind(kind)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open("/dev/uhid")
            .context("opening /dev/uhid (load the uhid module and install the gyro4u udev rule)")?;
        let serial = virtual_serial(physical_serial);
        let create = create2_event(identity, &serial, REPORT_DESCRIPTOR);
        let mut device = Self {
            file,
            identity,
            serial,
            sequence: 0,
            read_buf: vec![0u8; UHID_EVENT_SIZE],
        };
        device.write_event(&create)?;
        Ok(device)
    }

    pub fn identity(&self) -> VirtualIdentity {
        self.identity
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    pub fn update(&mut self, state: &ControllerState) -> Result<()> {
        let report = encode_report(state, self.sequence);
        self.sequence = next_sequence(self.sequence);
        self.write_event(&input2_event(&report))
    }

    /// Read every queued uhid request without blocking. Replies are sent by
    /// the caller after any physical-controller lookup has finished.
    pub fn drain_requests(&mut self) -> Result<Vec<UhidRequest>> {
        let mut requests = Vec::new();
        loop {
            match self.file.read(&mut self.read_buf) {
                Ok(0) => break,
                Ok(size) => {
                    if let Some(request) = parse_request(&self.read_buf[..size]) {
                        requests.push(request);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error).context("reading /dev/uhid"),
            }
        }
        Ok(requests)
    }

    /// Answer every queued request. Callbacks fetch/forward through the
    /// physical controller; this method never calls them while holding a lock.
    pub fn poll(
        &mut self,
        mut feature_report: impl FnMut(u8) -> Option<Vec<u8>>,
        mut output_report: impl FnMut(&[u8]),
    ) -> Result<()> {
        for request in self.drain_requests()? {
            match request {
                UhidRequest::GetReport {
                    id,
                    report_number,
                    report_type,
                } => {
                    let report = if report_type == UHID_FEATURE_REPORT {
                        feature_report(report_number)
                    } else {
                        None
                    };
                    let mut data = feature_report_or_zero(report_number, report);
                    if report_type == UHID_FEATURE_REPORT {
                        patch_pairing_info(report_number, &mut data, &self.serial);
                    }
                    self.send_get_report_reply(id, &data)?;
                }
                UhidRequest::SetReport {
                    id,
                    report_type,
                    data,
                    ..
                } => {
                    if report_type == UHID_OUTPUT_REPORT && !data.is_empty() {
                        output_report(&data);
                    }
                    self.send_set_report_reply(id, 0)?;
                }
            }
        }
        Ok(())
    }

    pub fn send_get_report_reply(&mut self, id: u32, data: &[u8]) -> Result<()> {
        self.write_event(&get_report_reply_event(id, data))
    }

    pub fn send_set_report_reply(&mut self, id: u32, err: u16) -> Result<()> {
        self.write_event(&set_report_reply_event(id, err))
    }

    fn write_event(&mut self, event: &[u8]) -> Result<()> {
        self.file.write_all(event).context("writing /dev/uhid")
    }
}

impl Drop for VirtualDualSense {
    fn drop(&mut self) {
        let _ = self.write_event(&event(UHID_DESTROY));
    }
}

pub fn virtual_serial(physical: Option<&str>) -> String {
    let Some(mut mac) = physical.and_then(parse_mac) else {
        return FALLBACK_MAC.to_string();
    };
    mac[5] = mac[5].wrapping_add(1);
    format_mac(&mac)
}

pub fn patch_pairing_info(report_number: u8, report: &mut [u8], serial: &str) {
    if report_number != DS_FEATURE_REPORT_PAIRING_INFO
        || report.len() < PAIRING_INFO_MAC_OFFSET + PAIRING_INFO_MAC_LEN
    {
        return;
    }
    let Some(mac) = parse_mac(serial) else {
        return;
    };
    for (index, octet) in mac.iter().rev().enumerate() {
        report[PAIRING_INFO_MAC_OFFSET + index] = *octet;
    }
}

fn parse_mac(value: &str) -> Option<[u8; 6]> {
    let mut mac = [0u8; 6];
    let mut parts = value.trim().split(':');
    for octet in &mut mac {
        let part = parts.next()?;
        if part.len() != 2 {
            return None;
        }
        *octet = u8::from_str_radix(part, 16).ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(mac)
}

fn format_mac(mac: &[u8; 6]) -> String {
    format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

pub fn feature_report_or_zero(report_number: u8, report: Option<Vec<u8>>) -> Vec<u8> {
    report.filter(|data| !data.is_empty()).unwrap_or_else(|| {
        let mut data = vec![0u8; FEATURE_REPORT_SIZE];
        data[0] = report_number;
        data
    })
}

pub fn create2_event(identity: VirtualIdentity, serial: &str, descriptor: &[u8]) -> Vec<u8> {
    let mut event = event(UHID_CREATE2);
    let mut offset = 4;
    put_string(&mut event[offset..offset + 128], identity.name);
    offset += 128;
    put_string(&mut event[offset..offset + 64], "uhid/gyro4u");
    offset += 64;
    put_string(&mut event[offset..offset + 64], serial);
    offset += 64;
    event[offset..offset + 2].copy_from_slice(&(descriptor.len() as u16).to_le_bytes());
    offset += 2;
    event[offset..offset + 2].copy_from_slice(&UHID_BUS_USB.to_le_bytes());
    offset += 2;
    event[offset..offset + 4].copy_from_slice(&(identity.vendor_id as u32).to_le_bytes());
    offset += 4;
    event[offset..offset + 4].copy_from_slice(&(identity.product_id as u32).to_le_bytes());
    offset += 4;
    event[offset..offset + 4].copy_from_slice(&UHID_VERSION.to_le_bytes());
    offset += 4;
    event[offset..offset + 4].copy_from_slice(&0u32.to_le_bytes());
    offset += 4;
    event[offset..offset + descriptor.len()].copy_from_slice(descriptor);
    event
}

pub fn input2_event(report: &[u8]) -> Vec<u8> {
    let mut event = event(UHID_INPUT2);
    let size = report.len().min(UHID_DATA_MAX);
    event[4..6].copy_from_slice(&(size as u16).to_le_bytes());
    event[6..6 + size].copy_from_slice(&report[..size]);
    event
}

pub fn get_report_reply_event(id: u32, data: &[u8]) -> Vec<u8> {
    let mut event = event(UHID_GET_REPORT_REPLY);
    let size = data.len().min(UHID_DATA_MAX);
    event[4..8].copy_from_slice(&id.to_le_bytes());
    event[8..10].copy_from_slice(&0u16.to_le_bytes());
    event[10..12].copy_from_slice(&(size as u16).to_le_bytes());
    event[12..12 + size].copy_from_slice(&data[..size]);
    event
}

pub fn set_report_reply_event(id: u32, err: u16) -> Vec<u8> {
    let mut event = event(UHID_SET_REPORT_REPLY);
    event[4..8].copy_from_slice(&id.to_le_bytes());
    event[8..10].copy_from_slice(&err.to_le_bytes());
    event
}

pub fn parse_request(event: &[u8]) -> Option<UhidRequest> {
    let event_type = u32::from_le_bytes(event.get(0..4)?.try_into().ok()?);
    match event_type {
        UHID_GET_REPORT => {
            if event.len() < 10 {
                return None;
            }
            Some(UhidRequest::GetReport {
                id: u32::from_le_bytes(event[4..8].try_into().ok()?),
                report_number: event[8],
                report_type: event[9],
            })
        }
        UHID_SET_REPORT => {
            if event.len() < 12 {
                return None;
            }
            let size = u16::from_le_bytes([event[10], event[11]]) as usize;
            let end = 12usize.checked_add(size)?;
            if event.len() < end {
                return None;
            }
            Some(UhidRequest::SetReport {
                id: u32::from_le_bytes(event[4..8].try_into().ok()?),
                report_number: event[8],
                report_type: event[9],
                data: event[12..end].to_vec(),
            })
        }
        _ => None,
    }
}

fn event(event_type: u32) -> Vec<u8> {
    let mut event = vec![0u8; UHID_EVENT_SIZE];
    event[0..4].copy_from_slice(&event_type.to_le_bytes());
    event
}

fn put_string(destination: &mut [u8], value: &str) {
    let bytes = value.as_bytes();
    let size = bytes.len().min(destination.len().saturating_sub(1));
    destination[..size].copy_from_slice(&bytes[..size]);
}

fn next_sequence(sequence: u8) -> u8 {
    sequence.wrapping_add(1)
}

fn button_bit(buttons: u32, mask: u32) -> u8 {
    u8::from(buttons & mask != 0)
}

fn encode_report(state: &ControllerState, sequence: u8) -> [u8; DS_INPUT_REPORT_USB_SIZE] {
    let mut report = [0u8; DS_INPUT_REPORT_USB_SIZE];
    report[0] = DS_INPUT_REPORT_USB;
    report[1] = state.left_x;
    report[2] = state.left_y;
    report[3] = state.right_x;
    report[4] = state.right_y;
    report[5] = state.l2;
    report[6] = state.r2;
    report[7] = sequence;

    let buttons = state.buttons;
    report[8] = (state.dpad & 0x0f)
        | (button_bit(buttons, BTN_SQUARE) << 4)
        | (button_bit(buttons, BTN_CROSS) << 5)
        | (button_bit(buttons, BTN_CIRCLE) << 6)
        | (button_bit(buttons, BTN_TRIANGLE) << 7);
    report[9] = button_bit(buttons, BTN_L1)
        | (button_bit(buttons, BTN_R1) << 1)
        | (button_bit(buttons, BTN_L2) << 2)
        | (button_bit(buttons, BTN_R2) << 3)
        | (button_bit(buttons, BTN_CREATE) << 4)
        | (button_bit(buttons, BTN_OPTIONS) << 5)
        | (button_bit(buttons, BTN_L3) << 6)
        | (button_bit(buttons, BTN_R3) << 7);
    report[10] = button_bit(buttons, BTN_PS)
        | (button_bit(buttons, BTN_TOUCHPAD) << 1)
        | (button_bit(buttons, BTN_MUTE) << 2)
        | (button_bit(buttons, BTN_EDGE_FN_LEFT) << 4)
        | (button_bit(buttons, BTN_EDGE_FN_RIGHT) << 5)
        | (button_bit(buttons, BTN_EDGE_PADDLE_LEFT) << 6)
        | (button_bit(buttons, BTN_EDGE_PADDLE_RIGHT) << 7);

    for (index, value) in state.gyro.iter().enumerate() {
        report[16 + index * 2..18 + index * 2].copy_from_slice(&value.to_le_bytes());
    }
    for (index, value) in state.accel.iter().enumerate() {
        report[22 + index * 2..24 + index * 2].copy_from_slice(&value.to_le_bytes());
    }
    report[28..32].copy_from_slice(&state.sensor_timestamp.to_le_bytes());

    for (index, touch) in state.touch_points.iter().enumerate() {
        let base = 33 + index * 4;
        if touch.active {
            let x = touch.x.min(TOUCHPAD_MAX_X - 1);
            let y = touch.y.min(TOUCHPAD_MAX_Y - 1);
            report[base] = touch.id & 0x7f;
            report[base + 1] = x as u8;
            report[base + 2] = ((x >> 8) as u8 & 0x0f) | ((y as u8 & 0x0f) << 4);
            report[base + 3] = (y >> 4) as u8;
        } else {
            report[base] = 0x80;
        }
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::{
        BTN_CIRCLE, BTN_CREATE, BTN_CROSS, BTN_EDGE_FN_LEFT, BTN_EDGE_FN_RIGHT,
        BTN_EDGE_PADDLE_LEFT, BTN_EDGE_PADDLE_RIGHT, BTN_L1, BTN_L2, BTN_L3, BTN_MUTE, BTN_OPTIONS,
        BTN_PS, BTN_R1, BTN_R2, BTN_R3, BTN_SQUARE, BTN_TOUCHPAD, BTN_TRIANGLE, DPAD_NW,
        TouchPoint,
    };

    fn full_state() -> ControllerState {
        ControllerState {
            left_x: 10,
            left_y: 20,
            right_x: 30,
            right_y: 40,
            l2: 50,
            r2: 60,
            buttons: BTN_SQUARE
                | BTN_CROSS
                | BTN_CIRCLE
                | BTN_TRIANGLE
                | BTN_L1
                | BTN_R1
                | BTN_L2
                | BTN_R2
                | BTN_CREATE
                | BTN_OPTIONS
                | BTN_L3
                | BTN_R3
                | BTN_PS
                | BTN_TOUCHPAD
                | BTN_MUTE
                | BTN_EDGE_FN_LEFT
                | BTN_EDGE_FN_RIGHT
                | BTN_EDGE_PADDLE_LEFT
                | BTN_EDGE_PADDLE_RIGHT,
            dpad: DPAD_NW,
            gyro: [1, -2, 300],
            accel: [-4, 5, -600],
            sensor_timestamp: 0x1234_5678,
            touch_count: 1,
            touch_points: [
                TouchPoint {
                    active: true,
                    id: 5,
                    x: 0x123,
                    y: 0x356,
                },
                TouchPoint::default(),
            ],
            ..ControllerState::default()
        }
    }

    fn request_event(event_type: u32, payload: &[u8]) -> Vec<u8> {
        let mut event = event(event_type);
        event[4..4 + payload.len()].copy_from_slice(payload);
        event
    }

    #[test]
    fn report_descriptor_is_the_dual_sense_usb_descriptor() {
        assert_eq!(REPORT_DESCRIPTOR.len(), 405);
        assert_eq!(&REPORT_DESCRIPTOR[6..8], &[0x85, DS_INPUT_REPORT_USB]);
    }

    #[test]
    fn virtual_identity_swaps_the_product_id() {
        let edge_physical = VirtualIdentity::for_kind(ControllerKind::DualSenseEdge).unwrap();
        assert_eq!(edge_physical.vendor_id, DS_VID);
        assert_eq!(edge_physical.product_id, DS_PID);
        assert_eq!(edge_physical.name, STANDARD_NAME);

        let standard_physical = VirtualIdentity::for_kind(ControllerKind::DualSense).unwrap();
        assert_eq!(standard_physical.vendor_id, DS_VID);
        assert_eq!(standard_physical.product_id, DSE_PID);
        assert_eq!(standard_physical.name, EDGE_NAME);

        assert!(VirtualIdentity::for_kind(ControllerKind::SteamController).is_err());
    }

    #[test]
    fn virtual_serial_is_a_unique_mac() {
        assert_eq!(
            virtual_serial(Some("50:ee:32:38:55:d0")),
            "50:ee:32:38:55:d1"
        );
        assert_eq!(
            virtual_serial(Some("50:EE:32:38:55:D0")),
            "50:ee:32:38:55:d1"
        );
        assert_eq!(
            virtual_serial(Some("50:ee:32:38:55:ff")),
            "50:ee:32:38:55:00"
        );
        assert_eq!(virtual_serial(None), FALLBACK_MAC);
        assert_eq!(virtual_serial(Some("Unknown")), FALLBACK_MAC);
        assert_eq!(virtual_serial(Some("")), FALLBACK_MAC);
        assert_eq!(virtual_serial(Some("gyro4u-virtual")), FALLBACK_MAC);
        assert_eq!(virtual_serial(Some("50:ee:32:38:55")), FALLBACK_MAC);
        assert_eq!(virtual_serial(Some("50:ee:32:38:55:d0:aa")), FALLBACK_MAC);
    }

    #[test]
    fn pairing_info_uses_the_virtual_mac() {
        let serial = virtual_serial(Some("50:ee:32:38:55:d0"));
        assert_eq!(serial, "50:ee:32:38:55:d1");

        let mut pairing = vec![0x09, 0xd0, 0x55, 0x38, 0x32, 0xee, 0x50, 0x00, 0x00];
        patch_pairing_info(0x09, &mut pairing, &serial);
        assert_eq!(
            pairing,
            vec![0x09, 0xd1, 0x55, 0x38, 0x32, 0xee, 0x50, 0x00, 0x00]
        );

        for report_number in [0x05, 0x20] {
            let mut report = vec![report_number, 0xd0, 0x55, 0x38, 0x32, 0xee, 0x50];
            let original = report.clone();
            patch_pairing_info(report_number, &mut report, &serial);
            assert_eq!(report, original);
        }

        let mut short = vec![0x09, 0xd0, 0x55];
        let original = short.clone();
        patch_pairing_info(0x09, &mut short, &serial);
        assert_eq!(short, original);

        let identity = VirtualIdentity::for_kind(ControllerKind::DualSenseEdge).unwrap();
        let event = create2_event(identity, &serial, REPORT_DESCRIPTOR);
        assert_eq!(&event[4 + 192..4 + 192 + serial.len()], serial.as_bytes());

        let mut expected = parse_mac(&serial).unwrap();
        expected.reverse();
        assert_eq!(&pairing[1..7], &expected);

        let mut fallback = feature_report_or_zero(0x09, None);
        patch_pairing_info(0x09, &mut fallback, &serial);
        assert_eq!(fallback[0], 0x09);
        assert_eq!(&fallback[1..7], &expected);
    }

    #[test]
    fn encoder_covers_every_report_field() {
        let report = encode_report(&full_state(), 42);
        assert_eq!(report.len(), 64);
        assert_eq!(report[0], DS_INPUT_REPORT_USB);
        assert_eq!(&report[1..7], &[10, 20, 30, 40, 50, 60]);
        assert_eq!(report[7], 42);
        assert_eq!(report[8], 0xf7);
        assert_eq!(report[9], 0xff);
        assert_eq!(report[10], 0xf7);
        assert_eq!(&report[16..22], &[0x01, 0x00, 0xfe, 0xff, 0x2c, 0x01]);
        assert_eq!(&report[22..28], &[0xfc, 0xff, 0x05, 0x00, 0xa8, 0xfd]);
        assert_eq!(&report[28..32], &[0x78, 0x56, 0x34, 0x12]);
        assert_eq!(&report[33..37], &[0x05, 0x23, 0x61, 0x35]);
        assert_eq!(report[37], 0x80);
    }

    #[test]
    fn encoder_round_trips_through_the_physical_parser() {
        let state = full_state();
        let report = encode_report(&state, 0);
        let parsed = crate::dualsense::parse_usb_input_report_for_test(&report, DSE_PID).unwrap();
        assert_eq!(parsed, state);
    }

    #[test]
    fn neutral_state_marks_touch_points_inactive() {
        let report = encode_report(&ControllerState::default(), 0);
        assert_eq!(report[8] & 0x0f, 0x08);
        assert_eq!(report[9], 0);
        assert_eq!(report[10], 0);
        assert_eq!(report[33], 0x80);
        assert_eq!(report[37], 0x80);
    }

    #[test]
    fn sequence_wraps() {
        assert_eq!(next_sequence(0), 1);
        assert_eq!(next_sequence(254), 255);
        assert_eq!(next_sequence(255), 0);
    }

    #[test]
    fn create2_event_packs_identity_and_descriptor() {
        let identity = VirtualIdentity::for_kind(ControllerKind::DualSenseEdge).unwrap();
        let event = create2_event(identity, "gyro4u-test", REPORT_DESCRIPTOR);
        assert_eq!(event.len(), UHID_EVENT_SIZE);
        assert_eq!(
            u32::from_le_bytes(event[0..4].try_into().unwrap()),
            UHID_CREATE2
        );
        assert_eq!(&event[4..4 + identity.name.len()], identity.name.as_bytes());
        assert_eq!(&event[4 + 128..4 + 128 + 12], b"uhid/gyro4u\0");
        assert_eq!(&event[4 + 192..4 + 192 + 11], b"gyro4u-test");
        assert_eq!(
            u16::from_le_bytes(event[4 + 256..4 + 258].try_into().unwrap()),
            405
        );
        assert_eq!(
            u16::from_le_bytes(event[4 + 258..4 + 260].try_into().unwrap()),
            UHID_BUS_USB
        );
        assert_eq!(
            u32::from_le_bytes(event[4 + 260..4 + 264].try_into().unwrap()),
            DS_VID as u32
        );
        assert_eq!(
            u32::from_le_bytes(event[4 + 264..4 + 268].try_into().unwrap()),
            DS_PID as u32
        );
        assert_eq!(
            u32::from_le_bytes(event[4 + 268..4 + 272].try_into().unwrap()),
            UHID_VERSION
        );
        assert_eq!(&event[4 + 276..4 + 276 + 405], REPORT_DESCRIPTOR);
    }

    #[test]
    fn input2_event_packs_size_and_report() {
        let report = encode_report(&full_state(), 0);
        let event = input2_event(&report);
        assert_eq!(event.len(), UHID_EVENT_SIZE);
        assert_eq!(
            u32::from_le_bytes(event[0..4].try_into().unwrap()),
            UHID_INPUT2
        );
        assert_eq!(u16::from_le_bytes(event[4..6].try_into().unwrap()), 64);
        assert_eq!(&event[6..6 + 64], &report);
    }

    #[test]
    fn reply_events_pack_id_error_and_data() {
        let event = get_report_reply_event(7, &[0x09, 1, 2, 3]);
        assert_eq!(event.len(), UHID_EVENT_SIZE);
        assert_eq!(
            u32::from_le_bytes(event[0..4].try_into().unwrap()),
            UHID_GET_REPORT_REPLY
        );
        assert_eq!(u32::from_le_bytes(event[4..8].try_into().unwrap()), 7);
        assert_eq!(u16::from_le_bytes(event[8..10].try_into().unwrap()), 0);
        assert_eq!(u16::from_le_bytes(event[10..12].try_into().unwrap()), 4);
        assert_eq!(&event[12..16], &[0x09, 1, 2, 3]);

        let event = set_report_reply_event(9, 0);
        assert_eq!(event.len(), UHID_EVENT_SIZE);
        assert_eq!(
            u32::from_le_bytes(event[0..4].try_into().unwrap()),
            UHID_SET_REPORT_REPLY
        );
        assert_eq!(u32::from_le_bytes(event[4..8].try_into().unwrap()), 9);
        assert_eq!(u16::from_le_bytes(event[8..10].try_into().unwrap()), 0);
    }

    #[test]
    fn parses_get_and_set_report_requests() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&11u32.to_le_bytes());
        payload.push(0x09);
        payload.push(UHID_FEATURE_REPORT);
        assert_eq!(
            parse_request(&request_event(UHID_GET_REPORT, &payload)),
            Some(UhidRequest::GetReport {
                id: 11,
                report_number: 0x09,
                report_type: UHID_FEATURE_REPORT,
            })
        );

        let mut payload = Vec::new();
        payload.extend_from_slice(&12u32.to_le_bytes());
        payload.push(0x02);
        payload.push(UHID_OUTPUT_REPORT);
        payload.extend_from_slice(&3u16.to_le_bytes());
        payload.extend_from_slice(&[0x02, 0xaa, 0xbb]);
        assert_eq!(
            parse_request(&request_event(UHID_SET_REPORT, &payload)),
            Some(UhidRequest::SetReport {
                id: 12,
                report_number: 0x02,
                report_type: UHID_OUTPUT_REPORT,
                data: vec![0x02, 0xaa, 0xbb],
            })
        );
    }

    #[test]
    fn ignores_unknown_and_truncated_events() {
        assert_eq!(parse_request(&event(UHID_DESTROY)), None);
        assert_eq!(parse_request(&[0x09, 0, 0]), None);

        let mut payload = Vec::new();
        payload.extend_from_slice(&12u32.to_le_bytes());
        payload.push(0x02);
        payload.push(UHID_OUTPUT_REPORT);
        payload.extend_from_slice(&10u16.to_le_bytes());
        payload.extend_from_slice(&[0x02]);
        let mut event = request_event(UHID_SET_REPORT, &payload);
        event.truncate(13);
        assert_eq!(parse_request(&event), None);
    }

    #[test]
    fn feature_reply_falls_back_to_zeroed_report() {
        let reply = feature_report_or_zero(0x09, None);
        assert_eq!(reply.len(), FEATURE_REPORT_SIZE);
        assert_eq!(reply[0], 0x09);
        assert!(reply[1..].iter().all(|byte| *byte == 0));

        let reply = feature_report_or_zero(0x20, Some(Vec::new()));
        assert_eq!(reply.len(), FEATURE_REPORT_SIZE);
        assert_eq!(reply[0], 0x20);

        let forwarded = vec![0x20, 0xaa];
        assert_eq!(
            feature_report_or_zero(0x20, Some(forwarded.clone())),
            forwarded
        );
    }
}
