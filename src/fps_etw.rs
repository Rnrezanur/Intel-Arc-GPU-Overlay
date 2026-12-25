use std::{
    collections::VecDeque,
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
};
use windows_sys::{
    core::GUID,
    Win32::System::{
        Diagnostics::Etw::{
            CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
            CONTROLTRACE_HANDLE, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
            EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
            EVENT_TRACE_REAL_TIME_MODE, PROCESSTRACE_HANDLE, PROCESS_TRACE_MODE_EVENT_RECORD,
            PROCESS_TRACE_MODE_REAL_TIME, WNODE_FLAG_TRACED_GUID,
        },
        Performance::QueryPerformanceFrequency,
    },
};

const SESSION_NAME: &str = "IntelGpuOverlayEtwSession";

// Microsoft-Windows-DXGI {CA11C036-0102-4A2D-A6AD-F03CFED5D3C9}
const DXGI_PROVIDER: GUID = GUID {
    data1: 0xCA11_C036,
    data2: 0x0102,
    data3: 0x4A2D,
    data4: [0xA6, 0xAD, 0xF0, 0x3C, 0xFE, 0xD5, 0xD3, 0xC9],
};
const DXGI_PRESENT_START_ID: u16 = 42;
const DXGI_PRESENT_MPO_START_ID: u16 = 55;

// Microsoft-Windows-DxgKrnl {802EC45A-1E99-4B83-9920-87C98277BA9D}
const DXGKRNL_PROVIDER: GUID = GUID {
    data1: 0x802E_C45A,
    data2: 0x1E99,
    data3: 0x4B83,
    data4: [0x99, 0x20, 0x87, 0xC9, 0x82, 0x77, 0xBA, 0x9D],
};
const DXGKRNL_PRESENT_INFO_ID: u16 = 184;

const TRACE_LEVEL_INFORMATION: u8 = 4;
const MAX_STAMPS: usize = 2048;

#[repr(C)]
struct SessionProperties {
    props: EVENT_TRACE_PROPERTIES,
    logger_name: [u16; 64],
}

impl SessionProperties {
    fn new() -> Self {
        let mut s: Self = unsafe { zeroed() };
        s.props.Wnode.BufferSize = size_of::<Self>() as u32;
        s.props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        s.props.Wnode.ClientContext = 1; // QueryPerformanceCounter timestamps
        s.props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        s.props.BufferSize = 64;
        s.props.MinimumBuffers = 4;
        s.props.MaximumBuffers = 16;
        s.props.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        for (dst, unit) in s.logger_name.iter_mut().zip(SESSION_NAME.encode_utf16()) {
            *dst = unit;
        }
        s
    }
}

#[derive(Default)]
struct FrameBuffer {
    dxgi: VecDeque<i64>,
    dxgkrnl: VecDeque<i64>,
}

struct SharedState {
    target_pid: AtomicU32,
    frames: Mutex<FrameBuffer>,
}

#[derive(Clone, Copy, Default)]
pub struct FpsSample {
    pub fps: Option<f64>,
    pub low_fps: Option<f64>,
    pub frame_time_ms: Option<f64>,
}

pub struct FpsTracker {
    session_handle: CONTROLTRACE_HANDLE,
    trace_handle: PROCESSTRACE_HANDLE,
    shared: Arc<SharedState>,
    qpc_freq: f64,
    thread: Option<JoinHandle<()>>,
    context_ptr: *mut SharedState,
}

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

unsafe extern "system" fn event_record_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    let rec = &*record;
    let ctx = rec.UserContext as *const SharedState;
    if ctx.is_null() {
        return;
    }
    let shared = &*ctx;
    let target = shared.target_pid.load(Ordering::Relaxed);
    if target == 0 || rec.EventHeader.ProcessId != target {
        return;
    }
    let id = rec.EventHeader.EventDescriptor.Id;
    let prov = &rec.EventHeader.ProviderId;
    let is_dxgi = guid_eq(prov, &DXGI_PROVIDER)
        && (id == DXGI_PRESENT_START_ID || id == DXGI_PRESENT_MPO_START_ID);
    let is_dxgkrnl = !is_dxgi && guid_eq(prov, &DXGKRNL_PROVIDER) && id == DXGKRNL_PRESENT_INFO_ID;
    if !is_dxgi && !is_dxgkrnl {
        return;
    }
    let ts = rec.EventHeader.TimeStamp;
    if let Ok(mut buf) = shared.frames.lock() {
        let queue = if is_dxgi { &mut buf.dxgi } else { &mut buf.dxgkrnl };
        if queue.len() >= MAX_STAMPS {
            queue.pop_front();
        }
        queue.push_back(ts);
    }
}

fn session_name_wide() -> Vec<u16> {
    SESSION_NAME.encode_utf16().chain(Some(0)).collect()
}

fn query_qpc_now() -> i64 {
    let mut now = 0i64;
    unsafe {
        windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut now);
    }
    now
}

impl FpsTracker {
    pub unsafe fn start() -> Result<Self, String> {
        let mut freq = 0i64;
        if QueryPerformanceFrequency(&mut freq) == 0 || freq <= 0 {
            return Err("High-resolution timer unavailable".into());
        }
        let name = session_name_wide();

        // Stop any stale ETW session left behind by a previous crash.
        let mut stale = SessionProperties::new();
        ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            name.as_ptr(),
            &mut stale.props,
            EVENT_TRACE_CONTROL_STOP,
        );

        let mut props = SessionProperties::new();
        let mut session_handle = CONTROLTRACE_HANDLE { Value: 0 };
        let status = StartTraceW(&mut session_handle, name.as_ptr(), &mut props.props);
        if status != 0 {
            if status == 5 {
                return Err("Run overlay as admin for FPS".into());
            }
            return Err(format!("Windows ETW session failed ({status})"));
        }

        let _ = EnableTraceEx2(
            session_handle,
            &DXGI_PROVIDER,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            TRACE_LEVEL_INFORMATION,
            0x1,
            0,
            0,
            null(),
        );
        let _ = EnableTraceEx2(
            session_handle,
            &DXGKRNL_PROVIDER,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            TRACE_LEVEL_INFORMATION,
            0x1 | 0x40,
            0,
            0,
            null(),
        );

        let shared = Arc::new(SharedState {
            target_pid: AtomicU32::new(0),
            frames: Mutex::new(FrameBuffer::default()),
        });
        let context_ptr = Arc::into_raw(Arc::clone(&shared)) as *mut SharedState;

        let mut logger_name = session_name_wide();
        let mut logfile: EVENT_TRACE_LOGFILEW = zeroed();
        logfile.LoggerName = logger_name.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(event_record_callback);
        logfile.Context = context_ptr as *mut c_void;

        let trace_handle = OpenTraceW(&mut logfile);
        if trace_handle.Value == u64::MAX {
            let mut stop = SessionProperties::new();
            ControlTraceW(session_handle, name.as_ptr(), &mut stop.props, EVENT_TRACE_CONTROL_STOP);
            let _ = Arc::from_raw(context_ptr);
            return Err("Could not open Windows ETW stream".into());
        }

        let handle_val = trace_handle.Value;
        let thread = std::thread::spawn(move || {
            let h = PROCESSTRACE_HANDLE { Value: handle_val };
            let _ = ProcessTrace(&h, 1, null(), null());
        });

        Ok(Self {
            session_handle,
            trace_handle,
            shared,
            qpc_freq: freq as f64,
            thread: Some(thread),
            context_ptr,
        })
    }

    pub fn set_target_pid(&self, pid: u32) {
        let prev = self.shared.target_pid.swap(pid, Ordering::Relaxed);
        if prev != pid {
            if let Ok(mut buf) = self.shared.frames.lock() {
                buf.dxgi.clear();
                buf.dxgkrnl.clear();
            }
        }
    }

    pub fn sample(&self) -> FpsSample {
        let now = query_qpc_now();
        let cutoff = now - (self.qpc_freq * 1.25) as i64;
        let Ok(mut buf) = self.shared.frames.lock() else {
            return FpsSample::default();
        };
        while buf.dxgi.front().is_some_and(|&ts| ts < cutoff) {
            buf.dxgi.pop_front();
        }
        while buf.dxgkrnl.front().is_some_and(|&ts| ts < cutoff) {
            buf.dxgkrnl.pop_front();
        }
        let stamps = if buf.dxgi.len() >= 2 {
            &buf.dxgi
        } else if buf.dxgkrnl.len() >= 2 {
            &buf.dxgkrnl
        } else {
            return FpsSample::default();
        };

        let mut dts_ms: Vec<f64> = Vec::with_capacity(stamps.len());
        let mut prev: Option<i64> = None;
        for &ts in stamps {
            if let Some(p) = prev {
                let dt_ms = (ts - p) as f64 * 1000.0 / self.qpc_freq;
                // Ignore sub-0.2ms duplicate/auxiliary swapchain events and >1s idle gaps.
                if dt_ms >= 0.2 && dt_ms <= 1000.0 {
                    dts_ms.push(dt_ms);
                }
            }
            prev = Some(ts);
        }
        if dts_ms.is_empty() {
            return FpsSample::default();
        }
        let sum_ms: f64 = dts_ms.iter().sum();
        let avg_ms = sum_ms / dts_ms.len() as f64;
        let fps = (1000.0 / avg_ms).clamp(0.0, 9999.0);

        dts_ms.sort_by(|a, b| b.total_cmp(a));
        let worst_count = (dts_ms.len() / 100).max(1);
        let worst_avg_ms = dts_ms[..worst_count].iter().sum::<f64>() / worst_count as f64;
        let low_fps = (1000.0 / worst_avg_ms).clamp(0.0, fps);

        FpsSample {
            fps: Some(fps),
            low_fps: Some(low_fps),
            frame_time_ms: Some(avg_ms),
        }
    }
}

impl Drop for FpsTracker {
    fn drop(&mut self) {
        unsafe {
            let name = session_name_wide();
            let mut props = SessionProperties::new();
            ControlTraceW(
                self.session_handle,
                name.as_ptr(),
                &mut props.props,
                EVENT_TRACE_CONTROL_STOP,
            );
            CloseTrace(self.trace_handle);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if !self.context_ptr.is_null() {
            unsafe {
                let _ = Arc::from_raw(self.context_ptr);
            }
            self.context_ptr = null_mut();
        }
    }
}
