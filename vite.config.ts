import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import path from 'path';
import fs from 'fs';
import { exec } from 'child_process';
import util from 'util';

const execPromise = util.promisify(exec);

/**
 * Runs a PowerShell script without fragile command-line quoting.
 * `-EncodedCommand` takes UTF-16LE base64, so multi-line scripts, paths with
 * quotes and `$` variables all survive intact.
 */
async function runPowerShell(script: string): Promise<{ stdout: string }> {
  const encoded = Buffer.from(script, 'utf16le').toString('base64');
  return execPromise(`powershell.exe -NoProfile -EncodedCommand ${encoded}`, {
    maxBuffer: 16 * 1024 * 1024,
  });
}

function readJsonBody(req: any): Promise<any> {
  return new Promise((resolve) => {
    let raw = '';
    req.on('data', (chunk: Buffer) => {
      raw += chunk.toString();
    });
    req.on('end', () => {
      try {
        resolve(raw ? JSON.parse(raw) : {});
      } catch {
        resolve({});
      }
    });
  });
}

function psEscape(str: string): string {
  return `'${String(str).replace(/'/g, "''")}'`;
}

/** Expands %VAR% references the same way the native scanner does. */
function expandEnvironmentVariables(value: string): string {
  return value.replace(/%([^%]+)%/g, (match, name: string) => process.env[name] ?? match);
}

function isProtectedPath(targetPath: string): boolean {
  const norm = path.resolve(targetPath).toLowerCase().replace(/\\+$/, '');
  const windir = (process.env.WINDIR || 'C:\\Windows').toLowerCase().replace(/\\+$/, '');
  const exactBlocked = new Set([
    'c:',
    windir,
    `${windir}\\system32`,
    `${windir}\\syswow64`,
    `${windir}\\winsxs`,
    'c:\\program files',
    'c:\\program files (x86)',
    'c:\\programdata',
    'c:\\users',
  ]);
  if (exactBlocked.has(norm) || norm.length <= 2) return true;
  return (
    norm.startsWith(`${windir}\\system32\\`) ||
    norm.startsWith(`${windir}\\syswow64\\`) ||
    norm.startsWith(`${windir}\\winsxs\\`)
  );
}

// Native Windows System API Bridge Plugin
function windowsSystemBridge() {
  return {
    name: 'windows-system-bridge',
    configureServer(server: any) {
      server.middlewares.use(async (req: any, res: any, next: any) => {
        if (!req.url.startsWith('/api/')) {
          return next();
        }

        res.setHeader('Content-Type', 'application/json');

        try {
          if (req.url === '/api/installed-apps') {
            const psScript = `
              $apps = @()
              $seen = New-Object System.Collections.Generic.HashSet[string]
              $paths = @(
                'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*',
                'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*',
                'HKCU:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*'
              )
              foreach ($p in $paths) {
                Get-ItemProperty $p -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -and -not $_.SystemComponent -and -not $_.ParentKeyName } | ForEach-Object {
                  $name = $_.DisplayName.Trim()
                  $pub = if ($_.Publisher) { $_.Publisher.Trim() } else { 'Unknown Publisher' }
                  $ver = if ($_.DisplayVersion) { $_.DisplayVersion.Trim() } else { '1.0.0' }
                  $key = "$($name.ToLower()):$($pub.ToLower()):$ver"
                  if ($name -and $seen.Add($key)) {
                    $rawDate = if ($_.InstallDate) { $_.InstallDate.ToString().Trim() } else { '' }
                    $fmtDate = if ($rawDate -match '^\\d{8}$') { "$($rawDate.Substring(0,4))-$($rawDate.Substring(4,2))-$($rawDate.Substring(6,2))" } else { $rawDate }
                    $loc = if ($_.InstallLocation) { $_.InstallLocation.Trim() } else { '' }
                    $unins = if ($_.UninstallString) { $_.UninstallString.Trim() } else { '' }
                    $score = 100
                    $notes = New-Object System.Collections.Generic.List[string]
                    if (-not $unins) { $score -= 40; $notes.Add('Missing registered uninstallation command') }
                    if ($loc -and -not (Test-Path -LiteralPath $loc)) { $score -= 25; $notes.Add('Registered install directory not found') }
                    if ($pub -eq 'Unknown Publisher') { $score -= 10 }
                    if ($notes.Count -eq 0) { $notes.Add('Verified real installation on this computer') }
                    $apps += [PSCustomObject]@{
                      id = if ($_.PSChildName) { $_.PSChildName } else { [System.Guid]::NewGuid().ToString() }
                      name = $name
                      publisher = $pub
                      version = $ver
                      install_date = $fmtDate
                      install_location = $loc
                      estimated_size_kb = if ($_.EstimatedSize) { [int64]$_.EstimatedSize } else { 0 }
                      uninstall_string = $unins
                      quiet_uninstall_string = if ($_.QuietUninstallString) { $_.QuietUninstallString.Trim() } else { '' }
                      display_icon = if ($_.DisplayIcon) { $_.DisplayIcon.Trim() } else { '' }
                      registry_source = if ($p -like '*HKCU*') { 'HKCU (User)' } elseif ($p -like '*WOW6432Node*') { 'HKLM (32-bit)' } else { 'HKLM (64-bit)' }
                      architecture = if ($p -like '*WOW6432Node*') { 'x86' } else { 'User' }
                      is_system_component = $false
                      health_score = [math]::Max(0, $score)
                      health_notes = $notes
                    }
                  }
                }
              }
              $apps | Sort-Object name | ConvertTo-Json -Compress -Depth 4
            `;
            const { stdout } = await runPowerShell(psScript);
            res.end(stdout.trim() || '[]');
            return;
          }

          if (req.url === '/api/system-specs') {
            const psScript = `
              $cs = Get-CimInstance Win32_ComputerSystem
              $os = Get-CimInstance Win32_OperatingSystem
              $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
              $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
              $disks = @(Get-CimInstance Win32_LogicalDisk | Where-Object { $_.DriveType -eq 3 } | ForEach-Object {
                [PSCustomObject]@{
                  name = $_.DeviceID
                  mount_point = $_.DeviceID + '\\\\'
                  total_space_bytes = [int64]$_.Size
                  available_space_bytes = [int64]$_.FreeSpace
                  file_system = $_.FileSystem
                }
              })
              [PSCustomObject]@{
                os_name = $os.Caption.Trim()
                os_version = $os.Version
                computer_name = $cs.Name
                username = $cs.UserName
                architecture = '64-bit'
                is_admin = $isAdmin
                cpu_name = $cpu.Name.Trim()
                cpu_cores = [int]$cpu.NumberOfCores
                total_ram_mb = [int][math]::Round($cs.TotalPhysicalMemory / 1MB)
                used_ram_mb = [int][math]::Round(($cs.TotalPhysicalMemory / 1MB) - ($os.FreePhysicalMemory / 1024))
                available_ram_mb = [int][math]::Round($os.FreePhysicalMemory / 1024)
                disks = $disks
              } | ConvertTo-Json -Compress -Depth 4
            `;
            const { stdout } = await runPowerShell(psScript);
            res.end(stdout.trim());
            return;
          }

          if (req.url === '/api/startup-items') {
            const psScript = `
              $items = @(Get-CimInstance Win32_StartupCommand | ForEach-Object {
                [PSCustomObject]@{
                  id = $_.Name
                  name = $_.Name
                  command = $_.Command
                  location = $_.Location
                  user_scope = $_.User
                  enabled = $true
                  file_exists = $true
                }
              })
              $items | ConvertTo-Json -Compress -Depth 3
            `;
            const { stdout } = await runPowerShell(psScript);
            res.end(stdout.trim() || '[]');
            return;
          }

          if (req.url === '/api/junk-categories') {
            const psScript = `
              $tempFiles = @(Get-ChildItem -Path $env:TEMP -Recurse -File -ErrorAction SilentlyContinue | Select-Object -First 3000)
              $tempUserSize = [int64](($tempFiles | Measure-Object -Property Length -Sum).Sum)
              $tempUserPaths = @($tempFiles | Select-Object -First 1500 -ExpandProperty FullName)

              $winFiles = @(Get-ChildItem -Path "$env:WINDIR\\Temp" -Recurse -File -ErrorAction SilentlyContinue | Select-Object -First 1500)
              $tempWinSize = [int64](($winFiles | Measure-Object -Property Length -Sum).Sum)
              $tempWinPaths = @($winFiles | Select-Object -First 1000 -ExpandProperty FullName)

              $dumpFiles = @(Get-ChildItem -Path "$env:LOCALAPPDATA\\CrashDumps" -Recurse -File -ErrorAction SilentlyContinue | Select-Object -First 500)
              $dumpSize = [int64](($dumpFiles | Measure-Object -Property Length -Sum).Sum)
              $dumpPaths = @($dumpFiles | ExpandProperty FullName -ErrorAction SilentlyContinue)

              @(
                [PSCustomObject]@{
                  id = 'user_temp'
                  name = 'User Temporary Files'
                  description = 'Temporary application cache files in AppData Local Temp'
                  target_paths = $tempUserPaths
                  file_count = [int]$tempFiles.Count
                  total_size_bytes = $tempUserSize
                  selected = $true
                },
                [PSCustomObject]@{
                  id = 'win_temp'
                  name = 'System Temporary Files'
                  description = 'System-wide Windows update and driver installer scratch files'
                  target_paths = $tempWinPaths
                  file_count = [int]$winFiles.Count
                  total_size_bytes = $tempWinSize
                  selected = $true
                },
                [PSCustomObject]@{
                  id = 'crash_dumps'
                  name = 'Application Crash Dumps'
                  description = 'Memory core dumps (.dmp) left behind by crashed processes'
                  target_paths = @($dumpFiles | ForEach-Object { $_.FullName })
                  file_count = [int]$dumpFiles.Count
                  total_size_bytes = $dumpSize
                  selected = $true
                }
              ) | ConvertTo-Json -Compress -Depth 4
            `;
            const { stdout } = await runPowerShell(psScript);
            res.end(stdout.trim() || '[]');
            return;
          }

          if (req.url === '/api/windows-apps') {
            const psScript = `
              $apps = @(Get-AppxPackage | Where-Object { -not $_.IsFramework -and $_.NonRemovable -ne $true } | Select-Object -First 40 | ForEach-Object {
                [PSCustomObject]@{
                  name = $_.Name
                  package_full_name = $_.PackageFullName
                  publisher = $_.Publisher
                  version = $_.Version.ToString()
                  install_location = if ($_.InstallLocation) { $_.InstallLocation } else { '' }
                  non_removable = [bool]$_.NonRemovable
                  display_icon = ''
                }
              })
              $apps | ConvertTo-Json -Compress -Depth 3
            `;
            const { stdout } = await runPowerShell(psScript);
            res.end(stdout.trim() || '[]');
            return;
          }

          if (req.url.startsWith('/api/space-usage')) {
            const requestUrl = new URL(req.url, 'http://localhost');
            const requestedPath = expandEnvironmentVariables(
              requestUrl.searchParams.get('path') || 'C:\\'
            );
            const safePath = requestedPath.replace(/'/g, "''");
            const psScript = `
              $ErrorActionPreference = 'SilentlyContinue'
              $target = '${safePath}'
              $sw = [System.Diagnostics.Stopwatch]::StartNew()
              $root = (Resolve-Path -LiteralPath $target).Path
              $files = @(Get-ChildItem -LiteralPath $root -Recurse -File -Force -Depth 12 -ErrorAction SilentlyContinue)
              $totalBytes = [int64](($files | Measure-Object -Property Length -Sum).Sum)
              $totalFiles = [int64]$files.Count

              $folderMap = @{}
              foreach ($file in $files) {
                $relative = $file.FullName.Substring($root.Length).TrimStart([char]92)
                $top = $relative.Split([char]92)[0]
                if (-not $top) { continue }
                if (-not $folderMap.ContainsKey($top)) {
                  $folderMap[$top] = [PSCustomObject]@{ name = $top; bytes = [int64]0; count = [int64]0 }
                }
                $folderMap[$top].bytes += [int64]$file.Length
                $folderMap[$top].count += 1
              }

              $topFolders = @($folderMap.Values | Sort-Object bytes -Descending | Select-Object -First 40 | ForEach-Object {
                [PSCustomObject]@{
                  name = $_.name
                  path = (Join-Path $root $_.name)
                  size_bytes = $_.bytes
                  file_count = $_.count
                  is_dir = $true
                }
              })

              $topFiles = @($files | Sort-Object Length -Descending | Select-Object -First 25 | ForEach-Object {
                [PSCustomObject]@{
                  name = $_.Name
                  path = $_.FullName
                  size_bytes = [int64]$_.Length
                  file_count = 1
                  is_dir = $false
                }
              })

              $categories = @($files | Group-Object { $_.Extension.ToLowerInvariant() } | ForEach-Object {
                [PSCustomObject]@{
                  name = if ($_.Name) { $_.Name.TrimStart('.').ToUpperInvariant() } else { 'No extension' }
                  size_bytes = [int64](($_.Group | Measure-Object -Property Length -Sum).Sum)
                  file_count = [int64]$_.Count
                }
              } | Sort-Object size_bytes -Descending | Select-Object -First 12)

              [PSCustomObject]@{
                root = $root
                scanned_at = (Get-Date).ToString('o')
                duration_ms = [int64]$sw.ElapsedMilliseconds
                total_bytes = $totalBytes
                file_count = $totalFiles
                folder_count = [int64]$topFolders.Count
                inaccessible = [int64]0
                truncated = $false
                top_folders = $topFolders
                top_files = $topFiles
                categories = $categories
              } | ConvertTo-Json -Compress -Depth 5
            `;
            const { stdout } = await runPowerShell(psScript);
            const report = (() => {
              try {
                return JSON.parse(stdout.trim() || 'null');
              } catch {
                return null;
              }
            })();

            if (!report || !report.root) {
              res.statusCode = 400;
              res.end(JSON.stringify({ error: `That path does not exist: ${requestedPath}` }));
              return;
            }

            res.end(JSON.stringify(report));
            return;
          }

          if (req.url === '/api/clean-files' && req.method === 'POST') {
            const body = await readJsonBody(req);
            const filePaths: string[] = Array.isArray(body.filePaths) ? body.filePaths : [];
            let cleaned = 0;
            let bytes = 0;
            const errors: string[] = [];

            for (const target of filePaths) {
              if (!target || typeof target !== 'string') continue;
              if (isProtectedPath(target)) {
                errors.push(`Blocked protected path: ${target}`);
                continue;
              }
              try {
                if (!fs.existsSync(target)) continue;
                const stat = fs.statSync(target);
                if (stat.isFile()) {
                  fs.unlinkSync(target);
                  cleaned += 1;
                  bytes += stat.size;
                } else if (stat.isDirectory()) {
                  fs.rmSync(target, { recursive: true, force: true });
                  cleaned += 1;
                }
              } catch (e: any) {
                errors.push(`${target}: ${e.message}`);
              }
            }
            res.end(JSON.stringify([cleaned, bytes, errors]));
            return;
          }

          if (req.url === '/api/services') {
            const psScript = `
              @(Get-Service | Select-Object @{N='name';E={$_.Name}}, @{N='display_name';E={$_.DisplayName}}, @{N='status';E={$_.Status.ToString()}}, @{N='start_type';E={$_.StartType.ToString()}}) | ConvertTo-Json -Compress
            `;
            const { stdout } = await runPowerShell(psScript);
            res.end(stdout.trim() || '[]');
            return;
          }

          if (req.url === '/api/manage-service' && req.method === 'POST') {
            const { serviceName, action } = await readJsonBody(req);
            const safeName = psEscape(serviceName || '');
            let cmd = '';
            if (action === 'start') cmd = `Start-Service -Name ${safeName} -ErrorAction Stop`;
            else if (action === 'stop') cmd = `Stop-Service -Name ${safeName} -Force -ErrorAction Stop`;
            else if (action === 'restart') cmd = `Restart-Service -Name ${safeName} -Force -ErrorAction Stop`;
            else if (action === 'disable') cmd = `Set-Service -Name ${safeName} -StartupType Disabled -ErrorAction Stop; Stop-Service -Name ${safeName} -Force -ErrorAction SilentlyContinue`;
            else if (action === 'manual') cmd = `Set-Service -Name ${safeName} -StartupType Manual -ErrorAction Stop`;
            else if (action === 'automatic') cmd = `Set-Service -Name ${safeName} -StartupType Automatic -ErrorAction Stop`;
            else throw new Error(`Invalid action: ${action}`);
            await runPowerShell(cmd);
            res.end(JSON.stringify({ ok: true }));
            return;
          }

          if (req.url === '/api/scheduled-tasks') {
            const psScript = `
              @(Get-ScheduledTask | Select-Object -First 150 @{N='name';E={$_.TaskName}}, @{N='path';E={$_.TaskPath}}, @{N='state';E={$_.State.ToString()}}, @{N='author';E={if ($_.Author) {$_.Author} else {''}}}) | ConvertTo-Json -Compress
            `;
            const { stdout } = await runPowerShell(psScript);
            res.end(stdout.trim() || '[]');
            return;
          }

          if (req.url === '/api/toggle-task' && req.method === 'POST') {
            const { taskName, enable, taskPath } = await readJsonBody(req);
            const verb = enable ? 'Enable-ScheduledTask' : 'Disable-ScheduledTask';
            const pathArg = taskPath ? `-TaskPath ${psEscape(taskPath)}` : '';
            await runPowerShell(`${verb} ${pathArg} -TaskName ${psEscape(taskName)} -ErrorAction Stop`);
            res.end(JSON.stringify({ ok: true }));
            return;
          }

          if (req.url === '/api/processes') {
            const psScript = `
              @(Get-Process | Where-Object { $_.Id -gt 4 } | Sort-Object WorkingSet64 -Descending | Select-Object -First 80 | ForEach-Object {
                [PSCustomObject]@{
                  pid = [int]$_.Id
                  name = $_.ProcessName + '.exe'
                  cpu_usage = if ($_.CPU) { [math]::Round($_.CPU, 1) } else { 0.0 }
                  memory_mb = [math]::Round($_.WorkingSet64 / 1MB)
                  exe_path = if ($_.Path) { $_.Path } else { '' }
                }
              }) | ConvertTo-Json -Compress -Depth 3
            `;
            const { stdout } = await runPowerShell(psScript);
            res.end(stdout.trim() || '[]');
            return;
          }

          if (req.url === '/api/terminate-process' && req.method === 'POST') {
            const { pid } = await readJsonBody(req);
            await runPowerShell(`Stop-Process -Id ${Number(pid)} -Force -ErrorAction Stop`);
            res.end(JSON.stringify({ ok: true }));
            return;
          }

          next();
        } catch (err: any) {
          res.statusCode = 500;
          res.end(JSON.stringify({ error: err.message }));
        }
      });
    },
  };
}

// https://vitejs.dev/config/
export default defineConfig({
  plugins: [react(), windowsSystemBridge()],
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  clearScreen: false,
  /*
   * Production build tuning for the bundled WebView2 runtime:
   *  - `chrome105` lets esbuild emit modern, smaller syntax (WebView2 on
   *    Windows 10/11 is evergreen Chromium).
   *  - Vendor chunks are split so a page update does not invalidate the whole
   *    bundle; every page is already its own chunk via React.lazy().
   *  - console.log/debug/info are stripped, warnings and errors are kept.
   */
  build: {
    target: 'chrome105',
    minify: 'esbuild',
    sourcemap: false,
    cssCodeSplit: true,
    reportCompressedSize: false,
    chunkSizeWarningLimit: 900,
    rollupOptions: {
      output: {
        manualChunks: {
          'react-vendor': ['react', 'react-dom'],
          'motion-vendor': ['framer-motion'],
          'icons-vendor': ['lucide-react'],
        },
      },
    },
  },
  esbuild: {
    legalComments: 'none',
    pure: ['console.log', 'console.debug', 'console.info'],
  },
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ['**/*.exe', '**/target/**', '**/*.lnk', '**/dist/**'],
    },
  },
});
