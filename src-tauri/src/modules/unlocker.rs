use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ffi::{c_void, OsStr};
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use sysinfo::{ProcessesToUpdate, System};
use winreg::enums::*;
use winreg::RegKey;

use crate::modules::processes::is_critical_system_process;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LockingProcess {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LockedFileStatus {
    pub path: String,
    pub exists: bool,
    pub is_locked: bool,
    pub is_scheduled_reboot: bool,
    pub locking_processes: Vec<LockingProcess>,
}

#[link(name = "kernel32")]
extern "system" {
    fn MoveFileExW(lpExistingFileName: *const u16, lpNewFileName: *const u16, dwFlags: u32) -> i32;
    fn SetFileAttributesW(lpFileName: *const u16, dwFileAttributes: u32) -> i32;
    fn LoadLibraryA(lpLibFileName: *const u8) -> *mut c_void;
    fn FreeLibrary(hLibModule: *mut c_void) -> i32;
    fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *mut c_void;
}

const MOVEFILE_DELAY_UNTIL_REBOOT: u32 = 0x0000_0004;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
const ERROR_MORE_DATA: u32 = 234;
const CCH_RM_MAX_APP_NAME: usize = 255;
const CCH_RM_MAX_SVC_NAME: usize = 63;

#[repr(C)]
#[derive(Copy, Clone)]
struct RmUniqueProcess {
    dw_process_id: u32,
    process_start_time: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct RmProcessInfo {
    process: RmUniqueProcess,
    str_app_name: [u16; CCH_RM_MAX_APP_NAME + 1],
    str_service_short_name: [u16; CCH_RM_MAX_SVC_NAME + 1],
    application_type: u32,
    app_status: u32,
    ts_session_id: u32,
    b_restartable: i32,
}

type FnRmStartSession = unsafe extern "system" fn(*mut u32, u32, *mut u16) -> u32;
type FnRmRegisterResources = unsafe extern "system" fn(
    u32,
    u32,
    *const *const u16,
    u32,
    *const c_void,
    u32,
    *const *const u16,
) -> u32;
type FnRmGetList =
    unsafe extern "system" fn(u32, *mut u32, *mut u32, *mut RmProcessInfo, *mut u32) -> u32;
type FnRmEndSession = unsafe extern "system" fn(u32) -> u32;

/// Uses the Win32 Restart Manager API (`rstrtmgr.dll`) to find processes that
/// hold open file handles on the specified files.
fn find_restart_manager_locks(file_paths: &[&Path]) -> Vec<u32> {
    let mut pids = Vec::new();
    if file_paths.is_empty() {
        return pids;
    }

    unsafe {
        let lib = LoadLibraryA(b"rstrtmgr.dll\0".as_ptr());
        if lib.is_null() {
            return pids;
        }

        let start_fn = GetProcAddress(lib, b"RmStartSession\0".as_ptr());
        let reg_fn = GetProcAddress(lib, b"RmRegisterResources\0".as_ptr());
        let list_fn = GetProcAddress(lib, b"RmGetList\0".as_ptr());
        let end_fn = GetProcAddress(lib, b"RmEndSession\0".as_ptr());

        if start_fn.is_null() || reg_fn.is_null() || list_fn.is_null() || end_fn.is_null() {
            FreeLibrary(lib);
            return pids;
        }

        let rm_start: FnRmStartSession = std::mem::transmute(start_fn);
        let rm_register: FnRmRegisterResources = std::mem::transmute(reg_fn);
        let rm_get_list: FnRmGetList = std::mem::transmute(list_fn);
        let rm_end: FnRmEndSession = std::mem::transmute(end_fn);

        let mut session: u32 = 0;
        let mut session_key = [0u16; 64];
        if rm_start(&mut session, 0, session_key.as_mut_ptr()) != 0 {
            FreeLibrary(lib);
            return pids;
        }

        let wide_paths: Vec<Vec<u16>> = file_paths
            .iter()
            .take(64)
            .map(|p| p.as_os_str().encode_wide().chain(Some(0)).collect())
            .collect();
        let ptrs: Vec<*const u16> = wide_paths.iter().map(|w| w.as_ptr()).collect();

        if rm_register(
            session,
            ptrs.len() as u32,
            ptrs.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
        ) == 0
        {
            let mut needed: u32 = 0;
            let mut count: u32 = 0;
            let mut reboot_reasons: u32 = 0;
            let res = rm_get_list(
                session,
                &mut needed,
                &mut count,
                std::ptr::null_mut(),
                &mut reboot_reasons,
            );
            if res == ERROR_MORE_DATA && needed > 0 {
                let mut infos: Vec<RmProcessInfo> = Vec::with_capacity(needed as usize);
                infos.resize(needed as usize, std::mem::zeroed());
                count = needed;
                if rm_get_list(
                    session,
                    &mut needed,
                    &mut count,
                    infos.as_mut_ptr(),
                    &mut reboot_reasons,
                ) == 0
                {
                    for info in infos.iter().take(count as usize) {
                        pids.push(info.process.dw_process_id);
                    }
                }
            }
        }

        rm_end(session);
        FreeLibrary(lib);
    }

    pids
}

fn collect_rm_candidate_files(target: &Path) -> Vec<std::path::PathBuf> {
    if target.is_file() {
        return vec![target.to_path_buf()];
    }
    if !target.is_dir() {
        return Vec::new();
    }
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(target)
        .max_depth(3)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            files.push(entry.path().to_path_buf());
            if files.len() >= 48 {
                break;
            }
        }
    }
    files
}

pub fn inspect_path(path_str: &str) -> LockedFileStatus {
    let p = Path::new(path_str);
    let exists = p.exists();
    let mut is_locked = false;
    let mut locking_processes = Vec::new();
    let mut seen_pids = HashSet::new();

    if exists {
        if p.is_file() {
            // Check sharing violation (exclusive write access)
            if fs::OpenOptions::new().write(true).open(p).is_err() {
                is_locked = true;
            }
        } else if p.is_dir() {
            // Check if any immediate file in dir cannot be opened for write, or dir read fails
            if p.read_dir().is_err() {
                is_locked = true;
            }
        }

        let mut s = System::new_all();
        s.refresh_processes(ProcessesToUpdate::All, true);

        // 1. Restart Manager open-handle check (catches notepad/chrome/etc. locking files from outside)
        let candidate_files = collect_rm_candidate_files(p);
        let candidate_refs: Vec<&Path> = candidate_files.iter().map(|b| b.as_path()).collect();
        for rm_pid in find_restart_manager_locks(&candidate_refs) {
            if seen_pids.insert(rm_pid) {
                if let Some(proc_) = s.process(sysinfo::Pid::from_u32(rm_pid)) {
                    locking_processes.push(LockingProcess {
                        pid: rm_pid,
                        name: proc_.name().to_string_lossy().to_string(),
                        exe_path: proc_
                            .exe()
                            .map(|e| e.to_string_lossy().to_string())
                            .unwrap_or_default(),
                    });
                    is_locked = true;
                }
            }
        }

        // 2. Process executable path prefix check (catches binaries running inside target folder)
        let norm_target = path_str
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
            .replace('/', "\\");
        let norm_dir_prefix = format!("{}\\", norm_target);

        for (pid, proc_) in s.processes() {
            let pid_u32 = pid.as_u32();
            if seen_pids.contains(&pid_u32) {
                continue;
            }
            let exe_str = proc_
                .exe()
                .map(|e| e.to_string_lossy().to_lowercase().replace('/', "\\"))
                .unwrap_or_default();

            if !exe_str.is_empty()
                && (exe_str == norm_target || exe_str.starts_with(&norm_dir_prefix))
            {
                seen_pids.insert(pid_u32);
                locking_processes.push(LockingProcess {
                    pid: pid_u32,
                    name: proc_.name().to_string_lossy().to_string(),
                    exe_path: proc_
                        .exe()
                        .map(|e| e.to_string_lossy().to_string())
                        .unwrap_or_default(),
                });
                is_locked = true;
            }
        }
    }

    let pending_deletions = get_pending_reboot_deletions();
    let is_scheduled = pending_deletions
        .iter()
        .any(|d| d.eq_ignore_ascii_case(path_str));

    LockedFileStatus {
        path: path_str.to_string(),
        exists,
        is_locked,
        is_scheduled_reboot: is_scheduled,
        locking_processes,
    }
}

/// Terminates non-critical processes locking `path_str`. Returns count of processes killed.
pub fn kill_locking_processes(path_str: &str) -> usize {
    let status = inspect_path(path_str);
    if status.locking_processes.is_empty() {
        return 0;
    }

    let mut s = System::new_all();
    s.refresh_processes(ProcessesToUpdate::All, true);
    let mut killed = 0;

    for proc_info in &status.locking_processes {
        if is_critical_system_process(proc_info.pid, &proc_info.name) {
            continue;
        }
        if let Some(proc_) = s.process(sysinfo::Pid::from_u32(proc_info.pid)) {
            if proc_.kill() {
                killed += 1;
            }
        }
    }

    if killed > 0 {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    killed
}

pub fn clear_readonly_recursive(path: &Path) {
    if path.is_file() {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        }
        return;
    }
    for entry in walkdir::WalkDir::new(path)
        .contents_first(true)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let wide: Vec<u16> = entry
            .path()
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        unsafe {
            SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        }
    }
}

pub fn unlock_and_delete(path_str: &str) -> Result<String, String> {
    let p = Path::new(path_str);
    if !p.exists() {
        return Ok("Target already deleted or does not exist".into());
    }

    if !crate::modules::leftover_scanner::is_safe_to_touch(p) {
        return Err(format!(
            "Refused to delete protected Windows system path '{}'",
            path_str
        ));
    }

    // 1. Terminate any non-critical locking processes (via Restart Manager + path match)
    let killed = kill_locking_processes(path_str);

    // 2. Clear read-only/hidden/system attributes before attempting removal
    clear_readonly_recursive(p);

    // 3. Attempt direct deletion
    if p.is_file() {
        fs::remove_file(p).map_err(|e| format!("Cannot delete file '{}': {}", path_str, e))?;
    } else if p.is_dir() {
        fs::remove_dir_all(p).map_err(|e| format!("Cannot delete folder '{}': {}", path_str, e))?;
    }

    if killed > 0 {
        Ok(format!(
            "Terminated {} locking process(es) and permanently deleted '{}'",
            killed, path_str
        ))
    } else {
        Ok(format!(
            "Successfully unlocked and permanently eradicated '{}'",
            path_str
        ))
    }
}

pub fn schedule_reboot_deletion(path_str: &str) -> Result<String, String> {
    let p = Path::new(path_str);
    if !p.exists() {
        return Err(format!("Path '{}' does not exist", path_str));
    }
    if !crate::modules::leftover_scanner::is_safe_to_touch(p) {
        return Err(format!(
            "Refused to schedule protected Windows system path '{}'",
            path_str
        ));
    }

    let wide: Vec<u16> = OsStr::new(path_str).encode_wide().chain(Some(0)).collect();

    let success = unsafe {
        MoveFileExW(
            wide.as_ptr(),
            std::ptr::null(), // NULL means delete upon reboot
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    };

    if success != 0 {
        Ok(format!(
            "Successfully scheduled '{}' for automatic kernel-level deletion on next system boot.",
            path_str
        ))
    } else {
        let err = std::io::Error::last_os_error();
        Err(format!("MoveFileExW failed: {}", err))
    }
}

/// Parses `PendingFileRenameOperations` in Windows `(source, destination)` pairs.
/// Entries where destination is empty (`""`) represent scheduled deletions on reboot.
pub fn get_pending_reboot_deletions() -> Vec<String> {
    let mut items = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(key) = hklm.open_subkey_with_flags(
        r"SYSTEM\CurrentControlSet\Control\Session Manager",
        KEY_READ,
    ) {
        if let Ok(strings) = key.get_value::<Vec<String>, _>("PendingFileRenameOperations") {
            let mut iter = strings.into_iter();
            while let Some(src) = iter.next() {
                let dst = iter.next().unwrap_or_default();
                if !src.is_empty() && dst.is_empty() {
                    items.push(src.replace(r"\??\", ""));
                }
            }
        }
    }
    items
}

pub fn clear_pending_reboot_deletions() -> Result<(), String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let key = hklm
        .open_subkey_with_flags(
            r"SYSTEM\CurrentControlSet\Control\Session Manager",
            KEY_WRITE,
        )
        .map_err(|e| format!("Cannot open Session Manager key: {}", e))?;

    match key.delete_value("PendingFileRenameOperations") {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "Failed to clear PendingFileRenameOperations: {}",
            e
        )),
    }
}
