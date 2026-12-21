# Syntax Uninstaller

> **"Uninstall Clean. Maintain Smart. Stay in Control."**  
> **v1.2.0** · Product of [syntaxsphere](https://syntaxsphere.in)

<p align="center">
  <img src="./public/logo.png" alt="Syntax Uninstaller Logo" width="128" />
</p>

**Syntax Uninstaller** is a lightweight, native Windows software uninstaller, deep leftover cleaner, privacy debloater, and system optimization desktop app built with **Tauri 2**, **Rust**, **React 19**, **TypeScript**, **Tailwind CSS**, and embedded **SQLite**.

> **Brand assets:** [`src/assets/icon-master.png`](./src/assets/icon-master.png) is the 1024×1024 transparent 3D master emblem. Run `python scripts/generate_icons.py` after updating it to regenerate `public/logo.png` and every icon in `src-tauri/icons/` (including `icon.ico`).

---

## Key Highlights

- **Launches Straight Into Uninstalling**: Clean, distraction-free sidebar starting directly on **Uninstall Apps**, paired with **Junk Cleaner**, **Startup Manager**, **Software Updater**, **Privacy Debloater**, **Tools & Recovery**, **Settings**, and **About**.
- **Fixed Half-Screen Rounded Window**: Frameless transparent window sized proportionally to half of your main display with smooth rounded corners (`rounded-2xl`).
- **True Native Windows App & File Icons**: Extracts genuine multi-resolution Windows icons (`PrivateExtractIconsW`, `SHGetFileInfoW`, `.lnk` / `.ico` / MSI ProductIcon / AppX manifest lookup) with mask-aware transparency.
- **Deep 3-Tier Leftover Scanner**: Evaluates remaining files, folders, and registry keys across `Safe`, `Moderate`, and `Advanced` tiers using confidence scoring, publisher/install-path correlation, and Windows Restart Manager unlocking before deletion.
- **Optional System Restore Protection**: Choose whether to create a Windows System Restore Point per uninstallation, plus automatic `.REG` hive backups before registry cleanup.
- **Low-Resource UI Mode & Themes**: Full **Dark**, **Light**, and **Match Windows** themes with High Contrast and **Simple Low-Resource UI Mode** to minimize RAM/CPU usage.
- **Zero Console Windows**: Background PowerShell/system utilities execute with `CREATE_NO_WINDOW` (`0x0800_0000`) so scans never flash terminal windows.
- **In-App Silent Auto-Updater**: Checks your release manifest and downloads, silently installs (`/S`), replaces old binaries, cleans temporary setup files, and relaunches automatically inside the app.

### Performance Highlights

- Native **Windows Services** enumeration via Win32 Service Control Manager API (`windows-sys`) and **Scheduled Tasks** via Task Scheduler COM bindings (`windows`), avoiding per-scan PowerShell spawns.
- Parallel junk, Windows, browser, and Office cache scanning with short TTL caching and targeted write invalidation.
- Single-extraction icon cache deduplicated across lists and running processes.
- Lazy per-page JavaScript code-splitting so heavy scans only run when visiting a module.

---

## Modules Overview

| Section | Module | Core Functionality |
| :--- | :--- | :--- |
| **SIDEBAR** | **Uninstall Apps** (`all-programs`) | Full desktop + Store app list with native icons, health scoring, filters, and deep leftover purge |
| | **Junk Cleaner** (`junk-cleaner`) | Sweeps user/system temp files, crash dumps, and error reports safely |
| | **Startup Manager** (`startup-manager`) | Enable/disable Registry Run keys and Startup folder entries |
| | **Software Updater** (`software-updater`) | Detects outdated packages via `winget` and applies silent background updates |
| | **Privacy Debloater** (`privacy-debloater`) | Disables telemetry, unnecessary background services, and AI bloatware |
| | **Tools & Recovery** (`toolbox`) | Unified searchable directory of uninstallation, cleanup, management, and recovery tools |
| **UNINSTALLER** | **Stuck Apps / Forced Uninstall** (`forced-uninstall`) | Purges broken or corrupted apps whose standard uninstaller is missing |
| | **Batch Uninstall** (`multiple-uninstall`) | Sequential queue uninstallation for multiple apps without installer collisions |
| | **Hunter Mode** (`hunter-mode`) | Crosshair window picker to identify any open window's process and remove its app |
| | **Removal Logs** (`logs-database`) | Embedded SQLite database of uninstallation detection rules and silent switches |
| **CLEAN & PRIVACY** | **Windows Privacy** (`windows-cleaner`) | Cleans Explorer caches, Run MRU, and recent document traces |
| | **Browser Cache** (`browser-cleaner`) | Clears caches and temporary data across supported browsers |
| | **Office Clutter** (`office-cleaner`) | Purges Office sync caches (`OfficeFileCache`) without touching documents |
| | **Deleted-File Wiper** (`evidence-remover`) | Overwrites free disk space to prevent recovery of deleted files |
| | **File Shredder** (`secure-delete`) | Multi-pass file/folder destruction beyond standard deletion |
| **OPTIMIZATION** | **Right-Click Menu** (`context-menu`) | Inspects and toggles File Explorer context-menu shell handlers |
| | **Running Apps** (`process-manager`) | Live CPU/memory process inspector with safe process termination |
| | **Windows Services** (`services-manager`) | Start, stop, restart, and inspect Win32 services |
| | **Scheduled Tasks** (`scheduled-tasks`) | Audit, enable, and disable Windows Task Scheduler jobs |
| **RECOVERY** | **Locked Files** (`file-unlocker`) | Identifies file-locking processes and schedules deletion on reboot when needed |
| | **Backup & Restore** (`backup-manager`) | Manage exported `.REG` backups and Windows restore snapshots |
| | **PC Specs** (`system-info`) | OS build, CPU, RAM, and drive volume diagnostics |
| **GENERAL** | **Notifications**, **Settings**, **About** | Activity log, theme/scanner preferences, and product info |

---

## Technology Stack

- **Desktop Framework**: Tauri 2
- **Backend**: Rust (`rusqlite`, `winreg`, `sysinfo`, `chrono`, `uuid`, `walkdir`, `windows`, `windows-sys`)
- **Frontend**: React 19, TypeScript, Vite, Tailwind CSS, Lucide React, Framer Motion
- **Target OS**: Windows 10 & Windows 11 (64-bit)

---

## Getting Started

### Prerequisites

1. **Node.js**: v18+ (v22+ recommended)
2. **Rust**: Stable toolchain (`x86_64-pc-windows-gnu` or `x86_64-pc-windows-msvc`)
3. **C++ / MinGW Build Tools**: WinLibs MinGW-w64 or Visual Studio C++ Build Tools

### Development & Build

```powershell
# Install dependencies
npm install

# Run frontend type-check & production bundle
npm run build

# Run core verification suite
node tests/test_uninstaller_core.js

# Run desktop app in development mode
npm run tauri dev

# Build production executable & NSIS installer
powershell -ExecutionPolicy Bypass -File .\scripts\build.ps1
```

### Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + K` | Open Command Palette (search tools) |
| `Ctrl + R` | Refresh / re-scan current view |
| `↑ / ↓` | Navigate search results |
| `Enter` | Open selected tool |
| `Esc` | Close search or modal |

---

## Safety Architecture

1. **Protected System Boundaries**: The leftover scanner and cleaner block operations against protected Windows directories (`C:\Windows`, `System32`) and drive roots.
2. **Pre-Action Safeguards**: Optional per-uninstall Windows System Restore Points and `.REG` registry backups before destructive registry cleanup.
3. **Allowlisted IPC**: Frontend-to-backend communication uses strictly typed Tauri command handlers.

---

## License

Proprietary — Product of **syntaxsphere** (`https://syntaxsphere.in`). All rights reserved.
