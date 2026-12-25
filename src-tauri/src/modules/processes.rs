use serde::{Deserialize, Serialize};
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, System};

use crate::modules::cache;

const PROCESS_TTL: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu_usage: f32,
    pub memory_mb: u64,
    pub exe_path: String,
}

pub fn get_running_processes() -> Vec<ProcessInfo> {
    // React StrictMode, the dashboard and the process page can request the
    // process table in the same render pass. A 1.5 s cache keeps refreshes
    // feeling live while avoiding duplicate full-system scans.
    cache::cached(
        "processes:list",
        PROCESS_TTL,
        get_running_processes_uncached,
    )
}

fn get_running_processes_uncached() -> Vec<ProcessInfo> {
    let mut s = System::new_all();
    s.refresh_processes(ProcessesToUpdate::All, true);

    let mut list = Vec::new();
    for (pid, process) in s.processes() {
        let mem = process.memory() / (1024 * 1024);
        list.push(ProcessInfo {
            pid: pid.as_u32(),
            name: process.name().to_string_lossy().to_string(),
            cpu_usage: process.cpu_usage(),
            memory_mb: mem,
            exe_path: process
                .exe()
                .map(|e| e.to_string_lossy().to_string())
                .unwrap_or_default(),
        });
    }

    // Sort by memory descending
    list.sort_by(|a, b| b.memory_mb.cmp(&a.memory_mb));
    list
}

pub fn is_critical_system_process(pid: u32, name: &str) -> bool {
    if pid == 0 || pid == 4 || pid == std::process::id() {
        return true;
    }
    let low = name.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "system"
            | "idle"
            | "system idle process"
            | "registry"
            | "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "services.exe"
            | "lsass.exe"
            | "lsm.exe"
            | "winlogon.exe"
            | "dwm.exe"
            | "fontdrvhost.exe"
            | "svchost.exe"
            | "explorer.exe"
            | "audiodg.exe"
            | "memory compression"
            // Shell, input and session host processes. Terminating these makes
            // the desktop/taskbar/Start menu vanish and can strand the user in a
            // black-screen session.
            | "sihost.exe"
            | "ctfmon.exe"
            | "taskhostw.exe"
            | "runtimebroker.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "startmenuexperiencehost.exe"
            | "shellexperiencehost.exe"
            | "textinputhost.exe"
            | "applicationframehost.exe"
            | "lockapp.exe"
            | "logonui.exe"
            | "userinit.exe"
            | "dllhost.exe"
            | "wmiprvse.exe"
            | "spoolsv.exe"
            | "securityhealthservice.exe"
            | "msmpeng.exe"
            | "nissrv.exe"
            | "smartscreen.exe"
    )
}

pub fn terminate_process(pid: u32) -> Result<(), String> {
    let mut s = System::new_all();
    s.refresh_processes(ProcessesToUpdate::All, true);
    let sys_pid = sysinfo::Pid::from_u32(pid);

    if let Some(process) = s.process(sys_pid) {
        let name = process.name().to_string_lossy().to_string();
        if is_critical_system_process(pid, &name) {
            return Err(format!(
                "Refused to terminate protected Windows core process '{}' (PID {})",
                name, pid
            ));
        }
        if process.kill() {
            cache::invalidate("processes:");
            Ok(())
        } else {
            Err(format!("Could not terminate process PID {}", pid))
        }
    } else {
        Err(format!("Process PID {} not found", pid))
    }
}
