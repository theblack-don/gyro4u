use std::{
    collections::HashSet,
    env,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::controller::ControllerInfo;

const STATE_FILE: &str = "hidhide-state.json";
const STATE_VERSION: u32 = 1;
const CLI_TIMEOUT: Duration = Duration::from_secs(10);
const RETRY_INTERVAL: Duration = Duration::from_secs(25);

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

#[derive(Clone, Debug, Serialize, Deserialize)]
struct HidHideState {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    exe: String,
    #[serde(default)]
    hidden_paths: Vec<String>,
    #[serde(default)]
    cloak_was_on: bool,
    #[serde(default)]
    cloak_enabled_by_us: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DeviceContainer {
    devices: Option<Vec<HidDeviceJson>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HidDeviceJson {
    present: Option<bool>,
    symbolic_link: Option<String>,
    serial_number: Option<String>,
    device_instance_path: Option<String>,
    xusb_device_instance_path: Option<String>,
    base_container_device_instance_path: Option<String>,
}

struct CliOutput {
    stdout: Vec<u8>,
}

pub struct HidHideManager {
    cli: Option<PathBuf>,
    state: Option<HidHideState>,
    state_error: Option<String>,
    last_error: Option<String>,
    inverse_mode: bool,
    active_target: Option<String>,
    failed_target: Option<String>,
    last_failure: Option<Instant>,
    restore_latched: bool,
    retry_at: Option<Instant>,
}

impl HidHideManager {
    pub fn new() -> Self {
        let cli = discover_cli();
        let (state, state_error) = match read_state_file(&state_path()) {
            Ok(state) => (state, None),
            Err(error) => (None, Some(error)),
        };
        Self {
            cli,
            state,
            last_error: state_error.clone(),
            state_error,
            inverse_mode: false,
            active_target: None,
            failed_target: None,
            last_failure: None,
            restore_latched: false,
            retry_at: None,
        }
    }

    pub fn status(&self, enabled: bool) -> HidHideStatus {
        let pending_restore = self.state.is_some();
        HidHideStatus {
            installed: self.cli.as_ref().is_some_and(|path| path.is_file()),
            enabled,
            active: pending_restore && self.last_error.is_none(),
            hidden_paths: self
                .state
                .as_ref()
                .map(|state| state.hidden_paths.clone())
                .unwrap_or_default(),
            cloak_owned: self
                .state
                .as_ref()
                .is_some_and(|state| state.cloak_enabled_by_us),
            inverse_mode: self.inverse_mode,
            last_error: self.last_error.clone().or_else(|| self.state_error.clone()),
            pending_restore,
        }
    }

    pub fn refresh(&mut self, enabled: bool) -> HidHideStatus {
        self.cli = discover_cli();
        if self.cli.is_none() {
            self.last_error = Some(
                "HidHideCLI.exe was not found. Install HidHide with winget and reboot.".to_string(),
            );
            return self.status(enabled);
        }

        let mut error = None;
        let mut cloak_on = false;
        match self.query("--cloak-state") {
            Ok(output) => cloak_on = parse_cloak_state(&output),
            Err(e) => error = Some(e),
        }
        if error.is_none() {
            match self.query("--inv-state") {
                Ok(output) => self.inverse_mode = parse_inverse_state(&output),
                Err(e) => error = Some(e),
            }
        }
        let mut hidden = Vec::new();
        if error.is_none() {
            match self.query("--dev-list") {
                Ok(output) => hidden = parse_dev_list(&output),
                Err(e) => error = Some(e),
            }
        }
        if let Err(e) = self.reload_state() {
            error = Some(e);
        }
        let owned_paths = self
            .state
            .as_ref()
            .map(|state| state.hidden_paths.clone())
            .unwrap_or_default();
        if error.is_none() && self.state.is_some() {
            if !cloak_on {
                self.active_target = None;
                error = Some("HidHide cloak is off; Controller hiding is not active".to_string());
            } else {
                let missing = owned_paths
                    .iter()
                    .filter(|path| !contains_ci(&hidden, path))
                    .count();
                if missing > 0 {
                    self.active_target = None;
                    error = Some(format!(
                        "{missing} HidHide path(s) from the saved state are not currently hidden; use Restore now and enable again"
                    ));
                }
            }
        }
        self.last_error = error;
        self.status(enabled)
    }

    pub fn reconcile_startup(&mut self) -> Result<(), String> {
        if let Err(error) = self.reload_state() {
            self.last_error = Some(error.clone());
            self.restore_latched = true;
            self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
            return Err(error);
        }
        if self.state.is_none() {
            return Ok(());
        }
        match self.restore() {
            Ok(()) => {
                self.restore_latched = false;
                Ok(())
            }
            Err(error) => {
                self.restore_latched = true;
                self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
                Err(error)
            }
        }
    }

    pub fn set_enabled_now(
        &mut self,
        enabled: bool,
        active: Option<&ControllerInfo>,
    ) -> Result<(), String> {
        self.failed_target = None;
        self.last_failure = None;
        self.retry_at = None;
        self.reconcile(enabled, active)
    }

    pub fn reconcile(
        &mut self,
        enabled: bool,
        active: Option<&ControllerInfo>,
    ) -> Result<(), String> {
        if let Err(error) = self.reload_state() {
            self.last_error = Some(error.clone());
            return Err(error);
        }
        if self.state.is_none() {
            self.restore_latched = false;
        }

        if self.restore_latched {
            let due = self
                .retry_at
                .is_none_or(|retry_at| Instant::now() >= retry_at);
            if !due {
                return Err(self
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "HidHide restore is pending".to_string()));
            }
            match self.restore() {
                Ok(()) => self.restore_latched = false,
                Err(error) => {
                    self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
                    return Err(error);
                }
            }
        }

        if self.state.is_some()
            && self.failed_target.is_none()
            && self
                .last_failure
                .is_some_and(|at| at.elapsed() < RETRY_INTERVAL)
        {
            return Err(self
                .last_error
                .clone()
                .unwrap_or_else(|| "HidHide operation failed".to_string()));
        }

        if !enabled {
            return if self.state.is_some() {
                self.restore()
            } else {
                self.last_error = None;
                self.failed_target = None;
                self.last_failure = None;
                Ok(())
            };
        }

        match active {
            Some(info) => {
                let key = target_key(info);
                if self.state.is_some() && self.active_target.as_deref() == Some(key.as_str()) {
                    return Ok(());
                }
                if self.failed_target.as_deref() == Some(key.as_str())
                    && self
                        .last_failure
                        .is_some_and(|at| at.elapsed() < RETRY_INTERVAL)
                {
                    return Err(self
                        .last_error
                        .clone()
                        .unwrap_or_else(|| "HidHide operation failed".to_string()));
                }
                self.hide(info)
            }
            None => {
                if self.state.is_some() {
                    self.restore()
                } else {
                    Ok(())
                }
            }
        }
    }

    pub fn restore(&mut self) -> Result<(), String> {
        self.cli = discover_cli();
        self.reload_state()?;
        let Some(state) = self.state.clone() else {
            self.active_target = None;
            self.failed_target = None;
            self.last_failure = None;
            self.last_error = None;
            return Ok(());
        };
        if self.cli.is_none() {
            let error = cli_missing();
            self.last_error = Some(error.clone());
            return Err(error);
        }

        let mut args = Vec::new();
        for path in &state.hidden_paths {
            args.push("--dev-unhide".to_string());
            args.push(path.clone());
        }
        if state.cloak_enabled_by_us {
            args.push("--cloak-off".to_string());
        }
        let result = if args.is_empty() {
            Ok(())
        } else {
            self.run(&args).map(|_| ())
        };
        match result {
            Ok(()) => {
                if let Err(error) = remove_state_file() {
                    self.last_error = Some(error.clone());
                    self.last_failure = Some(Instant::now());
                    return Err(error);
                }
                self.state = None;
                self.state_error = None;
                self.active_target = None;
                self.failed_target = None;
                self.last_failure = None;
                self.restore_latched = false;
                self.last_error = None;
                Ok(())
            }
            Err(error) => {
                self.last_error = Some(error.clone());
                self.last_failure = Some(Instant::now());
                Err(error)
            }
        }
    }

    fn hide(&mut self, info: &ControllerInfo) -> Result<(), String> {
        match self.hide_inner(info) {
            Ok(()) => {
                self.active_target = Some(target_key(info));
                self.failed_target = None;
                self.last_failure = None;
                self.last_error = None;
                self.restore_latched = false;
                Ok(())
            }
            Err(error) => {
                if self.state.is_some() {
                    let _ = self.restore();
                }
                self.active_target = None;
                self.last_error = Some(error.clone());
                self.failed_target = Some(target_key(info));
                self.last_failure = Some(Instant::now());
                Err(error)
            }
        }
    }

    fn hide_inner(&mut self, info: &ControllerInfo) -> Result<(), String> {
        self.cli = discover_cli();
        if self.cli.is_none() {
            return Err(cli_missing());
        }
        if info.hid_path.is_none() {
            return Err(
                "Controller hiding is not supported for this controller because its HID path is \
                 unavailable"
                    .to_string(),
            );
        }
        self.reload_state()?;
        let inventory = self.load_inventory(info)?;
        let hidden = parse_dev_list(&self.query("--dev-list")?);
        let cloak_on = parse_cloak_state(&self.query("--cloak-state")?);
        self.inverse_mode = parse_inverse_state(&self.query("--inv-state")?);
        if self.inverse_mode {
            return Err(
                "HidHide's inverse application list is enabled. Turn it off in HidHide \
                 Configuration Client before using Controller hiding."
                    .to_string(),
            );
        }

        let prior = self.state.clone();
        let owned: &[String] = prior
            .as_ref()
            .map(|state| state.hidden_paths.as_slice())
            .unwrap_or(&[]);
        let target = select_target_paths(info, &inventory, &hidden, owned)?;
        let to_hide: Vec<String> = target
            .iter()
            .filter(|path| !contains_ci(&hidden, path))
            .cloned()
            .collect();
        let old_only: Vec<String> = owned
            .iter()
            .filter(|path| !contains_ci(&target, path))
            .cloned()
            .collect();
        let (cloak_owned, cloak_on_needed) = next_cloak_state(prior.as_ref(), cloak_on);
        // Unhide the old target before replacing state so a crash cannot orphan it.
        if !old_only.is_empty() {
            let mut unhide = Vec::new();
            for path in &old_only {
                unhide.push("--dev-unhide".to_string());
                unhide.push(path.clone());
            }
            self.run(&unhide).map(|_| ())?;
        }
        let state = HidHideState {
            version: STATE_VERSION,
            exe: current_exe_path()?,
            hidden_paths: target.clone(),
            cloak_was_on: prior.as_ref().map_or(cloak_on, |state| state.cloak_was_on),
            cloak_enabled_by_us: cloak_owned,
        };
        save_state_file(&state)?;
        self.state = Some(state.clone());
        self.state_error = None;

        let mut args = vec!["--app-reg".to_string(), state.exe.clone()];
        for path in &to_hide {
            args.push("--dev-hide".to_string());
            args.push(path.clone());
        }
        if cloak_on_needed {
            args.push("--cloak-on".to_string());
        }

        if let Err(error) = self.run(&args).map(|_| ()) {
            let mut cleanup = Vec::new();
            let mut seen = HashSet::new();
            for path in owned.iter().chain(target.iter()) {
                if seen.insert(path.to_ascii_lowercase()) {
                    cleanup.push("--dev-unhide".to_string());
                    cleanup.push(path.clone());
                }
            }
            if cloak_owned {
                cleanup.push("--cloak-off".to_string());
            }
            if !cleanup.is_empty() {
                let _ = self.run(&cleanup);
            }
            let removed = remove_state_file().is_ok();
            self.state = if removed { None } else { Some(state) };
            return Err(error);
        }
        Ok(())
    }

    fn load_inventory(&self, info: &ControllerInfo) -> Result<Vec<HidDeviceJson>, String> {
        let gaming = self.query("--dev-gaming")?;
        if let Ok(devices) = parse_inventory(&gaming)
            && !plan_target_paths(info, &devices).is_empty()
        {
            return Ok(devices);
        }
        parse_inventory(&self.query("--dev-all")?)
    }

    fn reload_state(&mut self) -> Result<(), String> {
        match read_state_file(&state_path()) {
            Ok(state) => {
                if state.is_none() {
                    self.active_target = None;
                }
                self.state = state;
                self.state_error = None;
                Ok(())
            }
            Err(error) => {
                self.state = None;
                self.state_error = Some(error.clone());
                Err(error)
            }
        }
    }

    fn query(&self, arg: &str) -> Result<String, String> {
        let output = self.run(&[arg.to_string()])?;
        Ok(decode_output(&output.stdout))
    }

    fn run(&self, args: &[String]) -> Result<CliOutput, String> {
        let cli = self.cli.as_deref().ok_or_else(cli_missing)?;
        run_cli(cli, args)
    }
}

fn cli_missing() -> String {
    "HidHideCLI.exe was not found. Install HidHide with `winget install \
     --id=Nefarius.HidHide -e` and reboot."
        .to_string()
}

fn discover_cli() -> Option<PathBuf> {
    let program_files = env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .or_else(|| env::var_os("ProgramW6432").map(PathBuf::from))?;
    let base = program_files
        .join("Nefarius Software Solutions")
        .join("HidHide");
    for candidate in [
        base.join("HidHideCLI.exe"),
        base.join("x64").join("HidHideCLI.exe"),
    ] {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn run_cli(cli: &Path, args: &[String]) -> Result<CliOutput, String> {
    use std::os::windows::process::CommandExt;

    let mut child = Command::new(cli)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("cannot run {}: {error}", cli.display()))?;

    let stdout_reader = child.stdout.take().map(|mut stdout| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.read_to_end(&mut bytes);
            bytes
        })
    });
    let stderr_reader = child.stderr.take().map(|mut stderr| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            bytes
        })
    });

    let deadline = Instant::now() + CLI_TIMEOUT;
    let mut timed_out = false;
    let mut wait_error = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    timed_out = true;
                    break child.wait().ok();
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                wait_error = Some(error);
                let _ = child.kill();
                break child.wait().ok();
            }
        }
    };

    let stdout = join_output(stdout_reader);
    let stderr = join_output(stderr_reader);
    if let Some(error) = wait_error {
        return Err(format!("cannot wait for HidHideCLI: {error}"));
    }
    if timed_out {
        return Err(format!(
            "HidHideCLI timed out after {} s",
            CLI_TIMEOUT.as_secs()
        ));
    }
    let Some(status) = status else {
        return Err("HidHideCLI exited without a status code".to_string());
    };
    if !status.success() {
        return Err(cli_failure(status.code(), &stdout, &stderr));
    }
    Ok(CliOutput { stdout })
}

fn join_output(handle: Option<thread::JoinHandle<Vec<u8>>>) -> Vec<u8> {
    handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default()
}

fn cli_failure(code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> String {
    let stderr = decode_output(stderr);
    let stdout = decode_output(stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    let mut message = match code {
        Some(code) => format!("HidHideCLI failed with exit code {code}"),
        None => "HidHideCLI failed".to_string(),
    };
    if let Some(hint) = exit_code_hint(code) {
        message.push_str(": ");
        message.push_str(hint);
    }
    if !detail.is_empty() {
        message.push_str(": ");
        message.push_str(detail);
    }
    message
}

fn exit_code_hint(code: Option<i32>) -> Option<&'static str> {
    match code {
        Some(2) => Some("the HidHide driver or service is not installed or running"),
        Some(5) => Some("access denied opening \\\\.\\HidHide; close HidHide Configuration Client"),
        _ => None,
    }
}

fn decode_output(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    let zeros = bytes.iter().step_by(2).filter(|byte| **byte == 0).count();
    if bytes.len() >= 2 && zeros > bytes.len() / 4 {
        return decode_utf16(bytes);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

fn parse_inventory(raw: &str) -> Result<Vec<HidDeviceJson>, String> {
    let start = raw
        .find('[')
        .ok_or_else(|| "HidHide device list did not contain a JSON array".to_string())?;
    let end = raw
        .rfind(']')
        .ok_or_else(|| "HidHide device list did not contain a JSON array".to_string())?;
    if end < start {
        return Err("HidHide device list was malformed".to_string());
    }
    let containers: Vec<DeviceContainer> = serde_json::from_str(&raw[start..=end])
        .map_err(|error| format!("cannot parse HidHide device list: {error}"))?;
    Ok(containers
        .into_iter()
        .flat_map(|container| container.devices.unwrap_or_default())
        .collect())
}

fn parse_dev_list(raw: &str) -> Vec<String> {
    raw.lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line
                .strip_prefix("--dev-hide")
                .or_else(|| line.strip_prefix("dev-hide"))?;
            let start = rest.find('"')?;
            let end = rest[start + 1..].rfind('"')?;
            Some(rest[start + 1..start + 1 + end].to_string())
        })
        .collect()
}

fn parse_cloak_state(raw: &str) -> bool {
    raw.lines().any(|line| line.contains("--cloak-on"))
}

fn parse_inverse_state(raw: &str) -> bool {
    raw.lines().any(|line| line.contains("--inv-on"))
}

fn plan_target_paths(info: &ControllerInfo, devices: &[HidDeviceJson]) -> Vec<String> {
    let Some(hid_path) = info.hid_path.as_deref() else {
        return Vec::new();
    };
    let target_symbolic = normalize_path(hid_path);
    let target_instance = instance_path_from_symbolic(hid_path);
    let mut matched: Vec<&HidDeviceJson> = devices
        .iter()
        .filter(|device| {
            device.present.unwrap_or(true)
                && device_matches(
                    device,
                    hid_path,
                    &target_symbolic,
                    target_instance.as_deref(),
                )
        })
        .collect();

    if let Some(serial) = serial_candidate(&info.serial) {
        let vid = format!("vid_{:04x}", info.vendor_id);
        let pid = format!("pid_{:04x}", info.product_id);
        let bases: Vec<String> = matched
            .iter()
            .filter_map(|device| base_container(device))
            .map(|base| base.to_ascii_lowercase())
            .collect();
        let matched_paths: Vec<String> = matched
            .iter()
            .filter_map(|device| device_path(device))
            .collect();
        if !bases.is_empty() {
            for device in devices
                .iter()
                .filter(|device| device.present.unwrap_or(true))
            {
                let Some(path) = device_path(device) else {
                    continue;
                };
                if contains_ci(&matched_paths, &path) {
                    continue;
                }
                let device_serial = device.serial_number.as_deref().unwrap_or("").trim();
                if device_serial.is_empty() || !device_serial.eq_ignore_ascii_case(serial) {
                    continue;
                }
                let lower = path.to_ascii_lowercase();
                if !lower.contains(&vid) || !lower.contains(&pid) {
                    continue;
                }
                let Some(base) = base_container(device) else {
                    continue;
                };
                if bases.iter().any(|known| known.eq_ignore_ascii_case(base)) {
                    continue;
                }
                matched.push(device);
            }
        }
    }

    let mut paths = Vec::new();
    for device in matched {
        if let Some(path) = device_path(device) {
            push_unique(&mut paths, path);
        }
        if non_empty(device.xusb_device_instance_path.as_deref()).is_some() {
            if let Some(xusb) = non_empty(device.xusb_device_instance_path.as_deref()) {
                push_unique(&mut paths, xusb.to_string());
            }
            if let Some(base) = non_empty(device.base_container_device_instance_path.as_deref()) {
                push_unique(&mut paths, base.to_string());
            }
        }
    }
    paths
}

fn select_target_paths(
    info: &ControllerInfo,
    devices: &[HidDeviceJson],
    hidden: &[String],
    owned: &[String],
) -> Result<Vec<String>, String> {
    let target = plan_target_paths(info, devices);
    if target.is_empty() {
        let path = info.hid_path.as_deref().unwrap_or("missing HID path");
        return Err(format!(
            "HidHide could not find {} ({path}) in its device list. Close HidHide Configuration \
             Client, reconnect the controller, and try again.",
            info.kind.label()
        ));
    }
    let foreign = target
        .iter()
        .any(|path| contains_ci(hidden, path) && !contains_ci(owned, path));
    if foreign {
        return Err(
            "The active controller is already hidden by another HidHide configuration. Disable \
             the manual HidHide entry (or turn off device hiding in HidHide Configuration Client) \
             before enabling Controller hiding."
                .to_string(),
        );
    }
    Ok(target)
}

fn device_matches(
    device: &HidDeviceJson,
    target_raw: &str,
    target_symbolic: &str,
    target_instance: Option<&str>,
) -> bool {
    if let Some(symbolic) = device.symbolic_link.as_deref() {
        if symbolic.trim().eq_ignore_ascii_case(target_raw.trim()) {
            return true;
        }
        let normalized = normalize_path(symbolic);
        if !normalized.is_empty() && normalized.eq_ignore_ascii_case(target_symbolic) {
            return true;
        }
    }
    let Some(instance) = device.device_instance_path.as_deref() else {
        return false;
    };
    let normalized = normalize_path(instance);
    if normalized.eq_ignore_ascii_case(target_symbolic) {
        return true;
    }
    target_instance.is_some_and(|target| normalized.eq_ignore_ascii_case(target))
}

fn device_path(device: &HidDeviceJson) -> Option<String> {
    if let Some(path) = non_empty(device.device_instance_path.as_deref()) {
        return Some(path.to_string());
    }
    if let Some(path) = device.symbolic_link.as_deref() {
        if let Some(instance) = instance_path_from_symbolic(path) {
            return Some(instance);
        }
        let normalized = normalize_path(path);
        if normalized.contains('\\') && !normalized.starts_with("\\\\") {
            return Some(normalized);
        }
    }
    None
}

fn instance_path_from_symbolic(path: &str) -> Option<String> {
    let normalized = normalize_path(path);
    if normalized
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("HID\\"))
    {
        Some(normalized)
    } else {
        None
    }
}

fn normalize_path(path: &str) -> String {
    let trimmed = path.trim().trim_matches('"');
    let without_prefix = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix(r"\??\"))
        .unwrap_or(trimmed);
    let without_interface = without_prefix.split("#{").next().unwrap_or(without_prefix);
    without_interface.replace('#', "\\").replace('/', "\\")
}

fn target_key(info: &ControllerInfo) -> String {
    format!(
        "{}\n{}",
        info.identity,
        info.hid_path.as_deref().unwrap_or("")
    )
}

fn serial_candidate(serial: &str) -> Option<&str> {
    let serial = serial.trim();
    if serial.is_empty() || serial.eq_ignore_ascii_case("Unknown") {
        None
    } else {
        Some(serial)
    }
}

fn base_container(device: &HidDeviceJson) -> Option<&str> {
    non_empty(device.base_container_device_instance_path.as_deref())
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn contains_ci(paths: &[String], path: &str) -> bool {
    paths
        .iter()
        .any(|candidate| candidate.trim().eq_ignore_ascii_case(path.trim()))
}

fn push_unique(paths: &mut Vec<String>, path: String) {
    if !contains_ci(paths, &path) {
        paths.push(path);
    }
}

fn next_cloak_state(prior: Option<&HidHideState>, cloak_on: bool) -> (bool, bool) {
    let owned = prior.map_or(!cloak_on, |state| state.cloak_enabled_by_us || !cloak_on);
    (owned, !cloak_on)
}

fn state_path() -> PathBuf {
    crate::common::config_dir().join(STATE_FILE)
}

fn read_state_file(path: &Path) -> Result<Option<HidHideState>, String> {
    match fs::read_to_string(path) {
        Ok(json) => parse_state_json(&json).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "cannot read HidHide state {}: {error}",
            path.display()
        )),
    }
}

fn parse_state_json(json: &str) -> Result<HidHideState, String> {
    let state: HidHideState = serde_json::from_str(json)
        .map_err(|error| format!("cannot parse HidHide state: {error}"))?;
    if state.version != STATE_VERSION {
        return Err(format!(
            "unsupported HidHide state version {} (expected {STATE_VERSION})",
            state.version
        ));
    }
    Ok(state)
}

fn save_state_file(state: &HidHideState) -> Result<(), String> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            format!(
                "cannot create HidHide state directory {}: {error}",
                parent.display()
            )
        })?;
    }
    let temp = path.with_file_name(format!("{STATE_FILE}.{}.tmp", std::process::id()));
    let json = serde_json::to_vec_pretty(state)
        .map_err(|error| format!("cannot serialize HidHide state: {error}"))?;
    let result = (|| -> std::io::Result<()> {
        let mut file = File::create(&temp)?;
        file.write_all(&json)?;
        file.sync_all()?;
        fs::rename(&temp, &path)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(format!(
            "cannot write HidHide state {}: {error}",
            path.display()
        ));
    }
    Ok(())
}

fn remove_state_file() -> Result<(), String> {
    let path = state_path();
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "cannot remove HidHide state {}: {error}",
            path.display()
        )),
    }
}

fn current_exe_path() -> Result<String, String> {
    let path = env::current_exe()
        .map_err(|error| format!("cannot locate gyro4u.exe: {error}"))?
        .to_string_lossy()
        .to_string();
    if let Some(path) = path.strip_prefix(r"\\?\UNC\") {
        return Ok(format!(r"\\{path}"));
    }
    Ok(path.strip_prefix(r"\\?\").unwrap_or(&path).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::ControllerKind;

    fn info(serial: &str, hid_path: &str) -> ControllerInfo {
        ControllerInfo {
            serial: serial.to_string(),
            identity: serial.to_string(),
            vendor_id: 0x054c,
            product_id: 0x0ce6,
            kind: ControllerKind::DualSense,
            is_bluetooth: false,
            transport: "USB".to_string(),
            hid_path: Some(hid_path.to_string()),
        }
    }

    fn dualsense_usb() -> &'static str {
        r#"[
          {"friendlyName":"Wireless Controller","devices":[
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#6&1bce44cb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "vendor":"Sony Interactive Entertainment","product":"Wireless Controller",
             "serialNumber":"ABC123","usage":"Game Pad","description":"Wireless Controller",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\6&1bce44cb&0&0000",
             "xusbDeviceInstancePath":"",
             "baseContainerDeviceInstancePath":"USB\\VID_054C&PID_0CE6\\5&12345678&0&1",
             "baseContainerClassGuid":"{36fc9e60-c465-11cf-8056-444553540000}",
             "baseContainerDeviceCount":1}
          ]}
        ]"#
    }

    #[test]
    fn parses_inventory_containers() {
        let devices = parse_inventory(dualsense_usb()).expect("inventory");
        assert_eq!(devices.len(), 1);
        assert_eq!(
            devices[0].device_instance_path.as_deref(),
            Some("HID\\VID_054C&PID_0CE6\\6&1bce44cb&0&0000")
        );
        assert!(devices[0].present.unwrap_or(true));
    }

    #[test]
    fn matches_dualsense_usb_symbolic_link() {
        let info = info(
            "ABC123",
            r"\\?\HID#VID_054C&PID_0CE6#6&1bce44cb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        let devices = parse_inventory(dualsense_usb()).expect("inventory");
        assert_eq!(
            plan_target_paths(&info, &devices),
            ["HID\\VID_054C&PID_0CE6\\6&1bce44cb&0&0000"]
        );
    }

    #[test]
    fn matches_bluetooth_path_by_derived_instance_path() {
        let raw = r#"[
          {"friendlyName":"Wireless Controller","devices":[
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#7&2f1a3b4c&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"ABC123",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\7&2f1a3b4c&0&0001",
             "xusbDeviceInstancePath":"",
             "baseContainerDeviceInstancePath":"BTHENUM\\{00001124-0000-1000-8000-00805f9b34fb}_VID&0002054C_PID&0CE6\\7&2f1a3b4c&0&0",
             "baseContainerDeviceCount":1}
          ]}
        ]"#;
        let info = info(
            "ABC123",
            r"\\?\HID#VID_054C&PID_0CE6#7&2f1a3b4c&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        let devices = parse_inventory(raw).expect("inventory");
        assert_eq!(
            plan_target_paths(&info, &devices),
            ["HID\\VID_054C&PID_0CE6\\7&2f1a3b4c&0&0001"]
        );
    }

    #[test]
    fn xinput_device_adds_xusb_and_base_container() {
        let raw = r#"[
          {"friendlyName":"Tarantula Pro","devices":[
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_3537&PID_103E&MI_01#7&1a2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"GS123",
             "deviceInstancePath":"HID\\VID_3537&PID_103E&MI_01\\7&1a2b3c4d&0&0000",
             "xusbDeviceInstancePath":"USB\\VID_3537&PID_103E\\7&1a2b3c4d&0&0000",
             "baseContainerDeviceInstancePath":"USB\\VID_3537&PID_103E\\5&87654321&0&1",
             "baseContainerDeviceCount":1}
          ]}
        ]"#;
        let info = ControllerInfo {
            serial: "GS123".to_string(),
            identity: "GS123".to_string(),
            vendor_id: 0x3537,
            product_id: 0x103e,
            kind: ControllerKind::GameSirTarantulaPro,
            is_bluetooth: false,
            transport: "2.4 GHz".to_string(),
            hid_path: Some(
                r"\\?\HID#VID_3537&PID_103E&MI_01#7&1a2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
                    .to_string(),
            ),
        };
        let devices = parse_inventory(raw).expect("inventory");
        let paths = plan_target_paths(&info, &devices);
        assert_eq!(paths.len(), 3);
        assert!(paths.contains(&"HID\\VID_3537&PID_103E&MI_01\\7&1a2b3c4d&0&0000".to_string()));
        assert!(paths.contains(&"USB\\VID_3537&PID_103E\\7&1a2b3c4d&0&0000".to_string()));
        assert!(paths.contains(&"USB\\VID_3537&PID_103E\\5&87654321&0&1".to_string()));
    }

    #[test]
    fn same_serial_alternate_transport_is_added_but_shared_container_is_not() {
        let raw = r#"[
          {"friendlyName":"DualSense","devices":[
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#6&usb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"ABC123",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\6&usb&0&0000",
             "xusbDeviceInstancePath":"",
             "baseContainerDeviceInstancePath":"USB\\VID_054C&PID_0CE6\\5&usb&0&1",
             "baseContainerDeviceCount":1},
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#7&bt&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"ABC123",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\7&bt&0&0001",
             "xusbDeviceInstancePath":"",
             "baseContainerDeviceInstancePath":"BTHENUM\\{00001124-0000-1000-8000-00805f9b34fb}_VID&0002054C_PID&0CE6\\7&bt&0&0",
             "baseContainerDeviceCount":1},
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#6&usb2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"ABC123",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\6&usb2&0&0000",
             "xusbDeviceInstancePath":"",
             "baseContainerDeviceInstancePath":"USB\\VID_054C&PID_0CE6\\5&usb&0&1",
             "baseContainerDeviceCount":2}
          ]}
        ]"#;
        let info = info(
            "ABC123",
            r"\\?\HID#VID_054C&PID_0CE6#6&usb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        let devices = parse_inventory(raw).expect("inventory");
        let paths = plan_target_paths(&info, &devices);
        assert_eq!(paths.len(), 2);
        assert!(paths.contains(&"HID\\VID_054C&PID_0CE6\\6&usb&0&0000".to_string()));
        assert!(paths.contains(&"HID\\VID_054C&PID_0CE6\\7&bt&0&0001".to_string()));
    }

    #[test]
    fn identical_pads_are_not_merged_by_vid_pid_without_serial_match() {
        let raw = r#"[
          {"friendlyName":"Pad A","devices":[
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#6&a&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"SERIAL-A",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\6&a&0&0000",
             "baseContainerDeviceInstancePath":"USB\\VID_054C&PID_0CE6\\5&a&0&1",
             "baseContainerDeviceCount":1}
          ]},
          {"friendlyName":"Pad B","devices":[
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#6&b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"SERIAL-B",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\6&b&0&0000",
             "baseContainerDeviceInstancePath":"USB\\VID_054C&PID_0CE6\\5&b&0&1",
             "baseContainerDeviceCount":1}
          ]}
        ]"#;
        let info = info(
            "SERIAL-A",
            r"\\?\HID#VID_054C&PID_0CE6#6&a&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        let devices = parse_inventory(raw).expect("inventory");
        assert_eq!(
            plan_target_paths(&info, &devices),
            ["HID\\VID_054C&PID_0CE6\\6&a&0&0000"]
        );
    }

    #[test]
    fn empty_base_container_does_not_expand_to_other_devices() {
        let raw = r#"[
          {"friendlyName":"Pad","devices":[
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#6&a&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"SERIAL-A",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\6&a&0&0000",
             "xusbDeviceInstancePath":"",
             "baseContainerDeviceInstancePath":"",
             "baseContainerDeviceCount":0},
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_054C&PID_0CE6#6&other&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"SERIAL-A",
             "deviceInstancePath":"HID\\VID_054C&PID_0CE6\\6&other&0&0000",
             "xusbDeviceInstancePath":"",
             "baseContainerDeviceInstancePath":"",
             "baseContainerDeviceCount":0}
          ]}
        ]"#;
        let info = info(
            "SERIAL-A",
            r"\\?\HID#VID_054C&PID_0CE6#6&a&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        let devices = parse_inventory(raw).expect("inventory");
        assert_eq!(
            plan_target_paths(&info, &devices),
            ["HID\\VID_054C&PID_0CE6\\6&a&0&0000"]
        );
    }

    #[test]
    fn steam_receiver_slots_sharing_a_container_stay_on_the_matched_slot() {
        let raw = r#"[
          {"friendlyName":"Steam Controller","devices":[
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_28DE&PID_1302&MI_02#7&slot2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"FXB9961001F79",
             "deviceInstancePath":"HID\\VID_28DE&PID_1302&MI_02\\7&slot2&0&0000",
             "baseContainerDeviceInstancePath":"USB\\VID_28DE&PID_1302\\5&puck&0&1",
             "baseContainerDeviceCount":4},
            {"present":true,"gamingDevice":true,
             "symbolicLink":"\\\\?\\HID#VID_28DE&PID_1302&MI_03#7&slot3&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
             "serialNumber":"FXB9961001F79",
             "deviceInstancePath":"HID\\VID_28DE&PID_1302&MI_03\\7&slot3&0&0000",
             "baseContainerDeviceInstancePath":"USB\\VID_28DE&PID_1302\\5&puck&0&1",
             "baseContainerDeviceCount":4}
          ]}
        ]"#;
        let info = ControllerInfo {
            serial: "FXB9961001F79".to_string(),
            identity: "FXB9961001F79".to_string(),
            vendor_id: 0x28de,
            product_id: 0x1302,
            kind: ControllerKind::SteamController,
            is_bluetooth: false,
            transport: "Wireless puck slot 3".to_string(),
            hid_path: Some(
                r"\\?\HID#VID_28DE&PID_1302&MI_03#7&slot3&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
                    .to_string(),
            ),
        };
        let devices = parse_inventory(raw).expect("inventory");
        assert_eq!(
            plan_target_paths(&info, &devices),
            ["HID\\VID_28DE&PID_1302&MI_03\\7&slot3&0&0000"]
        );
    }

    #[test]
    fn manual_hidden_target_is_rejected_but_owned_path_is_accepted() {
        let info = info(
            "ABC123",
            r"\\?\HID#VID_054C&PID_0CE6#6&1bce44cb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        let devices = parse_inventory(dualsense_usb()).expect("inventory");
        let target = "HID\\VID_054C&PID_0CE6\\6&1bce44cb&0&0000".to_string();
        let error = select_target_paths(&info, &devices, &[target.clone()], &[])
            .expect_err("foreign hide must be rejected");
        assert!(error.contains("already hidden"));

        assert_eq!(
            select_target_paths(&info, &devices, &[target.clone()], &[target]).expect("owned"),
            ["HID\\VID_054C&PID_0CE6\\6&1bce44cb&0&0000"]
        );
    }

    #[test]
    fn parses_dev_list_and_state_flags() {
        let paths = parse_dev_list(
            "--dev-hide \"HID\\VID_054C&PID_0CE6\\6&a&0&0000\"\n--dev-hide \"USB\\VID_054C&PID_0CE6\\5&a&0&1\"\n",
        );
        assert_eq!(
            paths,
            [
                "HID\\VID_054C&PID_0CE6\\6&a&0&0000",
                "USB\\VID_054C&PID_0CE6\\5&a&0&1"
            ]
        );
        assert!(parse_cloak_state("--cloak-on"));
        assert!(!parse_cloak_state("--cloak-off"));
        assert!(parse_inverse_state("--inv-on"));
        assert!(!parse_inverse_state("--inv-off"));
    }

    #[test]
    fn cloak_ownership_is_only_claimed_when_enabling_it() {
        assert_eq!(next_cloak_state(None, false), (true, true));
        assert_eq!(next_cloak_state(None, true), (false, false));

        let prior = HidHideState {
            version: STATE_VERSION,
            exe: "C:\\gyro4u.exe".to_string(),
            hidden_paths: vec!["HID\\A".to_string()],
            cloak_was_on: false,
            cloak_enabled_by_us: true,
        };
        assert_eq!(next_cloak_state(Some(&prior), false), (true, true));
        assert_eq!(next_cloak_state(Some(&prior), true), (true, false));
    }

    #[test]
    fn corrupt_state_is_rejected() {
        assert!(parse_state_json("not json").is_err());
        assert!(parse_state_json(r#"{"version":99,"hidden_paths":[]}"#).is_err());
        let state = parse_state_json(
            r#"{"version":1,"exe":"C:\\gyro4u.exe","hidden_paths":["HID\\A"],"cloak_was_on":true,"cloak_enabled_by_us":false}"#,
        )
        .expect("valid state");
        assert_eq!(state.hidden_paths, ["HID\\A"]);
    }

    #[test]
    fn cli_exit_codes_include_helpful_hints() {
        assert!(exit_code_hint(Some(2)).is_some_and(|hint| hint.contains("driver")));
        assert!(exit_code_hint(Some(5)).is_some_and(|hint| hint.contains("Configuration Client")));
        assert!(exit_code_hint(Some(1)).is_none());
    }

    #[test]
    fn normalized_hid_paths_become_instance_paths() {
        assert_eq!(
            instance_path_from_symbolic(
                r"\\?\HID#VID_054C&PID_0CE6#6&1bce44cb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
            )
            .as_deref(),
            Some("HID\\VID_054C&PID_0CE6\\6&1bce44cb&0&0000")
        );
    }

    #[test]
    fn target_key_changes_when_a_receiver_slot_changes() {
        let slot3 = info(
            "FXB9961001F79",
            r"\\?\HID#VID_28DE&PID_1302&MI_03#7&slot3&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        let slot4 = info(
            "FXB9961001F79",
            r"\\?\HID#VID_28DE&PID_1302&MI_04#7&slot4&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        assert_ne!(target_key(&slot3), target_key(&slot4));
    }
}
