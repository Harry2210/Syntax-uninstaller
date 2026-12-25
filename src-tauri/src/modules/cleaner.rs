use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::modules::{cache, leftover_scanner, unlocker, winproc};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanCategory {
    pub id: String,
    pub name: String,
    pub description: String,
    pub target_paths: Vec<String>,
    pub file_count: usize,
    pub total_size_bytes: u64,
    pub selected: bool,
}

/// Describes one independent cleanup category before it is scanned.
struct ScanSpec {
    id: String,
    name: String,
    description: String,
    paths: Vec<PathBuf>,
    max_files: usize,
    selected: bool,
}

impl ScanSpec {
    fn single(
        id: &str,
        name: &str,
        description: &str,
        path: PathBuf,
        max_files: usize,
        selected: bool,
    ) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            description: description.to_string(),
            paths: vec![path],
            max_files,
            selected,
        }
    }

    fn multi(
        id: &str,
        name: &str,
        description: &str,
        paths: Vec<PathBuf>,
        max_files: usize,
        selected: bool,
    ) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            description: description.to_string(),
            paths,
            max_files,
            selected,
        }
    }
}

fn scan_specs_parallel(specs: Vec<ScanSpec>) -> Vec<CleanCategory> {
    if specs.is_empty() {
        return Vec::new();
    }

    let slot_count = specs.len();
    let slots: Mutex<Vec<Option<CleanCategory>>> =
        Mutex::new((0..slot_count).map(|_| None).collect());

    std::thread::scope(|scope| {
        for (index, spec) in specs.into_iter().enumerate() {
            let slots = &slots;
            scope.spawn(move || {
                let mut total_count = 0usize;
                let mut total_size = 0u64;
                let mut paths = Vec::new();

                for p in &spec.paths {
                    let remaining = spec.max_files.saturating_sub(paths.len());
                    let (c, s, mut found) = scan_directory_files(p, remaining);
                    total_count += c;
                    total_size += s;
                    paths.append(&mut found);
                }

                let category = CleanCategory {
                    id: spec.id,
                    name: spec.name,
                    description: spec.description,
                    target_paths: paths,
                    file_count: total_count,
                    total_size_bytes: total_size,
                    selected: spec.selected,
                };
                if let Ok(mut guard) = slots.lock() {
                    guard[index] = Some(category);
                }
            });
        }
    });

    slots
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .into_iter()
        .flatten()
        .collect()
}

pub fn scan_junk_categories() -> Vec<CleanCategory> {
    let mut specs = Vec::new();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());

    // 1. User Temp
    if let Ok(temp) = std::env::var("TEMP") {
        specs.push(ScanSpec::single(
            "user_temp",
            "User Temporary Files",
            "Temporary application scratch data, installers, and transient caches",
            PathBuf::from(temp),
            3000,
            true,
        ));
    }

    // 2. Windows Temp
    let win_temp = PathBuf::from(&windir).join("Temp");
    if win_temp.exists() {
        specs.push(ScanSpec::single(
            "win_temp",
            "System Temporary Files",
            "Operating system installers, updates, and system-level scratch files",
            win_temp,
            1500,
            true,
        ));
    }

    // 3. Application Crash Dumps
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let local_p = PathBuf::from(&local);
        let dumps = local_p.join("CrashDumps");
        if dumps.exists() {
            specs.push(ScanSpec::single(
                "crash_dumps",
                "Application Crash Dumps",
                "Memory core dumps (.dmp) left behind by crashed processes",
                dumps,
                500,
                true,
            ));
        }

        // 4. Windows Error Reporting (WER)
        let wer = local_p.join(r"Microsoft\Windows\WER\ReportArchive");
        if wer.exists() {
            specs.push(ScanSpec::single(
                "wer_reports",
                "Windows Error Reports",
                "Archived telemetry, fault queues, and diagnostic crash logs",
                wer,
                500,
                true,
            ));
        }

        // 5. DirectX & GPU Shader Caches
        let shader_dirs: Vec<PathBuf> = [
            local_p.join("D3DSCache"),
            local_p.join(r"NVIDIA\DXCache"),
            local_p.join(r"AMD\DxCache"),
        ]
        .into_iter()
        .filter(|p| p.exists())
        .collect();
        if !shader_dirs.is_empty() {
            specs.push(ScanSpec::multi(
                "gpu_shader_cache",
                "DirectX & GPU Shader Cache",
                "Compiled Direct3D / GPU shader cache files (rebuilt automatically when needed)",
                shader_dirs,
                1500,
                false,
            ));
        }
    }

    // 6. Windows Update Delivery Optimization Cache
    let deliv_opt = PathBuf::from(&windir).join(r"SoftwareDistribution\Download");
    if deliv_opt.exists() {
        specs.push(ScanSpec::single(
            "win_update_cache",
            "Windows Update Download Cache",
            "Downloaded cumulative update packages and staged installation files",
            deliv_opt,
            1500,
            true,
        ));
    }

    // 7. Windows Prefetch Cache
    let prefetch = PathBuf::from(&windir).join("Prefetch");
    if prefetch.exists() {
        specs.push(ScanSpec::single(
            "win_prefetch",
            "Windows Prefetch Cache",
            "Old application prefetch traces and stale execution metadata",
            prefetch,
            1000,
            false,
        ));
    }

    // 8. Windows CBS & Setup Logs
    let cbs_logs = PathBuf::from(&windir).join(r"Logs\CBS");
    if cbs_logs.exists() {
        specs.push(ScanSpec::single(
            "win_cbs_logs",
            "Windows Servicing Logs",
            "Verbose component-based servicing diagnostic log archives",
            cbs_logs,
            400,
            false,
        ));
    }

    scan_specs_parallel(specs)
}

pub fn scan_windows_traces() -> Vec<CleanCategory> {
    let mut specs = Vec::new();

    if let Ok(appdata) = std::env::var("APPDATA") {
        let appdata_p = PathBuf::from(&appdata);

        // 1. Recent Document History
        let recent = appdata_p.join(r"Microsoft\Windows\Recent");
        if recent.exists() {
            specs.push(ScanSpec::single(
                "win_recent",
                "Recent Document History",
                "Shortcuts and jumps to recently opened files, folders, and documents",
                recent,
                300,
                true,
            ));
        }

        // 2. Explorer Jump Lists
        let auto_dest = appdata_p.join(r"Microsoft\Windows\Recent\AutomaticDestinations");
        let custom_dest = appdata_p.join(r"Microsoft\Windows\Recent\CustomDestinations");
        let jump_dirs: Vec<PathBuf> = [auto_dest, custom_dest]
            .into_iter()
            .filter(|p| p.exists())
            .collect();
        if !jump_dirs.is_empty() {
            specs.push(ScanSpec::multi(
                "win_jumplists",
                "Taskbar Jump Lists History",
                "Pinned and recent taskbar application jump list history databases",
                jump_dirs,
                200,
                true,
            ));
        }
    }

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let local_p = PathBuf::from(&local);

        // 3. Thumbnail Cache
        let explorer = local_p.join(r"Microsoft\Windows\Explorer");
        if explorer.exists() {
            specs.push(ScanSpec::single(
                "win_thumbs",
                "Explorer Thumbnail Cache",
                "Cached preview thumbnails (thumbcache_*.db) for images and videos",
                explorer,
                150,
                false,
            ));
        }

        // 4. Windows Font Cache
        let font_cache = local_p.join("FontCache");
        if font_cache.exists() {
            specs.push(ScanSpec::single(
                "win_font_cache",
                "DirectWrite Font Cache",
                "Cached glyph metrics and font rendering data",
                font_cache,
                80,
                false,
            ));
        }
    }

    scan_specs_parallel(specs)
}

fn collect_chromium_cache_dirs(user_data_root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if !user_data_root.is_dir() {
        return dirs;
    }
    if let Ok(entries) = fs::read_dir(user_data_root) {
        for entry in entries.filter_map(|e| e.ok()) {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name == "Default" || name.starts_with("Profile ") {
                for sub in [r"Cache\Cache_Data", "Code Cache", "GPUCache"] {
                    let candidate = p.join(sub);
                    if candidate.exists() {
                        dirs.push(candidate);
                    }
                }
            }
        }
    }
    dirs
}

pub fn scan_browser_traces() -> Vec<CleanCategory> {
    let mut specs = Vec::new();

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let local_path = PathBuf::from(&local);

        let browsers = [
            (
                "chrome_cache",
                "Google Chrome Cache",
                "Cached website assets, code caches, and GPU caches across Chrome profiles",
                r"Google\Chrome\User Data",
            ),
            (
                "edge_cache",
                "Microsoft Edge Cache",
                "Cached web resources and temporary internet files across Edge profiles",
                r"Microsoft\Edge\User Data",
            ),
            (
                "brave_cache",
                "Brave Browser Cache",
                "Temporary web cache files across Brave profiles",
                r"BraveSoftware\Brave-Browser\User Data",
            ),
            (
                "vivaldi_cache",
                "Vivaldi Browser Cache",
                "Cached web assets across Vivaldi profiles",
                r"Vivaldi\User Data",
            ),
        ];

        for (id, name, description, relative) in browsers {
            let cache_dirs = collect_chromium_cache_dirs(&local_path.join(relative));
            if !cache_dirs.is_empty() {
                specs.push(ScanSpec::multi(
                    id,
                    name,
                    description,
                    cache_dirs,
                    500,
                    true,
                ));
            }
        }

        // Opera Stable
        let opera_cache = local_path.join(r"Opera Software\Opera Stable\Cache\Cache_Data");
        if opera_cache.exists() {
            specs.push(ScanSpec::single(
                "opera_cache",
                "Opera Browser Cache",
                "Cached web page assets and scripts from Opera",
                opera_cache,
                400,
                true,
            ));
        }

        // Firefox Cache2 across all profiles
        let ff_root = local_path.join(r"Mozilla\Firefox\Profiles");
        if ff_root.is_dir() {
            let mut ff_caches = Vec::new();
            if let Ok(entries) = fs::read_dir(&ff_root) {
                for entry in entries.filter_map(|e| e.ok()) {
                    let c2 = entry.path().join("cache2");
                    if c2.exists() {
                        ff_caches.push(c2);
                    }
                }
            }
            if !ff_caches.is_empty() {
                specs.push(ScanSpec::multi(
                    "firefox_cache",
                    "Mozilla Firefox Cache",
                    "Cached web pages, scripts, and media across Firefox profiles",
                    ff_caches,
                    500,
                    true,
                ));
            }
        }
    }

    scan_specs_parallel(specs)
}

pub fn scan_office_traces() -> Vec<CleanCategory> {
    let mut specs = Vec::new();

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let office_cache = PathBuf::from(&local).join(r"Microsoft\Office\16.0\OfficeFileCache");
        if office_cache.exists() {
            specs.push(ScanSpec::single(
                "office_cache",
                "Microsoft Office File Cache",
                "Cached synchronized Office 365 / Office 2021 documents and templates",
                office_cache,
                200,
                true,
            ));
        }
    }

    if let Ok(appdata) = std::env::var("APPDATA") {
        let office_recent = PathBuf::from(&appdata).join(r"Microsoft\Office\Recent");
        if office_recent.exists() {
            specs.push(ScanSpec::single(
                "office_recent",
                "Office Recent Files History",
                "Shortcuts to recently accessed Word, Excel, and PowerPoint files",
                office_recent,
                200,
                true,
            ));
        }
    }

    scan_specs_parallel(specs)
}

#[allow(clippy::permissions_set_readonly_false)]
pub fn clean_files(file_paths: &[String]) -> (usize, u64, Vec<String>) {
    let mut cleaned = 0;
    let mut bytes = 0;
    let mut errors = Vec::new();

    for p_str in file_paths {
        let p = Path::new(p_str);
        if !p.exists() {
            continue;
        }
        if !leftover_scanner::is_safe_to_touch(p) {
            errors.push(format!("Blocked protected system path '{}'", p_str));
            continue;
        }

        unlocker::clear_readonly_recursive(p);

        if p.is_file() {
            let size = p.metadata().map(|m| m.len()).unwrap_or(0);
            match fs::remove_file(p) {
                Ok(_) => {
                    cleaned += 1;
                    bytes += size;
                }
                Err(err) => {
                    errors.push(format!("Cannot remove '{}': {}", p_str, err));
                }
            }
        } else if p.is_dir() {
            // Walk contents first so partially-locked folders still purge unlocked files
            let mut dir_cleaned = 0usize;
            for entry in walkdir::WalkDir::new(p)
                .contents_first(true)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                let ep = entry.path();
                if ep.is_file() {
                    let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(ep).is_ok() {
                        dir_cleaned += 1;
                        bytes += sz;
                    }
                } else if ep.is_dir() {
                    let _ = fs::remove_dir(ep);
                }
            }
            if dir_cleaned > 0 || !p.exists() {
                cleaned += dir_cleaned.max(1);
            }
        }
    }

    cache::invalidate("space:");
    (cleaned, bytes, errors)
}

fn shred_single_file(p: &Path, safe_passes: u32) -> Result<u64, String> {
    let meta = p
        .metadata()
        .map_err(|e| format!("Metadata error for '{}': {}", p.display(), e))?;
    let size = meta.len();

    unlocker::clear_readonly_recursive(p);

    if size > 0 {
        let mut file = OpenOptions::new()
            .write(true)
            .open(p)
            .map_err(|e| format!("Cannot open '{}' for shredding: {}", p.display(), e))?;

        let mut chunk = vec![0u8; 64 * 1024];
        for pass in 0..safe_passes {
            file.seek(SeekFrom::Start(0))
                .map_err(|e| format!("Seek error on '{}': {}", p.display(), e))?;

            let fill_byte: u8 = match pass % 3 {
                0 => 0x00,
                1 => 0xFF,
                _ => 0xAA,
            };
            chunk.fill(fill_byte);

            let mut written = 0u64;
            while written < size {
                let to_write = std::cmp::min(chunk.len() as u64, size - written) as usize;
                file.write_all(&chunk[..to_write])
                    .map_err(|e| format!("Write error shredding '{}': {}", p.display(), e))?;
                written += to_write as u64;
            }

            let _ = file.flush();
            let _ = file.sync_all();
        }
    }

    // Rename file to a random GUID name before unlinking to obscure directory entry metadata
    let delete_target = if let Some(parent) = p.parent() {
        let obfuscated = parent.join(format!("~{}.tmp", uuid::Uuid::new_v4().simple()));
        if fs::rename(p, &obfuscated).is_ok() {
            obfuscated
        } else {
            p.to_path_buf()
        }
    } else {
        p.to_path_buf()
    };

    fs::remove_file(&delete_target)
        .map_err(|e| format!("Failed to unlink '{}': {}", p.display(), e))?;

    Ok(size)
}

pub fn secure_shred_files(file_paths: &[String], passes: u32) -> (usize, u64, Vec<String>) {
    let mut shredded = 0;
    let mut bytes = 0;
    let mut errors = Vec::new();
    let safe_passes = passes.clamp(1, 7);

    for p_str in file_paths {
        let p = Path::new(p_str);
        if !p.exists() {
            errors.push(format!("Target does not exist: '{}'", p_str));
            continue;
        }
        if !leftover_scanner::is_safe_to_touch(p) {
            errors.push(format!("Blocked protected system path '{}'", p_str));
            continue;
        }

        if p.is_file() {
            match shred_single_file(p, safe_passes) {
                Ok(sz) => {
                    shredded += 1;
                    bytes += sz;
                }
                Err(e) => errors.push(e),
            }
        } else if p.is_dir() {
            for entry in walkdir::WalkDir::new(p)
                .contents_first(true)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                let ep = entry.path();
                if ep.is_file() {
                    match shred_single_file(ep, safe_passes) {
                        Ok(sz) => {
                            shredded += 1;
                            bytes += sz;
                        }
                        Err(e) => errors.push(e),
                    }
                } else if ep.is_dir() {
                    let _ = fs::remove_dir(ep);
                }
            }
        }
    }

    cache::invalidate("space:");
    (shredded, bytes, errors)
}

/// Sanitizes unallocated disk space using Windows built-in `cipher.exe /w:<drive>:`
/// (or a bounded single-pass temp-file overwrite if `single` is requested).
pub fn sanitize_free_space(drive: &str, method: &str) -> Result<String, String> {
    let clean_drive = drive.trim().trim_end_matches(['\\', '/']);
    if clean_drive.len() != 2 || !clean_drive.ends_with(':') {
        return Err(format!("Invalid drive specification '{}'", drive));
    }
    let root_path = format!("{}\\", clean_drive);
    if !Path::new(&root_path).exists() {
        return Err(format!("Drive '{}' does not exist", root_path));
    }

    if method.eq_ignore_ascii_case("dod") {
        // Native Windows cipher.exe /w performs 3 passes (0x00, 0xFF, random) on unallocated space
        let mut cmd = winproc::hidden("cipher");
        cmd.args(["/w", &root_path]);
        let output = winproc::run_with_timeout(cmd, std::time::Duration::from_secs(60 * 30))?;
        if output.status.success() {
            Ok(format!(
                "Completed 3-pass (0x00 / 0xFF / random) free space sanitization on {}",
                root_path
            ))
        } else {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(format!("cipher /w failed: {}", err))
        }
    } else {
        // Single-pass bounded overwrite (creates temp wipe folder, writes up to available space or 2GB chunk cap, flushes, deletes)
        let wipe_dir = PathBuf::from(&root_path)
            .join(format!(".syntax_wipe_{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&wipe_dir).map_err(|e| {
            format!(
                "Cannot create temporary wipe directory on {}: {}",
                root_path, e
            )
        })?;

        let wipe_file = wipe_dir.join("free_space_pass1.tmp");
        let write_res = (|| -> Result<u64, String> {
            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&wipe_file)
                .map_err(|e| format!("Cannot allocate wipe buffer on {}: {}", root_path, e))?;

            let buf = vec![0x00u8; 4 * 1024 * 1024]; // 4 MB chunks
            let mut total_written: u64 = 0;
            // Cap single-pass pass at 2 GB or until disk full so UI stays responsive on huge drives
            let max_bytes: u64 = 2 * 1024 * 1024 * 1024;
            while total_written < max_bytes {
                match file.write_all(&buf) {
                    Ok(_) => total_written += buf.len() as u64,
                    Err(_) => break,
                }
            }
            let _ = file.flush();
            Ok(total_written)
        })();

        let _ = fs::remove_dir_all(&wipe_dir);
        let written_mb = write_res? / (1024 * 1024);
        Ok(format!(
            "Single-pass free space sanitization completed on {} ({} MB overwritten & released)",
            root_path, written_mb
        ))
    }
}

fn scan_directory_files(dir: &Path, max_files: usize) -> (usize, u64, Vec<String>) {
    let mut count = 0;
    let mut total_size = 0u64;
    let mut paths = Vec::new();

    if !dir.exists() || !dir.is_dir() {
        return (0, 0, paths);
    }

    let max_scan_entries = 15000;
    for entry in walkdir::WalkDir::new(dir)
        .max_depth(5)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                count += 1;
                total_size += meta.len();
                if paths.len() < max_files {
                    paths.push(entry.path().to_string_lossy().to_string());
                }
            }
        }
        if count >= max_scan_entries {
            break;
        }
    }

    (count, total_size, paths)
}
