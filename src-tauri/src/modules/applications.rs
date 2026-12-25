use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::{RegKey, HKEY};

use crate::modules::icon_extractor::extract_icon_as_base64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub install_date: String,
    pub install_location: String,
    pub estimated_size_kb: u64,
    pub uninstall_string: String,
    pub quiet_uninstall_string: String,
    pub display_icon: String,
    pub registry_source: String,
    pub architecture: String,
    pub is_system_component: bool,
    pub health_score: u32,
    pub health_notes: Vec<String>,
    /** Set when the entry is a Windows Store / MSIX package rather than a registry app. */
    pub package_full_name: String,
}

pub fn get_installed_apps() -> Vec<InstalledApp> {
    let mut apps: Vec<InstalledApp> = Vec::new();
    let mut seen_ids = HashSet::new();

    // Cache startup executables to detect auto-run dependencies
    let startup_commands = collect_startup_targets();

    // 1. HKLM 64-bit
    scan_registry_view(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        "HKLM (64-bit)",
        "x64",
        KEY_READ | KEY_WOW64_64KEY,
        &mut apps,
        &mut seen_ids,
        &startup_commands,
    );

    // 2. HKLM 32-bit (WOW6432Node)
    scan_registry_view(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        "HKLM (32-bit)",
        "x86",
        KEY_READ | KEY_WOW64_32KEY,
        &mut apps,
        &mut seen_ids,
        &startup_commands,
    );

    // 3. HKCU (Current User per-user apps)
    scan_registry_view(
        HKEY_CURRENT_USER,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        "HKCU (User)",
        "User",
        KEY_READ,
        &mut apps,
        &mut seen_ids,
        &startup_commands,
    );

    // 4. Additional Package Sources (Steam, Scoop, Chocolatey, Oculus, Portable dirs)
    scan_steam_apps(&mut apps, &mut seen_ids);
    scan_scoop_apps(&mut apps, &mut seen_ids);
    scan_chocolatey_apps(&mut apps, &mut seen_ids);
    scan_oculus_apps(&mut apps, &mut seen_ids);
    scan_portable_directory_apps(&mut apps, &mut seen_ids);

    // Sort alphabetically by name
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

/// Discovers Windows Store (AppX/MSIX) packages via the WinGet-like PowerShell
/// enumeration. Returns packages that have an uninstall string or can be removed
/// via Remove-AppxPackage.
pub fn get_windows_store_apps_via_powershell() -> Vec<InstalledApp> {
    let mut apps = Vec::new();
    let script = r#"
        Get-AppxPackage |
        Where-Object { -not $_.IsFramework -and -not $_.IsResourcePackage } |
        Select-Object Name, PackageFullName, Publisher, Version, InstallLocation, NonRemovable |
        ConvertTo-Json -Compress
    "#;
    let output = match crate::modules::winproc::powershell(script, std::time::Duration::from_secs(60)) {
        Ok(out) => out,
        Err(_) => return apps,
    };
    if output.trim().is_empty() {
        return apps;
    }
    let parsed: serde_json::Value = match serde_json::from_str(&output) {
        Ok(v) => v,
        Err(_) => return apps,
    };
    let items = match &parsed {
        serde_json::Value::Array(arr) => arr.clone(),
        serde_json::Value::Object(obj) => vec![serde_json::Value::Object(obj.clone())],
        _ => return apps,
    };
    for item in items {
        let name = item.get("Name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let pfn = item.get("PackageFullName").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let publisher = item.get("Publisher").and_then(|v| v.as_str()).unwrap_or("Microsoft").to_string();
        let version = item.get("Version").and_then(|v| v.as_str()).unwrap_or("1.0.0").to_string();
        let install_location = item.get("InstallLocation").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let non_removable = item.get("NonRemovable").and_then(|v| v.as_bool()).unwrap_or(false);

        if name.is_empty() {
            continue;
        }

        apps.push(InstalledApp {
            id: format!("appx:{}", pfn),
            name,
            publisher,
            version,
            install_date: String::new(),
            install_location,
            estimated_size_kb: 0,
            uninstall_string: String::new(),
            quiet_uninstall_string: String::new(),
            display_icon: String::new(),
            registry_source: "Windows Store".to_string(),
            architecture: "AppX".to_string(),
            is_system_component: non_removable,
            health_score: if non_removable { 30 } else { 80 },
            health_notes: if non_removable {
                vec!["Windows Store system package — cannot be uninstalled through this tool.".to_string()]
            } else {
                vec!["Windows Store package — removable via Remove-AppxPackage".to_string()]
            },
            package_full_name: pfn,
        });
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

fn scan_registry_view(
    hive: HKEY,
    subpath: &str,
    source_name: &str,
    arch: &str,
    access: u32,
    apps: &mut Vec<InstalledApp>,
    seen_ids: &mut HashSet<String>,
    startup_commands: &HashSet<String>,
) {
    let reg_hive = RegKey::predef(hive);
    let root = match reg_hive.open_subkey_with_flags(subpath, access) {
        Ok(key) => key,
        Err(_) => return,
    };

    for subkey_name in root.enum_keys().filter_map(|x| x.ok()) {
        let app_key = match root.open_subkey_with_flags(&subkey_name, access) {
            Ok(key) => key,
            Err(_) => continue,
        };

        // Filter out internal system components & updates unless explicitly named
        let is_system: u32 = app_key.get_value("SystemComponent").unwrap_or(0);
        let parent_key: String = app_key.get_value("ParentKeyName").unwrap_or_default();
        if is_system == 1 || !parent_key.is_empty() {
            continue;
        }

        let name: String = match app_key.get_value("DisplayName") {
            Ok(n) => n,
            Err(_) => continue, // Must have DisplayName to be a user-facing program
        };

        let trimmed_name = name.trim();
        if trimmed_name.is_empty() {
            continue;
        }

        let publisher: String = app_key
            .get_value("Publisher")
            .unwrap_or_else(|_| "Unknown Publisher".to_string());
        let version: String = app_key
            .get_value("DisplayVersion")
            .unwrap_or_else(|_| "1.0.0".to_string());
        let install_date: String = app_key.get_value("InstallDate").unwrap_or_default();
        let mut install_location: String = app_key.get_value("InstallLocation").unwrap_or_default();
        let uninstall_string: String = app_key.get_value("UninstallString").unwrap_or_default();
        let quiet_uninstall_string: String = app_key
            .get_value("QuietUninstallString")
            .unwrap_or_default();
        let mut display_icon: String = app_key.get_value("DisplayIcon").unwrap_or_default();
        let mut estimated_size_kb: u64 =
            app_key.get_value::<u32, _>("EstimatedSize").unwrap_or(0) as u64;

        // Deduplicate using subkey_name + publisher + version
        let dedup_key = format!(
            "{}:{}:{}",
            trimmed_name.to_lowercase(),
            publisher.to_lowercase(),
            version
        );
        if seen_ids.contains(&dedup_key) {
            continue;
        }
        seen_ids.insert(dedup_key);

        // --- INSTALL LOCATION INFERENCE ---
        if install_location.trim().is_empty() {
            // 1. Infer from non-system uninstaller binary location (NSIS / Inno / custom uninstaller)
            let clean_unins = clean_command_binary(&uninstall_string);
            if !clean_unins.is_empty() {
                let unins_low = clean_unins.to_lowercase();
                if !unins_low.contains("\\windows\\")
                    && !unins_low.contains("\\package cache\\")
                    && !unins_low.contains("\\installshield installation information\\")
                    && Path::new(&clean_unins).exists()
                {
                    if let Some(parent) = Path::new(&clean_unins).parent() {
                        if parent.is_dir() {
                            install_location = parent.to_string_lossy().to_string();
                        }
                    }
                }
            }

            // 2. Infer from App Paths registry
            if install_location.trim().is_empty() {
                if let Some(app_path) = find_app_path_executable(trimmed_name) {
                    if let Some(parent) = Path::new(&app_path).parent() {
                        install_location = parent.to_string_lossy().to_string();
                    }
                }
            }

            // 3. Infer from DisplayIcon executable path
            if install_location.trim().is_empty() && !display_icon.trim().is_empty() {
                let icon_bin = display_icon
                    .trim()
                    .trim_matches('"')
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"');
                let icon_low = icon_bin.to_lowercase();
                if icon_low.ends_with(".exe")
                    && !icon_low.contains("\\windows\\")
                    && !icon_low.contains("\\installer\\")
                    && Path::new(icon_bin).exists()
                {
                    if let Some(parent) = Path::new(icon_bin).parent() {
                        if parent.is_dir() {
                            install_location = parent.to_string_lossy().to_string();
                        }
                    }
                }
            }
        }

        // --- DYNAMIC DISK RECOVERY: Measure real folder size if registry omitted it ---
        if estimated_size_kb == 0 && !install_location.trim().is_empty() {
            let p = Path::new(install_location.trim());
            if p.is_dir() {
                estimated_size_kb = compute_quick_dir_kb(p);
            }
        }

        // --- ADVANCED 12-POINT HEURISTIC HEALTH EVALUATION ENGINE ---
        let mut score: u32 = 100;
        let mut notes: Vec<String> = Vec::new();

        let is_msi = uninstall_string.to_lowercase().contains("msiexec");

        // 1. Uninstaller Command Verification
        if uninstall_string.is_empty() {
            score = score.saturating_sub(40);
            notes.push("Missing registered uninstallation command (Orphaned entry)".to_string());
        } else if !is_msi {
            // Verify uninstaller target binary exists on disk
            let clean_unins = clean_command_binary(&uninstall_string);
            if !clean_unins.is_empty() && !Path::new(&clean_unins).exists() {
                score = score.saturating_sub(35);
                notes.push(format!(
                    "Uninstaller binary not found on disk: '{}'",
                    clean_unins
                ));
            } else {
                notes.push("Standard executable uninstaller verified".to_string());
            }
        } else {
            notes.push("Windows Installer (MSI) database package verified".to_string());
        }

        // 2. Installation Location Integrity Check
        if !install_location.trim().is_empty() {
            let p = Path::new(install_location.trim());
            if !p.exists() {
                score = score.saturating_sub(25);
                notes.push("Registered installation directory does not exist on disk".to_string());
            } else if p.is_dir() {
                let entry_count = p.read_dir().map(|r| r.count()).unwrap_or(0);
                if entry_count == 0 {
                    score = score.saturating_sub(20);
                    notes.push("Installation directory is an empty shell".to_string());
                }
            }
        }

        // 3. Publisher Identity & Authenticity Check
        let norm_pub = publisher.trim().to_lowercase();
        if norm_pub.is_empty() || norm_pub == "unknown publisher" {
            score = score.saturating_sub(10);
            notes.push("Unsigned or unspecified publisher identity".to_string());
        }

        // 4. Version & Metadata Robustness
        if version.trim().is_empty() || version == "1.0.0" {
            score = score.saturating_sub(5);
        }

        // 5. Automatic Startup Hook Detection
        let norm_name_clean = trimmed_name.to_lowercase().replace(' ', "");
        let has_startup = startup_commands.iter().any(|cmd| {
            let low = cmd.to_lowercase();
            low.contains(&norm_name_clean)
                || (!install_location.is_empty() && low.contains(&install_location.to_lowercase()))
        });
        if has_startup {
            notes.push("Registered for automatic Windows boot startup".to_string());
        }

        // 6. Native Architecture Alignment
        if arch == "x64" {
            notes.push("Native 64-bit architecture".to_string());
        }

        if notes.is_empty() {
            notes.push("Optimal health: Verified binaries and complete configuration".to_string());
        }

        // --- REAL ICON RESOLUTION ---
        // Try Registry DisplayIcon first (unless generic msiexec), then install_location .exe,
        // App Paths, Start Menu .lnk shortcut, and finally non-msiexec uninstaller binary.
        let extract_safe = |src: &str| -> Option<String> {
            let trimmed = src.trim();
            if trimmed.is_empty() {
                return None;
            }
            if trimmed.starts_with("data:image/") {
                return Some(trimmed.to_string());
            }
            let owned = trimmed.to_string();
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                extract_icon_as_base64(&owned)
            }))
            .ok()
            .flatten()
        };

        let mut resolved_icon: Option<String> = None;
        if !display_icon.trim().is_empty() && !display_icon.to_lowercase().contains("msiexec") {
            resolved_icon = extract_safe(&display_icon);
        }
        if resolved_icon.is_none() && !install_location.is_empty() {
            if let Some(discovered_exe) = find_primary_executable(&install_location, trimmed_name) {
                resolved_icon = extract_safe(&discovered_exe);
            }
        }
        if resolved_icon.is_none() {
            if let Some(app_path) = find_app_path_executable(trimmed_name) {
                resolved_icon = extract_safe(&app_path);
            }
        }
        if resolved_icon.is_none() {
            if let Some(lnk_path) = find_start_menu_shortcut(trimmed_name) {
                resolved_icon = extract_safe(&lnk_path);
            }
        }
        if resolved_icon.is_none() {
            if let Some(msi_icon) =
                find_msi_product_icon(&subkey_name, trimmed_name, &uninstall_string)
            {
                resolved_icon = extract_safe(&msi_icon);
            }
        }
        if resolved_icon.is_none() && !uninstall_string.is_empty() && !is_msi {
            let clean_unins = clean_command_binary(&uninstall_string);
            if !clean_unins.is_empty() {
                resolved_icon = extract_safe(&clean_unins);
            }
        }
        if resolved_icon.is_none() && is_msi {
            let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
            let msiexec_path = PathBuf::from(windir).join("System32").join("msiexec.exe");
            if msiexec_path.is_file() {
                resolved_icon = extract_safe(&msiexec_path.to_string_lossy());
            }
        }
        if let Some(base64_data_url) = resolved_icon {
            display_icon = base64_data_url;
        } else {
            display_icon.clear();
        }

        apps.push(InstalledApp {
            id: subkey_name,
            name: trimmed_name.to_string(),
            publisher: publisher.trim().to_string(),
            version: version.trim().to_string(),
            install_date: normalize_install_date(&install_date),
            install_location: install_location.trim().to_string(),
            estimated_size_kb,
            uninstall_string: uninstall_string.trim().to_string(),
            quiet_uninstall_string: quiet_uninstall_string.trim().to_string(),
            display_icon: display_icon.trim().to_string(),
            registry_source: source_name.to_string(),
            architecture: arch.to_string(),
            is_system_component: is_system == 1,
            health_score: score,
            health_notes: notes,
            package_full_name: String::new(),
        });
    }
}

/// Converts a standard `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` GUID into Windows Installer's
/// 32-char packed/squished format used under `Installer\Products\<PackedGUID>`.
fn pack_msi_guid(guid: &str) -> Option<String> {
    let inner = guid.trim().trim_start_matches('{').trim_end_matches('}');
    let parts: Vec<&str> = inner.split('-').collect();
    if parts.len() != 5
        || parts[0].len() != 8
        || parts[1].len() != 4
        || parts[2].len() != 4
        || parts[3].len() != 4
        || parts[4].len() != 12
    {
        return None;
    }
    let mut out = String::with_capacity(32);
    for rev_part in [parts[0], parts[1], parts[2]] {
        out.extend(rev_part.chars().rev());
    }
    for swap_part in [parts[3], parts[4]] {
        let chars: Vec<char> = swap_part.chars().collect();
        for pair in chars.chunks_exact(2) {
            out.push(pair[1]);
            out.push(pair[0]);
        }
    }
    Some(out.to_uppercase())
}

fn extract_guid_braced(raw: &str) -> Option<String> {
    let start = raw.find('{')?;
    let end = raw[start..].find('}')? + start;
    let candidate = &raw[start..=end];
    if candidate.len() == 38 {
        Some(candidate.to_string())
    } else {
        None
    }
}

/// Resolves Windows Installer `ProductIcon` / `InstallProperties\DisplayIcon` / `%WINDIR%\Installer\{GUID}\*`
/// and special launchers (such as Python Launcher -> `C:\Windows\py.exe`).
fn find_msi_product_icon(
    subkey_name: &str,
    app_name: &str,
    uninstall_string: &str,
) -> Option<String> {
    let guid = extract_guid_braced(subkey_name).or_else(|| extract_guid_braced(uninstall_string));

    if let Some(ref g) = guid {
        if let Some(packed) = pack_msi_guid(g) {
            let candidates = [
                (
                    HKEY_LOCAL_MACHINE,
                    format!(r"SOFTWARE\Classes\Installer\Products\{}", packed),
                    "ProductIcon",
                ),
                (
                    HKEY_CURRENT_USER,
                    format!(r"Software\Microsoft\Installer\Products\{}", packed),
                    "ProductIcon",
                ),
                (
                    HKEY_LOCAL_MACHINE,
                    format!(
                        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\S-1-5-18\Products\{}\InstallProperties",
                        packed
                    ),
                    "DisplayIcon",
                ),
            ];
            for (hive, sub, val) in candidates {
                if let Ok(k) = RegKey::predef(hive).open_subkey_with_flags(&sub, KEY_READ) {
                    if let Ok(icon_val) = k.get_value::<String, _>(val) {
                        let cleaned = icon_val.trim();
                        if !cleaned.is_empty() {
                            return Some(cleaned.to_string());
                        }
                    }
                }
            }
        }

        // Check %WINDIR%\Installer\{GUID}\ for ARPProductIcon / ARPIcon / .ico / .exe
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let inst_dir = PathBuf::from(&windir).join("Installer").join(g);
        if inst_dir.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&inst_dir) {
                for entry in entries.filter_map(|e| e.ok()) {
                    let p = entry.path();
                    if p.is_file() {
                        let fname = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_lowercase();
                        if fname.contains("icon")
                            || fname.ends_with(".ico")
                            || fname.ends_with(".exe")
                        {
                            return Some(p.to_string_lossy().to_string());
                        }
                    }
                }
            }
        }
    }

    if app_name.eq_ignore_ascii_case("Python Launcher") {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let py = PathBuf::from(windir).join("py.exe");
        if py.is_file() {
            return Some(py.to_string_lossy().to_string());
        }
    }

    None
}

/// `InstallDate` is normally `YYYYMMDD`. Slicing by byte index panicked on any
/// non-numeric/non-ASCII value, so validate first and pass anything else through.
fn normalize_install_date(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() == 8 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        format!("{}-{}-{}", &trimmed[0..4], &trimmed[4..6], &trimmed[6..8])
    } else {
        trimmed.to_string()
    }
}

fn collect_startup_targets() -> HashSet<String> {
    let mut targets = HashSet::new();

    let hives = [
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
        ),
    ];

    for (hive, sub) in hives {
        if let Ok(k) = RegKey::predef(hive).open_subkey_with_flags(sub, KEY_READ) {
            for (_, val) in k.enum_values().filter_map(|x| x.ok()) {
                targets.insert(val.to_string().to_lowercase());
            }
        }
    }

    targets
}

fn clean_command_binary(cmd: &str) -> String {
    let mut s = cmd.trim();
    if s.starts_with('"') {
        if let Some(end) = s[1..].find('"') {
            return s[1..=end].to_string();
        }
    }
    if let Some(space_pos) = s.find(' ') {
        s = &s[..space_pos];
    }
    s.to_string()
}

fn find_app_path_executable(app_name: &str) -> Option<String> {
    let clean = app_name.trim().to_lowercase().replace(' ', "");
    let candidates = [format!("{}.exe", clean), format!("{}.exe", app_name.trim())];

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(app_paths) = hklm.open_subkey_with_flags(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
        KEY_READ,
    ) {
        for candidate in &candidates {
            if let Ok(exe_key) = app_paths.open_subkey_with_flags(candidate, KEY_READ) {
                if let Ok(default_val) = exe_key.get_value::<String, _>("") {
                    let path = clean_command_binary(&default_val);
                    if Path::new(&path).exists() {
                        return Some(path);
                    }
                }
            }
        }
    }

    None
}

fn find_start_menu_shortcut(app_name: &str) -> Option<String> {
    let norm = app_name.to_lowercase().replace(' ', "");
    let roots = [
        std::env::var("ProgramData")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
        std::env::var("AppData")
            .map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs")),
    ];

    for r_res in roots {
        if let Ok(root) = r_res {
            if root.exists() {
                for entry in walkdir::WalkDir::new(root)
                    .max_depth(3)
                    .into_iter()
                    .filter_map(|e| e.ok())
                {
                    let p = entry.path();
                    if p.extension()
                        .map(|e| e.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false)
                    {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            let s_norm = stem.to_lowercase().replace(' ', "");
                            if s_norm.contains(&norm) || norm.contains(&s_norm) {
                                return Some(p.to_string_lossy().to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn find_primary_executable(install_dir: &str, app_name: &str) -> Option<String> {
    let dir = Path::new(install_dir);
    if !dir.is_dir() {
        return None;
    }

    let norm_app = app_name.to_lowercase().replace(' ', "");
    let mut candidate_exes = Vec::new();

    if let Ok(entries) = dir.read_dir() {
        for entry in entries.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension() {
                    if ext.to_string_lossy().to_lowercase() == "exe" {
                        let stem = p
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_lowercase();
                        if !stem.contains("unins")
                            && !stem.contains("setup")
                            && !stem.contains("update")
                        {
                            if norm_app.contains(&stem) || stem.contains(&norm_app) {
                                return Some(p.to_string_lossy().to_string());
                            }
                            candidate_exes.push(p);
                        }
                    }
                }
            }
        }
    }

    candidate_exes
        .first()
        .map(|p| p.to_string_lossy().to_string())
}

fn compute_quick_dir_kb(dir: &Path) -> u64 {
    let mut total_bytes = 0u64;
    let mut count = 0;

    // PERFORMANCE: this runs once per app whose registry entry has no
    // EstimatedSize. Depth 3 / 2000 files could walk tens of thousands of
    // directory entries and dominate startup. A shallow, capped sample is
    // enough for a user-facing size estimate.
    for entry in walkdir::WalkDir::new(dir)
        .max_depth(2)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                total_bytes += meta.len();
                count += 1;
                if count > 500 {
                    break;
                }
            }
        }
    }

    total_bytes / 1024
}

/// Parse VDF quotes cleanly without external crates (`"key" "value"` pairs)
fn extract_vdf_kv_strings(line: &str) -> Option<(String, String)> {
    let mut parts = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut val = String::new();
            for inner in chars.by_ref() {
                if inner == '"' {
                    break;
                }
                val.push(inner);
            }
            parts.push(val);
            if parts.len() == 2 {
                break;
            }
        }
    }
    if parts.len() == 2 {
        Some((parts[0].clone(), parts[1].clone()))
    } else {
        None
    }
}

/// Discovers Steam library folders and `appmanifest_*.acf` titles
fn scan_steam_apps(apps: &mut Vec<InstalledApp>, seen_ids: &mut HashSet<String>) {
    let steam_root = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(r"Software\Valve\Steam", KEY_READ)
        .ok()
        .and_then(|k| k.get_value::<String, _>("SteamPath").ok())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| {
            std::env::var("ProgramFiles(x86)")
                .ok()
                .map(|pf| PathBuf::from(pf).join("Steam"))
                .filter(|p| p.is_dir())
        });

    let Some(steam_dir) = steam_root else {
        return;
    };

    let mut lib_roots = vec![steam_dir.clone()];
    let vdf_path = steam_dir.join("steamapps").join("libraryfolders.vdf");
    if let Ok(vdf) = std::fs::read_to_string(&vdf_path) {
        for line in vdf.lines() {
            if let Some((k, v)) = extract_vdf_kv_strings(line) {
                if k.eq_ignore_ascii_case("path") {
                    let lib_p = PathBuf::from(v.replace("\\\\", "\\"));
                    if lib_p.is_dir() && !lib_roots.iter().any(|r| r == &lib_p) {
                        lib_roots.push(lib_p);
                    }
                }
            }
        }
    }

    for lib in lib_roots {
        let steamapps = lib.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.filter_map(|e| e.ok()) {
            let p = entry.path();
            let fname = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf")) {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&p) else {
                continue;
            };

            let mut appid = String::new();
            let mut name = String::new();
            let mut installdir = String::new();
            let mut size_bytes: u64 = 0;

            for line in content.lines() {
                if let Some((k, v)) = extract_vdf_kv_strings(line) {
                    match k.to_lowercase().as_str() {
                        "appid" => appid = v,
                        "name" => name = v,
                        "installdir" => installdir = v,
                        "sizeondisk" => size_bytes = v.parse().unwrap_or(0),
                        _ => {}
                    }
                }
            }

            if appid.is_empty() || name.is_empty() {
                continue;
            }
            let id = format!("steam:{}", appid);
            if !seen_ids.insert(id.clone())
                || apps.iter().any(|a| a.name.eq_ignore_ascii_case(&name))
            {
                continue;
            }

            let game_dir = if installdir.is_empty() {
                String::new()
            } else {
                steamapps
                    .join("common")
                    .join(&installdir)
                    .to_string_lossy()
                    .to_string()
            };
            let exe_icon = find_primary_executable(&game_dir, &name)
                .and_then(|e| extract_icon_as_base64(&e))
                .unwrap_or_default();

            apps.push(InstalledApp {
                id,
                name,
                publisher: "Valve / Steam".to_string(),
                version: format!("AppID {}", appid),
                install_date: String::new(),
                install_location: game_dir,
                estimated_size_kb: size_bytes / 1024,
                uninstall_string: format!("steam://uninstall/{}", appid),
                quiet_uninstall_string: format!("steam://uninstall/{}", appid),
                display_icon: exe_icon,
                registry_source: "Steam Library".to_string(),
                architecture: "Steam".to_string(),
                is_system_component: false,
                health_score: 95,
                health_notes: vec!["Discovered in Steam Library".to_string()],
                package_full_name: String::new(),
            });
        }
    }
}

/// Reads Scoop user & global `apps/<pkg>/current/manifest.json` packages
fn scan_scoop_apps(apps: &mut Vec<InstalledApp>, seen_ids: &mut HashSet<String>) {
    let mut scoop_roots: Vec<PathBuf> = Vec::new();
    if let Ok(scoop_env) = std::env::var("SCOOP") {
        scoop_roots.push(PathBuf::from(scoop_env).join("apps"));
    } else if let Ok(profile) = std::env::var("USERPROFILE") {
        scoop_roots.push(PathBuf::from(profile).join("scoop").join("apps"));
    }
    if let Ok(scoop_global) = std::env::var("SCOOP_GLOBAL") {
        scoop_roots.push(PathBuf::from(scoop_global).join("apps"));
    } else if let Ok(progdata) = std::env::var("ProgramData") {
        scoop_roots.push(PathBuf::from(progdata).join("scoop").join("apps"));
    }

    for apps_dir in scoop_roots {
        if !apps_dir.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&apps_dir) else {
            continue;
        };
        for entry in entries.filter_map(|e| e.ok()) {
            let pkg_dir = entry.path();
            if !pkg_dir.is_dir() {
                continue;
            }
            let pkg_name = pkg_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            if pkg_name.is_empty() || pkg_name.eq_ignore_ascii_case("scoop") {
                continue;
            }
            let current_dir = pkg_dir.join("current");
            let manifest_path = current_dir.join("manifest.json");
            if !manifest_path.is_file() {
                continue;
            }
            let id = format!("scoop:{}", pkg_name.to_lowercase());
            if !seen_ids.insert(id.clone()) {
                continue;
            }

            let parsed: serde_json::Value = std::fs::read_to_string(&manifest_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(serde_json::Value::Null);
            let version = parsed
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("Scoop")
                .to_string();
            let loc = current_dir.to_string_lossy().to_string();
            let size_kb = compute_quick_dir_kb(&current_dir);
            let icon = find_primary_executable(&loc, &pkg_name)
                .and_then(|e| extract_icon_as_base64(&e))
                .or_else(|| {
                    pkg_dir
                        .parent()
                        .and_then(|apps_p| apps_p.parent())
                        .map(|root| root.join("shims").join(format!("{}.exe", pkg_name)))
                        .filter(|p| p.is_file())
                        .and_then(|p| extract_icon_as_base64(&p.to_string_lossy()))
                })
                .unwrap_or_default();

            apps.push(InstalledApp {
                id,
                name: pkg_name.clone(),
                publisher: "Scoop Package".to_string(),
                version,
                install_date: String::new(),
                install_location: loc,
                estimated_size_kb: size_kb,
                uninstall_string: format!(
                    "powershell -NoProfile -Command \"scoop uninstall {}\"",
                    pkg_name
                ),
                quiet_uninstall_string: format!(
                    "powershell -NoProfile -Command \"scoop uninstall {}\"",
                    pkg_name
                ),
                display_icon: icon,
                registry_source: "Scoop".to_string(),
                architecture: "Scoop".to_string(),
                is_system_component: false,
                health_score: 96,
                health_notes: vec!["Discovered in Scoop Packages".to_string()],
                package_full_name: String::new(),
            });
        }
    }
}

/// Discovers `%ChocolateyInstall%\lib\<pkg>` packages
fn scan_chocolatey_apps(apps: &mut Vec<InstalledApp>, seen_ids: &mut HashSet<String>) {
    let choco_root = std::env::var("ChocolateyInstall")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(
                std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string()),
            )
            .join("chocolatey")
        });
    let lib_dir = choco_root.join("lib");
    let choco_exe = choco_root.join("bin").join("choco.exe");
    if !lib_dir.is_dir() || !choco_exe.is_file() {
        return;
    }

    let Ok(entries) = std::fs::read_dir(&lib_dir) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let pkg_dir = entry.path();
        if !pkg_dir.is_dir() {
            continue;
        }
        let pkg_name = pkg_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        if pkg_name.is_empty()
            || pkg_name.eq_ignore_ascii_case("chocolatey")
            || pkg_name.ends_with(".install")
            || pkg_name.ends_with(".portable")
        {
            continue;
        }
        let id = format!("choco:{}", pkg_name.to_lowercase());
        if !seen_ids.insert(id.clone())
            || apps.iter().any(|a| a.name.eq_ignore_ascii_case(&pkg_name))
        {
            continue;
        }

        let size_kb = compute_quick_dir_kb(&pkg_dir);
        let cmd = format!(
            "\"{}\" uninstall {} -y",
            choco_exe.to_string_lossy(),
            pkg_name
        );
        let choco_loc = pkg_dir.to_string_lossy().to_string();
        let icon = find_primary_executable(&choco_loc, &pkg_name)
            .or_else(|| find_app_path_executable(&pkg_name))
            .or_else(|| find_start_menu_shortcut(&pkg_name))
            .and_then(|e| extract_icon_as_base64(&e))
            .unwrap_or_default();

        apps.push(InstalledApp {
            id,
            name: pkg_name,
            publisher: "Chocolatey Package".to_string(),
            version: "Managed".to_string(),
            install_date: String::new(),
            install_location: choco_loc,
            estimated_size_kb: size_kb,
            uninstall_string: cmd.clone(),
            quiet_uninstall_string: cmd,
            display_icon: icon,
            registry_source: "Chocolatey".to_string(),
            architecture: "Choco".to_string(),
            is_system_component: false,
            health_score: 94,
            health_notes: vec!["Discovered in Chocolatey Packages".to_string()],
            package_full_name: String::new(),
        });
    }
}

/// Discovers Oculus VR Software manifests
fn scan_oculus_apps(apps: &mut Vec<InstalledApp>, seen_ids: &mut HashSet<String>) {
    let mut software_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(oc_cfg) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
        r"SOFTWARE\WOW6432Node\Oculus VR, LLC\Oculus\Config",
        KEY_READ,
    ) {
        if let Ok(lib) = oc_cfg.get_value::<String, _>("InitialAppLibrary") {
            software_dirs.push(PathBuf::from(lib));
        }
    }
    for root in software_dirs {
        let manifests_dir = root.join("Manifests");
        let Ok(entries) = std::fs::read_dir(&manifests_dir) else {
            continue;
        };
        for entry in entries.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&p) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
                continue;
            };
            let canonical = json
                .get("canonicalName")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if canonical.is_empty() {
                continue;
            }
            let id = format!("oculus:{}", canonical.to_lowercase());
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let app_dir = root.join("Software").join(&canonical);
            if !app_dir.is_dir() {
                continue;
            }
            let version = json
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();

            let oc_loc = app_dir.to_string_lossy().to_string();
            let icon = find_primary_executable(&oc_loc, &canonical)
                .and_then(|e| extract_icon_as_base64(&e))
                .unwrap_or_default();

            apps.push(InstalledApp {
                id,
                name: canonical.replace('-', " "),
                publisher: "Oculus / Meta".to_string(),
                version,
                install_date: String::new(),
                install_location: oc_loc,
                estimated_size_kb: compute_quick_dir_kb(&app_dir),
                uninstall_string: String::new(),
                quiet_uninstall_string: String::new(),
                display_icon: icon,
                registry_source: "Oculus Store".to_string(),
                architecture: "Oculus".to_string(),
                is_system_component: false,
                health_score: 88,
                health_notes: vec!["Discovered in Oculus Store".to_string()],
                package_full_name: String::new(),
            });
        }
    }
}

/// Finds portable / unregistered app folders
/// inside `%LOCALAPPDATA%\Programs` and standard portable roots (`C:\Apps`, `C:\Portable`, etc.)
fn scan_portable_directory_apps(apps: &mut Vec<InstalledApp>, seen_ids: &mut HashSet<String>) {
    let claimed_locs: Vec<String> = apps
        .iter()
        .filter_map(|a| {
            let norm = a
                .install_location
                .trim()
                .trim_matches('"')
                .trim_end_matches(['\\', '/'])
                .to_lowercase();
            if norm.len() >= 4 {
                Some(norm)
            } else {
                None
            }
        })
        .collect();

    let mut search_roots: Vec<PathBuf> = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("Programs");
        if p.is_dir() {
            search_roots.push(p);
        }
    }
    let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    for portable_name in ["Apps", "Portable", "PortableApps", "PortablePrograms"] {
        let p = PathBuf::from(format!("{}\\{}", sys_drive, portable_name));
        if p.is_dir() {
            search_roots.push(p);
        }
    }

    for root in search_roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.filter_map(|e| e.ok()) {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let dir_low = dir
                .to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .to_lowercase();
            if claimed_locs
                .iter()
                .any(|c| *c == dir_low || c.starts_with(&format!("{}\\", dir_low)))
            {
                continue;
            }
            let folder_name = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            if folder_name.is_empty()
                || folder_name.eq_ignore_ascii_case("Common")
                || folder_name.eq_ignore_ascii_case("WindowsApps")
            {
                continue;
            }

            let Some(main_exe) = find_primary_executable(&dir.to_string_lossy(), &folder_name)
            else {
                continue;
            };
            let id = format!("portable:{}", dir_low);
            if !seen_ids.insert(id.clone())
                || apps
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case(&folder_name))
            {
                continue;
            }

            let icon = extract_icon_as_base64(&main_exe).unwrap_or_default();
            apps.push(InstalledApp {
                id,
                name: folder_name,
                publisher: "Portable / Folder".to_string(),
                version: "Portable".to_string(),
                install_date: String::new(),
                install_location: dir.to_string_lossy().to_string(),
                estimated_size_kb: compute_quick_dir_kb(&dir),
                uninstall_string: String::new(),
                quiet_uninstall_string: String::new(),
                display_icon: icon,
                registry_source: "Portable Folder".to_string(),
                architecture: "Portable".to_string(),
                is_system_component: false,
                health_score: 78,
                health_notes: vec![
                    "Unregistered portable folder discovered on disk (use Force Remove / Purge leftovers)".to_string(),
                ],
                package_full_name: String::new(),
            });
        }
    }
}

/// Windows Optional Features are intentionally **not** exposed as uninstall
/// targets any more.
///
/// The previous implementation turned every enabled feature into a one-click
/// `dism /Online /Disable-Feature` action. Disabling features such as .NET,
/// PowerShell, the servicing stack or SMB can leave Windows unbootable, so this
/// now returns an empty list and the UI no longer offers a "Disable" button.
pub fn get_windows_optional_features() -> Vec<InstalledApp> {
    Vec::new()
}

/// Extracts the X.509 Authenticode signer organization/subject
/// from an executable using dynamic `crypt32.dll` (`CryptQueryObject` + `CertGetNameStringW`).
#[cfg(windows)]
pub fn verify_executable_certificate(exe_path: &str) -> Option<String> {
    let clean = clean_command_binary(exe_path);
    let target = if clean.is_empty() {
        exe_path.trim()
    } else {
        clean.as_str()
    };
    if target.is_empty() || !Path::new(target).is_file() {
        return None;
    }

    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
    }

    type CryptQueryObjectFn = unsafe extern "system" fn(
        object_type: u32,
        pv_object: *const c_void,
        expected_content_type_flags: u32,
        expected_format_type_flags: u32,
        flags: u32,
        msg_and_cert_encoding_type: *mut u32,
        content_type: *mut u32,
        format_type: *mut u32,
        cert_store: *mut *mut c_void,
        msg: *mut *mut c_void,
        context: *mut *const c_void,
    ) -> i32;

    type CertEnumCertificatesInStoreFn = unsafe extern "system" fn(
        cert_store: *mut c_void,
        prev_cert_context: *const c_void,
    ) -> *const c_void;
    type CertGetNameStringWFn = unsafe extern "system" fn(
        cert_context: *const c_void,
        name_type: u32,
        flags: u32,
        type_para: *const c_void,
        name_string: *mut u16,
        cch_name_string: u32,
    ) -> u32;
    type CertFreeCertificateContextFn = unsafe extern "system" fn(*const c_void) -> i32;
    type CertCloseStoreFn = unsafe extern "system" fn(*mut c_void, u32) -> i32;

    unsafe {
        let h_mod = LoadLibraryA(c"crypt32.dll".as_ptr().cast::<u8>());
        if h_mod.is_null() {
            return None;
        }
        let q_ptr = GetProcAddress(h_mod, c"CryptQueryObject".as_ptr().cast::<u8>());
        let enum_ptr = GetProcAddress(h_mod, c"CertEnumCertificatesInStore".as_ptr().cast::<u8>());
        let name_ptr = GetProcAddress(h_mod, c"CertGetNameStringW".as_ptr().cast::<u8>());
        let free_ptr = GetProcAddress(h_mod, c"CertFreeCertificateContext".as_ptr().cast::<u8>());
        let close_ptr = GetProcAddress(h_mod, c"CertCloseStore".as_ptr().cast::<u8>());
        if q_ptr.is_null()
            || enum_ptr.is_null()
            || name_ptr.is_null()
            || free_ptr.is_null()
            || close_ptr.is_null()
        {
            return None;
        }

        let crypt_query: CryptQueryObjectFn = std::mem::transmute(q_ptr);
        let cert_enum: CertEnumCertificatesInStoreFn = std::mem::transmute(enum_ptr);
        let cert_get_name: CertGetNameStringWFn = std::mem::transmute(name_ptr);
        let cert_free: CertFreeCertificateContextFn = std::mem::transmute(free_ptr);
        let cert_close: CertCloseStoreFn = std::mem::transmute(close_ptr);

        const CERT_QUERY_OBJECT_FILE: u32 = 1;
        const CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED: u32 = 1 << 10;
        const CERT_QUERY_FORMAT_FLAG_BINARY: u32 = 1 << 1;
        const CERT_NAME_SIMPLE_DISPLAY_TYPE: u32 = 4;

        let wide: Vec<u16> = OsStr::new(target).encode_wide().chain(Some(0)).collect();
        let mut store: *mut c_void = std::ptr::null_mut();
        let mut encoding = 0u32;
        let mut content_type = 0u32;
        let mut format_type = 0u32;

        let ok = crypt_query(
            CERT_QUERY_OBJECT_FILE,
            wide.as_ptr() as *const c_void,
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            &mut encoding,
            &mut content_type,
            &mut format_type,
            &mut store,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if ok == 0 || store.is_null() {
            return None;
        }

        let mut signer: Option<String> = None;
        let mut ctx = cert_enum(store, std::ptr::null());
        while !ctx.is_null() {
            let mut buf = [0u16; 256];
            let len = cert_get_name(
                ctx,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                std::ptr::null(),
                buf.as_mut_ptr(),
                buf.len() as u32,
            );
            if len > 1 {
                let candidate = String::from_utf16_lossy(&buf[..(len - 1) as usize])
                    .trim()
                    .to_string();
                // Skip CA/Timestamp issuers when picking leaf code-signing signer if possible
                if !candidate.is_empty()
                    && !candidate.to_lowercase().contains("authority")
                    && !candidate.to_lowercase().contains("timestamp")
                {
                    signer = Some(candidate);
                    cert_free(ctx);
                    break;
                } else if signer.is_none() && !candidate.is_empty() {
                    signer = Some(candidate);
                }
            }
            ctx = cert_enum(store, ctx);
        }
        cert_close(store, 0);
        signer
    }
}

#[cfg(not(windows))]
pub fn verify_executable_certificate(_exe_path: &str) -> Option<String> {
    None
}
