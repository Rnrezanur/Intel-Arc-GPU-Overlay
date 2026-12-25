use libloading::Library;
use std::{ffi::c_void, mem::{size_of, zeroed}, ptr::{null, null_mut}, time::Instant};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
        System::IO::DeviceIoControl,
    },
};

// GUID_DEVICE_ENERGY_METER {45BD8344-7ED6-49CF-A440-C276C933B053}
const GUID_DEVICE_ENERGY_METER: GUID = GUID {
    data1: 0x45BD_8344,
    data2: 0x7ED6,
    data3: 0x49CF,
    data4: [0xA4, 0x40, 0xC2, 0x76, 0xC9, 0x33, 0xB0, 0x53],
};

const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;
const GENERIC_READ: u32 = 0x8000_0000;

const IOCTL_EMI_GET_VERSION: u32 = 0x0022_4000;
const IOCTL_EMI_GET_METADATA_SIZE: u32 = 0x0022_4004;
const IOCTL_EMI_GET_METADATA: u32 = 0x0022_4008;
const IOCTL_EMI_GET_MEASUREMENT: u32 = 0x0022_400C;

#[repr(C)]
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: GUID,
    flags: u32,
    reserved: usize,
}

type SetupDiGetClassDevsWFn = unsafe extern "system" fn(*const GUID, *const u16, *mut c_void, u32) -> HANDLE;
type SetupDiEnumDeviceInterfacesFn =
    unsafe extern "system" fn(HANDLE, *mut c_void, *const GUID, u32, *mut SpDeviceInterfaceData) -> i32;
type SetupDiGetDeviceInterfaceDetailWFn = unsafe extern "system" fn(
    HANDLE,
    *mut SpDeviceInterfaceData,
    *mut c_void,
    u32,
    *mut u32,
    *mut c_void,
) -> i32;
type SetupDiDestroyDeviceInfoListFn = unsafe extern "system" fn(HANDLE) -> i32;

struct EmiMeter {
    handle: HANDLE,
    channel_count: usize,
    channel_index: usize,
    last_sample: Option<(u64, u64, Instant)>,
    last_power_w: Option<f64>,
}

impl EmiMeter {
    unsafe fn open() -> Option<Self> {
        let paths = enumerate_emi_devices();
        let mut fallback: Option<Self> = None;

        for path in paths {
            let handle = CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                continue;
            }
            let Some((version, channels)) = inspect_emi_device(handle) else {
                CloseHandle(handle);
                continue;
            };
            if version == 2 && !channels.is_empty() {
                // Prefer the CPU package power channel (e.g., RAPL_Package0_PKG, not per-core channels).
                if let Some(pkg_idx) = channels.iter().position(|name| {
                    let up = name.to_ascii_uppercase();
                    up.ends_with("_PKG") || (up.contains("PKG") && !up.contains("CORE"))
                }) {
                    if let Some(prev) = fallback.take() {
                        drop(prev);
                    }
                    let mut meter = Self {
                        handle,
                        channel_count: channels.len(),
                        channel_index: pkg_idx,
                        last_sample: None,
                        last_power_w: None,
                    };
                    let _ = meter.sample_power();
                    return Some(meter);
                }
                // Otherwise keep the first PP0 / CPU channel as a fallback.
                if fallback.is_none() {
                    if let Some(idx) = channels.iter().position(|name| {
                        let up = name.to_ascii_uppercase();
                        up.contains("PP0") || up.contains("CORE") || up.contains("CPU")
                    }) {
                        let mut meter = Self {
                            handle,
                            channel_count: channels.len(),
                            channel_index: idx,
                            last_sample: None,
                            last_power_w: None,
                        };
                        let _ = meter.sample_power();
                        fallback = Some(meter);
                        continue;
                    }
                }
            } else if version == 1 && fallback.is_none() {
                let mut meter = Self {
                    handle,
                    channel_count: 1,
                    channel_index: 0,
                    last_sample: None,
                    last_power_w: None,
                };
                let _ = meter.sample_power();
                fallback = Some(meter);
                continue;
            }
            CloseHandle(handle);
        }

        fallback
    }

    unsafe fn sample_power(&mut self) -> Option<f64> {
        let mut buf = vec![0u64; self.channel_count.max(1) * 2];
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            self.handle,
            IOCTL_EMI_GET_MEASUREMENT,
            null(),
            0,
            buf.as_mut_ptr().cast(),
            (buf.len() * size_of::<u64>()) as u32,
            &mut returned,
            null_mut(),
        );
        if ok == 0 || (returned as usize) < (self.channel_index + 1) * 16 {
            return self.last_power_w;
        }
        let energy_pwh = buf[self.channel_index * 2];
        let time_100ns = buf[self.channel_index * 2 + 1];
        let now = Instant::now();

        let Some((prev_e, prev_t, prev_instant)) = self.last_sample else {
            self.last_sample = Some((energy_pwh, time_100ns, now));
            return None;
        };
        let dt_wall = now.duration_since(prev_instant).as_secs_f64();
        if dt_wall < 0.1 {
            return self.last_power_w;
        }
        self.last_sample = Some((energy_pwh, time_100ns, now));
        if energy_pwh == 0 && prev_e == 0 {
            return None;
        }
        let de_pwh = energy_pwh.wrapping_sub(prev_e) as f64;
        let dt_ticks = time_100ns.wrapping_sub(prev_t) as f64;
        // 1 pWh = 3.6e-9 J; 1 tick = 100 ns = 1e-7 s => (de_pwh * 0.036) / dt_ticks.
        let watts = if dt_ticks > 0.0 {
            (de_pwh * 0.036) / dt_ticks
        } else {
            (de_pwh * 3.6e-9) / dt_wall
        };
        if watts.is_finite() && (0.0..=1000.0).contains(&watts) {
            self.last_power_w = Some(watts);
            Some(watts)
        } else {
            self.last_power_w
        }
    }
}

impl Drop for EmiMeter {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                CloseHandle(self.handle);
            }
        }
    }
}

unsafe fn enumerate_emi_devices() -> Vec<Vec<u16>> {
    let mut paths = Vec::new();
    let Ok(dll) = Library::new("setupapi.dll") else {
        return paths;
    };
    let Ok(get_class_devs) = dll.get::<SetupDiGetClassDevsWFn>(b"SetupDiGetClassDevsW\0") else {
        return paths;
    };
    let Ok(enum_ifaces) = dll.get::<SetupDiEnumDeviceInterfacesFn>(b"SetupDiEnumDeviceInterfaces\0") else {
        return paths;
    };
    let Ok(get_detail) = dll.get::<SetupDiGetDeviceInterfaceDetailWFn>(b"SetupDiGetDeviceInterfaceDetailW\0") else {
        return paths;
    };
    let Ok(destroy_list) = dll.get::<SetupDiDestroyDeviceInfoListFn>(b"SetupDiDestroyDeviceInfoList\0") else {
        return paths;
    };

    let dev_info = get_class_devs(
        &GUID_DEVICE_ENERGY_METER,
        null(),
        null_mut(),
        DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
    );
    if dev_info == INVALID_HANDLE_VALUE || dev_info.is_null() {
        return paths;
    }

    for idx in 0..64u32 {
        let mut iface: SpDeviceInterfaceData = zeroed();
        iface.cb_size = size_of::<SpDeviceInterfaceData>() as u32;
        if enum_ifaces(dev_info, null_mut(), &GUID_DEVICE_ENERGY_METER, idx, &mut iface) == 0 {
            break;
        }
        let mut required = 0u32;
        let _ = get_detail(dev_info, &mut iface, null_mut(), 0, &mut required, null_mut());
        if required <= 4 || required > 4096 {
            continue;
        }
        let mut detail = vec![0u8; required as usize];
        // On x64, SP_DEVICE_INTERFACE_DETAIL_DATA_W.cbSize is 8 (4-byte cbSize + 2-byte WCHAR + 2-byte pad).
        let cb_size: u32 = if size_of::<usize>() == 8 { 8 } else { 6 };
        detail[0..4].copy_from_slice(&cb_size.to_ne_bytes());
        if get_detail(
            dev_info,
            &mut iface,
            detail.as_mut_ptr().cast(),
            required,
            null_mut(),
            null_mut(),
        ) != 0
        {
            let mut wide = Vec::new();
            let mut off = 4usize;
            while off + 2 <= detail.len() {
                let u = u16::from_ne_bytes([detail[off], detail[off + 1]]);
                wide.push(u);
                if u == 0 {
                    break;
                }
                off += 2;
            }
            if wide.len() > 1 {
                if *wide.last().unwrap_or(&1) != 0 {
                    wide.push(0);
                }
                paths.push(wide);
            }
        }
    }
    destroy_list(dev_info);
    paths
}

unsafe fn inspect_emi_device(handle: HANDLE) -> Option<(u16, Vec<String>)> {
    let mut version = 0u16;
    let mut returned = 0u32;
    if DeviceIoControl(
        handle,
        IOCTL_EMI_GET_VERSION,
        null(),
        0,
        (&mut version as *mut u16).cast(),
        size_of::<u16>() as u32,
        &mut returned,
        null_mut(),
    ) == 0
    {
        return None;
    }
    if version == 1 {
        return Some((1, vec!["EMI_V1".into()]));
    }
    if version != 2 {
        return None;
    }

    let mut meta_size = 0u32;
    if DeviceIoControl(
        handle,
        IOCTL_EMI_GET_METADATA_SIZE,
        null(),
        0,
        (&mut meta_size as *mut u32).cast(),
        size_of::<u32>() as u32,
        &mut returned,
        null_mut(),
    ) == 0
        || meta_size < 68
        || meta_size > 65_536
    {
        return None;
    }

    let mut meta = vec![0u8; meta_size as usize];
    if DeviceIoControl(
        handle,
        IOCTL_EMI_GET_METADATA,
        null(),
        0,
        meta.as_mut_ptr().cast(),
        meta_size,
        &mut returned,
        null_mut(),
    ) == 0
    {
        return None;
    }

    let channel_count = u16::from_ne_bytes([meta[66], meta[67]]) as usize;
    let mut channels = Vec::with_capacity(channel_count);
    let mut off = 68usize;
    for _ in 0..channel_count {
        if off + 6 > meta.len() {
            break;
        }
        let name_bytes = u16::from_ne_bytes([meta[off + 4], meta[off + 5]]) as usize;
        let name_start = off + 6;
        let name_end = (name_start + name_bytes).min(meta.len());
        let units: Vec<u16> = meta[name_start..name_end]
            .chunks_exact(2)
            .map(|c| u16::from_ne_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        channels.push(String::from_utf16_lossy(&units));
        off = name_start + name_bytes;
    }
    Some((2, channels))
}

// Native Windows ACPI Thermal Zone reader via pdh.dll (works on laptops and ACPI-enabled boards).
const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCounterValueItemW {
    sz_name: *mut u16,
    c_status: u32,
    _pad: u32,
    double_value: f64,
}

type PdhOpenQueryWFn = unsafe extern "system" fn(*const u16, usize, *mut HANDLE) -> u32;
type PdhAddEnglishCounterWFn = unsafe extern "system" fn(HANDLE, *const u16, usize, *mut HANDLE) -> u32;
type PdhCollectQueryDataFn = unsafe extern "system" fn(HANDLE) -> u32;
type PdhGetFormattedCounterArrayWFn = unsafe extern "system" fn(
    HANDLE,
    u32,
    *mut u32,
    *mut u32,
    *mut PdhFmtCounterValueItemW,
) -> u32;
type PdhCloseQueryFn = unsafe extern "system" fn(HANDLE) -> u32;

struct AcpiThermal {
    _dll: Library,
    query: HANDLE,
    counter: HANDLE,
    high_precision: bool,
    collect: PdhCollectQueryDataFn,
    get_array: PdhGetFormattedCounterArrayWFn,
    close: PdhCloseQueryFn,
}

impl AcpiThermal {
    unsafe fn open() -> Option<Self> {
        let dll = Library::new("pdh.dll").ok()?;
        let open_query = *dll.get::<PdhOpenQueryWFn>(b"PdhOpenQueryW\0").ok()?;
        let add_counter = *dll.get::<PdhAddEnglishCounterWFn>(b"PdhAddEnglishCounterW\0").ok()?;
        let collect = *dll.get::<PdhCollectQueryDataFn>(b"PdhCollectQueryData\0").ok()?;
        let get_array = *dll
            .get::<PdhGetFormattedCounterArrayWFn>(b"PdhGetFormattedCounterArrayW\0")
            .ok()?;
        let close = *dll.get::<PdhCloseQueryFn>(b"PdhCloseQuery\0").ok()?;

        let mut query: HANDLE = null_mut();
        if open_query(null(), 0, &mut query) != 0 || query.is_null() {
            return None;
        }
        let mut counter: HANDLE = null_mut();
        let hp_path: Vec<u16> = "\\Thermal Zone Information(*)\\High Precision Temperature\0"
            .encode_utf16()
            .collect();
        let std_path: Vec<u16> = "\\Thermal Zone Information(*)\\Temperature\0"
            .encode_utf16()
            .collect();

        let high_precision = if add_counter(query, hp_path.as_ptr(), 0, &mut counter) == 0 {
            true
        } else if add_counter(query, std_path.as_ptr(), 0, &mut counter) == 0 {
            false
        } else {
            close(query);
            return None;
        };

        let sensor = Self {
            _dll: dll,
            query,
            counter,
            high_precision,
            collect,
            get_array,
            close,
        };
        // Verify at least one real thermal zone reading exists before claiming native ACPI temp support.
        if sensor.sample_temp().is_some() {
            Some(sensor)
        } else {
            None
        }
    }

    unsafe fn sample_temp(&self) -> Option<f64> {
        if (self.collect)(self.query) != 0 {
            return None;
        }
        let mut buf_size = 0u32;
        let mut item_count = 0u32;
        let st = (self.get_array)(self.counter, PDH_FMT_DOUBLE, &mut buf_size, &mut item_count, null_mut());
        if st != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
            return None;
        }
        let mut raw = vec![0u8; buf_size as usize];
        let st = (self.get_array)(
            self.counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            raw.as_mut_ptr().cast(),
        );
        if st != 0 || item_count == 0 {
            return None;
        }
        let items = std::slice::from_raw_parts(
            raw.as_ptr() as *const PdhFmtCounterValueItemW,
            item_count as usize,
        );
        let mut cpu_zone_temp: Option<f64> = None;
        let mut max_temp: Option<f64> = None;
        for item in items {
            if item.c_status != 0 || !item.double_value.is_finite() {
                continue;
            }
            let celsius = if self.high_precision {
                item.double_value / 10.0 - 273.15
            } else {
                item.double_value - 273.15
            };
            if !(15.0..=125.0).contains(&celsius) {
                continue;
            }
            if !item.sz_name.is_null() {
                let mut len = 0usize;
                while *item.sz_name.add(len) != 0 && len < 256 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(item.sz_name, len))
                    .to_ascii_uppercase();
                if name.contains("CPU") || name.contains("PKG") || name.contains("THRM") {
                    cpu_zone_temp = Some(cpu_zone_temp.map_or(celsius, |cur| cur.max(celsius)));
                }
            }
            max_temp = Some(max_temp.map_or(celsius, |cur| cur.max(celsius)));
        }
        cpu_zone_temp.or(max_temp)
    }
}

impl Drop for AcpiThermal {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.query);
        }
    }
}

pub struct NativeCpu {
    emi: Option<EmiMeter>,
    acpi: Option<AcpiThermal>,
}

impl NativeCpu {
    pub unsafe fn open() -> Self {
        Self {
            emi: EmiMeter::open(),
            acpi: AcpiThermal::open(),
        }
    }

    pub fn has_emi_power(&self) -> bool {
        self.emi.is_some()
    }

    pub fn has_acpi_temp(&self) -> bool {
        self.acpi.is_some()
    }

    pub unsafe fn sample_power(&mut self) -> Option<f64> {
        self.emi.as_mut().and_then(|m| m.sample_power())
    }

    pub unsafe fn sample_temp(&self) -> Option<f64> {
        self.acpi.as_ref().and_then(|a| a.sample_temp())
    }
}
