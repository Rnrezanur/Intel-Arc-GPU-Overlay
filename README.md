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
- Settings for font, size, opacity, X/Y position, labels, and individual metrics. Settings save in `arc-overlay.ini`.
- Hotkeys: **Alt+R** toggles the HUD, **Alt+Z** opens settings, **Ctrl+Alt+Q** exits.
- CPU temperature support for AMD Ryzen and Intel CPUs through the bundled PawnIO sensor driver.

## How it works

```mermaid
flowchart LR
    Game[Focused game] -->|frame events| PM[Intel PresentMon service]
    PM -->|FPS and available GPU sensors| HUD[Rust overlay]
    Win[Windows APIs] -->|CPU load and RAM| HUD
    Pawn[PawnIO sensor driver] -->|CPU temperature| HUD
    Config[arc-overlay.ini and settings] -->|layout, position, font, opacity| HUD
```

The overlay reads frame and GPU telemetry from Intel PresentMon. If its service is missing, the app offers to download and install Intel's official package. That download is about 170 MB and requires an internet connection and administrator approval; Intel's installer may also install its capture app, which the overlay does not need you to open. The download is checked against a pinned SHA-256 and Intel's Authenticode signature.

CPU temperature uses the included PawnIO installer and sensor modules. Windows asks for administrator approval to install the signed driver. Other overlay features can run without it. See the third-party notices in [`third_party`](third_party/).

## Install and run

Download and run **Intel-GPU-Overlay-Setup** from [Releases](https://github.com/Rnrezanur/Intel-Arc-GPU-Overlay/releases). Setup requests administrator approval to install the app under Program Files and configure its elevated sign-in task. The overlay launches when setup finishes and, by default, starts automatically when you sign in without another UAC prompt. You can turn off automatic startup in the setup options. It adds a Start Menu shortcut and can optionally create a desktop shortcut. Uninstalling removes the task and elevation setting. The portable ZIP is also available on the Releases page; it does not configure automatic startup.

On first launch, the overlay may ask to install Intel PresentMon for FPS and GPU readings or PawnIO for CPU temperature. These are official/signed components, and Windows asks before installing the required drivers. See the notices installed alongside the app.

FPS is reported while a game is focused and PresentMon can observe it. Anti-cheat and unusual rendering paths may prevent FPS capture. Some GPUs and drivers do not expose every sensor, so unavailable readings appear as `--`.

## Customize

Open settings with **Alt+Z**. Choose horizontal or vertical layout, change font and font size, adjust background and text opacity independently, position the HUD with X/Y sliders, hide labels or status, and toggle metrics. Import `.ttf`, `.otf`, or `.ttc` font files to use them only in the overlay. Changes save automatically to `arc-overlay.ini`.

You can edit the INI while the app is closed. `x=-1` keeps the default upper-right position; `y` is the top coordinate; `opacity` and `text_opacity` range from `0` to `255`; `font_size` ranges from `10` to `24` pixels. `font_face` selects an installed font family. Use `layout=horizontal` or `layout=vertical`; metric and label settings use `true` or `false`.

## Build from source

Requirements: Rust stable and Windows x64.

```powershell
cargo build --release
```

The executable is created at `target/release/arc-overlay.exe`. See [`Cargo.toml`](Cargo.toml) and the third-party notices for dependencies and bundled sensor components.
