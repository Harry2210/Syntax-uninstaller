import React, { useEffect, useState } from 'react';
import { Activity, Play, Square, RotateCcw, RefreshCw, ShieldCheck } from 'lucide-react';
import { api } from '../services/api';
import { InstallationTrace, LiveMonitorStatus } from '../types';
import { ConfirmationDialog } from '../components/common/ConfirmationDialog';

interface InstallationMonitorPageProps {
  onLogNotification: (title: string, message: string, level: 'info' | 'success' | 'warning' | 'error') => void;
}

const emptyStatus: LiveMonitorStatus = {
  is_active: false,
  app_name: '',
  installer_running: false,
  elapsed_seconds: 0,
  detected_registry_keys: 0,
  detected_files: 0,
  recent_events: [],
};

export const InstallationMonitorPage: React.FC<InstallationMonitorPageProps> = ({ onLogNotification }) => {
  const [appName, setAppName] = useState('');
  const [installerPath, setInstallerPath] = useState('');
  const [status, setStatus] = useState<LiveMonitorStatus>(emptyStatus);
  const [traces, setTraces] = useState<InstallationTrace[]>([]);
  const [isStarting, setIsStarting] = useState(false);
  const [isStopping, setIsStopping] = useState(false);
  const [revertTrace, setRevertTrace] = useState<InstallationTrace | null>(null);

  const refreshTraces = async () => setTraces(await api.getInstallationTraces());

  useEffect(() => {
    refreshTraces().catch(() => {});
  }, []);

  useEffect(() => {
    if (!status.is_active) return;
    const timer = window.setInterval(() => {
      api.getLiveMonitorStatus().then(setStatus).catch(() => {});
    }, 1000);
    return () => window.clearInterval(timer);
  }, [status.is_active]);

  const start = async () => {
    if (!appName.trim()) return;
    setIsStarting(true);
    try {
      const next = await api.startLiveMonitor(installerPath.trim() || null, appName.trim());
      setStatus(next);
      onLogNotification('Installation Monitor Started', `Recording changes made by ${appName.trim()}.`, 'info');
    } catch (error) {
      onLogNotification('Monitor Start Failed', String(error), 'error');
    } finally {
      setIsStarting(false);
    }
  };

  const stop = async () => {
    setIsStopping(true);
    try {
      const trace = await api.stopLiveMonitor(appName);
      setStatus(emptyStatus);
      setTraces((previous) => [trace, ...previous]);
      onLogNotification('Installation Trace Saved', `Recorded ${trace.new_files.length} file paths and ${trace.new_registry_keys.length} registry changes.`, 'success');
    } catch (error) {
      onLogNotification('Monitor Stop Failed', String(error), 'error');
    } finally {
      setIsStopping(false);
    }
  };

  const confirmRevert = async () => {
    if (!revertTrace) return;
    const trace = revertTrace;
    setRevertTrace(null);
    try {
      const [count, bytes] = await api.revertInstallationTrace(trace);
      onLogNotification('Trace Reverted', `Removed ${count} recorded items and reclaimed ${(bytes / (1024 * 1024)).toFixed(1)} MB.`, 'success');
      await refreshTraces();
    } catch (error) {
      onLogNotification('Trace Revert Failed', String(error), 'error');
    }
  };

  return (
    <div className="space-y-5 pb-12 animate-fade-in max-w-5xl">
      <div className="p-5 rounded-2xl border border-primary/30 bg-primary/10 flex items-start gap-3">
        <Activity className="w-5 h-5 text-primary mt-0.5" />
        <div>
          <h2 className="text-sm font-bold text-text-primary">Installation Monitor</h2>
          <p className="text-xs text-text-secondary mt-1">
            Capture an installer&apos;s registry, folder, and service changes before you uninstall it later.
            Review the trace before using revert.
          </p>
        </div>
      </div>

      <div className="bg-card border border-border rounded-2xl p-5 space-y-4">
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          <input
            value={appName}
            onChange={(event) => setAppName(event.target.value)}
            disabled={status.is_active}
            placeholder="Application name"
            className="bg-surface border border-border rounded-xl px-3 py-2 text-xs text-text-primary focus:outline-none focus:border-primary"
          />
          <input
            value={installerPath}
            onChange={(event) => setInstallerPath(event.target.value)}
            disabled={status.is_active}
            placeholder="Installer path (optional, e.g. C:\Downloads\setup.exe)"
            className="bg-surface border border-border rounded-xl px-3 py-2 text-xs font-mono text-text-primary focus:outline-none focus:border-primary"
          />
        </div>
        <div className="flex items-center justify-between">
          <div className="text-xs text-text-muted">
            {status.is_active
              ? `Recording ${status.app_name} • ${status.elapsed_seconds}s elapsed`
              : 'Start before running an installer, or leave the path empty to monitor an installer you launch yourself.'}
          </div>
          {status.is_active ? (
            <button onClick={stop} disabled={isStopping} className="flex items-center gap-2 px-4 py-2 rounded-xl bg-danger text-white text-xs font-semibold disabled:opacity-50">
              <Square className="w-3.5 h-3.5" /> {isStopping ? 'Saving…' : 'Stop & Save Trace'}
            </button>
          ) : (
            <button onClick={start} disabled={isStarting || !appName.trim()} className="flex items-center gap-2 px-4 py-2 rounded-xl bg-primary text-white text-xs font-semibold disabled:opacity-50">
              <Play className="w-3.5 h-3.5" /> {isStarting ? 'Starting…' : 'Start Monitoring'}
            </button>
          )}
        </div>
        {status.is_active && (
          <div className="grid grid-cols-2 gap-3 text-xs">
            <div className="bg-surface rounded-xl border border-border p-3">
              <div className="text-text-muted">Registry changes</div>
              <div className="text-lg font-bold text-text-primary">{status.detected_registry_keys}</div>
            </div>
            <div className="bg-surface rounded-xl border border-border p-3">
              <div className="text-text-muted">File paths detected</div>
              <div className="text-lg font-bold text-text-primary">{status.detected_files}</div>
            </div>
          </div>
        )}
        {status.recent_events.length > 0 && (
          <div className="bg-surface rounded-xl border border-border p-3 max-h-32 overflow-y-auto text-[11px] font-mono text-text-muted space-y-1">
            {status.recent_events.map((event, index) => <div key={`${event}-${index}`}>{event}</div>)}
          </div>
        )}
      </div>

      <div className="bg-card border border-border rounded-2xl p-5 space-y-3">
        <div className="flex items-center justify-between">
          <h3 className="text-sm font-bold text-text-primary flex items-center gap-2">
            <ShieldCheck className="w-4 h-4 text-secondary" /> Saved Traces
          </h3>
          <button onClick={() => refreshTraces()} className="p-2 rounded-lg hover:bg-surface text-text-muted">
            <RefreshCw className="w-3.5 h-3.5" />
          </button>
        </div>
        {traces.length === 0 ? (
          <p className="text-xs text-text-muted py-4">No installation traces recorded yet.</p>
        ) : traces.map((trace) => (
          <div key={trace.id} className="p-3 rounded-xl bg-surface border border-border flex items-center justify-between gap-3">
            <div className="min-w-0">
              <div className="text-xs font-semibold text-text-primary truncate">{trace.app_name}</div>
              <div className="text-[10px] text-text-muted">
                {new Date(trace.recorded_at).toLocaleString()} • {trace.new_files.length} paths • {trace.new_registry_keys.length} registry entries
              </div>
            </div>
            <button onClick={() => setRevertTrace(trace)} className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border border-danger/30 text-danger text-[11px] font-semibold hover:bg-danger/10">
              <RotateCcw className="w-3 h-3" /> Review Revert
            </button>
          </div>
        ))}
      </div>

      <ConfirmationDialog
        isOpen={Boolean(revertTrace)}
        title="Review Installation Revert"
        message={`This will remove recorded changes associated with ${revertTrace?.app_name || 'the installation'}. Protected Windows paths are skipped, but review the trace before confirming.`}
        details={revertTrace ? [...revertTrace.new_registry_keys, ...revertTrace.new_files].slice(0, 40) : []}
        confirmText="Revert Recorded Changes"
        isDangerous
        requireCheckbox
        onConfirm={confirmRevert}
        onCancel={() => setRevertTrace(null)}
      />
    </div>
  );
};
