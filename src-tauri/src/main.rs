// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn ensure_administrator() {
    if !syntax_uninstaller_lib::modules::system_info::is_elevated() {
        if let Ok(current_exe) = std::env::current_exe() {
            let args: Vec<String> = std::env::args().skip(1).collect();
            let args_str = args.join(" ");

            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;

            let exe_wide: Vec<u16> = current_exe
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect();
            let args_wide: Vec<u16> = OsStr::new(&args_str).encode_wide().chain(Some(0)).collect();
            let verb_wide: Vec<u16> = OsStr::new("runas").encode_wide().chain(Some(0)).collect();

            #[link(name = "shell32")]
            extern "system" {
                fn ShellExecuteW(
                    hwnd: *mut std::ffi::c_void,
                    operation: *const u16,
                    file: *const u16,
                    parameters: *const u16,
                    directory: *const u16,
                    show_cmd: i32,
                ) -> isize;
            }

            let result = unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    verb_wide.as_ptr(),
                    exe_wide.as_ptr(),
                    if args_str.is_empty() {
                        std::ptr::null()
                    } else {
                        args_wide.as_ptr()
                    },
                    std::ptr::null(),
                    1, // SW_SHOWNORMAL
                )
            };

            // If ShellExecute triggered elevation successfully (result > 32), exit non-elevated instance
            if result > 32 {
                std::process::exit(0);
            }
        }
    }
}

#[cfg(windows)]
fn attach_parent_console_if_present() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Headless CLI batch mode:
/// Run `Syntax-Uninstaller.exe --cli --list` | `--scan-orphans` | `--uninstall <name> [--quiet] [--clean-leftovers] [--restore-point]`
fn try_run_cli_mode() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|a| a == "--cli" || a == "-c") {
        return None;
    }

    #[cfg(windows)]
    attach_parent_console_if_present();

    use syntax_uninstaller_lib::modules::{applications, leftover_scanner, uninstaller};

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Syntax Uninstaller CLI\n\
             Usage:\n\
               --cli --list                        List detected apps as JSON\n\
               --cli --scan-orphans                Scan Program Files orphans as JSON\n\
               --cli --uninstall <name> [opts]     Uninstall matching app\n\
                 --quiet                           Force silent mode + UI automatizer\n\
                 --clean-leftovers                 Sweep Aggressive leftovers after uninstall\n\
                 --restore-point                   Create Windows Restore Point beforehand"
        );
        return Some(0);
    }

    if args.iter().any(|a| a == "--list") {
        let apps = applications::get_installed_apps();
        println!(
            "{}",
            serde_json::to_string_pretty(&apps).unwrap_or_else(|_| "[]".to_string())
        );
        return Some(0);
    }

    if args.iter().any(|a| a == "--scan-orphans") {
        let orphans = leftover_scanner::scan_program_files_orphans();
        println!(
            "{}",
            serde_json::to_string_pretty(&orphans).unwrap_or_else(|_| "[]".to_string())
        );
        return Some(0);
    }

    if let Some(pos) = args.iter().position(|a| a == "--uninstall") {
        let Some(target_query) = args.get(pos + 1) else {
            eprintln!("Error: --uninstall requires an application name or id.");
            return Some(2);
        };
        let quiet = args.iter().any(|a| a == "--quiet");
        let clean = args.iter().any(|a| a == "--clean-leftovers");
        let restore = args.iter().any(|a| a == "--restore-point");

        let apps = applications::get_installed_apps();
        let query_low = target_query.to_lowercase();
        let Some(app) = apps.into_iter().find(|a| {
            a.id.eq_ignore_ascii_case(target_query) || a.name.to_lowercase().contains(&query_low)
        }) else {
            eprintln!("No matching application found for '{}'", target_query);
            return Some(1);
        };

        if restore {
            if let Err(e) = uninstaller::create_system_restore_point(&app.name) {
                eprintln!("Restore point skipped: {}", e);
            }
        }

        for p in uninstaller::check_running_processes(&app.name, &app.install_location) {
            let _ = uninstaller::kill_process_by_pid(p.pid);
        }

        let cmd = if quiet && !app.quiet_uninstall_string.is_empty() {
            &app.quiet_uninstall_string
        } else if !app.uninstall_string.is_empty() {
            &app.uninstall_string
        } else {
            &app.quiet_uninstall_string
        };

        if !cmd.is_empty() {
            match uninstaller::execute_uninstaller_command_with_options(cmd, quiet, quiet) {
                Ok(code) => println!("Uninstaller exited with code {}", code),
                Err(e) => {
                    eprintln!("Uninstall command error: {}", e);
                    return Some(1);
                }
            }
        }

        if clean {
            let leftovers = leftover_scanner::scan_application_leftovers(
                &app.name,
                &app.publisher,
                &app.install_location,
                "Aggressive",
            );
            let (removed, freed, _) = leftover_scanner::remove_leftovers_safely(&leftovers);
            println!("Removed {} leftover(s), freed {} bytes", removed, freed);
        }
        return Some(0);
    }

    eprintln!("Unknown --cli option. Pass --cli --help for usage.");
    Some(2)
}

fn main() {
    #[cfg(windows)]
    ensure_administrator();

    if let Some(exit_code) = try_run_cli_mode() {
        std::process::exit(exit_code);
    }

    syntax_uninstaller_lib::run();
}
