//! Non-Linux stub for the Nintendo Switch Pro backend. Detection still works
//! for diagnostics, but opening a controller reports that native support is
//! Linux-only.

use anyhow::{Result, bail};
use hidapi::HidApi;

use crate::common::BatteryInfo;
use crate::inputs::ControllerState;

pub const NINTENDO_VID: u16 = 0x057e;
pub const SWITCH_PRO_PID: u16 = 0x2009;
pub const AOLION_VID: u16 = 0x1a34;
pub const AOLION_UPDATE_PID: u16 = 0xf517;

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

pub fn mac_from_hid_path(_path: &str) -> Option<String> {
    None
}

pub struct NintendoSwitchPro;

impl NintendoSwitchPro {
    pub fn new(_api: &HidApi, _selector: Option<&str>) -> Result<Self> {
        bail!("Native Nintendo Switch Pro support is only available on Linux")
    }

    pub fn vendor_id(&self) -> u16 {
        NINTENDO_VID
    }

    pub fn product_id(&self) -> u16 {
        SWITCH_PRO_PID
    }

    pub fn serial(&self) -> &str {
        ""
    }

    pub fn identity(&self) -> &str {
        ""
    }

    pub fn is_bluetooth(&self) -> bool {
        false
    }

    pub fn poll_latest_input(&mut self) -> Result<Option<ControllerState>> {
        bail!("Native Nintendo Switch Pro support is only available on Linux")
    }

    pub fn get_input_state(&mut self) -> Result<ControllerState> {
        bail!("Native Nintendo Switch Pro support is only available on Linux")
    }

    pub fn get_battery(&mut self) -> Result<BatteryInfo> {
        bail!("Native Nintendo Switch Pro support is only available on Linux")
    }

    pub fn get_firmware_info(&self) -> Result<(u16, String, String)> {
        bail!("Firmware information is not supported for the Nintendo Switch Pro Controller")
    }

    pub fn set_update_mode(&self, _active: bool) {}

    pub fn set_motion(&mut self, _enabled: bool) -> Result<()> {
        Ok(())
    }

    pub fn force_motion(&mut self, _enabled: bool) -> Result<()> {
        Ok(())
    }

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
