use std::{
    ffi::c_void,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "Rnrezanur/Intel-Arc-GPU-Overlay";
const DOWNLOAD_PREFIX: &str = "https://github.com/Rnrezanur/Intel-Arc-GPU-Overlay/releases/download/";
const RELEASE_URL_PREFIX: &str = "https://github.com/Rnrezanur/Intel-Arc-GPU-Overlay/releases/";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub setup_url: Option<String>,
    pub setup_sha256: Option<String>,
    pub zip_url: Option<String>,
    pub zip_sha256: Option<String>,
    pub html_url: String,
}

#[derive(Clone, Debug, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Installing(String),
    Failed(String),
}

#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<UpdateStatus>>,
}

impl Updater {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(UpdateStatus::Idle)),
        }
    }

    pub fn status(&self) -> UpdateStatus {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_status(&self, status: UpdateStatus) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = status;
        }
    }

    /// Starts a non-blocking GitHub release check and notifies `hwnd` with `notify_msg` when done.
    pub fn check_async(&self, hwnd_raw: usize, notify_msg: u32, manual: bool, delay_secs: u64) {
        {
            let Ok(mut guard) = self.state.lock() else { return; };
            if matches!(*guard, UpdateStatus::Checking | UpdateStatus::Installing(_)) {
                return;
            }
            *guard = UpdateStatus::Checking;
        }
        let state = Arc::clone(&self.state);
        std::thread::spawn(move || {
            if delay_secs > 0 {
                std::thread::sleep(std::time::Duration::from_secs(delay_secs));
            }
            let result = fetch_latest_release();
            let next = match result {
                Ok(Some(info)) => UpdateStatus::Available(info),
                Ok(None) => UpdateStatus::UpToDate,
                Err(err) => {
                    if manual {
                        UpdateStatus::Failed(err)
                    } else {
                        UpdateStatus::Idle
                    }
                }
            };
            if let Ok(mut guard) = state.lock() {
                if !matches!(*guard, UpdateStatus::Installing(_)) {
                    *guard = next;
                }
            }
            if hwnd_raw != 0 {
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                        hwnd_raw as windows_sys::Win32::Foundation::HWND,
                        notify_msg,
                        usize::from(manual),
                        0,
                    );
                }
            }
        });
    }
}

pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (parse_semver(candidate), parse_semver(current)) {
        (Some(cand), Some(curr)) => cand > curr,
        _ => false,
    }
}

fn powershell_exe() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

fn sanitize_sha256(raw: &str) -> Option<String> {
    let hex = raw.trim().strip_prefix("sha256:").unwrap_or(raw.trim()).to_ascii_lowercase();
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

fn sanitize_download_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    url.starts_with(DOWNLOAD_PREFIX).then(|| url.to_string())
}

fn encode_ps_command(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 0x3F) as usize] as char } else { '=' });
    }
    out
}

fn fetch_latest_release() -> Result<Option<UpdateInfo>, String> {
    // Primary path: resolve https://github.com/{REPO}/releases/latest redirect directly
    // (avoids api.github.com's 60 req/hr unauthenticated IP rate limit on shared/VPN/WARP IPs).
    // Best-effort SHA256SUMS.txt lookup provides checksum verification without API calls.
    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor 3072
$ua = 'Intel-GPU-Overlay/{CURRENT_VERSION}'
$tag = ''
$setupUrl = ''
$setupDigest = ''
$zipUrl = ''
$zipDigest = ''
$htmlUrl = ''

try {{
    $req = [System.Net.HttpWebRequest]::Create('https://github.com/{REPO}/releases/latest')
    $req.AllowAutoRedirect = $false
    $req.UserAgent = $ua
    $req.Timeout = 15000
    $resp = $req.GetResponse()
    $loc = $resp.Headers['Location']
    $resp.Close()
    if ($loc -match '/releases/tag/([^/?#]+)') {{
        $tag = $Matches[1]
        $htmlUrl = "https://github.com/{REPO}/releases/tag/$tag"
        $setupName = "Intel-GPU-Overlay-Setup-$tag-windows-x64.exe"
        $zipName = "Intel-GPU-Overlay-$tag-windows-x64.zip"
        $setupUrl = "https://github.com/{REPO}/releases/download/$tag/$setupName"
        $zipUrl = "https://github.com/{REPO}/releases/download/$tag/$zipName"
        try {{
            $sums = (Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/{REPO}/releases/download/$tag/SHA256SUMS.txt" -Headers @{{ 'User-Agent' = $ua }} -TimeoutSec 10).Content
            foreach ($line in ($sums -split "`r?`n")) {{
                if ($line -match '^\s*([0-9a-fA-F]{{64}})\s+\*?(.+?)\s*$') {{
                    if ($Matches[2] -eq $setupName) {{ $setupDigest = $Matches[1].ToLowerInvariant() }}
                    if ($Matches[2] -eq $zipName) {{ $zipDigest = $Matches[1].ToLowerInvariant() }}
                }}
            }}
        }} catch {{}}
    }}
}} catch {{}}

if (-not $tag) {{
    $headers = @{{ 'User-Agent' = $ua; 'Accept' = 'application/vnd.github+json' }}
    $rel = Invoke-RestMethod -UseBasicParsing -Uri 'https://api.github.com/repos/{REPO}/releases/latest' -Headers $headers -TimeoutSec 15
    if (-not $rel.tag_name) {{ exit 1 }}
    $tag = $rel.tag_name
    $setup = $rel.assets | Where-Object {{ $_.name -like '*Setup*.exe' }} | Select-Object -First 1
    $zip = $rel.assets | Where-Object {{ $_.name -like '*.zip' }} | Select-Object -First 1
    $setupUrl = if ($setup) {{ $setup.browser_download_url }} else {{ '' }}
    $setupDigest = if ($setup -and $setup.digest) {{ $setup.digest }} else {{ '' }}
    $zipUrl = if ($zip) {{ $zip.browser_download_url }} else {{ '' }}
    $zipDigest = if ($zip -and $zip.digest) {{ $zip.digest }} else {{ '' }}
    $htmlUrl = if ($rel.html_url) {{ $rel.html_url }} else {{ '' }}
}}

Write-Output $tag
Write-Output $setupUrl
Write-Output $setupDigest
Write-Output $zipUrl
Write-Output $zipDigest
Write-Output $htmlUrl"#
    );

    let encoded = encode_ps_command(&script);
    let output = Command::new(powershell_exe())
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|_| "Could not start update check".to_string())?;

    if !output.status.success() {
        return Err("Update server unreachable".into());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().map(str::trim).collect();
    let tag = lines.first().copied().unwrap_or("");
    if tag.is_empty() {
        return Err("Invalid release response".into());
    }
    if !is_newer_version(tag, CURRENT_VERSION) {
        return Ok(None);
    }

    let setup_url = lines.get(1).and_then(|s| sanitize_download_url(s));
    let setup_sha256 = lines.get(2).and_then(|s| sanitize_sha256(s));
    let zip_url = lines.get(3).and_then(|s| sanitize_download_url(s));
    let zip_sha256 = lines.get(4).and_then(|s| sanitize_sha256(s));
    let html_url = lines
        .get(5)
        .copied()
        .filter(|u| u.starts_with(RELEASE_URL_PREFIX))
        .unwrap_or("https://github.com/Rnrezanur/Intel-Arc-GPU-Overlay/releases/latest")
        .to_string();

    Ok(Some(UpdateInfo {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        setup_url,
        setup_sha256,
        zip_url,
        zip_sha256,
        html_url,
    }))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn ps_single_quote(value: &str) -> String {
    value.replace('\'', "''")
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: windows_sys::Win32::Foundation::HWND,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> *mut c_void;
}

fn launch_shell(verb: &str, file: &Path, args: Option<&str>, show: i32) -> bool {
    let verb_w = wide(verb);
    let file_w = wide_path(file);
    let args_w = args.map(wide);
    let args_ptr = args_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
    let launched = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb_w.as_ptr(), file_w.as_ptr(), args_ptr, std::ptr::null(), show)
    } as usize;
    launched > 32
}

pub fn open_release_page(url: &str) {
    let url_w = wide(url);
    let verb_w = wide("open");
    unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb_w.as_ptr(), url_w.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
    }
}

/// Downloads and applies the update, returning `Ok(true)` if the caller should exit so the update can complete.
pub fn start_update_install(info: &UpdateInfo) -> Result<bool, String> {
    let current_exe = std::env::current_exe().map_err(|_| "Could not locate current executable".to_string())?;
    let exe_dir = current_exe.parent().ok_or_else(|| "Could not locate installation folder".to_string())?;
    let is_installed = exe_dir.join("unins000.exe").exists();
    let pid = std::process::id();

    if is_installed {
        if let Some(setup_url) = info.setup_url.as_deref() {
            return launch_setup_updater(setup_url, info.setup_sha256.as_deref(), &current_exe, pid);
        }
    }
    if let Some(zip_url) = info.zip_url.as_deref() {
        return launch_portable_updater(zip_url, info.zip_sha256.as_deref(), &current_exe, exe_dir, pid);
    }
    if let Some(setup_url) = info.setup_url.as_deref() {
        return launch_setup_updater(setup_url, info.setup_sha256.as_deref(), &current_exe, pid);
    }

    open_release_page(&info.html_url);
    Ok(false)
}

fn hash_check_snippet(var_name: &str, expected_sha256: Option<&str>) -> String {
    match expected_sha256 {
        Some(hex) => format!(
            r#"$actual = (Get-FileHash -Algorithm SHA256 -LiteralPath {var_name}).Hash.ToLowerInvariant()
    if ($actual -ne '{hex}') {{ throw 'The downloaded update failed its SHA-256 verification check.' }}"#
        ),
        None => String::new(),
    }
}

fn launch_setup_updater(url: &str, sha256: Option<&str>, current_exe: &Path, pid: u32) -> Result<bool, String> {
    let exe_str = ps_single_quote(&current_exe.to_string_lossy());
    let url_str = ps_single_quote(url);
    let hash_check = hash_check_snippet("$setup", sha256);
    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor 3072
$setup = Join-Path $env:TEMP 'ArcOverlay-Update-Setup.exe'
$appExe = '{exe_str}'
try {{
    Write-Host 'Downloading Intel GPU Overlay update...'
    Invoke-WebRequest -UseBasicParsing -Uri '{url_str}' -OutFile $setup
    {hash_check}
    try {{ Wait-Process -Id {pid} -Timeout 15 -ErrorAction SilentlyContinue }} catch {{}}
    Write-Host 'Installing update...'
    $proc = Start-Process -FilePath $setup -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS' -Wait -PassThru
    if ($proc.ExitCode -ne 0) {{ throw "Installer exited with code $($proc.ExitCode)." }}
    if (Test-Path -LiteralPath $appExe) {{ Start-Process -FilePath $appExe -WorkingDirectory (Split-Path -Parent $appExe) }}
}} catch {{
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'Intel GPU Overlay Update', 'OK', 'Error') | Out-Null
    if (Test-Path -LiteralPath $appExe) {{ Start-Process -FilePath $appExe -WorkingDirectory (Split-Path -Parent $appExe) }}
    exit 1
}} finally {{
    if (Test-Path -LiteralPath $setup) {{ Remove-Item -LiteralPath $setup -Force -ErrorAction SilentlyContinue }}
}}
"#
    );

    let script_path = std::env::temp_dir().join("ArcOverlay-Update.ps1");
    std::fs::write(&script_path, script).map_err(|_| "Could not write updater script".to_string())?;
    let args = format!(
        "-NoProfile -WindowStyle Minimized -ExecutionPolicy Bypass -File \"{}\"",
        script_path.display()
    );
    if launch_shell("runas", &powershell_exe(), Some(&args), 7) {
        Ok(true)
    } else {
        Err("Update was cancelled or could not start".into())
    }
}

fn launch_portable_updater(url: &str, sha256: Option<&str>, current_exe: &Path, exe_dir: &Path, pid: u32) -> Result<bool, String> {
    let exe_str = ps_single_quote(&current_exe.to_string_lossy());
    let dir_str = ps_single_quote(&exe_dir.to_string_lossy());
    let url_str = ps_single_quote(url);
    let hash_check = hash_check_snippet("$zip", sha256);
    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor 3072
$zip = Join-Path $env:TEMP 'ArcOverlay-Update.zip'
$extract = Join-Path $env:TEMP 'ArcOverlay-Update-Extract'
$appExe = '{exe_str}'
$appDir = '{dir_str}'
$backup = "$appExe.bak"
try {{
    Write-Host 'Downloading Intel GPU Overlay update...'
    Invoke-WebRequest -UseBasicParsing -Uri '{url_str}' -OutFile $zip
    {hash_check}
    if (Test-Path -LiteralPath $extract) {{ Remove-Item -LiteralPath $extract -Recurse -Force }}
    Expand-Archive -LiteralPath $zip -DestinationPath $extract -Force
    $newExe = Get-ChildItem -LiteralPath $extract -Recurse -Filter 'arc-overlay.exe' | Select-Object -First 1
    if (-not $newExe) {{ throw 'The downloaded archive does not contain arc-overlay.exe.' }}
    try {{ Wait-Process -Id {pid} -Timeout 15 -ErrorAction SilentlyContinue }} catch {{}}
    Start-Sleep -Milliseconds 300
    if (Test-Path -LiteralPath $backup) {{ Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue }}
    Move-Item -LiteralPath $appExe -Destination $backup -Force
    try {{
        Copy-Item -LiteralPath $newExe.FullName -Destination $appExe -Force
        foreach ($extra in @('README.md', 'LICENSE', 'NOTICE-PawnIO.md', 'NOTICE-PresentMon.md')) {{
            $src = Join-Path $newExe.DirectoryName $extra
            if (Test-Path -LiteralPath $src) {{ Copy-Item -LiteralPath $src -Destination (Join-Path $appDir $extra) -Force }}
        }}
        Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
    }} catch {{
        if (Test-Path -LiteralPath $backup) {{ Move-Item -LiteralPath $backup -Destination $appExe -Force -ErrorAction SilentlyContinue }}
        throw
    }}
    Start-Process -FilePath $appExe -WorkingDirectory $appDir
}} catch {{
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'Intel GPU Overlay Update', 'OK', 'Error') | Out-Null
    if (Test-Path -LiteralPath $appExe) {{ Start-Process -FilePath $appExe -WorkingDirectory $appDir }}
    exit 1
}} finally {{
    if (Test-Path -LiteralPath $zip) {{ Remove-Item -LiteralPath $zip -Force -ErrorAction SilentlyContinue }}
    if (Test-Path -LiteralPath $extract) {{ Remove-Item -LiteralPath $extract -Recurse -Force -ErrorAction SilentlyContinue }}
}}
"#
    );

    let script_path = std::env::temp_dir().join("ArcOverlay-Update.ps1");
    std::fs::write(&script_path, script).map_err(|_| "Could not write updater script".to_string())?;
    let args = format!(
        "-NoProfile -WindowStyle Minimized -ExecutionPolicy Bypass -File \"{}\"",
        script_path.display()
    );

    // Portable installs usually live in a user-writable folder; elevate only if needed.
    let probe = exe_dir.join(".arc-overlay-update-write-test");
    let writable = std::fs::write(&probe, b"").is_ok();
    if writable {
        let _ = std::fs::remove_file(&probe);
    }
    let verb = if writable { "open" } else { "runas" };
    if launch_shell(verb, &powershell_exe(), Some(&args), 7) {
        Ok(true)
    } else {
        Err("Update was cancelled or could not start".into())
    }
}
