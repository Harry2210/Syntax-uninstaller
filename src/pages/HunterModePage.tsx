import React, { useEffect, useState } from 'react';
import { Crosshair, Target, Trash2, Power } from 'lucide-react';
import { api } from '../services/api';
import { ProcessInfo, UninstallResult } from '../types';
import { ConfirmationDialog } from '../components/common/ConfirmationDialog';
import { ApplicationIcon } from '../components/common/ApplicationIcon';

interface HunterModePageProps {
  onLogNotification: (title: string, message: string, level: 'info' | 'success' | 'warning' | 'error') => void;
}

interface DetectedWindow {
  title: string;
  processName: string;
  pid: number;
  exePath: string;
  memoryMb: number;
}

const SYSTEM_PROCESS_EXCLUSIONS = new Set([
  'system',
  'idle',
  'registry',
  'smss.exe',
  'csrss.exe',
  'wininit.exe',
  'services.exe',
  'lsass.exe',
  'winlogon.exe',
  'dwm.exe',
  'svchost.exe',
  'explorer.exe',
  'fontdrvhost.exe',
  'memory compression',
  'sihost.exe',
  'ctfmon.exe',
  'taskhostw.exe',
  'runtimebroker.exe',
  'searchhost.exe',
  'searchapp.exe',
  'startmenuexperiencehost.exe',
  'shellexperiencehost.exe',
  'textinputhost.exe',
  'applicationframehost.exe',
  'lockapp.exe',
  'logonui.exe',
  'userinit.exe',
  'dllhost.exe',
  'wmiprvse.exe',
  'spoolsv.exe',
  'securityhealthservice.exe',
  'msmpeng.exe',
  'nissrv.exe',
  'smartscreen.exe',
]);

function toDetectedWindow(proc: ProcessInfo): DetectedWindow {
  const cleanTitle = proc.name.replace(/\.exe$/i, '');
  return {
    title: `${cleanTitle} — Active Process`,
    processName: proc.name,
    pid: proc.pid,
    exePath: proc.exe_path || proc.name,
    memoryMb: proc.memory_mb,
  };
}

export const HunterModePage: React.FC<HunterModePageProps> = ({ onLogNotification }) => {
  const [isAiming, setIsAiming] = useState(false);
  const [candidates, setCandidates] = useState<ProcessInfo[]>([]);
  const [target, setTarget] = useState<DetectedWindow | null>(null);
  const [confirmKill, setConfirmKill] = useState(false);
  const [confirmPurge, setConfirmPurge] = useState(false);
  const [isPurging, setIsPurging] = useState(false);

  const loadCandidates = async () => {
    try {
      const list = await api.getProcesses();
      const userProcs = list.filter(
        (p) =>
          p.pid > 4 &&
          p.exe_path &&
          !SYSTEM_PROCESS_EXCLUSIONS.has(p.name.toLowerCase()) &&
          !p.name.toLowerCase().includes('syntax-uninstaller')
      );
      setCandidates(userProcs);
      return userProcs;
    } catch {
      return [];
    }
  };

  useEffect(() => {
    loadCandidates().then((list) => {
      if (list.length > 0 && !target) {
        setTarget(toDetectedWindow(list[0]));
      }
    });
  }, []);

  const acquireLiveTarget = async () => {
    setIsAiming(true);
    try {
      const list = await loadCandidates();
      if (list.length === 0) {
        onLogNotification('No Active Targets', 'No user application processes found to lock onto.', 'info');
        return;
      }
      const nextIdx = target
        ? (list.findIndex((p) => p.pid === target.pid) + 1) % list.length
        : 0;
      const chosen = toDetectedWindow(list[nextIdx]);
      setTarget(chosen);
      onLogNotification('Target Locked', `Identified live process: ${chosen.processName} (PID ${chosen.pid})`, 'info');
    } finally {
      setIsAiming(false);
    }
  };

  const handleKillProcess = async () => {
    if (!target) return;
    setConfirmKill(false);
    try {
      await api.terminateProcess(target.pid);
      onLogNotification('Process Terminated', `Killed PID ${target.pid} (${target.processName})`, 'warning');
      setTarget(null);
      loadCandidates();
    } catch (e: any) {
      onLogNotification('Termination Failed', e?.message || String(e), 'error');
    }
  };

  const handlePurgeProgram = async () => {
    if (!target) return;
    setConfirmPurge(false);
    setIsPurging(true);
    try {
      await api.terminateProcess(target.pid).catch(() => {});
      const stem = target.processName.replace(/\.exe$/i, '').toLowerCase();
      const exeLower = target.exePath.toLowerCase();
      const apps = await api.getInstalledApps().catch(() => []);
      const matchedApp = apps.find(
        (a) =>
          (a.install_location && exeLower.startsWith(a.install_location.toLowerCase())) ||
          a.name.toLowerCase().includes(stem)
      );

      if (matchedApp) {
        const cmd = matchedApp.quiet_uninstall_string || matchedApp.uninstall_string;
        let result: UninstallResult;
        if (cmd && cmd.trim().length > 0) {
          result = await api.runUninstaller(cmd, matchedApp.name, matchedApp.install_location);
        } else {
          result = await api.forceUninstall(matchedApp.name, matchedApp.install_location);
        }
        onLogNotification(
          'Source Program Purged',
          `Uninstalled ${matchedApp.name}. ${result.leftovers_removed} leftover item(s) removed, ${(result.bytes_freed / (1024 * 1024)).toFixed(1)} MB freed.${result.reboot_required ? ' A reboot is required for locked files.' : ''}`,
          'success'
        );
      } else {
        const parentDir = target.exePath.includes('\\')
          ? target.exePath.slice(0, target.exePath.lastIndexOf('\\'))
          : '';
        const result = await api.forceUninstall(stem, parentDir);
        onLogNotification(
          'Process & Leftovers Purged',
          `Scanned '${stem}'. ${result.leftovers_removed} item(s) removed, ${(result.bytes_freed / (1024 * 1024)).toFixed(1)} MB freed.${result.reboot_required ? ' A reboot is required for locked files.' : ''}`,
          'success'
        );
      }
      setTarget(null);
      loadCandidates();
    } catch (e: any) {
      onLogNotification('Purge Error', e?.message || String(e), 'error');
    } finally {
      setIsPurging(false);
    }
  };

  return (
    <div className="space-y-6 pb-12 animate-fade-in max-w-4xl">
      {/* Banner */}
      <div className="p-5 bg-card border border-border rounded-2xl flex flex-col sm:flex-row items-center justify-between gap-4">
        <div className="flex items-center space-x-3.5">
          <div className="p-3 bg-secondary/15 text-secondary rounded-2xl relative">
            <Crosshair className="w-6 h-6 animate-pulse" />
          </div>
          <div>
            <h3 className="text-sm font-bold text-text-primary">Syntax Hunter Mode</h3>
            <p className="text-xs text-text-muted mt-0.5 max-w-lg">
              Lock onto any active desktop application process to identify its source binary, PID, and execute surgical termination or deep uninstallation.
            </p>
          </div>
        </div>

        <button
          onClick={acquireLiveTarget}
          disabled={isAiming || isPurging}
          className={`flex items-center space-x-2 px-5 py-2.5 rounded-xl text-xs font-bold transition-all shadow-lg ${
            isAiming
              ? 'bg-primary text-white animate-pulse shadow-primary/30'
              : 'bg-secondary hover:bg-secondary-hover text-background'
          }`}
        >
          <Target className={`w-4 h-4 ${isAiming ? 'animate-spin' : ''}`} />
          <span>{isAiming ? 'Scanning Live Processes...' : 'Engage Hunter Crosshair'}</span>
        </button>
      </div>

      {/* Quick Target Selector */}
      {candidates.length > 0 && (
        <div className="flex items-center gap-2 overflow-x-auto pb-1">
          <span className="text-[11px] text-text-muted font-medium flex-shrink-0">Live Targets:</span>
          {candidates.slice(0, 12).map((proc) => (
            <button
              key={proc.pid}
              onClick={() => setTarget(toDetectedWindow(proc))}
              className={`px-2.5 py-1 rounded-lg border text-[11px] font-mono whitespace-nowrap transition-colors ${
                target?.pid === proc.pid
                  ? 'bg-primary/20 border-primary text-primary font-bold'
                  : 'bg-card border-border text-text-secondary hover:text-text-primary'
              }`}
            >
              {proc.name} ({proc.pid})
            </button>
          ))}
        </div>
      )}

      {/* High-Tech HUD Animation Area */}
      <div className="p-8 bg-card border border-border rounded-2xl flex flex-col items-center justify-center relative overflow-hidden">
        <div className="absolute inset-0 bg-[radial-gradient(#283448_1px,transparent_1px)] [background-size:16px_16px] opacity-40 pointer-events-none" />

        <div className="relative w-48 h-48 flex items-center justify-center">
          <div className="absolute inset-0 rounded-full border border-dashed border-primary/40 animate-hud-spin-cw" />
          <div className="absolute inset-4 rounded-full border border-secondary/30 border-t-secondary animate-hud-spin-ccw" />
          <div className={`absolute inset-8 rounded-full border border-primary/20 ${isAiming ? 'animate-ping' : ''}`} />

          <div className="absolute inset-x-0 top-1/2 h-px bg-secondary/40" />
          <div className="absolute inset-y-0 left-1/2 w-px bg-secondary/40" />

          <div className="relative z-10 flex flex-col items-center justify-center p-3 rounded-2xl bg-surface/80 backdrop-blur-md border border-border shadow-xl">
            {target ? (
              <ApplicationIcon name={target.processName} iconPath={target.exePath} size="lg" />
            ) : (
              <Target className="w-10 h-10 text-text-muted" />
            )}
          </div>
        </div>

        <p className="text-xs font-mono text-text-muted mt-4">
          {isAiming ? (
            <span className="text-secondary font-bold animate-pulse">ACQUIRING LIVE PROCESS HANDLE...</span>
          ) : target ? (
            <span className="text-text-primary font-semibold">TARGET LOCKED: {target.processName} (PID {target.pid})</span>
          ) : (
            <span>STANDBY — ENGAGE CROSSHAIR TO LOCK ON PROCESS</span>
          )}
        </p>
      </div>

      {/* Target Inspection Card */}
      {target && (
        <div className="bg-card border border-border rounded-2xl p-6 space-y-5">
          <div className="flex items-center justify-between border-b border-border pb-4">
            <div className="flex items-center space-x-3">
              <ApplicationIcon name={target.processName} iconPath={target.exePath} size="md" />
              <div>
                <h4 className="text-sm font-bold text-text-primary">{target.title}</h4>
                <p className="text-[11px] text-text-muted font-mono">{target.processName}</p>
              </div>
            </div>
            <span className="text-xs font-mono px-2.5 py-1 rounded bg-surface border border-border text-secondary font-bold">
              PID {target.pid} • {target.memoryMb} MB
            </span>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-2 gap-4 text-xs">
            <div className="p-3 bg-surface rounded-xl border border-border">
              <span className="text-text-muted text-[10px] uppercase font-mono">Process Executable</span>
              <p className="font-semibold text-text-primary mt-0.5 font-mono truncate">{target.exePath}</p>
            </div>
            <div className="p-3 bg-surface rounded-xl border border-border">
              <span className="text-text-muted text-[10px] uppercase font-mono">Process Status</span>
              <p className="font-semibold text-secondary mt-0.5 flex items-center space-x-1.5">
                <span className="w-2 h-2 rounded-full bg-secondary animate-pulse" />
                <span>Live Active Execution</span>
              </p>
            </div>
          </div>

          <div className="flex items-center justify-end space-x-3 pt-3 border-t border-border">
            <button
              onClick={() => setConfirmKill(true)}
              disabled={isPurging}
              className="px-4 py-2 bg-warning/15 hover:bg-warning/25 text-warning border border-warning/30 rounded-xl text-xs font-semibold flex items-center space-x-1.5 transition-colors"
            >
              <Power className="w-3.5 h-3.5" />
              <span>Kill Window Process</span>
            </button>
            <button
              onClick={() => setConfirmPurge(true)}
              disabled={isPurging}
              className="px-4 py-2 bg-danger hover:bg-danger/90 text-white rounded-xl text-xs font-semibold flex items-center space-x-1.5 transition-colors shadow-lg shadow-danger/20 disabled:opacity-50"
            >
              <Trash2 className="w-3.5 h-3.5" />
              <span>{isPurging ? 'Purging...' : 'Purge & Uninstall Source Program'}</span>
            </button>
          </div>
        </div>
      )}

      {/* Confirmation Dialogs */}
      <ConfirmationDialog
        isOpen={confirmKill}
        title="Terminate Window Process"
        message={`Force close active process '${target?.processName}' (PID ${target?.pid})?`}
        confirmLabel="Terminate Process"
        isDanger={true}
        onConfirm={handleKillProcess}
        onCancel={() => setConfirmKill(false)}
      />

      <ConfirmationDialog
        isOpen={confirmPurge}
        title="Purge & Uninstall Source Program"
        message={`Terminate '${target?.processName}' and run deep uninstallation + leftover removal for its source application?`}
        confirmLabel="Purge & Uninstall"
        isDanger={true}
        requireCheckbox={true}
        onConfirm={handlePurgeProgram}
        onCancel={() => setConfirmPurge(false)}
      />
    </div>
  );
};
