use serde::{Deserialize, Serialize};

use crate::controller::ControllerInfo;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HidHideStatus {
    pub installed: bool,
    pub enabled: bool,
    pub active: bool,
    pub hidden_paths: Vec<String>,
    pub cloak_owned: bool,
    pub inverse_mode: bool,
    pub last_error: Option<String>,
    pub pending_restore: bool,
}

pub struct HidHideManager;

impl HidHideManager {
    pub fn new() -> Self {
        Self
    }

    pub fn status(&self, enabled: bool) -> HidHideStatus {
        HidHideStatus {
            enabled,
            ..HidHideStatus::default()
        }
    }

    pub fn refresh(&mut self, enabled: bool) -> HidHideStatus {
        self.status(enabled)
    }

    pub fn reconcile_startup(&mut self) -> Result<(), String> {
        Ok(())
    }

    pub fn set_enabled_now(
        &mut self,
        enabled: bool,
        active: Option<&ControllerInfo>,
    ) -> Result<(), String> {
        let _ = enabled;
        let _ = active.and_then(|info| info.hid_path.as_deref());
        Ok(())
    }

    pub fn reconcile(
        &mut self,
        enabled: bool,
        active: Option<&ControllerInfo>,
    ) -> Result<(), String> {
        let _ = enabled;
        let _ = active.and_then(|info| info.hid_path.as_deref());
        Ok(())
    }

    pub fn restore(&mut self) -> Result<(), String> {
        Ok(())
    }
}
