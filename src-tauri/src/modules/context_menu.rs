use serde::{Deserialize, Serialize};
use winreg::enums::*;
use winreg::RegKey;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextMenuItem {
    pub id: String,
    pub name: String,
    pub menu_type: String, // "Files (*)", "Folders", "Desktop Background", "Drives"
    pub registry_path: String,
    pub clsid: String,
    pub enabled: bool,
    pub is_system: bool,
}

pub fn get_context_menu_items() -> Vec<ContextMenuItem> {
    let mut items = Vec::new();

    let shellex_targets = [
        (r"*\shellex\ContextMenuHandlers", "Files (*)"),
        (r"Directory\shellex\ContextMenuHandlers", "Folders"),
        (r"Folder\shellex\ContextMenuHandlers", "Folders"),
        (
            r"Directory\Background\shellex\ContextMenuHandlers",
            "Desktop Background",
        ),
        (r"Drive\shellex\ContextMenuHandlers", "Drives"),
    ];

    let hkcr = RegKey::predef(HKEY_CLASSES_ROOT);

    for (subpath, type_label) in &shellex_targets {
        if let Ok(key) = hkcr.open_subkey_with_flags(subpath, KEY_READ) {
            for subkey_name in key.enum_keys().filter_map(|x| x.ok()) {
                let raw_clsid: String = key
                    .open_subkey_with_flags(&subkey_name, KEY_READ)
                    .and_then(|k| k.get_value(""))
                    .unwrap_or_default();

                let disabled_by_name = subkey_name.starts_with('-');
                let disabled_by_clsid = raw_clsid.starts_with("-{");
                let is_disabled = disabled_by_name || disabled_by_clsid;

                let clean_name = if disabled_by_name {
                    subkey_name[1..].to_string()
                } else {
                    subkey_name.clone()
                };

                let full_path = format!(r"HKCR\{}\{}", subpath, subkey_name);
                let low = clean_name.to_lowercase();
                let is_system = low.contains("windows")
                    || low.contains("sharing")
                    || low.contains("openwith")
                    || low.contains("encryption")
                    || low.contains("offline")
                    || clean_name.starts_with('{');

                items.push(ContextMenuItem {
                    id: format!("shellex:{}", full_path),
                    name: clean_name,
                    menu_type: (*type_label).to_string(),
                    registry_path: full_path,
                    clsid: raw_clsid,
                    enabled: !is_disabled,
                    is_system,
                });
            }
        }
    }

    // Also scan verb-based `shell` entries (e.g. "Open with Code", "Git Bash Here")
    let shell_targets = [
        (r"*\shell", "Files (*)"),
        (r"Directory\shell", "Folders"),
        (r"Directory\Background\shell", "Desktop Background"),
    ];

    for (subpath, type_label) in &shell_targets {
        if let Ok(key) = hkcr.open_subkey_with_flags(subpath, KEY_READ) {
            for verb_name in key.enum_keys().filter_map(|x| x.ok()) {
                if let Ok(verb_key) = key.open_subkey_with_flags(&verb_name, KEY_READ) {
                    let display: String = verb_key
                        .get_value("")
                        .or_else(|_| verb_key.get_value("MUIVerb"))
                        .unwrap_or_else(|_| verb_name.clone());
                    let has_legacy_disable = verb_key.get_raw_value("LegacyDisable").is_ok();
                    let full_path = format!(r"HKCR\{}\{}", subpath, verb_name);

                    let cmd_str: String = verb_key
                        .open_subkey_with_flags("command", KEY_READ)
                        .and_then(|ck| ck.get_value(""))
                        .unwrap_or_default();

                    let low = verb_name.to_lowercase();
                    let is_system = matches!(
                        low.as_str(),
                        "open"
                            | "edit"
                            | "print"
                            | "find"
                            | "explore"
                            | "properties"
                            | "cmd"
                            | "powershell"
                    );

                    items.push(ContextMenuItem {
                        id: format!("shell:{}", full_path),
                        name: display.replace('&', ""),
                        menu_type: (*type_label).to_string(),
                        registry_path: full_path,
                        clsid: if cmd_str.is_empty() {
                            "Shell Verb".to_string()
                        } else {
                            cmd_str
                        },
                        enabled: !has_legacy_disable,
                        is_system,
                    });
                }
            }
        }
    }

    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    items
}

pub fn toggle_context_menu_item(registry_path: &str, enable: bool) -> Result<String, String> {
    if !registry_path.starts_with(r"HKCR\") {
        return Err("Invalid registry path".into());
    }

    let rel_path = &registry_path[5..];
    let hkcr = RegKey::predef(HKEY_CLASSES_ROOT);

    // 1. Verb-based `shell` entries use Windows `LegacyDisable` value
    if rel_path.contains(r"\shell\") && !rel_path.contains(r"\shellex\") {
        let key = hkcr
            .open_subkey_with_flags(rel_path, KEY_READ | KEY_WRITE)
            .map_err(|e| format!("Cannot open shell verb key '{}': {}", rel_path, e))?;
        if enable {
            match key.delete_value("LegacyDisable") {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("Failed to enable shell item: {}", e)),
            }
        } else {
            key.set_value("LegacyDisable", &"")
                .map_err(|e| format!("Failed to disable shell item: {}", e))?;
        }
        return Ok(registry_path.to_string());
    }

    // 2. ShellEx ContextMenuHandlers: prefer toggling leading '-' on CLSID default value `{GUID}` -> `-{GUID}`
    let last_slash = rel_path
        .rfind('\\')
        .ok_or_else(|| "Malformed path".to_string())?;
    let parent_path = &rel_path[..last_slash];
    let current_name = &rel_path[last_slash + 1..];

    if let Ok(handler_key) = hkcr.open_subkey_with_flags(rel_path, KEY_READ | KEY_WRITE) {
        if let Ok(clsid) = handler_key.get_value::<String, _>("") {
            let trimmed = clsid.trim();
            if enable && trimmed.starts_with("-{") {
                handler_key
                    .set_value("", &&trimmed[1..])
                    .map_err(|e| format!("Failed to restore handler CLSID: {}", e))?;
                return Ok(registry_path.to_string());
            } else if !enable && trimmed.starts_with('{') {
                handler_key
                    .set_value("", &format!("-{}", trimmed))
                    .map_err(|e| format!("Failed to disable handler CLSID: {}", e))?;
                return Ok(registry_path.to_string());
            }
        }
    }

    // Fallback: subkey rename for entries keyed by GUID without default value
    let parent = hkcr
        .open_subkey_with_flags(parent_path, KEY_READ | KEY_WRITE)
        .map_err(|e| format!("Cannot open parent key '{}': {}", parent_path, e))?;

    let is_currently_disabled = current_name.starts_with('-');
    let new_name = if enable && is_currently_disabled {
        let target_name = &current_name[1..];
        copy_and_delete_subkey(&parent, current_name, target_name)?;
        target_name.to_string()
    } else if !enable && !is_currently_disabled {
        let target_name = format!("-{}", current_name);
        copy_and_delete_subkey(&parent, current_name, &target_name)?;
        target_name
    } else {
        current_name.to_string()
    };

    Ok(format!(r"HKCR\{}\{}", parent_path, new_name))
}

pub fn delete_context_menu_item(registry_path: &str) -> Result<(), String> {
    if !registry_path.starts_with(r"HKCR\") {
        return Err("Invalid registry path".into());
    }

    let rel_path = &registry_path[5..];
    if is_system_context_handler(rel_path) {
        return Err(
            "Refused to delete a built-in Windows context menu entry. \
             Uninstalling its owning application is the safe way to remove it."
                .into(),
        );
    }
    let last_slash = rel_path
        .rfind('\\')
        .ok_or_else(|| "Malformed path".to_string())?;
    let parent_path = &rel_path[..last_slash];
    let subkey_to_delete = &rel_path[last_slash + 1..];

    let hkcr = RegKey::predef(HKEY_CLASSES_ROOT);
    let parent = hkcr
        .open_subkey_with_flags(parent_path, KEY_WRITE)
        .map_err(|e| format!("Cannot open parent key '{}': {}", parent_path, e))?;

    parent
        .delete_subkey_all(subkey_to_delete)
        .map_err(|e| format!("Failed to delete context menu item: {}", e))
}

/// Returns true when the given HKCR context-menu handler is provided by Windows
/// itself. Deleting these would remove built-in Explorer functionality, so the
/// backend refuses even if the UI is bypassed.
fn is_system_context_handler(rel_path: &str) -> bool {
    let hkcr = RegKey::predef(HKEY_CLASSES_ROOT);
    let key = match hkcr.open_subkey_with_flags(rel_path, KEY_READ) {
        Ok(k) => k,
        Err(_) => return false,
    };

    let windir = std::env::var("WINDIR")
        .unwrap_or_else(|_| r"C:\Windows".to_string())
        .to_lowercase()
        .replace('/', "\\");

    // A bare module name is resolved from the Windows system directories, so it
    // is treated as system-owned. Third-party handlers normally register an
    // absolute path under Program Files/AppData.
    let is_system_module = |raw: &str| -> bool {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            return false;
        }
        let lower = trimmed.to_lowercase().replace('/', "\\");
        if !lower.contains('\\') {
            return true;
        }
        lower.starts_with(&windir)
    };

    // ShellEx handler: the key's default value is a CLSID pointing at a COM server.
    if let Ok(clsid) = key.get_value::<String, _>("") {
        let clsid = clsid.trim();
        if clsid.starts_with('{') {
            for server in ["InprocServer32", "LocalServer32"] {
                if let Ok(server_key) = hkcr
                    .open_subkey_with_flags(format!(r"CLSID\{}\{}", clsid, server), KEY_READ)
                {
                    if let Ok(module) = server_key.get_value::<String, _>("") {
                        if is_system_module(&module) {
                            return true;
                        }
                    }
                }
            }
        }
    }

    // Verb handler: `<rel_path>\command` holds the command line to run.
    if let Ok(cmd_key) = key.open_subkey_with_flags("command", KEY_READ) {
        if let Ok(cmd) = cmd_key.get_value::<String, _>("") {
            let exe = cmd
                .trim()
                .trim_start_matches('"')
                .split('"')
                .next()
                .unwrap_or("")
                .split_whitespace()
                .next()
                .unwrap_or("");
            if is_system_module(exe) {
                return true;
            }
        }
    }

    false
}

fn copy_subkey_recursive(src: &RegKey, dest: &RegKey) -> Result<(), String> {
    for (val_name, val_data) in src.enum_values().filter_map(|x| x.ok()) {
        dest.set_raw_value(&val_name, &val_data)
            .map_err(|e| format!("Failed copying registry value '{}': {}", val_name, e))?;
    }
    for sub_name in src.enum_keys().filter_map(|x| x.ok()) {
        let child_src = src
            .open_subkey_with_flags(&sub_name, KEY_READ)
            .map_err(|e| format!("Failed opening subkey '{}': {}", sub_name, e))?;
        let (child_dest, _) = dest
            .create_subkey_with_flags(&sub_name, KEY_WRITE)
            .map_err(|e| format!("Failed creating subkey '{}': {}", sub_name, e))?;
        copy_subkey_recursive(&child_src, &child_dest)?;
    }
    Ok(())
}

fn copy_and_delete_subkey(parent: &RegKey, from_name: &str, to_name: &str) -> Result<(), String> {
    let src = parent
        .open_subkey_with_flags(from_name, KEY_READ)
        .map_err(|e| format!("Failed to open '{}': {}", from_name, e))?;

    let (dest, _) = parent
        .create_subkey_with_flags(to_name, KEY_WRITE)
        .map_err(|e| format!("Failed to create '{}': {}", to_name, e))?;

    copy_subkey_recursive(&src, &dest)?;
    drop(src);
    drop(dest);

    parent
        .delete_subkey_all(from_name)
        .map_err(|e| format!("Failed to remove original key '{}': {}", from_name, e))?;
    Ok(())
}
