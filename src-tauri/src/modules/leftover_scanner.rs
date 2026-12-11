use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

use crate::modules::{cache, unlocker, winproc};

#[link(name = "kernel32")]
extern "system" {
    fn MoveFileExW(lpExistingFileName: *const u16, lpNewFileName: *const u16, dwFlags: u32) -> i32;
    fn SetFileAttributesW(lpFileName: *const u16, dwFileAttributes: u32) -> i32;
}

const MOVEFILE_DELAY_UNTIL_REBOOT: u32 = 0x0000_0004;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftoverItem {
    pub id: String,
    pub path: String,
    pub item_type: String, // "RegistryKey", "RegistryValue", "Folder", "File", "Service"
    pub scan_level: String, // "Safe", "Moderate", "Advanced", "Aggressive"
    pub confidence: f32,
    pub size_bytes: u64,
    pub reason: String,
    pub is_shared: bool,
    pub eligible_for_deletion: bool,
    pub selected: bool,
}

const STOPWORDS: &[&str] = &[
    "app",
    "apps",
    "pro",
    "plus",
    "free",
    "lite",
    "mini",
    "home",
    "basic",
    "standard",
    "edition",
    "suite",
    "studio",
    "client",
    "server",
    "manager",
    "helper",
    "update",
    "updater",
    "installer",
    "setup",
    "uninstall",
    "uninstaller",
    "viewer",
    "reader",
    "editor",
    "player",
    "service",
    "services",
    "tool",
    "tools",
    "utility",
    "utilities",
    "cloud",
    "desktop",
    "mobile",
    "web",
    "online",
    "windows",
    "microsoft",
    "system",
    "software",
    "version",
    "core",
    "data",
    "common",
    "shared",
    "files",
    "bin",
    "runtime",
    "redist",
    "redistributable",
    "pack",
    "package",
    "plugin",
    "extension",
    "driver",
    "drivers",
    "launcher",
    "host",
    "agent",
    "daemon",
    "monitor",
    "sync",
    "inc",
    "llc",
    "corp",
    "corporation",
    "ltd",
    "gmbh",
    "the",
    "and",
    "for",
    "with",
    "from",
    "win32",
    "win64",
    "x64",
    "x86",
    "amd64",
];

fn is_stopword(word: &str) -> bool {
    let low = word.trim().to_ascii_lowercase();
    STOPWORDS.contains(&low.as_str())
}

fn clean_publisher_variants(publisher: &str) -> Vec<String> {
    let trimmed = publisher.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut out = vec![trimmed.to_string()];
    let stripped = trimmed
        .replace(", Inc.", "")
        .replace(" Inc.", "")
        .replace(", LLC", "")
        .replace(" LLC", "")
        .replace(" Corporation", "")
        .replace(" Corp.", "")
        .replace(" Ltd.", "")
        .replace(" GmbH", "")
        .trim()
        .to_string();
    if !stripped.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&stripped)) {
        out.push(stripped);
    }
    out
}

pub fn scan_application_leftovers(
    app_name: &str,
    publisher: &str,
    install_location: &str,
    scan_level: &str, // "Safe", "Moderate", "Advanced", "Aggressive"
) -> Vec<LeftoverItem> {
    let mut findings: Vec<LeftoverItem> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut push_finding = |item: LeftoverItem| {
        let key = item.path.to_lowercase();
        if seen_paths.insert(key) {
            findings.push(item);
        }
    };

    let tokens = derive_search_tokens(app_name, publisher, install_location);
    let norm_pub = publisher.trim().to_lowercase();
    let publisher_variants = clean_publisher_variants(publisher);

    let is_generic_pub = norm_pub.is_empty()
        || norm_pub.contains("microsoft")
        || norm_pub.contains("google")
        || norm_pub.contains("apple")
        || norm_pub == "unknown publisher";

    let include_moderate = !scan_level.eq_ignore_ascii_case("Safe");
    let include_advanced = scan_level.eq_ignore_ascii_case("Advanced")
        || scan_level.eq_ignore_ascii_case("Aggressive")
        || scan_level.eq_ignore_ascii_case("Forensic")
        || scan_level.is_empty();
    let include_aggressive = scan_level.eq_ignore_ascii_case("Aggressive")
        || scan_level.eq_ignore_ascii_case("Forensic")
        || scan_level.is_empty();

    // 0. Query SQLite Software Footprint Signature Database
    let footprints =
        crate::modules::db::Database::global().find_matching_footprints(app_name, publisher);
    for fp in footprints {
        for folder_pattern in &fp.known_folders {
            let expanded = expand_env_vars(folder_pattern);
            let p = Path::new(&expanded);
            if p.exists() && is_safe_to_touch(p) {
                let path_str = p.to_string_lossy().to_string();
                let size = dir_size(p);
                push_finding(LeftoverItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    path: path_str,
                    item_type: if p.is_dir() { "Folder" } else { "File" }.into(),
                    scan_level: "Safe".into(),
                    confidence: 1.0,
                    size_bytes: size,
                    reason: format!("Verified footprint in SQLite Database ({})", fp.app_name),
                    is_shared: false,
                    eligible_for_deletion: true,
                    selected: true,
                });
            }
        }

        for key_pattern in &fp.known_keys {
            let hives = [
                (HKEY_CURRENT_USER, "HKCU"),
                (HKEY_LOCAL_MACHINE, "HKLM"),
                (HKEY_LOCAL_MACHINE, "HKLM (32-bit)"),
            ];
            for (hive, hive_name) in &hives {
                let actual_sub = if *hive_name == "HKLM (32-bit)" {
                    let trimmed_pat = key_pattern
                        .trim_start_matches("SOFTWARE\\")
                        .trim_start_matches("Software\\");
                    format!(r"SOFTWARE\WOW6432Node\{}", trimmed_pat)
                } else {
                    key_pattern.clone()
                };
                if RegKey::predef(*hive)
                    .open_subkey_with_flags(&actual_sub, KEY_READ)
                    .is_ok()
                {
                    let reg_path = format!(r"{}\{}", hive_name, actual_sub);
                    push_finding(LeftoverItem {
                        id: uuid::Uuid::new_v4().to_string(),
                        path: reg_path,
                        item_type: "RegistryKey".into(),
                        scan_level: "Safe".into(),
                        confidence: 1.0,
                        size_bytes: 0,
                        reason: format!(
                            "Verified registry footprint in SQLite Database ({})",
                            fp.app_name
                        ),
                        is_shared: false,
                        eligible_for_deletion: true,
                        selected: true,
                    });
                }
            }
        }
    }

    // 1. Dedicated Install Location (Safe, 1.0 confidence)
    if !install_location.trim().is_empty() {
        let p = Path::new(install_location.trim().trim_matches('"'));
        if p.exists() && is_safe_to_touch(p) {
            let size = dir_size(p);
            push_finding(LeftoverItem {
                id: uuid::Uuid::new_v4().to_string(),
                path: p.to_string_lossy().to_string(),
                item_type: if p.is_dir() { "Folder" } else { "File" }.into(),
                scan_level: "Safe".into(),
                confidence: 1.0,
                size_bytes: size,
                reason: "Remaining installation directory detected after uninstall".into(),
                is_shared: false,
                eligible_for_deletion: true,
                selected: true,
            });
        }
    }

    // 2. Multi-Folder Filesystem Crawler: AppData, LocalAppData, LocalLow, ProgramData, Program Files
    let mut env_roots: Vec<(&str, PathBuf)> = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        env_roots.push(("Roaming AppData", PathBuf::from(appdata)));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let local_path = PathBuf::from(&local);
        env_roots.push(("Local AppData", local_path.clone()));
        if let Some(locallow) = local_path.parent().map(|p| p.join("LocalLow")) {
            if locallow.exists() {
                env_roots.push(("LocalLow AppData", locallow));
            }
        }
    }
    if let Ok(progdata) = std::env::var("PROGRAMDATA") {
        env_roots.push(("ProgramData", PathBuf::from(progdata)));
    }
    if let Ok(progfiles) = std::env::var("ProgramFiles") {
        env_roots.push(("Program Files", PathBuf::from(progfiles)));
    }
    if let Ok(progfiles86) = std::env::var("ProgramFiles(x86)") {
        env_roots.push(("Program Files (x86)", PathBuf::from(progfiles86)));
    }

    for (label, base_path) in &env_roots {
        if !base_path.exists() {
            continue;
        }

        for token in &tokens {
            let norm_token = token.to_lowercase();

            // Direct: %ROOT%\<Token>
            let direct_app = base_path.join(token);
            if direct_app.exists() && is_safe_to_touch(&direct_app) {
                let size = dir_size(&direct_app);
                push_finding(LeftoverItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    path: direct_app.to_string_lossy().to_string(),
                    item_type: if direct_app.is_dir() {
                        "Folder"
                    } else {
                        "File"
                    }
                    .into(),
                    scan_level: "Safe".into(),
                    confidence: 0.98,
                    size_bytes: size,
                    reason: format!("Dedicated application cache/data directory in {}", label),
                    is_shared: false,
                    eligible_for_deletion: true,
                    selected: true,
                });
            }

            // Vendor Subfolder: %ROOT%\<Publisher>\<Token>
            if !is_generic_pub {
                for pub_var in &publisher_variants {
                    let pub_folder = base_path.join(pub_var);
                    if pub_folder.exists() {
                        let sub_app = pub_folder.join(token);
                        if sub_app.exists() && is_safe_to_touch(&sub_app) {
                            let size = dir_size(&sub_app);
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: sub_app.to_string_lossy().to_string(),
                                item_type: "Folder".into(),
                                scan_level: "Safe".into(),
                                confidence: 0.99,
                                size_bytes: size,
                                reason: format!(
                                    "Application profile directory under vendor path in {}",
                                    label
                                ),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }

            // Heuristic directory scan: Match child folders matching token prefix/suffix
            if norm_token.len() >= 4 {
                if let Ok(entries) = fs::read_dir(base_path) {
                    for entry in entries.filter_map(|e| e.ok()) {
                        let path = entry.path();
                        if path.is_dir() && is_safe_to_touch(&path) {
                            if let Some(folder_name) = path.file_name().and_then(|n| n.to_str()) {
                                let folder_low = folder_name.to_lowercase();
                                let prefix_hit = folder_low == norm_token
                                    || folder_low.starts_with(&format!("{}_", norm_token))
                                    || folder_low.starts_with(&format!("{}-", norm_token))
                                    || folder_low.starts_with(&format!("{} ", norm_token))
                                    || folder_low.starts_with(&format!("{}.", norm_token));
                                let sift_dist = if !prefix_hit
                                    && include_moderate
                                    && norm_token.len() >= 5
                                    && folder_low.len() >= 5
                                {
                                    let min_len =
                                        norm_token.chars().count().min(folder_low.chars().count());
                                    let dist = sift4_simplest_distance(&norm_token, &folder_low, 1);
                                    if dist < min_len / 3 {
                                        Some(dist)
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                };

                                if prefix_hit || sift_dist.is_some() {
                                    let size = dir_size(&path);
                                    let conf = match sift_dist {
                                        None => 0.95,
                                        Some(d) if d <= 1 => 0.92,
                                        Some(_) => 0.80,
                                    };
                                    push_finding(LeftoverItem {
                                        id: uuid::Uuid::new_v4().to_string(),
                                        path: path.to_string_lossy().to_string(),
                                        item_type: "Folder".into(),
                                        scan_level: if prefix_hit { "Safe" } else { "Moderate" }
                                            .into(),
                                        confidence: conf,
                                        size_bytes: size,
                                        reason: format!(
                                            "{} application folder in {}",
                                            if prefix_hit {
                                                "Heuristically matched"
                                            } else {
                                                "Sift4 similarity matched"
                                            },
                                            label
                                        ),
                                        is_shared: false,
                                        eligible_for_deletion: true,
                                        selected: true,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // Check Modern Per-User App Folder: %LOCALAPPDATA%\Programs\<Token>
        if *label == "Local AppData" {
            let programs_dir = base_path.join("Programs");
            if programs_dir.exists() {
                for token in &tokens {
                    let prog_path = programs_dir.join(token);
                    if prog_path.exists() && is_safe_to_touch(&prog_path) {
                        let size = dir_size(&prog_path);
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: prog_path.to_string_lossy().to_string(),
                            item_type: "Folder".into(),
                            scan_level: "Safe".into(),
                            confidence: 0.99,
                            size_bytes: size,
                            reason: "Per-user application installation directory in LocalAppData\\Programs".into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }
    }

    // 3. UserProfile Dot-Folders (~/.<token> e.g. ~/.android, ~/.vscode)
    if include_moderate {
        if let Ok(user_home) = std::env::var("USERPROFILE") {
            let home_path = PathBuf::from(&user_home);
            for token in &tokens {
                let dot_folder = home_path.join(format!(".{}", token.to_lowercase()));
                if dot_folder.exists() && is_safe_to_touch(&dot_folder) {
                    push_finding(LeftoverItem {
                        id: uuid::Uuid::new_v4().to_string(),
                        path: dot_folder.to_string_lossy().to_string(),
                        item_type: "Folder".into(),
                        scan_level: "Moderate".into(),
                        confidence: 0.93,
                        size_bytes: dir_size(&dot_folder),
                        reason: "User profile developer/configuration dot-folder".into(),
                        is_shared: false,
                        eligible_for_deletion: true,
                        selected: true,
                    });
                }
            }
        }
    }

    // 4. Start Menu Shortcuts & Folders Crawler (exact + fuzzy .lnk)
    let start_menu_roots = [
        std::env::var("APPDATA")
            .map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs")),
        std::env::var("PROGRAMDATA")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
    ];

    for root_res in start_menu_roots.into_iter().flatten() {
        if !root_res.exists() {
            continue;
        }
        for token in &tokens {
            let token_folder = root_res.join(token);
            if token_folder.exists() && is_safe_to_touch(&token_folder) {
                push_finding(LeftoverItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    path: token_folder.to_string_lossy().to_string(),
                    item_type: "Folder".into(),
                    scan_level: "Safe".into(),
                    confidence: 0.99,
                    size_bytes: dir_size(&token_folder),
                    reason: "Orphaned application folder in Start Menu".into(),
                    is_shared: false,
                    eligible_for_deletion: true,
                    selected: true,
                });
            }

            let token_lnk = root_res.join(format!("{}.lnk", token));
            if token_lnk.exists() && is_safe_to_touch(&token_lnk) {
                push_finding(LeftoverItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    path: token_lnk.to_string_lossy().to_string(),
                    item_type: "File".into(),
                    scan_level: "Safe".into(),
                    confidence: 0.99,
                    size_bytes: token_lnk.metadata().map(|m| m.len()).unwrap_or(2048),
                    reason: "Orphaned application Start Menu shortcut (.lnk)".into(),
                    is_shared: false,
                    eligible_for_deletion: true,
                    selected: true,
                });
            }
        }

        if include_moderate {
            for entry in walkdir::WalkDir::new(&root_res)
                .max_depth(3)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .map(|e| e.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false)
                    && is_safe_to_touch(p)
                {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        let stem_low = stem.to_lowercase();
                        if tokens
                            .iter()
                            .any(|t| t.len() >= 4 && stem_low.contains(&t.to_lowercase()))
                            || lnk_points_to_install_dir(p, install_location)
                        {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: p.to_string_lossy().to_string(),
                                item_type: "File".into(),
                                scan_level: "Moderate".into(),
                                confidence: 0.94,
                                size_bytes: entry.metadata().map(|m| m.len()).unwrap_or(2048),
                                reason: "Matched Start Menu shortcut (.lnk)".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }
    }

    // 5. Desktop Shortcuts Crawler (User & Public)
    let desktop_dirs = [
        std::env::var("USERPROFILE").map(|u| PathBuf::from(u).join("Desktop")),
        std::env::var("PUBLIC").map(|p| PathBuf::from(p).join("Desktop")),
    ];

    for desktop in desktop_dirs.into_iter().flatten() {
        if !desktop.exists() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&desktop) {
            for entry in entries.filter_map(|e| e.ok()) {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .map(|e| e.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false)
                    && is_safe_to_touch(&p)
                {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        let stem_low = stem.to_lowercase();
                        let exact = tokens.iter().any(|t| stem_low == t.to_lowercase());
                        let fuzzy = include_moderate
                            && (tokens
                                .iter()
                                .any(|t| t.len() >= 4 && stem_low.contains(&t.to_lowercase()))
                                || lnk_points_to_install_dir(&p, install_location));
                        if exact || fuzzy {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: p.to_string_lossy().to_string(),
                                item_type: "File".into(),
                                scan_level: if exact { "Safe" } else { "Moderate" }.into(),
                                confidence: if exact { 0.99 } else { 0.93 },
                                size_bytes: entry.metadata().map(|m| m.len()).unwrap_or(2048),
                                reason: "Orphaned Desktop application shortcut (.lnk)".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }
    }

    // 6. Prefetch Crawler (%WINDIR%\Prefetch\<TOKEN>*.pf)
    if include_moderate {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let prefetch_dir = PathBuf::from(&windir).join("Prefetch");
        if prefetch_dir.exists() {
            if let Ok(entries) = fs::read_dir(&prefetch_dir) {
                for entry in entries.filter_map(|e| e.ok()) {
                    let path = entry.path();
                    if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                        let file_low = file_name.to_lowercase();
                        if file_low.ends_with(".pf")
                            && tokens
                                .iter()
                                .any(|t| t.len() >= 4 && file_low.starts_with(&t.to_lowercase()))
                        {
                            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: path.to_string_lossy().to_string(),
                                item_type: "File".into(),
                                scan_level: "Moderate".into(),
                                confidence: 0.95,
                                size_bytes: size,
                                reason: "Windows execution trace prefetch file (.pf)".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }
    }

    // 7. Application CrashDumps
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let dumps_dir = PathBuf::from(&local).join("CrashDumps");
        if dumps_dir.exists() {
            if let Ok(entries) = fs::read_dir(&dumps_dir) {
                for entry in entries.filter_map(|e| e.ok()) {
                    let path = entry.path();
                    if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                        let file_low = file_name.to_lowercase();
                        if file_low.ends_with(".dmp")
                            && tokens
                                .iter()
                                .any(|t| t.len() >= 3 && file_low.starts_with(&t.to_lowercase()))
                        {
                            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: path.to_string_lossy().to_string(),
                                item_type: "File".into(),
                                scan_level: "Safe".into(),
                                confidence: 0.98,
                                size_bytes: size,
                                reason: "Orphaned application crash memory dump file (.dmp)".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }
    }

    // 8. Deep Registry Hive Sweep (HKCU, HKLM, HKLM 32-bit)
    let hives = [
        (HKEY_CURRENT_USER, "HKCU", r"Software"),
        (HKEY_LOCAL_MACHINE, "HKLM", r"SOFTWARE"),
        (HKEY_LOCAL_MACHINE, "HKLM (32-bit)", r"SOFTWARE\WOW6432Node"),
    ];

    for (hive, hive_name, subpath) in &hives {
        let reg = RegKey::predef(*hive);
        if let Ok(software) = reg.open_subkey_with_flags(subpath, KEY_READ) {
            for token in &tokens {
                if software.open_subkey_with_flags(token, KEY_READ).is_ok() {
                    let reg_path = format!(r"{}\{}\{}", hive_name, subpath, token);
                    push_finding(LeftoverItem {
                        id: uuid::Uuid::new_v4().to_string(),
                        path: reg_path,
                        item_type: "RegistryKey".into(),
                        scan_level: "Safe".into(),
                        confidence: 0.96,
                        size_bytes: 0,
                        reason: "Orphaned application registry configuration tree".into(),
                        is_shared: false,
                        eligible_for_deletion: true,
                        selected: true,
                    });
                }

                if !is_generic_pub {
                    for pub_var in &publisher_variants {
                        if let Ok(pub_key) = software.open_subkey_with_flags(pub_var, KEY_READ) {
                            if pub_key.open_subkey_with_flags(token, KEY_READ).is_ok() {
                                let reg_path =
                                    format!(r"{}\{}\{}\{}", hive_name, subpath, pub_var, token);
                                push_finding(LeftoverItem {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    path: reg_path,
                                    item_type: "RegistryKey".into(),
                                    scan_level: "Safe".into(),
                                    confidence: 0.98,
                                    size_bytes: 0,
                                    reason: "Orphaned vendor subkey in Windows registry".into(),
                                    is_shared: false,
                                    eligible_for_deletion: true,
                                    selected: true,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 9. Registry App Paths Execution Redirects (HKLM & HKCU)
    if include_moderate {
        let app_paths_hives = [(HKEY_LOCAL_MACHINE, "HKLM"), (HKEY_CURRENT_USER, "HKCU")];
        for (hive, hive_name) in &app_paths_hives {
            if let Ok(paths_key) = RegKey::predef(*hive).open_subkey_with_flags(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
                KEY_READ,
            ) {
                for token in &tokens {
                    let exe_key = format!("{}.exe", token);
                    if paths_key.open_subkey_with_flags(&exe_key, KEY_READ).is_ok() {
                        let reg_path = format!(
                            r"{}\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{}",
                            hive_name, exe_key
                        );
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: reg_path,
                            item_type: "RegistryKey".into(),
                            scan_level: "Moderate".into(),
                            confidence: 0.95,
                            size_bytes: 0,
                            reason: "Registered Windows App Path execution redirect".into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }
    }

    // 10. Auto-Run Startup Registry Values (Run & RunOnce)
    if include_moderate {
        let run_hives = [
            (
                HKEY_CURRENT_USER,
                "HKCU",
                r"Software\Microsoft\Windows\CurrentVersion\Run",
            ),
            (
                HKEY_CURRENT_USER,
                "HKCU",
                r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "HKLM",
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "HKLM",
                r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            ),
        ];

        for (hive, hive_name, subpath) in &run_hives {
            if let Ok(run_key) = RegKey::predef(*hive).open_subkey_with_flags(subpath, KEY_READ) {
                for (val_name, val_data) in run_key.enum_values().filter_map(|x| x.ok()) {
                    let data_str = val_data.to_string().to_lowercase();
                    let name_low = val_name.to_lowercase();
                    let inst_low = install_location.trim().to_lowercase();

                    let matched = (!inst_low.is_empty() && data_str.contains(&inst_low))
                        || tokens.iter().any(|token| {
                            let tok_low = token.to_lowercase();
                            tok_low.len() >= 4
                                && (name_low.contains(&tok_low) || data_str.contains(&tok_low))
                        });

                    if matched {
                        let reg_path = format!(r"{}\{}\{}", hive_name, subpath, val_name);
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: reg_path,
                            item_type: "RegistryValue".into(),
                            scan_level: "Moderate".into(),
                            confidence: 0.94,
                            size_bytes: 0,
                            reason: "Lingering auto-start value in Windows Run registry key".into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }
    }

    // 11. Orphaned Windows Services Sweep (HKLM\SYSTEM\CurrentControlSet\Services)
    if include_moderate {
        let inst_low = install_location.trim().to_lowercase();
        if let Ok(services_key) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services", KEY_READ)
        {
            for s_name in services_key.enum_keys().filter_map(|x| x.ok()) {
                let s_name_low = s_name.to_lowercase();
                if s_name_low.starts_with("ms")
                    || s_name_low.starts_with("win")
                    || s_name_low.starts_with("wdf")
                {
                    continue;
                }
                if let Ok(sk) = services_key.open_subkey_with_flags(&s_name, KEY_READ) {
                    let image_path: String = sk.get_value("ImagePath").unwrap_or_default();
                    let image_low = image_path.to_lowercase();
                    if image_low.contains("\\windows\\system32\\") {
                        continue;
                    }

                    let matched = (!inst_low.is_empty() && image_low.contains(&inst_low))
                        || tokens.iter().any(|token| {
                            let tok_low = token.to_lowercase();
                            tok_low.len() >= 4
                                && (s_name_low == tok_low
                                    || s_name_low.contains(&tok_low)
                                    || (!image_low.is_empty() && image_low.contains(&tok_low)))
                        });

                    if matched {
                        let reg_path =
                            format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{}", s_name);
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: reg_path,
                            item_type: "Service".into(),
                            scan_level: "Moderate".into(),
                            confidence: 0.93,
                            size_bytes: 0,
                            reason: format!(
                                "Orphaned Windows background service ({}) — will stop & unregister",
                                s_name
                            ),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }
    }

    // 12. Orphaned Uninstall Registry Keys
    let uninstall_hives = [
        (
            HKEY_LOCAL_MACHINE,
            "HKLM",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            "HKLM (32-bit)",
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            "HKCU",
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];

    for (hive, hive_name, subpath) in &uninstall_hives {
        if let Ok(uninst_key) = RegKey::predef(*hive).open_subkey_with_flags(subpath, KEY_READ) {
            for entry_name in uninst_key.enum_keys().filter_map(|x| x.ok()) {
                let entry_low = entry_name.to_lowercase();
                let display_name: String = uninst_key
                    .open_subkey_with_flags(&entry_name, KEY_READ)
                    .and_then(|k| k.get_value("DisplayName"))
                    .unwrap_or_default();
                let disp_low = display_name.to_lowercase();
                let matched = tokens.iter().any(|token| {
                    let tok_low = token.to_lowercase();
                    entry_low == tok_low
                        || entry_low.starts_with(&format!("{}_", tok_low))
                        || (!disp_low.is_empty() && disp_low == app_name.trim().to_lowercase())
                });
                if matched {
                    let reg_path = format!(r"{}\{}\{}", hive_name, subpath, entry_name);
                    push_finding(LeftoverItem {
                        id: uuid::Uuid::new_v4().to_string(),
                        path: reg_path,
                        item_type: "RegistryKey".into(),
                        scan_level: "Safe".into(),
                        confidence: 0.99,
                        size_bytes: 0,
                        reason: "Orphaned uninstallation registry entry".into(),
                        is_shared: false,
                        eligible_for_deletion: true,
                        selected: true,
                    });
                }
            }
        }
    }

    // 13. Advanced Sweep: %TEMP%, AppCompat/MuiCache, SharedDLLs
    if include_advanced {
        // A. %TEMP% matching subfolders
        if let Ok(temp_dir) = std::env::var("TEMP") {
            let temp_p = PathBuf::from(temp_dir);
            if temp_p.exists() {
                if let Ok(entries) = fs::read_dir(&temp_p) {
                    for entry in entries.filter_map(|e| e.ok()) {
                        let p = entry.path();
                        if !is_safe_to_touch(&p) {
                            continue;
                        }
                        if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                            let f_low = fname.to_lowercase();
                            if tokens
                                .iter()
                                .any(|t| t.len() >= 4 && f_low.contains(&t.to_lowercase()))
                            {
                                let size = dir_size(&p);
                                push_finding(LeftoverItem {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    path: p.to_string_lossy().to_string(),
                                    item_type: if p.is_dir() { "Folder" } else { "File" }.into(),
                                    scan_level: "Advanced".into(),
                                    confidence: 0.90,
                                    size_bytes: size,
                                    reason: "Leftover installer/scratch artifact in %TEMP%".into(),
                                    is_shared: false,
                                    eligible_for_deletion: true,
                                    selected: true,
                                });
                            }
                        }
                    }
                }
            }
        }

        // B. SharedDLLs references pointing inside install_location
        if !install_location.trim().is_empty() {
            let inst_low = install_location.trim().to_lowercase();
            if let Ok(shared_key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs",
                KEY_READ,
            ) {
                for (val_name, _) in shared_key.enum_values().filter_map(|x| x.ok()) {
                    if val_name.to_lowercase().contains(&inst_low) {
                        let reg_path = format!(
                            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs\{}",
                            val_name
                        );
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: reg_path,
                            item_type: "RegistryValue".into(),
                            scan_level: "Advanced".into(),
                            confidence: 0.95,
                            size_bytes: 0,
                            reason: "Orphaned SharedDLLs reference pointing inside app directory"
                                .into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }

        // C. Compatibility Assistant Store & Layers entries matching install_location or tokens
        let compat_roots = [
            (
                HKEY_CURRENT_USER,
                "HKCU",
                r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store",
            ),
            (
                HKEY_CURRENT_USER,
                "HKCU",
                r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "HKLM",
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "HKLM",
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
            ),
        ];
        let inst_low = install_location.trim().to_lowercase();
        for (hive, hive_name, compat_sub) in &compat_roots {
            if let Ok(compat_key) =
                RegKey::predef(*hive).open_subkey_with_flags(compat_sub, KEY_READ)
            {
                for (val_name, _) in compat_key.enum_values().filter_map(|x| x.ok()) {
                    let v_low = val_name.to_lowercase();
                    let matched = (!inst_low.is_empty() && v_low.starts_with(&inst_low))
                        || tokens
                            .iter()
                            .any(|t| t.len() >= 5 && v_low.contains(&t.to_lowercase()));
                    if matched {
                        let reg_path = format!(r"{}\{}\{}", hive_name, compat_sub, val_name);
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: reg_path,
                            item_type: "RegistryValue".into(),
                            scan_level: "Advanced".into(),
                            confidence: 0.92,
                            size_bytes: 0,
                            reason: "Application execution/compatibility trace in AppCompatFlags"
                                .into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }

        // D. FirewallRuleScanner: stale Windows Firewall rules pointing inside install_location
        if !inst_low.is_empty() {
            let fw_sub = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
            if let Ok(fw_key) =
                RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(fw_sub, KEY_READ)
            {
                for (val_name, val_data) in fw_key.enum_values().filter_map(|x| x.ok()) {
                    let raw = val_data.to_string();
                    if let Some(app_idx) = raw.to_lowercase().find("|app=") {
                        let rest = &raw[app_idx + 5..];
                        let app_path = rest.split('|').next().unwrap_or("");
                        let expanded = expand_env_vars(app_path).to_lowercase();
                        if expanded.starts_with(&inst_low) {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: format!(r"HKLM\{}\{}", fw_sub, val_name),
                                item_type: "RegistryValue".into(),
                                scan_level: "Advanced".into(),
                                confidence: 0.96,
                                size_bytes: 0,
                                reason:
                                    "Stale Windows Firewall rule referencing uninstalled app binary"
                                        .into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }

        // E. InstallerFoldersScanner: orphaned MSI Installer\Folders values inside install_location
        if !inst_low.is_empty() {
            let inst_folders_sub = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\Folders";
            if let Ok(if_key) = RegKey::predef(HKEY_LOCAL_MACHINE)
                .open_subkey_with_flags(inst_folders_sub, KEY_READ)
            {
                for (val_name, _) in if_key.enum_values().filter_map(|x| x.ok()) {
                    if val_name.to_lowercase().starts_with(&inst_low) {
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: format!(r"HKLM\{}\{}", inst_folders_sub, val_name),
                            item_type: "RegistryValue".into(),
                            scan_level: "Advanced".into(),
                            confidence: 0.95,
                            size_bytes: 0,
                            reason: "Orphaned MSI Installer folder registration".into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }

        // F. RegisteredApplicationsFinder: HKCU & HKLM RegisteredApplications + Capabilities keys
        let reg_apps_sub = r"Software\RegisteredApplications";
        for (hive, hive_name) in [(HKEY_CURRENT_USER, "HKCU"), (HKEY_LOCAL_MACHINE, "HKLM")] {
            if let Ok(ra_key) = RegKey::predef(hive).open_subkey_with_flags(reg_apps_sub, KEY_READ)
            {
                for (val_name, val_data) in ra_key.enum_values().filter_map(|x| x.ok()) {
                    let v_low = val_name.to_lowercase();
                    if tokens
                        .iter()
                        .any(|t| t.len() >= 4 && v_low.contains(&t.to_lowercase()))
                    {
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: format!(r"{}\{}\{}", hive_name, reg_apps_sub, val_name),
                            item_type: "RegistryValue".into(),
                            scan_level: "Advanced".into(),
                            confidence: 0.94,
                            size_bytes: 0,
                            reason: "Orphaned Windows RegisteredApplications default-app pointer"
                                .into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                        let target_sub = val_data
                            .to_string()
                            .trim_matches(['\\', ' ', '"'])
                            .to_string();
                        if !target_sub.is_empty()
                            && RegKey::predef(hive)
                                .open_subkey_with_flags(&target_sub, KEY_READ)
                                .is_ok()
                        {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: format!(r"{}\{}", hive_name, target_sub),
                                item_type: "RegistryKey".into(),
                                scan_level: "Advanced".into(),
                                confidence: 0.94,
                                size_bytes: 0,
                                reason: "Orphaned RegisteredApplication Capabilities subkey".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }

        // G. TracingScanner (HKLM\SOFTWARE\Microsoft\Tracing\<App>_RASAPI32) & EventLogScanner
        let tracing_sub = r"SOFTWARE\Microsoft\Tracing";
        if let Ok(tr_key) =
            RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(tracing_sub, KEY_READ)
        {
            for sub_name in tr_key.enum_keys().filter_map(|x| x.ok()) {
                if let Some(idx) = sub_name.rfind('_') {
                    let prefix = sub_name[..idx].to_lowercase();
                    if prefix.len() >= 4
                        && tokens
                            .iter()
                            .any(|t| t.len() >= 4 && prefix.contains(&t.to_lowercase()))
                    {
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: format!(r"HKLM\{}\{}", tracing_sub, sub_name),
                            item_type: "RegistryKey".into(),
                            scan_level: "Advanced".into(),
                            confidence: 0.91,
                            size_bytes: 0,
                            reason: "Orphaned Windows RAS/Network Tracing key".into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }

        if !inst_low.is_empty() {
            let ev_sub = r"SYSTEM\CurrentControlSet\Services\EventLog\Application";
            if let Ok(ev_key) =
                RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(ev_sub, KEY_READ)
            {
                for src_name in ev_key.enum_keys().filter_map(|x| x.ok()) {
                    if let Ok(sk) = ev_key.open_subkey_with_flags(&src_name, KEY_READ) {
                        let msg_file: String = sk.get_value("EventMessageFile").unwrap_or_default();
                        if !msg_file.is_empty()
                            && expand_env_vars(&msg_file)
                                .to_lowercase()
                                .contains(&inst_low)
                        {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: format!(r"HKLM\{}\{}", ev_sub, src_name),
                                item_type: "RegistryKey".into(),
                                scan_level: "Advanced".into(),
                                confidence: 0.94,
                                size_bytes: 0,
                                reason: "Orphaned Windows EventLog Application source".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }
    }

    // 14. Aggressive Forensic Sweep: COM CLSID (HKCU + HKLM), Shell Handlers, HKCR
    if include_aggressive {
        let shell_roots = [
            (
                HKEY_LOCAL_MACHINE,
                "HKLM",
                r"SOFTWARE\Classes\*\shellex\ContextMenuHandlers",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "HKLM",
                r"SOFTWARE\Classes\Directory\shellex\ContextMenuHandlers",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "HKLM",
                r"SOFTWARE\Classes\Folder\shellex\ContextMenuHandlers",
            ),
            (
                HKEY_CURRENT_USER,
                "HKCU",
                r"Software\Classes\*\shellex\ContextMenuHandlers",
            ),
            (
                HKEY_CURRENT_USER,
                "HKCU",
                r"Software\Classes\Directory\shellex\ContextMenuHandlers",
            ),
        ];

        for (hive, hive_name, subpath) in &shell_roots {
            if let Ok(shellex_key) = RegKey::predef(*hive).open_subkey_with_flags(subpath, KEY_READ)
            {
                for handler_name in shellex_key.enum_keys().filter_map(|x| x.ok()) {
                    let h_low = handler_name.to_lowercase();
                    let matched = tokens
                        .iter()
                        .any(|t| t.len() >= 4 && h_low.contains(&t.to_lowercase()));
                    if matched {
                        let reg_path = format!(r"{}\{}\{}", hive_name, subpath, handler_name);
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: reg_path,
                            item_type: "RegistryKey".into(),
                            scan_level: "Aggressive".into(),
                            confidence: 0.91,
                            size_bytes: 0,
                            reason: "Explorer Shell Context Menu Handler extension".into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }

        // COM Class Registration (CLSID) InprocServer32 / LocalServer32 in HKCU & HKLM
        if !install_location.trim().is_empty() {
            let inst_low = install_location.trim().to_lowercase();
            let clsid_roots = [
                (HKEY_CURRENT_USER, "HKCU", r"Software\Classes\CLSID"),
                (HKEY_LOCAL_MACHINE, "HKLM", r"SOFTWARE\Classes\CLSID"),
            ];
            for (hive, hive_name, clsid_sub) in &clsid_roots {
                if let Ok(clsid_key) =
                    RegKey::predef(*hive).open_subkey_with_flags(clsid_sub, KEY_READ)
                {
                    for clsid in clsid_key.enum_keys().filter_map(|x| x.ok()).take(4000) {
                        for server_kind in ["InprocServer32", "LocalServer32"] {
                            if let Ok(srv) = clsid_key.open_subkey_with_flags(
                                &format!(r"{}\{}", clsid, server_kind),
                                KEY_READ,
                            ) {
                                let path_val: String = srv.get_value("").unwrap_or_default();
                                if !path_val.is_empty()
                                    && path_val.to_lowercase().contains(&inst_low)
                                {
                                    let reg_path =
                                        format!(r"{}\{}\{}", hive_name, clsid_sub, clsid);
                                    push_finding(LeftoverItem {
                                        id: uuid::Uuid::new_v4().to_string(),
                                        path: reg_path,
                                        item_type: "RegistryKey".into(),
                                        scan_level: "Aggressive".into(),
                                        confidence: 0.95,
                                        size_bytes: 0,
                                        reason: format!(
                                            "Orphaned COM Class Object ({})",
                                            server_kind
                                        ),
                                        is_shared: false,
                                        eligible_for_deletion: true,
                                        selected: true,
                                    });
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        // UserAssistScanner (ROT13-encoded Explorer launch counts) & AudioPolicyConfigScanner
        if !install_location.trim().is_empty() {
            let inst_low = install_location.trim().to_lowercase();
            let ua_guids = [
                "{75048700-EF1F-11D0-9888-006097DEACF9}",
                "{5E6AB780-7743-11CF-A12B-00AA004AE837}",
                "{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}",
                "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}",
            ];
            for guid in &ua_guids {
                let ua_sub = format!(
                    r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{}\Count",
                    guid
                );
                if let Ok(ua_key) =
                    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(&ua_sub, KEY_READ)
                {
                    for (val_name, _) in ua_key.enum_values().filter_map(|x| x.ok()) {
                        let decoded = rot13(&val_name).to_lowercase();
                        if decoded.contains(&inst_low) {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: format!(r"HKCU\{}\{}", ua_sub, val_name),
                                item_type: "RegistryValue".into(),
                                scan_level: "Aggressive".into(),
                                confidence: 0.92,
                                size_bytes: 0,
                                reason:
                                    "Explorer UserAssist execution history trace (ROT13 decoded)"
                                        .into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }

            // AudioPolicyConfigScanner (Windows per-app volume mixer state)
            let unrooted = inst_low
                .split_once(':')
                .map(|(_, r)| r)
                .unwrap_or(&inst_low)
                .trim_start_matches('\\');
            if unrooted.len() >= 4 {
                let audio_sub = r"Software\Microsoft\Internet Explorer\LowRegistry\Audio\PolicyConfig\PropertyStore";
                if let Ok(audio_key) =
                    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(audio_sub, KEY_READ)
                {
                    for sub_name in audio_key.enum_keys().filter_map(|x| x.ok()) {
                        if let Ok(sk) = audio_key.open_subkey_with_flags(&sub_name, KEY_READ) {
                            let def_val: String = sk.get_value("").unwrap_or_default();
                            if def_val.to_lowercase().contains(unrooted) {
                                push_finding(LeftoverItem {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    path: format!(r"HKCU\{}\{}", audio_sub, sub_name),
                                    item_type: "RegistryKey".into(),
                                    scan_level: "Aggressive".into(),
                                    confidence: 0.93,
                                    size_bytes: 0,
                                    reason: "Orphaned Windows Audio Mixer per-app policy entry"
                                        .into(),
                                    is_shared: false,
                                    eligible_for_deletion: true,
                                    selected: true,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // H. Additional Specialized Scanners:
    // DebugTracingScanner + HeapLeakDetectionScanner + SpecificUninstallerKindScanner
    // + UninstallerLocationScanner + StartupJunk
    if include_advanced {
        let app_exes = collect_app_executables(install_location);
        let exe_stems: Vec<String> = app_exes
            .iter()
            .filter_map(|p| Path::new(p).file_stem().and_then(|s| s.to_str()))
            .map(|s| s.to_lowercase())
            .filter(|s| s.len() >= 4)
            .collect();
        let exe_names: Vec<String> = app_exes
            .iter()
            .filter_map(|p| Path::new(p).file_name().and_then(|s| s.to_str()))
            .map(|s| s.to_lowercase())
            .filter(|s| s.len() >= 6)
            .collect();

        // H1. DebugTracingScanner (HKLM\SOFTWARE\Microsoft\Tracing & WOW6432Node using SortedExecutables)
        if !exe_stems.is_empty() {
            for (flags, hive_label) in [
                (KEY_READ | KEY_WOW64_64KEY, "HKLM"),
                (KEY_READ | KEY_WOW64_32KEY, "HKLM (32-bit)"),
            ] {
                if let Ok(tr_key) = RegKey::predef(HKEY_LOCAL_MACHINE)
                    .open_subkey_with_flags(r"SOFTWARE\Microsoft\Tracing", flags)
                {
                    for sub_name in tr_key.enum_keys().filter_map(|x| x.ok()) {
                        let sub_low = sub_name.to_lowercase();
                        if exe_stems.iter().any(|stem| {
                            sub_low == *stem
                                || sub_low.starts_with(&format!("{}_", stem))
                                || sub_low.starts_with(&format!("{}.", stem))
                        }) {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: format!(r"{}\SOFTWARE\Microsoft\Tracing\{}", hive_label, sub_name),
                                item_type: "RegistryKey".into(),
                                scan_level: "Advanced".into(),
                                confidence: 0.90,
                                size_bytes: 0,
                                reason: "DebugTracingScanner: orphaned Windows RAS/Debug tracing entry for app executable".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }

        // H2. HeapLeakDetectionScanner (HKLM\SOFTWARE\Microsoft\RADAR\HeapLeakDetection\DiagnosedApplications)
        if !exe_names.is_empty() {
            let radar_sub = r"SOFTWARE\Microsoft\RADAR\HeapLeakDetection\DiagnosedApplications";
            if let Ok(radar_key) = RegKey::predef(HKEY_LOCAL_MACHINE)
                .open_subkey_with_flags(radar_sub, KEY_READ | KEY_WOW64_64KEY)
            {
                for sub_name in radar_key.enum_keys().filter_map(|x| x.ok()) {
                    let sub_low = sub_name.to_lowercase();
                    if exe_names.iter().any(|en| en == &sub_low) {
                        push_finding(LeftoverItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            path: format!(r"HKLM\{}\{}", radar_sub, sub_name),
                            item_type: "RegistryKey".into(),
                            scan_level: "Advanced".into(),
                            confidence: 0.92,
                            size_bytes: 0,
                            reason: "HeapLeakDetectionScanner: orphaned Windows RADAR heap diagnostic entry".into(),
                            is_shared: false,
                            eligible_for_deletion: true,
                            selected: true,
                        });
                    }
                }
            }
        }

        // H3. StartupJunk (Registry Run/RunOnce values & Startup folder shortcuts pointing into install_location)
        let inst_clean_low = install_location
            .trim()
            .trim_matches('"')
            .trim_end_matches(['\\', '/'])
            .to_lowercase();
        if inst_clean_low.len() >= 6 {
            for (hive, hive_name, sub_path, flags) in [
                (
                    HKEY_CURRENT_USER,
                    "HKCU",
                    r"Software\Microsoft\Windows\CurrentVersion\Run",
                    KEY_READ,
                ),
                (
                    HKEY_CURRENT_USER,
                    "HKCU",
                    r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
                    KEY_READ,
                ),
                (
                    HKEY_LOCAL_MACHINE,
                    "HKLM",
                    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
                    KEY_READ | KEY_WOW64_64KEY,
                ),
                (
                    HKEY_LOCAL_MACHINE,
                    "HKLM (32-bit)",
                    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
                    KEY_READ | KEY_WOW64_32KEY,
                ),
            ] {
                if let Ok(run_key) = RegKey::predef(hive).open_subkey_with_flags(sub_path, flags) {
                    for (val_name, val_data) in run_key.enum_values().filter_map(|x| x.ok()) {
                        let cmd_low = val_data.to_string().to_lowercase();
                        if cmd_low.contains(&inst_clean_low) {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: format!(r"{}\{}\{}", hive_name, sub_path, val_name),
                                item_type: "RegistryValue".into(),
                                scan_level: "Moderate".into(),
                                confidence: 0.96,
                                size_bytes: 0,
                                reason: "StartupJunk: orphaned startup entry referencing removed application".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: true,
                            });
                        }
                    }
                }
            }
        }

        // H4. SpecificUninstallerKindScanner (InstallShield Installation Information\{GUID} / %WINDIR%\Installer)
        let mut app_guids: Vec<String> = Vec::new();
        for tok in &tokens {
            if tok.starts_with('{') && tok.ends_with('}') && tok.len() >= 36 {
                app_guids.push(tok.to_lowercase());
            }
        }
        // Also inspect uninstall keys for a matching DisplayName to capture GUID subkeys
        for (hive, sub, flags) in [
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
        ] {
            if let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(sub, flags) {
                for key_name in root.enum_keys().filter_map(|x| x.ok()) {
                    if key_name.starts_with('{') && key_name.ends_with('}') {
                        if let Ok(ak) = root.open_subkey_with_flags(&key_name, flags) {
                            let disp: String = ak.get_value("DisplayName").unwrap_or_default();
                            if disp.trim().eq_ignore_ascii_case(app_name.trim()) {
                                app_guids.push(key_name.to_lowercase());
                            }
                        }
                    }
                }
            }
        }

        if !app_guids.is_empty() {
            for pf_env in ["ProgramFiles(x86)", "ProgramFiles"] {
                if let Ok(pf) = std::env::var(pf_env) {
                    let is_info = PathBuf::from(pf).join("InstallShield Installation Information");
                    if is_info.is_dir() {
                        for g in &app_guids {
                            let gp = is_info.join(g);
                            if gp.is_dir() && is_safe_to_touch(&gp) {
                                push_finding(LeftoverItem {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    path: gp.to_string_lossy().to_string(),
                                    item_type: "Folder".into(),
                                    scan_level: "Advanced".into(),
                                    confidence: 0.93,
                                    size_bytes: dir_size(&gp),
                                    reason: "SpecificUninstallerKindScanner: orphaned InstallShield metadata directory".into(),
                                    is_shared: false,
                                    eligible_for_deletion: true,
                                    selected: true,
                                });
                            }
                        }
                    }
                }
            }

            if let Ok(windir) = std::env::var("WINDIR") {
                let win_inst = PathBuf::from(windir).join("Installer");
                if win_inst.is_dir() {
                    for g in &app_guids {
                        let gp = win_inst.join(g);
                        if gp.is_dir() {
                            push_finding(LeftoverItem {
                                id: uuid::Uuid::new_v4().to_string(),
                                path: gp.to_string_lossy().to_string(),
                                item_type: "Folder".into(),
                                scan_level: "Aggressive".into(),
                                confidence: 0.88,
                                size_bytes: dir_size(&gp),
                                reason: "UninstallerLocationScanner: orphaned Windows Installer GUID directory".into(),
                                is_shared: false,
                                eligible_for_deletion: true,
                                selected: false,
                            });
                        }
                    }
                }
            }
        }
    }

    // Confidence Scoring + Cross-App Collision & Company-Name Guard:
    // Scores every item with numeric confidence rules and protects
    // folders/keys used by OTHER still-installed apps or shared publisher root folders.
    apply_collision_guards(&mut findings, app_name, publisher, install_location);

    // Filter by requested scan_level
    match scan_level {
        "Safe" => findings
            .into_iter()
            .filter(|f| f.scan_level == "Safe")
            .collect(),
        "Moderate" => findings
            .into_iter()
            .filter(|f| f.scan_level == "Safe" || f.scan_level == "Moderate")
            .collect(),
        "Advanced" => findings
            .into_iter()
            .filter(|f| {
                f.scan_level == "Safe" || f.scan_level == "Moderate" || f.scan_level == "Advanced"
            })
            .collect(),
        _ => findings, // "Aggressive" / "Forensic" returns all tiers
    }
}

fn expand_env_vars(raw: &str) -> String {
    let mut out = raw.to_string();
    let vars = [
        ("APPDATA", std::env::var("APPDATA").unwrap_or_default()),
        (
            "LOCALAPPDATA",
            std::env::var("LOCALAPPDATA").unwrap_or_default(),
        ),
        (
            "PROGRAMFILES(X86)",
            std::env::var("ProgramFiles(x86)").unwrap_or_default(),
        ),
        (
            "PROGRAMFILES",
            std::env::var("ProgramFiles").unwrap_or_default(),
        ),
        (
            "PROGRAMDATA",
            std::env::var("ProgramData").unwrap_or_default(),
        ),
        (
            "USERPROFILE",
            std::env::var("USERPROFILE").unwrap_or_default(),
        ),
        ("TEMP", std::env::var("TEMP").unwrap_or_default()),
        (
            "WINDIR",
            std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string()),
        ),
    ];

    for (k, v) in &vars {
        if !v.is_empty() {
            out = out.replace(&format!("%{}%", k), v);
        }
    }
    out
}

/// ROT13 decoder used by Windows Explorer UserAssist registry keys
fn rot13(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'a'..='z' => ((((c as u8 - b'a') + 13) % 26) + b'a') as char,
            'A'..='Z' => ((((c as u8 - b'A') + 13) % 26) + b'A') as char,
            _ => c,
        })
        .collect()
}

/// Checks whether a Windows `.lnk` shortcut file references `install_location`
/// by scanning its ShellLink bytes for both ASCII and UTF-16LE representations.
fn lnk_points_to_install_dir(lnk_path: &Path, install_location: &str) -> bool {
    let trimmed = install_location
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/']);
    if trimmed.len() < 6 {
        return false;
    }
    let Ok(bytes) = fs::read(lnk_path) else {
        return false;
    };
    if bytes.is_empty() || bytes.len() > 256 * 1024 {
        return false;
    }

    let needle_low = trimmed.to_lowercase();
    let ascii_match = String::from_utf8_lossy(&bytes)
        .to_lowercase()
        .contains(&needle_low);
    if ascii_match {
        return true;
    }

    // UTF-16LE scan
    if bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let utf16_str = String::from_utf16_lossy(&u16s).to_lowercase();
        if utf16_str.contains(&needle_low) {
            return true;
        }
    }
    false
}

/// Cross-App Collision & Company-Name Guard:
/// Reads remaining still-installed applications from Uninstall hives so leftover
/// folders/keys shared with another installed app or parent publisher folder are
/// flagged `is_shared = true` and deselected instead of causing collateral damage.
fn apply_collision_guards(
    findings: &mut [LeftoverItem],
    target_app_name: &str,
    publisher: &str,
    target_install_location: &str,
) {
    let target_name_low = target_app_name.trim().to_lowercase();
    let target_loc_low = target_install_location
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .to_lowercase();

    let self_dir_low = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().to_lowercase()))
        .unwrap_or_default();

    let mut other_locations: Vec<String> = Vec::new();
    let mut other_names: Vec<String> = Vec::new();
    let mut same_pub_count = 0usize;
    let pub_low = publisher.trim().to_lowercase();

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
                if let Ok(ak) = root.open_subkey_with_flags(&key_name, *flags) {
                    let disp: String = ak.get_value("DisplayName").unwrap_or_default();
                    let disp_low = disp.trim().to_lowercase();
                    if disp_low.is_empty() || disp_low == target_name_low {
                        continue;
                    }
                    let loc: String = ak.get_value("InstallLocation").unwrap_or_default();
                    let loc_low = loc
                        .trim()
                        .trim_matches('"')
                        .trim_end_matches(['\\', '/'])
                        .to_lowercase();
                    if !loc_low.is_empty() && loc_low != target_loc_low {
                        other_locations.push(loc_low);
                    }
                    if disp_low.len() >= 4 {
                        other_names.push(disp_low);
                    }
                    let other_pub: String = ak.get_value("Publisher").unwrap_or_default();
                    if !pub_low.is_empty()
                        && pub_low != "unknown publisher"
                        && other_pub.trim().to_lowercase() == pub_low
                    {
                        same_pub_count += 1;
                    }
                }
            }
        }
    }

    let pub_variants_low: Vec<String> = clean_publisher_variants(publisher)
        .into_iter()
        .map(|s| s.to_lowercase())
        .collect();

    for item in findings.iter_mut() {
        let p_low = item.path.to_lowercase();

        // 1. Protect Syntax Uninstaller directory itself
        if !self_dir_low.is_empty() && p_low.starts_with(&self_dir_low) {
            item.is_shared = true;
            item.eligible_for_deletion = false;
            item.selected = false;
            item.confidence = 0.0;
            item.reason = "Protected: belongs to Syntax Uninstaller itself".into();
            continue;
        }

        // 2. Check if path matches another still-installed app's InstallLocation
        let leaf = p_low.rsplit('\\').next().unwrap_or("").trim().to_string();
        let used_by_other_loc = (item.item_type == "Folder" || item.item_type == "File")
            && other_locations
                .iter()
                .any(|ol| p_low == *ol || ol.starts_with(&format!("{}\\", p_low)));

        if used_by_other_loc {
            item.is_shared = true;
            item.selected = false;
            item.confidence = item.confidence.min(0.40);
            item.reason = format!("{} (Shared with another installed program)", item.reason);
            continue;
        }

        // 3. ItemNameEqualsCompanyName: e.g. uninstalling "Adobe AIR" should not wipe shared "Adobe" folder
        let is_company_root = !pub_low.is_empty()
            && target_name_low != pub_low
            && pub_variants_low.iter().any(|pv| leaf == *pv)
            && same_pub_count > 0;
        if is_company_root {
            item.is_shared = true;
            item.selected = false;
            item.confidence = item.confidence.min(0.45);
            item.reason = format!(
                "{} (Shared vendor folder used by other {} apps)",
                item.reason, publisher
            );
            continue;
        }

        // 4. TestForSimilarNames: leaf matches another installed app (when target name is shorter/ambiguous)
        if leaf.len() >= 4
            && leaf != target_name_low
            && other_names
                .iter()
                .any(|on| *on == leaf && !target_name_low.contains(on))
        {
            item.is_shared = true;
            item.selected = false;
            item.confidence = item.confidence.min(0.50);
            item.reason = format!(
                "{} (Name matches another installed application)",
                item.reason
            );
        }
    }
}

/// Tokenizer that derives clean, stopword-filtered product identifiers (with publisher-trimming)
fn derive_search_tokens(app_name: &str, publisher: &str, install_location: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut seen = HashSet::new();

    let mut add_token = |t: String, allow_short: bool| {
        let clean = t
            .trim()
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_' && c != ' ')
            .trim()
            .to_string();
        let min_len = if allow_short { 2 } else { 3 };
        if clean.len() >= min_len && !is_stopword(&clean) {
            let lower = clean.to_lowercase();
            if seen.insert(lower) {
                tokens.push(clean);
            }
        }
    };

    let base_name = app_name
        .replace("(x86)", "")
        .replace("(x64)", "")
        .replace("(64-bit)", "")
        .replace("(32-bit)", "");

    // 1. Full cleaned name (always included if >= 2 chars and not a stopword)
    add_token(base_name.trim().to_string(), true);

    // 1.5 Publisher-trimmed product name (e.g. "Adobe Acrobat" -> "Acrobat")
    let pub_trim = publisher.trim();
    if pub_trim.len() >= 4 {
        for pv in clean_publisher_variants(pub_trim) {
            if pv.chars().count() >= 4 {
                let pv_chars: Vec<char> = pv.chars().collect();
                let base_chars: Vec<char> = base_name.chars().collect();
                if base_chars.len() > pv_chars.len()
                    && base_chars[..pv_chars.len()]
                        .iter()
                        .zip(&pv_chars)
                        .all(|(a, b)| a.to_lowercase().eq(b.to_lowercase()))
                {
                    let stripped: String = base_chars[pv_chars.len()..].iter().collect();
                    let stripped = stripped.trim();
                    if stripped.chars().count() >= 3 {
                        add_token(stripped.to_string(), false);
                    }
                }
            }
        }
    }

    // 2. Tokenize words, stripping version strings and generic noise words
    for word in base_name.split_whitespace() {
        let is_version = word.chars().any(|c| c.is_ascii_digit()) && word.contains('.');
        if !is_version && word.len() >= 3 && !is_stopword(word) {
            add_token(word.to_string(), false);
        }
    }

    // 3. Name without spaces
    let nospace = base_name.replace(' ', "");
    if nospace.len() >= 3 {
        add_token(nospace, false);
    }

    // 4. Install folder name if available
    if !install_location.trim().is_empty() {
        if let Some(folder_name) = Path::new(install_location.trim().trim_matches('"')).file_name()
        {
            let fn_str = folder_name.to_string_lossy().to_string();
            if !is_stopword(&fn_str) {
                add_token(fn_str, false);
            }
        }
    }

    tokens
}

fn normalize_win_path(path: &Path) -> String {
    path.to_string_lossy()
        .to_lowercase()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_string()
}

/// Defensive safety barrier: prevents critical Windows system and user profile roots from ever being deleted
pub fn is_safe_to_touch(path: &Path) -> bool {
    let norm = normalize_win_path(path);
    if norm.is_empty() || norm.len() <= 2 {
        // Drive letters like "c:" or empty
        return false;
    }

    let sys_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .to_lowercase();
    let windir = std::env::var("WINDIR")
        .unwrap_or_else(|_| format!(r"{}\Windows", sys_drive))
        .to_lowercase()
        .trim_end_matches('\\')
        .to_string();

    let mut forbidden_exact = vec![
        sys_drive.clone(),
        windir.clone(),
        format!(r"{}\system32", windir),
        format!(r"{}\syswow64", windir),
        format!(r"{}\winsxs", windir),
        format!(r"{}\prefetch", windir),
        format!(r"{}\temp", windir),
        format!(r"{}\users", sys_drive),
        format!(r"{}\program files", sys_drive),
        format!(r"{}\program files (x86)", sys_drive),
        format!(r"{}\programdata", sys_drive),
    ];

    for env_key in [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "PUBLIC",
    ] {
        if let Ok(val) = std::env::var(env_key) {
            let n = val.to_lowercase().trim_end_matches('\\').to_string();
            if !n.is_empty() {
                forbidden_exact.push(n);
            }
        }
    }

    if let Ok(appdata) = std::env::var("APPDATA") {
        let a = appdata.to_lowercase().trim_end_matches('\\').to_string();
        forbidden_exact.push(format!(r"{}\microsoft", a));
        forbidden_exact.push(format!(r"{}\microsoft\windows", a));
        forbidden_exact.push(format!(r"{}\microsoft\windows\start menu", a));
        forbidden_exact.push(format!(r"{}\microsoft\windows\start menu\programs", a));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let lp = PathBuf::from(&local);
        let l = local.to_lowercase().trim_end_matches('\\').to_string();
        forbidden_exact.push(format!(r"{}\programs", l));
        forbidden_exact.push(format!(r"{}\packages", l));
        forbidden_exact.push(format!(r"{}\microsoft", l));
        forbidden_exact.push(format!(r"{}\crashdumps", l));
        if let Some(ll) = lp.parent().map(|p| p.join("LocalLow")) {
            forbidden_exact.push(
                ll.to_string_lossy()
                    .to_lowercase()
                    .trim_end_matches('\\')
                    .to_string(),
            );
        }
    }
    if let Ok(progdata) = std::env::var("ProgramData") {
        let p = progdata.to_lowercase().trim_end_matches('\\').to_string();
        forbidden_exact.push(format!(r"{}\microsoft", p));
        forbidden_exact.push(format!(r"{}\microsoft\windows\start menu\programs", p));
    }
    if let Ok(user) = std::env::var("USERPROFILE") {
        let u = user.to_lowercase().trim_end_matches('\\').to_string();
        for sub in [
            "desktop",
            "documents",
            "downloads",
            "pictures",
            "videos",
            "music",
        ] {
            forbidden_exact.push(format!(r"{}\{}", u, sub));
        }
    }
    if let Ok(pub_dir) = std::env::var("PUBLIC") {
        let p = pub_dir.to_lowercase().trim_end_matches('\\').to_string();
        forbidden_exact.push(format!(r"{}\desktop", p));
    }

    if forbidden_exact.iter().any(|f| norm == *f) {
        return false;
    }

    let forbidden_prefixes = [
        format!(r"{}\system32", windir),
        format!(r"{}\syswow64", windir),
        format!(r"{}\winsxs", windir),
        format!(r"{}\servicing", windir),
        format!(r"{}\program files\windowsapps", sys_drive),
        format!(r"{}\program files\common files", sys_drive),
        format!(r"{}\program files (x86)\common files", sys_drive),
        format!(r"{}\programdata\microsoft", sys_drive),
    ];

    for f in &forbidden_prefixes {
        // Allow deleting inside Start Menu\Programs\<App>, which is under ProgramData\Microsoft
        if f.ends_with("programdata\\microsoft")
            && norm.contains(r"\microsoft\windows\start menu\programs\")
        {
            continue;
        }
        if norm == *f || norm.starts_with(&format!(r"{}\", f)) {
            return false;
        }
    }

    true
}

fn dir_size(path: &Path) -> u64 {
    if path.is_file() {
        return path.metadata().map(|m| m.len()).unwrap_or(0);
    }

    let mut total = 0u64;
    for entry in walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            total += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}

/// Force-deletes a single file: unlocks processes, clears attributes, deletes immediately,
/// or schedules for kernel-level deletion on reboot using Win32 MoveFileExW.
fn force_delete_file_or_schedule(path: &Path) -> Result<bool, String> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
    }

    if fs::remove_file(path).is_ok() {
        return Ok(false);
    }

    // Maximum Deep Clean: kill any non-critical process holding an open lock on this file
    if let Some(p_str) = path.to_str() {
        if unlocker::kill_locking_processes(p_str) > 0 && fs::remove_file(path).is_ok() {
            return Ok(false);
        }
    }

    let res = unsafe { MoveFileExW(wide.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
    if res != 0 {
        Ok(true) // scheduled for reboot
    } else {
        Err(format!(
            "Could not remove or schedule file '{}'",
            path.display()
        ))
    }
}

/// Force-deletes a directory: strips read-only attributes, tries immediate recursive removal,
/// kills locking processes via Restart Manager on failure, and schedules any kernel-locked
/// files/folders for reboot via MoveFileExW.
fn force_delete_folder_or_schedule(dir: &Path) -> Result<bool, String> {
    use std::os::windows::ffi::OsStrExt;

    unlocker::clear_readonly_recursive(dir);
    if fs::remove_dir_all(dir).is_ok() {
        return Ok(false);
    }

    if let Some(d_str) = dir.to_str() {
        unlocker::kill_locking_processes(d_str);
        unlocker::clear_readonly_recursive(dir);
        if fs::remove_dir_all(dir).is_ok() {
            return Ok(false);
        }
    }

    let mut scheduled_reboot = false;
    for entry in walkdir::WalkDir::new(dir)
        .contents_first(true)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let p = entry.path();
        let wide: Vec<u16> = p
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        }

        if p.is_file() {
            if fs::remove_file(p).is_err() {
                if unsafe {
                    MoveFileExW(wide.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT)
                } != 0
                {
                    scheduled_reboot = true;
                }
            }
        } else if p.is_dir() && fs::remove_dir(p).is_err() {
            if unsafe { MoveFileExW(wide.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT) }
                != 0
            {
                scheduled_reboot = true;
            }
        }
    }

    if dir.exists() {
        let dir_wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            SetFileAttributesW(dir_wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
            if fs::remove_dir_all(dir).is_err()
                && MoveFileExW(
                    dir_wide.as_ptr(),
                    std::ptr::null(),
                    MOVEFILE_DELAY_UNTIL_REBOOT,
                ) != 0
            {
                scheduled_reboot = true;
            }
        }
    }

    Ok(scheduled_reboot)
}

fn delete_orphaned_service(reg_path: &str) -> Result<(), String> {
    let svc_name = reg_path
        .rsplit('\\')
        .next()
        .ok_or_else(|| "Invalid service path".to_string())?;

    let mut stop_cmd = winproc::hidden("sc");
    stop_cmd.args(["stop", svc_name]);
    let _ = winproc::run_with_timeout(stop_cmd, std::time::Duration::from_secs(10));

    let mut del_cmd = winproc::hidden("sc");
    del_cmd.args(["delete", svc_name]);
    let out = winproc::run_with_timeout(del_cmd, std::time::Duration::from_secs(15));

    let sc_ok = out.map(|o| o.status.success()).unwrap_or(false);
    let reg_ok = delete_registry_key_by_path(reg_path).is_ok();

    if sc_ok || reg_ok {
        cache::invalidate("services:");
        Ok(())
    } else {
        Err(format!(
            "Failed to stop/remove service '{}' (Administrator privileges required)",
            svc_name
        ))
    }
}

pub fn remove_leftovers_safely(items: &[LeftoverItem]) -> (usize, u64, Vec<String>) {
    let mut deleted_count = 0;
    let mut freed_bytes = 0u64;
    let mut errors = Vec::new();
    let mut reboot_count = 0usize;

    for item in items {
        if !item.selected || !item.eligible_for_deletion {
            continue;
        }

        match item.item_type.as_str() {
            "Folder" => {
                let p = Path::new(&item.path);
                if p.exists() && is_safe_to_touch(p) {
                    match force_delete_folder_or_schedule(p) {
                        Ok(scheduled) => {
                            deleted_count += 1;
                            freed_bytes += item.size_bytes;
                            if scheduled {
                                reboot_count += 1;
                            }
                        }
                        Err(e) => errors.push(format!("Folder '{}': {}", item.path, e)),
                    }
                }
            }
            "File" => {
                let p = Path::new(&item.path);
                if p.exists() && is_safe_to_touch(p) {
                    match force_delete_file_or_schedule(p) {
                        Ok(scheduled) => {
                            deleted_count += 1;
                            freed_bytes += item.size_bytes;
                            if scheduled {
                                reboot_count += 1;
                            }
                        }
                        Err(e) => errors.push(format!("File '{}': {}", item.path, e)),
                    }
                }
            }
            "Service" => {
                if let Err(e) = delete_orphaned_service(&item.path) {
                    errors.push(e);
                } else {
                    deleted_count += 1;
                }
            }
            "RegistryKey" => {
                if let Err(e) = delete_registry_key_by_path(&item.path) {
                    errors.push(format!("Registry Key '{}': {}", item.path, e));
                } else {
                    deleted_count += 1;
                }
            }
            "RegistryValue" => {
                if let Err(e) = delete_registry_value_by_path(&item.path) {
                    errors.push(format!("Registry Value '{}': {}", item.path, e));
                } else {
                    deleted_count += 1;
                }
            }
            _ => {}
        }
    }

    if reboot_count > 0 {
        errors.push(format!(
            "{} locked item(s) scheduled for automatic deletion on next Windows reboot.",
            reboot_count
        ));
    }

    cache::invalidate("space:");
    (deleted_count, freed_bytes, errors)
}

/// `Sift4.SimplestDistance`:
/// Super-fast character-level edit distance with bounded lookahead (`max_offset`),
/// safe for Unicode strings (`Vec<char>`).
pub fn sift4_simplest_distance(s1: &str, s2: &str, max_offset: usize) -> usize {
    let c1_chars: Vec<char> = s1.chars().collect();
    let c2_chars: Vec<char> = s2.chars().collect();
    let l1 = c1_chars.len();
    let l2 = c2_chars.len();

    if l1 == 0 {
        return l2;
    }
    if l2 == 0 {
        return l1;
    }

    let mut c1 = 0usize;
    let mut c2 = 0usize;
    let mut lcss = 0usize;
    let mut local_cs = 0usize;

    while c1 < l1 && c2 < l2 {
        if c1_chars[c1] == c2_chars[c2] {
            local_cs += 1;
        } else {
            lcss += local_cs;
            local_cs = 0;
            if c1 != c2 {
                let m = c1.min(c2);
                c1 = m;
                c2 = m;
            }
            for i in 0..max_offset {
                if c1 + i >= l1 && c2 + i >= l2 {
                    break;
                }
                if c1 + i < l1 && c1_chars[c1 + i] == c2_chars[c2] {
                    c1 = (c1 + i).saturating_sub(1);
                    if c2 > 0 {
                        c2 -= 1;
                    } else {
                        c1 += 1;
                    }
                    break;
                }
                if c2 + i < l2 && c1_chars[c1] == c2_chars[c2 + i] {
                    c2 = (c2 + i).saturating_sub(1);
                    if c1 > 0 {
                        c1 -= 1;
                    } else {
                        c2 += 1;
                    }
                    break;
                }
            }
        }
        c1 += 1;
        c2 += 1;
    }

    lcss += local_cs;
    l1.max(l2).saturating_sub(lcss)
}

/// Numeric additive confidence score mapped onto `0.0..=1.0`
pub fn confidence_to_unit(raw_score: i32) -> f32 {
    if raw_score < 0 {
        (0.35 + (raw_score.max(-8) as f32 * 0.04)).clamp(0.05, 0.35)
    } else if raw_score < 2 {
        0.55 + (raw_score as f32 * 0.10)
    } else if raw_score < 5 {
        0.78 + ((raw_score - 2) as f32 * 0.05)
    } else {
        (0.93 + ((raw_score - 5).min(7) as f32 * 0.01)).clamp(0.93, 1.0)
    }
}

fn collect_app_executables(install_location: &str) -> Vec<String> {
    let trimmed = install_location.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Vec::new();
    }
    let dir = Path::new(trimmed);
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(dir)
        .max_depth(2)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            if let Some(ext) = entry.path().extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("exe") {
                    out.push(entry.path().to_string_lossy().to_string());
                    if out.len() >= 25 {
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Standalone scanner finding orphaned directories under
/// `Program Files` and `Program Files (x86)` not owned by any currently installed application,
/// rated with additive confidence weights (`IsEmptyFolder +4`, `ExecutablesArePresent -4`,
/// `ProgramNameIsStillUsed -4`, `PublisherIsStillUsed -4`, `FolderHasNoSubdirectories +2`).
pub fn scan_program_files_orphans() -> Vec<LeftoverItem> {
    let apps = crate::modules::applications::get_installed_apps();
    let other_locations: Vec<String> = apps
        .iter()
        .filter_map(|a| {
            let loc = a
                .install_location
                .trim()
                .trim_matches('"')
                .trim_end_matches(['\\', '/'])
                .to_lowercase();
            if loc.len() >= 4 {
                Some(loc)
            } else {
                None
            }
        })
        .collect();
    let other_names: Vec<String> = apps
        .iter()
        .map(|a| a.name.trim().to_lowercase())
        .filter(|s| s.len() >= 4)
        .collect();
    let other_publishers: Vec<String> = apps
        .iter()
        .flat_map(|a| clean_publisher_variants(&a.publisher))
        .map(|s| s.to_lowercase())
        .filter(|s| s.len() >= 4)
        .collect();

    let protected_pf_names = [
        "common files",
        "windows nt",
        "windows defender",
        "windowsaps",
        "windowsapps",
        "windows mail",
        "windows media player",
        "windows multimedia platform",
        "windows photo viewer",
        "windows portable devices",
        "windows security",
        "internet explorer",
        "msbuild",
        "reference assemblies",
        "uninstall information",
        "installshield installation information",
        "modifiablewindowsapps",
        "dotnet",
        "microsoft.net",
        "microsoft",
    ];

    let mut results = Vec::new();
    let mut seen = HashSet::new();

    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        let Ok(root_str) = std::env::var(env_key) else {
            continue;
        };
        let root = PathBuf::from(&root_str);
        if !root.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };

        for entry in entries.filter_map(|e| e.ok()) {
            let sub_dir = entry.path();
            if !sub_dir.is_dir() || !is_safe_to_touch(&sub_dir) {
                continue;
            }
            let dir_name = sub_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            let dir_name_low = dir_name.to_lowercase();
            if dir_name_low.is_empty()
                || protected_pf_names.contains(&dir_name_low.as_str())
                || dir_name_low.starts_with("windows")
            {
                continue;
            }

            let full_low = normalize_win_path(&sub_dir);
            if other_locations
                .iter()
                .any(|loc| *loc == full_low || loc.starts_with(&format!("{}\\", full_low)))
            {
                continue;
            }
            if !seen.insert(full_low.clone()) {
                continue;
            }

            // Inspect folder contents cleanly (bounded walk)
            let mut file_count = 0usize;
            let mut has_exe = false;
            let mut has_subdirs = false;
            let mut total_bytes = 0u64;

            for child in walkdir::WalkDir::new(&sub_dir)
                .max_depth(3)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                if child.path() == sub_dir {
                    continue;
                }
                if child.file_type().is_dir() {
                    has_subdirs = true;
                } else if child.file_type().is_file() {
                    file_count += 1;
                    total_bytes += child.metadata().map(|m| m.len()).unwrap_or(0);
                    if let Some(ext) = child.path().extension().and_then(|e| e.to_str()) {
                        if matches!(
                            ext.to_lowercase().as_str(),
                            "exe" | "msi" | "bat" | "cmd" | "ps1"
                        ) {
                            has_exe = true;
                        }
                    }
                }
                if file_count >= 150 {
                    break;
                }
            }

            // Skip populated executable dirs when another installed app already shares its name/publisher
            let name_used = other_names
                .iter()
                .any(|n| dir_name_low.contains(n) || n.contains(&dir_name_low));
            let pub_used = other_publishers
                .iter()
                .any(|p| dir_name_low == *p || dir_name_low.contains(p));

            // Additive confidence scoring
            let mut raw_score = if file_count == 0 {
                4 // IsEmptyFolder
            } else if has_exe {
                -4 // ExecutablesArePresent
            } else {
                0 // FilesArePresent
            };
            if file_count > 50 {
                raw_score -= 2; // ManyFilesArePresent
            }
            if !has_subdirs {
                raw_score += 2; // FolderHasNoSubdirectories
            }
            if name_used {
                raw_score -= 4; // ProgramNameIsStillUsed
            }
            if pub_used {
                raw_score -= 4; // PublisherIsStillUsed
            }

            let confidence = confidence_to_unit(raw_score);
            let is_shared = name_used || pub_used || has_exe;
            let reason = if file_count == 0 {
                "Orphaned empty Program Files directory (high confidence safe removal)".to_string()
            } else if is_shared {
                "Unreferenced Program Files folder (contains executables or matches an installed vendor/name — review before deleting)".to_string()
            } else {
                "Orphaned Program Files data/residual directory with no matching installed app"
                    .to_string()
            };

            results.push(LeftoverItem {
                id: uuid::Uuid::new_v4().to_string(),
                path: sub_dir.to_string_lossy().to_string(),
                item_type: "Folder".into(),
                scan_level: if raw_score >= 2 {
                    "Moderate".into()
                } else {
                    "Advanced".into()
                },
                confidence,
                size_bytes: total_bytes,
                reason,
                is_shared,
                eligible_for_deletion: true,
                selected: raw_score >= 2 && !is_shared,
            });
        }
    }

    results.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    results
}

fn delete_registry_key_by_path(path: &str) -> Result<(), String> {
    let (hive_predef, subkey, extra_flags) = parse_hive_path(path)?;
    let last_slash = subkey
        .rfind('\\')
        .ok_or_else(|| "Invalid registry path".to_string())?;
    let parent_path = &subkey[..last_slash];
    let key_to_delete = &subkey[last_slash + 1..];

    let parent_key = RegKey::predef(hive_predef)
        .open_subkey_with_flags(parent_path, KEY_WRITE | extra_flags)
        .map_err(|e| format!("Cannot open parent key '{}': {}", parent_path, e))?;

    parent_key
        .delete_subkey_all(key_to_delete)
        .map_err(|e| format!("Failed to delete subkey '{}': {}", key_to_delete, e))
}

fn delete_registry_value_by_path(path: &str) -> Result<(), String> {
    let (hive_predef, subkey, extra_flags) = parse_hive_path(path)?;
    let last_slash = subkey
        .rfind('\\')
        .ok_or_else(|| "Invalid registry path".to_string())?;
    let parent_path = &subkey[..last_slash];
    let value_name = &subkey[last_slash + 1..];

    let parent_key = RegKey::predef(hive_predef)
        .open_subkey_with_flags(parent_path, KEY_SET_VALUE | extra_flags)
        .map_err(|e| format!("Cannot open parent key '{}': {}", parent_path, e))?;

    parent_key
        .delete_value(value_name)
        .map_err(|e| format!("Failed to delete value '{}': {}", value_name, e))
}

fn parse_hive_path(path: &str) -> Result<(winreg::HKEY, String, u32), String> {
    if let Some(rest) = path.strip_prefix(r"HKCU\") {
        Ok((HKEY_CURRENT_USER, rest.to_string(), 0))
    } else if let Some(rest) = path.strip_prefix(r"HKLM (32-bit)\") {
        Ok((HKEY_LOCAL_MACHINE, rest.to_string(), KEY_WOW64_32KEY))
    } else if let Some(rest) = path.strip_prefix(r"HKLM\SOFTWARE\WOW6432Node\") {
        Ok((
            HKEY_LOCAL_MACHINE,
            format!(r"SOFTWARE\WOW6432Node\{}", rest),
            KEY_WOW64_32KEY,
        ))
    } else if let Some(rest) = path.strip_prefix(r"HKLM\") {
        Ok((HKEY_LOCAL_MACHINE, rest.to_string(), KEY_WOW64_64KEY))
    } else if let Some(rest) = path.strip_prefix(r"HKCR\") {
        Ok((HKEY_CLASSES_ROOT, rest.to_string(), 0))
    } else {
        Err(format!("Unsupported hive in path '{}'", path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sift4_distance() {
        assert_eq!(sift4_simplest_distance("notepad++", "notepad++", 1), 0);
        assert!(sift4_simplest_distance("vscode", "vs code", 2) <= 2);
        assert_eq!(sift4_simplest_distance("", "abc", 1), 3);
    }

    #[test]
    fn test_confidence_scale() {
        assert!(confidence_to_unit(-6) < 0.30);
        assert!(confidence_to_unit(4) >= 0.85);
        assert!((confidence_to_unit(12) - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_safety_guard() {
        assert!(!is_safe_to_touch(Path::new(r"C:\Windows\System32")));
        assert!(!is_safe_to_touch(Path::new(r"C:\Program Files")));
        assert!(is_safe_to_touch(Path::new(
            r"C:\Program Files\MyCustomDeletedApp"
        )));
    }

    #[test]
    fn test_remove_leftovers_safely_deletes_temp_files_and_folders() {
        let base =
            std::env::temp_dir().join(format!("syntax_leftover_test_{}", std::process::id()));
        let sub = base.join("nested");
        fs::create_dir_all(&sub).expect("create test leftover folder");
        let nested_file = sub.join("cache.dat");
        fs::write(&nested_file, b"leftover-data-12345").expect("write test cache file");
        let standalone_file =
            std::env::temp_dir().join(format!("syntax_single_{}.log", std::process::id()));
        fs::write(&standalone_file, b"log-data").expect("write test log file");

        let items = vec![
            LeftoverItem {
                id: "t1".into(),
                path: base.to_string_lossy().to_string(),
                item_type: "Folder".into(),
                scan_level: "Safe".into(),
                confidence: 1.0,
                size_bytes: 19,
                reason: "Test leftover folder".into(),
                is_shared: false,
                eligible_for_deletion: true,
                selected: true,
            },
            LeftoverItem {
                id: "t2".into(),
                path: standalone_file.to_string_lossy().to_string(),
                item_type: "File".into(),
                scan_level: "Safe".into(),
                confidence: 1.0,
                size_bytes: 8,
                reason: "Test leftover file".into(),
                is_shared: false,
                eligible_for_deletion: true,
                selected: true,
            },
        ];

        let (deleted_count, freed_bytes, errors) = remove_leftovers_safely(&items);
        assert_eq!(
            deleted_count, 2,
            "Expected both folder and file deleted, errors: {:?}",
            errors
        );
        assert_eq!(freed_bytes, 27);
        assert!(
            !base.exists(),
            "Leftover directory must be deleted from disk"
        );
        assert!(
            !standalone_file.exists(),
            "Leftover file must be deleted from disk"
        );
    }
}
