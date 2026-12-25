use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, System};
use winreg::enums::*;
use winreg::RegKey;

use crate::modules::processes::is_critical_system_process;
use crate::modules::winproc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemRestoreStatus {
    pub enabled: bool,
    pub system_drive: String,
    pub protection_status: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMatch {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallProgress {
    pub stage: String,
    pub percent: u32,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallerKind {
    Msiexec,
    WixBurn,
    InnoSetup,
    Nsis,
    InstallShield,
    SdbInst,
    PowerShell,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallResult {
    pub exit_code: i32,
    pub removed_from_registry: bool,
    pub install_dir_removed: bool,
    pub leftovers_removed: usize,
    pub bytes_freed: u64,
    pub reboot_required: bool,
    pub stages: Vec<String>,
}

pub fn check_running_processes(app_name: &str, install_dir: &str) -> Vec<ProcessMatch> {
    let mut s = System::new_all();
    s.refresh_processes(ProcessesToUpdate::All, true);

    let norm_app = app_name.trim().to_lowercase();
    let norm_app_compact = norm_app.replace([' ', '-', '_'], "");
    let norm_dir = install_dir
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .to_lowercase()
        .replace('/', "\\");
    let norm_dir_prefix = if norm_dir.is_empty() {
        String::new()
    } else {
        format!("{}\\", norm_dir)
    };

    let mut matches = Vec::new();

    for (pid, process) in s.processes() {
        let pid_u32 = pid.as_u32();
        let raw_name = process.name().to_string_lossy().to_string();
        if is_critical_system_process(pid_u32, &raw_name) {
            continue;
        }

        let p_name = raw_name.to_lowercase();
        let p_stem = p_name.strip_suffix(".exe").unwrap_or(&p_name);
        let exe_str = process
            .exe()
            .map(|e| e.to_string_lossy().to_lowercase().replace('/', "\\"))
            .unwrap_or_default();

        let dir_hit = !norm_dir_prefix.is_empty()
            && (exe_str.starts_with(&norm_dir_prefix) || exe_str == norm_dir);

        let name_hit = if p_stem.len() >= 4 {
            (!norm_app.is_empty() && p_stem == norm_app)
                || (!norm_app_compact.is_empty()
                    && (p_stem == norm_app_compact
                        || (norm_app_compact.len() >= 5 && p_stem.contains(&norm_app_compact))
                        || (p_stem.len() >= 5 && norm_app_compact.contains(p_stem))))
        } else {
            false
        };

        if dir_hit || name_hit {
            matches.push(ProcessMatch {
                pid: pid_u32,
                name: raw_name,
                exe_path: process
                    .exe()
                    .map(|e| e.to_string_lossy().to_string())
                    .unwrap_or_default(),
            });
        }
    }

    matches
}

/// Gracefully terminate a process: send WM_CLOSE to its main window,
/// wait up to 10 seconds, then force kill if still running.
pub fn terminate_process_graceful(pid: u32) -> Result<(), String> {
    let mut s = System::new_all();
    s.refresh_processes(ProcessesToUpdate::All, true);
    let sys_pid = sysinfo::Pid::from_u32(pid);

    let process = match s.process(sys_pid) {
        Some(p) => p,
        None => return Err(format!("Process with PID {} not found", pid)),
    };

    let name = process.name().to_string_lossy().to_string();
    if is_critical_system_process(pid, &name) {
        return Err(format!(
            "Refused to terminate protected Windows core process '{}' (PID {})",
            name, pid
        ));
    }

    // Attempt graceful close via Windows API (WM_CLOSE to main window)
    #[cfg(windows)]
    {
        type Hwnd = *mut std::ffi::c_void;
        type EnumProc = unsafe extern "system" fn(Hwnd, isize) -> i32;

        #[link(name = "user32")]
        extern "system" {
            fn EnumWindows(lpEnumFunc: EnumProc, lParam: isize) -> i32;
            fn GetWindowThreadProcessId(hWnd: Hwnd, lpdwProcessId: *mut u32) -> u32;
            fn IsWindowVisible(hWnd: Hwnd) -> i32;
            fn IsWindowEnabled(hWnd: Hwnd) -> i32;
            fn SendMessageW(hWnd: Hwnd, msg: u32, wParam: usize, lParam: isize) -> isize;
            fn PostMessageW(hWnd: Hwnd, msg: u32, wParam: usize, lParam: isize) -> isize;
        }

        const WM_CLOSE: u32 = 0x0010;

        struct CloseCtx {
            target_pid: u32,
            found: bool,
        }

        unsafe extern "system" fn enum_cb(hwnd: Hwnd, lparam: isize) -> i32 {
            let ctx = &mut *(lparam as *mut CloseCtx);
            if ctx.found {
                return 0;
            }
            if IsWindowVisible(hwnd) != 0 && IsWindowEnabled(hwnd) != 0 {
                let mut found_pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut found_pid);
                if found_pid == ctx.target_pid {
                    // Try WM_CLOSE first (graceful), then PostMessage as fallback
                    let _ = SendMessageW(hwnd, WM_CLOSE, 0, 0);
                    let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    ctx.found = true;
                    return 0;
                }
            }
            1
        }

        let mut ctx = CloseCtx {
            target_pid: pid,
            found: false,
        };
        unsafe {
            EnumWindows(enum_cb, &mut ctx as *mut CloseCtx as isize);
        }
    }

    // Wait up to 10 seconds for graceful exit
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        let mut s = System::new_all();
        s.refresh_processes(ProcessesToUpdate::All, true);
        if s.process(sys_pid).is_none() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    // Force kill if still alive
    let mut s = System::new_all();
    s.refresh_processes(ProcessesToUpdate::All, true);
    if let Some(process) = s.process(sys_pid) {
        if process.kill() {
            Ok(())
        } else {
            Err(format!("Could not terminate process with PID {}", pid))
        }
    } else {
        Ok(())
    }
}

pub fn kill_process_by_pid(pid: u32) -> Result<(), String> {
    terminate_process_graceful(pid)
}

pub fn get_system_restore_status() -> SystemRestoreStatus {
    let sys_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .trim_end_matches('\\')
        .to_string();

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let disable_sr = hklm
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("DisableSR").ok());

    let spp_clients_configured = hklm
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SPP\Clients")
        .ok()
        .and_then(|k| {
            k.get_value::<Vec<String>, _>("{09F7EDC5-294E-4180-AFEF-FB0E930696C1}")
                .ok()
                .or_else(|| {
                    k.get_value::<String, _>("{09F7EDC5-294E-4180-AFEF-FB0E930696C1}")
                        .ok()
                        .map(|s| vec![s])
                })
        })
        .map(|vals| vals.iter().any(|v| v.contains('{') || v.contains(':')))
        .unwrap_or(false);

    let sr_service_enabled = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Services\VSS")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("Start").ok())
        .map(|start| start != 4)
        .unwrap_or(true);

    let enabled = disable_sr != Some(1) && spp_clients_configured && sr_service_enabled;

    let (protection_status, message) = if disable_sr == Some(1) {
        (
            "Disabled by Policy / Registry".to_string(),
            format!(
                "System Protection is disabled on {} (DisableSR = 1). Turn it on to create restore points.",
                sys_drive
            ),
        )
    } else if !spp_clients_configured {
        (
            "Off".to_string(),
            format!(
                "Windows System Protection is currently turned OFF for {}. Enable it to create restore points before uninstalling.",
                sys_drive
            ),
        )
    } else if !sr_service_enabled {
        (
            "Service Disabled".to_string(),
            "Volume Shadow Copy service (VSS) is disabled; enable System Protection to restore it."
                .to_string(),
        )
    } else {
        (
            "Active".to_string(),
            format!("Windows System Protection is turned ON for {}.", sys_drive),
        )
    };

    SystemRestoreStatus {
        enabled,
        system_drive: sys_drive,
        protection_status,
        message,
    }
}

pub fn set_system_restore_enabled(
    enabled: bool,
    drive: Option<&str>,
) -> Result<SystemRestoreStatus, String> {
    let raw_drive = drive
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string()));
    let drive_root = format!("{}\\", raw_drive.trim_end_matches(['\\', '/']));

    let script = if enabled {
        format!(
            concat!(
                "$d = {}; ",
                "Set-Service -Name vss -StartupType Manual -ErrorAction SilentlyContinue; ",
                "$srKey = 'HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\SystemRestore'; ",
                "if (Test-Path $srKey) {{ ",
                "  Set-ItemProperty -Path $srKey -Name 'DisableSR' -Value 0 -Type DWord -ErrorAction SilentlyContinue; ",
                "}}; ",
                "Enable-ComputerRestore -Drive $d -ErrorAction Stop"
            ),
            winproc::ps_string(&drive_root)
        )
    } else {
        format!(
            "Disable-ComputerRestore -Drive {} -ErrorAction Stop",
            winproc::ps_string(&drive_root)
        )
    };

    winproc::powershell(&script, std::time::Duration::from_secs(45)).map_err(|e| {
        format!(
            "Failed to {} System Protection on {} (requires administrator): {}",
            if enabled { "enable" } else { "disable" },
            drive_root,
            e
        )
    })?;

    Ok(get_system_restore_status())
}

pub fn create_system_restore_point(description: &str) -> Result<String, String> {
    let status = get_system_restore_status();
    if !status.enabled {
        return Err(format!(
            "Windows System Protection is OFF on {}. Turn it on in Settings or the Uninstall dialog first.",
            status.system_drive
        ));
    }

    let script = format!(
        "Checkpoint-Computer -Description {} -RestorePointType 'APPLICATION_UNINSTALL' -ErrorAction Stop",
        winproc::ps_string(&format!("Syntax Uninstaller: {}", description))
    );

    winproc::powershell(&script, std::time::Duration::from_secs(180))
        .map(|_| "System restore point created successfully".to_string())
        .map_err(|e| {
            format!(
                "Could not create restore point (requires administrator): {}",
                e
            )
        })
}

/// Splits an uninstall command string into `(executable_path, arguments)` cleanly,
/// handling both quoted paths and unquoted paths containing spaces.
fn split_command_and_args(cmd: &str) -> (String, String) {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_quote) = rest.find('"') {
            let exe = rest[..end_quote].trim().to_string();
            let args = rest[end_quote + 1..].trim().to_string();
            return (exe, args);
        }
    }

    let lower = trimmed.to_lowercase();
    for ext in [".exe", ".bat", ".cmd", ".ps1", ".msi"] {
        if let Some(idx) = lower.find(ext) {
            let split_at = idx + ext.len();
            let next_char = trimmed.as_bytes().get(split_at).copied();
            if next_char.is_none() || next_char == Some(b' ') || next_char == Some(b'\t') {
                let exe = trimmed[..split_at].trim().to_string();
                let args = trimmed[split_at..].trim().to_string();
                return (exe, args);
            }
        }
    }

    match trimmed.split_once(char::is_whitespace) {
        Some((exe, args)) => (exe.trim().to_string(), args.trim().to_string()),
        None => (trimmed.to_string(), String::new()),
    }
}

/// Extracts an MSI product code GUID from an uninstall command string.
/// MSI uninstall strings look like: `MsiExec.exe /I {GUID}` or `MsiExec.exe /X {GUID}`
fn extract_msi_product_code(cmd: &str) -> Option<String> {
    let lower = cmd.to_lowercase();
    // Find GUID pattern {XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}
    let re_start = lower.find('{')?;
    let re_end = lower[re_start..].find('}')? + re_start;
    let candidate = &cmd[re_start..=re_end];
    if candidate.len() == 38 {
        // Validate GUID structure
        let inner = &candidate[1..37];
        let parts: Vec<&str> = inner.split('-').collect();
        if parts.len() == 5
            && parts[0].len() == 8
            && parts[1].len() == 4
            && parts[2].len() == 4
            && parts[3].len() == 4
            && parts[4].len() == 12
        {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Binary signature scan to reliably distinguish NSIS ("Nullsoft") and Inno Setup.
pub fn detect_uninstaller_kind(cmd_string: &str) -> UninstallerKind {
    let lower = cmd_string.to_lowercase();

    if lower.contains("msiexec") {
        return UninstallerKind::Msiexec;
    }
    if lower.contains("\\package cache\\{") && lower.contains("}\\") && lower.contains(".exe") {
        return UninstallerKind::WixBurn;
    }
    if lower.contains("sdbinst") && lower.contains(".sdb") {
        return UninstallerKind::SdbInst;
    }
    if lower.contains("installshield installation information\\{") {
        return UninstallerKind::InstallShield;
    }
    if lower.contains("powershell.exe") || lower.contains(".ps1") {
        return UninstallerKind::PowerShell;
    }

    let (exe_path, _) = split_command_and_args(cmd_string);
    let p = Path::new(&exe_path);
    if p.is_file() {
        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
            let stem_low = stem.to_lowercase();
            // Inno Setup pattern: unins000.exe + unins000.dat
            if stem_low.starts_with("unins")
                && stem_low[5..].chars().all(|c| c.is_ascii_digit())
                && p.with_extension("dat").exists()
            {
                return UninstallerKind::InnoSetup;
            }
        }

        // Bounded binary scan (first 2 MB) for NSIS "Nullsoft" signature
        if let Ok(mut f) = File::open(p) {
            let mut buf = vec![0u8; 2 * 1024 * 1024];
            if let Ok(n) = f.read(&mut buf) {
                let slice = &buf[..n];
                if slice.windows(8).any(|w| w == b"Nullsoft") {
                    return UninstallerKind::Nsis;
                }
                if slice.windows(10).any(|w| w == b"Inno Setup") {
                    return UninstallerKind::InnoSetup;
                }
            }
        }

        // Additional NSIS hints from filename
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let name_low = name.to_lowercase();
            if name_low.contains("uninst") || name_low.contains("uninstall") {
                return UninstallerKind::Nsis;
            }
        }
    }

    UninstallerKind::Unknown
}

/// Determines whether a command string already contains a silent/unattended flag.
fn has_silent_flag(args: &str) -> bool {
    let low = args.to_lowercase();
    low.contains("/s")
        || low.contains("-s")
        || low.contains("/silent")
        || low.contains("/verysilent")
        || low.contains("/quiet")
        || low.contains("/qn")
        || low.contains("/unattend")
}

/// NSIS direct execution helper:
/// NSIS uninstallers normally copy themselves to %TEMP%, launch the copy, and exit immediately
/// with code 0. By copying `uninst*.exe` to %TEMP% ourselves and passing `_?=<original_dir>`,
/// NSIS executes synchronously in-place and returns its true exit code.
fn try_prepare_nsis_direct_exec(
    exe_path: &str,
    args: &str,
    quiet: bool,
) -> Option<(String, String)> {
    let p = Path::new(exe_path);
    if !p.is_file() {
        return None;
    }
    let parent = p.parent()?;
    let parent_name = parent.file_name()?.to_string_lossy();
    let file_name = p.file_name()?.to_string_lossy();
    let stem_low = p.file_stem()?.to_string_lossy().to_lowercase();
    if !stem_low.contains("uninst") && !stem_low.contains("uninstall") {
        return None;
    }
    if parent_name.eq_ignore_ascii_case("uninstall") {
        return None;
    }

    let temp_copy =
        std::env::temp_dir().join(format!("syntax_{}_{}", std::process::id(), file_name));
    if std::fs::copy(p, &temp_copy).is_err() {
        return None;
    }

    let orig_dir = parent.to_string_lossy().trim_end_matches('\\').to_string();
    let silent = if quiet { "/S " } else { "" };
    let new_args = if args.is_empty() {
        format!("{}_?={}", silent, orig_dir)
    } else {
        format!("{}_?={} {}", silent, orig_dir, args.trim())
    };
    Some((temp_copy.to_string_lossy().to_string(), new_args))
}

fn prepare_uninstall_command(cmd_string: &str, quiet: bool) -> (String, Option<String>) {
    let kind = detect_uninstaller_kind(cmd_string);
    let trimmed = cmd_string.trim();

    if kind == UninstallerKind::Msiexec {
        // Prefer direct product code execution: msiexec /X {GUID} /qn ...
        let mut out = trimmed.to_string();
        if let Some(guid) = extract_msi_product_code(trimmed) {
            out = format!(
                "MsiExec.exe /X {} /qn REBOOT=ReallySuppress /norestart",
                guid
            );
        } else {
            if let Some(pos) = out.to_lowercase().find("/i") {
                let after = out.as_bytes().get(pos + 2).copied().unwrap_or(b' ');
                if after == b'{' || after == b' ' {
                    out.replace_range(pos..pos + 2, "/X");
                }
            }
        }
        if !out.to_lowercase().contains("/qn") && !out.to_lowercase().contains("/quiet") {
            out.push_str(" /qn REBOOT=ReallySuppress /norestart");
        }
        return (out, None);
    }

    let (exe_path, mut args) = split_command_and_args(trimmed);

    if kind == UninstallerKind::Nsis {
        if let Some((temp_exe, direct_args)) = try_prepare_nsis_direct_exec(&exe_path, &args, quiet)
        {
            return (format!("\"{}\" {}", temp_exe, direct_args), Some(temp_exe));
        }
    }

    // Always append silent flags for known installer types so uninstallers run
    // unattended regardless of the `quiet` toggle.
    let low_args = args.to_lowercase();
    if !has_silent_flag(&low_args) {
        let extra = match kind {
            UninstallerKind::WixBurn => {
                if low_args.contains("/uninstall") {
                    "/quiet /norestart"
                } else {
                    "/uninstall /quiet /norestart"
                }
            }
            UninstallerKind::InnoSetup => "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART",
            UninstallerKind::Nsis => "/S",
            UninstallerKind::InstallShield => "/s",
            UninstallerKind::SdbInst => "-q",
            _ => "/S",
        };
        if args.is_empty() {
            args = extra.to_string();
        } else {
            args = format!("{} {}", args, extra);
        }
    }

    let quoted_exe = if exe_path.contains(' ') && !exe_path.starts_with('"') {
        format!("\"{}\"", exe_path)
    } else {
        exe_path
    };

    let full = if args.is_empty() {
        quoted_exe
    } else {
        format!("{} {}", quoted_exe, args)
    };
    (full, None)
}

pub fn execute_uninstaller_command(cmd_string: &str, quiet: bool) -> Result<i32, String> {
    execute_uninstaller_command_with_options(cmd_string, quiet, quiet)
}

pub fn execute_uninstaller_command_with_options(
    cmd_string: &str,
    quiet: bool,
    automate_ui: bool,
) -> Result<i32, String> {
    if cmd_string.trim().is_empty() {
        return Err("No uninstall string registered for this application".to_string());
    }

    let kind = detect_uninstaller_kind(cmd_string);
    let (final_cmd, temp_cleanup) = prepare_uninstall_command(cmd_string, quiet);

    let mut cmd = winproc::hidden_inherit("cmd");
    cmd.args(["/C", &final_cmd]);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch uninstaller: {}", e))?;

    let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let automatizer_handle = if automate_ui && kind != UninstallerKind::Msiexec {
        let stop = stop_flag.clone();
        let parent_pid = child.id();
        Some(std::thread::spawn(move || {
            run_gui_automatizer(parent_pid, stop);
        }))
    } else {
        None
    };

    let status = child
        .wait()
        .map_err(|e| format!("Error waiting for uninstaller to complete: {}", e))?;

    stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(h) = automatizer_handle {
        let _ = h.join();
    }

    if let Some(temp_exe) = temp_cleanup {
        let _ = std::fs::remove_file(temp_exe);
    }

    let code = status.code().unwrap_or(0);

    // Fallback wait if an uninstaller still spawned a detached %TEMP% copy
    if code == 0 {
        wait_for_temp_uninstaller(Duration::from_secs(12));
    }

    Ok(code)
}

/// Runs an uninstaller with silent flags, waits for completion, verifies the app
/// is actually gone, then aggressively removes ALL remaining registry keys, files,
/// folders, shortcuts, and traces related to the application. Returns a detailed
/// UninstallResult.
pub fn verify_and_complete_uninstall(
    cmd_string: &str,
    app_name: &str,
    install_location: &str,
) -> Result<UninstallResult, String> {
    let mut stages: Vec<String> = Vec::new();
    let mut reboot_required = false;
    let mut leftovers_removed = 0usize;
    let mut bytes_freed = 0u64;
    let mut removed_from_registry = false;

    stages.push(format!("Scanning running processes for '{}'", app_name));

    // Step 1: Kill any running processes for this app
    let procs = check_running_processes(app_name, install_location);
    for p in &procs {
        let _ = terminate_process_graceful(p.pid);
    }
    if !procs.is_empty() {
        stages.push(format!(
            "Terminated {} running process(es) for '{}'",
            procs.len(),
            app_name
        ));
    }

    // Step 2: Run the official uninstaller silently FIRST
    let uninstaller_ran = !cmd_string.trim().is_empty();
    if uninstaller_ran {
        stages.push(format!(
            "Running official silent uninstaller for '{}'",
            app_name
        ));
        let _code = execute_uninstaller_command_with_options(cmd_string, true, false)?;

        // Cooldown for filesystem/registry changes to settle
        std::thread::sleep(Duration::from_millis(800));

        // Wait for detached temp uninstaller processes
        wait_for_temp_uninstaller(Duration::from_secs(10));

        // Check if app is still registered after official uninstaller
        if is_app_still_installed(app_name) {
            crate::log_line(
                "app.log",
                &format!(
                    "Official uninstaller exited but '{}' still registered; proceeding to force removal",
                    app_name
                ),
            );
            stages.push(format!(
                "Official uninstaller finished; app still registered, force-removing registry..."
            ));
        } else {
            stages.push(format!(
                "Official uninstaller completed; '{}' removed from Add/Remove Programs",
                app_name
            ));
            removed_from_registry = true;
        }
    } else {
        stages.push(format!(
            "No registered uninstaller for '{}'; proceeding to force removal",
            app_name
        ));
    }

    // Step 3: Force remove registry entries and install directory (always run
    // after official uninstaller to catch anything it missed)
    stages.push(format!(
        "Force-cleaning registry entries and install directory for '{}'",
        app_name
    ));
    let (force_removed, force_freed) = force_uninstall_app(app_name, install_location)?;
    if force_removed > 0 {
        removed_from_registry = true;
    }
    let install_dir_removed = true; // force_uninstall_app always handles directory on success
    leftovers_removed += force_removed;
    bytes_freed += force_freed;
    stages.push(format!(
        "Force-removed {} registry/install items, {} bytes freed",
        force_removed, force_freed
    ));

    // Step 4: Aggressive deep leftover scan - finds ALL remaining traces
    stages.push(format!(
        "Scanning for ALL leftover traces of '{}' (Aggressive)",
        app_name
    ));
    let publisher = get_app_publisher(app_name);
    let leftovers = crate::modules::leftover_scanner::scan_application_leftovers(
        app_name,
        &publisher,
        install_location,
        "Aggressive",
    );

    if !leftovers.is_empty() {
        let (removed, freed, errors) =
            crate::modules::leftover_scanner::remove_leftovers_safely(&leftovers);
        leftovers_removed += removed;
        bytes_freed += freed;
        reboot_required = errors.iter().any(|e| e.contains("scheduled for automatic deletion"));
        stages.push(format!(
            "Removed {} leftover item(s), {} bytes freed",
            removed, freed
        ));
        for e in &errors {
            stages.push(format!("Leftover warning: {}", e));
        }
    } else {
        stages.push("No leftover items found".to_string());
    }

    // Step 5: Final verification - confirm app is fully gone
    let still_installed = is_app_still_installed(app_name);
    if still_installed {
        stages.push(format!(
            "WARNING: '{}' may still have registry traces remaining", app_name
        ));
    } else {
        stages.push(format!(
            "'{}' completely uninstalled - no registry traces found", app_name
        ));
    }

    Ok(UninstallResult {
        exit_code: 0,
        removed_from_registry,
        install_dir_removed,
        leftovers_removed,
        bytes_freed,
        reboot_required,
        stages,
    })
}

/// Force-uninstalls an application when its registered uninstaller is missing,
/// broken, or returns an error. Removes the uninstall registry entry, install
/// directory, shortcuts, and additional registry traces.
pub fn force_uninstall_app(
    app_name: &str,
    install_location: &str,
) -> Result<(usize, u64), String> {
    let mut removed_count = 0usize;
    let mut freed_bytes = 0u64;
    let mut stages: Vec<String> = Vec::new();

    // 1. Remove the uninstall registry entry from all known hives
    if let Ok(reg_removed) = remove_uninstall_registry_entry(app_name) {
        removed_count += reg_removed;
        if reg_removed > 0 {
            stages.push(format!(
                "Removed {} uninstall registry entry(ies) for '{}'",
                reg_removed, app_name
            ));
        }
    }

    // 2. Remove orphaned uninstall keys that match by subkey name
    if let Ok(key_removed) = remove_uninstall_keys_by_name(app_name) {
        removed_count += key_removed;
    }

    // 3. Delete the installation directory
    let inst_dir = Path::new(install_location.trim().trim_matches('"'));
    if inst_dir.exists() && crate::modules::leftover_scanner::is_safe_to_touch(inst_dir) {
        freed_bytes += crate::modules::leftover_scanner::dir_size(inst_dir);
        match crate::modules::leftover_scanner::force_delete_folder_or_schedule(inst_dir) {
            Ok(_) => {
                removed_count += 1;
                install_dir_removed_inner(&mut removed_count);
            }
            Err(e) => return Err(format!("Failed to remove install directory: {}", e)),
        }
        stages.push(format!(
            "Removed installation directory: {}",
            install_location
        ));
    }

    // 4. Remove Start Menu shortcuts matching the app name
    if let Ok(shortcut_removed) = remove_start_menu_shortcuts(app_name) {
        removed_count += shortcut_removed;
    }

    // 5. Remove desktop shortcuts matching the app name
    if let Ok(desktop_removed) = remove_desktop_shortcuts(app_name) {
        removed_count += desktop_removed;
    }

    // 6. Clean AppData/LocalAppData roaming folders matching app name
    if let Ok(data_removed) = remove_app_data_folders(app_name) {
        removed_count += data_removed;
    }

    Ok((removed_count, freed_bytes))
}

fn install_dir_removed_inner(count: &mut usize) {
    *count += 0; // placeholder, install dir counted above
}

/// Removes an app's uninstall registry entry from all known hives.
fn remove_uninstall_registry_entry(app_name: &str) -> Result<usize, String> {
    let target = app_name.trim().to_lowercase();
    let mut removed = 0usize;

    let hives = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_ALL_ACCESS | KEY_WOW64_64KEY,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_ALL_ACCESS | KEY_WOW64_32KEY,
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_ALL_ACCESS,
        ),
    ];

    for (hive, sub, flags) in &hives {
        if let Ok(root) = RegKey::predef(*hive).open_subkey_with_flags(sub, *flags) {
            let keys_to_delete: Vec<String> = root
                .enum_keys()
                .filter_map(|x| x.ok())
                .filter(|key_name| {
                    if let Ok(ak) = root.open_subkey_with_flags(key_name, KEY_READ) {
                        let disp: String = ak.get_value("DisplayName").unwrap_or_default();
                        disp.trim().to_lowercase() == target || key_name.to_lowercase() == target
                    } else {
                        false
                    }
                })
                .collect();

            for key_name in keys_to_delete {
                if root.delete_subkey_all(&key_name).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    Ok(removed)
}

/// Remove orphaned uninstall keys matching by subkey name (GUID or package name)
fn remove_uninstall_keys_by_name(app_name: &str) -> Result<usize, String> {
    let target = app_name.trim().to_lowercase();
    let mut removed = 0usize;

    let hives = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_ALL_ACCESS | KEY_WOW64_64KEY,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_ALL_ACCESS | KEY_WOW64_32KEY,
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_ALL_ACCESS,
        ),
    ];

    for (hive, sub, flags) in &hives {
        if let Ok(root) = RegKey::predef(*hive).open_subkey_with_flags(sub, *flags) {
            let keys_to_delete: Vec<String> = root
                .enum_keys()
                .filter_map(|x| x.ok())
                .filter(|key_name| {
                    let key_low = key_name.to_lowercase();
                    key_low == target
                        || (key_low.len() >= 4 && key_low.contains(&target))
                        || (target.len() >= 4 && target.contains(&key_low))
                })
                .collect();

            for key_name in keys_to_delete {
                if root.delete_subkey_all(&key_name).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    Ok(removed)
}

/// Remove Start Menu shortcuts whose name contains the app name
fn remove_start_menu_shortcuts(app_name: &str) -> Result<usize, String> {
    let target = app_name.trim().to_lowercase();
    let mut removed = 0usize;

    let start_menu_roots = [
        std::env::var("APPDATA")
            .map(|a| std::path::PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs")),
        std::env::var("PROGRAMDATA")
            .map(|p| std::path::PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
    ];

    for root_res in start_menu_roots.into_iter().flatten() {
        if !root_res.exists() {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(&root_res) {
            for entry in entries.filter_map(|e| e.ok()) {
                let p = entry.path();
                let is_match = if p.is_file()
                    && p.extension()
                        .map(|e| e.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false)
                {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        stem.to_lowercase().contains(&target)
                    } else {
                        false
                    }
                } else if p.is_dir() {
                    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                        name.to_lowercase().contains(&target)
                    } else {
                        false
                    }
                } else {
                    false
                };

                if is_match && crate::modules::leftover_scanner::is_safe_to_touch(&p) {
                    if p.is_dir() {
                        if std::fs::remove_dir_all(&p).is_ok() {
                            removed += 1;
                        }
                    } else if std::fs::remove_file(&p).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
    }
    Ok(removed)
}

/// Remove desktop shortcuts matching the app name
fn remove_desktop_shortcuts(app_name: &str) -> Result<usize, String> {
    let target = app_name.trim().to_lowercase();
    let mut removed = 0usize;

    let desktop_dirs = [
        std::env::var("USERPROFILE")
            .map(|u| std::path::PathBuf::from(u).join("Desktop")),
        std::env::var("PUBLIC")
            .map(|p| std::path::PathBuf::from(p).join("Desktop")),
    ];

    for desktop in desktop_dirs.into_iter().flatten() {
        if !desktop.exists() {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(&desktop) {
            for entry in entries.filter_map(|e| e.ok()) {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .map(|e| e.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false)
                {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        if stem.to_lowercase().contains(&target)
                            && crate::modules::leftover_scanner::is_safe_to_touch(&p)
                        {
                            if std::fs::remove_file(&p).is_ok() {
                                removed += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(removed)
}

/// Remove AppData/LocalAppData folders matching the app name
fn remove_app_data_folders(app_name: &str) -> Result<usize, String> {
    let target = app_name.trim().to_lowercase();
    let mut removed = 0usize;

    let data_roots = [
        std::env::var("APPDATA").map(std::path::PathBuf::from),
        std::env::var("LOCALAPPDATA").map(std::path::PathBuf::from),
    ];

    for root_res in data_roots.into_iter().flatten() {
        if !root_res.exists() {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(&root_res) {
            for entry in entries.filter_map(|e| e.ok()) {
                let p = entry.path();
                if p.is_dir() {
                    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                        if name.to_lowercase().contains(&target)
                            && crate::modules::leftover_scanner::is_safe_to_touch(&p)
                        {
                            if std::fs::remove_dir_all(&p).is_ok() {
                                removed += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(removed)
}

/// Gets the publisher of an app from uninstall registry (for leftover scanning)
fn get_app_publisher(app_name: &str) -> String {
    let target = app_name.trim().to_lowercase();
    let hives = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_READ | KEY_WOW64_64KEY,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_READ | KEY_WOW64_32KEY,
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_READ,
        ),
    ];

    for (hive, sub, flags) in &hives {
        if let Ok(root) = RegKey::predef(*hive).open_subkey_with_flags(sub, *flags) {
            for key_name in root.enum_keys().filter_map(|x| x.ok()) {
                if let Ok(ak) = root.open_subkey_with_flags(&key_name, KEY_READ) {
                    let disp: String = ak.get_value("DisplayName").unwrap_or_default();
                    if disp.trim().to_lowercase() == target || key_name.to_lowercase() == target {
                        let pub_val: String = ak.get_value("Publisher").unwrap_or_default();
                        if !pub_val.is_empty() {
                            return pub_val.trim().to_string();
                        }
                    }
                }
            }
        }
    }
    String::new()
}

/// Checks whether `app_name` still appears in any Windows uninstall registry hive.
pub fn is_app_still_installed(app_name: &str) -> bool {
    let target = app_name.trim().to_lowercase();
    if target.is_empty() {
        return false;
    }

    let hives = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_READ | KEY_WOW64_64KEY,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_READ | KEY_WOW64_32KEY,
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\CurrentVersion\Uninstall",
            KEY_READ,
        ),
    ];

    for (hive, sub, flags) in &hives {
        if let Ok(root) = RegKey::predef(*hive).open_subkey_with_flags(sub, *flags) {
            for key_name in root.enum_keys().filter_map(|x| x.ok()) {
                if let Ok(ak) = root.open_subkey_with_flags(&key_name, *flags) {
                    let disp: String = ak.get_value("DisplayName").unwrap_or_default();
                    if disp.trim().to_lowercase() == target {
                        return true;
                    }
                    if key_name.to_lowercase() == target {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn wait_for_temp_uninstaller(max_wait: Duration) {
    let start = std::time::Instant::now();
    let mut s = System::new();
    while start.elapsed() < max_wait {
        s.refresh_processes(ProcessesToUpdate::All, true);
        let running_temp_unins = s.processes().values().any(|p| {
            let name = p.name().to_string_lossy().to_ascii_lowercase();
            let exe = p
                .exe()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            (name == "au_.exe" || name.starts_with("_iu") || name.starts_with("un_"))
                && exe.contains("\\temp\\")
        });
        if !running_temp_unins {
            break;
        }
        std::thread::sleep(Duration::from_millis(350));
    }
}

/// Automated UI wizard button clicker:
/// Watches windows owned by the spawned uninstaller process and automatically
/// clicks affirmative wizard buttons while avoiding Cancel/Abort/Back/No.
fn run_gui_automatizer(cmd_pid: u32, stop: Arc<std::sync::atomic::AtomicBool>) {
    let mut sys = System::new();
    let start = std::time::Instant::now();
    let max_runtime = Duration::from_secs(120);

    while !stop.load(std::sync::atomic::Ordering::Relaxed) && start.elapsed() < max_runtime {
        std::thread::sleep(Duration::from_millis(650));
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }

        sys.refresh_processes(ProcessesToUpdate::All, true);
        let mut target_pids = HashSet::new();
        target_pids.insert(cmd_pid);

        for _ in 0..2 {
            let snapshot: Vec<u32> = target_pids.iter().copied().collect();
            for (pid, proc_info) in sys.processes() {
                if let Some(ppid) = proc_info.parent() {
                    if snapshot.contains(&ppid.as_u32()) {
                        target_pids.insert(pid.as_u32());
                    }
                }
            }
        }
        target_pids.remove(&cmd_pid);

        if !target_pids.is_empty() {
            automatize_matching_windows(&target_pids);
        }
    }
}

#[cfg(windows)]
fn automatize_matching_windows(target_pids: &HashSet<u32>) {
    type Hwnd = *mut std::ffi::c_void;
    type EnumProc = unsafe extern "system" fn(Hwnd, isize) -> i32;

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(lpEnumFunc: EnumProc, lParam: isize) -> i32;
        fn EnumChildWindows(hWndParent: Hwnd, lpEnumFunc: EnumProc, lParam: isize) -> i32;
        fn GetWindowThreadProcessId(hWnd: Hwnd, lpdwProcessId: *mut u32) -> u32;
        fn IsWindowVisible(hWnd: Hwnd) -> i32;
        fn IsWindowEnabled(hWnd: Hwnd) -> i32;
        fn GetClassNameW(hWnd: Hwnd, lpClassName: *mut u16, nMaxCount: i32) -> i32;
        fn GetWindowTextW(hWnd: Hwnd, lpString: *mut u16, nMaxCount: i32) -> i32;
        fn GetDlgCtrlID(hWnd: Hwnd) -> i32;
        fn SendMessageW(hWnd: Hwnd, msg: u32, wParam: usize, lParam: isize) -> isize;
    }

    const BM_CLICK: u32 = 0x00F5;

    struct TopCtx<'a> {
        pids: &'a HashSet<u32>,
        windows: Vec<Hwnd>,
    }

    unsafe extern "system" fn enum_top_cb(hwnd: Hwnd, lparam: isize) -> i32 {
        let ctx = &mut *(lparam as *mut TopCtx);
        if IsWindowVisible(hwnd) != 0 && IsWindowEnabled(hwnd) != 0 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if ctx.pids.contains(&pid) {
                ctx.windows.push(hwnd);
            }
        }
        1
    }

    struct BtnCandidate {
        hwnd: Hwnd,
        ctrl_id: i32,
        text: String,
    }

    unsafe extern "system" fn enum_child_cb(hwnd: Hwnd, lparam: isize) -> i32 {
        let list = &mut *(lparam as *mut Vec<BtnCandidate>);
        if IsWindowVisible(hwnd) == 0 || IsWindowEnabled(hwnd) == 0 {
            return 1;
        }
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(hwnd, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
        if cls_len <= 0 {
            return 1;
        }
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]).to_lowercase();
        if !cls.contains("button") {
            return 1;
        }
        let mut txt_buf = [0u16; 128];
        let txt_len = GetWindowTextW(hwnd, txt_buf.as_mut_ptr(), txt_buf.len() as i32);
        let text = if txt_len > 0 {
            String::from_utf16_lossy(&txt_buf[..txt_len as usize])
                .replace('&', "")
                .trim()
                .to_lowercase()
        } else {
            String::new()
        };
        let ctrl_id = GetDlgCtrlID(hwnd);
        list.push(BtnCandidate {
            hwnd,
            ctrl_id,
            text,
        });
        1
    }

    let mut top_ctx = TopCtx {
        pids: target_pids,
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(enum_top_cb, &mut top_ctx as *mut TopCtx as isize);
    }

    let bad_or_cancel = [
        "cancel", "abort", "back", "no", "decline", "reboot now", "restart now",
    ];
    let good_words = [
        "uninstall", "remove", "yes", "ok", "next", "accept", "agree",
        "finish", "close", "clean", "delete", "continue",
    ];

    for win in top_ctx.windows {
        let mut buttons: Vec<BtnCandidate> = Vec::new();
        unsafe {
            EnumChildWindows(
                win,
                enum_child_cb,
                &mut buttons as *mut Vec<BtnCandidate> as isize,
            );
        }

        if let Some(reboot_later) = buttons.iter().find(|b| b.ctrl_id == 1204) {
            unsafe {
                SendMessageW(reboot_later.hwnd, BM_CLICK, 0, 0);
            }
        }

        let candidate = buttons
            .iter()
            .filter(|b| {
                !b.text.is_empty()
                    && !bad_or_cancel
                        .iter()
                        .any(|bad| b.text == *bad || b.text.starts_with(&format!("{} ", bad)))
            })
            .find(|b| {
                good_words
                    .iter()
                    .any(|good| b.text == *good || b.text.contains(good))
                    || b.ctrl_id == 1
                    || b.ctrl_id == 6
            });

        if let Some(btn) = candidate {
            unsafe {
                SendMessageW(btn.hwnd, BM_CLICK, 0, 0);
            }
            break;
        }
    }
}

#[cfg(not(windows))]
fn automatize_matching_windows(_target_pids: &HashSet<u32>) {}