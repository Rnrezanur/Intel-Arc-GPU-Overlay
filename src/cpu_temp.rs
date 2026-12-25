use libloading::Library;
use std::{ffi::c_void, ptr::null_mut, time::Instant};

const AMD_MODULE: &[u8] = include_bytes!("../third_party/PawnIO/AMDFamily17.bin");
const INTEL_MODULE: &[u8] = include_bytes!("../third_party/PawnIO/IntelMSR.bin");
const AMD_TEMP_REGISTER: u32 = 0x0005_9800;
const AMD_TEMP_OFFSET: u32 = 0x0008_0000;
const AMD_MSR_PWR_UNIT: u32 = 0xC001_0299;
const AMD_MSR_PKG_ENERGY_STAT: u32 = 0xC001_029B;
const INTEL_MSR_RAPL_POWER_UNIT: u32 = 0x0000_0606;
const INTEL_MSR_PKG_ENERGY_STATUS: u32 = 0x0000_0611;

type Handle = *mut c_void;
type OpenFn = unsafe extern "system" fn(*mut Handle) -> i32;
type LoadFn = unsafe extern "system" fn(Handle, *const u8, usize) -> i32;
type ExecuteFn = unsafe extern "system" fn(Handle, *const u8, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type CloseFn = unsafe extern "system" fn(Handle) -> i32;

#[derive(Clone, Copy)]
enum CpuKind { Amd, Intel }

pub struct CpuTemp {
    _dll: Library,
    handle: Handle,
    execute: ExecuteFn,
    close: CloseFn,
    kind: CpuKind,
    energy_unit: Option<f64>,
    last_energy: Option<(u32, Instant)>,
    last_power: Option<f64>,
}

impl CpuTemp {
    pub unsafe fn open() -> Result<Self, String> {
        let (kind, module) = identify_cpu()?;
        let paths = [
            r"C:\Program Files\PawnIO\PawnIOLib.dll",
            r"C:\Program Files (x86)\PawnIO\PawnIOLib.dll",
        ];
        let dll = paths.iter().find_map(|path| Library::new(path).ok())
            .ok_or_else(|| "PawnIO sensor driver is not installed".to_string())?;
        let open = *dll.get::<OpenFn>(b"pawnio_open\0").map_err(|_| "PawnIO interface is unavailable".to_string())?;
        let load = *dll.get::<LoadFn>(b"pawnio_load\0").map_err(|_| "PawnIO interface is unavailable".to_string())?;
        let execute = *dll.get::<ExecuteFn>(b"pawnio_execute\0").map_err(|_| "PawnIO interface is unavailable".to_string())?;
        let close = *dll.get::<CloseFn>(b"pawnio_close\0").map_err(|_| "PawnIO interface is unavailable".to_string())?;
        let mut handle = null_mut();
        let status = open(&mut handle);
        if status < 0 || handle.is_null() { return Err(format!("Could not open CPU sensor driver ({status:#010X})")); }
        let status = load(handle, module.as_ptr(), module.len());
        if status < 0 { close(handle); return Err(format!("Could not load CPU sensor module ({status:#010X})")); }
        let mut sensor = Self {
            _dll: dll,
            handle,
            execute,
            close,
            kind,
            energy_unit: None,
            last_energy: None,
            last_power: None,
        };
        // Seed the RAPL energy baseline immediately so the first timer tick reports Watts.
        sensor.energy_unit = sensor.read_energy_unit();
        if sensor.energy_unit.is_some() {
            if let Some(counter) = sensor.read_pkg_energy() {
                sensor.last_energy = Some((counter, Instant::now()));
            }
        }
        Ok(sensor)
    }

    pub fn sample(&self) -> Option<f64> {
        match self.kind {
            CpuKind::Amd => self.read("ioctl_read_smn", AMD_TEMP_REGISTER).map(|raw| {
                if (raw >> 21) & 0x7FF == 0 { return f64::NAN; }
                let mut celsius = ((raw >> 21) as f64) * 0.125;
                if raw & AMD_TEMP_OFFSET != 0 { celsius -= 49.0; }
                celsius
            }).filter(|v| v.is_finite() && (0.0..=150.0).contains(v)),
            CpuKind::Intel => self.intel_temperature(),
        }
    }

    pub fn sample_power(&mut self) -> Option<f64> {
        if self.energy_unit.is_none() {
            self.energy_unit = self.read_energy_unit();
        }
        let energy_unit = self.energy_unit?;
        let energy_now = self.read_pkg_energy()?;
        let now = Instant::now();
        let Some((prev_energy, prev_time)) = self.last_energy else {
            self.last_energy = Some((energy_now, now));
            return None;
        };
        let dt = now.duration_since(prev_time).as_secs_f64();
        if dt < 0.1 {
            return self.last_power;
        }
        self.last_energy = Some((energy_now, now));
        if energy_now == 0 && prev_energy == 0 {
            return None;
        }
        let delta = energy_now.wrapping_sub(prev_energy) as f64;
        let watts = (delta * energy_unit) / dt;
        if watts.is_finite() && (0.0..=1000.0).contains(&watts) {
            self.last_power = Some(watts);
            Some(watts)
        } else {
            self.last_power
        }
    }

    fn read(&self, function: &str, address: u32) -> Option<u32> {
        self.read_u64(function, address).map(|v| v as u32)
    }

    fn read_u64(&self, function: &str, address: u32) -> Option<u64> {
        let input = [address as u64];
        let mut output = [0u64; 1];
        let mut returned = 0usize;
        let name = std::ffi::CString::new(function).ok()?;
        let status = unsafe { (self.execute)(self.handle, name.as_ptr().cast(), input.as_ptr(), 1, output.as_mut_ptr(), 1, &mut returned) };
        (status >= 0 && returned > 0).then_some(output[0])
    }

    fn read_energy_unit(&self) -> Option<f64> {
        let msr = match self.kind {
            CpuKind::Amd => AMD_MSR_PWR_UNIT,
            CpuKind::Intel => INTEL_MSR_RAPL_POWER_UNIT,
        };
        let raw = self.read_u64("ioctl_read_msr", msr)?;
        let esu = ((raw >> 8) & 0x1F) as u32;
        (1..=31).contains(&esu).then(|| 0.5_f64.powi(esu as i32))
    }

    fn read_pkg_energy(&self) -> Option<u32> {
        let msr = match self.kind {
            CpuKind::Amd => AMD_MSR_PKG_ENERGY_STAT,
            CpuKind::Intel => INTEL_MSR_PKG_ENERGY_STATUS,
        };
        self.read_u64("ioctl_read_msr", msr).map(|raw| raw as u32)
    }

    fn intel_temperature(&self) -> Option<f64> {
        // IA32_TEMPERATURE_TARGET contains TjMax; IA32_PACKAGE_THERM_STATUS /
        // IA32_THERM_STATUS contain the distance from TjMax and a valid-reading bit.
        let target = self.read("ioctl_read_msr", 0x1A2)?;
        let status = self.read("ioctl_read_msr", 0x1B1)
            .filter(|v| v & (1 << 31) != 0)
            .or_else(|| self.read("ioctl_read_msr", 0x19C).filter(|v| v & (1 << 31) != 0))?;
        let tj_max = ((target >> 16) & 0xFF) as f64;
        let delta = ((status >> 16) & 0x7F) as f64;
        let celsius = tj_max - delta;
        (tj_max >= 70.0 && tj_max <= 125.0 && (0.0..=125.0).contains(&celsius)).then_some(celsius)
    }
}

impl Drop for CpuTemp {
    fn drop(&mut self) { unsafe { (self.close)(self.handle); } }
}

fn identify_cpu() -> Result<(CpuKind, &'static [u8]), String> {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        let vendor = __cpuid(0);
        let bytes: Vec<u8> = [vendor.ebx, vendor.edx, vendor.ecx].into_iter().flat_map(u32::to_le_bytes).collect();
        if bytes == b"AuthenticAMD" {
            let eax = __cpuid(1).eax;
            let base = (eax >> 8) & 0xF;
            let family = if base == 0xF { base + ((eax >> 20) & 0xFF) } else { base };
            if (0x17..=0x1A).contains(&family) { return Ok((CpuKind::Amd, AMD_MODULE)); }
            return Err(format!("AMD CPU family {family:#X} is not supported"));
        }
        if bytes == b"GenuineIntel" { return Ok((CpuKind::Intel, INTEL_MODULE)); }
        Err(format!("CPU vendor {} is not supported", String::from_utf8_lossy(&bytes)))
    }
    #[cfg(not(target_arch = "x86_64"))]
    { Err("CPU sensor access supports x64 Windows only".into()) }
}
