use libloading::Library;
use std::{ffi::c_void, ptr::null_mut};

const CTL_RESULT_SUCCESS: u32 = 0;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CtlAppId {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CtlInitArgs {
    size: u32,
    version: u8,
    app_version: u32,
    flags: u32,
    supported_version: u32,
    app_id: CtlAppId,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CtlOcTelemetryItem {
    supported: u8,
    units: i32,
    data_type: i32,
    raw: u64,
}

impl CtlOcTelemetryItem {
    fn as_f64(&self) -> Option<f64> {
        if self.supported == 0 {
            return None;
        }
        // ctl_data_type_t: 0=INT8, 1=UINT8, 2=INT16, 3=UINT16, 4=INT32, 5=UINT32,
        // 6=INT64, 7=UINT64, 8=FLOAT, 9=DOUBLE
        let val = match self.data_type {
            0 => (self.raw as i8) as f64,
            1 => (self.raw as u8) as f64,
            2 => (self.raw as i16) as f64,
            3 => (self.raw as u16) as f64,
            4 => (self.raw as i32) as f64,
            5 => (self.raw as u32) as f64,
            6 => (self.raw as i64) as f64,
            7 => self.raw as f64,
            8 => f32::from_bits(self.raw as u32) as f64,
            9 => f64::from_bits(self.raw),
            _ => f64::from_bits(self.raw),
        };
        val.is_finite().then_some(val)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CtlPsuInfo {
    supported: u8,
    psu_type: i32,
    energy_counter: CtlOcTelemetryItem,
    voltage: CtlOcTelemetryItem,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CtlPowerTelemetry {
    size: u32,
    version: u8,
    time_stamp: CtlOcTelemetryItem,
    gpu_energy_counter: CtlOcTelemetryItem,
    gpu_voltage: CtlOcTelemetryItem,
    gpu_current_clock_frequency: CtlOcTelemetryItem,
    gpu_current_temperature: CtlOcTelemetryItem,
    global_activity_counter: CtlOcTelemetryItem,
    render_compute_activity_counter: CtlOcTelemetryItem,
    media_activity_counter: CtlOcTelemetryItem,
    gpu_power_limited: u8,
    gpu_temperature_limited: u8,
    gpu_current_limited: u8,
    gpu_voltage_limited: u8,
    gpu_utilization_limited: u8,
    vram_energy_counter: CtlOcTelemetryItem,
    vram_voltage: CtlOcTelemetryItem,
    vram_current_clock_frequency: CtlOcTelemetryItem,
    vram_current_effective_frequency: CtlOcTelemetryItem,
    vram_read_bandwidth_counter: CtlOcTelemetryItem,
    vram_write_bandwidth_counter: CtlOcTelemetryItem,
    vram_current_temperature: CtlOcTelemetryItem,
    vram_power_limited: u8,
    vram_temperature_limited: u8,
    vram_current_limited: u8,
    vram_voltage_limited: u8,
    vram_utilization_limited: u8,
    total_card_energy_counter: CtlOcTelemetryItem,
    psu: [CtlPsuInfo; 5],
    fan_speed: [CtlOcTelemetryItem; 5],
}

type CtlInitFn = unsafe extern "system" fn(*mut CtlInitArgs, *mut *mut c_void) -> u32;
type CtlCloseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type CtlEnumDevicesFn = unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut c_void) -> u32;
type CtlPowerTelemetryGetFn = unsafe extern "system" fn(*mut c_void, *mut CtlPowerTelemetry) -> u32;

#[derive(Clone, Copy, Default)]
pub struct GpuSample {
    pub usage: Option<f64>,
    pub temp: Option<f64>,
    pub clock_mhz: Option<f64>,
    pub power_w: Option<f64>,
    pub fan_rpm: Option<f64>,
    pub vram_used: Option<f64>,
    pub vram_total: Option<f64>,
}

struct IgclSession {
    _dll: Library,
    api: *mut c_void,
    device: *mut c_void,
    close: CtlCloseFn,
    get_telemetry: CtlPowerTelemetryGetFn,
    prev_timestamp: Option<f64>,
    prev_energy: Option<f64>,
    prev_activity: Option<f64>,
    last_power_w: Option<f64>,
    last_usage: Option<f64>,
}

impl IgclSession {
    unsafe fn open() -> Option<Self> {
        let dll = Library::new("ControlLib.dll")
            .or_else(|_| Library::new(r"C:\Windows\System32\ControlLib.dll"))
            .ok()?;
        let init = *dll.get::<CtlInitFn>(b"ctlInit\0").ok()?;
        let close = *dll.get::<CtlCloseFn>(b"ctlClose\0").ok()?;
        let enum_devices = *dll.get::<CtlEnumDevicesFn>(b"ctlEnumerateDevices\0").ok()?;
        let get_telemetry = *dll.get::<CtlPowerTelemetryGetFn>(b"ctlPowerTelemetryGet\0").ok()?;

        let mut args = CtlInitArgs {
            size: std::mem::size_of::<CtlInitArgs>() as u32,
            version: 0,
            app_version: (1 << 16) | 1,
            flags: 0,
            supported_version: 0,
            app_id: CtlAppId::default(),
        };
        let mut api = null_mut();
        if init(&mut args, &mut api) != CTL_RESULT_SUCCESS || api.is_null() {
            return None;
        }
        let mut count: u32 = 0;
        if enum_devices(api, &mut count, null_mut()) != CTL_RESULT_SUCCESS || count == 0 {
            close(api);
            return None;
        }
        let mut devices = vec![null_mut(); count as usize];
        if enum_devices(api, &mut count, devices.as_mut_ptr()) != CTL_RESULT_SUCCESS || count == 0 {
            close(api);
            return None;
        }
        // Pick the device whose telemetry reports the most active sensors (prefers discrete Intel Arc).
        let mut best_device = devices[0];
        let mut best_score = 0usize;
        for &dev in devices.iter().take(count as usize) {
            if dev.is_null() {
                continue;
            }
            let mut tel = CtlPowerTelemetry {
                size: std::mem::size_of::<CtlPowerTelemetry>() as u32,
                ..Default::default()
            };
            if get_telemetry(dev, &mut tel) == CTL_RESULT_SUCCESS {
                let score = usize::from(tel.gpu_current_temperature.supported != 0)
                    + usize::from(tel.gpu_current_clock_frequency.supported != 0)
                    + usize::from(tel.gpu_energy_counter.supported != 0 || tel.total_card_energy_counter.supported != 0)
                    + usize::from(tel.global_activity_counter.supported != 0)
                    + usize::from(tel.fan_speed.iter().any(|f| f.supported != 0)) * 2;
                if score > best_score {
                    best_score = score;
                    best_device = dev;
                }
            }
        }

        let mut session = Self {
            _dll: dll,
            api,
            device: best_device,
            close,
            get_telemetry,
            prev_timestamp: None,
            prev_energy: None,
            prev_activity: None,
            last_power_w: None,
            last_usage: None,
        };
        // Seed initial energy and activity baselines so the first timer tick computes power and usage.
        let _ = session.sample_igcl();
        Some(session)
    }

    unsafe fn sample_igcl(&mut self) -> (Option<f64>, Option<f64>, Option<f64>, Option<f64>, Option<f64>) {
        let mut tel = CtlPowerTelemetry {
            size: std::mem::size_of::<CtlPowerTelemetry>() as u32,
            ..Default::default()
        };
        if (self.get_telemetry)(self.device, &mut tel) != CTL_RESULT_SUCCESS {
            return (self.last_usage, None, None, self.last_power_w, None);
        }

        let temp = tel.gpu_current_temperature.as_f64().filter(|v| (0.0..=150.0).contains(v));
        let clock = tel.gpu_current_clock_frequency.as_f64().filter(|v| (0.0..=10_000.0).contains(v));
        let fan = tel
            .fan_speed
            .iter()
            .find_map(|f| f.as_f64().filter(|v| (0.0..=20_000.0).contains(v)));

        let energy = tel
            .total_card_energy_counter
            .as_f64()
            .or_else(|| tel.gpu_energy_counter.as_f64());
        let activity = tel
            .global_activity_counter
            .as_f64()
            .or_else(|| tel.render_compute_activity_counter.as_f64());
        let ts = tel.time_stamp.as_f64();

        if let (Some(now_ts), Some(prev_ts)) = (ts, self.prev_timestamp) {
            let dt = now_ts - prev_ts;
            if dt >= 0.05 {
                if let (Some(now_e), Some(prev_e)) = (energy, self.prev_energy) {
                    let de = now_e - prev_e;
                    if de >= 0.0 {
                        let watts = de / dt;
                        if watts.is_finite() && (0.0..=1000.0).contains(&watts) {
                            self.last_power_w = Some(watts);
                        }
                    }
                }
                if let (Some(now_a), Some(prev_a)) = (activity, self.prev_activity) {
                    let da = now_a - prev_a;
                    if da >= 0.0 {
                        let pct = (100.0 * da / dt).clamp(0.0, 100.0);
                        if pct.is_finite() {
                            self.last_usage = Some(pct);
                        }
                    }
                }
                self.prev_timestamp = Some(now_ts);
                self.prev_energy = energy;
                self.prev_activity = activity;
            }
        } else if let Some(now_ts) = ts {
            self.prev_timestamp = Some(now_ts);
            self.prev_energy = energy;
            self.prev_activity = activity;
        }

        (self.last_usage, temp, clock, self.last_power_w, fan)
    }
}

impl Drop for IgclSession {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.api);
        }
    }
}

struct VramAdapter {
    luid_low: u32,
    luid_high: i32,
    dedicated_total: u64,
    segment_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn D3DKMTQueryStatistics(stats: *mut c_void) -> i32;
}

impl VramAdapter {
    unsafe fn detect_intel() -> Option<Self> {
        let dxgi = Library::new("dxgi.dll").ok()?;
        type CreateFactory1Fn = unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32;
        let create_factory = *dxgi.get::<CreateFactory1Fn>(b"CreateDXGIFactory1\0").ok()?;
        // IID_IDXGIFactory1: {770aae78-f26f-4dba-a829-253c83d1b387}
        let iid = Guid {
            d1: 0x770a_ae78,
            d2: 0xf26f,
            d3: 0x4dba,
            d4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
        };
        let mut factory: *mut c_void = null_mut();
        if create_factory(&iid, &mut factory) != 0 || factory.is_null() {
            return None;
        }

        type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
        type EnumAdapters1Fn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
        type GetDesc1Fn = unsafe extern "system" fn(*mut c_void, *mut u8) -> i32;

        let fac_vtbl = *(factory as *const *const *const c_void);
        let fac_release: ReleaseFn = std::mem::transmute(*fac_vtbl.add(2));
        let enum_adapters1: EnumAdapters1Fn = std::mem::transmute(*fac_vtbl.add(12));

        let mut best: Option<Self> = None;
        for index in 0..16u32 {
            let mut adapter: *mut c_void = null_mut();
            if enum_adapters1(factory, index, &mut adapter) != 0 || adapter.is_null() {
                break;
            }
            let ad_vtbl = *(adapter as *const *const *const c_void);
            let ad_release: ReleaseFn = std::mem::transmute(*ad_vtbl.add(2));
            let get_desc1: GetDesc1Fn = std::mem::transmute(*ad_vtbl.add(10));

            let mut desc = [0u8; 320];
            if get_desc1(adapter, desc.as_mut_ptr()) == 0 {
                // DXGI_ADAPTER_DESC1 (x64): Description[128 WCHAR]=0..256, VendorId=256..260,
                // DedicatedVideoMemory=272..280, AdapterLuid=296..304.
                let vendor = u32::from_ne_bytes(desc[256..260].try_into().unwrap_or([0; 4]));
                let dedicated_total = u64::from_ne_bytes(desc[272..280].try_into().unwrap_or([0; 8]));
                let luid_low = u32::from_ne_bytes(desc[296..300].try_into().unwrap_or([0; 4]));
                let luid_high = i32::from_ne_bytes(desc[300..304].try_into().unwrap_or([0; 4]));
                if vendor == 0x8086 {
                    let segs = query_adapter_segment_count(luid_low, luid_high);
                    let replace = best
                        .as_ref()
                        .is_none_or(|b| dedicated_total > b.dedicated_total);
                    if replace {
                        best = Some(Self {
                            luid_low,
                            luid_high,
                            dedicated_total,
                            segment_count: segs,
                        });
                    }
                }
            }
            ad_release(adapter);
        }
        fac_release(factory);
        best
    }

    unsafe fn sample_vram(&self) -> (Option<f64>, Option<f64>) {
        if self.segment_count == 0 {
            return (None, (self.dedicated_total > 0).then_some(self.dedicated_total as f64));
        }
        let mut buf = [0u8; 1024];
        let mut dedicated_used: u64 = 0;
        let mut dedicated_found = false;
        let mut fallback_used: u64 = 0;
        for seg in 0..self.segment_count.min(32) {
            buf.fill(0);
            // D3DKMT_QUERYSTATISTICS (x64): Type=3 (SEGMENT) at 0, AdapterLuid at 4..12,
            // QueryResult at 24..800, QuerySegment.SegmentId at 800..804.
            buf[0..4].copy_from_slice(&3i32.to_ne_bytes());
            buf[4..8].copy_from_slice(&self.luid_low.to_ne_bytes());
            buf[8..12].copy_from_slice(&self.luid_high.to_ne_bytes());
            buf[800..804].copy_from_slice(&seg.to_ne_bytes());
            if D3DKMTQueryStatistics(buf.as_mut_ptr().cast()) != 0 {
                continue;
            }
            let bytes_committed = u64::from_ne_bytes(buf[32..40].try_into().unwrap_or([0; 8]));
            let bytes_resident = u64::from_ne_bytes(buf[40..48].try_into().unwrap_or([0; 8]));
            let aperture = u32::from_ne_bytes(buf[64..68].try_into().unwrap_or([0; 4]));
            let used = bytes_resident.max(bytes_committed);
            if aperture == 0 {
                dedicated_found = true;
                dedicated_used = dedicated_used.saturating_add(used);
            } else if seg == 0 {
                fallback_used = used;
            }
        }
        let used = if dedicated_found {
            Some(dedicated_used as f64)
        } else if fallback_used > 0 {
            Some(fallback_used as f64)
        } else {
            None
        };
        let total = (self.dedicated_total > 0).then_some(self.dedicated_total as f64);
        (used, total)
    }
}

unsafe fn query_adapter_segment_count(luid_low: u32, luid_high: i32) -> u32 {
    let mut buf = [0u8; 1024];
    // D3DKMT_QUERYSTATISTICS_ADAPTER = 0; NbSegments is the first u32 of QueryResult (offset 24).
    buf[4..8].copy_from_slice(&luid_low.to_ne_bytes());
    buf[8..12].copy_from_slice(&luid_high.to_ne_bytes());
    if D3DKMTQueryStatistics(buf.as_mut_ptr().cast()) != 0 {
        return 0;
    }
    u32::from_ne_bytes(buf[24..28].try_into().unwrap_or([0; 4]))
}

pub struct IntelGpu {
    igcl: Option<IgclSession>,
    vram: Option<VramAdapter>,
}

impl IntelGpu {
    pub unsafe fn open() -> Option<Self> {
        let igcl = IgclSession::open();
        let vram = VramAdapter::detect_intel();
        if igcl.is_none() && vram.is_none() {
            return None;
        }
        Some(Self { igcl, vram })
    }

    pub fn is_igcl_connected(&self) -> bool {
        self.igcl.is_some()
    }

    pub fn is_vram_connected(&self) -> bool {
        self.vram.is_some()
    }

    pub unsafe fn sample(&mut self) -> GpuSample {
        let mut out = GpuSample::default();
        if let Some(igcl) = self.igcl.as_mut() {
            let (usage, temp, clock, power, fan) = igcl.sample_igcl();
            out.usage = usage;
            out.temp = temp;
            out.clock_mhz = clock;
            out.power_w = power;
            out.fan_rpm = fan;
        }
        if let Some(vram) = self.vram.as_ref() {
            let (used, total) = vram.sample_vram();
            out.vram_used = used;
            out.vram_total = total;
        }
        out
    }
}
