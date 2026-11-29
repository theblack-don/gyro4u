# Windows

Gyro4U builds and runs on Windows 10/11 x86_64 as a single executable. This is
an early preview: configuration, live input, HID settings, keyboard/mouse
remapping, and optional HidHide-based controller hiding are supported; virtual
gamepad output is not implemented yet.

## Current status

Works on Windows:

- Controller enumeration and the **Inputs** pages for DualSense, Steam
  Controller, 8BitDo Pro 3, Flydigi Apex 5 / Vader 5 Pro, and GameSir
  Tarantula Pro.
- Lightbar, player LEDs, microphone, trigger, rumble, and other HID settings.
- Gyro, right-stick, and Steam trackpad mouse movement.
- Button, D-pad, and stick bindings to keyboard keys, mouse buttons, and the
  scroll wheel, including layers and press timing.
- The daemon, profiles, hotplug (1 s polling), and the line-delimited JSON IPC
  protocol over a local named pipe.
- **Optional controller hiding through HidHide** when HidHide is installed
  separately. The daemon whitelists `gyro4u.exe`, hides the active supported
  physical controller from games and Steam, and leaves Gyro4U as the reader.
  HidHide is external software; Gyro4U does not bundle or install it.

Not available on Windows yet:

- **Native Nintendo Switch Pro Controller support.** The Linux evdev backend is
  not built on Windows; `057e:2009` can be enumerated for diagnostics but
  cannot be opened.
- **Virtual gamepad output.** A binding whose target is a gamepad button
  produces no output, including while the controller is hidden. Use
  keyboard/mouse targets or keep hiding off.
- **Touchpad gesture filter.** The Linux touchpad grab/filter is a no-op on
  Windows. Touchpad state is still visible in the GUI, but `GesturesOnly`
  touchpad mode does not emit filtered gestures.
- **USB raw haptics.** `usb_haptics` uses ALSA on Linux and has no Windows
  backend yet.
- **Noctalia theme.** The Noctalia/GTK/KDE color import is Linux-only; the
  built-in Default theme is used instead.
- **Systemd/service integration.** Start the daemon from the GUI or manually.

HidHide is optional and only needed for controller hiding. No other drivers,
ViGEmBus, or udev rules are required.

## Controller hiding with HidHide

HidHide is a small kernel filter driver that hides selected HID devices from
ordinary applications. Gyro4U uses its command-line client, `HidHideCLI.exe`;
it does not use ViGEm or create a virtual controller. Controller hiding is off
by default and only applies to the active supported controller.

### Install once

Close Steam and any game that uses the controller, then install HidHide from an
administrator PowerShell:

```powershell
winget install --id=Nefarius.HidHide -e
```

Reboot after installation. Gyro4U detects but never bundles, installs, or
updates the driver. The expected CLI path is:

```
%ProgramFiles%\Nefarius Software Solutions\HidHide\HidHideCLI.exe
```

Older layouts with an `x64` subdirectory are also detected.

### Enable hiding

1. Connect one supported controller. Stop Steam Input and close Steam so it
   does not hold the device.
2. Open **Settings → Controller hiding** and turn on **Hide active controller**.
3. Wait for the status to read **Hiding the active controller**.
4. Restart Steam and the game.

The daemon applies hiding in this order:

- Adds `gyro4u.exe` to the HidHide application whitelist so Gyro4U can still
  read the controller.
- Hides the active controller's HID child path. For XInput/XUSB devices it also
  hides the XUSB path and the USB base-container path.
- Enables the global HidHide cloak if it was off, and records that Gyro4U owns
  that change.

Only the active controller is hidden. When you switch controller families, the
old Gyro4U-owned paths are unhidden and the new target is hidden. Existing
manual HidHide entries are never claimed or removed. If the active controller
is already hidden by a manual configuration, Gyro4U refuses to enable hiding
and asks you to disable the manual entry first.

HidHide's **inverse application list** is not supported; Gyro4U reports it and
does not change it. Turn inverse mode off in HidHide Configuration Client
before enabling Controller hiding.

Close **HidHide Configuration Client** while Gyro4U is managing hiding. HidHide
allows only one process to open `\\.\HidHide`; the configuration client and
`HidHideCLI.exe` cannot both hold it. An exit code of 5 from the CLI usually
means the configuration client is still open.

### Game and Steam behavior

- Hiding takes effect for applications that open the device after the cloak is
  enabled. Restart Steam and the game after toggling hiding.
- With the controller hidden, Steam and games no longer see it; Gyro4U keeps
  reading it through the whitelist and sends remapped keyboard/mouse input.
- Gamepad-button bindings still produce no output on Windows. Do not rely on
  them while hiding is on.
- Anti-cheat software may treat synthetic `SendInput` events like any other
  automation. Check the game's rules before using remapping in competitive
  titles.
- If the game runs elevated, run Gyro4U as administrator as well. Windows
  blocks synthetic input from a lower-integrity process to an elevated window.
  This is not required for hiding itself.

### Status and restore

- **Status** in Settings shows whether HidHide is installed, whether hiding is
  enabled, whether the active controller is currently hidden, and the last
  error.
- **Restore now** unhides Gyro4U-owned paths, turns the cloak off only if
  Gyro4U turned it on, and disables automatic hiding.
- `gyro4u.exe --hidhide-status` prints the same status from a running daemon or
  from the local state file.
- `gyro4u.exe --restore-hidhide` disables automatic hiding and restores the
  saved paths. It works with or without a running daemon and is the recommended
  recovery step after a crash.
- If the daemon is not running, the Settings page reads
  `%APPDATA%\gyro4u\hidhide-state.json` and shows a pending restore.

Gyro4U writes its state file before hiding. If the process crashes or the
machine shuts down unexpectedly, the daemon restores that stale state on its
next start before controller discovery. Closing the daemon, firmware update
mode, controller disconnect, and Windows session end also trigger a best-effort
restore.

### Manual cleanup

If automatic restore cannot run, recover with the same tools HidHide provides:

```powershell
& "$env:ProgramFiles\Nefarius Software Solutions\HidHide\HidHideCLI.exe" --dev-list
& "$env:ProgramFiles\Nefarius Software Solutions\HidHide\HidHideCLI.exe" --dev-unhide "HID\VID_054C&PID_0CE6\..."
& "$env:ProgramFiles\Nefarius Software Solutions\HidHide\HidHideCLI.exe" --cloak-off
```

Or open **HidHide Configuration Client**, unhide the controller, and clear
**Enable device hiding**. Then delete `%APPDATA%\gyro4u\hidhide-state.json` only
if you are certain no Gyro4U hide is still active.

## Option A: download the CI artifact

1. Push a branch, or use an existing branch/PR, and open **Actions → Build** on
   GitHub.
2. Open the `windows-latest` job and download the
   `gyro4u-windows-x86_64` artifact.
3. Extract the downloaded zip (`gyro4u.exe` plus `README-WINDOWS.md`) and run
   `gyro4u.exe` from the extracted folder.

The executable is unsigned. If Windows SmartScreen shows a warning, choose
**More info → Run anyway**. The CI artifact uses the static C runtime, so it
does not need the Visual C++ Redistributable.

This preview still uses the console subsystem, so a console window appears
alongside the GUI. That is expected; it shows startup/daemon messages. Closing
the console stops the application.

## Option B: build from source

Requirements:

- Windows 10/11 x86_64.
- Rust stable with the MSVC toolchain
  (`rustup default stable-x86_64-pc-windows-msvc`).
- Visual Studio 2022 Build Tools with the **Desktop development with C++**
  workload and a Windows SDK.

Build and test from a Developer PowerShell or a normal terminal:

```powershell
cargo build --release
cargo test --release
```

Run the GUI:

```powershell
.\target\release\gyro4u.exe
```

List detected controllers without starting the GUI or daemon:

```powershell
.\target\release\gyro4u.exe --list-devices
```

The `--list-devices` output includes the transport, interface number, bus type,
usage page/usage, and HID path for each controller, which is useful when
reporting a detection problem.

## First run and configuration

- Settings and profiles live in `%APPDATA%\gyro4u`.
- A default profile is created for the connected controller family on first
  run.
- The daemon starts automatically by default. The GUI starts it with
  `CREATE_NO_WINDOW`, so its stdout/stderr are discarded. The GUI is a console
  executable for this preview, so launching it from Explorer opens a console
  window with its messages.
- The daemon is single-instance. It locks `%APPDATA%\gyro4u\gyro4u.lock` and
  listens on the named pipe `\\.\pipe\gyro4u-<username>`.
- Close Steam Input (or disable Steam's controller support for the device)
  before connecting. Steam and Gyro4U cannot both own the controller cleanly.

## Command-line usage

```powershell
gyro4u.exe                 # GUI
gyro4u.exe --daemon        # background daemon in the current console
gyro4u.exe --list-devices  # enumerate HID devices
gyro4u.exe --status        # controller + battery, needs a running daemon
gyro4u.exe --hidhide-status
gyro4u.exe --restore-hidhide
gyro4u.exe --list-profiles
gyro4u.exe --switch-profile Default
gyro4u.exe --reload-profile
```

The profile commands and `--status` require a compatible daemon. Start the
daemon from the GUI or run `gyro4u.exe --daemon` in a terminal. To see daemon
logs, run it manually in a terminal; the GUI-spawned daemon intentionally has
no console.

`--hidhide-status` queries a compatible daemon, or reads the local state file
when no daemon is running. `--restore-hidhide` disables automatic hiding and
restores Gyro4U-owned paths through a compatible daemon or standalone.

There is no Windows service wrapper yet. Stop the daemon from
**Settings → Daemon** in the GUI, or end the `gyro4u.exe` process from Task
Manager.

## Uninstall

1. Run `gyro4u.exe --restore-hidhide` while the executable is still available.
2. Stop the daemon and close the GUI.
3. Delete `gyro4u.exe` (or the extracted folder).
4. Delete `%APPDATA%\gyro4u` to remove settings, profiles, themes, and HidHide
   state.
5. Optionally uninstall HidHide from Windows Settings if you no longer need it.

The named pipe disappears when the daemon exits; the lock is released at the
same time. The lock file itself is removed with the config directory. Do not
delete `%APPDATA%\gyro4u` before restoring; the state file is what tells Gyro4U
which paths it hid.

## Troubleshooting

**The controller is not listed**

- Run `gyro4u.exe --list-devices` and check the `path`, `bus`, `interface`, and
  `usage` fields.
- Close Steam Input and any vendor utility that may have opened the device.
- For DualSense, try USB first. For 8BitDo, use USB-C in D mode. Flydigi devices
  need wired PC mode; the GameSir Tarantula Pro needs its 2.4 GHz dongle in
  XInput/PC mode. The Nintendo Switch Pro controller needs Linux with
  `hid-nintendo` in Switch Pro mode.
- A device may be present but skipped because its interface is not a supported
  controller interface; the skipped section of `--list-devices` shows why.

**Bluetooth vs USB**

- `bus: Bluetooth` or a `Bluetooth` transport means the controller is connected
  over Bluetooth. Windows can report interface number `0` for Bluetooth HID
  devices, so transport detection uses the HID bus type first.
- DualSense and Steam Controller work over USB and Bluetooth. 8BitDo Bluetooth
  DInput remains experimental. Flydigi and GameSir currently require their
  wired/dongle transports.

**Permissions**

- HID access normally works as a standard user; no driver installation or
  special security policy is needed.
- Windows blocks synthetic input from a lower-integrity process to an elevated
  window. If a game runs as administrator, run Gyro4U at the same elevation.
- If the controller is open by another application, close that application and
  reconnect it.

**Daemon logs**

- The GUI-spawned daemon has its output discarded. Run
  `gyro4u.exe --daemon` from a terminal to see connection, hotplug, profile, and
  remap messages.
- `gyro4u.exe --status` reports whether the daemon is reachable and what
  controller it sees.

**Double input or stuck keys**

- Enable **Settings → Controller hiding** to hide the active physical controller
  from Steam and games, or close Steam Input and avoid remapping buttons that the
  game still reads natively.
- A gamepad-button binding produces no output on Windows, including while the
  controller is hidden.
- If hiding was enabled, restart Steam and the game after changing the setting.
- Gyro4U releases all synthesized keyboard keys and mouse buttons when the
  controller disconnects, the output is reset, or the active profile changes.
  A crash can still leave a key held; release it manually or restart the
  application that received it.

**HidHide is not applied or the controller still appears in games**

- Confirm HidHide is installed and rebooted, then check
  **Settings → Controller hiding** or run `gyro4u.exe --hidhide-status`.
- Close **HidHide Configuration Client**; it holds `\\.\HidHide` while open.
- Restart Steam and the game after enabling hiding.
- If the controller was hidden manually before enabling Gyro4U hiding, disable
  the manual entry or turn off device hiding in HidHide Configuration Client
  first. Gyro4U does not claim or remove foreign hidden paths.
- If the daemon crashed, run `gyro4u.exe --restore-hidhide`, then reconnect the
  controller and enable hiding again.
- For an elevated game, run Gyro4U as administrator so `SendInput` reaches it.
