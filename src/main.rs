use std::env;

use crate::app::DS4UApp;

use self::ipc::IpcClient;

mod apex5;
mod app;
mod backend;
mod common;
mod controller;
mod daemon;
mod dualsense;
mod eightbitdo;
mod firmware;
mod firmware_controller;
mod gamesir;
mod gamesir_config;
mod gyro;
mod haptics_stream;
mod input_poller;
mod inputs;
mod ipc;
mod keycodes;
#[cfg(target_os = "linux")]
mod nintendo;
#[cfg(not(target_os = "linux"))]
#[path = "nintendo_stub.rs"]
mod nintendo;
mod platform;
mod profiles;
mod remap;
mod settings;
mod state;
mod steam_controller;
mod stick_mouse;
mod style;
mod theme;
mod trackpad_mouse;
mod transform;
mod ui;
mod util;

#[cfg(target_os = "linux")]
mod input_grab;
#[cfg(target_os = "linux")]
mod noctalia;
#[cfg(target_os = "linux")]
mod touchpad_filter;
#[cfg(target_os = "linux")]
mod uhid_dualsense;
#[cfg(target_os = "linux")]
mod uinput;
#[cfg(target_os = "linux")]
mod usb_haptics;
#[cfg(target_os = "linux")]
mod virtual_gamepad;
#[cfg(target_os = "linux")]
mod virtual_keyboard;
#[cfg(target_os = "linux")]
mod virtual_mouse;

#[cfg(target_os = "windows")]
fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

#[cfg(target_os = "windows")]
fn print_hidhide_status(status: &platform::hidhide::HidHideStatus, source: &str) {
    println!("source             {source}");
    println!("installed          {}", yes_no(status.installed));
    println!("enabled            {}", yes_no(status.enabled));
    println!("active             {}", yes_no(status.active));
    println!("pending restore    {}", yes_no(status.pending_restore));
    println!("cloak owned by us  {}", yes_no(status.cloak_owned));
    if status.inverse_mode {
        println!("inverse list       enabled (Gyro4U needs it off)");
    }
    if !status.hidden_paths.is_empty() {
        println!("hidden paths:");
        for path in &status.hidden_paths {
            println!("  {path}");
        }
    }
    if let Some(error) = &status.last_error {
        println!("last error         {error}");
    }
}

fn run_hidhide_status() {
    #[cfg(not(target_os = "windows"))]
    {
        println!("HidHide is only available on Windows.");
    }

    #[cfg(target_os = "windows")]
    {
        let addr = ipc::daemon_endpoint();
        if let Some(mut client) = IpcClient::try_connect(&addr) {
            match client.get_hidhide_status(true) {
                Ok(status) => {
                    print_hidhide_status(&status, "daemon");
                    return;
                }
                Err(error) => {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            }
        }
        if let ipc::DaemonCompatibility::Incompatible { detail } = ipc::probe_daemon(&addr) {
            eprintln!("warning: {detail}; showing local state");
        }
        let enabled = settings::SettingsManager::new().load().hidhide_enabled;
        let status = platform::hidhide::HidHideManager::new().refresh(enabled);
        print_hidhide_status(&status, "local state");
    }
}

fn run_restore_hidhide() {
    #[cfg(not(target_os = "windows"))]
    {
        println!("HidHide is only available on Windows; nothing to restore.");
    }

    #[cfg(target_os = "windows")]
    {
        let addr = ipc::daemon_endpoint();
        if let Some(mut client) = IpcClient::try_connect(&addr) {
            match client.set_hidhide_enabled(false) {
                Ok(()) => {
                    println!("Controller hiding disabled and restored via the daemon.");
                    return;
                }
                Err(error) => {
                    eprintln!("error: daemon restore failed: {error}");
                    std::process::exit(1);
                }
            }
        }

        let manager = settings::SettingsManager::new();
        let mut settings = manager.load();
        settings.hidhide_enabled = false;
        manager.save(&settings);
        match platform::hidhide::HidHideManager::new().restore() {
            Ok(()) => {
                println!("Controller hiding disabled and restored from local state.");
            }
            Err(error) => {
                eprintln!("error: {error}");
                eprintln!(
                    "If state is corrupt or the driver is unavailable, open HidHide Configuration \
                     Client and unhide the controller manually."
                );
                std::process::exit(1);
            }
        }
    }
}

fn main() -> Result<(), eframe::Error> {
    common::ensure_config_migrated();

    let args: Vec<String> = env::args().collect();

    if args.iter().any(|a| a == "--daemon") {
        daemon::run_daemon();
        return Ok(());
    }

    if args.iter().any(|a| a == "--list-devices") {
        match hidapi::HidApi::new() {
            Ok(api) => {
                let preference = settings::SettingsManager::new()
                    .load()
                    .controller_preference;
                print!("{}", controller::format_device_report(&api, preference));
            }
            Err(e) => {
                eprintln!("error: cannot initialize HID API: {}", e);
                std::process::exit(1);
            }
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--hidhide-status") {
        run_hidhide_status();
        return Ok(());
    }

    if args.iter().any(|a| a == "--restore-hidhide") {
        run_restore_hidhide();
        return Ok(());
    }

    if args.len() >= 2 {
        let addr = ipc::daemon_endpoint();
        let mut client = match IpcClient::try_connect(&addr) {
            Some(c) => c,
            None => {
                match ipc::probe_daemon(&addr) {
                    ipc::DaemonCompatibility::Incompatible { detail } => eprintln!(
                        "gyro4u daemon is incompatible: {}. Stop it and restart the daemon.",
                        detail
                    ),
                    _ => eprintln!("gyro4u daemon is not running"),
                }
                std::process::exit(1);
            }
        };

        match args[1].as_str() {
            "--list-profiles" => {
                match client.list_profiles() {
                    Ok(list) => {
                        for name in list {
                            println!("{}", name);
                        }
                    }
                    Err(e) => {
                        eprintln!("error: {}", e);
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--switch-profile" => {
                let name = args.get(2).map(|s| s.as_str()).unwrap_or_else(|| {
                    eprintln!("usage: gyro4u --switch-profile <name>");
                    std::process::exit(1);
                });
                match client.switch_profile(name) {
                    Ok(_) => println!("switched to profile '{}'", name),
                    Err(e) => {
                        eprintln!("error: {}", e);
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--reload-profile" => {
                match client.reload_profile() {
                    Ok(_) => println!("profile reloaded"),
                    Err(e) => {
                        eprintln!("error: {}", e);
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            "--status" => {
                match client.get_controller_info() {
                    Ok(Some((serial, pid, is_bt, kind, transport))) => println!(
                        "connected  serial={}  pid={:#06x}  {}  {}  {}",
                        serial,
                        pid,
                        kind.label(),
                        if is_bt { "bluetooth" } else { "usb" },
                        transport
                    ),
                    Ok(None) => println!("no device"),
                    Err(e) => {
                        eprintln!("error: {}", e);
                        std::process::exit(1);
                    }
                }
                if let Ok(b) = client.get_battery() {
                    println!("battery    {:?}", b)
                }
                return Ok(());
            }
            _ => {}
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([1000.0, 700.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Gyro4U",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(DS4UApp::new()))
        }),
    )
}
