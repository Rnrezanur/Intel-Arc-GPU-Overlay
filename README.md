# Intel GPU Overlay

A lightweight Windows performance HUD written in Rust for Intel Arc and integrated Intel graphics. It displays FPS, CPU and GPU metrics, and VRAM in a customizable horizontal or vertical overlay.

## Screenshots

| Horizontal HUD | Vertical HUD |
| --- | --- |
| ![Horizontal HUD example](docs/images/hud-horizontal.png) | ![Vertical HUD example](docs/images/hud-vertical.png) |

## Features

- FPS, 1% low, frame time, CPU/GPU load, CPU/GPU temperatures and power, clock, fan speed, VRAM, and system RAM. Available metrics depend on the CPU, GPU, and driver.
- Horizontal and vertical HUD layouts, independently adjustable background and text opacity, and font size.
- Choose installed fonts or import `.ttf`, `.otf`, and `.ttc` files for the overlay.
- Settings for font, size, opacity, X/Y position, labels, auto-updates, and individual metrics. Settings save in `arc-overlay.ini`.
- Automatic GitHub Releases update checks with one-click install and automatic restart (supports both installer and portable ZIP modes).
- Hotkeys: **Alt+R** toggles the HUD, **Alt+Z** opens settings, **Ctrl+Alt+Q** exits.
- Zero third-party software required: FPS via built-in Windows ETW, Intel GPU sensors directly from the Intel graphics driver (`ControlLib.dll` + DXGI/D3DKMT), CPU power via built-in Windows EMI, and CPU temperature via built-in Windows ACPI thermal zones (with optional PawnIO fallback on desktop boards without ACPI thermal zones).

## How it works

```mermaid
flowchart LR
    Game[Focused game] -->|Windows ETW Present events| HUD[Rust overlay]
    Driver[Intel GPU driver ControlLib.dll + D3DKMT] -->|GPU usage, temp, clock, power, fan, VRAM| HUD
    Win[Windows native APIs + EMI + ACPI] -->|CPU load, power, temp, RAM| HUD
    Config[arc-overlay.ini and settings] -->|layout, position, font, opacity, auto-update| HUD
```

The overlay uses built-in Windows APIs and your existing Intel graphics driver — no Intel PresentMon download or third-party monitoring software is required:

- **FPS, 1% low, frame time:** Captured directly via built-in Windows ETW (`Microsoft-Windows-DXGI` and `Microsoft-Windows-DxgKrnl`).
- **Intel GPU sensors:** Read directly from Intel's Graphics Control Library (`ControlLib.dll`), which is already installed with your Intel Arc / Iris / UHD graphics driver, plus native Windows DXGI/D3DKMT for dedicated VRAM.
- **CPU usage, power, temp, and RAM:** Read natively via Windows `GetSystemTimes`, `GlobalMemoryStatusEx`, Windows Energy Metering Interface (EMI), and Windows ACPI thermal zones. On desktop motherboards that do not expose Windows ACPI thermal zones, the overlay can also read desktop CPU temperature if PawnIO is already installed.

## Install and run

Download and run **Intel-GPU-Overlay-Setup** from [Releases](https://github.com/Rnrezanur/Intel-Arc-GPU-Overlay/releases). Setup requests administrator approval to install the app under Program Files and configure its elevated sign-in task. The overlay launches when setup finishes and, by default, starts automatically when you sign in without another UAC prompt. You can turn off automatic startup in the setup options. It adds a Start Menu shortcut and can optionally create a desktop shortcut. Uninstalling removes the task and elevation setting. The portable ZIP is also available on the Releases page; it does not configure automatic startup.

No third-party services or external downloads are needed on first launch. Running elevated (configured automatically by Setup) enables native Windows ETW FPS capture.

FPS is reported while a game is focused and emitting Windows DXGI/DxgKrnl present events. Some GPUs, motherboards, and drivers do not expose every sensor, so unavailable readings appear as `--`.

## Customize

Open settings with **Alt+Z**. Choose horizontal or vertical layout, change font and font size, adjust background and text opacity independently, position the HUD with X/Y sliders, hide labels or status, toggle metrics, and manage automatic or manual updates. Import `.ttf`, `.otf`, or `.ttc` font files to use them only in the overlay. Changes save automatically to `arc-overlay.ini`.

You can edit the INI while the app is closed. `x=-1` keeps the default upper-right position; `y` is the top coordinate; `opacity` and `text_opacity` range from `0` to `255`; `font_size` ranges from `10` to `24` pixels. `font_face` selects an installed font family. Use `layout=horizontal` or `layout=vertical`; metric and label settings use `true` or `false`.

## Build from source

Requirements: Rust stable and Windows x64.

```powershell
cargo build --release
```

The executable is created at `target/release/arc-overlay.exe`. See [`Cargo.toml`](Cargo.toml) and the third-party notices for dependencies and bundled sensor components.
