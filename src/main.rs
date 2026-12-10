#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cpu_temp;

use libloading::Library;
use std::{cell::RefCell, ffi::c_void, mem::zeroed, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{AddFontResourceExW, BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, SelectObject, SetBkMode, SetTextColor, TextOutW, HDC, LOGFONTW, PAINTSTRUCT, FR_PRIVATE, TRANSPARENT},
    System::{LibraryLoader::GetModuleHandleW, Threading::{GetCurrentProcessId, GetSystemTimes}},
    UI::Controls::Dialogs::{ChooseFontW, GetOpenFileNameW, CHOOSEFONTW, OPENFILENAMEW, CF_INITTOLOGFONTSTRUCT, CF_NOSIZESEL, CF_NOSTYLESEL, CF_SCREENFONTS, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST},
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetMessageW, GetSystemMetrics,
        GetWindowThreadProcessId, IsWindowVisible, LoadCursorW, PostQuitMessage, RegisterClassW,
        SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
        CS_HREDRAW, CS_VREDRAW, IDC_ARROW, LWA_ALPHA, LWA_COLORKEY, MSG, SM_CXSCREEN, SM_CYSCREEN,
        SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    },
    UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL},
};

const HOTKEY_ID: i32 = 1;
const QUIT_HOTKEY_ID: i32 = 2;
const SETTINGS_HOTKEY_ID: i32 = 3;
const TIMER_ID: usize = 1;
const SETTINGS_WIDTH: i32 = 560;
const SETTINGS_HEIGHT: i32 = 760;
const INTEL_BLUE: u32 = 0x00C57100; // COLORREF for #0071C5
const PRESENTMON_MSI_URL: &str = "https://github.com/GameTechDev/PresentMon/releases/download/v2.6.1/PresentMon-v2.6.1.msi";
const PRESENTMON_MSI_SHA256: &str = "8638d2331265f7e2637ff96e648bed2134cba79f80fa85e40d48371584c7ade6";

#[derive(Clone, Copy, Default)]
struct Metrics {
    fps: Option<f64>, low_fps: Option<f64>, frame_time: Option<f64>, cpu: Option<f64>, cpu_temp: Option<f64>, cpu_power: Option<f64>,
    gpu: Option<f64>, temp: Option<f64>, gpu_clock: Option<f64>, gpu_power: Option<f64>,
    fan: Option<f64>, vram_used: Option<f64>, vram_total: Option<f64>, ram: Option<f64>,
}

#[derive(Clone, Copy)]
struct OverlayConfig { x: i32, y: i32, opacity: u8, text_opacity: u8, font_size: u8, font_face: [u16; 32], horizontal: bool, labels: bool, title: bool, status: bool, fps: bool, low_fps: bool, frame_time: bool, cpu: bool, cpu_temp: bool, cpu_power: bool, gpu: bool, temp: bool, clock: bool, power: bool, fan: bool, vram: bool, ram: bool }
impl Default for OverlayConfig {
    fn default() -> Self {
        let mut font_face = [0; 32];
        for (slot, unit) in font_face.iter_mut().zip("Segoe UI".encode_utf16()) { *slot = unit; }
        Self { x: -1, y: 34, opacity: 220, text_opacity: 255, font_size: 14, font_face, horizontal: true, labels: true, title: false, status: false, fps: true, low_fps: false, frame_time: false, cpu: true, cpu_temp: true, cpu_power: true, gpu: true, temp: true, clock: false, power: false, fan: false, vram: true, ram: false }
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
        let contents = format!("x={}\ny={}\nopacity={}\ntext_opacity={}\nfont_size={}\nfont_face={}\nlayout={}\nlabels={}\ntitle={}\nstatus={}\nfps={}\nlow_fps={}\nframe_time={}\ncpu={}\ncpu_temp={}\ncpu_power={}\ngpu={}\ntemp={}\nclock={}\npower={}\nfan={}\nvram={}\nram={}\n",
            self.x, self.y, self.opacity, self.text_opacity, self.font_size, face_wide_to_string(&self.font_face), if self.horizontal { "horizontal" } else { "vertical" }, self.labels, self.title, self.status,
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

type Session = *mut c_void;
type Query = *mut c_void;
#[repr(C)] struct ObjectArray { data: *const *const c_void, size: usize }
#[repr(C)] struct IntrospectionRoot { metrics: *const ObjectArray, enums: *const ObjectArray, devices: *const ObjectArray, units: *const ObjectArray }
#[repr(C)] struct IntrospectionDevice { id: u32, kind: i32, vendor: i32, name: *const c_void, luid: *const c_void }
#[repr(C)] struct DeviceMetricInfo { device_id: u32, availability: i32, array_size: u32 }
#[repr(C)] struct IntrospectionMetric {
    id: i32, kind: i32, unit: i32, preferred_unit: i32,
    type_info: *const c_void, stat_info: *const ObjectArray, device_info: *const ObjectArray,
}

#[derive(Clone, Copy)]
enum MetricKind { Fps, LowFps, FrameTime, Gpu, GpuTemp, GpuClock, GpuPower, Fan, VramUsed, VramTotal, CpuTemp, CpuPower }
const METRIC_DISPLAYED_FPS: i32 = 11;
const METRIC_GPU_POWER: i32 = 27;
const METRIC_GPU_FREQUENCY: i32 = 29;
const METRIC_GPU_TEMPERATURE: i32 = 30;
const METRIC_GPU_FAN: i32 = 31;
const METRIC_GPU_UTILIZATION: i32 = 32;
const METRIC_GPU_MEM_SIZE: i32 = 45;
const METRIC_GPU_MEM_USED: i32 = 46;
const METRIC_CPU_TEMPERATURE: i32 = 59;
const METRIC_CPU_POWER: i32 = 58;
const METRIC_DISPLAYED_FRAME_TIME: i32 = 85;
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct QueryElement {
    metric: i32,
    stat: i32,
    device_id: u32,
    array_index: u32,
    data_offset: u64,
    data_size: u64,
}

struct PresentMon {
    _dll: Library,
    session: Session,
    query: Query,
    pid: u32,
    elements: Vec<QueryElement>,
    kinds: Vec<MetricKind>,
    blob: Vec<u8>,
    gpu_device_id: Option<u32>,
    system_device_id: Option<u32>,
    gpu_supported: Vec<i32>,
    system_supported: Vec<i32>,
    close: unsafe extern "C" fn(Session) -> i32,
    start: unsafe extern "C" fn(Session, u32) -> i32,
    stop: unsafe extern "C" fn(Session, u32) -> i32,
    register: unsafe extern "C" fn(Session, *mut Query, *mut QueryElement, u64, f64, f64) -> i32,
    free: unsafe extern "C" fn(Query) -> i32,
    poll: unsafe extern "C" fn(Query, u32, *mut u8, *mut u32) -> i32,
    get_root: unsafe extern "C" fn(Session, *mut *const IntrospectionRoot) -> i32,
    free_root: unsafe extern "C" fn(*const IntrospectionRoot) -> i32,
    set_polling: unsafe extern "C" fn(Session, u32, u32) -> i32,
}

impl PresentMon {
    unsafe fn load() -> Option<Self> {
        let mut paths = Vec::new();
        if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())) {
            paths.push(dir.join("PresentMonAPI2.dll"));
        }
        for key in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
            if let Some(root) = std::env::var_os(key) {
                let intel = std::path::PathBuf::from(root).join("Intel");
                paths.push(intel.join("PresentMonSharedService").join("PresentMonAPI2.dll"));
                paths.push(intel.join("Intel Graphics Software").join("PresentMonAPI2.dll"));
            }
        }
        let dll = paths.iter().find_map(|p| Library::new(p).ok())?;
        macro_rules! sym { ($n:literal, $t:ty) => { *dll.get::<$t>(concat!($n, "\0").as_bytes()).ok()? }; }
        let open = sym!("pmOpenSession", unsafe extern "C" fn(*mut Session) -> i32);
        let close = sym!("pmCloseSession", unsafe extern "C" fn(Session) -> i32);
        let start = sym!("pmStartTrackingProcess", unsafe extern "C" fn(Session, u32) -> i32);
        let stop = sym!("pmStopTrackingProcess", unsafe extern "C" fn(Session, u32) -> i32);
        let register = sym!("pmRegisterDynamicQuery", unsafe extern "C" fn(Session, *mut Query, *mut QueryElement, u64, f64, f64) -> i32);
        let free = sym!("pmFreeDynamicQuery", unsafe extern "C" fn(Query) -> i32);
        let poll = sym!("pmPollDynamicQuery", unsafe extern "C" fn(Query, u32, *mut u8, *mut u32) -> i32);
        let get_root = sym!("pmGetIntrospectionRoot", unsafe extern "C" fn(Session, *mut *const IntrospectionRoot) -> i32);
        let free_root = sym!("pmFreeIntrospectionRoot", unsafe extern "C" fn(*const IntrospectionRoot) -> i32);
        let set_polling = sym!("pmSetTelemetryPollingPeriod", unsafe extern "C" fn(Session, u32, u32) -> i32);
        let mut session = null_mut();
        if open(&mut session) != 0 || session.is_null() { return None; }
        let mut pm = Self { _dll: dll, session, query: null_mut(), pid: 0, elements: Vec::new(), kinds: Vec::new(), blob: vec![0; 64], gpu_device_id: None, system_device_id: None, gpu_supported: Vec::new(), system_supported: Vec::new(), close, start, stop, register, free, poll, get_root, free_root, set_polling };
        let _ = (pm.set_polling)(pm.session, 0, 1000);
        pm.inspect_devices();
        Some(pm)
    }

    unsafe fn inspect_devices(&mut self) {
        let mut root: *const IntrospectionRoot = null_mut();
        if (self.get_root)(self.session, &mut root) != 0 || root.is_null() { return; }
        let root_ref = &*root;
        let mut intel_gpus: Vec<(u32, Vec<i32>)> = Vec::new();
        if !root_ref.devices.is_null() {
            let devices = &*root_ref.devices;
            for i in 0..devices.size {
                let p = *devices.data.add(i);
                if p.is_null() { continue; }
                let d = &*(p as *const IntrospectionDevice);
                if d.kind == 1 && d.vendor == 0 { intel_gpus.push((d.id, Vec::new())); }
                if d.kind == 2 && self.system_device_id.is_none() { self.system_device_id = Some(d.id); }
            }
        }
        if !root_ref.metrics.is_null() {
            let metrics = &*root_ref.metrics;
            for i in 0..metrics.size {
                let p = *metrics.data.add(i);
                if p.is_null() { continue; }
                let m = &*(p as *const IntrospectionMetric);
                if m.device_info.is_null() { continue; }
                let infos = &*m.device_info;
                for j in 0..infos.size {
                    let q = *infos.data.add(j);
                    if q.is_null() { continue; }
                    let info = &*(q as *const DeviceMetricInfo);
                    if info.availability == 0 && info.array_size > 0 {
                        if let Some((_, supported)) = intel_gpus.iter_mut().find(|(id, _)| *id == info.device_id) { supported.push(m.id); }
                        if Some(info.device_id) == self.system_device_id { self.system_supported.push(m.id); }
                    }
                }
            }
        }
        if let Some((id, supported)) = intel_gpus.into_iter().max_by_key(|(_, supported)| supported.len()) {
            self.gpu_device_id = Some(id);
            self.gpu_supported = supported;
        }
        (self.free_root)(root);
    }

    unsafe fn track(&mut self, pid: u32) -> Result<(), String> {
        if pid == 0 || pid == GetCurrentProcessId() { return Ok(()); }
        if self.pid == pid && !self.query.is_null() { return Ok(()); }
        self.clear_query();
        if self.pid != 0 { (self.stop)(self.session, self.pid); }
        self.pid = 0;
        if (self.start)(self.session, pid) != 0 { return Err("PresentMon could not track this app".into()); }
        self.pid = pid;
        self.elements.clear();
        self.kinds.clear();
        let mut add = |kind: MetricKind, metric: i32, device: u32| {
            self.kinds.push(kind);
            self.elements.push(QueryElement { metric, stat: 1, device_id: device, ..Default::default() });
        };
        add(MetricKind::Fps, METRIC_DISPLAYED_FPS, 0);
        add(MetricKind::FrameTime, METRIC_DISPLAYED_FRAME_TIME, 0);
        drop(add);
        self.kinds.push(MetricKind::LowFps);
        self.elements.push(QueryElement { metric: METRIC_DISPLAYED_FRAME_TIME, stat: 2, ..Default::default() });
        let mut add = |kind: MetricKind, metric: i32, device: u32| {
            self.kinds.push(kind);
            self.elements.push(QueryElement { metric, stat: 1, device_id: device, ..Default::default() });
        };
        if let Some(id) = self.gpu_device_id {
            for (metric, kind) in [
                (METRIC_GPU_UTILIZATION, MetricKind::Gpu), (METRIC_GPU_TEMPERATURE, MetricKind::GpuTemp),
                (METRIC_GPU_FREQUENCY, MetricKind::GpuClock), (METRIC_GPU_POWER, MetricKind::GpuPower),
                (METRIC_GPU_FAN, MetricKind::Fan), (METRIC_GPU_MEM_USED, MetricKind::VramUsed),
                (METRIC_GPU_MEM_SIZE, MetricKind::VramTotal),
            ] { if self.gpu_supported.contains(&metric) { add(kind, metric, id); } }
        }
        if let Some(id) = self.system_device_id {
            if self.system_supported.contains(&METRIC_CPU_TEMPERATURE) { add(MetricKind::CpuTemp, METRIC_CPU_TEMPERATURE, id); }
            if self.system_supported.contains(&METRIC_CPU_POWER) { add(MetricKind::CpuPower, METRIC_CPU_POWER, id); }
        }
        if (self.register)(self.session, &mut self.query, self.elements.as_mut_ptr(), self.elements.len() as u64, 1000.0, 1064.0) != 0 {
            self.query = null_mut(); (self.stop)(self.session, pid); self.pid = 0;
            return Err("PresentMon rejected the telemetry query".into());
        }
        let size = self.elements.iter().map(|e| e.data_offset + e.data_size).max().unwrap_or(0) as usize;
        self.blob.resize(size.max(64), 0);
        Ok(())
    }

    unsafe fn clear_query(&mut self) {
        if !self.query.is_null() { (self.free)(self.query); self.query = null_mut(); }
    }

    unsafe fn sample(&mut self, pid: u32) -> (Metrics, String) {
        if let Err(e) = self.track(pid) { return (Metrics::default(), e); }
        if self.query.is_null() { return (Metrics::default(), "Waiting for game frames…".into()); }
        let mut chains = 1;
        let poll_status = (self.poll)(self.query, self.pid, self.blob.as_mut_ptr(), &mut chains);
        if poll_status != 0 { return (Metrics::default(), format!("PresentMon poll error {poll_status}")); }
        if chains == 0 { return (Metrics::default(), "Waiting for game frames…".into()); }
        let mut out = Metrics::default();
        for (kind, e) in self.kinds.iter().zip(&self.elements) {
            if e.data_size < 8 || e.data_offset as usize + 8 > self.blob.len() { continue; }
            let n = f64::from_ne_bytes(self.blob[e.data_offset as usize..e.data_offset as usize + 8].try_into().unwrap_or([0; 8]));
            let v = if n.is_finite() && n >= 0.0 { Some(n) } else { None };
            match kind { MetricKind::Fps => out.fps=v, MetricKind::LowFps => if let Some(ms) = v.filter(|x| *x > 0.0) { out.low_fps=Some(1000.0 / ms) }, MetricKind::FrameTime => out.frame_time=v,
                MetricKind::Gpu => out.gpu=v, MetricKind::GpuTemp => out.temp=v,
                MetricKind::GpuClock => out.gpu_clock=v, MetricKind::GpuPower => out.gpu_power=v,
                MetricKind::Fan => out.fan=v, MetricKind::VramUsed => out.vram_used=v,
                MetricKind::VramTotal => out.vram_total=v, MetricKind::CpuTemp => out.cpu_temp=v, MetricKind::CpuPower => out.cpu_power=v }
        }
        (out, if out.fps.is_some() { "Tracking focused game".into() } else { "Waiting for game frames…".into() })
    }
}

impl Drop for PresentMon {
    fn drop(&mut self) { unsafe { self.clear_query(); if self.pid != 0 { (self.stop)(self.session, self.pid); } (self.close)(self.session); } }
}

struct AppState { metrics: Metrics, status: String, presentmon: Option<PresentMon>, presentmon_retry_ticks: u8, cpu_last: Option<(u64, u64)>, config: OverlayConfig, cpu_temp_supported: bool, cpu_sensor: Option<cpu_temp::CpuTemp>, cpu_sensor_retry_ticks: u8, cpu_sensor_message: String, overlay_hwnd: HWND, background_hwnd: HWND, settings_hwnd: HWND, opacity_dragging: bool, text_opacity_dragging: bool, font_dragging: bool, position_drag_axis: u8 }
impl Default for AppState {
    fn default() -> Self { Self { metrics: Metrics::default(), status: "Connecting to Intel telemetry…".into(), presentmon: None, presentmon_retry_ticks: 0, cpu_last: None, config: OverlayConfig::load(), cpu_temp_supported: false, cpu_sensor: None, cpu_sensor_retry_ticks: 0, cpu_sensor_message: "CPU driver needed".into(), overlay_hwnd: null_mut(), background_hwnd: null_mut(), settings_hwnd: null_mut(), opacity_dragging: false, text_opacity_dragging: false, font_dragging: false, position_drag_axis: 0 } }
}
thread_local! { static STATE: RefCell<AppState> = RefCell::new(AppState::default()); }

fn main() {
    if std::env::args().any(|arg| arg == "--diagnostics") {
        unsafe {
            match PresentMon::load() {
                Some(pm) => {
                    println!("PresentMon API: connected");
                    println!("Intel GPU adapter: {:?}", pm.gpu_device_id);
                    println!("GPU telemetry available: usage={}, temp={}, clock={}, power={}, fan RPM={}, VRAM used={}",
                        pm.gpu_supported.contains(&METRIC_GPU_UTILIZATION), pm.gpu_supported.contains(&METRIC_GPU_TEMPERATURE),
                        pm.gpu_supported.contains(&METRIC_GPU_FREQUENCY), pm.gpu_supported.contains(&METRIC_GPU_POWER),
                        pm.gpu_supported.contains(&METRIC_GPU_FAN), pm.gpu_supported.contains(&METRIC_GPU_MEM_USED));
                    println!("System device: {:?}; CPU power available: {}; CPU temperature available: {}", pm.system_device_id,
                        pm.system_supported.contains(&METRIC_CPU_POWER), pm.system_supported.contains(&METRIC_CPU_TEMPERATURE));
                }
                None => println!("PresentMon API could not be loaded or opened."),
            }
        }
        return;
    }
    load_private_fonts();
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class_name: Vec<u16> = "ArcOverlayWindow\0".encode_utf16().collect();
        let wc = WNDCLASSW { style: CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(window_proc), hInstance: instance, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class_name.as_ptr(), ..zeroed() };
        RegisterClassW(&wc);
        let background_class: Vec<u16> = "ArcOverlayBackgroundWindow\0".encode_utf16().collect();
        let bwc = WNDCLASSW { style: CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(background_window_proc), hInstance: instance, lpszClassName: background_class.as_ptr(), ..zeroed() };
        RegisterClassW(&bwc);
        let settings_class: Vec<u16> = "ArcOverlaySettingsWindow\0".encode_utf16().collect();
        let swc = WNDCLASSW { style: CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(settings_window_proc), hInstance: instance, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: settings_class.as_ptr(), ..zeroed() };
        RegisterClassW(&swc);
        let config = OverlayConfig::load();
        let (width, height) = overlay_size(config);
        let x = if config.x < 0 { GetSystemMetrics(SM_CXSCREEN) - width - 24 } else { config.x };
        let background_hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, background_class.as_ptr(), background_class.as_ptr(), WS_POPUP, x, config.y, width, height, null_mut(), null_mut(), instance, null_mut());
        if background_hwnd.is_null() { return; }
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class_name.as_ptr(), class_name.as_ptr(), WS_POPUP, x, config.y, width, height, null_mut(), null_mut(), instance, null_mut());
        if hwnd.is_null() { DestroyWindow(background_hwnd); return; }
        SetLayeredWindowAttributes(background_hwnd, 0, config.opacity, LWA_ALPHA);
        SetLayeredWindowAttributes(hwnd, 0x000000, config.text_opacity, LWA_COLORKEY | LWA_ALPHA);
        let settings_x = (GetSystemMetrics(SM_CXSCREEN) - SETTINGS_WIDTH) / 2;
        let settings_y = (GetSystemMetrics(SM_CYSCREEN) - SETTINGS_HEIGHT) / 2;
        let settings_hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW, settings_class.as_ptr(), settings_class.as_ptr(), WS_POPUP, settings_x, settings_y, SETTINGS_WIDTH, SETTINGS_HEIGHT, hwnd, null_mut(), instance, null_mut());
        if settings_hwnd.is_null() { DestroyWindow(hwnd); return; }
        SetLayeredWindowAttributes(settings_hwnd, 0, 248, LWA_ALPHA);
        RegisterHotKey(hwnd, HOTKEY_ID, MOD_ALT, 0x52);
        RegisterHotKey(hwnd, QUIT_HOTKEY_ID, MOD_ALT | MOD_CONTROL, 0x51);
        RegisterHotKey(hwnd, SETTINGS_HOTKEY_ID, MOD_ALT, 0x5A);
        SetTimer(hwnd, TIMER_ID, 1000, None);
        ShowWindow(background_hwnd, SW_SHOWNOACTIVATE);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.overlay_hwnd = hwnd;
            s.background_hwnd = background_hwnd;
            s.settings_hwnd = settings_hwnd;
            s.presentmon = PresentMon::load();
            s.cpu_temp_supported = s.presentmon.as_ref().is_some_and(|pm| pm.system_supported.contains(&METRIC_CPU_TEMPERATURE));
            if s.presentmon.is_none() { s.status = "Intel PresentMon service/API not found".into(); }
            match cpu_temp::CpuTemp::open() {
                Ok(sensor) => { s.cpu_sensor = Some(sensor); s.cpu_sensor_message = "CPU sensor ready".into(); }
                Err(error) => s.cpu_sensor_message = if error.contains("not installed") { "CPU driver needed".into() } else if error.contains("Could not open") { "Run overlay as admin".into() } else { "CPU sensor unavailable".into() },
            }
        });
        let ask_to_install_presentmon = STATE.with(|s| s.borrow().presentmon.is_none());
        if ask_to_install_presentmon { prompt_and_install_presentmon(); }
        let ask_to_install = STATE.with(|s| !s.borrow().cpu_temp_supported && s.borrow().cpu_sensor.is_none() && s.borrow().cpu_sensor_message == "CPU driver needed");
        if ask_to_install { prompt_and_install_cpu_sensor(); }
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
        STATE.with(|s| drop(s.borrow_mut().presentmon.take()));
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY if wparam == HOTKEY_ID as usize => {
            let background = STATE.with(|s| s.borrow().background_hwnd);
            if IsWindowVisible(hwnd) != 0 { ShowWindow(hwnd, SW_HIDE); ShowWindow(background, SW_HIDE); } else { ShowWindow(background, SW_SHOWNOACTIVATE); ShowWindow(hwnd, SW_SHOWNOACTIVATE); }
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
        WM_TIMER if wparam == TIMER_ID => {
            // The PresentMon API is polled from the UI thread at 1 Hz.
            let fg = GetForegroundWindow();
            let mut pid = 0;
            if !fg.is_null() { GetWindowThreadProcessId(fg, &mut pid); }
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                if s.presentmon.is_none() {
                    s.presentmon_retry_ticks = s.presentmon_retry_ticks.saturating_add(1);
                    if s.presentmon_retry_ticks >= 5 {
                        s.presentmon_retry_ticks = 0;
                        s.presentmon = PresentMon::load();
                        if s.presentmon.is_some() { s.status = "Intel PresentMon connected".into(); }
                    }
                }
                if let Some((metrics, status)) = s.presentmon.as_mut().map(|pm| pm.sample(pid)) {
                    s.metrics = metrics;
                    s.status = status;
                }
                if s.metrics.cpu_temp.is_none() {
                    if let Some(sensor) = s.cpu_sensor.as_ref() {
                        s.metrics.cpu_temp = sensor.sample();
                        if s.metrics.cpu_temp.is_none() { s.cpu_sensor_message = "CPU sensor not ready".into(); }
                    } else {
                        s.cpu_sensor_retry_ticks = s.cpu_sensor_retry_ticks.saturating_add(1);
                        if s.cpu_sensor_retry_ticks >= 5 {
                            s.cpu_sensor_retry_ticks = 0;
                            match cpu_temp::CpuTemp::open() {
                                Ok(sensor) => { s.cpu_sensor = Some(sensor); s.cpu_sensor_message = "CPU sensor ready".into(); }
                                Err(error) => s.cpu_sensor_message = if error.contains("not installed") { "CPU driver needed".into() } else if error.contains("Could not open") { "Run overlay as admin".into() } else { "CPU sensor unavailable".into() },
                            }
                        }
                    }
                }
                s.metrics.cpu = cpu_usage(&mut s.cpu_last);
                s.metrics.ram = ram_usage();
            });
            InvalidateRect(hwnd, null_mut(), 1);
            0
        }
        WM_PAINT => { paint(hwnd); 0 }
        WM_DESTROY => { PostQuitMessage(0); 0 }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn background_window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let background = CreateSolidBrush(0x00131313);
            FillRect(hdc, &ps.rcPaint, background);
            DeleteObject(background as _);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn visible_metrics(config: OverlayConfig) -> Vec<(&'static str, Option<String>)> {
    let state = STATE.with(|s| s.borrow().metrics);
    let temp_msg = STATE.with(|s| s.borrow().cpu_sensor_message.clone());
    let all = [
        (config.fps, "FPS", state.fps.map(|v| format!("{v:.0}"))),
        (config.low_fps, "1% LOW", state.low_fps.map(|v| format!("{v:.0}"))),
        (config.frame_time, "FRAME TIME", state.frame_time.map(|v| format!("{v:.1} ms"))),
        (config.cpu, "CPU", state.cpu.map(|v| format!("{v:.0}%"))),
        (config.cpu_temp, "CPU TEMP", state.cpu_temp.map(|v| format!("{v:.0}°C")).or(Some(temp_msg))),
        (config.cpu_power, "CPU POWER", state.cpu_power.map(|v| format!("{v:.0} W"))),
        (config.gpu, "GPU", state.gpu.map(|v| format!("{v:.0}%"))),
        (config.temp, "GPU TEMP", state.temp.map(|v| format!("{v:.0}°C"))),
        (config.clock, "GPU CLOCK", state.gpu_clock.map(|v| format!("{v:.0} MHz"))),
        (config.power, "GPU POWER", state.gpu_power.map(|v| format!("{v:.0} W"))),
        (config.fan, "GPU FAN", state.fan.map(|v| format!("{v:.0} RPM"))),
        (config.vram, "VRAM", state.vram_used.map(|v| {
            const BYTES_PER_GB: f64 = 1024.0 * 1024.0 * 1024.0;
            match state.vram_total.filter(|total| *total > 0.0) {
                Some(total) => format!("{:.1} / {:.1} GB", v / BYTES_PER_GB, total / BYTES_PER_GB),
                None => format!("{:.1} GB", v / BYTES_PER_GB),
            }
        })),
        (config.ram, "RAM", state.ram.map(|v| format!("{v:.0}%"))),
    ];
    all.into_iter().filter_map(|(show, label, value)| show.then_some((label, value))).collect()
}

fn overlay_size(config: OverlayConfig) -> (i32, i32) {
    let count = visible_metrics(config).len().max(1) as i32;
    if config.horizontal {
        let char_width = (config.font_size as i32 * 8 / 14).max(5);
        let width = visible_metrics(config).iter().map(|(label, value)| {
            let value = value.as_deref().unwrap_or("--");
            (if config.labels { label.chars().count() as i32 * char_width + 8 } else { 0 })
                + value.chars().count() as i32 * char_width + 10
        }).sum::<i32>() + 16;
        (width.max(100), config.font_size as i32 + 20 + if config.title { 24 } else { 0 } + if config.status { 20 } else { 0 })
    } else {
        let row_height = config.font_size as i32 + if config.labels { 16 } else { 14 };
        let top = if config.title { 30 } else { 8 };
        let width = if config.labels { (config.font_size as i32 * 22 + 12).max(320) } else { (config.font_size as i32 * 15 + 12).max(240) };
        (width, top + count * row_height + 8 + if config.status { 20 } else { 0 })
    }
}

fn apply_overlay_config(save: bool) {
    let (config, hwnd, background, settings) = STATE.with(|s| { let s = s.borrow(); (s.config, s.overlay_hwnd, s.background_hwnd, s.settings_hwnd) });
    if save { config.save(); }
    if hwnd.is_null() { return; }
    let (width, height) = overlay_size(config);
    let x = if config.x < 0 { unsafe { GetSystemMetrics(SM_CXSCREEN) - width - 24 } } else { config.x };
    unsafe {
        SetLayeredWindowAttributes(background, 0, config.opacity, LWA_ALPHA);
        SetLayeredWindowAttributes(hwnd, 0x000000, config.text_opacity, LWA_COLORKEY | LWA_ALPHA);
        SetWindowPos(background, null_mut(), x, config.y, width, height, SWP_NOACTIVATE | SWP_NOZORDER);
        SetWindowPos(hwnd, null_mut(), x, config.y, width, height, SWP_NOACTIVATE | SWP_NOZORDER);
        InvalidateRect(hwnd, null_mut(), 1);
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
    if max <= 0 { 0 } else { (x.clamp(100, 500) - 100) * max / 400 }
}

fn position_slider_x(value: i32, max: i32) -> i32 {
    if max <= 0 { 100 } else { 100 + value.clamp(0, max) * 400 / max }
}

fn set_position_from_slider(axis: u8, slider_x: i32) {
    let config = STATE.with(|s| s.borrow().config);
    let (width, height) = overlay_size(config);
    let max_x = (unsafe { GetSystemMetrics(SM_CXSCREEN) } - width).max(0);
    let max_y = (unsafe { GetSystemMetrics(SM_CYSCREEN) } - height).max(-2);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if axis == 1 { s.config.x = position_at(slider_x, max_x); }
        else if axis == 2 { s.config.y = position_at(slider_x, max_y + 2) - 2; }
    });
    apply_overlay_config(false);
}

unsafe extern "system" fn settings_window_proc(hwnd: HWND, msg: u32, _wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let x = (lparam as u16 as i16) as i32;
    let y = ((lparam >> 16) as u16 as i16) as i32;
    match msg {
        WM_CLOSE => { ShowWindow(hwnd, SW_HIDE); 0 }
        WM_LBUTTONDOWN => {
            if (164..=188).contains(&y) {
                STATE.with(|s| s.borrow_mut().opacity_dragging = true);
                SetCapture(hwnd);
                STATE.with(|s| s.borrow_mut().config.opacity = opacity_at(x));
                apply_overlay_config(false);
            } else if (204..=224).contains(&y) {
                STATE.with(|s| s.borrow_mut().font_dragging = true);
                SetCapture(hwnd);
                STATE.with(|s| s.borrow_mut().config.font_size = font_size_at(x));
                apply_overlay_config(false);
            } else if (246..=268).contains(&y) {
                STATE.with(|s| s.borrow_mut().text_opacity_dragging = true);
                SetCapture(hwnd);
                STATE.with(|s| s.borrow_mut().config.text_opacity = opacity_at(x));
                apply_overlay_config(false);
            } else if (448..=468).contains(&y) {
                STATE.with(|s| s.borrow_mut().position_drag_axis = 1);
                SetCapture(hwnd);
                set_position_from_slider(1, x);
            } else if (496..=516).contains(&y) {
                STATE.with(|s| s.borrow_mut().position_drag_axis = 2);
                SetCapture(hwnd);
                set_position_from_slider(2, x);
            } else if (100..=136).contains(&y) && x < 280 {
                update_config(|c| c.horizontal = true);
            } else if (100..=136).contains(&y) && x >= 280 {
                update_config(|c| c.horizontal = false);
            } else if (280..=306).contains(&y) && x < 280 {
                choose_font(hwnd);
            } else if (280..=306).contains(&y) && x >= 280 {
                import_font(hwnd);
            } else if (310..=336).contains(&y) {
                update_config(|c| c.labels = !c.labels);
            } else if (340..=366).contains(&y) {
                update_config(|c| c.title = !c.title);
            } else if (370..=396).contains(&y) {
                update_config(|c| c.status = !c.status);
            } else if (542..=689).contains(&y) && x < 540 {
                let row = (y - 542) / 21;
                let col = usize::from(x >= 280);
                let index = (row as usize) * 2 + col;
                if index < 13 { update_config(|c| toggle_metric(c, index)); }
            } else if (704..=744).contains(&y) {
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
    let config = STATE.with(|s| s.borrow().config);
    let title_font = CreateFontW(26, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, "Segoe UI\0".encode_utf16().collect::<Vec<_>>().as_ptr());
    let body_font = CreateFontW(16, 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 5, 0, "Segoe UI\0".encode_utf16().collect::<Vec<_>>().as_ptr());
    let small_font = CreateFontW(13, 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 5, 0, "Segoe UI\0".encode_utf16().collect::<Vec<_>>().as_ptr());
    let old = SelectObject(hdc, title_font as _);
    SetTextColor(hdc, INTEL_BLUE);
    draw(hdc, 26, 20, "PERFORMANCE OVERLAY");
    SelectObject(hdc, body_font as _);
    SetTextColor(hdc, 0x00F2F2F2);
    draw(hdc, 28, 58, "Choose what appears in your game  ·  Alt+Z to close");
    draw(hdc, 28, 145, "OPACITY");
    SelectObject(hdc, small_font as _);
    let opacity_label = format!("{}%", config.opacity as u32 * 100 / 255);
    draw(hdc, 494, 145, &opacity_label);
    fill_box(hdc, 36, 174, 524, 180, 0x00383838);
    let knob_x = 36 + (config.opacity as i32 * 488 / 255);
    fill_box(hdc, 36, 174, knob_x.clamp(36, 524), 180, INTEL_BLUE);
    fill_box(hdc, knob_x - 6, 168, knob_x + 6, 186, INTEL_BLUE);
    SelectObject(hdc, body_font as _);
    draw(hdc, 28, 188, "FONT SIZE");
    SelectObject(hdc, small_font as _);
    draw(hdc, 494, 188, &format!("{} px", config.font_size));
    fill_box(hdc, 36, 210, 524, 216, 0x00383838);
    let font_knob_x = 36 + ((config.font_size.clamp(10, 24) as i32 - 10) * 488 / 14);
    fill_box(hdc, 36, 210, font_knob_x, 216, INTEL_BLUE);
    fill_box(hdc, font_knob_x - 6, 205, font_knob_x + 6, 221, INTEL_BLUE);
    SelectObject(hdc, body_font as _);
    draw(hdc, 28, 230, "TEXT OPACITY");
    SelectObject(hdc, small_font as _);
    draw(hdc, 494, 230, &format!("{}%", config.text_opacity as u32 * 100 / 255));
    fill_box(hdc, 36, 254, 524, 260, 0x00383838);
    let text_opacity_knob = 36 + (config.text_opacity as i32 * 488 / 255);
    fill_box(hdc, 36, 254, text_opacity_knob.clamp(36, 524), 260, INTEL_BLUE);
    fill_box(hdc, text_opacity_knob - 6, 248, text_opacity_knob + 6, 266, INTEL_BLUE);
    SelectObject(hdc, body_font as _);
    draw(hdc, 28, 78, "HUD STYLE");
    draw_option(hdc, 28, 99, 252, 135, "HORIZONTAL", config.horizontal);
    draw_option(hdc, 288, 99, 532, 135, "VERTICAL", !config.horizontal);
    draw(hdc, 28, 272, "FONT FACE");
    let face_name = face_wide_to_string(&config.font_face);
    let face_label = if face_name.chars().count() > 20 { format!("Font: {}…", face_name.chars().take(19).collect::<String>()) } else { format!("Font: {face_name}") };
    draw_option(hdc, 28, 280, 280, 306, &face_label, true);
    draw_option(hdc, 288, 280, 532, 306, "Install font file", true);
    draw_option(hdc, 28, 310, 532, 336, "Show metric labels", config.labels);
    draw_option(hdc, 28, 340, 532, 366, "Show title", config.title);
    draw_option(hdc, 28, 370, 532, 396, "Show status text", config.status);
    let (overlay_width, overlay_height) = overlay_size(config);
    let max_x = (GetSystemMetrics(SM_CXSCREEN) - overlay_width).max(0);
    let max_y = (GetSystemMetrics(SM_CYSCREEN) - overlay_height).max(-2);
    let current_x = if config.x < 0 { max_x.saturating_sub(24) } else { config.x.clamp(0, max_x) };
    let current_y = config.y.clamp(-2, max_y);
    SelectObject(hdc, body_font as _);
    SetTextColor(hdc, 0x00F2F2F2);
    draw(hdc, 28, 404, "HUD POSITION");
    SelectObject(hdc, small_font as _);
    draw(hdc, 28, 427, "X");
    draw(hdc, 28, 475, "Y");
    SetTextColor(hdc, INTEL_BLUE);
    draw(hdc, 470, 427, &format!("{current_x}px"));
    draw(hdc, 470, 475, &format!("{current_y}px"));
    fill_box(hdc, 100, 454, 500, 460, 0x00383838);
    fill_box(hdc, 100, 454, position_slider_x(current_x, max_x), 460, INTEL_BLUE);
    let x_knob = position_slider_x(current_x, max_x);
    fill_box(hdc, x_knob - 6, 449, x_knob + 6, 465, INTEL_BLUE);
    fill_box(hdc, 100, 502, 500, 508, 0x00383838);
    fill_box(hdc, 100, 502, position_slider_x(current_y + 2, max_y + 2), 508, INTEL_BLUE);
    let y_knob = position_slider_x(current_y + 2, max_y + 2);
    fill_box(hdc, y_knob - 6, 497, y_knob + 6, 513, INTEL_BLUE);
    SelectObject(hdc, body_font as _);
    SetTextColor(hdc, 0x00F2F2F2);
    draw(hdc, 28, 524, "METRICS");
    let names = ["FPS", "1% low", "Frame time", "CPU usage", "CPU temperature", "CPU power", "GPU usage", "GPU temperature", "GPU clock", "GPU power", "GPU fan", "VRAM", "System RAM"];
    let enabled = [config.fps, config.low_fps, config.frame_time, config.cpu, config.cpu_temp, config.cpu_power, config.gpu, config.temp, config.clock, config.power, config.fan, config.vram, config.ram];
    for i in 0..13 {
        let col = (i % 2) as i32;
        let row = (i / 2) as i32;
        draw_option(hdc, 28 + col * 260, 542 + row * 21, 252 + col * 260, 562 + row * 21, names[i], enabled[i]);
    }
    draw_option(hdc, 28, 704, 532, 744, "DONE", true);
    SelectObject(hdc, old);
    DeleteObject(title_font as _); DeleteObject(body_font as _); DeleteObject(small_font as _);
    EndPaint(hwnd, &ps);
}

unsafe fn draw_option(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, label: &str, enabled: bool) {
    let fill = if enabled { 0x00242424 } else { 0x001A1A1A };
    fill_box(hdc, left, top, right, bottom, fill);
    if enabled { fill_box(hdc, left, top, left + 3, bottom, INTEL_BLUE); }
    SetTextColor(hdc, if enabled { 0x00FFFFFF } else { 0x009A9A9A });
    draw(hdc, left + 12, top + 6, label);
    let mark = if enabled { "●" } else { "○" };
    SetTextColor(hdc, if enabled { INTEL_BLUE } else { 0x007A7A7A });
    draw(hdc, right - 24, top + 5, mark);
}

unsafe fn fill_box(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, color: u32) {
    let brush = CreateSolidBrush(color);
    let rect = windows_sys::Win32::Foundation::RECT { left, top, right, bottom };
    FillRect(hdc, &rect, brush);
    DeleteObject(brush as _);
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    // Black is the color key for this window; only text remains visible.
    let background = CreateSolidBrush(0x00000000);
    FillRect(hdc, &ps.rcPaint, background);
    DeleteObject(background as _);
    SetBkMode(hdc, TRANSPARENT as i32);
    let (status, config) = STATE.with(|s| { let s=s.borrow(); (s.status.clone(), s.config) });
    let items = visible_metrics(config);
    let (width, _) = overlay_size(config);
    let base_size = config.font_size.clamp(10, 24) as i32;
    let title_font = CreateFontW(base_size + 4, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 4, 0, config.font_face.as_ptr());
    let value_font = CreateFontW(base_size + 3, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 4, 0, config.font_face.as_ptr());
    let horizontal_font = CreateFontW(base_size, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 4, 0, config.font_face.as_ptr());
    let label_font = CreateFontW((base_size - 2).max(8), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 4, 0, config.font_face.as_ptr());
    let old = SelectObject(hdc, title_font as _);
    if config.horizontal {
        let mut x = 10;
        let y = if config.title { draw(hdc, 10, 5, "ARC PERFORMANCE"); 29 } else { 8 };
        for (label, value) in items.iter() {
            let shown = value.as_deref().unwrap_or("--");
            if config.labels {
                SelectObject(hdc, horizontal_font as _);
                SetTextColor(hdc, 0x00FFFFFF);
                draw(hdc, x, y, label);
                x += (label.chars().count() as i32 * 8) + 8;
            }
            SelectObject(hdc, horizontal_font as _);
            SetTextColor(hdc, 0x00FFFFFF);
            draw(hdc, x, y, shown);
            x += shown.chars().count() as i32 * 8 + 10;
        }
    } else {
        let top = if config.title { draw(hdc, 12, 7, "ARC PERFORMANCE"); 30 } else { 8 };
        for (i, (label, value)) in items.iter().enumerate() {
            let y = top + (i as i32) * if config.labels { 30 } else { 28 };
            if config.labels {
                SelectObject(hdc, label_font as _);
                SetTextColor(hdc, 0x00FFFFFF);
                draw(hdc, 12, y + 7, label);
                SelectObject(hdc, value_font as _);
                SetTextColor(hdc, 0x00FFFFFF);
                draw(hdc, width - 128, y, value.as_deref().unwrap_or("--"));
            } else {
                SelectObject(hdc, value_font as _);
                SetTextColor(hdc, 0x00FFFFFF);
                draw(hdc, 12, y, value.as_deref().unwrap_or("--"));
            }
        }
    }
    if config.status {
        SelectObject(hdc, label_font as _);
        SetTextColor(hdc, 0x007D8C96);
        let (_, height) = overlay_size(config);
        draw(hdc, 12, height - 17, &status);
    }
    SelectObject(hdc, old);
    DeleteObject(title_font as _); DeleteObject(value_font as _); DeleteObject(horizontal_font as _); DeleteObject(label_font as _);
    EndPaint(hwnd, &ps);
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
#[link(name = "shell32")]
unsafe extern "system" { fn ShellExecuteW(hwnd: HWND, operation: *const u16, file: *const u16, parameters: *const u16, directory: *const u16, show: i32) -> *mut c_void; }

fn prompt_and_install_cpu_sensor() {
    const MB_YESNO: u32 = 0x0004;
    const MB_ICONINFORMATION: u32 = 0x0040;
    const IDYES: i32 = 6;
    let prompt = "To read CPU temperature on this PC, Arc Overlay needs the official PawnIO sensor driver. It is a signed Windows driver; Windows will ask for administrator approval. It installs once, and no other monitoring app needs to run. Some game anti-cheat systems may block sensor drivers. If you decline, the overlay still runs without CPU temperature. Install now?";
    let answer = unsafe { MessageBoxW(null_mut(), wide(prompt).as_ptr(), wide("Arc Overlay CPU sensor").as_ptr(), MB_YESNO | MB_ICONINFORMATION) };
    if answer != IDYES { return; }

    let installer = std::env::temp_dir().join("ArcOverlay-PawnIO-setup.exe");
    if std::fs::write(&installer, cpu_temp::PAWNIO_SETUP).is_err() {
        STATE.with(|s| s.borrow_mut().cpu_sensor_message = "Could not prepare sensor driver".into());
        return;
    }
    use std::os::windows::ffi::OsStrExt;
    let file: Vec<u16> = installer.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb = wide("runas");
    let launched = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) } as usize;
    if launched <= 32 {
        STATE.with(|s| s.borrow_mut().cpu_sensor_message = "Could not start driver setup".into());
    } else {
        STATE.with(|s| s.borrow_mut().cpu_sensor_message = "Finish driver setup".into());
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

fn prompt_and_install_presentmon() {
    const MB_YESNO: u32 = 0x0004;
    const MB_ICONINFORMATION: u32 = 0x0040;
    const IDYES: i32 = 6;
    let prompt = "FPS and Intel GPU readings need the Intel PresentMon service, which is not installed. Arc Overlay can download and launch Intel's official installer for you. It downloads about 170 MB, requires an internet connection, and Windows will ask for administrator approval. Intel's installer may also add its own capture app; Arc Overlay only needs the service, and you do not need to open that app. Install now?";
    let answer = unsafe { MessageBoxW(null_mut(), wide(prompt).as_ptr(), wide("Intel PresentMon required").as_ptr(), MB_YESNO | MB_ICONINFORMATION) };
    if answer != IDYES { return; }

    let script = format!(r#"$ErrorActionPreference = 'Stop'
$msi = Join-Path $env:TEMP 'ArcOverlay-PresentMon-2.6.1.msi'
try {{
    Write-Host 'Downloading Intel PresentMon (about 170 MB)...'
    Invoke-WebRequest -UseBasicParsing -Uri '{PRESENTMON_MSI_URL}' -OutFile $msi
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $msi).Hash.ToLowerInvariant()
    if ($actual -ne '{PRESENTMON_MSI_SHA256}') {{ throw 'The downloaded Intel installer failed its SHA-256 check.' }}
    $signature = Get-AuthenticodeSignature -LiteralPath $msi
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notlike '*Intel Corporation*') {{ throw 'The downloaded installer does not have a valid Intel signature.' }}
    $arguments = '/i "' + $msi + '" /passive /norestart'
    $process = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList $arguments -Wait -PassThru
    exit $process.ExitCode
}} catch {{
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'Arc Overlay setup', 'OK', 'Error') | Out-Null
    exit 1
}} finally {{
    if (Test-Path -LiteralPath $msi) {{ Remove-Item -LiteralPath $msi -Force }}
}}
"#);
    let script_path = std::env::temp_dir().join("ArcOverlay-InstallPresentMon.ps1");
    if std::fs::write(&script_path, script).is_err() {
        STATE.with(|s| s.borrow_mut().status = "Could not prepare Intel installer".into());
        return;
    }
    let powershell = std::env::var_os("SystemRoot").map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    use std::os::windows::ffi::OsStrExt;
    let file: Vec<u16> = powershell.as_os_str().encode_wide().chain(Some(0)).collect();
    let script_arg = format!("-NoProfile -WindowStyle Normal -ExecutionPolicy Bypass -File \"{}\"", script_path.display());
    let args = wide(&script_arg);
    let verb = wide("runas");
    let launched = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), args.as_ptr(), std::ptr::null(), 1) } as usize;
    if launched <= 32 {
        STATE.with(|s| s.borrow_mut().status = "Could not start Intel installer".into());
    } else {
        STATE.with(|s| s.borrow_mut().status = "Installing Intel PresentMon".into());
    }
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

