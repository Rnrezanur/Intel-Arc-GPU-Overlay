#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cpu_temp;
mod fps_etw;
mod intel_gpu;
mod native_cpu;
mod updater;

use libloading::Library;
use std::{cell::RefCell, ffi::c_void, mem::zeroed, ptr::null_mut, time::Instant};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::{
        AddFontResourceExW, BeginPaint, CreateCompatibleDC, CreateDIBSection, CreateFontW,
        CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, FillRect, GdiFlush, GetDC,
        GetTextExtentPoint32W, GetTextMetricsW, InvalidateRect, ReleaseDC, SelectObject,
        SetBkMode, SetTextColor, TextOutW, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO,
        BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, FR_PRIVATE, HBITMAP, HDC, HFONT,
        LOGFONTW, PAINTSTRUCT, TEXTMETRICW, TRANSPARENT,
    },
    System::{LibraryLoader::GetModuleHandleW, Threading::{GetCurrentProcessId, GetSystemTimes}},
    UI::Controls::Dialogs::{ChooseFontW, GetOpenFileNameW, CHOOSEFONTW, OPENFILENAMEW, CF_INITTOLOGFONTSTRUCT, CF_NOSIZESEL, CF_NOSTYLESEL, CF_SCREENFONTS, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST},
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetMessageW, GetSystemMetrics,
        GetWindowThreadProcessId, IsWindowVisible, LoadCursorW, PostQuitMessage, RegisterClassW,
        SetLayeredWindowAttributes, SetTimer, ShowWindow, TranslateMessage, UpdateLayeredWindow,
        CS_HREDRAW, CS_VREDRAW, IDC_ARROW, LWA_ALPHA, MSG, SM_CXSCREEN, SM_CYSCREEN,
        SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_CLOSE, WM_DESTROY, WM_HOTKEY,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_TIMER, WNDCLASSW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    },
    UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL},
};

const HOTKEY_ID: i32 = 1;
const QUIT_HOTKEY_ID: i32 = 2;
const SETTINGS_HOTKEY_ID: i32 = 3;
const TIMER_ID: usize = 1;
const WM_APP_UPDATE_READY: u32 = 0x8001;
const UPDATE_CHECK_INTERVAL_SECS: u64 = 6 * 60 * 60;
const SETTINGS_WIDTH: i32 = 560;
const SETTINGS_HEIGHT: i32 = 800;
const INTEL_BLUE: u32 = 0x00C57100; // COLORREF for #0071C5

#[derive(Clone, Copy, Default)]
struct Metrics {
    fps: Option<f64>, low_fps: Option<f64>, frame_time: Option<f64>, cpu: Option<f64>, cpu_temp: Option<f64>, cpu_power: Option<f64>,
    gpu: Option<f64>, temp: Option<f64>, gpu_clock: Option<f64>, gpu_power: Option<f64>,
    fan: Option<f64>, vram_used: Option<f64>, vram_total: Option<f64>, ram: Option<f64>,
}

#[derive(Clone, Copy)]
struct OverlayConfig { x: i32, y: i32, opacity: u8, text_opacity: u8, font_size: u8, font_face: [u16; 32], horizontal: bool, labels: bool, title: bool, status: bool, auto_update: bool, fps: bool, low_fps: bool, frame_time: bool, cpu: bool, cpu_temp: bool, cpu_power: bool, gpu: bool, temp: bool, clock: bool, power: bool, fan: bool, vram: bool, ram: bool }
impl Default for OverlayConfig {
    fn default() -> Self {
        let mut font_face = [0; 32];
        for (slot, unit) in font_face.iter_mut().zip("Segoe UI".encode_utf16()) { *slot = unit; }
        Self { x: -1, y: 34, opacity: 220, text_opacity: 255, font_size: 14, font_face, horizontal: true, labels: true, title: false, status: false, auto_update: true, fps: true, low_fps: false, frame_time: false, cpu: true, cpu_temp: true, cpu_power: true, gpu: true, temp: true, clock: false, power: false, fan: false, vram: true, ram: false }
    }
}
impl OverlayConfig {
    fn load() -> Self {
        let mut config = Self::default();
        let beside_exe = std::env::current_exe().ok().map(|p| p.with_file_name("arc-overlay.ini"));
        let contents = beside_exe.and_then(|p| std::fs::read_to_string(p).ok())
            .or_else(|| std::fs::read_to_string("arc-overlay.ini").ok());
        if let Some(contents) = contents {
            for line in contents.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(';')) {
                if let Some((key, value)) = line.split_once('=') {
                    let key = key.trim().to_ascii_lowercase(); let value = value.trim();
                    match key.as_str() {
                        "x" => if let Ok(v) = value.parse() { config.x = v; },
                        "y" => if let Ok(v) = value.parse() { config.y = v; },
                        "opacity" => if let Ok(v) = value.parse::<u8>() { config.opacity = v; },
                        "text_opacity" => if let Ok(v) = value.parse::<u8>() { config.text_opacity = v; },
                        "font_size" => if let Ok(v) = value.parse::<u8>() { config.font_size = v.clamp(10, 24); },
                        "font_face" => config.font_face = face_name_to_wide(value),
                        "layout" => config.horizontal = !value.eq_ignore_ascii_case("vertical"),
                        "labels" => config.labels = value.eq_ignore_ascii_case("true"),
                        "title" => config.title = value.eq_ignore_ascii_case("true"),
                        "status" => config.status = value.eq_ignore_ascii_case("true"),
                        "auto_update" => config.auto_update = value.eq_ignore_ascii_case("true"),
                        "fps" => config.fps = value.eq_ignore_ascii_case("true"),
                        "low_fps" => config.low_fps = value.eq_ignore_ascii_case("true"),
                        "frame_time" => config.frame_time = value.eq_ignore_ascii_case("true"),
                        "cpu" => config.cpu = value.eq_ignore_ascii_case("true"),
                        "cpu_temp" => config.cpu_temp = value.eq_ignore_ascii_case("true"),
                        "cpu_power" => config.cpu_power = value.eq_ignore_ascii_case("true"),
                        "gpu" => config.gpu = value.eq_ignore_ascii_case("true"),
                        "temp" => config.temp = value.eq_ignore_ascii_case("true"),
                        "clock" => config.clock = value.eq_ignore_ascii_case("true"),
                        "power" => config.power = value.eq_ignore_ascii_case("true"),
                        "fan" => config.fan = value.eq_ignore_ascii_case("true"),
                        "vram" => config.vram = value.eq_ignore_ascii_case("true"),
                        "ram" => config.ram = value.eq_ignore_ascii_case("true"),
                        _ => (),
                    }
                }
            }
        }
        config
    }

    fn save(self) {
        let path = std::env::current_exe().ok().map(|p| p.with_file_name("arc-overlay.ini"))
            .unwrap_or_else(|| std::path::PathBuf::from("arc-overlay.ini"));
        let contents = format!("x={}\ny={}\nopacity={}\ntext_opacity={}\nfont_size={}\nfont_face={}\nlayout={}\nlabels={}\ntitle={}\nstatus={}\nauto_update={}\nfps={}\nlow_fps={}\nframe_time={}\ncpu={}\ncpu_temp={}\ncpu_power={}\ngpu={}\ntemp={}\nclock={}\npower={}\nfan={}\nvram={}\nram={}\n",
            self.x, self.y, self.opacity, self.text_opacity, self.font_size, face_wide_to_string(&self.font_face), if self.horizontal { "horizontal" } else { "vertical" }, self.labels, self.title, self.status, self.auto_update,
            self.fps, self.low_fps, self.frame_time, self.cpu, self.cpu_temp, self.cpu_power, self.gpu, self.temp, self.clock, self.power, self.fan, self.vram, self.ram);
        let _ = std::fs::write(path, contents);
    }
}

fn face_name_to_wide(name: &str) -> [u16; 32] {
    let mut face = [0; 32];
    for (slot, unit) in face.iter_mut().take(31).zip(name.encode_utf16()) { *slot = unit; }
    face
}

fn face_wide_to_string(face: &[u16; 32]) -> String {
    let len = face.iter().position(|unit| *unit == 0).unwrap_or(face.len());
    String::from_utf16_lossy(&face[..len])
}

struct AppState {
    metrics: Metrics,
    status: String,
    fps_tracker: Option<fps_etw::FpsTracker>,
    fps_error: Option<String>,
    intel_gpu: Option<intel_gpu::IntelGpu>,
    native_cpu: Option<native_cpu::NativeCpu>,
    cpu_last: Option<(u64, u64)>,
    config: OverlayConfig,
    cpu_sensor: Option<cpu_temp::CpuTemp>,
    cpu_sensor_retry_ticks: u8,
    updater: updater::Updater,
    last_update_check: Option<Instant>,
    prompted_update_version: Option<String>,
    update_prompt_pending: bool,
    overlay_hwnd: HWND,
    settings_hwnd: HWND,
    last_overlay_size: (i32, i32),
    opacity_dragging: bool,
    text_opacity_dragging: bool,
    font_dragging: bool,
    position_drag_axis: u8,
}
impl Default for AppState {
    fn default() -> Self {
        Self {
            metrics: Metrics::default(),
            status: "Waiting for game frames…".into(),
            fps_tracker: None,
            fps_error: None,
            intel_gpu: None,
            native_cpu: None,
            cpu_last: None,
            config: OverlayConfig::load(),
            cpu_sensor: None,
            cpu_sensor_retry_ticks: 0,
            updater: updater::Updater::new(),
            last_update_check: None,
            prompted_update_version: None,
            update_prompt_pending: false,
            overlay_hwnd: null_mut(),
            settings_hwnd: null_mut(),
            last_overlay_size: (320, 36),
            opacity_dragging: false,
            text_opacity_dragging: false,
            font_dragging: false,
            position_drag_axis: 0,
        }
    }
}
thread_local! { static STATE: RefCell<AppState> = RefCell::new(AppState::default()); }

fn enable_dpi_awareness() {
    unsafe {
        if let Ok(user32) = Library::new("user32.dll") {
            type SetDpiCtx = unsafe extern "system" fn(*mut c_void) -> i32;
            if let Ok(func) = user32.get::<SetDpiCtx>(b"SetProcessDpiAwarenessContext\0") {
                let per_monitor_v2 = -4isize as *mut c_void;
                let _ = func(per_monitor_v2);
            }
        }
    }
}

fn main() {
    if std::env::args().any(|arg| arg == "--diagnostics") {
        println!("Intel GPU Overlay v{}", updater::CURRENT_VERSION);
        unsafe {
            match intel_gpu::IntelGpu::open() {
                Some(mut gpu) => {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let s = gpu.sample();
                    println!(
                        "Intel GPU (native IGCL/D3DKMT): igcl={}, vram={}, usage={:?}, temp={:?}, clock={:?}, power={:?}, fan={:?}, vram_used={:?}, vram_total={:?}",
                        gpu.is_igcl_connected(),
                        gpu.is_vram_connected(),
                        s.usage,
                        s.temp,
                        s.clock_mhz,
                        s.power_w,
                        s.fan_rpm,
                        s.vram_used,
                        s.vram_total
                    );
                }
                None => println!("Intel GPU (native IGCL/D3DKMT): not available"),
            }
            match fps_etw::FpsTracker::start() {
                Ok(_etw) => println!("Windows ETW FPS capture: ready"),
                Err(err) => println!("Windows ETW FPS capture: {err}"),
            }
            let mut ncpu = native_cpu::NativeCpu::open();
            std::thread::sleep(std::time::Duration::from_millis(250));
            println!(
                "Windows Native CPU: emi_power={} ({:?} W), acpi_temp={} ({:?} C)",
                ncpu.has_emi_power(),
                ncpu.sample_power(),
                ncpu.has_acpi_temp(),
                ncpu.sample_temp()
            );
            match cpu_temp::CpuTemp::open() {
                Ok(mut sensor) => {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    println!(
                        "Optional PawnIO CPU sensor: connected (temp={:?}, power={:?})",
                        sensor.sample(),
                        sensor.sample_power()
                    );
                }
                Err(error) => println!("Optional PawnIO CPU sensor: {error}"),
            }
        }
        return;
    }
    enable_dpi_awareness();
    load_private_fonts();
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class_name: Vec<u16> = "ArcOverlayWindow\0".encode_utf16().collect();
        let wc = WNDCLASSW { style: CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(window_proc), hInstance: instance, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class_name.as_ptr(), ..zeroed() };
        RegisterClassW(&wc);
        let settings_class: Vec<u16> = "ArcOverlaySettingsWindow\0".encode_utf16().collect();
        let swc = WNDCLASSW { style: CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(settings_window_proc), hInstance: instance, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: settings_class.as_ptr(), ..zeroed() };
        RegisterClassW(&swc);
        let config = OverlayConfig::load();
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class_name.as_ptr(), class_name.as_ptr(), WS_POPUP, 0, config.y, 1, 1, null_mut(), null_mut(), instance, null_mut());
        if hwnd.is_null() { return; }
        let settings_x = ((GetSystemMetrics(SM_CXSCREEN) - SETTINGS_WIDTH) / 2).max(0);
        let settings_y = ((GetSystemMetrics(SM_CYSCREEN) - SETTINGS_HEIGHT) / 2).max(0);
        let settings_hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW, settings_class.as_ptr(), settings_class.as_ptr(), WS_POPUP, settings_x, settings_y, SETTINGS_WIDTH, SETTINGS_HEIGHT, hwnd, null_mut(), instance, null_mut());
        if settings_hwnd.is_null() { DestroyWindow(hwnd); return; }
        SetLayeredWindowAttributes(settings_hwnd, 0, 248, LWA_ALPHA);
        RegisterHotKey(hwnd, HOTKEY_ID, MOD_ALT, 0x52);
        RegisterHotKey(hwnd, QUIT_HOTKEY_ID, MOD_ALT | MOD_CONTROL, 0x51);
        RegisterHotKey(hwnd, SETTINGS_HOTKEY_ID, MOD_ALT, 0x5A);
        SetTimer(hwnd, TIMER_ID, 1000, None);
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.overlay_hwnd = hwnd;
            s.settings_hwnd = settings_hwnd;
            s.intel_gpu = intel_gpu::IntelGpu::open();
            s.native_cpu = Some(native_cpu::NativeCpu::open());
            match fps_etw::FpsTracker::start() {
                Ok(tracker) => s.fps_tracker = Some(tracker),
                Err(err) => {
                    s.status = err.clone();
                    s.fps_error = Some(err);
                }
            }
            // Optional fallback for desktop CPU temperature when Windows ACPI exposes no zone.
            if let Ok(sensor) = cpu_temp::CpuTemp::open() {
                s.cpu_sensor = Some(sensor);
            }
        });
        render_overlay();
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let auto_update = STATE.with(|s| {
            let mut s = s.borrow_mut();
            if s.config.auto_update {
                s.last_update_check = Some(Instant::now());
                Some(s.updater.clone())
            } else {
                None
            }
        });
        if let Some(updater) = auto_update {
            updater.check_async(hwnd as usize, WM_APP_UPDATE_READY, false, 4);
        }
        let mut msg: MSG = zeroed();
        loop {
            let result = GetMessageW(&mut msg, null_mut(), 0, 0);
            if result <= 0 { break; }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UnregisterHotKey(hwnd, HOTKEY_ID);
        UnregisterHotKey(hwnd, QUIT_HOTKEY_ID);
        UnregisterHotKey(hwnd, SETTINGS_HOTKEY_ID);
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            drop(s.fps_tracker.take());
            drop(s.intel_gpu.take());
            drop(s.native_cpu.take());
            drop(s.cpu_sensor.take());
        });
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY if wparam == HOTKEY_ID as usize => {
            if IsWindowVisible(hwnd) != 0 {
                ShowWindow(hwnd, SW_HIDE);
            } else {
                render_overlay();
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            0
        }
        WM_HOTKEY if wparam == SETTINGS_HOTKEY_ID as usize => {
            let settings = STATE.with(|s| s.borrow().settings_hwnd);
            if !settings.is_null() {
                if IsWindowVisible(settings) != 0 { ShowWindow(settings, SW_HIDE); }
                else { InvalidateRect(settings, null_mut(), 1); ShowWindow(settings, SW_SHOW); }
            }
            0
        }
        WM_HOTKEY if wparam == QUIT_HOTKEY_ID as usize => { DestroyWindow(hwnd); 0 }
        WM_APP_UPDATE_READY => {
            let manual = wparam != 0;
            let settings = STATE.with(|s| s.borrow().settings_hwnd);
            if !settings.is_null() { InvalidateRect(settings, null_mut(), 1); }
            let status = STATE.with(|s| s.borrow().updater.status());
            if let updater::UpdateStatus::Available(info) = status {
                let should_prompt = STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    if manual {
                        s.prompted_update_version = Some(info.version.clone());
                        s.update_prompt_pending = false;
                        true
                    } else if s.prompted_update_version.as_deref() == Some(info.version.as_str()) {
                        false
                    } else if s.metrics.fps.is_none() {
                        s.prompted_update_version = Some(info.version.clone());
                        s.update_prompt_pending = false;
                        true
                    } else {
                        s.update_prompt_pending = true;
                        false
                    }
                });
                if should_prompt {
                    prompt_and_install_update(hwnd, &info);
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER_ID => {
            let fg = GetForegroundWindow();
            let mut pid = 0;
            if !fg.is_null() { GetWindowThreadProcessId(fg, &mut pid); }
            let self_pid = GetCurrentProcessId();
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                let mut metrics = Metrics::default();

                // 1. Native Windows ETW FPS / 1% Low / Frame Time.
                if let Some(tracker) = s.fps_tracker.as_ref() {
                    if pid != 0 && pid != self_pid {
                        tracker.set_target_pid(pid);
                    }
                    let fps = tracker.sample();
                    metrics.fps = fps.fps;
                    metrics.low_fps = fps.low_fps;
                    metrics.frame_time = fps.frame_time_ms;
                    s.status = if metrics.fps.is_some() {
                        "Tracking focused game".into()
                    } else {
                        "Waiting for game frames…".into()
                    };
                } else if let Some(err) = s.fps_error.as_ref() {
                    s.status = err.clone();
                }

                // 2. Native Intel GPU driver telemetry (ControlLib.dll + DXGI/D3DKMT).
                if let Some(gpu) = s.intel_gpu.as_mut() {
                    let g = gpu.sample();
                    metrics.gpu = g.usage;
                    metrics.temp = g.temp;
                    metrics.gpu_clock = g.clock_mhz;
                    metrics.gpu_power = g.power_w;
                    metrics.fan = g.fan_rpm;
                    metrics.vram_used = g.vram_used;
                    metrics.vram_total = g.vram_total;
                }

                // 3. Native Windows CPU sensors (EMI power + ACPI thermal zone), with optional PawnIO fallback.
                if let Some(ncpu) = s.native_cpu.as_mut() {
                    metrics.cpu_power = ncpu.sample_power();
                    metrics.cpu_temp = ncpu.sample_temp();
                }
                if metrics.cpu_temp.is_none() && s.cpu_sensor.is_none() {
                    s.cpu_sensor_retry_ticks = s.cpu_sensor_retry_ticks.saturating_add(1);
                    if s.cpu_sensor_retry_ticks >= 5 {
                        s.cpu_sensor_retry_ticks = 0;
                        if let Ok(sensor) = cpu_temp::CpuTemp::open() {
                            s.cpu_sensor = Some(sensor);
                        }
                    }
                }
                if let Some(sensor) = s.cpu_sensor.as_mut() {
                    if metrics.cpu_temp.is_none() {
                        metrics.cpu_temp = sensor.sample();
                    }
                    if metrics.cpu_power.is_none() {
                        metrics.cpu_power = sensor.sample_power();
                    }
                }

                // 4. Native Windows CPU usage and system RAM.
                metrics.cpu = cpu_usage(&mut s.cpu_last);
                metrics.ram = ram_usage();
                s.metrics = metrics;
            });
            // Periodic background update check and deferred prompt once out of a fullscreen game.
            let periodic_updater = STATE.with(|s| {
                let mut s = s.borrow_mut();
                if s.config.auto_update
                    && s.last_update_check.is_none_or(|t| t.elapsed().as_secs() >= UPDATE_CHECK_INTERVAL_SECS)
                {
                    s.last_update_check = Some(Instant::now());
                    Some(s.updater.clone())
                } else {
                    None
                }
            });
            if let Some(updater) = periodic_updater {
                updater.check_async(hwnd as usize, WM_APP_UPDATE_READY, false, 0);
            }
            let pending_update = STATE.with(|s| {
                let mut s = s.borrow_mut();
                if s.update_prompt_pending && s.metrics.fps.is_none() {
                    if let updater::UpdateStatus::Available(info) = s.updater.status() {
                        s.update_prompt_pending = false;
                        s.prompted_update_version = Some(info.version.clone());
                        return Some(info);
                    }
                    s.update_prompt_pending = false;
                }
                None
            });
            if let Some(info) = pending_update {
                prompt_and_install_update(hwnd, &info);
            }
            if IsWindowVisible(hwnd) != 0 {
                render_overlay();
            }
            0
        }
        WM_DESTROY => { PostQuitMessage(0); 0 }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

struct MetricItem {
    label: &'static str,
    value: String,
    template: &'static str,
}

fn visible_metrics(config: OverlayConfig) -> Vec<MetricItem> {
    let state = STATE.with(|s| s.borrow().metrics);
    let vram_val = state.vram_used.map(|v| {
        const BYTES_PER_GB: f64 = 1024.0 * 1024.0 * 1024.0;
        match state.vram_total.filter(|total| *total > 0.0) {
            Some(total) => format!("{:.1} / {:.1} GB", v / BYTES_PER_GB, total / BYTES_PER_GB),
            None => format!("{:.1} GB", v / BYTES_PER_GB),
        }
    }).unwrap_or_else(|| "--".into());
    let all = [
        (config.fps, "FPS", state.fps.map(|v| format!("{v:.0}")).unwrap_or_else(|| "--".into()), "000"),
        (config.low_fps, "1% LOW", state.low_fps.map(|v| format!("{v:.0}")).unwrap_or_else(|| "--".into()), "000"),
        (config.frame_time, "FRAME TIME", state.frame_time.map(|v| format!("{v:.1} ms")).unwrap_or_else(|| "--".into()), "00.0 ms"),
        (config.cpu, "CPU", state.cpu.map(|v| format!("{v:.0}%")).unwrap_or_else(|| "--".into()), "00%"),
        (config.cpu_temp, "CPU TEMP", state.cpu_temp.map(|v| format!("{v:.0}°C")).unwrap_or_else(|| "--".into()), "00°C"),
        (config.cpu_power, "CPU POWER", state.cpu_power.map(|v| format!("{v:.0} W")).unwrap_or_else(|| "--".into()), "000 W"),
        (config.gpu, "GPU", state.gpu.map(|v| format!("{v:.0}%")).unwrap_or_else(|| "--".into()), "00%"),
        (config.temp, "GPU TEMP", state.temp.map(|v| format!("{v:.0}°C")).unwrap_or_else(|| "--".into()), "00°C"),
        (config.clock, "GPU CLOCK", state.gpu_clock.map(|v| format!("{v:.0} MHz")).unwrap_or_else(|| "--".into()), "0000 MHz"),
        (config.power, "GPU POWER", state.gpu_power.map(|v| format!("{v:.0} W")).unwrap_or_else(|| "--".into()), "000 W"),
        (config.fan, "GPU FAN", state.fan.map(|v| format!("{v:.0} RPM")).unwrap_or_else(|| "--".into()), "0000 RPM"),
        (config.vram, "VRAM", vram_val, "0.0 / 00.0 GB"),
        (config.ram, "RAM", state.ram.map(|v| format!("{v:.0}%")).unwrap_or_else(|| "--".into()), "00%"),
    ];
    all.into_iter()
        .filter_map(|(show, label, value, template)| show.then_some(MetricItem { label, value, template }))
        .collect()
}

fn overlay_size() -> (i32, i32) {
    STATE.with(|s| s.borrow().last_overlay_size)
}

fn apply_overlay_config(save: bool) {
    let (config, settings) = STATE.with(|s| { let s = s.borrow(); (s.config, s.settings_hwnd) });
    if save { config.save(); }
    unsafe {
        render_overlay();
        if !settings.is_null() { InvalidateRect(settings, null_mut(), 1); }
    }
}

fn update_config(change: impl FnOnce(&mut OverlayConfig)) {
    STATE.with(|s| change(&mut s.borrow_mut().config));
    apply_overlay_config(true);
}

fn toggle_metric(config: &mut OverlayConfig, index: usize) {
    let field = match index { 0 => &mut config.fps, 1 => &mut config.low_fps, 2 => &mut config.frame_time, 3 => &mut config.cpu,
        4 => &mut config.cpu_temp, 5 => &mut config.cpu_power, 6 => &mut config.gpu, 7 => &mut config.temp,
        8 => &mut config.clock, 9 => &mut config.power, 10 => &mut config.fan, 11 => &mut config.vram, _ => &mut config.ram };
    *field = !*field;
}

fn opacity_at(x: i32) -> u8 { ((x.clamp(36, 524) - 36) * 255 / 488) as u8 }
fn font_size_at(x: i32) -> u8 { (10 + (x.clamp(36, 524) - 36) * 14 / 488) as u8 }

fn position_at(x: i32, max: i32) -> i32 {
    if max <= 0 { 0 } else { (x.clamp(64, 456) - 64) * max / 392 }
}

fn position_slider_x(value: i32, max: i32) -> i32 {
    if max <= 0 { 64 } else { 64 + value.clamp(0, max) * 392 / max }
}

fn set_position_from_slider(axis: u8, slider_x: i32) {
    let (width, height) = overlay_size();
    let max_x = (unsafe { GetSystemMetrics(SM_CXSCREEN) } - width).max(0);
    let max_y = (unsafe { GetSystemMetrics(SM_CYSCREEN) } - height).max(-2);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if axis == 1 { s.config.x = position_at(slider_x, max_x); }
        else if axis == 2 { s.config.y = position_at(slider_x, max_y + 2) - 2; }
    });
    apply_overlay_config(false);
}

const METRICS_TOP: i32 = 498;
const METRICS_ROW_STEP: i32 = 25;
const METRICS_ROW_HEIGHT: i32 = 22;

unsafe extern "system" fn settings_window_proc(hwnd: HWND, msg: u32, _wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let x = (lparam as u16 as i16) as i32;
    let y = ((lparam >> 16) as u16 as i16) as i32;
    match msg {
        WM_CLOSE => { ShowWindow(hwnd, SW_HIDE); 0 }
        WM_LBUTTONDOWN => {
            if (150..=172).contains(&y) {
                STATE.with(|s| s.borrow_mut().opacity_dragging = true);
                SetCapture(hwnd);
                STATE.with(|s| s.borrow_mut().config.opacity = opacity_at(x));
                apply_overlay_config(false);
            } else if (190..=212).contains(&y) {
                STATE.with(|s| s.borrow_mut().font_dragging = true);
                SetCapture(hwnd);
                STATE.with(|s| s.borrow_mut().config.font_size = font_size_at(x));
                apply_overlay_config(false);
            } else if (230..=252).contains(&y) {
                STATE.with(|s| s.borrow_mut().text_opacity_dragging = true);
                SetCapture(hwnd);
                STATE.with(|s| s.borrow_mut().config.text_opacity = opacity_at(x));
                apply_overlay_config(false);
            } else if (420..=442).contains(&y) {
                STATE.with(|s| s.borrow_mut().position_drag_axis = 1);
                SetCapture(hwnd);
                set_position_from_slider(1, x);
            } else if (446..=468).contains(&y) {
                STATE.with(|s| s.borrow_mut().position_drag_axis = 2);
                SetCapture(hwnd);
                set_position_from_slider(2, x);
            } else if (92..=124).contains(&y) && x < 280 {
                update_config(|c| c.horizontal = true);
            } else if (92..=124).contains(&y) && x >= 280 {
                update_config(|c| c.horizontal = false);
            } else if (276..=302).contains(&y) && x < 280 {
                choose_font(hwnd);
            } else if (276..=302).contains(&y) && x >= 280 {
                import_font(hwnd);
            } else if (308..=332).contains(&y) {
                update_config(|c| c.labels = !c.labels);
            } else if (338..=362).contains(&y) {
                update_config(|c| c.title = !c.title);
            } else if (368..=392).contains(&y) {
                update_config(|c| c.status = !c.status);
            } else if (METRICS_TOP..METRICS_TOP + 7 * METRICS_ROW_STEP).contains(&y) && (28..=532).contains(&x) {
                let row = (y - METRICS_TOP) / METRICS_ROW_STEP;
                let col = usize::from(x >= 280);
                let index = (row as usize) * 2 + col;
                if index < 13 { update_config(|c| toggle_metric(c, index)); }
            } else if (704..=732).contains(&y) && x < 280 {
                update_config(|c| c.auto_update = !c.auto_update);
            } else if (704..=732).contains(&y) && x >= 280 {
                handle_update_button();
            } else if (746..=782).contains(&y) {
                ShowWindow(hwnd, SW_HIDE);
            }
            InvalidateRect(hwnd, null_mut(), 1);
            0
        }
        WM_MOUSEMOVE => {
            if STATE.with(|s| s.borrow().opacity_dragging) {
                STATE.with(|s| s.borrow_mut().config.opacity = opacity_at(x));
                apply_overlay_config(false);
            } else if STATE.with(|s| s.borrow().font_dragging) {
                STATE.with(|s| s.borrow_mut().config.font_size = font_size_at(x));
                apply_overlay_config(false);
            } else if STATE.with(|s| s.borrow().text_opacity_dragging) {
                STATE.with(|s| s.borrow_mut().config.text_opacity = opacity_at(x));
                apply_overlay_config(false);
            } else {
                let axis = STATE.with(|s| s.borrow().position_drag_axis);
                if axis != 0 { set_position_from_slider(axis, x); }
            }
            0
        }
        WM_LBUTTONUP => {
            if STATE.with(|s| s.borrow().opacity_dragging || s.borrow().text_opacity_dragging || s.borrow().font_dragging || s.borrow().position_drag_axis != 0) {
                STATE.with(|s| { let mut s = s.borrow_mut(); s.opacity_dragging = false; s.text_opacity_dragging = false; s.font_dragging = false; s.position_drag_axis = 0; });
                ReleaseCapture();
                apply_overlay_config(true);
            }
            0
        }
        WM_PAINT => { paint_settings(hwnd); 0 }
        _ => DefWindowProcW(hwnd, msg, _wparam, lparam),
    }
}

unsafe fn paint_settings(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let background = CreateSolidBrush(0x00131313);
    FillRect(hdc, &ps.rcPaint, background);
    DeleteObject(background as _);
    SetBkMode(hdc, TRANSPARENT as i32);
    let (config, update_status) = STATE.with(|s| {
        let s = s.borrow();
        (s.config, s.updater.status())
    });
    let ui_face = face_name_to_wide("Segoe UI");
    let title_font = create_font(22, 700, 5, &ui_face);
    let section_font = create_font(12, 700, 5, &ui_face);
    let body_font = create_font(14, 500, 5, &ui_face);
    let small_font = create_font(12, 500, 5, &ui_face);
    let old = SelectObject(hdc, title_font as _);
    SetTextColor(hdc, 0x00FFAC42); // bright Intel Arc blue (#42ACFF)
    draw(hdc, 28, 18, "PERFORMANCE OVERLAY");
    SelectObject(hdc, small_font as _);
    SetTextColor(hdc, 0x00B8B0A8);
    draw(hdc, 28, 46, "Choose what appears in your game  ·  Alt+Z to close");

    SelectObject(hdc, section_font as _);
    SetTextColor(hdc, 0x00C8C0B8);
    draw(hdc, 28, 72, "HUD STYLE");
    SelectObject(hdc, body_font as _);
    draw_option(hdc, 28, 92, 272, 124, "Horizontal", config.horizontal);
    draw_option(hdc, 288, 92, 532, 124, "Vertical", !config.horizontal);

    SelectObject(hdc, section_font as _);
    SetTextColor(hdc, 0x00C8C0B8);
    draw(hdc, 28, 136, "BACKGROUND OPACITY");
    SelectObject(hdc, small_font as _);
    SetTextColor(hdc, 0x00F2F2F2);
    draw_right(hdc, 532, 136, &format!("{}%", config.opacity as u32 * 100 / 255));
    fill_box(hdc, 36, 158, 524, 164, 0x00383838);
    let knob_x = 36 + (config.opacity as i32 * 488 / 255);
    fill_box(hdc, 36, 158, knob_x.clamp(36, 524), 164, INTEL_BLUE);
    fill_box(hdc, knob_x - 6, 152, knob_x + 6, 170, INTEL_BLUE);

    SelectObject(hdc, section_font as _);
    SetTextColor(hdc, 0x00C8C0B8);
    draw(hdc, 28, 176, "FONT SIZE");
    SelectObject(hdc, small_font as _);
    SetTextColor(hdc, 0x00F2F2F2);
    draw_right(hdc, 532, 176, &format!("{} px", config.font_size));
    fill_box(hdc, 36, 198, 524, 204, 0x00383838);
    let font_knob_x = 36 + ((config.font_size.clamp(10, 24) as i32 - 10) * 488 / 14);
    fill_box(hdc, 36, 198, font_knob_x, 204, INTEL_BLUE);
    fill_box(hdc, font_knob_x - 6, 192, font_knob_x + 6, 210, INTEL_BLUE);

    SelectObject(hdc, section_font as _);
    SetTextColor(hdc, 0x00C8C0B8);
    draw(hdc, 28, 216, "TEXT OPACITY");
    SelectObject(hdc, small_font as _);
    SetTextColor(hdc, 0x00F2F2F2);
    draw_right(hdc, 532, 216, &format!("{}%", config.text_opacity as u32 * 100 / 255));
    fill_box(hdc, 36, 238, 524, 244, 0x00383838);
    let text_opacity_knob = 36 + (config.text_opacity as i32 * 488 / 255);
    fill_box(hdc, 36, 238, text_opacity_knob.clamp(36, 524), 244, INTEL_BLUE);
    fill_box(hdc, text_opacity_knob - 6, 232, text_opacity_knob + 6, 250, INTEL_BLUE);

    SelectObject(hdc, section_font as _);
    SetTextColor(hdc, 0x00C8C0B8);
    draw(hdc, 28, 258, "FONT FACE");
    SelectObject(hdc, body_font as _);
    let face_name = face_wide_to_string(&config.font_face);
    let face_label = if face_name.chars().count() > 20 { format!("Font: {}…", face_name.chars().take(19).collect::<String>()) } else { format!("Font: {face_name}") };
    draw_option(hdc, 28, 276, 272, 302, &face_label, true);
    draw_option(hdc, 288, 276, 532, 302, "Install font file", true);
    draw_option(hdc, 28, 308, 532, 332, "Show metric labels", config.labels);
    draw_option(hdc, 28, 338, 532, 362, "Show title", config.title);
    draw_option(hdc, 28, 368, 532, 392, "Show status text", config.status);

    let (overlay_width, overlay_height) = overlay_size();
    let max_x = (GetSystemMetrics(SM_CXSCREEN) - overlay_width).max(0);
    let max_y = (GetSystemMetrics(SM_CYSCREEN) - overlay_height).max(-2);
    let current_x = if config.x < 0 { max_x.saturating_sub(24) } else { config.x.clamp(0, max_x) };
    let current_y = config.y.clamp(-2, max_y);
    SelectObject(hdc, section_font as _);
    SetTextColor(hdc, 0x00C8C0B8);
    draw(hdc, 28, 404, "HUD POSITION");
    SelectObject(hdc, small_font as _);
    SetTextColor(hdc, 0x00F2F2F2);
    draw(hdc, 28, 424, "X");
    draw(hdc, 28, 450, "Y");
    SetTextColor(hdc, 0x00FFAC42);
    draw_right(hdc, 532, 424, &format!("{current_x} px"));
    draw_right(hdc, 532, 450, &format!("{current_y} px"));
    fill_box(hdc, 64, 429, 456, 435, 0x00383838);
    let x_knob = position_slider_x(current_x, max_x);
    fill_box(hdc, 64, 429, x_knob, 435, INTEL_BLUE);
    fill_box(hdc, x_knob - 6, 424, x_knob + 6, 440, INTEL_BLUE);
    fill_box(hdc, 64, 455, 456, 461, 0x00383838);
    let y_knob = position_slider_x(current_y + 2, max_y + 2);
    fill_box(hdc, 64, 455, y_knob, 461, INTEL_BLUE);
    fill_box(hdc, y_knob - 6, 450, y_knob + 6, 466, INTEL_BLUE);

    SelectObject(hdc, section_font as _);
    SetTextColor(hdc, 0x00C8C0B8);
    draw(hdc, 28, 478, "METRICS");
    SelectObject(hdc, body_font as _);
    let names = ["FPS", "1% low", "Frame time", "CPU usage", "CPU temperature", "CPU power", "GPU usage", "GPU temperature", "GPU clock", "GPU power", "GPU fan", "VRAM", "System RAM"];
    let enabled = [config.fps, config.low_fps, config.frame_time, config.cpu, config.cpu_temp, config.cpu_power, config.gpu, config.temp, config.clock, config.power, config.fan, config.vram, config.ram];
    for i in 0..13 {
        let col = (i % 2) as i32;
        let row = (i / 2) as i32;
        let top = METRICS_TOP + row * METRICS_ROW_STEP;
        draw_option(hdc, 28 + col * 260, top, 272 + col * 260, top + METRICS_ROW_HEIGHT, names[i], enabled[i]);
    }

    SelectObject(hdc, section_font as _);
    SetTextColor(hdc, 0x00C8C0B8);
    draw(hdc, 28, 684, "UPDATES");
    SelectObject(hdc, small_font as _);
    SetTextColor(hdc, 0x009AA6B2);
    draw_right(hdc, 532, 684, &format!("v{}", updater::CURRENT_VERSION));
    SelectObject(hdc, body_font as _);
    draw_option(hdc, 28, 704, 272, 732, "Auto-check updates", config.auto_update);
    let (update_label, update_highlight) = match &update_status {
        updater::UpdateStatus::Idle => ("Check for updates".to_string(), false),
        updater::UpdateStatus::Checking => ("Checking…".to_string(), false),
        updater::UpdateStatus::UpToDate => ("Up to date".to_string(), false),
        updater::UpdateStatus::Available(info) => (format!("Install v{}", info.version), true),
        updater::UpdateStatus::Installing(_) => ("Updating…".to_string(), true),
        updater::UpdateStatus::Failed(_) => ("Check failed — Retry".to_string(), false),
    };
    draw_option(hdc, 288, 704, 532, 732, &update_label, update_highlight);

    draw_option(hdc, 28, 746, 532, 782, "DONE", true);
    SelectObject(hdc, old);
    DeleteObject(title_font as _); DeleteObject(section_font as _); DeleteObject(body_font as _); DeleteObject(small_font as _);
    EndPaint(hwnd, &ps);
}

unsafe fn draw_option(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, label: &str, enabled: bool) {
    let fill = if enabled { 0x00242424 } else { 0x001A1A1A };
    fill_box(hdc, left, top, right, bottom, fill);
    if enabled { fill_box(hdc, left, top, left + 3, bottom, INTEL_BLUE); }
    let (_, text_h) = measure_text(hdc, label);
    let text_y = top + ((bottom - top) - text_h) / 2;
    SetTextColor(hdc, if enabled { 0x00FFFFFF } else { 0x009A9A9A });
    draw(hdc, left + 12, text_y, label);
    let mark = if enabled { "●" } else { "○" };
    let (mark_w, mark_h) = measure_text(hdc, mark);
    let mark_y = top + ((bottom - top) - mark_h) / 2;
    SetTextColor(hdc, if enabled { 0x00FFAC42 } else { 0x007A7A7A });
    draw(hdc, right - mark_w - 10, mark_y, mark);
}

unsafe fn fill_box(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, color: u32) {
    let brush = CreateSolidBrush(color);
    let rect = RECT { left, top, right, bottom };
    FillRect(hdc, &rect, brush);
    DeleteObject(brush as _);
}

unsafe fn create_font(px: i32, weight: i32, quality: u32, face: &[u16; 32]) -> HFONT {
    CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, quality, 0, face.as_ptr())
}

unsafe fn measure_text(hdc: HDC, text: &str) -> (i32, i32) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut sz: SIZE = zeroed();
    if !wide.is_empty() {
        GetTextExtentPoint32W(hdc, wide.as_ptr(), wide.len() as i32, &mut sz);
    }
    (sz.cx, sz.cy)
}

unsafe fn draw_right(hdc: HDC, right_x: i32, y: i32, value: &str) {
    let (w, _) = measure_text(hdc, value);
    draw(hdc, right_x - w, y, value);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunStyle { Label, Value, Title, Status }

struct TextRun {
    x_2x: i32,
    y_2x: i32,
    text: String,
    style: RunStyle,
}

#[inline]
fn blend_over(dst: &mut u32, sr: u8, sg: u8, sb: u8, sa: u8) {
    if sa == 0 { return; }
    let sa32 = sa as u32;
    let sp_r = (sr as u32 * sa32 + 127) / 255;
    let sp_g = (sg as u32 * sa32 + 127) / 255;
    let sp_b = (sb as u32 * sa32 + 127) / 255;
    let d = *dst;
    let da = (d >> 24) & 0xFF;
    let dr = (d >> 16) & 0xFF;
    let dg = (d >> 8) & 0xFF;
    let db = d & 0xFF;
    let inv = 255 - sa32;
    let out_a = (sa32 + (da * inv + 127) / 255).min(255);
    let out_r = (sp_r + (dr * inv + 127) / 255).min(out_a);
    let out_g = (sp_g + (dg * inv + 127) / 255).min(out_a);
    let out_b = (sp_b + (db * inv + 127) / 255).min(out_a);
    *dst = (out_a << 24) | (out_r << 16) | (out_g << 8) | out_b;
}

unsafe fn create_dib_32(hdc: HDC, width: i32, height: i32) -> Option<(HBITMAP, *mut u32)> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: (width * height * 4) as u32,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [zeroed(); 1],
    };
    let mut bits: *mut c_void = null_mut();
    let bmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bmp.is_null() || bits.is_null() {
        if !bmp.is_null() { DeleteObject(bmp as _); }
        None
    } else {
        Some((bmp, bits as *mut u32))
    }
}

unsafe fn render_overlay() {
    let (hwnd, status, config) = STATE.with(|s| {
        let s = s.borrow();
        (s.overlay_hwnd, s.status.clone(), s.config)
    });
    if hwnd.is_null() { return; }
    let items = visible_metrics(config);

    let screen_dc = GetDC(null_mut());
    if screen_dc.is_null() { return; }
    let out_dc = CreateCompatibleDC(screen_dc);
    let scratch_dc = CreateCompatibleDC(screen_dc);
    if out_dc.is_null() || scratch_dc.is_null() {
        if !out_dc.is_null() { DeleteDC(out_dc); }
        if !scratch_dc.is_null() { DeleteDC(scratch_dc); }
        ReleaseDC(null_mut(), screen_dc);
        return;
    }

    let base_size = config.font_size.clamp(10, 24) as i32;
    let val_px = base_size;
    let lbl_px = (base_size * 80 / 100).max(9);
    let ttl_px = (base_size * 88 / 100).max(10);
    let sts_px = (base_size * 78 / 100).max(9);

    // 2x supersampled grayscale-AA fonts for crisp per-pixel alpha compositing.
    let val_font = create_font(val_px * 2, 700, 4, &config.font_face);
    let lbl_font = create_font(lbl_px * 2, 600, 4, &config.font_face);
    let ttl_font = create_font(ttl_px * 2, 700, 4, &config.font_face);
    let sts_font = create_font(sts_px * 2, 500, 4, &config.font_face);
    let old_font = SelectObject(scratch_dc, val_font as _);

    let mut val_tm: TEXTMETRICW = zeroed();
    GetTextMetricsW(scratch_dc, &mut val_tm);
    SelectObject(scratch_dc, lbl_font as _);
    let mut lbl_tm: TEXTMETRICW = zeroed();
    GetTextMetricsW(scratch_dc, &mut lbl_tm);
    SelectObject(scratch_dc, ttl_font as _);
    let mut ttl_tm: TEXTMETRICW = zeroed();
    GetTextMetricsW(scratch_dc, &mut ttl_tm);
    let title_w = if config.title { (measure_text(scratch_dc, "ARC PERFORMANCE").0 + 1) / 2 } else { 0 };
    SelectObject(scratch_dc, sts_font as _);
    let mut sts_tm: TEXTMETRICW = zeroed();
    GetTextMetricsW(scratch_dc, &mut sts_tm);
    let status_w = if config.status { (measure_text(scratch_dc, &status).0 + 1) / 2 } else { 0 };

    let val_h = ((val_tm.tmHeight + 1) / 2).max(base_size);
    let lbl_baseline_offset_2x = val_tm.tmAscent - lbl_tm.tmAscent;

    let mut measured: Vec<(i32, i32, i32)> = Vec::with_capacity(items.len());
    for item in &items {
        let lbl_w = if config.labels {
            SelectObject(scratch_dc, lbl_font as _);
            (measure_text(scratch_dc, item.label).0 + 1) / 2
        } else { 0 };
        SelectObject(scratch_dc, val_font as _);
        let val_w = (measure_text(scratch_dc, &item.value).0 + 1) / 2;
        let tmpl_w = (measure_text(scratch_dc, item.template).0 + 1) / 2;
        measured.push((lbl_w, val_w, val_w.max(tmpl_w)));
    }

    let mut runs: Vec<TextRun> = Vec::new();
    let mut dividers: Vec<(i32, i32, i32)> = Vec::new();
    let (width, height) = if config.horizontal {
        let pad_x = (base_size * 8 / 10).max(10);
        let pad_y = (base_size * 4 / 10).max(6);
        let label_gap = (base_size * 38 / 100).max(5);
        let item_gap = (base_size * 12 / 10).max(16);
        let title_h = if config.title { (ttl_tm.tmHeight + 1) / 2 + 5 } else { 0 };
        let status_h = if config.status { (sts_tm.tmHeight + 1) / 2 + 5 } else { 0 };
        let row_y = pad_y + title_h;

        if config.title {
            runs.push(TextRun { x_2x: pad_x * 2, y_2x: pad_y * 2, text: "ARC PERFORMANCE".into(), style: RunStyle::Title });
        }
        let mut x = pad_x;
        for (i, (item, &(lbl_w, _val_w, slot_w))) in items.iter().zip(&measured).enumerate() {
            if i > 0 {
                let div_x = x + item_gap / 2;
                dividers.push((div_x, row_y + val_h / 5, row_y + val_h - val_h / 6));
                x += item_gap;
            }
            if config.labels {
                runs.push(TextRun { x_2x: x * 2, y_2x: row_y * 2 + lbl_baseline_offset_2x, text: item.label.into(), style: RunStyle::Label });
                x += lbl_w + label_gap;
            }
            runs.push(TextRun { x_2x: x * 2, y_2x: row_y * 2, text: item.value.clone(), style: RunStyle::Value });
            x += slot_w;
        }
        let total_w = (x + pad_x).max(title_w + pad_x * 2).max(status_w + pad_x * 2).max(80);
        let total_h = pad_y + title_h + val_h + status_h + pad_y;
        if config.status {
            runs.push(TextRun { x_2x: pad_x * 2, y_2x: (row_y + val_h + 4) * 2, text: status.clone(), style: RunStyle::Status });
        }
        (total_w, total_h)
    } else {
        let pad_x = (base_size * 9 / 10).max(12);
        let pad_y = (base_size * 6 / 10).max(8);
        let col_gap = (base_size * 15 / 10).max(20);
        let row_gap = (base_size * 45 / 100).max(6);
        let row_step = val_h + row_gap;
        let title_h = if config.title { (ttl_tm.tmHeight + 1) / 2 + 8 } else { 0 };
        let status_h = if config.status { (sts_tm.tmHeight + 1) / 2 + 7 } else { 0 };
        let max_lbl_w = measured.iter().map(|m| m.0).max().unwrap_or(0);
        let max_slot_w = measured.iter().map(|m| m.2).max().unwrap_or(40);
        let content_w = if config.labels { max_lbl_w + col_gap + max_slot_w } else { max_slot_w };
        let total_w = (pad_x * 2 + content_w).max(title_w + pad_x * 2).max(status_w + pad_x * 2).max(120);
        let rows = items.len().max(1) as i32;
        let total_h = pad_y + title_h + (rows - 1) * row_step + val_h + status_h + pad_y;

        if config.title {
            runs.push(TextRun { x_2x: pad_x * 2, y_2x: pad_y * 2, text: "ARC PERFORMANCE".into(), style: RunStyle::Title });
        }
        for (i, (item, &(_lbl_w, val_w, _slot_w))) in items.iter().zip(&measured).enumerate() {
            let y = pad_y + title_h + (i as i32) * row_step;
            if config.labels {
                runs.push(TextRun { x_2x: pad_x * 2, y_2x: y * 2 + lbl_baseline_offset_2x, text: item.label.into(), style: RunStyle::Label });
                let val_x = (total_w - pad_x - val_w).max(pad_x);
                runs.push(TextRun { x_2x: val_x * 2, y_2x: y * 2, text: item.value.clone(), style: RunStyle::Value });
            } else {
                runs.push(TextRun { x_2x: pad_x * 2, y_2x: y * 2, text: item.value.clone(), style: RunStyle::Value });
            }
        }
        if config.status {
            let status_y = total_h - pad_y - (sts_tm.tmHeight + 1) / 2;
            runs.push(TextRun { x_2x: pad_x * 2, y_2x: status_y * 2, text: status.clone(), style: RunStyle::Status });
        }
        (total_w, total_h)
    };

    let Some((out_bmp, out_ptr)) = create_dib_32(out_dc, width, height) else {
        SelectObject(scratch_dc, old_font);
        DeleteObject(val_font as _); DeleteObject(lbl_font as _); DeleteObject(ttl_font as _); DeleteObject(sts_font as _);
        DeleteDC(out_dc); DeleteDC(scratch_dc); ReleaseDC(null_mut(), screen_dc);
        return;
    };
    let Some((scratch_bmp, scratch_ptr)) = create_dib_32(scratch_dc, width * 2, height * 2) else {
        SelectObject(scratch_dc, old_font);
        DeleteObject(out_bmp as _);
        DeleteObject(val_font as _); DeleteObject(lbl_font as _); DeleteObject(ttl_font as _); DeleteObject(sts_font as _);
        DeleteDC(out_dc); DeleteDC(scratch_dc); ReleaseDC(null_mut(), screen_dc);
        return;
    };

    let old_out_bmp = SelectObject(out_dc, out_bmp as _);
    let old_scratch_bmp = SelectObject(scratch_dc, scratch_bmp as _);
    let out_pixels = std::slice::from_raw_parts_mut(out_ptr, (width * height) as usize);
    let scratch_pixels = std::slice::from_raw_parts_mut(scratch_ptr, ((width * 2) * (height * 2)) as usize);
    out_pixels.fill(0);

    // 1. Background panel with anti-aliased rounded corners and subtle inner hairline border.
    if config.opacity > 0 {
        let radius = 6.0_f32.min((height as f32) * 0.45);
        let hw = width as f32 * 0.5;
        let hh = height as f32 * 0.5;
        let border_alpha = ((config.opacity as u32 * 26) / 255) as u8;
        for y in 0..height {
            let py = y as f32 + 0.5;
            let dy = (py - hh).abs() - (hh - radius);
            for x in 0..width {
                let px = x as f32 + 0.5;
                let dx = (px - hw).abs() - (hw - radius);
                let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.0 { continue; }
                let idx = (y * width + x) as usize;
                let bg_a = (config.opacity as f32 * cov).round().clamp(0.0, 255.0) as u8;
                blend_over(&mut out_pixels[idx], 17, 19, 24, bg_a);
                if border_alpha > 0 && dist > -1.35 && dist < 0.35 {
                    let edge = (1.0 - (dist + 0.5).abs()).clamp(0.0, 1.0) * cov;
                    let ba = (border_alpha as f32 * edge).round().clamp(0.0, 255.0) as u8;
                    blend_over(&mut out_pixels[idx], 255, 255, 255, ba);
                }
            }
        }
    }

    // 2. Subtle vertical dividers between metrics in horizontal mode.
    if config.text_opacity > 0 {
        let div_a = ((56 * config.text_opacity as u32 + 127) / 255) as u8;
        let div_sh_a = ((if config.opacity < 128 { 110 } else { 55 } * config.text_opacity as u32 + 127) / 255) as u8;
        for &(dx, y0, y1) in &dividers {
            if dx < 0 || dx >= width { continue; }
            for y in y0.max(0)..y1.min(height) {
                if dx + 1 < width {
                    blend_over(&mut out_pixels[(y * width + dx + 1) as usize], 0, 0, 0, div_sh_a);
                }
                blend_over(&mut out_pixels[(y * width + dx) as usize], 255, 255, 255, div_a);
            }
        }
    }

    // 3. 2x supersampled grayscale text compositing with crisp drop shadow.
    if config.text_opacity > 0 {
        SetBkMode(scratch_dc, TRANSPARENT as i32);
        SetTextColor(scratch_dc, 0x00FFFFFF);
        let styles: [(RunStyle, HFONT, (u8, u8, u8)); 4] = [
            (RunStyle::Label, lbl_font, (190, 200, 212)),
            (RunStyle::Value, val_font, (255, 255, 255)),
            (RunStyle::Title, ttl_font, (66, 172, 255)),
            (RunStyle::Status, sts_font, (156, 168, 182)),
        ];
        let mut cov_buf = vec![0u8; (width * height) as usize];
        let sh_strength: u32 = if config.opacity < 128 { 190 } else { 110 };
        let soft_halo: u32 = if config.opacity < 128 { 68 } else { 0 };
        let w2 = (width * 2) as usize;
        let text_op = config.text_opacity as u32;

        for (style, font, (r, g, b)) in styles {
            if !runs.iter().any(|run| run.style == style) { continue; }
            scratch_pixels.fill(0);
            SelectObject(scratch_dc, font as _);
            for run in runs.iter().filter(|run| run.style == style) {
                draw(scratch_dc, run.x_2x, run.y_2x, &run.text);
            }
            GdiFlush();

            for y in 0..height as usize {
                let row0 = (y * 2) * w2;
                let row1 = row0 + w2;
                let dst_row = y * width as usize;
                for x in 0..width as usize {
                    let x2 = x * 2;
                    let p00 = (scratch_pixels[row0 + x2] >> 8) & 0xFF;
                    let p01 = (scratch_pixels[row0 + x2 + 1] >> 8) & 0xFF;
                    let p10 = (scratch_pixels[row1 + x2] >> 8) & 0xFF;
                    let p11 = (scratch_pixels[row1 + x2 + 1] >> 8) & 0xFF;
                    cov_buf[dst_row + x] = ((p00 + p01 + p10 + p11 + 2) >> 2) as u8;
                }
            }

            // Drop shadow pass (keeps text legible even with transparent background over bright scenes).
            for y in 0..height {
                let row = (y * width) as usize;
                for x in 0..width {
                    let c = cov_buf[row + x as usize] as u32;
                    if c == 0 { continue; }
                    if x + 1 < width && y + 1 < height {
                        let sa = ((c * sh_strength * text_op) / (255 * 255)) as u8;
                        blend_over(&mut out_pixels[((y + 1) * width + (x + 1)) as usize], 0, 0, 0, sa);
                    }
                    if soft_halo > 0 {
                        let ha = ((c * soft_halo * text_op) / (255 * 255)) as u8;
                        if y + 1 < height {
                            blend_over(&mut out_pixels[((y + 1) * width + x) as usize], 0, 0, 0, ha);
                        }
                        if x + 1 < width {
                            blend_over(&mut out_pixels[(y * width + (x + 1)) as usize], 0, 0, 0, ha);
                        }
                    }
                }
            }

            // Foreground glyph pass.
            for idx in 0..out_pixels.len() {
                let c = cov_buf[idx] as u32;
                if c == 0 { continue; }
                let fg_a = ((c * text_op + 127) / 255) as u8;
                blend_over(&mut out_pixels[idx], r, g, b, fg_a);
            }
        }
    }

    STATE.with(|s| s.borrow_mut().last_overlay_size = (width, height));
    let screen_w = GetSystemMetrics(SM_CXSCREEN);
    let screen_h = GetSystemMetrics(SM_CYSCREEN);
    let x = if config.x < 0 { (screen_w - width - 24).max(0) } else { config.x.clamp(0, (screen_w - width).max(0)) };
    let y = config.y.clamp(-2, (screen_h - height).max(-2));
    let pt_dst = POINT { x, y };
    let size = SIZE { cx: width, cy: height };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    UpdateLayeredWindow(hwnd, screen_dc, &pt_dst, &size, out_dc, &pt_src, 0, &blend, ULW_ALPHA);

    SelectObject(out_dc, old_out_bmp);
    SelectObject(scratch_dc, old_scratch_bmp);
    SelectObject(scratch_dc, old_font);
    DeleteObject(out_bmp as _);
    DeleteObject(scratch_bmp as _);
    DeleteObject(val_font as _);
    DeleteObject(lbl_font as _);
    DeleteObject(ttl_font as _);
    DeleteObject(sts_font as _);
    DeleteDC(out_dc);
    DeleteDC(scratch_dc);
    ReleaseDC(null_mut(), screen_dc);
}

unsafe fn draw(hdc: HDC, x: i32, y: i32, value: &str) {
    let text: Vec<u16> = value.encode_utf16().collect();
    TextOutW(hdc, x, y, text.as_ptr(), text.len() as i32);
}

unsafe fn cpu_usage(previous: &mut Option<(u64, u64)>) -> Option<f64> {
    let (mut idle, mut kernel, mut user): (FILETIME, FILETIME, FILETIME) = (zeroed(), zeroed(), zeroed());
    if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0 { return None; }
    let idle = filetime(idle);
    let total = filetime(kernel).saturating_add(filetime(user));
    let value = if let Some((old_idle, old_total)) = *previous {
        let dt = total.saturating_sub(old_total);
        if dt == 0 { 0.0 } else { 100.0 * (dt.saturating_sub(idle.saturating_sub(old_idle))) as f64 / dt as f64 }
    } else { 0.0 };
    *previous = Some((idle, total));
    Some(value.clamp(0.0, 100.0))
}

fn filetime(ft: FILETIME) -> u64 { ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64 }

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(hwnd: HWND, text: *const u16, caption: *const u16, kind: u32) -> i32;
    fn SetCapture(hwnd: HWND) -> HWND;
    fn ReleaseCapture() -> i32;
}

fn handle_update_button() {
    let (overlay_hwnd, updater) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.last_update_check = Some(Instant::now());
        (s.overlay_hwnd, s.updater.clone())
    });
    match updater.status() {
        updater::UpdateStatus::Available(info) => prompt_and_install_update(overlay_hwnd, &info),
        updater::UpdateStatus::Checking | updater::UpdateStatus::Installing(_) => (),
        _ => updater.check_async(overlay_hwnd as usize, WM_APP_UPDATE_READY, true, 0),
    }
}

fn prompt_and_install_update(overlay_hwnd: HWND, info: &updater::UpdateInfo) {
    const MB_YESNO: u32 = 0x0004;
    const MB_ICONINFORMATION: u32 = 0x0040;
    const IDYES: i32 = 6;
    let prompt = format!(
        "Intel GPU Overlay v{} is available (you are running v{}). Download and install the update now? Your settings will be preserved and the overlay will restart automatically.",
        info.version,
        updater::CURRENT_VERSION
    );
    let answer = unsafe {
        MessageBoxW(
            null_mut(),
            wide(&prompt).as_ptr(),
            wide("Intel GPU Overlay update available").as_ptr(),
            MB_YESNO | MB_ICONINFORMATION,
        )
    };
    if answer != IDYES {
        return;
    }
    let (updater, settings_hwnd) = STATE.with(|s| {
        let s = s.borrow();
        (s.updater.clone(), s.settings_hwnd)
    });
    updater.set_status(updater::UpdateStatus::Installing(info.version.clone()));
    if !settings_hwnd.is_null() {
        unsafe { InvalidateRect(settings_hwnd, null_mut(), 1); }
    }
    match updater::start_update_install(info) {
        Ok(true) => {
            if !overlay_hwnd.is_null() {
                unsafe { DestroyWindow(overlay_hwnd); }
            }
        }
        Ok(false) => {
            updater.set_status(updater::UpdateStatus::Available(info.clone()));
        }
        Err(err) => {
            updater.set_status(updater::UpdateStatus::Failed(err));
        }
    }
    if !settings_hwnd.is_null() {
        unsafe { InvalidateRect(settings_hwnd, null_mut(), 1); }
    }
}

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }

fn user_font_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).map(|p| p.join("Intel GPU Overlay").join("Fonts"))
}

fn is_font_file(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
}

fn load_private_fonts() {
    let Some(dir) = user_font_dir() else { return; };
    let Ok(entries) = std::fs::read_dir(dir) else { return; };
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_font_file(&path) { continue; }
        use std::os::windows::ffi::OsStrExt;
        let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe { AddFontResourceExW(path_wide.as_ptr(), FR_PRIVATE, null_mut()); }
    }
}

fn choose_font(owner: HWND) {
    let mut logfont: LOGFONTW = unsafe { zeroed() };
    STATE.with(|s| logfont.lfFaceName = s.borrow().config.font_face);
    logfont.lfHeight = -16;
    logfont.lfWeight = 700;
    let mut dialog: CHOOSEFONTW = unsafe { zeroed() };
    dialog.lStructSize = std::mem::size_of::<CHOOSEFONTW>() as u32;
    dialog.hwndOwner = owner;
    dialog.lpLogFont = &mut logfont;
    dialog.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_NOSIZESEL | CF_NOSTYLESEL;
    if unsafe { ChooseFontW(&mut dialog) } != 0 {
        STATE.with(|s| s.borrow_mut().config.font_face = logfont.lfFaceName);
        apply_overlay_config(true);
    }
}

fn import_font(owner: HWND) {
    let filter = wide("Font files (*.ttf;*.otf;*.ttc)\0*.ttf;*.otf;*.ttc\0All files\0*.*\0");
    let title = wide("Install a font for Intel GPU Overlay");
    let mut selected = vec![0u16; 32_768];
    let mut dialog: OPENFILENAMEW = unsafe { zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = owner;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = selected.as_mut_ptr();
    dialog.nMaxFile = selected.len() as u32;
    dialog.lpstrTitle = title.as_ptr();
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 { return; }

    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let end = selected.iter().position(|u| *u == 0).unwrap_or(selected.len());
    let source = std::path::PathBuf::from(std::ffi::OsString::from_wide(&selected[..end]));
    if !is_font_file(&source) {
        unsafe { MessageBoxW(owner, wide("Choose a .ttf, .otf, or .ttc font file.").as_ptr(), wide("Unsupported font file").as_ptr(), 0x00000030); }
        return;
    }
    let Some(dir) = user_font_dir() else { return; };
    if let Err(error) = std::fs::create_dir_all(&dir) {
        unsafe { MessageBoxW(owner, wide(&format!("Could not create the overlay font folder: {error}")).as_ptr(), wide("Font install failed").as_ptr(), 0x00000010); }
        return;
    }
    let Some(file_name) = source.file_name() else { return; };
    let target = dir.join(file_name);
    if source != target {
        if let Err(error) = std::fs::copy(&source, &target) {
            unsafe { MessageBoxW(owner, wide(&format!("Could not copy the font: {error}")).as_ptr(), wide("Font install failed").as_ptr(), 0x00000010); }
            return;
        }
    }
    let target_wide: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { AddFontResourceExW(target_wide.as_ptr(), FR_PRIVATE, null_mut()) } == 0 {
        let _ = std::fs::remove_file(&target);
        unsafe { MessageBoxW(owner, wide("Windows could not load this font file.").as_ptr(), wide("Font install failed").as_ptr(), 0x00000010); }
        return;
    }
    choose_font(owner);
}

#[repr(C)]
struct MemoryStatusEx { length: u32, memory_load: u32, total_phys: u64, avail_phys: u64, total_page: u64, avail_page: u64, total_virtual: u64, avail_virtual: u64, avail_extended_virtual: u64 }

#[link(name = "kernel32")]
unsafe extern "system" { fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32; }

unsafe fn ram_usage() -> Option<f64> {
    let mut status: MemoryStatusEx = zeroed();
    status.length = std::mem::size_of::<MemoryStatusEx>() as u32;
    if GlobalMemoryStatusEx(&mut status) == 0 || status.total_phys == 0 { None }
    else { Some(100.0 * (status.total_phys - status.avail_phys) as f64 / status.total_phys as f64) }
}

