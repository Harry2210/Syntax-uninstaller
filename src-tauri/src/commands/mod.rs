use crate::modules::{
    applications::{self, InstalledApp},
    backup::{self, BackupRecord},
    browser::{self, BrowserExtension},
    cache,
    cleaner::{self, CleanCategory},
    context_menu::{self, ContextMenuItem},
    debloater::{self, DebloatItem},
    icon_extractor,
    leftover_scanner::{self, LeftoverItem},
    monitor::{self, InstallationTrace, SystemSnapshot},
    progress,
    processes::{self, ProcessInfo},
    report_generator,
    scheduled_tasks::{self, ScheduledTaskItem},
    services::{self, WinService},
    software_updater::{
        self, SoftwareUpdate, UpdateOutcome, UpdateProgress, UpdateScan, UpdateSummary,
    },
    space_analyzer::{self, SpaceReport, SpaceScanProgress},
    startup::{self, StartupItem},
    system_info::{self, SystemSpecs},
    tools::{self, WinTool},
    tweaks,
    uninstaller::{self, ProcessMatch, UninstallResult},
    unlocker::{self, LockedFileStatus},
    windows_apps::{self, WindowsApp},
};
use tauri::Emitter;

/*
 * PERFORMANCE NOTE
 * ----------------
 * Tauri executes synchronous commands on the main (UI) thread, so every
 * registry scan, PowerShell spawn and disk walk used to freeze the window for
 * seconds. Every command that touches the registry, the file system, PowerShell
 * or a child process is now `async` and delegates to `spawn_blocking`, which
 * runs it on the blocking thread pool while the WebView keeps painting.
 */

#[tauri::command]
pub async fn get_installed_applications(app: tauri::AppHandle) -> Vec<InstalledApp> {
    match tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "app_scanner", "scanning", 20, "Scanning registry uninstall keys...");
        let apps = applications::get_installed_apps();
        progress::emit_progress(&app, "app_scanner", "complete", 100, format!("Found {} installed applications", apps.len()));
        apps
    }).await {
        Ok(apps) => {
            crate::log_line(
                "app.log",
                &format!("Application scan returned {} entries", apps.len()),
            );
            apps
        }
        Err(e) => {
            crate::log_line("app.log", &format!("Application scan failed: {}", e));
            Vec::new()
        }
    }
}

#[tauri::command]
pub async fn get_windows_apps(app: tauri::AppHandle) -> Vec<WindowsApp> {
    progress::emit_progress(&app, "app_scanner", "scanning", 50, "Enumerating Windows Store apps...");
    let result = tauri::async_runtime::spawn_blocking(windows_apps::get_installed_windows_apps)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "app_scanner", "complete", 100, format!("Found {} Windows apps", result.len()));
    result
}

#[tauri::command]
pub async fn uninstall_windows_app(app: tauri::AppHandle, package_full_name: String) -> Result<(), String> {
    progress::emit_progress(&app, "uninstaller", "removing", 50, format!("Removing Windows app: {}", package_full_name));
    tauri::async_runtime::spawn_blocking(move || {
        windows_apps::remove_windows_app(&package_full_name)
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn run_uninstaller(
    app: tauri::AppHandle,
    cmd: String,
    app_name: String,
    install_location: String,
) -> Result<UninstallResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Emit progress stage: starting
        let _ = app.emit("uninstall-progress", serde_json::json!({
            "stage": "starting",
            "percent": 5,
            "message": format!("Preparing to uninstall {}", app_name)
        }));

        let result = uninstaller::verify_and_complete_uninstall(&cmd, &app_name, &install_location);

        // Emit progress stage: completed
        let _ = app.emit("uninstall-progress", serde_json::json!({
            "stage": "completed",
            "percent": 100,
            "message": format!("Uninstallation of {} finished", app_name),
            "result": result
        }));

        result
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

/// Force-removes an application when its registered uninstaller is missing,
/// broken, or has already failed. Deletes the uninstall registry entry, the
/// installation directory, shortcuts, and app data folders directly.
#[tauri::command]
pub async fn force_uninstall(
    app: tauri::AppHandle,
    app_name: String,
    install_location: String,
) -> Result<UninstallResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _ = app.emit("uninstall-progress", serde_json::json!({
            "stage": "force_start",
            "percent": 10,
            "message": format!("Force-removing {} (no working uninstaller)", app_name)
        }));

        let (removed, freed) = uninstaller::force_uninstall_app(&app_name, &install_location)?;

        let result = UninstallResult {
            exit_code: 0,
            removed_from_registry: removed > 0,
            install_dir_removed: true,
            leftovers_removed: removed,
            bytes_freed: freed,
            reboot_required: false,
            stages: vec![format!(
                "Force-removed '{}': {} items, {} bytes freed",
                app_name, removed, freed
            )],
        };

        let _ = app.emit("uninstall-progress", serde_json::json!({
            "stage": "force_completed",
            "percent": 100,
            "message": format!("Force removal of {} finished", app_name),
            "result": result
        }));

        Ok(result)
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn check_app_processes(app_name: String, install_dir: String) -> Vec<ProcessMatch> {
    tauri::async_runtime::spawn_blocking(move || {
        uninstaller::check_running_processes(&app_name, &install_dir)
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn kill_app_process(pid: u32) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || uninstaller::kill_process_by_pid(pid))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn get_system_restore_status() -> uninstaller::SystemRestoreStatus {
    tauri::async_runtime::spawn_blocking(uninstaller::get_system_restore_status)
        .await
        .unwrap_or_else(|_| uninstaller::SystemRestoreStatus {
            enabled: false,
            system_drive: "C:".to_string(),
            protection_status: "Unknown".to_string(),
            message: "Unable to query Windows System Protection status.".to_string(),
        })
}

#[tauri::command]
pub async fn set_system_restore_enabled(
    enabled: bool,
    drive: Option<String>,
) -> Result<uninstaller::SystemRestoreStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        uninstaller::set_system_restore_enabled(enabled, drive.as_deref())
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn create_restore_point(description: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        uninstaller::create_system_restore_point(&description)
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn scan_program_files_orphans(app: tauri::AppHandle) -> Vec<LeftoverItem> {
    progress::emit_progress(&app, "uninstaller", "scanning", 50, "Scanning Program Files for orphans...");
    let result = tauri::async_runtime::spawn_blocking(leftover_scanner::scan_program_files_orphans)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "uninstaller", "complete", 100, format!("Found {} orphaned items", result.len()));
    result
}

#[tauri::command]
pub async fn get_windows_optional_features(app: tauri::AppHandle) -> Vec<InstalledApp> {
    progress::emit_progress(&app, "app_scanner", "scanning", 50, "Checking Windows optional features...");
    let result = tauri::async_runtime::spawn_blocking(applications::get_windows_optional_features)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "app_scanner", "complete", 100, format!("Found {} optional features", result.len()));
    result
}

#[tauri::command]
pub async fn verify_app_certificate(
    app: tauri::AppHandle,
    install_location: String,
    uninstall_string: String,
) -> Option<String> {
    progress::emit_progress(&app, "app_scanner", "verifying", 50, "Verifying application certificate...");
    let result = tauri::async_runtime::spawn_blocking(move || {
        if !install_location.trim().is_empty() {
            let dir = std::path::Path::new(install_location.trim().trim_matches('"'));
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.filter_map(|e| e.ok()).take(12) {
                    let p = entry.path();
                    if p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("exe"))
                        .unwrap_or(false)
                    {
                        if let Some(signer) =
                            applications::verify_executable_certificate(&p.to_string_lossy())
                        {
                            return Some(signer);
                        }
                    }
                }
            }
        }
        applications::verify_executable_certificate(&uninstall_string)
    })
    .await
    .unwrap_or(None);
    progress::emit_progress(&app, "app_scanner", "complete", 100, "Certificate verification complete.");
    result
}

#[tauri::command]
pub async fn scan_leftovers(
    app_name: String,
    publisher: String,
    install_location: String,
    scan_level: String,
) -> Vec<LeftoverItem> {
    tauri::async_runtime::spawn_blocking(move || {
        leftover_scanner::scan_application_leftovers(
            &app_name,
            &publisher,
            &install_location,
            &scan_level,
        )
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn remove_leftovers(items: Vec<LeftoverItem>) -> (usize, u64, Vec<String>) {
    tauri::async_runtime::spawn_blocking(move || leftover_scanner::remove_leftovers_safely(&items))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn get_startup_items(app: tauri::AppHandle) -> Vec<StartupItem> {
    tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "startup", "scanning", 50, "Enumerating startup entries...");
        let result = startup::get_startup_entries();
        progress::emit_progress(&app, "startup", "complete", 100, format!("Found {} startup items", result.len()));
        result
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn toggle_startup_item(app: tauri::AppHandle, id: String, enabled: bool) -> Result<(), String> {
    progress::emit_progress(&app, "startup", "toggling", 50, format!("{} startup entry: {}", if enabled { "Enable" } else { "Disable" }, id));
    tauri::async_runtime::spawn_blocking(move || startup::toggle_startup_entry(&id, enabled))
        .await
        .map_err(|e| format!("Task failed: {}", e))?
}

#[tauri::command]
pub async fn remove_startup_item(app: tauri::AppHandle, id: String, command: String) -> Result<(), String> {
    progress::emit_progress(&app, "startup", "removing", 50, format!("Removing startup entry: {}", id));
    tauri::async_runtime::spawn_blocking(move || startup::remove_startup_entry(&id, &command))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_last_bios_time(app: tauri::AppHandle) -> f64 {
    progress::emit_progress(&app, "system_info", "scanning", 50, "Reading BIOS POST time...");
    let result = tauri::async_runtime::spawn_blocking(startup::get_last_bios_time)
        .await
        .unwrap_or(12.0);
    progress::emit_progress(&app, "system_info", "complete", 100, "BIOS time retrieved.");
    result
}

#[tauri::command]
pub async fn get_services(app: tauri::AppHandle) -> Vec<WinService> {
    tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "services", "scanning", 30, "Enumerating Windows services...");
        let result = services::get_windows_services();
        progress::emit_progress(&app, "services", "complete", 100, format!("Found {} services", result.len()));
        result
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn manage_service(app: tauri::AppHandle, service_name: String, action: String) -> Result<(), String> {
    progress::emit_progress(&app, "services", "managing", 50, format!("{} service: {}", action, service_name));
    tauri::async_runtime::spawn_blocking(move || services::manage_service(&service_name, &action))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn get_scheduled_tasks(app: tauri::AppHandle) -> Vec<ScheduledTaskItem> {
    tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "scheduled_tasks", "scanning", 30, "Enumerating scheduled tasks...");
        let result = scheduled_tasks::get_scheduled_tasks();
        progress::emit_progress(&app, "scheduled_tasks", "complete", 100, format!("Found {} tasks", result.len()));
        result
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn toggle_task(
    app: tauri::AppHandle,
    task_name: String,
    enable: bool,
    task_path: Option<String>,
) -> Result<(), String> {
    progress::emit_progress(&app, "scheduled_tasks", "toggling", 50, format!("{} task: {}", if enable { "Enable" } else { "Disable" }, task_name));
    tauri::async_runtime::spawn_blocking(move || {
        scheduled_tasks::toggle_scheduled_task(&task_name, enable, task_path.as_deref())
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn get_processes(app: tauri::AppHandle) -> Vec<ProcessInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "processes", "scanning", 50, "Enumerating running processes...");
        let result = processes::get_running_processes();
        progress::emit_progress(&app, "processes", "complete", 100, format!("Found {} processes", result.len()));
        result
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn terminate_process(app: tauri::AppHandle, pid: u32) -> Result<(), String> {
    progress::emit_progress(&app, "processes", "terminating", 50, format!("Terminating process PID {}", pid));
    tauri::async_runtime::spawn_blocking(move || processes::terminate_process(pid))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn get_browser_extensions(app: tauri::AppHandle) -> Vec<BrowserExtension> {
    progress::emit_progress(&app, "browser_cleaner", "scanning", 50, "Enumerating browser extensions...");
    let result = tauri::async_runtime::spawn_blocking(browser::get_installed_extensions)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "browser_cleaner", "complete", 100, format!("Found {} extensions", result.len()));
    result
}

#[tauri::command]
pub async fn scan_junk_files(app: tauri::AppHandle) -> Vec<CleanCategory> {
    tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "junk_cleaner", "scanning", 10, "Scanning temporary files...");
        let result = cleaner::scan_junk_categories();
        progress::emit_progress(&app, "junk_cleaner", "complete", 100, "Junk scan complete.");
        result
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn scan_windows_traces(app: tauri::AppHandle) -> Vec<CleanCategory> {
    tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "windows_cleaner", "scanning", 10, "Scanning Windows traces...");
        let result = cleaner::scan_windows_traces();
        progress::emit_progress(&app, "windows_cleaner", "complete", 100, "Windows trace scan complete.");
        result
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn scan_browser_traces(app: tauri::AppHandle) -> Vec<CleanCategory> {
    tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "browser_cleaner", "scanning", 10, "Scanning browser caches...");
        let result = cleaner::scan_browser_traces();
        progress::emit_progress(&app, "browser_cleaner", "complete", 100, "Browser trace scan complete.");
        result
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn scan_office_traces(app: tauri::AppHandle) -> Vec<CleanCategory> {
    tauri::async_runtime::spawn_blocking(move || {
        progress::emit_progress(&app, "office_cleaner", "scanning", 10, "Scanning Office traces...");
        let result = cleaner::scan_office_traces();
        progress::emit_progress(&app, "office_cleaner", "complete", 100, "Office trace scan complete.");
        result
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn clean_files(app: tauri::AppHandle, file_paths: Vec<String>) -> (usize, u64, Vec<String>) {
    progress::emit_progress(&app, "cleaner", "cleaning", 10, format!("Cleaning {} file(s)...", file_paths.len()));
    let result = tauri::async_runtime::spawn_blocking(move || cleaner::clean_files(&file_paths))
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "cleaner", "complete", 100, format!("Cleaned {} items, freed {} bytes", result.0, result.1));
    result
}

#[tauri::command]
pub async fn secure_delete_files(
    app: tauri::AppHandle,
    file_paths: Vec<String>,
    passes: u32,
) -> (usize, u64, Vec<String>) {
    progress::emit_progress(&app, "cleaner", "shredding", 10, format!("Securely shredding {} file(s)...", file_paths.len()));
    let result = tauri::async_runtime::spawn_blocking(move || cleaner::secure_shred_files(&file_paths, passes))
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "cleaner", "complete", 100, format!("Shredded {} items, freed {} bytes", result.0, result.1));
    result
}

#[tauri::command]
pub async fn sanitize_free_space(
    app: tauri::AppHandle,
    drive: String,
    method: String,
) -> Result<String, String> {
    progress::emit_progress(&app, "cleaner", "sanitizing", 10, format!("Sanitizing free space on {}...", drive));
    let result = tauri::async_runtime::spawn_blocking(move || cleaner::sanitize_free_space(&drive, &method))
        .await
        .map_err(|e| format!("Background task failed: {}", e))??;
    progress::emit_progress(&app, "cleaner", "complete", 100, "Free space sanitization complete.");
    Ok(result)
}

#[tauri::command]
pub async fn get_windows_tools(app: tauri::AppHandle) -> Vec<WinTool> {
    progress::emit_progress(&app, "tools", "scanning", 50, "Enumerating Windows tools...");
    let result = tools::get_available_tools();
    progress::emit_progress(&app, "tools", "complete", 100, format!("Found {} tools", result.len()));
    result
}

#[tauri::command]
pub async fn launch_tool(app: tauri::AppHandle, command: String) -> Result<(), String> {
    progress::emit_progress(&app, "tools", "launching", 50, format!("Launching tool: {}", command));
    tauri::async_runtime::spawn_blocking(move || tools::launch_tool(&command))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

// --- WinTune tweaks (reversible, backed up first) ---

#[tauri::command]
pub async fn get_tweaks(app: tauri::AppHandle) -> Vec<tweaks::TweakInfo> {
    progress::emit_progress(&app, "tweaks", "scanning", 50, "Enumerating system tweaks...");
    let result = tauri::async_runtime::spawn_blocking(tweaks::get_tweaks)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "tweaks", "complete", 100, format!("Found {} tweaks", result.len()));
    result
}

#[tauri::command]
pub async fn apply_tweak(app: tauri::AppHandle, id: String) -> Result<String, String> {
    progress::emit_progress(&app, "tweaks", "applying", 50, format!("Applying tweak: {}", id));
    tauri::async_runtime::spawn_blocking(move || tweaks::apply_tweak(&id))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn revert_tweak(app: tauri::AppHandle, id: String) -> Result<String, String> {
    progress::emit_progress(&app, "tweaks", "reverting", 50, format!("Reverting tweak: {}", id));
    tauri::async_runtime::spawn_blocking(move || tweaks::revert_tweak(&id))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn get_hosts_block_status(app: tauri::AppHandle) -> bool {
    progress::emit_progress(&app, "tweaks", "scanning", 50, "Checking hosts file block status...");
    let result = tauri::async_runtime::spawn_blocking(tweaks::hosts_block_status)
        .await
        .unwrap_or(false);
    progress::emit_progress(&app, "tweaks", "complete", 100, "Hosts status retrieved.");
    result
}

#[tauri::command]
pub async fn set_hosts_block(app: tauri::AppHandle, enable: bool) -> Result<String, String> {
    progress::emit_progress(&app, "tweaks", "configuring", 50, format!("{} hosts file blocking", if enable { "Enabling" } else { "Disabling" }));
    tauri::async_runtime::spawn_blocking(move || tweaks::set_hosts_block(enable))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn get_dns_adapters(app: tauri::AppHandle) -> Vec<tweaks::DnsAdapter> {
    progress::emit_progress(&app, "tweaks", "scanning", 50, "Enumerating DNS adapters...");
    let result = tauri::async_runtime::spawn_blocking(tweaks::get_dns_adapters)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "tweaks", "complete", 100, format!("Found {} DNS adapters", result.len()));
    result
}

#[tauri::command]
pub async fn set_dns(
    app: tauri::AppHandle,
    adapter: String,
    primary: String,
    secondary: String,
) -> Result<String, String> {
    progress::emit_progress(&app, "tweaks", "configuring", 50, format!("Configuring DNS on {}", adapter));
    tauri::async_runtime::spawn_blocking(move || tweaks::set_dns(adapter, primary, secondary))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn revert_dns(app: tauri::AppHandle, adapter: String) -> Result<String, String> {
    progress::emit_progress(&app, "tweaks", "reverting", 50, format!("Reverting DNS on {}", adapter));
    tauri::async_runtime::spawn_blocking(move || tweaks::revert_dns(adapter))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn flush_dns(app: tauri::AppHandle) -> Result<(), String> {
    progress::emit_progress(&app, "tweaks", "flushing", 50, "Flushing DNS resolver cache...");
    tauri::async_runtime::spawn_blocking(tweaks::flush_dns)
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn run_benchmark(app: tauri::AppHandle) -> tweaks::BenchResult {
    progress::emit_progress(&app, "tweaks", "benchmarking", 10, "Running system benchmark...");
    let result = tauri::async_runtime::spawn_blocking(tweaks::run_benchmark)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "tweaks", "complete", 100, "Benchmark complete.");
    result
}

#[tauri::command]
pub async fn get_system_specs(app: tauri::AppHandle) -> SystemSpecs {
    progress::emit_progress(&app, "system_info", "scanning", 30, "Gathering system specifications...");
    let result = tauri::async_runtime::spawn_blocking(system_info::get_system_specs)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "system_info", "complete", 100, "System specs retrieved.");
    result
}

#[tauri::command]
pub async fn backup_registry_key(
    app: tauri::AppHandle,
    reg_key_path: String,
    target_name: String,
) -> Result<BackupRecord, String> {
    progress::emit_progress(&app, "backup", "backing_up", 50, format!("Backing up registry key: {}", reg_key_path));
    tauri::async_runtime::spawn_blocking(move || {
        backup::create_registry_backup(&reg_key_path, &target_name)
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn restore_registry_backup(app: tauri::AppHandle, file_path: String) -> Result<(), String> {
    progress::emit_progress(&app, "backup", "restoring", 50, format!("Restoring registry backup: {}", file_path));
    tauri::async_runtime::spawn_blocking(move || backup::restore_registry_backup(&file_path))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn list_backups(app: tauri::AppHandle) -> Vec<BackupRecord> {
    progress::emit_progress(&app, "backup", "scanning", 50, "Listing available backups...");
    let result = tauri::async_runtime::spawn_blocking(backup::list_backups)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "backup", "complete", 100, format!("Found {} backups", result.len()));
    result
}

#[tauri::command]
pub async fn delete_backup(app: tauri::AppHandle, file_path: String) -> Result<(), String> {
    progress::emit_progress(&app, "backup", "deleting", 50, format!("Deleting backup: {}", file_path));
    tauri::async_runtime::spawn_blocking(move || backup::delete_backup(&file_path))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn take_monitor_snapshot(app: tauri::AppHandle) -> SystemSnapshot {
    progress::emit_progress(&app, "monitor", "scanning", 50, "Taking system state snapshot...");
    let result = tauri::async_runtime::spawn_blocking(monitor::take_snapshot)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "monitor", "complete", 100, "Snapshot captured.");
    result
}

#[tauri::command]
pub async fn compare_monitor_snapshot(
    app: tauri::AppHandle,
    before: SystemSnapshot,
    app_hint: String,
) -> InstallationTrace {
    progress::emit_progress(&app, "monitor", "comparing", 50, format!("Comparing snapshots for: {}", app_hint));
    let result = tauri::async_runtime::spawn_blocking(move || monitor::compare_snapshots(&before, &app_hint))
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "monitor", "complete", 100, "Snapshot comparison complete.");
    result
}

#[tauri::command]
pub async fn start_live_monitor(
    app: tauri::AppHandle,
    installer_path: Option<String>,
    app_name: String,
) -> Result<monitor::LiveMonitorStatus, String> {
    progress::emit_progress(&app, "monitor", "starting", 50, format!("Starting live monitor for: {}", app_name));
    tauri::async_runtime::spawn_blocking(move || {
        monitor::start_live_session(installer_path, app_name)
    })
    .await
    .map_err(|e| format!("Failed to spawn monitor: {}", e))?
}

#[tauri::command]
pub async fn get_live_monitor_status(app: tauri::AppHandle) -> monitor::LiveMonitorStatus {
    progress::emit_progress(&app, "monitor", "scanning", 50, "Checking live monitor status...");
    let result = tauri::async_runtime::spawn_blocking(monitor::get_live_session_status)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "monitor", "complete", 100, "Monitor status retrieved.");
    result
}

#[tauri::command]
pub async fn stop_live_monitor(app: tauri::AppHandle, app_name: String) -> Result<InstallationTrace, String> {
    progress::emit_progress(&app, "monitor", "stopping", 50, format!("Stopping live monitor for: {}", app_name));
    tauri::async_runtime::spawn_blocking(move || monitor::stop_live_session(app_name))
        .await
        .map_err(|e| format!("Failed to stop monitor: {}", e))?
}

#[tauri::command]
pub async fn get_installation_traces(app: tauri::AppHandle) -> Result<Vec<InstallationTrace>, String> {
    progress::emit_progress(&app, "monitor", "scanning", 50, "Reading installation traces...");
    let result = tauri::async_runtime::spawn_blocking(|| {
        crate::modules::db::Database::global().get_installation_traces()
    })
    .await
    .map_err(|e| format!("Database task failed: {}", e))??;
    progress::emit_progress(&app, "monitor", "complete", 100, "Installation traces loaded.");
    Ok(result)
}

#[tauri::command]
pub async fn delete_installation_trace(app: tauri::AppHandle, id: String) -> Result<(), String> {
    progress::emit_progress(&app, "monitor", "deleting", 50, format!("Deleting trace: {}", id));
    tauri::async_runtime::spawn_blocking(move || {
        crate::modules::db::Database::global().delete_installation_trace(&id)
    })
    .await
    .map_err(|e| format!("Database task failed: {}", e))?
}

#[tauri::command]
pub async fn revert_installation_trace(app: tauri::AppHandle, trace: InstallationTrace) -> Result<(usize, u64), String> {
    progress::emit_progress(&app, "monitor", "reverting", 50, format!("Reverting installation: {}", trace.app_name));
    tauri::async_runtime::spawn_blocking(move || Ok(monitor::revert_trace(&trace)))
        .await
        .map_err(|e| format!("Revert task failed: {}", e))?
}

#[tauri::command]
pub async fn get_database_footprints(app: tauri::AppHandle) -> Result<Vec<crate::modules::db::KnownAppFootprint>, String>
{
    progress::emit_progress(&app, "monitor", "scanning", 50, "Loading known app footprints...");
    let result = tauri::async_runtime::spawn_blocking(|| {
        crate::modules::db::Database::global().get_all_footprints()
    })
    .await
    .map_err(|e| format!("Database task failed: {}", e))??;
    progress::emit_progress(&app, "monitor", "complete", 100, "Footprints loaded.");
    Ok(result)
}

#[tauri::command]
pub async fn get_application_icon(app: tauri::AppHandle, icon_path: String) -> Option<String> {
    progress::emit_progress(&app, "system_info", "scanning", 50, "Extracting application icon...");
    let result = tauri::async_runtime::spawn_blocking(move || icon_extractor::extract_icon_as_base64(&icon_path))
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "system_info", "complete", 100, "Icon extracted.");
    result
}

// --- NEW NEXT-GEN POWERSUITE COMMANDS ---

#[tauri::command]
pub async fn get_debloat_items(app: tauri::AppHandle) -> Vec<DebloatItem> {
    progress::emit_progress(&app, "debloater", "scanning", 50, "Enumerating debloat items...");
    let result = tauri::async_runtime::spawn_blocking(debloater::get_debloat_items)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "debloater", "complete", 100, format!("Found {} debloat items", result.len()));
    result
}

#[tauri::command]
pub async fn set_debloat_item(app: tauri::AppHandle, id: String, enable_shield: bool) -> Result<(), String> {
    progress::emit_progress(&app, "debloater", "configuring", 50, format!("{} debloat item: {}", if enable_shield { "Enable" } else { "Disable" }, id));
    tauri::async_runtime::spawn_blocking(move || debloater::set_debloat_item(&id, enable_shield))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn apply_recommended_debloat(app: tauri::AppHandle) -> Result<usize, String> {
    progress::emit_progress(&app, "debloater", "applying", 10, "Applying recommended debloat items...");
    let result = tauri::async_runtime::spawn_blocking(debloater::apply_recommended_debloat)
        .await
        .map_err(|e| format!("Background task failed: {}", e))??;
    progress::emit_progress(&app, "debloater", "complete", 100, format!("Applied {} debloat items", result));
    Ok(result)
}

#[tauri::command]
pub async fn restore_windows_defaults(app: tauri::AppHandle) -> Result<usize, String> {
    progress::emit_progress(&app, "debloater", "restoring", 10, "Restoring Windows defaults...");
    let result = tauri::async_runtime::spawn_blocking(debloater::restore_windows_defaults)
        .await
        .map_err(|e| format!("Background task failed: {}", e))??;
    progress::emit_progress(&app, "debloater", "complete", 100, format!("Restored {} items", result));
    Ok(result)
}

/// Scans for available WinGet upgrades.
///
/// Errors are returned to the UI instead of being swallowed: an unavailable
/// engine must not look like "your PC is fully up to date".
#[tauri::command]
pub async fn check_software_updates(app: tauri::AppHandle, force: Option<bool>) -> Result<UpdateScan, String> {
    let force = force.unwrap_or(false);
    progress::emit_progress(&app, "software_updater", "scanning", 20, "Checking for software updates...");
    let scan_result = tauri::async_runtime::spawn_blocking(move || software_updater::check_software_updates(force))
        .await
        .map_err(|e| format!("Background task failed: {}", e))??;
    progress::emit_progress(&app, "software_updater", "complete", 100, format!("Found {} updates", scan_result.updates.len()));
    Ok(scan_result)
}

/// Upgrades a single package and streams live milestones to the UI.
#[tauri::command]
pub async fn upgrade_software(
    app: tauri::AppHandle,
    update: SoftwareUpdate,
    interactive: Option<bool>,
    index: Option<usize>,
    total: Option<usize>,
) -> Result<UpdateOutcome, String> {
    let interactive = interactive.unwrap_or(false);
    let index = index.unwrap_or(1);
    let total = total.unwrap_or(1).max(index);

    tauri::async_runtime::spawn_blocking(move || {
        let progress_app = app;
        let progress = move |update_progress: UpdateProgress| {
            let _ = progress_app.emit("software-update-progress", update_progress);
        };

        software_updater::upgrade_software(&update, interactive, index, total, Some(&progress))
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

/// Upgrades a queue of packages sequentially.
///
/// WinGet serialises installs with a global mutex, so parallel upgrades would
/// only fail with "another installation is in progress". The queue stops after
/// a package that requires a restart; the remaining entries are reported as
/// skipped instead of being silently dropped.
#[tauri::command]
pub async fn upgrade_all_software(
    app: tauri::AppHandle,
    updates: Vec<SoftwareUpdate>,
) -> Result<UpdateSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let progress_app = app;
        let progress = move |update_progress: UpdateProgress| {
            let _ = progress_app.emit("software-update-progress", update_progress);
        };

        software_updater::upgrade_all_software(&updates, Some(&progress))
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn get_context_menu_items(app: tauri::AppHandle) -> Vec<ContextMenuItem> {
    progress::emit_progress(&app, "context_menu", "scanning", 50, "Enumerating context menu items...");
    let result = tauri::async_runtime::spawn_blocking(context_menu::get_context_menu_items)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "context_menu", "complete", 100, format!("Found {} items", result.len()));
    result
}

#[tauri::command]
pub async fn toggle_context_menu_item(
    app: tauri::AppHandle,
    registry_path: String,
    enable: bool,
) -> Result<String, String> {
    progress::emit_progress(&app, "context_menu", "toggling", 50, format!("{} context menu item", if enable { "Enable" } else { "Disable" }));
    tauri::async_runtime::spawn_blocking(move || {
        context_menu::toggle_context_menu_item(&registry_path, enable)
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn delete_context_menu_item(
    app: tauri::AppHandle,
    registry_path: String,
) -> Result<(), String> {
    progress::emit_progress(&app, "context_menu", "deleting", 50, "Deleting context menu item...");
    tauri::async_runtime::spawn_blocking(move || {
        context_menu::delete_context_menu_item(&registry_path)
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn inspect_locked_path(app: tauri::AppHandle, path_str: String) -> LockedFileStatus {
    progress::emit_progress(&app, "unlocker", "inspecting", 50, format!("Inspecting locked path: {}", path_str));
    let result = tauri::async_runtime::spawn_blocking(move || unlocker::inspect_path(&path_str))
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "unlocker", "complete", 100, "Path inspection complete.");
    result
}

#[tauri::command]
pub async fn unlock_and_delete(app: tauri::AppHandle, path_str: String) -> Result<String, String> {
    progress::emit_progress(&app, "unlocker", "unlocking", 50, format!("Unlocking and deleting: {}", path_str));
    tauri::async_runtime::spawn_blocking(move || unlocker::unlock_and_delete(&path_str))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn schedule_reboot_deletion(app: tauri::AppHandle, path_str: String) -> Result<String, String> {
    progress::emit_progress(&app, "unlocker", "scheduling", 50, format!("Scheduling reboot deletion: {}", path_str));
    tauri::async_runtime::spawn_blocking(move || unlocker::schedule_reboot_deletion(&path_str))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn get_pending_reboot_deletions(app: tauri::AppHandle) -> Vec<String> {
    progress::emit_progress(&app, "unlocker", "scanning", 50, "Checking pending reboot deletions...");
    let result = tauri::async_runtime::spawn_blocking(unlocker::get_pending_reboot_deletions)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "unlocker", "complete", 100, format!("Found {} pending deletions", result.len()));
    result
}

#[tauri::command]
pub async fn clear_pending_reboot_deletions(app: tauri::AppHandle) -> Result<(), String> {
    progress::emit_progress(&app, "unlocker", "clearing", 50, "Clearing pending reboot deletions...");
    tauri::async_runtime::spawn_blocking(unlocker::clear_pending_reboot_deletions)
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

#[tauri::command]
pub async fn generate_audit_html(app: tauri::AppHandle) -> String {
    progress::emit_progress(&app, "reports", "generating", 50, "Generating audit HTML report...");
    let result = tauri::async_runtime::spawn_blocking(report_generator::generate_audit_html)
        .await
        .unwrap_or_default();
    progress::emit_progress(&app, "reports", "complete", 100, "Audit report generated.");
    result
}

#[tauri::command]
pub async fn export_audit_report(app: tauri::AppHandle, dest_path: String) -> Result<String, String> {
    progress::emit_progress(&app, "reports", "exporting", 50, format!("Exporting audit report to: {}", dest_path));
    tauri::async_runtime::spawn_blocking(move || report_generator::export_audit_report(&dest_path))
        .await
        .map_err(|e| format!("Background task failed: {}", e))?
}

/// Read-only disk space analysis for a drive or folder.
///
/// Results are cached for a short while so drilling into folders and going
/// back is instant, while `refresh: true` (the Rescan button) forces a fresh
/// walk. Worker threads report throttled progress through `space-scan-progress`.
#[tauri::command]
pub async fn analyze_disk_space(
    app: tauri::AppHandle,
    path: String,
    refresh: Option<bool>,
) -> Result<SpaceReport, String> {
    let key = space_analyzer::cache_key(&path);

    if refresh.unwrap_or(false) {
        cache::invalidate(&key);
    } else if let Some(cached) = cache::get::<SpaceReport>(&key, space_analyzer::CACHE_TTL) {
        return Ok(cached);
    }

    tauri::async_runtime::spawn_blocking(move || {
        let progress_app = app;
        let progress = move |update: SpaceScanProgress| {
            let _ = progress_app.emit("space-scan-progress", update);
        };

        let report = space_analyzer::analyze(&path, Some(&progress))?;
        cache::put(&key, &report);
        Ok(report)
    })
    .await
    .map_err(|e| format!("Background task failed: {}", e))?
}

// Window management commands for frameless custom titlebar
#[tauri::command]
pub fn window_minimize(window: tauri::Window) {
    let _ = window.minimize();
}

#[tauri::command]
pub fn window_toggle_maximize(_window: tauri::Window) {
    // Fixed-size half-screen window: maximize is intentionally disabled
}

#[tauri::command]
pub fn window_close(window: tauri::Window) {
    let _ = window.close();
}

#[tauri::command]
pub fn window_is_maximized(window: tauri::Window) -> bool {
    window.is_maximized().unwrap_or(false)
}

#[tauri::command]
pub async fn download_and_install_update(
    app: tauri::AppHandle,
    download_url: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let temp_dir = std::env::temp_dir();
        let installer_path = temp_dir.join("Syntax-Uninstaller-Setup.exe");
        let installer_str = installer_path.to_string_lossy().to_string();

        let _ = app.emit(
            "app-update-progress",
            serde_json::json!({
                "percent": 15,
                "status": "Connecting to update server..."
            }),
        );

        let _ = std::fs::remove_file(&installer_path);

        let _ = app.emit(
            "app-update-progress",
            serde_json::json!({
                "percent": 35,
                "status": "Downloading update package..."
            }),
        );

        #[cfg(windows)]
        use std::os::windows::process::CommandExt;

        // First attempt with built-in curl.exe (--ssl-no-revoke prevents SChannel CRL stalls)
        let mut curl_cmd = std::process::Command::new("curl.exe");
        curl_cmd.args([
            "-L",
            "-f",
            "-s",
            "--ssl-no-revoke",
            "--connect-timeout",
            "15",
            "-o",
            &installer_str,
            &download_url,
        ]);
        #[cfg(windows)]
        curl_cmd.creation_flags(0x0800_0000);

        let mut success = false;
        if let Ok(mut child) = curl_cmd.spawn() {
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        success = status.success()
                            && installer_path.exists()
                            && std::fs::metadata(&installer_path)
                                .map(|m| m.len() > 1024)
                                .unwrap_or(false);
                        break;
                    }
                    Ok(None) => {
                        let bytes = std::fs::metadata(&installer_path).map(|m| m.len()).unwrap_or(0);
                        // Smooth 35%..82% progress feedback based on ~3.5 MB typical setup size
                        let est_pct = (35 + ((bytes as f64 / (3.5 * 1024.0 * 1024.0)) * 45.0) as u32).min(82);
                        let mb = bytes as f64 / (1024.0 * 1024.0);
                        let status_text = if bytes > 0 {
                            format!("Downloading update package ({:.1} MB)...", mb)
                        } else {
                            "Downloading update package...".to_string()
                        };
                        let _ = app.emit(
                            "app-update-progress",
                            serde_json::json!({
                                "percent": est_pct,
                                "status": status_text
                            }),
                        );
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                    Err(_) => break,
                }
            }
        }

        if !success {
            // Fallback: PowerShell WebClient
            let ps_url = download_url.replace('\'', "''");
            let ps_dest = installer_str.replace('\'', "''");
            let ps_script = format!(
                r#"$ProgressPreference = 'SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; (New-Object Net.WebClient).DownloadFile('{0}', '{1}')"#,
                ps_url, ps_dest
            );
            let mut ps_cmd = std::process::Command::new("powershell");
            ps_cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_script]);
            #[cfg(windows)]
            ps_cmd.creation_flags(0x0800_0000);
            let ps_res = ps_cmd.status();

            success = match ps_res {
                Ok(s) => {
                    s.success()
                        && installer_path.exists()
                        && std::fs::metadata(&installer_path)
                            .map(|m| m.len() > 1024)
                            .unwrap_or(false)
                }
                Err(_) => false,
            };
        }

        if !success {
            return Err("Failed to download the update installer. Please check your internet connection.".to_string());
        }

        let _ = app.emit(
            "app-update-progress",
            serde_json::json!({
                "percent": 85,
                "status": "Installing update silently..."
            }),
        );

        let current_pid = std::process::id();
        let current_exe = std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let ps_installer = installer_str.replace('\'', "''");
        let ps_exe = current_exe.replace('\'', "''");

        // Wait for this process to exit and unlock files, run NSIS installer silently (/S),
        // delete the temporary setup package, and relaunch the updated app automatically.
        let ps_updater = format!(
            "$ErrorActionPreference = 'SilentlyContinue'; \
             Wait-Process -Id {pid} -Timeout 15; \
             Start-Sleep -Milliseconds 300; \
             Start-Process -FilePath '{installer}' -ArgumentList '/S' -Wait -NoNewWindow; \
             Remove-Item -LiteralPath '{installer}' -Force; \
             $target = '{exe}'; \
             if (-not $target -or -not (Test-Path -LiteralPath $target)) {{ \
               $target = Join-Path $env:ProgramFiles 'Syntax Uninstaller\\syntax-uninstaller.exe'; \
             }}; \
             if (Test-Path -LiteralPath $target) {{ Start-Process -FilePath $target }}",
            pid = current_pid,
            installer = ps_installer,
            exe = ps_exe
        );

        let mut spawn_cmd = std::process::Command::new("powershell");
        spawn_cmd.args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &ps_updater,
        ]);
        #[cfg(windows)]
        spawn_cmd.creation_flags(0x0800_0000);
        let spawn_res = spawn_cmd.spawn();

        if let Err(e) = spawn_res {
            return Err(format!("Downloaded update but failed to launch installer: {}", e));
        }

        let _ = app.emit(
            "app-update-progress",
            serde_json::json!({
                "percent": 100,
                "status": "Applying update & restarting..."
            }),
        );

        std::thread::sleep(std::time::Duration::from_millis(500));
        std::process::exit(0);
    })
    .await
    .map_err(|e| format!("Update error: {}", e))?
}
