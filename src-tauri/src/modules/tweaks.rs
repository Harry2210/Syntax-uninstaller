//! Reversible Windows tweaks ported from WinTune.
//!
//! Every change is backed up to
//! `%LOCALAPPDATA%\SyntaxUninstaller\tweaks-backup.json` before it is
//! applied, and can be reverted from the Tweaks page.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use winreg::enums::*;
use winreg::RegKey;

const HIGH_PERF: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TweakInfo {
    pub id: String,
    pub category: String,
    pub name: String,
    pub description: String,
    pub risk: String,
    pub admin: bool,
    pub applied: bool,
    pub scope: String,
}

#[derive(Clone)]
enum RegValue {
    Dword(u32),
    Str(&'static str),
}

#[derive(Clone)]
struct RegTarget {
    path: &'static str, // "HKCU\\..." or "HKLM\\..."
    name: &'static str,
    value: RegValue,
}

struct TweakDef {
    id: &'static str,
    category: &'static str,
    name: &'static str,
    description: &'static str,
    risk: &'static str,
    admin: bool,
    values: Vec<RegTarget>,
}

fn dword(path: &'static str, name: &'static str, v: u32) -> RegTarget {
    RegTarget {
        path,
        name,
        value: RegValue::Dword(v),
    }
}

fn sz(path: &'static str, name: &'static str, v: &'static str) -> RegTarget {
    RegTarget {
        path,
        name,
        value: RegValue::Str(v),
    }
}

fn catalog() -> Vec<TweakDef> {
    let d = |id, category, name, description, risk, admin, values| TweakDef {
        id,
        category,
        name,
        description,
        risk,
        admin,
        values,
    };
    vec![
        d(
            "visfx_performance",
            "Performance",
            "Best-performance visual effects",
            "Turns off window animations and fades.",
            "low",
            false,
            vec![
                dword(
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
                    "VisualFXSetting",
                    2,
                ),
                sz(
                    r"HKCU\Control Panel\Desktop\WindowMetrics",
                    "MinAnimate",
                    "0",
                ),
            ],
        ),
        d(
            "transparency_off",
            "Performance",
            "Disable window transparency",
            "Removes the acrylic/blur effects which cost GPU time.",
            "low",
            false,
            vec![dword(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "EnableTransparency",
                0,
            )],
        ),
        d(
            "game_dvr_off",
            "Performance",
            "Disable Game DVR background recording",
            "Stops Xbox Game Bar from continuously recording in the background.",
            "low",
            false,
            vec![
                dword(r"HKCU\System\GameConfigStore", "GameDVR_Enabled", 0),
                dword(
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR",
                    "AppCaptureEnabled",
                    0,
                ),
            ],
        ),
        d(
            "startup_delay_off",
            "Performance",
            "Remove startup app delay",
            "Windows waits ~10s before launching startup apps; this removes the delay.",
            "low",
            false,
            vec![dword(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
                "StartupDelayInMSec",
                0,
            )],
        ),
        d(
            "menu_delay",
            "Performance",
            "Faster menus",
            "Shortens the delay before menus open (400ms -> 200ms).",
            "low",
            false,
            vec![sz(r"HKCU\Control Panel\Desktop", "MenuShowDelay", "200")],
        ),
        d(
            "power_throttling_off",
            "Performance",
            "Disable power throttling",
            "Stops Windows from throttling app CPU to save power.",
            "medium",
            true,
            vec![dword(
                r"HKLM\SYSTEM\CurrentControlSet\Control\Power",
                "PowerThrottlingOff",
                1,
            )],
        ),
        d(
            "long_paths",
            "Performance",
            "Enable long file paths",
            "Removes the 260-character path limit for apps that opt in.",
            "low",
            true,
            vec![dword(
                r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem",
                "LongPathsEnabled",
                1,
            )],
        ),
        d(
            "adv_id_off",
            "Privacy",
            "Disable advertising ID",
            "Apps can no longer use a per-user advertising identifier.",
            "low",
            false,
            vec![dword(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
                "Enabled",
                0,
            )],
        ),
        d(
            "feedback_never",
            "Privacy",
            "Never ask for feedback",
            "Windows stops prompting you for feedback.",
            "low",
            false,
            vec![dword(
                r"HKCU\Software\Microsoft\Siuf\Rules",
                "NumberOfSIUFInPeriod",
                0,
            )],
        ),
        d(
            "web_search_off",
            "Privacy",
            "Disable web results in Start search",
            "Start menu search stops querying Bing; local results still work.",
            "low",
            false,
            vec![
                dword(
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search",
                    "BingSearchEnabled",
                    0,
                ),
                dword(
                    r"HKCU\Software\Policies\Microsoft\Windows\Explorer",
                    "DisableSearchBoxSuggestions",
                    1,
                ),
            ],
        ),
        d(
            "widgets_off",
            "Explorer",
            "Disable Widgets button",
            "Removes the Widgets/news button from the taskbar (Windows 11).",
            "low",
            false,
            vec![dword(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "TaskbarDa",
                0,
            )],
        ),
        d(
            "copilot_off",
            "Explorer",
            "Disable Copilot button",
            "Hides the Copilot button from the taskbar.",
            "low",
            false,
            vec![dword(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "ShowCopilotButton",
                0,
            )],
        ),
        d(
            "show_extensions",
            "Explorer",
            "Show file extensions",
            "Explorer displays extensions again - safer against disguised files.",
            "low",
            false,
            vec![dword(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "HideFileExt",
                0,
            )],
        ),
        d(
            "taskbar_animations_off",
            "Explorer",
            "Disable taskbar animations",
            "Removes taskbar button animations.",
            "low",
            false,
            vec![dword(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "TaskbarAnimations",
                0,
            )],
        ),
    ]
}

// ------------------------------------------------------------------ helpers

fn split_path(path: &str) -> (RegKey, String) {
    let (root, sub) = path.split_once('\\').unwrap_or((path, ""));
    let key = if root.eq_ignore_ascii_case("HKLM") {
        RegKey::predef(HKEY_LOCAL_MACHINE)
    } else {
        RegKey::predef(HKEY_CURRENT_USER)
    };
    (key, sub.to_string())
}

fn read_target(t: &RegTarget) -> Value {
    let (root, sub) = split_path(t.path);
    let Ok(key) = root.open_subkey_with_flags(&sub, KEY_READ) else {
        return json!({"existed": false});
    };
    match &t.value {
        RegValue::Dword(_) => match key.get_value::<u32, _>(t.name) {
            Ok(v) => json!({"existed": true, "kind": "dword", "value": v}),
            Err(_) => json!({"existed": false}),
        },
        RegValue::Str(_) => match key.get_value::<String, _>(t.name) {
            Ok(v) => json!({"existed": true, "kind": "sz", "value": v}),
            Err(_) => json!({"existed": false}),
        },
    }
}

fn target_applied(t: &RegTarget) -> bool {
    let (root, sub) = split_path(t.path);
    let Ok(key) = root.open_subkey_with_flags(&sub, KEY_READ) else {
        return false;
    };
    match &t.value {
        RegValue::Dword(v) => key
            .get_value::<u32, _>(t.name)
            .map(|c| c == *v)
            .unwrap_or(false),
        RegValue::Str(v) => key
            .get_value::<String, _>(t.name)
            .map(|c| c == *v)
            .unwrap_or(false),
    }
}

fn write_target(t: &RegTarget) -> Result<(), String> {
    let (root, sub) = split_path(t.path);
    let key = root
        .create_subkey(&sub)
        .map_err(|e| format!("registry: {e}"))?
        .0;
    match &t.value {
        RegValue::Dword(v) => key.set_value(t.name, v).map_err(|e| e.to_string()),
        RegValue::Str(v) => key
            .set_value(t.name, &v.to_string())
            .map_err(|e| e.to_string()),
    }
}

fn restore_item(item: &Value) -> Result<(), String> {
    let path = item
        .get("path")
        .and_then(|p| p.as_str())
        .ok_or("Corrupt backup entry")?;
    let name = item.get("name").and_then(|p| p.as_str()).unwrap_or("");
    let existed = item
        .get("existed")
        .and_then(|e| e.as_bool())
        .unwrap_or(false);
    let (root, sub) = split_path(path);
    if !existed {
        if let Ok(key) = root.open_subkey_with_flags(&sub, KEY_SET_VALUE) {
            let _ = key.delete_value(name);
        }
        return Ok(());
    }
    let key = root
        .create_subkey(&sub)
        .map_err(|e| format!("registry: {e}"))?
        .0;
    let kind = item.get("kind").and_then(|k| k.as_str()).unwrap_or("dword");
    if kind == "sz" {
        let v = item.get("value").and_then(|v| v.as_str()).unwrap_or("");
        key.set_value(name, &v.to_string())
            .map_err(|e| e.to_string())?;
    } else {
        let v = item.get("value").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        key.set_value(name, &v).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn backup_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("SyntaxUninstaller").join("tweaks-backup.json")
}

fn load_backups() -> Map<String, Value> {
    std::fs::read_to_string(backup_path())
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn save_backups(map: &Map<String, Value>) {
    if let Some(parent) = backup_path().parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(backup_path(), Value::Object(map.clone()).to_string());
}

fn run_hidden(cmd: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("cmd")
        .args(["/C", cmd])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn extract_guid(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() < 36 {
        return None;
    }
    for i in 0..=bytes.len() - 36 {
        let mut ok = true;
        for j in 0..36 {
            let c = bytes[i + j];
            match j {
                8 | 13 | 18 | 23 => {
                    if c != b'-' {
                        ok = false;
                        break;
                    }
                }
                _ => {
                    if !c.is_ascii_hexdigit() {
                        ok = false;
                        break;
                    }
                }
            }
        }
        // Every byte in the window is ASCII when ok, so slicing is safe.
        if ok {
            return Some(text[i..i + 36].to_ascii_lowercase());
        }
    }
    None
}

fn active_power_guid() -> Option<String> {
    extract_guid(&run_hidden("powercfg /getactivescheme").ok()?)
}

fn hibernate_enabled() -> bool {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Control\Power", KEY_READ)
        .and_then(|k| k.get_value::<u32, _>("HibernateEnabled"))
        .map(|v| v != 0)
        .unwrap_or(true)
}

// ------------------------------------------------------------ public API

pub fn get_tweaks() -> Vec<TweakInfo> {
    let mut out: Vec<TweakInfo> = catalog()
        .into_iter()
        .map(|def| {
            let applied = def.values.iter().all(target_applied);
            TweakInfo {
                id: def.id.to_string(),
                category: def.category.to_string(),
                name: def.name.to_string(),
                description: def.description.to_string(),
                risk: def.risk.to_string(),
                admin: def.admin,
                applied,
                scope: if def.admin {
                    "System-wide (needs admin)".to_string()
                } else {
                    "Current user".to_string()
                },
            }
        })
        .collect();

    out.push(TweakInfo {
        id: "power_high_perf".to_string(),
        category: "Performance".to_string(),
        name: "High performance power plan".to_string(),
        description:
            "Stops Windows from down-clocking the CPU to save power. Your previous plan is restored on undo."
                .to_string(),
        risk: "low".to_string(),
        admin: false,
        applied: active_power_guid().map(|g| g == HIGH_PERF).unwrap_or(false),
        scope: "System-wide".to_string(),
    });
    out.push(TweakInfo {
        id: "hibernate_off".to_string(),
        category: "Performance".to_string(),
        name: "Disable hibernation (frees disk space)".to_string(),
        description:
            "Removes hiberfil.sys and disables hibernate + fast startup. Sleep still works."
                .to_string(),
        risk: "medium".to_string(),
        admin: true,
        applied: !hibernate_enabled(),
        scope: "System-wide (needs admin)".to_string(),
    });
    out
}

pub fn apply_tweak(id: &str) -> Result<String, String> {
    if id == "power_high_perf" {
        let mut backups = load_backups();
        if !backups.contains_key(id) {
            backups.insert(
                id.to_string(),
                json!({"kind": "power", "active": active_power_guid().unwrap_or_default()}),
            );
            save_backups(&backups);
        }
        run_hidden(&format!("powercfg /setactive {HIGH_PERF}"))?;
        return Ok("Power plan set to High performance".to_string());
    }
    if id == "hibernate_off" {
        let mut backups = load_backups();
        if !backups.contains_key(id) {
            backups.insert(
                id.to_string(),
                json!({"kind": "hibernate", "enabled": hibernate_enabled()}),
            );
            save_backups(&backups);
        }
        run_hidden("powercfg /h off")?;
        return if hibernate_enabled() {
            Err("Could not disable hibernation (needs admin)".to_string())
        } else {
            Ok("Hibernation disabled".to_string())
        };
    }

    let def = catalog()
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| "Unknown tweak".to_string())?;

    let mut backups = load_backups();
    if !backups.contains_key(id) {
        let mut saved = Vec::new();
        for t in &def.values {
            let mut v = read_target(t);
            v["path"] = json!(t.path);
            v["name"] = json!(t.name);
            saved.push(v);
        }
        backups.insert(id.to_string(), json!({"kind": "reg", "items": saved}));
        save_backups(&backups);
    }
    for t in &def.values {
        write_target(t)?;
    }
    Ok("Applied".to_string())
}

pub fn revert_tweak(id: &str) -> Result<String, String> {
    let mut backups = load_backups();
    let rec = backups
        .remove(id)
        .ok_or_else(|| "Nothing to undo for this tweak".to_string())?;
    save_backups(&backups);

    match rec.get("kind").and_then(|k| k.as_str()).unwrap_or("reg") {
        "power" => {
            if let Some(active) = rec.get("active").and_then(|a| a.as_str()) {
                if !active.is_empty() {
                    run_hidden(&format!("powercfg /setactive {active}"))?;
                }
            }
            Ok("Previous power plan restored".to_string())
        }
        "hibernate" => {
            let enabled = rec.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true);
            run_hidden(if enabled {
                "powercfg /h on"
            } else {
                "powercfg /h off"
            })?;
            Ok("Hibernation restored".to_string())
        }
        _ => {
            let items = rec
                .get("items")
                .and_then(|i| i.as_array())
                .cloned()
                .unwrap_or_default();
            for item in &items {
                restore_item(item)?;
            }
            Ok("Reverted".to_string())
        }
    }
}

// -------------------------------------------------------- hosts-file blocker

const HOSTS_BEGIN: &str = "# >>> Syntax Microsoft telemetry block >>>";
const HOSTS_END: &str = "# <<< Syntax Microsoft telemetry block <<<";

// Telemetry/ad domains only: Windows Update domains are NOT blocked.
const BLOCKED_DOMAINS: [&str; 10] = [
    "vortex.data.microsoft.com",
    "telemetry.microsoft.com",
    "telemetry.urs.microsoft.com",
    "settings-win.data.microsoft.com",
    "watson.telemetry.microsoft.com",
    "v10.events.data.microsoft.com",
    "self.events.data.microsoft.com",
    "mobile.events.data.microsoft.com",
    "browser.events.data.microsoft.com",
    "choice.microsoft.com",
];

fn hosts_path() -> PathBuf {
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    PathBuf::from(sys).join(r"System32\drivers\etc\hosts")
}

pub fn hosts_block_status() -> bool {
    std::fs::read_to_string(hosts_path())
        .map(|s| s.contains(HOSTS_BEGIN))
        .unwrap_or(false)
}

pub fn set_hosts_block(enable: bool) -> Result<String, String> {
    let path = hosts_path();
    let current =
        std::fs::read_to_string(&path).map_err(|e| format!("Cannot read hosts file: {e}"))?;
    if enable {
        if current.contains(HOSTS_BEGIN) {
            return Ok("Already blocked".to_string());
        }
        if let Some(parent) = backup_path().parent() {
            let _ = std::fs::create_dir_all(parent);
            let original = parent.join("hosts.original");
            if !original.exists() {
                std::fs::write(&original, &current).map_err(|e| e.to_string())?;
            }
        }
        let mut block = String::from("\r\n");
        block.push_str(HOSTS_BEGIN);
        block.push_str("\r\n");
        for d in BLOCKED_DOMAINS {
            block.push_str(&format!("0.0.0.0 {d}\r\n"));
        }
        block.push_str(HOSTS_END);
        block.push_str("\r\n");
        std::fs::write(&path, current + &block)
            .map_err(|e| format!("Cannot write hosts file (needs admin): {e}"))?;
        Ok("Microsoft telemetry domains blocked".to_string())
    } else {
        let Some(begin) = current.find(HOSTS_BEGIN) else {
            return Ok("Not blocked".to_string());
        };
        let mut end = current
            .find(HOSTS_END)
            .map(|e| e + HOSTS_END.len())
            .unwrap_or(current.len());
        while end < current.len()
            && (current.as_bytes()[end] == b'\r' || current.as_bytes()[end] == b'\n')
        {
            end += 1;
        }
        std::fs::write(&path, format!("{}{}", &current[..begin], &current[end..]))
            .map_err(|e| format!("Cannot write hosts file (needs admin): {e}"))?;
        Ok("Telemetry blocking removed".to_string())
    }
}

// ---------------------------------------------------------------- DNS presets

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsAdapter {
    pub name: String,
    pub guid: String,
    pub dns: String,
    pub saved_dns: Option<String>,
}

fn read_nameserver(guid: &str) -> String {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            format!(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{guid}"),
            KEY_READ,
        )
        .ok()
        .and_then(|k| k.get_value::<String, _>("NameServer").ok())
        .unwrap_or_default()
}

pub fn get_dns_adapters() -> Vec<DnsAdapter> {
    let mut out = Vec::new();
    let root = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(network) = root.open_subkey_with_flags(
        r"SYSTEM\CurrentControlSet\Control\Network\{4D36E972-E325-11CE-BFC1-08002BE10318}",
        KEY_READ,
    ) else {
        return out;
    };
    let backups = load_backups();
    for guid in network.enum_keys().filter_map(|k| k.ok()) {
        let Ok(conn) = network.open_subkey_with_flags(format!(r"{guid}\Connection"), KEY_READ)
        else {
            continue;
        };
        let Ok(name) = conn.get_value::<String, _>("Name") else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let dns = read_nameserver(&guid);
        let has_ip = root
            .open_subkey_with_flags(
                format!(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{guid}"),
                KEY_READ,
            )
            .ok()
            .map(|k| {
                k.get_value::<String, _>("DhcpIPAddress")
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
                    || k.get_value::<Vec<String>, _>("IPAddress")
                        .map(|v| !v.is_empty())
                        .unwrap_or(false)
            })
            .unwrap_or(false);
        if !has_ip && dns.is_empty() {
            continue;
        }
        let saved_dns = backups
            .get(&format!("dns:{name}"))
            .and_then(|r| r.get("original"))
            .and_then(|o| o.as_str())
            .map(|s| s.to_string());
        out.push(DnsAdapter {
            name,
            guid,
            dns,
            saved_dns,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn set_dns(adapter: String, primary: String, secondary: String) -> Result<String, String> {
    let mut guid = String::new();
    let mut current = String::new();
    for a in get_dns_adapters() {
        if a.name == adapter {
            guid = a.guid;
            current = a.dns;
        }
    }
    if guid.is_empty() {
        return Err("Adapter not found".to_string());
    }
    let key = format!("dns:{adapter}");
    let mut backups = load_backups();
    if !backups.contains_key(&key) {
        backups.insert(
            key,
            json!({"kind": "dns", "adapter": adapter, "original": current}),
        );
        save_backups(&backups);
    }
    if primary.is_empty() {
        run_hidden(&format!(
            "netsh interface ip set dns name=\"{adapter}\" source=dhcp"
        ))?;
        run_hidden(&format!(
            "netsh interface ipv6 set dns name=\"{adapter}\" source=dhcp"
        ))?;
        return Ok("DNS set to automatic (DHCP)".to_string());
    }
    run_hidden(&format!(
        "netsh interface ip set dns name=\"{adapter}\" static {primary}"
    ))?;
    if !secondary.is_empty() {
        run_hidden(&format!(
            "netsh interface ip add dns name=\"{adapter}\" {secondary} index=2"
        ))?;
    }
    let after = read_nameserver(&guid);
    if after.contains(&primary) {
        Ok(format!(
            "DNS set to {primary}{}",
            if secondary.is_empty() {
                String::new()
            } else {
                format!(", {secondary}")
            }
        ))
    } else {
        Err("DNS change did not apply (needs admin?)".to_string())
    }
}

pub fn revert_dns(adapter: String) -> Result<String, String> {
    let mut backups = load_backups();
    let rec = backups
        .remove(&format!("dns:{adapter}"))
        .ok_or_else(|| "No saved DNS for this adapter".to_string())?;
    save_backups(&backups);
    let original = rec.get("original").and_then(|o| o.as_str()).unwrap_or("");
    if original.is_empty() {
        run_hidden(&format!(
            "netsh interface ip set dns name=\"{adapter}\" source=dhcp"
        ))?;
    } else {
        run_hidden(&format!(
            "netsh interface ip set dns name=\"{adapter}\" static {original}"
        ))?;
    }
    Ok("Previous DNS restored".to_string())
}

pub fn flush_dns() -> Result<(), String> {
    run_hidden("ipconfig /flushdns").map(|_| ())
}

// ------------------------------------------------------------------ benchmark

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BenchResult {
    pub cpu_mops: f64,
    pub mem_mb_s: f64,
    pub disk_write_mb_s: f64,
    pub disk_read_mb_s: f64,
    pub total: f64,
}

pub fn run_benchmark() -> BenchResult {
    use std::hint::black_box;
    use std::time::Instant;

    let mut r = BenchResult::default();

    // CPU: dependent integer chain.
    let n: u32 = 40_000_000;
    let mut x: u32 = 12345;
    let t = Instant::now();
    for _ in 0..n {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    }
    black_box(x);
    let dt = t.elapsed().as_secs_f64();
    r.cpu_mops = if dt > 0.0 { (n as f64 / dt) / 1e6 } else { 0.0 };

    // Memory: repeated 64 MB copies.
    let sz = 64usize << 20;
    let src = vec![1u8; sz];
    let mut dst = vec![0u8; sz];
    let passes = 8;
    let t = Instant::now();
    for _ in 0..passes {
        dst.copy_from_slice(&src);
    }
    black_box(&dst);
    let dt = t.elapsed().as_secs_f64();
    r.mem_mb_s = if dt > 0.0 {
        (sz * passes) as f64 / dt / (1024.0 * 1024.0)
    } else {
        0.0
    };

    // Disk: 32 MB write + read in the temp folder.
    let path = std::env::temp_dir().join("syntax-bench.tmp");
    let chunk = vec![0x5Au8; 1 << 20];
    if let Ok(mut f) = std::fs::File::create(&path) {
        use std::io::Write;
        let t = Instant::now();
        for _ in 0..32 {
            let _ = f.write_all(&chunk);
        }
        let _ = f.flush();
        let dt = t.elapsed().as_secs_f64();
        r.disk_write_mb_s = if dt > 0.0 { 32.0 / dt } else { 0.0 };
    }
    if let Ok(mut f) = std::fs::File::open(&path) {
        use std::io::Read;
        let mut buf = vec![0u8; 1 << 20];
        let t = Instant::now();
        let mut total = 0usize;
        loop {
            match f.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => total += n,
            }
        }
        let dt = t.elapsed().as_secs_f64();
        if total > 0 && dt > 0.0 {
            r.disk_read_mb_s = total as f64 / dt / (1024.0 * 1024.0);
        }
    }
    let _ = std::fs::remove_file(&path);

    r.total = r.cpu_mops + r.mem_mb_s / 100.0 + (r.disk_write_mb_s + r.disk_read_mb_s) / 20.0;
    r
}
